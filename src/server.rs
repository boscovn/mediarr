use std::future::Future;
use std::net::SocketAddr;
#[cfg(unix)]
use std::path::{Path, PathBuf};

use anyhow::Context;
#[cfg(not(unix))]
use anyhow::bail;
use tokio::net::TcpListener;
use topcoat::router::Router;
use tracing::info;

use crate::config::ServerConfig;

#[cfg(unix)]
#[derive(Debug)]
pub struct UnixSocketGuard {
    path: PathBuf,
}

#[cfg(unix)]
impl UnixSocketGuard {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(unix)]
impl Drop for UnixSocketGuard {
    fn drop(&mut self) {
        if let Err(err) = std::fs::remove_file(&self.path)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(
                path = %self.path.display(),
                error = %err,
                "failed to remove Unix domain socket on shutdown"
            );
        }
    }
}

/// Binds a Tokio `UnixListener` at `path`, safely removing a stale socket file if present,
/// optionally applying Unix file permissions (`mode`), and returning a guard that removes
/// the socket file on drop.
#[cfg(unix)]
pub fn bind_unix_listener(
    path: &Path,
    mode: Option<u32>,
) -> anyhow::Result<(tokio::net::UnixListener, UnixSocketGuard)> {
    use std::io::ErrorKind;
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).with_context(|| {
            format!(
                "failed to create parent directory for Unix domain socket {}",
                path.display()
            )
        })?;
    }

    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if !meta.file_type().is_socket() {
                anyhow::bail!(
                    "refusing to bind Unix domain socket at {}: path already exists and is not a socket",
                    path.display()
                );
            }
            match std::os::unix::net::UnixStream::connect(path) {
                Ok(_) => {
                    anyhow::bail!(
                        "Unix domain socket {} is already in use by another process",
                        path.display()
                    );
                }
                Err(err)
                    if matches!(
                        err.kind(),
                        ErrorKind::ConnectionRefused | ErrorKind::NotFound
                    ) =>
                {
                    std::fs::remove_file(path).with_context(|| {
                        format!(
                            "failed to remove stale Unix domain socket {}",
                            path.display()
                        )
                    })?;
                }
                Err(err) => {
                    return Err(err).with_context(|| {
                        format!(
                            "failed to probe existing Unix domain socket {}",
                            path.display()
                        )
                    });
                }
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => {
            return Err(err).with_context(|| {
                format!(
                    "failed to inspect Unix domain socket path {}",
                    path.display()
                )
            });
        }
    }

    let listener = tokio::net::UnixListener::bind(path)
        .with_context(|| format!("failed to bind Mediarr Unix socket at {}", path.display()))?;
    let guard = UnixSocketGuard {
        path: path.to_path_buf(),
    };

    if let Some(mode) = mode {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).with_context(
            || {
                format!(
                    "failed to set permissions {:04o} on Unix domain socket {}",
                    mode,
                    path.display()
                )
            },
        )?;
    }

    Ok((listener, guard))
}

/// Resolves when the process receives `SIGINT` (Ctrl+C) or `SIGTERM` (on Unix).
pub async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %err, "failed to install Ctrl+C signal handler");
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(err) => {
                tracing::error!(error = %err, "failed to install SIGTERM signal handler");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {
            info!("Received SIGINT, initiating graceful shutdown");
        }
        () = terminate => {
            info!("Received SIGTERM, initiating graceful shutdown");
        }
    }
}

/// Serves the Mediarr Topcoat router on either the configured Unix domain socket or TCP `host:port`,
/// shutting down gracefully on `SIGINT` / `SIGTERM`.
pub async fn serve(config: &ServerConfig, router: Router) -> anyhow::Result<()> {
    serve_until(config, router, shutdown_signal()).await
}

/// Serves the Mediarr Topcoat router until `shutdown` resolves.
pub async fn serve_until<F>(
    config: &ServerConfig,
    router: Router,
    shutdown: F,
) -> anyhow::Result<()>
where
    F: Future<Output = ()>,
{
    if let Some(socket_path) = config.unix_socket_path() {
        #[cfg(unix)]
        {
            let (listener, _guard) = bind_unix_listener(socket_path, config.unix_socket_mode)?;
            info!("Mediarr listening on {}", config.listen_display());
            topcoat::serve_until(listener, router, shutdown)
                .await
                .context("Topcoat HTTP server exited with error")?;
            return Ok(());
        }
        #[cfg(not(unix))]
        {
            let _ = socket_path;
            bail!("server.unix_socket is only supported on Unix platforms");
        }
    }

    let bind_addr: SocketAddr = format!("{}:{}", config.host, config.port)
        .parse()
        .with_context(|| {
            format!(
                "invalid server.host / server.port: {}:{}",
                config.host, config.port
            )
        })?;

    let listener = TcpListener::bind(bind_addr)
        .await
        .with_context(|| format!("failed to bind Mediarr on {bind_addr}"))?;

    info!("Mediarr listening on http://{bind_addr}");
    topcoat::serve_until(listener, router, shutdown)
        .await
        .context("Topcoat HTTP server exited with error")?;
    Ok(())
}
