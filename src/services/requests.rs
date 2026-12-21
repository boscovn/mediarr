use std::collections::BTreeSet;

use anyhow::{Context, bail};
use tracing::{info, warn};

use crate::db::blocklist::{self, BlocklistSet, NewBlocklistEntry};
use crate::db::downloads::{self, Download, NewDownload};
use crate::db::media::{self, UpsertEpisode, UpsertMovie, UpsertSeason, UpsertTvShow};
use crate::db::requests::{self, EpisodeRef, MediaRequest};
use crate::db::users::User;
use crate::integrations::prowlarr::TorrentPayload;
use crate::services::languages::LanguagePreference;
use crate::services::monitor;
use crate::services::notifications;
use crate::services::scorer::{
    ReleaseScoringContext, ReleaseTarget, ScoredRelease, parse_quality_label, pick_best_release,
    score_releases_with_context,
};
use crate::services::worker;
use crate::state::AppState;

#[derive(Debug, Clone)]
pub struct GrabTarget {
    pub media_type: String,
    pub movie_id: Option<i64>,
    pub tv_show_id: Option<i64>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub request_id: Option<i64>,
}

pub async fn request_movie(
    state: &AppState,
    user: &User,
    tmdb_id: i64,
    note: Option<String>,
) -> anyhow::Result<MediaRequest> {
    let details = state
        .tmdb
        .movie_details(tmdb_id)
        .await
        .context("failed to fetch movie details from TMDB")?;

    let movie = media::upsert_movie(
        &state.db,
        &UpsertMovie {
            tmdb_id: details.id,
            imdb_id: details.imdb_id(),
            title: details.title.clone(),
            original_title: details.original_title.clone(),
            original_language: details.original_language.clone(),
            overview: details.overview.clone(),
            release_date: details.release_date.clone(),
            year: details.year(),
            poster_path: details.poster_path.clone(),
            backdrop_path: details.backdrop_path.clone(),
            runtime_minutes: details.runtime,
        },
    )
    .await?;

    let auto_approve = user.can_auto_approve_movies();
    let initial_status = if movie.status == "available" {
        "available"
    } else if auto_approve {
        "approved"
    } else {
        "pending"
    };

    let req = requests::create_request(
        &state.db,
        user.id,
        "movie",
        tmdb_id,
        Some(movie.id),
        None,
        None,
        initial_status,
        note.as_deref().filter(|s| !s.trim().is_empty()),
    )
    .await?;

    if movie.status != "available" {
        media::set_movie_monitored(&state.db, movie.id, true).await?;
        notifications::notify_movie_requested(
            state,
            &movie,
            user,
            auto_approve,
            req.note.as_deref(),
        )
        .await;
    }

    if auto_approve && movie.status != "available" {
        requests::update_status(&state.db, req.id, "approved", Some(user.id), None).await?;
        if let Err(err) = auto_grab_movie(state, &movie, Some(req.id)).await {
            warn!(request_id = req.id, error = %err, "auto-grab for movie failed; request remains approved");
        }
    }

    Ok(requests::find_by_id(&state.db, req.id)
        .await?
        .unwrap_or(req))
}

pub async fn request_tv(
    state: &AppState,
    user: &User,
    tmdb_id: i64,
    season_numbers: Vec<i32>,
    note: Option<String>,
) -> anyhow::Result<MediaRequest> {
    request_tv_selection(state, user, tmdb_id, season_numbers, Vec::new(), note).await
}

pub async fn request_tv_episodes(
    state: &AppState,
    user: &User,
    tmdb_id: i64,
    episodes: Vec<EpisodeRef>,
    note: Option<String>,
) -> anyhow::Result<MediaRequest> {
    if episodes.is_empty() {
        bail!("Please select at least one episode to request");
    }
    request_tv_selection(state, user, tmdb_id, Vec::new(), episodes, note).await
}

