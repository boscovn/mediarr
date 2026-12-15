use topcoat::asset::AssetBundle;
use tracing::warn;
use tracing_subscriber::EnvFilter;

use mediarr::app;
use mediarr::config::Config;
use mediarr::db;
use mediarr::server;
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
    let server_config = config.server.clone();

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
    server::serve(&server_config, router).await?;

    Ok(())
}
