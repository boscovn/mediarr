use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use reqwest::StatusCode;
use reqwest::cookie::Jar;
use serde::Deserialize;
use tokio::sync::Mutex;

use crate::config::{DEFAULT_QBITTORRENT_URL, QbittorrentConfig};
use crate::integrations::HealthStatus;
use crate::integrations::transport::ResolvedEndpoint;

#[derive(Debug, Clone)]
pub struct QbittorrentClient {
    http: reqwest::Client,
    endpoint: ResolvedEndpoint,
    config: QbittorrentConfig,
    auth_lock: Arc<Mutex<()>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TorrentInfo {
    pub hash: String,
    pub name: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub progress: f64,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub dlspeed: i64,
    #[serde(default)]
    pub eta: i64,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub tags: String,
    #[serde(default)]
    pub save_path: String,
    #[serde(default)]
    pub content_path: String,
}

impl TorrentInfo {
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags
            .split(',')
            .map(str::trim)
            .any(|t| t.eq_ignore_ascii_case(tag))
    }

    pub fn is_completed(&self) -> bool {
        self.progress >= 0.9999
            || matches!(
                self.state.as_str(),
                "uploading"
                    | "pausedUP"
                    | "stoppedUP"
                    | "stalledUP"
                    | "queuedUP"
                    | "forcedUP"
                    | "checkingUP"
            )
    }

    pub fn is_errored(&self) -> bool {
        matches!(self.state.as_str(), "error" | "missingFiles")
    }

