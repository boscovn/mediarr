use std::time::Duration;

use anyhow::{Context, bail};
use reqwest::header::{ACCEPT, CONTENT_TYPE, LOCATION};
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Deserializer, Serialize};

use crate::config::{DEFAULT_PROWLARR_URL, ProwlarrConfig};
use crate::integrations::HealthStatus;
use crate::integrations::transport::ResolvedEndpoint;

#[derive(Debug, Clone)]
pub struct ProwlarrClient {
    http: Client,
    tcp_no_redirect_http: Client,
    uds_no_redirect_http: Option<Client>,
    endpoint: ResolvedEndpoint,
    config: ProwlarrConfig,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TorrentPayload {
    Magnet(String),
    TorrentFile { filename: String, bytes: Vec<u8> },
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

fn deserialize_indexer_flags<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let Some(raw) = Option::<Vec<serde_json::Value>>::deserialize(deserializer)? else {
        return Ok(Vec::new());
    };
    Ok(raw
        .into_iter()
        .filter_map(|v| match v {
            serde_json::Value::String(s) => Some(s),
            serde_json::Value::Number(n) => Some(n.to_string()),
            serde_json::Value::Bool(b) => Some(b.to_string()),
            _ => None,
        })
        .collect())
}

fn sanitize_url(url: &Url) -> String {
    let mut clean = url.clone();
    clean.set_query(None);
    clean.set_fragment(None);
    let _ = clean.set_username("");
    let _ = clean.set_password(None);
    clean.to_string()
}

fn sanitize_location(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(parsed) = Url::parse(trimmed) {
        sanitize_url(&parsed)
    } else {
        trimmed.split(['?', '#']).next().unwrap_or("").to_string()
    }
}

fn looks_like_html(content_type: Option<&str>, body: &[u8]) -> bool {
    if content_type.is_some_and(|ct| ct.to_ascii_lowercase().contains("text/html")) {
        return true;
    }
    let prefix: Vec<u8> = body
        .iter()
        .copied()
        .skip_while(|b| b.is_ascii_whitespace())
        .take(32)
        .collect();
    let lower = String::from_utf8_lossy(&prefix).to_ascii_lowercase();
    lower.starts_with("<!doctype html") || lower.starts_with("<html") || lower.starts_with("<!--")
}

fn sanitize_reqwest_error(err: &reqwest::Error, timeout_seconds: u64) -> String {
    if err.is_timeout() {
        format!("request timed out after {timeout_seconds}s")
    } else if err.is_connect() {
        "could not connect to indexer service".to_string()
    } else {
        "upstream HTTP request failed".to_string()
    }
}

fn format_http_error(
    status: StatusCode,
    location: Option<&str>,
    content_type: Option<&str>,
) -> String {
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        if let Some(loc) = location {
            return format!(
                "HTTP {status} (blocked by auth/proxy redirecting to {}; bypass SSO for /api/v1/* or use Prowlarr's direct internal URL)",
                sanitize_location(loc)
            );
        }
        if content_type.is_some_and(|ct| ct.to_ascii_lowercase().contains("text/html")) {
            return format!(
                "HTTP {status} (HTML auth response; check API key, bypass SSO for /api/v1/*, or use Prowlarr's direct internal URL)"
            );
        }
        return format!("HTTP {status} (check [indexers.prowlarr].api_key or reverse-proxy auth)");
    }
    format!("HTTP {status}")
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProwlarrRelease {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub guid: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub indexer: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub indexer_id: i64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub size: i64,
    #[serde(default)]
    pub seeders: Option<i64>,
    #[serde(default)]
    pub leechers: Option<i64>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub protocol: String,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub magnet_url: Option<String>,
    #[serde(default)]
    pub info_hash: Option<String>,
    #[serde(default)]
    pub info_url: Option<String>,
    #[serde(default)]
    pub publish_date: Option<String>,
    #[serde(default, deserialize_with = "deserialize_indexer_flags")]
    pub indexer_flags: Vec<String>,
}

impl ProwlarrRelease {
    /// Returns the best download target (prefers magnet link if present, else download URL).
    pub fn preferred_download_link(&self) -> Option<&str> {
        self.magnet_url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.download_url
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
            })
    }

    pub fn is_torrent(&self) -> bool {
        self.protocol.eq_ignore_ascii_case("torrent")
    }

    pub fn seeder_count(&self) -> i64 {
        self.seeders.unwrap_or(0).max(0)
    }
}

#[derive(Debug, Deserialize)]
struct ProwlarrStatus {
    version: Option<String>,
}

