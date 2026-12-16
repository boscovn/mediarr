use tracing::{info, warn};

use crate::db::downloads::Download;
use crate::db::media::{self, Movie, TvShow};
use crate::db::requests::{EpisodeRef, MediaRequest};
use crate::db::users::{self, User};
use crate::integrations::ntfy::NtfyPayload;
use crate::services::importer::ImportSummary;
use crate::services::scorer::format_bytes;
use crate::state::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationEvent {
    RequestCreated,
    RequestApproved,
    RequestDeclined,
    DownloadGrabbed,
    MediaAvailable,
    DownloadFailed,
}

impl NotificationEvent {
    pub fn is_enabled(self, state: &AppState) -> bool {
        if !state.ntfy.is_enabled() {
            return false;
        }
        let events = &state.config.notifications.ntfy.events;
        match self {
            Self::RequestCreated => events.request_created,
            Self::RequestApproved => events.request_approved,
            Self::RequestDeclined => events.request_declined,
            Self::DownloadGrabbed => events.download_grabbed,
            Self::MediaAvailable => events.media_available,
            Self::DownloadFailed => events.download_failed,
        }
    }
}

pub async fn send_test(state: &AppState, triggered_by: &str) -> anyhow::Result<()> {
    state
        .ntfy
        .send(NtfyPayload {
            title: "Mediarr Test Notification".to_string(),
            message: format!(
                "Push notifications via ntfy are configured and working (triggered by {triggered_by})."
            ),
            priority: None,
            tags: vec!["bell".to_string()],
            click: app_url(state, "/admin/status"),
            attach: None,
        })
        .await
}

pub async fn trigger_jellyfin_refresh(state: &AppState) -> anyhow::Result<()> {
    state.jellyfin.refresh_library().await
}

pub async fn notify_movie_requested(
    state: &AppState,
    movie: &Movie,
    requester: &User,
    auto_approved: bool,
    note: Option<&str>,
) {
    if !NotificationEvent::RequestCreated.is_enabled(state) {
        return;
    }

    let label = format_title_with_year(&movie.title, movie.year);
    let (title, status_label, click_path) = if auto_approved {
        (
            format!("Movie Requested: {label}"),
            "auto-approved",
            format!("/movie/{}", movie.tmdb_id),
        )
    } else {
        (
            format!("New Movie Request: {label}"),
            "pending approval",
            "/requests".to_string(),
        )
    };

    let mut message = format!("Requested by {} ({status_label}).", requester.username);
    if let Some(note) = note.map(str::trim).filter(|s| !s.is_empty()) {
        message.push_str(&format!("\nNote: {note}"));
    }

    dispatch(
        state,
        "request_created",
        NtfyPayload {
            title,
            message,
            priority: None,
            tags: vec!["clapper".to_string()],
            click: app_url(state, &click_path),
            attach: state.tmdb.poster_url(movie.poster_path.as_deref(), "w342"),
        },
    )
    .await;
}

pub async fn notify_tv_requested(
    state: &AppState,
    show: &TvShow,
    requester: &User,
    seasons: &[i32],
    episodes: &[EpisodeRef],
    auto_approved: bool,
    note: Option<&str>,
) {
    if !NotificationEvent::RequestCreated.is_enabled(state) {
        return;
    }

    let label = format_title_with_year(&show.title, show.year);
    let selection = format_tv_selection(seasons, episodes);
    let (title, status_label, click_path) = if auto_approved {
        (
            format!("Series Requested: {label}"),
            "auto-approved",
            format!("/tv/{}", show.tmdb_id),
        )
    } else {
        (
            format!("New Series Request: {label}"),
            "pending approval",
            "/requests".to_string(),
        )
    };

    let mut message = if selection.is_empty() {
        format!("Requested by {} ({status_label}).", requester.username)
    } else {
        format!(
            "Requested by {} ({selection} · {status_label}).",
            requester.username
        )
    };
    if let Some(note) = note.map(str::trim).filter(|s| !s.is_empty()) {
        message.push_str(&format!("\nNote: {note}"));
    }

    dispatch(
        state,
        "request_created",
        NtfyPayload {
            title,
            message,
            priority: None,
            tags: vec!["tv".to_string()],
            click: app_url(state, &click_path),
            attach: state.tmdb.poster_url(show.poster_path.as_deref(), "w342"),
        },
    )
    .await;
}

