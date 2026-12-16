use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use reqwest::header::{ACCEPT, AUTHORIZATION};
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::{Deserialize, Serialize};

use crate::config::{DEFAULT_JELLYFIN_URL, JellyfinConfig, JellyfinUpdateMode, MediaConfig};
use crate::integrations::HealthStatus;
use crate::integrations::transport::ResolvedEndpoint;

#[derive(Clone)]
pub struct JellyfinClient {
    http: Client,
    endpoint: ResolvedEndpoint,
    config: JellyfinConfig,
}

impl fmt::Debug for JellyfinClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JellyfinClient")
            .field("enabled", &self.config.enabled)
            .field("target", &self.endpoint.display_target)
            .field("update_mode", &self.config.update_mode)
            .field("api_key_set", &!self.config.api_key.trim().is_empty())
            .field(
                "remote_movie_directory",
                &self.config.remote_movie_directory,
            )
            .field("remote_tv_directory", &self.config.remote_tv_directory)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct MediaPathUpdate {
    pub path: String,
    pub update_type: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct MediaUpdateInfoRequest<'a> {
    updates: &'a [MediaPathUpdate],
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct JellyfinSystemInfo {
    server_name: Option<String>,
    version: Option<String>,
}

impl JellyfinClient {
    pub fn new(config: JellyfinConfig) -> anyhow::Result<Self> {
        let endpoint = ResolvedEndpoint::resolve(
            &config.url,
            config.unix_socket.as_deref(),
            &[DEFAULT_JELLYFIN_URL, "http://localhost:8096"],
        )
        .context("invalid Jellyfin endpoint configuration")?;
        let builder = Client::builder()
            .timeout(Duration::from_secs(config.timeout_seconds))
            .user_agent("mediarr/0.1");
        let http = endpoint
            .apply_to_builder(builder)?
            .build()
            .context("failed to build Jellyfin HTTP client")?;
        Ok(Self {
            http,
            endpoint,
            config,
        })
    }

    pub fn is_enabled(&self) -> bool {
        self.config.enabled
            && self.endpoint.is_configured()
            && !self.config.api_key.trim().is_empty()
    }

    pub fn config(&self) -> &JellyfinConfig {
        &self.config
    }

    pub fn display_target(&self) -> &str {
        &self.endpoint.display_target
    }

    fn auth_header_value(&self) -> String {
        let escaped = self
            .config
            .api_key
            .trim()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        format!(
            "MediaBrowser Client=\"Mediarr\", Device=\"Mediarr\", DeviceId=\"mediarr\", Version=\"0.1\", Token=\"{escaped}\""
        )
    }

    fn apply_auth(&self, req: RequestBuilder) -> RequestBuilder {
        self.endpoint
            .apply_default_headers(req.header(AUTHORIZATION, self.auth_header_value()))
    }

    /// Maps an imported local library file path to the path Jellyfin sees.
    ///
    /// If `remote_movie_directory` / `remote_tv_directory` is configured, swaps the matching
    /// local media directory prefix for the Jellyfin-side prefix. Otherwise resolves relative
    /// local paths to absolute paths so Jellyfin's library monitor can match them.
    pub fn map_media_path(
        &self,
        media_config: &MediaConfig,
        media_type: &str,
        local_path: &Path,
    ) -> String {
        let (local_root, remote_root) = if media_type == "movie" {
            (
                &media_config.movie_directory,
                self.config.remote_movie_directory.as_deref(),
            )
        } else {
            (
                &media_config.tv_directory,
                self.config.remote_tv_directory.as_deref(),
            )
        };

        if let Some(remote) = remote_root {
            if let Ok(rel) = local_path.strip_prefix(local_root) {
                return remote.join(rel).to_string_lossy().to_string();
            }
            if let (Ok(abs_path), Ok(abs_root)) = (
                std::path::absolute(local_path),
                std::path::absolute(local_root),
            ) && let Ok(rel) = abs_path.strip_prefix(&abs_root)
            {
                return remote.join(rel).to_string_lossy().to_string();
            }
        }

        if local_path.is_absolute() {
            return local_path.to_string_lossy().to_string();
        }

        let resolved = std::fs::canonicalize(local_path)
            .or_else(|_| std::path::absolute(local_path))
            .unwrap_or_else(|_| local_path.to_path_buf());
        resolved.to_string_lossy().to_string()
    }

    /// Notifies Jellyfin that one or more media files were imported into the library.
    pub async fn notify_imported(
        &self,
        media_config: &MediaConfig,
        media_type: &str,
        destination_paths: &[PathBuf],
    ) -> anyhow::Result<()> {
        if !self.is_enabled() {
            bail!("Jellyfin notifications are not enabled or configured in config.toml");
        }

        if self.config.update_mode == JellyfinUpdateMode::Full || destination_paths.is_empty() {
            return self.refresh_library().await;
        }

        let mut updates = Vec::new();
        for path in destination_paths {
            let mapped = self.map_media_path(media_config, media_type, path);
            if !mapped.trim().is_empty()
                && !updates.iter().any(|u: &MediaPathUpdate| u.path == mapped)
            {
                updates.push(MediaPathUpdate {
                    path: mapped,
                    update_type: "Created".to_string(),
                });
            }
        }

        if updates.is_empty() {
            return self.refresh_library().await;
        }

        self.notify_media_updated(&updates).await
    }

    /// Calls Jellyfin's targeted `POST /Library/Media/Updated` endpoint (same mechanism as Radarr/Sonarr).
    pub async fn notify_media_updated(&self, updates: &[MediaPathUpdate]) -> anyhow::Result<()> {
        if !self.is_enabled() {
            bail!("Jellyfin notifications are not enabled or configured in config.toml");
        }
        if updates.is_empty() {
            return self.refresh_library().await;
        }

        let url = self.endpoint.url_for_path("/Library/Media/Updated");
        let body = MediaUpdateInfoRequest { updates };

        let req = self
            .http
            .post(&url)
            .header(ACCEPT, "application/json")
            .json(&body);
        let resp = self.apply_auth(req).send().await.with_context(|| {
            format!(
                "failed to notify Jellyfin at {}",
                self.endpoint.display_target
            )
        })?;

        let status = resp.status();
        if !status.is_success() {
            let detail = resp
                .text()
                .await
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            match detail {
                Some(msg) => bail!("Jellyfin /Library/Media/Updated returned HTTP {status}: {msg}"),
                None => bail!("Jellyfin /Library/Media/Updated returned HTTP {status}"),
            }
        }

        Ok(())
    }

    /// Triggers a full Jellyfin library scan via `POST /Library/Refresh`.
    pub async fn refresh_library(&self) -> anyhow::Result<()> {
        if !self.is_enabled() {
            bail!("Jellyfin notifications are not enabled or configured in config.toml");
        }

        let url = self.endpoint.url_for_path("/Library/Refresh");

        let req = self.http.post(&url).header(ACCEPT, "application/json");
        let resp = self.apply_auth(req).send().await.with_context(|| {
            format!(
                "failed to trigger Jellyfin library refresh at {}",
                self.endpoint.display_target
            )
        })?;

        let status = resp.status();
        if !status.is_success() {
            let detail = resp
                .text()
                .await
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            match detail {
                Some(msg) => bail!("Jellyfin /Library/Refresh returned HTTP {status}: {msg}"),
                None => bail!("Jellyfin /Library/Refresh returned HTTP {status}"),
            }
        }

        Ok(())
    }

    pub async fn health_check(&self) -> HealthStatus {
        if !self.config.enabled {
            return HealthStatus::disabled("Disabled");
        }
        if !self.is_enabled() {
            return HealthStatus::unhealthy("URL or API key not configured in config.toml");
        }

        let url = self.endpoint.url_for_path("/System/Info");
        let req = self.http.get(&url).header(ACCEPT, "application/json");

        match self.apply_auth(req).send().await {
            Ok(resp) => {
                let status = resp.status();
                if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                    return HealthStatus::unhealthy(format!(
                        "Unauthorized (HTTP {}) — check Jellyfin API key",
                        status.as_u16()
                    ));
                }
                if !status.is_success() {
                    return HealthStatus::unhealthy(format!("HTTP {status}"));
                }

                let body = match resp.bytes().await {
                    Ok(b) => b,
                    Err(err) => return HealthStatus::unhealthy(err.to_string()),
                };

                let info = serde_json::from_slice::<JellyfinSystemInfo>(&body).ok();
                let name = info
                    .as_ref()
                    .and_then(|i| i.server_name.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let version = info
                    .as_ref()
                    .and_then(|i| i.version.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());

                let detail = match (name, version) {
                    (Some(n), Some(v)) => format!("Connected ({n} v{v})"),
                    (Some(n), None) => format!("Connected ({n})"),
                    (None, Some(v)) => format!("Connected (v{v})"),
                    (None, None) => "Connected".to_string(),
                };
                HealthStatus::healthy(detail)
            }
            Err(err) => HealthStatus::unhealthy(err.to_string()),
        }
    }
}