impl ProwlarrClient {
    pub fn new(config: ProwlarrConfig) -> anyhow::Result<Self> {
        let endpoint = ResolvedEndpoint::resolve(
            &config.url,
            config.unix_socket.as_deref(),
            &[DEFAULT_PROWLARR_URL, "http://127.0.0.1:9696"],
        )
        .context("invalid Prowlarr endpoint configuration")?;

        let http_builder = Client::builder()
            .timeout(Duration::from_secs(config.timeout_seconds))
            .user_agent("mediarr/0.1");
        let http = endpoint
            .apply_to_builder(http_builder)?
            .build()
            .context("failed to build Prowlarr HTTP client")?;

        let tcp_no_redirect_http = Client::builder()
            .timeout(Duration::from_secs(config.timeout_seconds))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("mediarr/0.1")
            .build()
            .context("failed to build Prowlarr download HTTP client")?;

        let uds_no_redirect_http = if endpoint.is_unix_socket() {
            let uds_builder = Client::builder()
                .timeout(Duration::from_secs(config.timeout_seconds))
                .redirect(reqwest::redirect::Policy::none())
                .user_agent("mediarr/0.1");
            Some(
                endpoint
                    .apply_to_builder(uds_builder)?
                    .build()
                    .context("failed to build Prowlarr UDS download HTTP client")?,
            )
        } else {
            None
        };

        Ok(Self {
            http,
            tcp_no_redirect_http,
            uds_no_redirect_http,
            endpoint,
            config,
        })
    }

    pub fn is_configured(&self) -> bool {
        self.endpoint.is_configured() && !self.config.api_key.trim().is_empty()
    }

    pub fn display_target(&self) -> &str {
        &self.endpoint.display_target
    }