    pub fn is_stalled(&self) -> bool {
        !self.is_completed()
            && matches!(self.state.as_str(), "stalledDL" | "metaDL" | "forcedMetaDL")
            && self.dlspeed <= 0
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TorrentFile {
    pub name: String,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub progress: f64,
}

impl QbittorrentClient {
    pub fn new(config: QbittorrentConfig) -> anyhow::Result<Self> {
        let endpoint = ResolvedEndpoint::resolve(
            &config.url,
            config.unix_socket.as_deref(),
            &[DEFAULT_QBITTORRENT_URL, "http://127.0.0.1:8080"],
        )
        .context("invalid qBittorrent endpoint configuration")?;
        let jar = Arc::new(Jar::default());
        let builder = reqwest::Client::builder()
            .cookie_provider(jar)
            .timeout(Duration::from_secs(20))
            .user_agent("mediarr/0.1");
        let http = endpoint
            .apply_to_builder(builder)?
            .build()
            .context("failed to build qBittorrent HTTP client")?;
        Ok(Self {
            http,
            endpoint,
            config,
            auth_lock: Arc::new(Mutex::new(())),
        })
    }

    pub fn is_configured(&self) -> bool {
        self.endpoint.is_configured()
    }

    pub fn display_target(&self) -> &str {
        &self.endpoint.display_target
    }

    fn base_url(&self) -> &str {
        self.endpoint.base_url.as_str()
    }

    pub async fn login(&self) -> anyhow::Result<()> {
        let _guard = self.auth_lock.lock().await;
        let base = self.base_url();
        let url = self.endpoint.url_for_path("/api/v2/auth/login");
        let req = self
            .http
            .post(&url)
            .header("Referer", base)
            .header("Origin", base)
            .form(&[
                ("username", self.config.username.as_str()),
                ("password", self.config.password.as_str()),
            ]);
        let resp = self
            .endpoint
            .apply_default_headers(req)
            .send()
            .await
            .with_context(|| {
                format!(
                    "failed to connect to qBittorrent at {}",
                    self.endpoint.display_target
                )
            })?;

        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let trimmed = body.trim();
        if !status.is_success()
            || trimmed.eq_ignore_ascii_case("Fails.")
            || (!trimmed.is_empty() && trimmed != "Ok.")
        {
            bail!("qBittorrent login failed (HTTP {status}): {body}");
        }
        Ok(())
    }

    async fn ensure_logged_in_and_send<F, Fut>(
        &self,
        mut make_req: F,
    ) -> anyhow::Result<reqwest::Response>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<reqwest::Response, reqwest::Error>>,
    {
        let resp = make_req().await?;
        if resp.status() == StatusCode::FORBIDDEN {
            self.login().await?;
            let retry = make_req().await?;
            return Ok(retry);
        }
        Ok(resp)
    }

    pub async fn add_torrent_url(
        &self,
        download_url: &str,
        category: &str,
        tag: &str,
    ) -> anyhow::Result<()> {
        let base = self.base_url();
        let url = format!("{base}/api/v2/torrents/add");
        let resp = self
            .ensure_logged_in_and_send(|| {
                let form = reqwest::multipart::Form::new()
                    .text("urls", download_url.to_string())
                    .text("category", category.to_string())
                    .text("tags", tag.to_string());
                let req = self
                    .http
                    .post(&url)
                    .header("Referer", base)
                    .header("Origin", base)
                    .multipart(form);
                self.endpoint.apply_default_headers(req).send()
            })
            .await
            .context("failed to send torrent to qBittorrent")?;

        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() || body.trim().eq_ignore_ascii_case("Fails.") {
            bail!("qBittorrent rejected torrent (HTTP {status}): {body}");
        }
        Ok(())
    }

    pub async fn add_torrent_file(
        &self,
        filename: &str,
        bytes: &[u8],
        category: &str,
        tag: &str,
    ) -> anyhow::Result<()> {
        let base = self.base_url();
        let url = format!("{base}/api/v2/torrents/add");
        let resp = self
            .ensure_logged_in_and_send(|| {
                let part = reqwest::multipart::Part::bytes(bytes.to_vec())
                    .file_name(filename.to_string())
                    .mime_str("application/x-bittorrent")
                    .expect("static MIME type is valid");
                let form = reqwest::multipart::Form::new()
                    .part("torrents", part)
                    .text("category", category.to_string())
                    .text("tags", tag.to_string());
                let req = self
                    .http
                    .post(&url)
                    .header("Referer", base)
                    .header("Origin", base)
                    .multipart(form);
                self.endpoint.apply_default_headers(req).send()
            })
            .await
            .context("failed to upload .torrent file to qBittorrent")?;

        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() || body.trim().eq_ignore_ascii_case("Fails.") {
            bail!("qBittorrent rejected .torrent file (HTTP {status}): {body}");
        }
        Ok(())
    }

    pub async fn list_torrents(
        &self,
        category: Option<&str>,
        tag: Option<&str>,
    ) -> anyhow::Result<Vec<TorrentInfo>> {
        let url = format!("{}/api/v2/torrents/info", self.base_url());
        let mut params: Vec<(&str, String)> = Vec::new();
        if let Some(cat) = category {
            params.push(("category", cat.to_string()));
        }
        if let Some(t) = tag {
            params.push(("tag", t.to_string()));
        }

        let resp = self
            .ensure_logged_in_and_send(|| {
                self.endpoint
                    .apply_default_headers(self.http.get(&url).query(&params))
                    .send()
            })
            .await
            .context("failed to list qBittorrent torrents")?
            .error_for_status()?;

        let torrents = resp
            .json::<Vec<TorrentInfo>>()
            .await
            .context("failed to parse qBittorrent torrent list")?;
        Ok(torrents)
    }

    pub async fn torrent_files(&self, hash: &str) -> anyhow::Result<Vec<TorrentFile>> {
        let url = format!("{}/api/v2/torrents/files", self.base_url());
        let resp = self
            .ensure_logged_in_and_send(|| {
                self.endpoint
                    .apply_default_headers(self.http.get(&url).query(&[("hash", hash)]))
                    .send()
            })
            .await
            .context("failed to fetch qBittorrent torrent files")?
            .error_for_status()?;

        let files = resp.json::<Vec<TorrentFile>>().await?;
        Ok(files)
    }

    pub async fn delete_torrent(&self, hash: &str, delete_files: bool) -> anyhow::Result<()> {
        let base = self.base_url();
        let url = format!("{base}/api/v2/torrents/delete");
        let del = if delete_files { "true" } else { "false" };
        self.ensure_logged_in_and_send(|| {
            let req = self
                .http
                .post(&url)
                .header("Referer", base)
                .header("Origin", base)
                .form(&[("hashes", hash), ("deleteFiles", del)]);
            self.endpoint.apply_default_headers(req).send()
        })
        .await
        .context("failed to delete torrent from qBittorrent")?
        .error_for_status()?;
        Ok(())
    }

    pub async fn health_check(&self) -> HealthStatus {
        if !self.is_configured() {
            return HealthStatus::unhealthy("URL not configured in config.toml");
        }
        let url = format!("{}/api/v2/app/version", self.base_url());
        match self
            .ensure_logged_in_and_send(|| {
                self.endpoint
                    .apply_default_headers(self.http.get(&url))
                    .send()
            })
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                let version = resp.text().await.unwrap_or_default();
                HealthStatus::healthy(format!("Connected (qBittorrent {})", version.trim()))
            }
            Ok(resp) => HealthStatus::unhealthy(format!("HTTP {}", resp.status())),
            Err(err) => HealthStatus::unhealthy(err.to_string()),
        }
    }
}
