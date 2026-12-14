use std::sync::Arc;

use sqlx::SqlitePool;
use tokio::sync::Notify;

use crate::config::Config;
use crate::integrations::prowlarr::ProwlarrClient;
use crate::integrations::qbittorrent::QbittorrentClient;
use crate::integrations::tmdb::TmdbClient;
use crate::services::oidc::OidcClient;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: SqlitePool,
    pub tmdb: TmdbClient,
    pub prowlarr: ProwlarrClient,
    pub qbittorrent: QbittorrentClient,
    pub oidc: OidcClient,
    pub worker_notify: Arc<Notify>,
}

impl AppState {
    pub fn new(config: Config, db: SqlitePool) -> anyhow::Result<Self> {
        let tmdb = TmdbClient::new(config.metadata.tmdb.clone())?;
        let prowlarr = ProwlarrClient::new(config.indexers.prowlarr.clone())?;
        let qbittorrent = QbittorrentClient::new(config.downloads.qbittorrent.clone())?;
        let oidc = OidcClient::new(config.auth.oidc.clone())?;

        Ok(Self {
            config: Arc::new(config),
            db,
            tmdb,
            prowlarr,
            qbittorrent,
            oidc,
            worker_notify: Arc::new(Notify::new()),
        })
    }

    pub fn wake_worker(&self) {
        self.worker_notify.notify_one();
    }
}
