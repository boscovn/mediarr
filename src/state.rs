use std::sync::Arc;
use std::time::Duration;

use sqlx::SqlitePool;
use tokio::sync::Notify;

use crate::config::Config;
use crate::integrations::jellyfin::JellyfinClient;
use crate::integrations::ntfy::NtfyClient;
use crate::integrations::prowlarr::ProwlarrClient;
use crate::integrations::qbittorrent::QbittorrentClient;
use crate::integrations::tmdb::TmdbClient;
use crate::services::oidc::OidcClient;
use crate::services::rate_limit::AuthRateLimiter;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: SqlitePool,
    pub tmdb: TmdbClient,
    pub prowlarr: ProwlarrClient,
    pub qbittorrent: QbittorrentClient,
    pub oidc: OidcClient,
    pub ntfy: NtfyClient,
    pub jellyfin: JellyfinClient,
    pub auth_rate_limiter: Arc<AuthRateLimiter>,
    pub worker_notify: Arc<Notify>,
    pub monitor_notify: Arc<Notify>,
    pub flash_key: [u8; 32],
}

impl AppState {
    pub fn new(config: Config, db: SqlitePool) -> anyhow::Result<Self> {
        let tmdb = TmdbClient::new(config.metadata.tmdb.clone())?;
        let prowlarr = ProwlarrClient::new(config.indexers.prowlarr.clone())?;
        let qbittorrent = QbittorrentClient::new(config.downloads.qbittorrent.clone())?;
        let oidc = OidcClient::new(config.auth.oidc.clone())?;
        let ntfy = NtfyClient::new(config.notifications.ntfy.clone())?;
        let jellyfin = JellyfinClient::new(config.notifications.jellyfin.clone())?;
        let auth_rate_limiter = Arc::new(AuthRateLimiter::new(
            config.auth.login_rate_limit_attempts,
            Duration::from_secs(config.auth.login_rate_limit_window_seconds),
        ));
        let mut flash_key = [0u8; 32];
        getrandom::fill(&mut flash_key)
            .map_err(|e| anyhow::anyhow!("failed to generate flash signing key: {e}"))?;

        Ok(Self {
            config: Arc::new(config),
            db,
            tmdb,
            prowlarr,
            qbittorrent,
            oidc,
            ntfy,
            jellyfin,
            auth_rate_limiter,
            worker_notify: Arc::new(Notify::new()),
            monitor_notify: Arc::new(Notify::new()),
            flash_key,
        })
    }

    pub fn wake_worker(&self) {
        self.worker_notify.notify_one();
    }

    pub fn wake_tv_monitor(&self) {
        self.monitor_notify.notify_one();
    }
}