pub async fn request_tv_selection(
    state: &AppState,
    user: &User,
    tmdb_id: i64,
    mut season_numbers: Vec<i32>,
    mut episodes: Vec<EpisodeRef>,
    note: Option<String>,
) -> anyhow::Result<MediaRequest> {
    let details = state
        .tmdb
        .tv_details(tmdb_id)
        .await
        .context("failed to fetch TV show details from TMDB")?;

    season_numbers.sort_unstable();
    season_numbers.dedup();
    episodes.sort_unstable();
    episodes.dedup();
    // Avoid duplicating individual episodes that are already covered by a full-season selection
    episodes.retain(|ep| !season_numbers.contains(&ep.season));

    if season_numbers.is_empty() && episodes.is_empty() {
        season_numbers = details
            .seasons
            .iter()
            .filter(|s| s.season_number > 0)
            .map(|s| s.season_number)
            .collect();
    }
    if season_numbers.is_empty() && episodes.is_empty() {
        bail!("Please select at least one season or episode to request");
    }

    let show = media::upsert_tv_show(
        &state.db,
        &UpsertTvShow {
            tmdb_id: details.id,
            imdb_id: details.imdb_id(),
            title: details.name.clone(),
            original_name: details.original_name.clone(),
            original_language: details.original_language.clone(),
            overview: details.overview.clone(),
            first_air_date: details.first_air_date.clone(),
            year: details.year(),
            poster_path: details.poster_path.clone(),
            backdrop_path: details.backdrop_path.clone(),
            show_status: details.status.clone(),
        },
    )
    .await?;

    let mut seasons_needing_episodes: BTreeSet<i32> = season_numbers.iter().copied().collect();
    for ep in &episodes {
        seasons_needing_episodes.insert(ep.season);
    }

    for season_summary in &details.seasons {
        let whole_season_monitored = season_numbers.contains(&season_summary.season_number);
        let season_row = media::upsert_season(
            &state.db,
            &UpsertSeason {
                tv_show_id: show.id,
                season_number: season_summary.season_number,
                name: season_summary.name.clone(),
                overview: season_summary.overview.clone(),
                poster_path: season_summary.poster_path.clone(),
                air_date: season_summary.air_date.clone(),
                episode_count: season_summary.episode_count,
                monitored: whole_season_monitored,
            },
        )
        .await?;

        if seasons_needing_episodes.contains(&season_summary.season_number) {
            match state
                .tmdb
                .season_details(tmdb_id, season_summary.season_number)
                .await
            {
                Ok(sd) => {
                    for ep in sd.episodes {
                        let ep_monitored = whole_season_monitored
                            || episodes.iter().any(|r| {
                                r.season == ep.season_number && r.episode == ep.episode_number
                            });
                        media::upsert_episode(
                            &state.db,
                            &UpsertEpisode {
                                tv_show_id: show.id,
                                season_id: season_row.id,
                                season_number: ep.season_number,
                                episode_number: ep.episode_number,
                                title: ep.name,
                                overview: ep.overview,
                                air_date: ep.air_date,
                                still_path: ep.still_path,
                                monitored: ep_monitored,
                            },
                        )
                        .await?;
                    }
                }
                Err(err) => {
                    warn!(tmdb_id, season = season_summary.season_number, error = %err, "failed to load season episodes from TMDB");
                }
            }
        }
    }

    media::recompute_tv_show_statuses(&state.db, show.id).await?;

    let auto_approve = user.can_auto_approve_tv();
    let initial_status = if auto_approve { "approved" } else { "pending" };

    let req = requests::create_request_with_episodes(
        &state.db,
        user.id,
        "tv",
        tmdb_id,
        None,
        Some(show.id),
        if season_numbers.is_empty() {
            None
        } else {
            Some(season_numbers.as_slice())
        },
        if episodes.is_empty() {
            None
        } else {
            Some(episodes.as_slice())
        },
        initial_status,
        note.as_deref().filter(|s| !s.trim().is_empty()),
    )
    .await?;

    notifications::notify_tv_requested(
        state,
        &show,
        user,
        &season_numbers,
        &episodes,
        auto_approve,
        req.note.as_deref(),
    )
    .await;

    if auto_approve {
        requests::update_status(&state.db, req.id, "approved", Some(user.id), None).await?;
        if let Err(err) =
            auto_grab_tv_selection(state, &show, &season_numbers, &episodes, Some(req.id)).await
        {
            warn!(request_id = req.id, error = %err, "auto-grab for TV show failed; request remains approved");
        }
    }

    Ok(requests::find_by_id(&state.db, req.id)
        .await?
        .unwrap_or(req))
}

