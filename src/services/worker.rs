use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::{debug, error, info, warn};

use crate::db::{blocklist, downloads, media, requests as db_requests, users};
use crate::services::{importer, monitor, notifications, requests as request_service};
use crate::state::AppState;

const MISSING_TORRENT_GRACE_SECONDS: i64 = 60;
const INITIAL_METADATA_REFRESH_DELAY_SECONDS: u64 = 60;
const INITIAL_EPISODE_SEARCH_DELAY_SECONDS: u64 = 90;
const SESSION_CLEANUP_INTERVAL_SECONDS: u64 = 6 * 3600;
const INITIAL_SESSION_CLEANUP_DELAY_SECONDS: u64 = 120;
const MAX_AUTO_RETRIES_PER_TARGET: i64 = 3;

pub fn spawn_background_worker(
    state: AppState,
    shutdown_rx: watch::Receiver<bool>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let qbit_fut = run_qbittorrent_loop(state.clone(), shutdown_rx.clone());
        let monitor_fut = run_tv_monitor_loop(state.clone(), shutdown_rx.clone());
        let maintenance_fut = run_maintenance_loop(state, shutdown_rx);
        tokio::join!(qbit_fut, monitor_fut, maintenance_fut);
    })
}

async fn run_maintenance_loop(state: AppState, mut shutdown_rx: watch::Receiver<bool>) {
    let mut interval = tokio::time::interval_at(
        Instant::now() + Duration::from_secs(INITIAL_SESSION_CLEANUP_DELAY_SECONDS),
        Duration::from_secs(SESSION_CLEANUP_INTERVAL_SECONDS),
    );
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        if *shutdown_rx.borrow() {
            break;
        }
        tokio::select! {
            _ = interval.tick() => {
                if let Err(err) = purge_expired_auth_records(&state).await {
                    warn!(error = %err, "Error purging expired sessions/OIDC states");
                }
            }
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
        }
    }
}

pub async fn purge_expired_auth_records(state: &AppState) -> anyhow::Result<(u64, u64)> {
    let sessions = users::purge_expired_sessions(&state.db).await?;
    let oidc_states = users::purge_expired_oidc_states(&state.db).await?;
    if sessions > 0 || oidc_states > 0 {
        info!(
            sessions_purged = sessions,
            oidc_states_purged = oidc_states,
            "Purged expired authentication records"
        );
    }
    Ok((sessions, oidc_states))
}

async fn run_qbittorrent_loop(state: AppState, mut shutdown_rx: watch::Receiver<bool>) {
    let interval_secs = state
        .config
        .downloads
        .qbittorrent
        .poll_interval_seconds
        .max(5);
    info!(
        interval_secs,
        "Background qBittorrent poller & importer started"
    );

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(interval_secs)) => {}
            _ = state.worker_notify.notified() => {
                debug!("Background worker woken immediately");
            }
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
        }

        if *shutdown_rx.borrow() {
            break;
        }

        if let Err(err) = sync_downloads_once(&state).await {
            warn!(error = %err, "Error during qBittorrent download sync");
        }
    }

    info!("Background qBittorrent poller & importer stopped cleanly");
}

async fn run_tv_monitor_loop(state: AppState, mut shutdown_rx: watch::Receiver<bool>) {
    if !state.config.monitoring.enabled {
        info!("Background TV episode monitor is disabled in config.toml");
        return;
    }

    let refresh_mins = state
        .config
        .monitoring
        .metadata_refresh_interval_minutes
        .max(1);
    let search_mins = state
        .config
        .monitoring
        .episode_search_interval_minutes
        .max(1);

    let mut metadata_interval = tokio::time::interval_at(
        Instant::now() + Duration::from_secs(INITIAL_METADATA_REFRESH_DELAY_SECONDS),
        Duration::from_secs(refresh_mins * 60),
    );
    metadata_interval.set_missed_tick_behavior(MissedTickBehavior::Delay);

    let mut search_interval = tokio::time::interval_at(
        Instant::now() + Duration::from_secs(INITIAL_EPISODE_SEARCH_DELAY_SECONDS),
        Duration::from_secs(search_mins * 60),
    );
    search_interval.set_missed_tick_behavior(MissedTickBehavior::Delay);

    info!(
        metadata_refresh_minutes = refresh_mins,
        episode_search_minutes = search_mins,
        air_date_delay_days = state.config.monitoring.air_date_delay_days,
        "Background TV episode monitor started"
    );

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        tokio::select! {
            _ = metadata_interval.tick() => {
                if let Err(err) = monitor::refresh_tv_metadata_once(&state).await {
                    warn!(error = %err, "Error during background TV metadata refresh");
                }
                if let Err(err) = monitor::refresh_movie_metadata_once(&state).await {
                    warn!(error = %err, "Error during background movie metadata refresh");
                }
            }
            _ = search_interval.tick() => {
                if let Err(err) = monitor::search_wanted_episodes_once(&state).await {
                    warn!(error = %err, "Error during background TV wanted-episode search");
                }
                if let Err(err) = monitor::search_wanted_movies_once(&state).await {
                    warn!(error = %err, "Error during background movie release search");
                }
            }
            _ = state.monitor_notify.notified() => {
                debug!("Background monitor woken immediately for wanted search");
                if let Err(err) = monitor::search_wanted_episodes_once(&state).await {
                    warn!(error = %err, "Error during triggered TV wanted-episode search");
                }
                if let Err(err) = monitor::search_wanted_movies_once(&state).await {
                    warn!(error = %err, "Error during triggered movie release search");
                }
            }
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
        }
    }

    info!("Background TV episode monitor stopped cleanly");
}

