pub mod jellyfin;
pub mod ntfy;
pub mod prowlarr;
pub mod qbittorrent;
pub mod tmdb;
pub mod transport;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthState {
    Healthy,
    Disabled,
    Unhealthy,
}

#[derive(Debug, Clone)]
pub struct HealthStatus {
    pub ok: bool,
    pub state: HealthState,
    pub message: String,
}

impl HealthStatus {
    pub fn healthy(message: impl Into<String>) -> Self {
        Self {
            ok: true,
            state: HealthState::Healthy,
            message: message.into(),
        }
    }

    pub fn disabled(message: impl Into<String>) -> Self {
        Self {
            ok: true,
            state: HealthState::Disabled,
            message: message.into(),
        }
    }

    pub fn unhealthy(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            state: HealthState::Unhealthy,
            message: message.into(),
        }
    }
}