    /// Resolves a release download link into either a `magnet:` URI or raw `.torrent` file bytes.
    ///
    /// Fetching HTTP/HTTPS download URLs in Mediarr (instead of handing them directly to
    /// qBittorrent's async URL fetcher) handles HTTP→`magnet:` redirects, attaches Prowlarr's
    /// `X-Api-Key` when targeting the configured Prowlarr host, and surfaces SSO/HTTP failures
    /// immediately instead of leaving torrents silently stuck in `downloading`.
    pub async fn resolve_download(
        &self,
        download_url: &str,
        fallback_title: &str,
    ) -> anyhow::Result<TorrentPayload> {
        let trimmed = download_url.trim();
        if trimmed.is_empty() {
            bail!("Release has no valid torrent download URL or magnet link");
        }
        if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("magnet:") {
            return Ok(TorrentPayload::Magnet(trimmed.to_string()));
        }

        let configured_origin = Url::parse(self.endpoint.base_url.as_str())
            .ok()
            .and_then(|u| {
                let host = u.host_str()?.to_ascii_lowercase();
                Some((host, u.port_or_known_default()))
            });

        let mut current = Url::parse(trimmed).with_context(|| {
            format!(
                "invalid torrent download URL: {}",
                sanitize_location(trimmed)
            )
        })?;

        const MAX_REDIRECTS: usize = 6;
        for _ in 0..=MAX_REDIRECTS {
            let is_prowlarr_host =
                configured_origin
                    .as_ref()
                    .is_some_and(|(cfg_host, cfg_port)| {
                        let host_matches = current
                            .host_str()
                            .is_some_and(|ch| ch.eq_ignore_ascii_case(cfg_host));
                        if !host_matches {
                            return false;
                        }
                        let cur_port = current.port_or_known_default();
                        cur_port == *cfg_port
                            || (self.endpoint.forwarded_https
                                && *cfg_port == Some(80)
                                && cur_port == Some(443))
                    });

            let mut req =
                if is_prowlarr_host && let Some(ref uds_client) = self.uds_no_redirect_http {
                    let (req_url, fwd_https, fwd_host) =
                        self.endpoint.rewrite_url_for_transport(current.as_str());
                    self.endpoint.apply_headers(
                        uds_client.get(&req_url),
                        fwd_https,
                        fwd_host.as_deref(),
                    )
                } else {
                    self.tcp_no_redirect_http.get(current.clone())
                };

            if is_prowlarr_host && !self.config.api_key.trim().is_empty() {
                req = req.header("X-Api-Key", self.config.api_key.trim());
            }

            let resp = req.send().await.map_err(|err| {
                let msg = sanitize_reqwest_error(&err, self.config.timeout_seconds);
                tracing::warn!(
                    target = %sanitize_url(&current),
                    error = %err.without_url(),
                    "failed to fetch torrent from indexer"
                );
                anyhow::anyhow!("failed to fetch torrent: {msg}")
            })?;

            let status = resp.status();
            let content_type = resp
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let location = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);

            if status.is_redirection() {
                let Some(loc) = location else {
                    bail!(
                        "Torrent download URL returned HTTP {status} without a Location header ({})",
                        sanitize_url(&current)
                    );
                };
                let loc_trimmed = loc.trim();
                if loc_trimmed.len() >= 7 && loc_trimmed[..7].eq_ignore_ascii_case("magnet:") {
                    return Ok(TorrentPayload::Magnet(loc_trimmed.to_string()));
                }
                current = current.join(loc_trimmed).with_context(|| {
                    format!(
                        "invalid redirect Location from {}: {}",
                        sanitize_url(&current),
                        sanitize_location(loc_trimmed)
                    )
                })?;
                continue;
            }

            if !status.is_success() {
                bail!(
                    "Failed to fetch torrent from {}: {}",
                    sanitize_url(&current),
                    format_http_error(status, location.as_deref(), content_type.as_deref())
                );
            }

            let final_url = sanitize_url(&current);
            let bytes = resp
                .bytes()
                .await
                .with_context(|| format!("failed to read torrent body from {final_url}"))?;

            if looks_like_html(content_type.as_deref(), &bytes) {
                bail!(
                    "Torrent download URL returned HTML instead of a .torrent file from {final_url} (likely blocked by an SSO/reverse-proxy login page; bypass SSO for /*/download or use Prowlarr's direct internal URL)"
                );
            }

            if bytes.is_empty() || bytes[0] != b'd' {
                bail!(
                    "Torrent download URL returned invalid .torrent data from {final_url} ({} bytes)",
                    bytes.len()
                );
            }

            let safe_name: String = fallback_title
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                        c
                    } else {
                        '_'
                    }
                })
                .collect::<String>()
                .trim()
                .to_string();
            let filename = if safe_name.is_empty() {
                "release.torrent".to_string()
            } else if safe_name.ends_with(".torrent") {
                safe_name
            } else {
                format!("{safe_name}.torrent")
            };

            return Ok(TorrentPayload::TorrentFile {
                filename,
                bytes: bytes.to_vec(),
            });
        }

        bail!(
            "Too many redirects while fetching torrent from {}",
            sanitize_url(&current)
        )
    }

    pub async fn search_movie(
        &self,
        title: &str,
        year: Option<i32>,
        imdb_id: Option<&str>,
    ) -> anyhow::Result<Vec<ProwlarrRelease>> {
        let query = match (imdb_id, year) {
            (Some(imdb), _) if !imdb.trim().is_empty() => {
                format!("{} {{ImdbId:{}}}", title.trim(), imdb.trim())
            }
            (_, Some(y)) => format!("{} {y}", title.trim()),
            _ => title.trim().to_string(),
        };
        let mut results = self.search_raw(&query, "movie", &[2000]).await?;
        // Fallback to plain title + year search if IMDb-scoped query yielded no hits
        if results.is_empty() && imdb_id.is_some() {
            let fallback = match year {
                Some(y) => format!("{} {y}", title.trim()),
                None => title.trim().to_string(),
            };
            results = self.search_raw(&fallback, "movie", &[2000]).await?;
        }
        Ok(results)
    }

    pub async fn search_tv_season(
        &self,
        title: &str,
        season_number: i32,
        _imdb_id: Option<&str>,
    ) -> anyhow::Result<Vec<ProwlarrRelease>> {
        let query = format!("{} S{:02}", title.trim(), season_number);
        self.search_raw(&query, "tvsearch", &[5000]).await
    }

    pub async fn search_tv_episode(
        &self,
        title: &str,
        season_number: i32,
        episode_number: i32,
        _imdb_id: Option<&str>,
    ) -> anyhow::Result<Vec<ProwlarrRelease>> {
        let query = format!(
            "{} S{:02}E{:02}",
            title.trim(),
            season_number,
            episode_number
        );
        self.search_raw(&query, "tvsearch", &[5000]).await
    }

    pub async fn search_raw(
        &self,
        query: &str,
        search_type: &str,
        categories: &[i32],
    ) -> anyhow::Result<Vec<ProwlarrRelease>> {
        if !self.is_configured() {
            bail!("Prowlarr is not configured in config.toml ([indexers.prowlarr])");
        }

        let url = self.endpoint.url_for_path("/api/v1/search");

        let mut params: Vec<(&str, String)> = vec![
            ("query", query.to_string()),
            ("type", search_type.to_string()),
        ];
        for cat in categories {
            params.push(("categories", cat.to_string()));
        }
        for idx in &self.config.indexer_ids {
            params.push(("indexerIds", idx.to_string()));
        }

        let req = self
            .http
            .get(&url)
            .header("X-Api-Key", self.config.api_key.trim())
            .header(ACCEPT, "application/json")
            .query(&params);
        let resp = self
            .endpoint
            .apply_default_headers(req)
            .send()
            .await
            .map_err(|err| {
                let msg = sanitize_reqwest_error(&err, self.config.timeout_seconds);
                tracing::warn!(
                    target = %self.endpoint.display_target,
                    error = %err.without_url(),
                    "failed to query Prowlarr"
                );
                anyhow::anyhow!("Prowlarr {msg}")
            })?;

        let status = resp.status();
        let content_type = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let location = resp
            .headers()
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);

        if !status.is_success() {
            bail!(
                "Prowlarr returned {}",
                format_http_error(status, location.as_deref(), content_type.as_deref())
            );
        }

        let final_url = sanitize_url(resp.url());
        let body = resp.bytes().await.map_err(|err| {
            tracing::warn!(
                target = %final_url,
                error = %err.without_url(),
                "failed to read Prowlarr search response body"
            );
            anyhow::anyhow!("failed to read Prowlarr search response body")
        })?;

        if looks_like_html(content_type.as_deref(), &body) {
            tracing::warn!(target = %final_url, "Prowlarr returned HTML instead of JSON");
            bail!(
                "Prowlarr returned HTML instead of JSON (likely intercepted by an SSO/reverse-proxy login page; bypass SSO for /api/v1/* or use Prowlarr's direct internal URL)"
            );
        }

        let releases: Vec<ProwlarrRelease> = serde_json::from_slice(&body).map_err(|err| {
            tracing::warn!(
                target = %final_url,
                error = %err,
                "failed to parse Prowlarr search JSON"
            );
            anyhow::anyhow!("failed to parse Prowlarr search JSON response")
        })?;

        // Strictly torrent-only (no NZB / Usenet in Mediarr iteration 1)
        Ok(releases
            .into_iter()
            .filter(|r| r.is_torrent() && r.preferred_download_link().is_some())
            .collect())
    }

    pub async fn health_check(&self) -> HealthStatus {
        if !self.is_configured() {
            return HealthStatus::unhealthy("URL or API key not configured in config.toml");
        }
        let url = self.endpoint.url_for_path("/api/v1/system/status");
        let req = self
            .http
            .get(&url)
            .header("X-Api-Key", self.config.api_key.trim())
            .header(ACCEPT, "application/json");
        match self.endpoint.apply_default_headers(req).send().await {
            Ok(resp) => {
                let status = resp.status();
                let content_type = resp
                    .headers()
                    .get(CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                let location = resp
                    .headers()
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);

                if !status.is_success() {
                    return HealthStatus::unhealthy(format_http_error(
                        status,
                        location.as_deref(),
                        content_type.as_deref(),
                    ));
                }

                let final_url = sanitize_url(resp.url());
                let body = match resp.bytes().await {
                    Ok(b) => b,
                    Err(err) => {
                        tracing::warn!(
                            target = %final_url,
                            error = %err.without_url(),
                            "failed to read Prowlarr status body"
                        );
                        return HealthStatus::unhealthy("Failed to read Prowlarr response body");
                    }
                };

                if looks_like_html(content_type.as_deref(), &body) {
                    return HealthStatus::unhealthy(
                        "Received HTML instead of JSON (likely intercepted by SSO/proxy login page)",
                    );
                }

                match serde_json::from_slice::<ProwlarrStatus>(&body) {
                    Ok(s) => HealthStatus::healthy(format!(
                        "Connected (Prowlarr v{})",
                        s.version.unwrap_or_else(|| "unknown".into())
                    )),
                    Err(err) => {
                        tracing::warn!(
                            target = %final_url,
                            error = %err,
                            "invalid JSON from Prowlarr status endpoint"
                        );
                        HealthStatus::unhealthy("Invalid JSON from Prowlarr status endpoint")
                    }
                }
            }
            Err(err) => {
                let msg = sanitize_reqwest_error(&err, self.config.timeout_seconds);
                tracing::warn!(
                    target = %self.endpoint.display_target,
                    error = %err.without_url(),
                    "Prowlarr health check failed"
                );
                HealthStatus::unhealthy(msg)
            }
        }
    }
}
