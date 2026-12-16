use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use tokio::sync::watch;
use topcoat::asset::AssetBundle;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use mediarr::app;
use mediarr::config::Config;
use mediarr::db;
use mediarr::integrations::transport::ResolvedEndpoint;
use mediarr::server;
use mediarr::services::worker;
use mediarr::state::AppState;

const VERSION: &str = env!("CARGO_PKG_VERSION");

enum CliAction {
    Serve,
    CheckConfig,
    Healthcheck,
    Version,
    Help,
}

struct CliArgs {
    action: CliAction,
    config_path: Option<PathBuf>,
    assets_dir: Option<PathBuf>,
}

fn parse_args() -> anyhow::Result<CliArgs> {
    let mut action = CliAction::Serve;
    let mut config_path: Option<PathBuf> = None;
    let mut assets_dir: Option<PathBuf> = None;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                action = CliAction::Help;
            }
            "-V" | "--version" => {
                action = CliAction::Version;
            }
            "--check-config" => {
                action = CliAction::CheckConfig;
            }
            "healthcheck" => {
                action = CliAction::Healthcheck;
            }
            "-c" | "--config" => {
                let value = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("missing path after {arg}"))?;
                config_path = Some(PathBuf::from(value));
            }
            "--assets-dir" => {
                let value = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("missing directory after {arg}"))?;
                assets_dir = Some(PathBuf::from(value));
            }
            other if other.starts_with("--config=") => {
                config_path = Some(PathBuf::from(&other["--config=".len()..]));
            }
            other if other.starts_with("--assets-dir=") => {
                assets_dir = Some(PathBuf::from(&other["--assets-dir=".len()..]));
            }
            other => {
                bail!("unknown argument: {other}\nRun `mediarr --help` for usage.");
            }
        }
    }

    Ok(CliArgs {
        action,
        config_path,
        assets_dir,
    })
}

fn print_help() {
    println!(
        "Mediarr {VERSION} — self-hosted media manager and request portal\n\
         \n\
         USAGE:\n\
           mediarr [OPTIONS] [COMMAND]\n\
         \n\
         COMMANDS:\n\
           healthcheck              Probe the running server's /healthz endpoint and exit 0/1\n\
         \n\
         OPTIONS:\n\
           -c, --config <PATH>      Path to config.toml (overrides MEDIARR_CONFIG)\n\
               --assets-dir <DIR>   Path to bundled Topcoat assets (overrides MEDIARR_ASSETS_DIR)\n\
               --check-config       Validate configuration, print warnings, and exit\n\
           -V, --version            Print version and exit\n\
           -h, --help               Print this help message and exit"
    );
}

fn resolve_config_path(cli_path: Option<PathBuf>) -> PathBuf {
    cli_path
        .or_else(|| std::env::var("MEDIARR_CONFIG").ok().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("config.toml"))
}

fn load_assets(cli_assets_dir: Option<&Path>) -> Option<AssetBundle> {
    if let Some(dir) = cli_assets_dir {
        return match AssetBundle::load_dir(dir) {
            Ok(bundle) => {
                info!(dir = %dir.display(), "Loaded Topcoat asset bundle");
                Some(bundle)
            }
            Err(err) => {
                warn!(dir = %dir.display(), error = %err, "Failed to load Topcoat asset bundle from --assets-dir");
                None
            }
        };
    }

    if let Ok(env_dir) = std::env::var("MEDIARR_ASSETS_DIR")
        && !env_dir.trim().is_empty()
    {
        let dir = PathBuf::from(env_dir);
        return match AssetBundle::load_dir(&dir) {
            Ok(bundle) => {
                info!(dir = %dir.display(), "Loaded Topcoat asset bundle from MEDIARR_ASSETS_DIR");
                Some(bundle)
            }
            Err(err) => {
                warn!(dir = %dir.display(), error = %err, "Failed to load Topcoat asset bundle from MEDIARR_ASSETS_DIR");
                None
            }
        };
    }

    if let Ok(bundle) = AssetBundle::load() {
        info!(dir = %bundle.dir().display(), "Loaded Topcoat asset bundle");
        return Some(bundle);
    }

    // FHS / NixOS fallback: <prefix>/bin/mediarr -> <prefix>/share/mediarr/assets
    if let Ok(exe) = std::env::current_exe()
        && let Some(share_dir) = exe
            .parent()
            .and_then(Path::parent)
            .map(|prefix| prefix.join("share").join("mediarr").join("assets"))
        && share_dir.join("manifest.toml").is_file()
    {
        match AssetBundle::load_dir(&share_dir) {
            Ok(bundle) => {
                info!(dir = %share_dir.display(), "Loaded Topcoat asset bundle");
                return Some(bundle);
            }
            Err(err) => {
                warn!(dir = %share_dir.display(), error = %err, "Failed to load Topcoat asset bundle");
            }
        }
    }

    warn!(
        "Topcoat asset bundle not found beside binary or in ../share/mediarr/assets; run via `topcoat dev` or bundle assets so CSS/JS are served."
    );
    None
}