pub async fn approve_request(
    state: &AppState,
    admin: &User,
    request_id: i64,
    auto_search: bool,
) -> anyhow::Result<Option<String>> {
    let Some(req) = requests::find_by_id(&state.db, request_id).await? else {
        bail!("Request not found");
    };
    let was_pending = req.status == "pending";

    requests::update_status(&state.db, request_id, "approved", Some(admin.id), None).await?;
    if was_pending {
        notifications::notify_request_approved(state, &req, admin).await;
    }

    if !auto_search {
        return Ok(None);
    }

    if req.media_type == "movie" {
        if let Some(movie_id) = req.movie_id
            && let Some(movie) = media::find_movie_by_id(&state.db, movie_id).await?
        {
            match auto_grab_movie(state, &movie, Some(req.id)).await {
                Ok(Some(dl)) => return Ok(Some(format!("Grabbed: {}", dl.title))),
                Ok(None) => {
                    return Ok(Some(
                        "Approved, but no matching torrent found on Prowlarr".into(),
                    ));
                }
                Err(err) => return Ok(Some(format!("Approved, auto-grab error: {err}"))),
            }
        }
    } else if req.media_type == "tv"
        && let Some(tv_show_id) = req.tv_show_id
        && let Some(show) = media::find_tv_show_by_id(&state.db, tv_show_id).await?
    {
        let seasons = req.parsed_seasons();
        let episodes = req.parsed_episodes();
        match auto_grab_tv_selection(state, &show, &seasons, &episodes, Some(req.id)).await {
            Ok(count) if count > 0 => {
                return Ok(Some(format!(
                    "Grabbed {count} torrent(s) for {}",
                    show.title
                )));
            }
            Ok(_) => {
                return Ok(Some(
                    "Approved, but no matching torrents found on Prowlarr".into(),
                ));
            }
            Err(err) => return Ok(Some(format!("Approved, auto-grab error: {err}"))),
        }
    }

    Ok(None)
}

pub async fn reconcile_tv_monitoring(
    pool: &sqlx::SqlitePool,
    tv_show_id: i64,
) -> anyhow::Result<()> {
    // Do not strip monitoring from shows explicitly tracked for ongoing auto-downloads.
    if media::find_tv_show_by_id(pool, tv_show_id)
        .await?
        .is_some_and(|show| show.monitored)
    {
        return media::recompute_tv_show_statuses(pool, tv_show_id).await;
    }

    let active_reqs = requests::list_active_for_tv_show(pool, tv_show_id).await?;
    let active_dls = downloads::list_active_for_tv_show(pool, tv_show_id).await?;

    let mut monitored_seasons: BTreeSet<i32> = BTreeSet::new();
    let mut monitored_episodes: BTreeSet<(i32, i32)> = BTreeSet::new();

    for req in &active_reqs {
        for s in req.parsed_seasons() {
            monitored_seasons.insert(s);
        }
        for ep in req.parsed_episodes() {
            monitored_episodes.insert((ep.season, ep.episode));
        }
    }

    for dl in &active_dls {
        if let Some(s) = dl.season_number {
            if let Some(e) = dl.episode_number {
                monitored_episodes.insert((s, e));
            } else {
                monitored_seasons.insert(s);
            }
        }
    }

    media::sync_tv_monitoring(pool, tv_show_id, &monitored_seasons, &monitored_episodes).await
}