pub async fn sync_downloads_once(state: &AppState) -> anyhow::Result<()> {
    sync_downloads_once_with_grace(state, MISSING_TORRENT_GRACE_SECONDS).await
}

pub async fn sync_downloads_once_with_grace(
    state: &AppState,
    missing_grace_seconds: i64,
) -> anyhow::Result<()> {
    sync_downloads_once_at(state, missing_grace_seconds, Utc::now()).await
}

pub async fn sync_downloads_once_at(
    state: &AppState,
    missing_grace_seconds: i64,
    now: DateTime<Utc>,
) -> anyhow::Result<()> {
    if !state.qbittorrent.is_configured() {
        return Ok(());
    }

    let active = downloads::list_active(&state.db).await?;
    if active.is_empty() {
        return Ok(());
    }

    let torrents = state.qbittorrent.list_torrents(None, None).await?;
    let qbit_cfg = &state.config.downloads.qbittorrent;

    for dl in active {
        let matched = torrents.iter().find(|t| {
            t.has_tag(&dl.tag)
                || dl
                    .info_hash
                    .as_deref()
                    .is_some_and(|h| t.hash.eq_ignore_ascii_case(h))
        });

        let Some(torrent) = matched else {
            if matches!(dl.status.as_str(), "queued" | "downloading") {
                let age_secs = DateTime::parse_from_rfc3339(&dl.created_at)
                    .map(|dt| (now - dt.with_timezone(&Utc)).num_seconds())
                    .unwrap_or(missing_grace_seconds);

                if age_secs >= missing_grace_seconds {
                    warn!(
                        download_id = dl.id,
                        tag = %dl.tag,
                        title = %dl.title,
                        "Tracked download missing from qBittorrent; marking failed"
                    );
                    let missing_reason = "Torrent not found in qBittorrent (it may have failed to add or been removed from the client)";
                    downloads::update_status(&state.db, dl.id, "failed", Some(missing_reason))
                        .await?;

                    reconcile_failed_download_media(&state.db, &dl).await?;
                    notifications::notify_download_failed(state, &dl, missing_reason).await;
                }
            }
            continue;
        };

        let content_path = if !torrent.content_path.trim().is_empty() {
            Some(torrent.content_path.as_str())
        } else if !torrent.save_path.trim().is_empty() {
            Some(torrent.save_path.as_str())
        } else {
            None
        };

        let next_status = if torrent.is_completed() {
            "completed"
        } else {
            "downloading"
        };

        let mut next_stalled_since: Option<String> = None;
        let mut recovery_reason: Option<String> = None;

        if next_status == "downloading" {
            if torrent.is_errored() {
                recovery_reason = Some(format!(
                    "Auto-blocklisted: qBittorrent reported state '{}'",
                    torrent.state
                ));
            } else if qbit_cfg.stalled_timeout_minutes > 0 && torrent.is_stalled() {
                let progress_advanced = torrent.progress > dl.progress + 0.0001;
                let stall_start = if progress_advanced {
                    now
                } else {
                    dl.stalled_since
                        .as_deref()
                        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                        .map(|dt| dt.with_timezone(&Utc))
                        .unwrap_or(now)
                };
                let stalled_secs = (now - stall_start).num_seconds();
                let timeout_secs = (qbit_cfg.stalled_timeout_minutes as i64).saturating_mul(60);
                if stalled_secs >= timeout_secs {
                    recovery_reason = Some(format!(
                        "Auto-blocklisted: stalled in '{}' for {}+ min",
                        torrent.state, qbit_cfg.stalled_timeout_minutes
                    ));
                } else {
                    next_stalled_since = Some(stall_start.to_rfc3339());
                }
            }
        }

        downloads::update_progress_with_stall(
            &state.db,
            dl.id,
            Some(&torrent.hash.to_ascii_lowercase()),
            &torrent.state,
            torrent.progress,
            torrent.dlspeed,
            torrent.eta,
            content_path,
            next_status,
            next_stalled_since.as_deref(),
        )
        .await?;

        if let Some(reason) = recovery_reason {
            handle_stalled_or_errored_download(state, &dl, &reason).await?;
            continue;
        }

        if next_status == "completed"
            && qbit_cfg.auto_import
            && let Some(updated) = downloads::find_by_id(&state.db, dl.id).await?
        {
            match importer::import_download(&state.db, &state.config.media, &updated).await {
                Ok(summary) => {
                    info!(
                        download_id = dl.id,
                        files = summary.files_imported,
                        "Auto-import completed"
                    );
                    notifications::notify_media_available(state, &updated, &summary).await;
                }
                Err(err) => {
                    error!(download_id = dl.id, error = %err, "Auto-import failed");
                    notifications::notify_download_failed(state, &updated, &err.to_string()).await;
                }
            }
        }
    }

    Ok(())
}