async fn run_healthcheck(config: &Config) -> anyhow::Result<()> {
    let endpoint = if let Some(sock) = config.server.unix_socket_path() {
        ResolvedEndpoint::resolve("", Some(sock), &[])?
    } else {
        let host = match config.server.host.as_str() {
            "0.0.0.0" => "127.0.0.1",
            "::" | "[::]" => "[::1]",
            other => other,
        };
        let url = format!("http://{host}:{}", config.server.port);
        ResolvedEndpoint::resolve(&url, None, &[])?
    };

    let builder = reqwest::Client::builder().timeout(Duration::from_secs(5));
    let client = endpoint
        .apply_to_builder(builder)?
        .build()
        .context("failed to build healthcheck HTTP client")?;

    let url = endpoint.url_for_path("/healthz");
    let resp = client
        .get(&url)
        .send()
        .await
        .with_context(|| format!("healthcheck request to {} failed", endpoint.display_target))?;

    if !resp.status().is_success() {
        bail!(
            "healthcheck failed: HTTP {} from {}",
            resp.status(),
            endpoint.display_target
        );
    }

    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = parse_args()?;

    match cli.action {
        CliAction::Help => {
            print_help();
            return Ok(());
        }
        CliAction::Version => {
            println!("mediarr {VERSION}");
            return Ok(());
        }
        CliAction::CheckConfig => {
            let config_path = resolve_config_path(cli.config_path);
            let config = Config::load_from_path(&config_path)?;
            println!(
                "Configuration OK ({}): listen={}, db={}",
                config_path.display(),
                config.server.listen_display(),
                config.database.path.display(),
            );
            for warning in config.startup_warnings() {
                eprintln!("warning: {warning}");
            }
            return Ok(());
        }
        CliAction::Healthcheck => {
            let config_path = resolve_config_path(cli.config_path);
            let config = Config::load_from_path(&config_path)?;
            return run_healthcheck(&config).await;
        }
        CliAction::Serve => {}
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("mediarr=info,topcoat=info,sqlx=warn")),
        )
        .init();

    let config_path = resolve_config_path(cli.config_path);
    let config = Config::load_from_path(&config_path)?;
    info!(
        version = VERSION,
        config = %config_path.display(),
        listen = %config.server.listen_display(),
        database = %config.database.path.display(),
        "Starting Mediarr"
    );

    for warning in config.startup_warnings() {
        warn!("{warning}");
    }

    let server_config = config.server.clone();
    let pool = db::connect(&config.database.path).await?;
    let state = AppState::new(config, pool)?;

    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    // Spawn background qBittorrent poller & post-download importer
    let worker_handle = worker::spawn_background_worker(state.clone(), shutdown_rx);

    let assets = load_assets(cli.assets_dir.as_deref());
    let router = app::build_router(state, assets);

    let serve_result = server::serve_until(&server_config, router, async {
        server::shutdown_signal().await;
        let _ = shutdown_tx.send(true);
    })
    .await;

    // Ensure the background worker is signalled even if `serve_until` returned early with an error
    let _ = shutdown_tx.send(true);

    match tokio::time::timeout(Duration::from_secs(15), worker_handle).await {
        Ok(Ok(())) => {}
        Ok(Err(err)) => warn!(error = %err, "Background worker task panicked during shutdown"),
        Err(_) => warn!("Timed out waiting for background worker to finish during shutdown"),
    }

    serve_result?;
    info!("Mediarr shut down cleanly");
    Ok(())
}