pub async fn decline_request(
    state: &AppState,
    admin: &User,
    request_id: i64,
    note: Option<&str>,
) -> anyhow::Result<()> {
    let existing = requests::find_by_id(&state.db, request_id).await?;
    requests::update_status(&state.db, request_id, "declined", Some(admin.id), note).await?;
    if let Some(ref req) = existing {
        if let Some(tv_show_id) = req.tv_show_id {
            reconcile_tv_monitoring(&state.db, tv_show_id).await?;
        }
        notifications::notify_request_declined(state, req, admin, note).await;
    }
    Ok(())
}

pub async fn cancel_request(state: &AppState, user: &User, request_id: i64) -> anyhow::Result<()> {
    let Some(req) = requests::find_by_id(&state.db, request_id).await? else {
        bail!("Request not found");
    };
    if !user.is_admin() && req.user_id != user.id {
        bail!("You can only cancel your own requests");
    }
    requests::delete_request(&state.db, request_id).await?;

    if let Some(movie_id) = req.movie_id
        && requests::count_for_movie(&state.db, movie_id).await? == 0
        && downloads::count_active_or_imported_for_movie(&state.db, movie_id).await? == 0
        && media::find_movie_by_id(&state.db, movie_id)
            .await?
            .is_some_and(|m| m.status != "available" && m.file_path.is_none())
    {
        media::delete_movie(&state.db, movie_id).await?;
    }

    if let Some(tv_show_id) = req.tv_show_id {
        let can_delete_show = requests::count_for_tv_show(&state.db, tv_show_id).await? == 0
            && downloads::count_active_or_imported_for_tv_show(&state.db, tv_show_id).await? == 0
            && media::find_tv_show_by_id(&state.db, tv_show_id)
                .await?
                .is_some_and(|t| !t.monitored && t.status != "available" && t.status != "partial")
            && !media::list_episodes(&state.db, tv_show_id)
                .await?
                .iter()
                .any(|e| e.status == "available" || e.file_path.is_some());
        if can_delete_show {
            media::delete_tv_show(&state.db, tv_show_id).await?;
        } else {
            reconcile_tv_monitoring(&state.db, tv_show_id).await?;
        }
    }

    Ok(())
}