pub async fn notify_request_approved(state: &AppState, req: &MediaRequest, admin: &User) {
    if !NotificationEvent::RequestApproved.is_enabled(state) {
        return;
    }

    let media_info = resolve_request_media(state, req).await;
    let requester = users::find_by_id(&state.db, req.user_id)
        .await
        .ok()
        .flatten()
        .map(|u| u.username);

    let seasons = req.parsed_seasons();
    let episodes = req.parsed_episodes();
    let selection = format_tv_selection(&seasons, &episodes);

    let mut details = vec![format!("Approved by {}", admin.username)];
    if let Some(requester) = requester {
        details.push(format!("Requested by {requester}"));
    }
    if !selection.is_empty() {
        details.push(selection);
    }

    dispatch(
        state,
        "request_approved",
        NtfyPayload {
            title: format!("Request Approved: {}", media_info.label),
            message: details.join(" · "),
            priority: None,
            tags: vec!["white_check_mark".to_string()],
            click: app_url(state, &media_info.click_path),
            attach: media_info.poster_url,
        },
    )
    .await;
}

pub async fn notify_request_declined(
    state: &AppState,
    req: &MediaRequest,
    admin: &User,
    note: Option<&str>,
) {
    if !NotificationEvent::RequestDeclined.is_enabled(state) {
        return;
    }

    let media_info = resolve_request_media(state, req).await;
    let requester = users::find_by_id(&state.db, req.user_id)
        .await
        .ok()
        .flatten()
        .map(|u| u.username);

    let mut message = match requester {
        Some(user) => format!("Declined by {} (requested by {user}).", admin.username),
        None => format!("Declined by {}.", admin.username),
    };
    if let Some(note) = note.map(str::trim).filter(|s| !s.is_empty()) {
        message.push_str(&format!("\nReason: {note}"));
    }

    dispatch(
        state,
        "request_declined",
        NtfyPayload {
            title: format!("Request Declined: {}", media_info.label),
            message,
            priority: None,
            tags: vec!["x".to_string()],
            click: app_url(state, "/requests"),
            attach: media_info.poster_url,
        },
    )
    .await;
}

pub async fn notify_download_grabbed(state: &AppState, dl: &Download) {
    if !NotificationEvent::DownloadGrabbed.is_enabled(state) {
        return;
    }

    let media_info = resolve_download_media(state, dl).await;
    let mut meta = Vec::new();
    if !dl.indexer_name.trim().is_empty() {
        meta.push(format!("Indexer: {}", dl.indexer_name.trim()));
    }
    if dl.size_bytes > 0 {
        meta.push(format!("Size: {}", format_bytes(dl.size_bytes)));
    }

    let message = if meta.is_empty() {
        dl.title.clone()
    } else {
        format!("{}\n{}", dl.title, meta.join(" · "))
    };

    dispatch(
        state,
        "download_grabbed",
        NtfyPayload {
            title: format!("Download Grabbed: {}", media_info.label),
            message,
            priority: None,
            tags: vec!["inbox_tray".to_string()],
            click: app_url(state, "/activity"),
            attach: media_info.poster_url,
        },
    )
    .await;
}

pub async fn notify_media_available(state: &AppState, dl: &Download, summary: &ImportSummary) {
    let jellyfin_fut = async {
        if !state.jellyfin.is_enabled() {
            return;
        }
        match state
            .jellyfin
            .notify_imported(
                &state.config.media,
                &dl.media_type,
                &summary.destination_paths,
            )
            .await
        {
            Ok(()) => {
                info!(
                    download_id = dl.id,
                    media_type = %dl.media_type,
                    files = summary.destination_paths.len(),
                    mode = state.config.notifications.jellyfin.update_mode.as_str(),
                    "Notified Jellyfin of imported media"
                );
            }
            Err(err) => {
                warn!(
                    download_id = dl.id,
                    media_type = %dl.media_type,
                    error = %err,
                    "Failed to notify Jellyfin of imported media"
                );
            }
        }
    };

    let ntfy_fut = async {
        if !NotificationEvent::MediaAvailable.is_enabled(state) {
            return;
        }

        let media_info = resolve_download_media(state, dl).await;
        let (message, tag) = if dl.media_type == "movie" {
            (
                "Imported and ready to watch in your library.".to_string(),
                "popcorn",
            )
        } else {
            let count = summary.files_imported;
            let plural = if count == 1 { "" } else { "s" };
            (
                format!("Imported {count} episode file{plural} into your library."),
                "tv",
            )
        };

        dispatch(
            state,
            "media_available",
            NtfyPayload {
                title: format!("Available: {}", media_info.label),
                message,
                priority: None,
                tags: vec![tag.to_string()],
                click: app_url(state, &media_info.click_path),
                attach: media_info.poster_url,
            },
        )
        .await;
    };

    tokio::join!(jellyfin_fut, ntfy_fut);
}

