use std::fmt;
use std::time::Duration;

use anyhow::{Context, bail};
use reqwest::header::ACCEPT;
use reqwest::{Client, RequestBuilder};
use serde::{Deserialize, Serialize};

use crate::config::{DEFAULT_NTFY_URL, NtfyConfig};
use crate::integrations::HealthStatus;
use crate::integrations::transport::ResolvedEndpoint;

#[derive(Clone)]
pub struct NtfyClient {
    http: Client,
    endpoint: ResolvedEndpoint,
    config: NtfyConfig,
}

impl fmt::Debug for NtfyClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NtfyClient")
            .field("enabled", &self.config.enabled)
            .field("target", &self.endpoint.display_target)
            .field("topic", &self.config.topic)
            .field("auth", &self.auth_mode())
            .field("priority", &self.config.priority)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct NtfyPayload {
    pub title: String,
    pub message: String,
    pub priority: Option<u8>,
    pub tags: Vec<String>,
    pub click: Option<String>,
    pub attach: Option<String>,
}

#[derive(Debug, Serialize)]
struct NtfyPublishRequest {
    topic: String,
    title: String,
    message: String,
    priority: u8,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    click: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attach: Option<String>,
}

#[derive(Debug, Deserialize)]
struct NtfyHealthResponse {
    healthy: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct NtfyErrorResponse {
    error: Option<String>,
}

impl NtfyClient {
    pub fn new(config: NtfyConfig) -> anyhow::Result<Self> {
        let endpoint = ResolvedEndpoint::resolve(
            &config.url,
            config.unix_socket.as_deref(),
            &[DEFAULT_NTFY_URL],
        )
        .context("invalid ntfy endpoint configuration")?;
        let builder = Client::builder()
            .timeout(Duration::from_secs(config.timeout_seconds))
            .user_agent("mediarr/0.1");
        let http = endpoint
            .apply_to_builder(builder)?
            .build()
            .context("failed to build ntfy HTTP client")?;
        Ok(Self {
            http,
            endpoint,
            config,
        })
    }

    pub fn is_enabled(&self) -> bool {
        self.config.enabled && self.endpoint.is_configured() && !self.config.topic.trim().is_empty()
    }

    pub fn config(&self) -> &NtfyConfig {
        &self.config
    }

    pub fn display_target(&self) -> &str {
        &self.endpoint.display_target
    }

    pub fn auth_mode(&self) -> &'static str {
        if !self.config.token.trim().is_empty() {
            "token"
        } else if !self.config.username.trim().is_empty() {
            "basic"
        } else {
            "none"
        }
    }

    fn apply_auth(&self, req: RequestBuilder) -> RequestBuilder {
        let req = self.endpoint.apply_default_headers(req);
        let token = self.config.token.trim();
        if !token.is_empty() {
            return req.bearer_auth(token);
        }
        let username = self.config.username.trim();
        if !username.is_empty() {
            return req.basic_auth(username, Some(self.config.password.as_str()));
        }
        req
    }

    pub async fn send(&self, payload: NtfyPayload) -> anyhow::Result<()> {
        if !self.is_enabled() {
            bail!("ntfy notifications are not enabled or configured in config.toml");
        }

        let url = self.endpoint.url_for_path("/");

        let mut tags = Vec::new();
        for tag in payload
            .tags
            .into_iter()
            .chain(self.config.tags.iter().cloned())
        {
            let trimmed = tag.trim();
            if !trimmed.is_empty() && !tags.iter().any(|existing: &String| existing == trimmed) {
                tags.push(trimmed.to_string());
            }
        }

        let body = NtfyPublishRequest {
            topic: self.config.topic.trim().to_string(),
            title: payload.title,
            message: payload.message,
            priority: payload.priority.unwrap_or(self.config.priority).clamp(1, 5),
            tags,
            click: payload.click.filter(|u| !u.trim().is_empty()),
            attach: payload.attach.filter(|u| !u.trim().is_empty()),
        };

        let req = self
            .http
            .post(&url)
            .header(ACCEPT, "application/json")
            .json(&body);
        let resp = self.apply_auth(req).send().await.with_context(|| {
            format!(
                "failed to send ntfy notification to {}",
                self.endpoint.display_target
            )
        })?;

        let status = resp.status();
        if !status.is_success() {
            let detail = resp
                .bytes()
                .await
                .ok()
                .and_then(|b| serde_json::from_slice::<NtfyErrorResponse>(&b).ok())
                .and_then(|e| e.error)
                .filter(|s| !s.trim().is_empty());

            match detail {
                Some(msg) => bail!("ntfy returned HTTP {status}: {msg}"),
                None => bail!("ntfy returned HTTP {status}"),
            }
        }

        Ok(())
    }

    pub async fn health_check(&self) -> HealthStatus {
        if !self.config.enabled {
            return HealthStatus::disabled("Disabled");
        }
        if !self.is_enabled() {
            return HealthStatus::unhealthy("URL or topic not configured in config.toml");
        }

        let url = self.endpoint.url_for_path("/v1/health");
        let req = self.http.get(&url).header(ACCEPT, "application/json");

        match self.apply_auth(req).send().await {
            Ok(resp) => {
                let status = resp.status();
                if !status.is_success() {
                    return HealthStatus::unhealthy(format!("HTTP {status}"));
                }

                let body = match resp.bytes().await {
                    Ok(b) => b,
                    Err(err) => return HealthStatus::unhealthy(err.to_string()),
                };

                if let Ok(health) = serde_json::from_slice::<NtfyHealthResponse>(&body)
                    && health.healthy == Some(false)
                {
                    return HealthStatus::unhealthy("ntfy server reported unhealthy");
                }

                HealthStatus::healthy(format!("Connected (topic: {})", self.config.topic.trim()))
            }
            Err(err) => HealthStatus::unhealthy(err.to_string()),
        }
    }
}