pub async fn search_movie_releases(
    state: &AppState,
    title: &str,
    original_title: Option<&str>,
    year: Option<i32>,
    imdb_id: Option<&str>,
    original_language: Option<&str>,
    language_preference: &LanguagePreference,
) -> anyhow::Result<Vec<ScoredRelease>> {
    search_movie_releases_ex(
        state,
        title,
        original_title,
        year,
        imdb_id,
        original_language,
        language_preference,
        None,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn search_movie_releases_ex(
    state: &AppState,
    title: &str,
    original_title: Option<&str>,
    year: Option<i32>,
    imdb_id: Option<&str>,
    original_language: Option<&str>,
    language_preference: &LanguagePreference,
    quality_profile: Option<&str>,
    blocklist: Option<&BlocklistSet>,
) -> anyhow::Result<Vec<ScoredRelease>> {
    let raw = state.prowlarr.search_movie(title, year, imdb_id).await?;
    let mut accepted_titles = vec![title];
    if let Some(orig) = original_title
        && !orig.trim().is_empty()
        && !orig.eq_ignore_ascii_case(title)
    {
        accepted_titles.push(orig);
    }
    let effective_indexers = state.config.indexers.effective_for_profile(quality_profile);
    let ctx = ReleaseScoringContext {
        accepted_titles,
        original_language,
        language_preference: Some(language_preference),
        blocklist,
    };
    Ok(score_releases_with_context(
        raw,
        &effective_indexers,
        ReleaseTarget::Movie,
        &ctx,
    ))
}

#[allow(clippy::too_many_arguments)]
pub async fn search_tv_releases(
    state: &AppState,
    title: &str,
    original_name: Option<&str>,
    season: i32,
    episode: Option<i32>,
    imdb_id: Option<&str>,
    original_language: Option<&str>,
    language_preference: &LanguagePreference,
) -> anyhow::Result<Vec<ScoredRelease>> {
    search_tv_releases_ex(
        state,
        title,
        original_name,
        season,
        episode,
        imdb_id,
        original_language,
        language_preference,
        None,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn search_tv_releases_ex(
    state: &AppState,
    title: &str,
    original_name: Option<&str>,
    season: i32,
    episode: Option<i32>,
    imdb_id: Option<&str>,
    original_language: Option<&str>,
    language_preference: &LanguagePreference,
    quality_profile: Option<&str>,
    blocklist: Option<&BlocklistSet>,
) -> anyhow::Result<Vec<ScoredRelease>> {
    let (raw, target) = match episode {
        Some(ep) => (
            state
                .prowlarr
                .search_tv_episode(title, season, ep, imdb_id)
                .await?,
            ReleaseTarget::TvEpisode {
                season,
                episode: ep,
            },
        ),
        None => (
            state
                .prowlarr
                .search_tv_season(title, season, imdb_id)
                .await?,
            ReleaseTarget::TvSeason(season),
        ),
    };
    let mut accepted_titles = vec![title];
    if let Some(orig) = original_name
        && !orig.trim().is_empty()
        && !orig.eq_ignore_ascii_case(title)
    {
        accepted_titles.push(orig);
    }
    let effective_indexers = state.config.indexers.effective_for_profile(quality_profile);
    let ctx = ReleaseScoringContext {
        accepted_titles,
        original_language,
        language_preference: Some(language_preference),
        blocklist,
    };
    Ok(score_releases_with_context(
        raw,
        &effective_indexers,
        target,
        &ctx,
    ))
}

pub async fn auto_grab_movie(
    state: &AppState,
    movie: &media::Movie,
    request_id: Option<i64>,
) -> anyhow::Result<Option<Download>> {
    if !state.prowlarr.is_configured() || !state.qbittorrent.is_configured() {
        return Ok(None);
    }

    let lang_pref = movie
        .language_override()
        .resolve(&state.config.media.languages);
    let bl = blocklist::blocklist_set_for_movie(&state.db, movie.id)
        .await
        .unwrap_or_default();
    let scored = search_movie_releases_ex(
        state,
        &movie.title,
        movie.original_title.as_deref(),
        movie.year,
        movie.imdb_id.as_deref(),
        movie.original_language.as_deref(),
        &lang_pref,
        movie.quality_profile.as_deref(),
        Some(&bl),
    )
    .await?;
    let Some(best) = pick_best_release(&scored) else {
        return Ok(None);
    };

    let target = GrabTarget {
        media_type: "movie".to_string(),
        movie_id: Some(movie.id),
        tv_show_id: None,
        season_number: None,
        episode_number: None,
        request_id,
    };

    let quality_label = best.meta.quality_label();
    let dl = grab_release_with_quality(
        state,
        target,
        &best.release.title,
        &best.release.indexer,
        best.release.info_hash.as_deref(),
        best.release.preferred_download_link().unwrap_or_default(),
        best.release.size,
        quality_label.as_deref(),
        Some(best.score),
    )
    .await?;
    Ok(Some(dl))
}

/// Auto-grabs whole seasons (preferring a season pack, falling back to individual wanted episodes
/// when no season pack exists) as well as individually requested episodes.
pub async fn auto_grab_tv_selection(
    state: &AppState,
    show: &media::TvShow,
    season_numbers: &[i32],
    episodes: &[EpisodeRef],
    request_id: Option<i64>,
) -> anyhow::Result<usize> {
    if !state.prowlarr.is_configured() || !state.qbittorrent.is_configured() {
        return Ok(0);
    }

    let mut grabbed = 0usize;

    let lang_pref = show
        .language_override()
        .resolve(&state.config.media.languages);

    // 1. Whole-season grabs (prefer season packs; fall back to individual wanted episodes)
    for &season in season_numbers {
        let bl = blocklist::blocklist_set_for_tv(&state.db, show.id, Some(season), None)
            .await
            .unwrap_or_default();
        let scored = search_tv_releases_ex(
            state,
            &show.title,
            show.original_name.as_deref(),
            season,
            None,
            show.imdb_id.as_deref(),
            show.original_language.as_deref(),
            &lang_pref,
            show.quality_profile.as_deref(),
            Some(&bl),
        )
        .await?;
        if let Some(best) = scored.iter().find(|r| {
            !r.rejected
                && r.meta.is_season_pack
                && !r.meta.is_multi_season
                && r.meta.season == Some(season)
        }) {
            let target = GrabTarget {
                media_type: "tv".to_string(),
                movie_id: None,
                tv_show_id: Some(show.id),
                season_number: Some(season),
                episode_number: None,
                request_id,
            };
            let quality_label = best.meta.quality_label();
            grab_release_with_quality(
                state,
                target,
                &best.release.title,
                &best.release.indexer,
                best.release.info_hash.as_deref(),
                best.release.preferred_download_link().unwrap_or_default(),
                best.release.size,
                quality_label.as_deref(),
                Some(best.score),
            )
            .await?;
            grabbed += 1;
        } else {
            // No season pack found (e.g. currently airing season): grab individual missing episodes
            // that are not scheduled strictly in the future.
            let cutoff = monitor::air_date_cutoff(
                chrono::Utc::now().date_naive(),
                state.config.monitoring.air_date_delay_days,
            );
            let wanted_eps: Vec<EpisodeRef> = media::list_episodes(&state.db, show.id)
                .await?
                .into_iter()
                .filter(|e| {
                    e.season_number == season
                        && e.monitored
                        && e.status != "available"
                        && e.status != "downloading"
                        && !monitor::is_episode_future(e.air_date.as_deref(), cutoff)
                })
                .map(|e| EpisodeRef {
                    season: e.season_number,
                    episode: e.episode_number,
                })
                .collect();
            grabbed += auto_grab_tv_episodes(state, show, &wanted_eps, request_id).await?;
        }
    }

    // 2. Individual episode grabs
    let standalone_eps: Vec<EpisodeRef> = episodes
        .iter()
        .copied()
        .filter(|ep| !season_numbers.contains(&ep.season))
        .collect();
    grabbed += auto_grab_tv_episodes(state, show, &standalone_eps, request_id).await?;

    Ok(grabbed)
}

pub async fn auto_grab_tv_episodes(
    state: &AppState,
    show: &media::TvShow,
    episodes: &[EpisodeRef],
    request_id: Option<i64>,
) -> anyhow::Result<usize> {
    if !state.prowlarr.is_configured() || !state.qbittorrent.is_configured() {
        return Ok(0);
    }

    let lang_pref = show
        .language_override()
        .resolve(&state.config.media.languages);

    let mut grabbed = 0usize;
    for ep in episodes {
        let bl =
            blocklist::blocklist_set_for_tv(&state.db, show.id, Some(ep.season), Some(ep.episode))
                .await
                .unwrap_or_default();
        let scored = search_tv_releases_ex(
            state,
            &show.title,
            show.original_name.as_deref(),
            ep.season,
            Some(ep.episode),
            show.imdb_id.as_deref(),
            show.original_language.as_deref(),
            &lang_pref,
            show.quality_profile.as_deref(),
            Some(&bl),
        )
        .await?;
        // For single-episode auto-grab, prefer an exact episode release (not a full season pack)
        let best = scored
            .iter()
            .find(|r| {
                !r.rejected
                    && !r.meta.is_season_pack
                    && !r.meta.is_multi_season
                    && r.meta.season == Some(ep.season)
                    && r.meta.episode == Some(ep.episode)
            })
            .or_else(|| pick_best_release(&scored));

        if let Some(best) = best {
            let target = GrabTarget {
                media_type: "tv".to_string(),
                movie_id: None,
                tv_show_id: Some(show.id),
                season_number: Some(ep.season),
                episode_number: Some(ep.episode),
                request_id,
            };
            let quality_label = best.meta.quality_label();
            grab_release_with_quality(
                state,
                target,
                &best.release.title,
                &best.release.indexer,
                best.release.info_hash.as_deref(),
                best.release.preferred_download_link().unwrap_or_default(),
                best.release.size,
                quality_label.as_deref(),
                Some(best.score),
            )
            .await?;
            grabbed += 1;
        }
    }

    Ok(grabbed)
}

pub async fn grab_release(
    state: &AppState,
    target: GrabTarget,
    release_title: &str,
    indexer_name: &str,
    info_hash: Option<&str>,
    download_url: &str,
    size_bytes: i64,
) -> anyhow::Result<Download> {
    grab_release_with_quality(
        state,
        target,
        release_title,
        indexer_name,
        info_hash,
        download_url,
        size_bytes,
        None,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn grab_release_with_quality(
    state: &AppState,
    target: GrabTarget,
    release_title: &str,
    indexer_name: &str,
    info_hash: Option<&str>,
    download_url: &str,
    size_bytes: i64,
    quality_label: Option<&str>,
    quality_score: Option<i32>,
) -> anyhow::Result<Download> {
    if download_url.trim().is_empty() {
        bail!("Release has no valid torrent download URL or magnet link");
    }

    let category = if target.media_type == "movie" {
        &state.config.downloads.qbittorrent.category_movies
    } else {
        &state.config.downloads.qbittorrent.category_tv
    };

    let inferred_quality = quality_label
        .map(ToOwned::to_owned)
        .or_else(|| parse_quality_label(release_title));

    let dl = downloads::create_download_with_quality(
        &state.db,
        &NewDownload {
            media_type: target.media_type.clone(),
            movie_id: target.movie_id,
            tv_show_id: target.tv_show_id,
            season_number: target.season_number,
            episode_number: target.episode_number,
            request_id: target.request_id,
            title: release_title.to_string(),
            indexer_name: indexer_name.to_string(),
            info_hash: info_hash.map(|s| s.to_ascii_lowercase()),
            download_url: download_url.to_string(),
            size_bytes,
        },
        inferred_quality.as_deref(),
        quality_score,
    )
    .await?;

    let payload = match state
        .prowlarr
        .resolve_download(download_url, release_title)
        .await
    {
        Ok(p) => p,
        Err(err) => {
            let reason = err.to_string();
            let _ = downloads::update_status(&state.db, dl.id, "failed", Some(&reason)).await;
            notifications::notify_download_failed(state, &dl, &reason).await;
            return Err(err);
        }
    };

    let add_result = match payload {
        TorrentPayload::Magnet(magnet) => {
            state
                .qbittorrent
                .add_torrent_url(&magnet, category, &dl.tag)
                .await
        }
        TorrentPayload::TorrentFile { filename, bytes } => {
            state
                .qbittorrent
                .add_torrent_file(&filename, &bytes, category, &dl.tag)
                .await
        }
    };

    if let Err(err) = add_result {
        let reason = err.to_string();
        let _ = downloads::update_status(&state.db, dl.id, "failed", Some(&reason)).await;
        notifications::notify_download_failed(state, &dl, &reason).await;
        return Err(err);
    }

    downloads::update_status(&state.db, dl.id, "downloading", None).await?;

    if let Some(movie_id) = target.movie_id
        && let Some(m) = media::find_movie_by_id(&state.db, movie_id).await?
        && m.status != "available"
    {
        media::update_movie_status(&state.db, movie_id, "downloading", None).await?;
        requests::sync_movie_requests_status(&state.db, movie_id, "downloading").await?;
    }
    if let (Some(tv_show_id), Some(season_number)) = (target.tv_show_id, target.season_number) {
        media::mark_season_episodes_downloading(
            &state.db,
            tv_show_id,
            season_number,
            target.episode_number,
        )
        .await?;
        requests::sync_tv_requests_status(&state.db, tv_show_id).await?;
    }

    info!(download_id = dl.id, tag = %dl.tag, title = %dl.title, "Sent torrent to qBittorrent");
    notifications::notify_download_grabbed(state, &dl).await;
    state.wake_worker();
    Ok(dl)
}

/// Cancels (if active in qBittorrent), adds the release to `blocklisted_releases`, and
/// immediately searches Prowlarr for the next best non-blocklisted release.
pub async fn blocklist_and_retry_download(
    state: &AppState,
    download_id: i64,
    reason: &str,
) -> anyhow::Result<Option<Download>> {
    let Some(dl) = downloads::find_by_id(&state.db, download_id).await? else {
        bail!("Download not found");
    };

    if state.qbittorrent.is_configured() {
        let mut target_hash = dl.info_hash.clone().filter(|h| !h.trim().is_empty());
        if target_hash.is_none()
            && let Ok(torrents) = state.qbittorrent.list_torrents(None, None).await
        {
            target_hash = torrents
                .into_iter()
                .find(|t| t.has_tag(&dl.tag))
                .map(|t| t.hash);
        }
        if let Some(ref hash) = target_hash
            && let Err(err) = state.qbittorrent.delete_torrent(hash, true).await
        {
            warn!(download_id = dl.id, error = %err, "Failed to remove blocklisted torrent from qBittorrent");
        }
    }

    blocklist::add_entry(
        &state.db,
        &NewBlocklistEntry {
            media_type: dl.media_type.clone(),
            movie_id: dl.movie_id,
            tv_show_id: dl.tv_show_id,
            season_number: dl.season_number,
            episode_number: dl.episode_number,
            info_hash: dl.info_hash.clone(),
            release_title: dl.title.clone(),
            indexer_name: dl.indexer_name.clone(),
            reason: reason.to_string(),
        },
    )
    .await?;

    let err_note = if reason.trim().is_empty() {
        "Blocklisted by admin".to_string()
    } else {
        format!("Blocklisted: {reason}")
    };
    downloads::update_status(&state.db, dl.id, "failed", Some(&err_note)).await?;
    worker::reconcile_failed_download_media(&state.db, &dl).await?;

    if dl.media_type == "movie"
        && let Some(movie_id) = dl.movie_id
        && let Some(movie) = media::find_movie_by_id(&state.db, movie_id).await?
    {
        return auto_grab_movie(state, &movie, dl.request_id).await;
    }

    if dl.media_type == "tv"
        && let Some(tv_show_id) = dl.tv_show_id
        && let Some(season_num) = dl.season_number
        && let Some(show) = media::find_tv_show_by_id(&state.db, tv_show_id).await?
    {
        let grabbed = if let Some(ep_num) = dl.episode_number {
            auto_grab_tv_episodes(
                state,
                &show,
                &[EpisodeRef {
                    season: season_num,
                    episode: ep_num,
                }],
                dl.request_id,
            )
            .await?
        } else {
            auto_grab_tv_selection(state, &show, &[season_num], &[], dl.request_id).await?
        };
        if grabbed > 0 {
            let recent = downloads::list_active_for_tv_show(&state.db, tv_show_id).await?;
            return Ok(recent.into_iter().next());
        }
    }

    Ok(None)
}