pub async fn notify_download_failed(state: &AppState, dl: &Download, reason: &str) {
    if !NotificationEvent::DownloadFailed.is_enabled(state) {
        return;
    }

    let media_info = resolve_download_media(state, dl).await;
    let message = format!("{}\nError: {}", dl.title, reason.trim());

    dispatch(
        state,
        "download_failed",
        NtfyPayload {
            title: format!("Download Failed: {}", media_info.label),
            message,
            priority: None,
            tags: vec!["warning".to_string()],
            click: app_url(state, "/activity"),
            attach: media_info.poster_url,
        },
    )
    .await;
}

async fn dispatch(state: &AppState, event: &str, payload: NtfyPayload) {
    if let Err(err) = state.ntfy.send(payload).await {
        warn!(event, error = %err, "Failed to send ntfy notification");
    }
}

struct MediaNotificationInfo {
    label: String,
    click_path: String,
    poster_url: Option<String>,
}

async fn resolve_request_media(state: &AppState, req: &MediaRequest) -> MediaNotificationInfo {
    if req.media_type == "movie" {
        if let Some(movie_id) = req.movie_id
            && let Ok(Some(movie)) = media::find_movie_by_id(&state.db, movie_id).await
        {
            return MediaNotificationInfo {
                label: format_title_with_year(&movie.title, movie.year),
                click_path: format!("/movie/{}", movie.tmdb_id),
                poster_url: state.tmdb.poster_url(movie.poster_path.as_deref(), "w342"),
            };
        }
        return MediaNotificationInfo {
            label: format!("Movie #{}", req.tmdb_id),
            click_path: format!("/movie/{}", req.tmdb_id),
            poster_url: None,
        };
    }

    if let Some(tv_show_id) = req.tv_show_id
        && let Ok(Some(show)) = media::find_tv_show_by_id(&state.db, tv_show_id).await
    {
        return MediaNotificationInfo {
            label: format_title_with_year(&show.title, show.year),
            click_path: format!("/tv/{}", show.tmdb_id),
            poster_url: state.tmdb.poster_url(show.poster_path.as_deref(), "w342"),
        };
    }

    MediaNotificationInfo {
        label: format!("Series #{}", req.tmdb_id),
        click_path: format!("/tv/{}", req.tmdb_id),
        poster_url: None,
    }
}

async fn resolve_download_media(state: &AppState, dl: &Download) -> MediaNotificationInfo {
    let scope = format_download_scope(dl.season_number, dl.episode_number);

    if dl.media_type == "movie"
        && let Some(movie_id) = dl.movie_id
        && let Ok(Some(movie)) = media::find_movie_by_id(&state.db, movie_id).await
    {
        return MediaNotificationInfo {
            label: format_title_with_year(&movie.title, movie.year),
            click_path: format!("/movie/{}", movie.tmdb_id),
            poster_url: state.tmdb.poster_url(movie.poster_path.as_deref(), "w342"),
        };
    }

    if let Some(tv_show_id) = dl.tv_show_id
        && let Ok(Some(show)) = media::find_tv_show_by_id(&state.db, tv_show_id).await
    {
        let base = format_title_with_year(&show.title, show.year);
        let label = match scope {
            Some(code) => format!("{base} {code}"),
            None => base,
        };
        return MediaNotificationInfo {
            label,
            click_path: format!("/tv/{}", show.tmdb_id),
            poster_url: state.tmdb.poster_url(show.poster_path.as_deref(), "w342"),
        };
    }

    let label = match scope {
        Some(code) => format!("{} ({code})", dl.title),
        None => dl.title.clone(),
    };
    MediaNotificationInfo {
        label,
        click_path: "/library".to_string(),
        poster_url: None,
    }
}

fn app_url(state: &AppState, path: &str) -> Option<String> {
    let base = state.config.server.base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        None
    } else {
        Some(format!("{base}{path}"))
    }
}

fn format_title_with_year(title: &str, year: Option<i32>) -> String {
    match year {
        Some(y) => format!("{title} ({y})"),
        None => title.to_string(),
    }
}

fn format_tv_selection(seasons: &[i32], episodes: &[EpisodeRef]) -> String {
    let mut parts = Vec::new();
    if !seasons.is_empty() {
        let s = seasons
            .iter()
            .map(|n| format!("S{n:02}"))
            .collect::<Vec<_>>()
            .join(", ");
        parts.push(s);
    }
    if !episodes.is_empty() {
        let e = episodes
            .iter()
            .map(EpisodeRef::code)
            .collect::<Vec<_>>()
            .join(", ");
        parts.push(e);
    }
    parts.join(" + ")
}

fn format_download_scope(season: Option<i32>, episode: Option<i32>) -> Option<String> {
    match (season, episode) {
        (Some(s), Some(e)) => Some(format!("S{s:02}E{e:02}")),
        (Some(s), None) => Some(format!("S{s:02}")),
        _ => None,
    }
}
