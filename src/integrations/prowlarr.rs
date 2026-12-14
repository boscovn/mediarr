use std::time::Duration;

use anyhow::{Context, bail};
use reqwest::header::{ACCEPT, CONTENT_TYPE, LOCATION};
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Deserializer, Serialize};

use crate::config::ProwlarrConfig;
use crate::integrations::HealthStatus;

#[derive(Debug, Clone)]
pub struct ProwlarrClient {
    http: Client,
    no_redirect_http: Client,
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
        let http = Client::builder()
            .timeout(Duration::from_secs(config.timeout_seconds))
            .user_agent("mediarr/0.1")
            .build()
            .context("failed to build Prowlarr HTTP client")?;
        let no_redirect_http = Client::builder()
            .timeout(Duration::from_secs(config.timeout_seconds))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("mediarr/0.1")
            .build()
            .context("failed to build Prowlarr download HTTP client")?;
        Ok(Self {
            http,
            no_redirect_http,
            config,
        })
    }

    pub fn is_configured(&self) -> bool {
        !self.config.url.trim().is_empty() && !self.config.api_key.trim().is_empty()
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

        let configured_host = Url::parse(self.config.url.trim())
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase));

        let mut current = Url::parse(trimmed).with_context(|| {
            format!(
                "invalid torrent download URL: {}",
                sanitize_location(trimmed)
            )
        })?;

        const MAX_REDIRECTS: usize = 6;
        for _ in 0..=MAX_REDIRECTS {
            let mut req = self.no_redirect_http.get(current.clone());
            if !self.config.api_key.trim().is_empty()
                && configured_host.as_deref().is_some_and(|h| {
                    current
                        .host_str()
                        .is_some_and(|ch| ch.eq_ignore_ascii_case(h))
                })
            {
                req = req.header("X-Api-Key", self.config.api_key.trim());
            }

            let resp = req.send().await.with_context(|| {
                format!("failed to fetch torrent from {}", sanitize_url(&current))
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

        let base = self.config.url.trim_end_matches('/');
        let url = format!("{base}/api/v1/search");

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

        let resp = self
            .http
            .get(&url)
            .header("X-Api-Key", self.config.api_key.trim())
            .header(ACCEPT, "application/json")
            .query(&params)
            .send()
            .await
            .with_context(|| format!("failed to query Prowlarr at {url}"))?;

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
        let body = resp
            .bytes()
            .await
            .context("failed to read Prowlarr search response body")?;

        if looks_like_html(content_type.as_deref(), &body) {
            bail!(
                "Prowlarr returned HTML instead of JSON from {final_url} (likely intercepted by an SSO/reverse-proxy login page; bypass SSO for /api/v1/* or use Prowlarr's direct internal URL)"
            );
        }

        let releases: Vec<ProwlarrRelease> = serde_json::from_slice(&body)
            .with_context(|| format!("failed to parse Prowlarr search JSON from {final_url}"))?;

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
        let base = self.config.url.trim_end_matches('/');
        let url = format!("{base}/api/v1/system/status");
        match self
            .http
            .get(&url)
            .header("X-Api-Key", self.config.api_key.trim())
            .header(ACCEPT, "application/json")
            .send()
            .await
        {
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
                    Err(err) => return HealthStatus::unhealthy(err.to_string()),
                };

                if looks_like_html(content_type.as_deref(), &body) {
                    return HealthStatus::unhealthy(format!(
                        "Received HTML instead of JSON from {final_url} (likely intercepted by SSO/proxy login page)"
                    ));
                }

                match serde_json::from_slice::<ProwlarrStatus>(&body) {
                    Ok(s) => HealthStatus::healthy(format!(
                        "Connected (Prowlarr v{})",
                        s.version.unwrap_or_else(|| "unknown".into())
                    )),
                    Err(err) => HealthStatus::unhealthy(format!(
                        "Invalid JSON from Prowlarr status endpoint ({final_url}): {err}"
                    )),
                }
            }
            Err(err) => HealthStatus::unhealthy(err.to_string()),
        }
    }
}
