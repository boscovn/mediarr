use std::net::SocketAddr;

use anyhow::Context;
use tokio::net::TcpListener;
use topcoat::asset::AssetBundle;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use mediarr::app;
use mediarr::config::Config;
use mediarr::db;
use mediarr::services::worker;
use mediarr::state::AppState;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("mediarr=info,topcoat=info,sqlx=warn")),
        )
        .init();

    let config = Config::load_default()?;
    let bind_addr: SocketAddr = format!("{}:{}", config.server.host, config.server.port)
        .parse()
        .with_context(|| {
            format!(
                "invalid server.host / server.port: {}:{}",
                config.server.host, config.server.port
            )
        })?;

    let pool = db::connect(&config.database.path).await?;
    let state = AppState::new(config, pool)?;

    // Spawn background qBittorrent poller & post-download importer
    let _worker_handle = worker::spawn_background_worker(state.clone());

    let assets = match AssetBundle::load() {
        Ok(bundle) => Some(bundle),
        Err(err) => {
            warn!(
                error = %err,
                "Topcoat asset bundle not found beside binary; run via `topcoat dev` or run `topcoat asset bundle` so CSS/assets are served."
            );
            None
        }
    };

    let router = app::build_router(state, assets);
    let listener = TcpListener::bind(bind_addr)
        .await
        .with_context(|| format!("failed to bind Mediarr on {bind_addr}"))?;

    info!("Mediarr listening on http://{bind_addr}");
    topcoat::serve(listener, router)
        .await
        .context("Topcoat HTTP server exited with error")?;

    Ok(())
}