async fn count_auto_retries_for_download(
    state: &AppState,
    dl: &downloads::Download,
) -> anyhow::Result<i64> {
    if dl.media_type == "movie"
        && let Some(movie_id) = dl.movie_id
    {
        return blocklist::count_auto_blocklisted_for_movie(&state.db, movie_id).await;
    }
    if dl.media_type == "tv"
        && let Some(tv_show_id) = dl.tv_show_id
    {
        return blocklist::count_auto_blocklisted_for_tv(
            &state.db,
            tv_show_id,
            dl.season_number,
            dl.episode_number,
        )
        .await;
    }
    Ok(0)
}

async fn handle_stalled_or_errored_download(
    state: &AppState,
    dl: &downloads::Download,
    reason: &str,
) -> anyhow::Result<()> {
    let qbit_cfg = &state.config.downloads.qbittorrent;
    let prior_auto_retries = count_auto_retries_for_download(state, dl)
        .await
        .unwrap_or(0);

    if qbit_cfg.auto_retry_failed && prior_auto_retries < MAX_AUTO_RETRIES_PER_TARGET {
        warn!(
            download_id = dl.id,
            title = %dl.title,
            prior_auto_retries,
            reason,
            "Auto-blocklisting and retrying failed/stalled download"
        );
        match request_service::blocklist_and_retry_download(state, dl.id, reason).await {
            Ok(Some(replacement)) => {
                info!(
                    old_download_id = dl.id,
                    new_download_id = replacement.id,
                    new_title = %replacement.title,
                    "Grabbed replacement release after auto-blocklist"
                );
            }
            Ok(None) => {
                warn!(
                    download_id = dl.id,
                    "No alternative non-blocklisted release found after auto-blocklist"
                );
                notifications::notify_download_failed(state, dl, reason).await;
            }
            Err(err) => {
                warn!(
                    download_id = dl.id,
                    error = %err,
                    "Auto-retry failed after blocklisting download"
                );
                notifications::notify_download_failed(state, dl, reason).await;
            }
        }
    } else {
        warn!(
            download_id = dl.id,
            title = %dl.title,
            prior_auto_retries,
            auto_retry = qbit_cfg.auto_retry_failed,
            reason,
            "Marking failed/stalled download without auto-retry"
        );
        downloads::update_status(&state.db, dl.id, "failed", Some(reason)).await?;
        reconcile_failed_download_media(&state.db, dl).await?;
        notifications::notify_download_failed(state, dl, reason).await;
    }

    Ok(())
}

pub async fn reconcile_failed_download_media(
    db: &sqlx::SqlitePool,
    dl: &downloads::Download,
) -> anyhow::Result<()> {
    if let Some(movie_id) = dl.movie_id
        && let Some(movie) = media::find_movie_by_id(db, movie_id).await?
        && movie.status == "downloading"
    {
        media::update_movie_status(db, movie_id, "failed", None).await?;
        db_requests::sync_movie_requests_status(db, movie_id, "failed").await?;
    }
    if let (Some(tv_show_id), Some(season_number)) = (dl.tv_show_id, dl.season_number) {
        media::revert_season_episodes_downloading(db, tv_show_id, season_number, dl.episode_number)
            .await?;
        db_requests::sync_tv_requests_status(db, tv_show_id).await?;
    }
    Ok(())
}
