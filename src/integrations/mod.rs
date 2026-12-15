pub mod jellyfin;
pub mod ntfy;
pub mod prowlarr;
pub mod qbittorrent;
pub mod tmdb;
pub mod transport;

#[derive(Debug, Clone)]
pub struct HealthStatus {
    pub ok: bool,
    pub message: String,
}

impl HealthStatus {
    pub fn healthy(message: impl Into<String>) -> Self {
        Self {
            ok: true,
            message: message.into(),
        }
    }

    pub fn unhealthy(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            message: message.into(),
        }
    }
}
