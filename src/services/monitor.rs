use std::collections::{BTreeMap, BTreeSet};

use anyhow::Context;
use chrono::{Duration, NaiveDate, Utc};
use tracing::{debug, info, warn};

use crate::db::blocklist;
use crate::db::downloads;
use crate::db::media::{
    self, Episode, Movie, TvShow, UpsertEpisode, UpsertMovie, UpsertSeason, UpsertTvShow,
};
use crate::db::requests::{self as db_requests, EpisodeRef, MediaRequest};
use crate::integrations::tmdb::TvDetails;
use crate::services::requests::{self, GrabTarget};
use crate::services::scorer::pick_best_release;
use crate::state::AppState;

const MAX_CONSECUTIVE_SEARCH_ERRORS: usize = 3;
const UPGRADE_SCORE_MARGIN: i32 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackMode {
    AllMissing,
    FutureOnly,
}

impl TrackMode {
    pub fn from_form_str(raw: &str) -> Self {
        match raw.trim() {
            "future_only" => Self::FutureOnly,
            _ => Self::AllMissing,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetadataRefreshSummary {
    pub shows_checked: usize,
    pub seasons_synced: usize,
    pub episodes_discovered: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EpisodeSearchSummary {
    pub shows_checked: usize,
    pub episodes_searched: usize,
    pub torrents_grabbed: usize,
    pub upgrades_grabbed: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TvMonitorCycleSummary {
    pub metadata: MetadataRefreshSummary,
    pub search: EpisodeSearchSummary,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MovieSearchSummary {
    pub movies_checked: usize,
    pub movies_searched: usize,
    pub torrents_grabbed: usize,
    pub upgrades_grabbed: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FullMonitorCycleSummary {
    pub tv: TvMonitorCycleSummary,
    pub movies_refreshed: usize,
    pub movies: MovieSearchSummary,
}

pub fn parse_air_date(raw: Option<&str>) -> Option<NaiveDate> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    NaiveDate::parse_from_str(trimmed, "%Y-%m-%d").ok()
}

pub fn air_date_cutoff(today_utc: NaiveDate, delay_days: u32) -> NaiveDate {
    today_utc - Duration::days(i64::from(delay_days))
}

/// Returns true when the episode has a valid TMDB air date on or before `cutoff_date`.
pub fn is_episode_aired(air_date: Option<&str>, cutoff_date: NaiveDate) -> bool {
    parse_air_date(air_date).is_some_and(|d| d <= cutoff_date)
}

/// Returns true when the episode has a valid TMDB air date strictly after `cutoff_date`.
pub fn is_episode_future(air_date: Option<&str>, cutoff_date: NaiveDate) -> bool {
    parse_air_date(air_date).is_some_and(|d| d > cutoff_date)
}

async fn upsert_show_from_tmdb(state: &AppState, details: &TvDetails) -> anyhow::Result<TvShow> {
    media::upsert_tv_show(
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
    .await
}

async fn ensure_local_show(state: &AppState, tmdb_id: i64) -> anyhow::Result<TvShow> {
    if let Some(show) = media::find_tv_show_by_tmdb(&state.db, tmdb_id).await? {
        return Ok(show);
    }
    let details = state
        .tmdb
        .tv_details(tmdb_id)
        .await
        .context("failed to fetch TV show details from TMDB")?;
    let show = upsert_show_from_tmdb(state, &details).await?;
    for season_summary in &details.seasons {
        media::upsert_season(
            &state.db,
            &UpsertSeason {
                tv_show_id: show.id,
                season_number: season_summary.season_number,
                name: season_summary.name.clone(),
                overview: season_summary.overview.clone(),
                poster_path: season_summary.poster_path.clone(),
                air_date: season_summary.air_date.clone(),
                episode_count: season_summary.episode_count,
                monitored: false,
            },
        )
        .await?;
    }
    Ok(show)
}

async fn ensure_season_episodes_synced(
    state: &AppState,
    show: &TvShow,
    season_number: i32,
) -> anyhow::Result<()> {
    let sd = state
        .tmdb
        .season_details(show.tmdb_id, season_number)
        .await
        .with_context(|| format!("failed to fetch season {season_number} details from TMDB"))?;
    let season_row = media::upsert_season(
        &state.db,
        &UpsertSeason {
            tv_show_id: show.id,
            season_number: sd.season_number,
            name: if sd.name.is_empty() {
                format!("Season {}", sd.season_number)
            } else {
                sd.name
            },
            overview: sd.overview,
            poster_path: sd.poster_path,
            air_date: sd.air_date,
            episode_count: sd.episodes.len() as i32,
            monitored: false,
        },
    )
    .await?;

    for ep in sd.episodes {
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
                monitored: false,
            },
        )
        .await?;
    }
    Ok(())
}

/// Enables automatic tracking on a TV show (including future season/episode discovery).
///
/// - `TrackMode::AllMissing` monitors all regular seasons and missing episodes (aired + future)
///   and wakes the background monitor immediately.
/// - `TrackMode::FutureOnly` monitors only upcoming/TBA episodes and future seasons while leaving
///   already-aired missing episodes unmonitored.
pub async fn track_tv_show(
    state: &AppState,
    tmdb_id: i64,
    mode: TrackMode,
) -> anyhow::Result<TvShow> {
    track_tv_show_at(state, tmdb_id, mode, Utc::now().date_naive()).await
}

pub async fn track_tv_show_at(
    state: &AppState,
    tmdb_id: i64,
    mode: TrackMode,
    today_utc: NaiveDate,
) -> anyhow::Result<TvShow> {
    let details = state
        .tmdb
        .tv_details(tmdb_id)
        .await
        .context("failed to fetch TV show details from TMDB")?;
    let show = upsert_show_from_tmdb(state, &details).await?;

    let cutoff = air_date_cutoff(today_utc, state.config.monitoring.air_date_delay_days);
    let mut monitored_seasons: BTreeSet<i32> = BTreeSet::new();
    let mut monitored_episodes: BTreeSet<(i32, i32)> = BTreeSet::new();

    for season_summary in &details.seasons {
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
                monitored: false,
            },
        )
        .await?;

        if season_summary.season_number <= 0 {
            continue;
        }

        match state
            .tmdb
            .season_details(tmdb_id, season_summary.season_number)
            .await
        {
            Ok(sd) => {
                let mut all_future_or_tba = !sd.episodes.is_empty();
                for ep in sd.episodes {
                    let is_aired = is_episode_aired(ep.air_date.as_deref(), cutoff);
                    if is_aired {
                        all_future_or_tba = false;
                    } else if mode == TrackMode::FutureOnly {
                        monitored_episodes.insert((ep.season_number, ep.episode_number));
                    }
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
                            monitored: false,
                        },
                    )
                    .await?;
                }
                match mode {
                    TrackMode::AllMissing => {
                        monitored_seasons.insert(season_summary.season_number);
                    }
                    TrackMode::FutureOnly => {
                        let season_unaired = all_future_or_tba
                            || (season_summary.episode_count == 0
                                && !is_episode_aired(season_summary.air_date.as_deref(), cutoff));
                        if season_unaired {
                            monitored_seasons.insert(season_summary.season_number);
                        }
                    }
                }
            }
            Err(err) => {
                warn!(
                    tmdb_id,
                    season = season_summary.season_number,
                    error = %err,
                    "Failed to load season episodes from TMDB while enabling TV tracking"
                );
                if mode == TrackMode::AllMissing
                    || !is_episode_aired(season_summary.air_date.as_deref(), cutoff)
                {
                    monitored_seasons.insert(season_summary.season_number);
                }
            }
        }
    }

    // Preserve already-approved requests so enabling FutureOnly tracking never unmonitors
    // seasons or episodes that an admin/auto-approve user already approved.
    for req in db_requests::list_approved_for_tv_show(&state.db, show.id).await? {
        for s in req.parsed_seasons() {
            monitored_seasons.insert(s);
        }
        for ep in req.parsed_episodes() {
            monitored_episodes.insert((ep.season, ep.episode));
        }
    }

    // Preserve active downloads so in-flight transfers stay monitored.
    for dl in downloads::list_active_for_tv_show(&state.db, show.id).await? {
        if let Some(s) = dl.season_number {
            if let Some(e) = dl.episode_number {
                monitored_episodes.insert((s, e));
            } else {
                monitored_seasons.insert(s);
            }
        }
    }

    media::apply_tv_monitoring(
        &state.db,
        show.id,
        true,
        &monitored_seasons,
        &monitored_episodes,
    )
    .await?;

    if mode == TrackMode::AllMissing {
        state.wake_tv_monitor();
    }

    Ok(media::find_tv_show_by_id(&state.db, show.id)
        .await?
        .unwrap_or(show))
}

/// Disables show-level tracking and unmonitors seasons/episodes not covered by active downloads
/// or already available on disk.
pub async fn untrack_tv_show(state: &AppState, tmdb_id: i64) -> anyhow::Result<Option<TvShow>> {
    let Some(show) = media::find_tv_show_by_tmdb(&state.db, tmdb_id).await? else {
        return Ok(None);
    };

    let mut active_seasons: BTreeSet<i32> = BTreeSet::new();
    let mut active_episodes: BTreeSet<(i32, i32)> = BTreeSet::new();
    for dl in downloads::list_active_for_tv_show(&state.db, show.id).await? {
        if let Some(s) = dl.season_number {
            if let Some(e) = dl.episode_number {
                active_episodes.insert((s, e));
            } else {
                active_seasons.insert(s);
            }
        }
    }

    media::apply_tv_monitoring(&state.db, show.id, false, &active_seasons, &active_episodes)
        .await?;

    media::find_tv_show_by_id(&state.db, show.id).await
}

/// Explicitly toggles monitoring for a single season (and its non-available episodes).
pub async fn toggle_season_monitoring(
    state: &AppState,
    tmdb_id: i64,
    season_number: i32,
    monitored: bool,
) -> anyhow::Result<Option<TvShow>> {
    let show = if monitored {
        ensure_local_show(state, tmdb_id).await?
    } else {
        let Some(existing) = media::find_tv_show_by_tmdb(&state.db, tmdb_id).await? else {
            return Ok(None);
        };
        existing
    };

    if monitored {
        let has_season_eps = media::list_episodes(&state.db, show.id)
            .await?
            .iter()
            .any(|e| e.season_number == season_number);
        if !has_season_eps {
            ensure_season_episodes_synced(state, &show, season_number).await?;
        }
    }

    media::set_season_monitored(&state.db, show.id, season_number, monitored).await?;
    if monitored {
        state.wake_tv_monitor();
    }

    media::find_tv_show_by_id(&state.db, show.id).await
}

/// Explicitly toggles monitoring for a single episode.
pub async fn toggle_episode_monitoring(
    state: &AppState,
    tmdb_id: i64,
    season_number: i32,
    episode_number: i32,
    monitored: bool,
) -> anyhow::Result<Option<TvShow>> {
    let show = if monitored {
        ensure_local_show(state, tmdb_id).await?
    } else {
        let Some(existing) = media::find_tv_show_by_tmdb(&state.db, tmdb_id).await? else {
            return Ok(None);
        };
        existing
    };

    if monitored {
        let has_episode = media::list_episodes(&state.db, show.id)
            .await?
            .iter()
            .any(|e| e.season_number == season_number && e.episode_number == episode_number);
        if !has_episode {
            ensure_season_episodes_synced(state, &show, season_number).await?;
        }
    }

    media::set_episode_monitored(&state.db, show.id, season_number, episode_number, monitored)
        .await?;
    if monitored {
        state.wake_tv_monitor();
    }

    media::find_tv_show_by_id(&state.db, show.id).await
}

fn should_refresh_show(
    show: &media::TvShow,
    seasons: &[media::Season],
    episodes: &[Episode],
) -> bool {
    let has_monitored_scope = show.monitored
        || seasons.iter().any(|s| s.monitored)
        || episodes.iter().any(|e| e.monitored);
    if !has_monitored_scope {
        return false;
    }

    let is_ended = matches!(show.show_status.as_deref(), Some("Ended" | "Canceled"));
    !(is_ended && show.status == "available")
}

/// Refreshes TMDB metadata for tracked TV shows and shows with monitored seasons/episodes,
/// discovering newly announced seasons, episodes, and updated air dates.
pub async fn refresh_tv_metadata_once(state: &AppState) -> anyhow::Result<MetadataRefreshSummary> {
    let mut summary = MetadataRefreshSummary::default();
    if !state.tmdb.is_configured() {
        return Ok(summary);
    }

    let shows = media::list_tv_shows(&state.db, None).await?;
    for show in shows {
        let local_seasons = media::list_seasons(&state.db, show.id).await?;
        let local_episodes = media::list_episodes(&state.db, show.id).await?;

        if !should_refresh_show(&show, &local_seasons, &local_episodes) {
            continue;
        }

        summary.shows_checked += 1;

        let details = match state.tmdb.tv_details_fresh(show.tmdb_id).await {
            Ok(d) => d,
            Err(err) => {
                warn!(
                    tv_show_id = show.id,
                    tmdb_id = show.tmdb_id,
                    title = %show.title,
                    error = %err,
                    "Failed to refresh TV show metadata from TMDB"
                );
                continue;
            }
        };

        let _ = upsert_show_from_tmdb(state, &details).await?;

        let existing_season_numbers: BTreeSet<i32> =
            local_seasons.iter().map(|s| s.season_number).collect();
        let monitored_seasons: BTreeSet<i32> = local_seasons
            .iter()
            .filter(|s| s.monitored)
            .map(|s| s.season_number)
            .collect();
        let seasons_with_monitored_eps: BTreeSet<i32> = local_episodes
            .iter()
            .filter(|e| e.monitored)
            .map(|e| e.season_number)
            .collect();
        let existing_ep_keys: BTreeSet<(i32, i32)> = local_episodes
            .iter()
            .map(|e| (e.season_number, e.episode_number))
            .collect();
        let latest_regular_season = details
            .seasons
            .iter()
            .filter(|s| s.season_number > 0)
            .map(|s| s.season_number)
            .max();

        for season_summary in &details.seasons {
            let is_new_season = !existing_season_numbers.contains(&season_summary.season_number);
            let auto_monitor_new_season =
                show.monitored && is_new_season && season_summary.season_number > 0;
            let whole_season_monitored = monitored_seasons.contains(&season_summary.season_number)
                || auto_monitor_new_season;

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

            let should_sync_season = whole_season_monitored
                || seasons_with_monitored_eps.contains(&season_summary.season_number)
                || (show.monitored && Some(season_summary.season_number) == latest_regular_season);
            if !should_sync_season {
                continue;
            }

            summary.seasons_synced += 1;
            match state
                .tmdb
                .season_details_fresh(show.tmdb_id, season_summary.season_number)
                .await
            {
                Ok(sd) => {
                    for ep in sd.episodes {
                        let key = (ep.season_number, ep.episode_number);
                        let is_new_ep = !existing_ep_keys.contains(&key);
                        if is_new_ep {
                            summary.episodes_discovered += 1;
                        }
                        // Only monitor newly discovered episodes (never overwrite an episode
                        // the user explicitly unmonitored).
                        let ep_monitored = is_new_ep
                            && (whole_season_monitored || (show.monitored && ep.season_number > 0));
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
                    warn!(
                        tv_show_id = show.id,
                        tmdb_id = show.tmdb_id,
                        season = season_summary.season_number,
                        error = %err,
                        "Failed to refresh TV season episodes from TMDB"
                    );
                }
            }
        }

        media::recompute_tv_show_statuses(&state.db, show.id).await?;
        db_requests::sync_tv_requests_status(&state.db, show.id).await?;
    }

    if summary.episodes_discovered > 0 {
        info!(
            shows_checked = summary.shows_checked,
            seasons_synced = summary.seasons_synced,
            episodes_discovered = summary.episodes_discovered,
            "TMDB TV metadata refresh discovered new episode(s)"
        );
    } else {
        debug!(
            shows_checked = summary.shows_checked,
            seasons_synced = summary.seasons_synced,
            "TMDB TV metadata refresh completed"
        );
    }

    Ok(summary)
}

fn find_covering_request_id(
    approved_reqs: &[MediaRequest],
    season: i32,
    episode: Option<i32>,
) -> Option<i64> {
    for req in approved_reqs {
        if req.parsed_seasons().contains(&season) {
            return Some(req.id);
        }
        if let Some(ep) = episode
            && req
                .parsed_episodes()
                .iter()
                .any(|r| r.season == season && r.episode == ep)
        {
            return Some(req.id);
        }
    }
    None
}

async fn search_wanted_for_show_inner(
    state: &AppState,
    show: &TvShow,
    cutoff: NaiveDate,
    consecutive_errors: &mut usize,
) -> anyhow::Result<EpisodeSearchSummary> {
    let mut summary = EpisodeSearchSummary::default();
    if *consecutive_errors >= MAX_CONSECUTIVE_SEARCH_ERRORS {
        return Ok(summary);
    }

    let approved_reqs = db_requests::list_approved_for_tv_show(&state.db, show.id).await?;
    let pending_reqs = db_requests::list_pending_for_tv_show(&state.db, show.id).await?;

    let mut approved_seasons: BTreeSet<i32> = BTreeSet::new();
    let mut approved_episodes: BTreeSet<(i32, i32)> = BTreeSet::new();
    for req in &approved_reqs {
        for s in req.parsed_seasons() {
            approved_seasons.insert(s);
        }
        for ep in req.parsed_episodes() {
            approved_episodes.insert((ep.season, ep.episode));
        }
    }

    let mut pending_seasons: BTreeSet<i32> = BTreeSet::new();
    let mut pending_episodes: BTreeSet<(i32, i32)> = BTreeSet::new();
    for req in &pending_reqs {
        for s in req.parsed_seasons() {
            pending_seasons.insert(s);
        }
        for ep in req.parsed_episodes() {
            pending_episodes.insert((ep.season, ep.episode));
        }
    }

    let active_dls = downloads::list_active_for_tv_show(&state.db, show.id).await?;
    let mut active_season_packs: BTreeSet<i32> = BTreeSet::new();
    let mut active_ep_dls: BTreeSet<(i32, i32)> = BTreeSet::new();
    for dl in &active_dls {
        if let Some(s) = dl.season_number {
            if let Some(e) = dl.episode_number {
                active_ep_dls.insert((s, e));
            } else {
                active_season_packs.insert(s);
            }
        }
    }

    let seasons = media::list_seasons(&state.db, show.id).await?;
    let episodes = media::list_episodes(&state.db, show.id).await?;

    let mut wanted_by_season: BTreeMap<i32, Vec<&Episode>> = BTreeMap::new();
    for ep in &episodes {
        if !ep.monitored || ep.status != "wanted" {
            continue;
        }
        if !is_episode_aired(ep.air_date.as_deref(), cutoff) {
            continue;
        }
        let explicitly_approved = show.monitored
            || approved_seasons.contains(&ep.season_number)
            || approved_episodes.contains(&(ep.season_number, ep.episode_number));
        let blocked_by_pending = !explicitly_approved
            && (pending_seasons.contains(&ep.season_number)
                || pending_episodes.contains(&(ep.season_number, ep.episode_number)));
        if blocked_by_pending {
            continue;
        }
        if active_season_packs.contains(&ep.season_number)
            || active_ep_dls.contains(&(ep.season_number, ep.episode_number))
        {
            continue;
        }
        wanted_by_season
            .entry(ep.season_number)
            .or_default()
            .push(ep);
    }

    let upgrade_until_score = state
        .config
        .indexers
        .resolved_profile(show.quality_profile.as_deref())
        .and_then(|(_, profile)| {
            profile
                .upgrade_allowed
                .then_some(profile.upgrade_until_score)
        });

    let mut upgrade_by_season: BTreeMap<i32, Vec<&Episode>> = BTreeMap::new();
    if let Some(cutoff_score) = upgrade_until_score {
        for ep in &episodes {
            if !ep.monitored || ep.status != "available" {
                continue;
            }
            if active_season_packs.contains(&ep.season_number)
                || active_ep_dls.contains(&(ep.season_number, ep.episode_number))
            {
                continue;
            }
            if ep.quality_score.unwrap_or(0) < cutoff_score {
                upgrade_by_season
                    .entry(ep.season_number)
                    .or_default()
                    .push(ep);
            }
        }
    }

    if wanted_by_season.is_empty() && upgrade_by_season.is_empty() {
        return Ok(summary);
    }

    summary.shows_checked = 1;
    let lang_pref = show
        .language_override()
        .resolve(&state.config.media.languages);

    for (season_num, wanted_eps) in wanted_by_season {
        if *consecutive_errors >= MAX_CONSECUTIVE_SEARCH_ERRORS {
            break;
        }
        let season_monitored = seasons
            .iter()
            .any(|s| s.season_number == season_num && s.monitored);
        let season_eps: Vec<&Episode> = episodes
            .iter()
            .filter(|e| e.season_number == season_num)
            .collect();

        let eligible_for_season_pack = season_monitored
            && season_eps.len() > 1
            && wanted_eps.len() == season_eps.len()
            && season_eps.iter().all(|e| {
                e.monitored
                    && e.status == "wanted"
                    && is_episode_aired(e.air_date.as_deref(), cutoff)
            });

        if eligible_for_season_pack {
            let bl = blocklist::blocklist_set_for_tv(&state.db, show.id, Some(season_num), None)
                .await
                .unwrap_or_default();
            match requests::search_tv_releases_ex(
                state,
                &show.title,
                show.original_name.as_deref(),
                season_num,
                None,
                show.imdb_id.as_deref(),
                show.original_language.as_deref(),
                &lang_pref,
                show.quality_profile.as_deref(),
                Some(&bl),
            )
            .await
            {
                Ok(scored) => {
                    *consecutive_errors = 0;
                    if let Some(best) = scored.iter().find(|r| {
                        !r.rejected
                            && r.meta.is_season_pack
                            && !r.meta.is_multi_season
                            && r.meta.season == Some(season_num)
                    }) {
                        let req_id = find_covering_request_id(&approved_reqs, season_num, None);
                        let target = GrabTarget {
                            media_type: "tv".to_string(),
                            movie_id: None,
                            tv_show_id: Some(show.id),
                            season_number: Some(season_num),
                            episode_number: None,
                            request_id: req_id,
                        };
                        let quality_label = best.meta.quality_label();
                        match requests::grab_release_with_quality(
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
                        .await
                        {
                            Ok(_) => {
                                summary.episodes_searched += wanted_eps.len();
                                summary.torrents_grabbed += 1;
                                continue;
                            }
                            Err(err) => {
                                warn!(
                                    tv_show_id = show.id,
                                    season = season_num,
                                    error = %err,
                                    "Failed to grab TV season pack during background monitor"
                                );
                            }
                        }
                    }
                }
                Err(err) => {
                    *consecutive_errors += 1;
                    warn!(
                        tv_show_id = show.id,
                        season = season_num,
                        consecutive_errors = *consecutive_errors,
                        error = %err,
                        "Prowlarr season pack search failed during background monitor"
                    );
                    if *consecutive_errors >= MAX_CONSECUTIVE_SEARCH_ERRORS {
                        warn!(
                            limit = MAX_CONSECUTIVE_SEARCH_ERRORS,
                            "Aborting remaining TV monitor searches after consecutive Prowlarr failures"
                        );
                        break;
                    }
                }
            }
        }

        for ep in wanted_eps {
            if *consecutive_errors >= MAX_CONSECUTIVE_SEARCH_ERRORS {
                break;
            }
            summary.episodes_searched += 1;
            let ep_ref = EpisodeRef {
                season: ep.season_number,
                episode: ep.episode_number,
            };
            let req_id =
                find_covering_request_id(&approved_reqs, ep.season_number, Some(ep.episode_number));
            match requests::auto_grab_tv_episodes(state, show, &[ep_ref], req_id).await {
                Ok(grabbed) => {
                    *consecutive_errors = 0;
                    summary.torrents_grabbed += grabbed;
                }
                Err(err) => {
                    *consecutive_errors += 1;
                    warn!(
                        tv_show_id = show.id,
                        season = ep.season_number,
                        episode = ep.episode_number,
                        consecutive_errors = *consecutive_errors,
                        error = %err,
                        "Failed to auto-grab monitored episode"
                    );
                    if *consecutive_errors >= MAX_CONSECUTIVE_SEARCH_ERRORS {
                        warn!(
                            limit = MAX_CONSECUTIVE_SEARCH_ERRORS,
                            "Aborting remaining TV monitor searches after consecutive Prowlarr failures"
                        );
                        break;
                    }
                }
            }
        }
    }

    // Quality upgrade pass for available, monitored TV episodes/seasons under an upgrade-enabled profile.
    if upgrade_until_score.is_some() {
        for (season_num, upgrade_eps) in upgrade_by_season {
            if *consecutive_errors >= MAX_CONSECUTIVE_SEARCH_ERRORS {
                break;
            }
            let season_monitored = seasons
                .iter()
                .any(|s| s.season_number == season_num && s.monitored);
            let season_eps: Vec<&Episode> = episodes
                .iter()
                .filter(|e| e.season_number == season_num)
                .collect();

            let eligible_for_pack_upgrade = season_monitored
                && season_eps.len() > 1
                && upgrade_eps.len() == season_eps.len()
                && season_eps
                    .iter()
                    .all(|e| e.monitored && e.status == "available");

            if eligible_for_pack_upgrade {
                let max_current_score = upgrade_eps
                    .iter()
                    .map(|e| e.quality_score.unwrap_or(0))
                    .max()
                    .unwrap_or(0);
                let bl =
                    blocklist::blocklist_set_for_tv(&state.db, show.id, Some(season_num), None)
                        .await
                        .unwrap_or_default();
                match requests::search_tv_releases_ex(
                    state,
                    &show.title,
                    show.original_name.as_deref(),
                    season_num,
                    None,
                    show.imdb_id.as_deref(),
                    show.original_language.as_deref(),
                    &lang_pref,
                    show.quality_profile.as_deref(),
                    Some(&bl),
                )
                .await
                {
                    Ok(scored) => {
                        *consecutive_errors = 0;
                        if let Some(best) = scored.iter().find(|r| {
                            !r.rejected
                                && r.meta.is_season_pack
                                && !r.meta.is_multi_season
                                && r.meta.season == Some(season_num)
                        }) && best.score >= max_current_score + UPGRADE_SCORE_MARGIN
                        {
                            let target = GrabTarget {
                                media_type: "tv".to_string(),
                                movie_id: None,
                                tv_show_id: Some(show.id),
                                season_number: Some(season_num),
                                episode_number: None,
                                request_id: None,
                            };
                            let quality_label = best.meta.quality_label();
                            match requests::grab_release_with_quality(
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
                            .await
                            {
                                Ok(_) => {
                                    summary.episodes_searched += upgrade_eps.len();
                                    summary.torrents_grabbed += 1;
                                    summary.upgrades_grabbed += 1;
                                    continue;
                                }
                                Err(err) => {
                                    warn!(
                                        tv_show_id = show.id,
                                        season = season_num,
                                        error = %err,
                                        "Failed to grab TV season pack upgrade"
                                    );
                                }
                            }
                        }
                    }
                    Err(err) => {
                        *consecutive_errors += 1;
                        warn!(
                            tv_show_id = show.id,
                            season = season_num,
                            consecutive_errors = *consecutive_errors,
                            error = %err,
                            "TV season pack quality upgrade search failed"
                        );
                        if *consecutive_errors >= MAX_CONSECUTIVE_SEARCH_ERRORS {
                            break;
                        }
                    }
                }
            }

            for ep in upgrade_eps {
                if *consecutive_errors >= MAX_CONSECUTIVE_SEARCH_ERRORS {
                    break;
                }
                summary.episodes_searched += 1;
                let current_score = ep.quality_score.unwrap_or(0);
                let bl = blocklist::blocklist_set_for_tv(
                    &state.db,
                    show.id,
                    Some(ep.season_number),
                    Some(ep.episode_number),
                )
                .await
                .unwrap_or_default();
                match requests::search_tv_releases_ex(
                    state,
                    &show.title,
                    show.original_name.as_deref(),
                    ep.season_number,
                    Some(ep.episode_number),
                    show.imdb_id.as_deref(),
                    show.original_language.as_deref(),
                    &lang_pref,
                    show.quality_profile.as_deref(),
                    Some(&bl),
                )
                .await
                {
                    Ok(scored) => {
                        *consecutive_errors = 0;
                        let best = scored
                            .iter()
                            .find(|r| {
                                !r.rejected
                                    && !r.meta.is_season_pack
                                    && !r.meta.is_multi_season
                                    && r.meta.season == Some(ep.season_number)
                                    && r.meta.episode == Some(ep.episode_number)
                            })
                            .or_else(|| pick_best_release(&scored));
                        if let Some(best) = best
                            && best.score >= current_score + UPGRADE_SCORE_MARGIN
                        {
                            let target = GrabTarget {
                                media_type: "tv".to_string(),
                                movie_id: None,
                                tv_show_id: Some(show.id),
                                season_number: Some(ep.season_number),
                                episode_number: Some(ep.episode_number),
                                request_id: None,
                            };
                            let quality_label = best.meta.quality_label();
                            if requests::grab_release_with_quality(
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
                            .await
                            .is_ok()
                            {
                                summary.torrents_grabbed += 1;
                                summary.upgrades_grabbed += 1;
                            }
                        }
                    }
                    Err(err) => {
                        *consecutive_errors += 1;
                        warn!(
                            tv_show_id = show.id,
                            season = ep.season_number,
                            episode = ep.episode_number,
                            consecutive_errors = *consecutive_errors,
                            error = %err,
                            "TV episode quality upgrade search failed"
                        );
                        if *consecutive_errors >= MAX_CONSECUTIVE_SEARCH_ERRORS {
                            break;
                        }
                    }
                }
            }
        }
    }

    Ok(summary)
}

/// Searches Prowlarr for monitored, wanted, already-aired episodes of a single TV show.
pub async fn search_wanted_episodes_for_show(
    state: &AppState,
    tv_show_id: i64,
) -> anyhow::Result<EpisodeSearchSummary> {
    search_wanted_episodes_for_show_at(state, tv_show_id, Utc::now().date_naive()).await
}

pub async fn search_wanted_episodes_for_show_at(
    state: &AppState,
    tv_show_id: i64,
    today_utc: NaiveDate,
) -> anyhow::Result<EpisodeSearchSummary> {
    if !state.prowlarr.is_configured() || !state.qbittorrent.is_configured() {
        return Ok(EpisodeSearchSummary::default());
    }
    let Some(show) = media::find_tv_show_by_id(&state.db, tv_show_id).await? else {
        return Ok(EpisodeSearchSummary::default());
    };
    let cutoff = air_date_cutoff(today_utc, state.config.monitoring.air_date_delay_days);
    let mut consecutive_errors = 0usize;
    search_wanted_for_show_inner(state, &show, cutoff, &mut consecutive_errors).await
}

/// Searches Prowlarr for monitored, wanted, already-aired TV episodes (for tracked shows,
/// directly monitored seasons/episodes, or approved requests) and auto-grabs the best matching
/// torrent release. Never grabs episodes covered solely by a pending unapproved request.
pub async fn search_wanted_episodes_once(state: &AppState) -> anyhow::Result<EpisodeSearchSummary> {
    search_wanted_episodes_at(state, Utc::now().date_naive()).await
}

pub async fn search_wanted_episodes_at(
    state: &AppState,
    today_utc: NaiveDate,
) -> anyhow::Result<EpisodeSearchSummary> {
    let mut summary = EpisodeSearchSummary::default();
    if !state.prowlarr.is_configured() || !state.qbittorrent.is_configured() {
        return Ok(summary);
    }

    let cutoff = air_date_cutoff(today_utc, state.config.monitoring.air_date_delay_days);
    let shows = media::list_tv_shows(&state.db, None).await?;
    let mut consecutive_errors = 0usize;

    for show in shows {
        if consecutive_errors >= MAX_CONSECUTIVE_SEARCH_ERRORS {
            break;
        }
        let show_summary =
            search_wanted_for_show_inner(state, &show, cutoff, &mut consecutive_errors).await?;
        summary.shows_checked += show_summary.shows_checked;
        summary.episodes_searched += show_summary.episodes_searched;
        summary.torrents_grabbed += show_summary.torrents_grabbed;
        summary.upgrades_grabbed += show_summary.upgrades_grabbed;
    }

    if summary.torrents_grabbed > 0 {
        info!(
            shows_checked = summary.shows_checked,
            episodes_searched = summary.episodes_searched,
            torrents_grabbed = summary.torrents_grabbed,
            "TV episode monitor grabbed new release(s)"
        );
    } else {
        debug!(
            shows_checked = summary.shows_checked,
            episodes_searched = summary.episodes_searched,
            "TV episode monitor search completed"
        );
    }

    Ok(summary)
}

/// Runs a full TV monitoring pass: refreshes TMDB metadata first, then searches Prowlarr for
/// any newly aired monitored episodes.
pub async fn run_tv_monitor_cycle(state: &AppState) -> anyhow::Result<TvMonitorCycleSummary> {
    run_tv_monitor_cycle_at(state, Utc::now().date_naive()).await
}

pub async fn run_tv_monitor_cycle_at(
    state: &AppState,
    today_utc: NaiveDate,
) -> anyhow::Result<TvMonitorCycleSummary> {
    let metadata = refresh_tv_metadata_once(state).await?;
    let search = search_wanted_episodes_at(state, today_utc).await?;
    Ok(TvMonitorCycleSummary { metadata, search })
}

/// Explicitly toggles automatic release-date monitoring for a movie.
pub async fn toggle_movie_monitoring(
    state: &AppState,
    tmdb_id: i64,
    monitored: bool,
) -> anyhow::Result<Option<Movie>> {
    let movie = if let Some(existing) = media::find_movie_by_tmdb(&state.db, tmdb_id).await? {
        existing
    } else if monitored {
        let details = state
            .tmdb
            .movie_details(tmdb_id)
            .await
            .context("failed to fetch movie details from TMDB")?;
        media::upsert_movie(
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
        .await?
    } else {
        return Ok(None);
    };

    media::set_movie_monitored(&state.db, movie.id, monitored).await?;
    if monitored {
        state.wake_tv_monitor();
    }
    media::find_movie_by_id(&state.db, movie.id).await
}

/// Refreshes TMDB metadata (including release dates) for monitored, not-yet-available movies.
pub async fn refresh_movie_metadata_once(state: &AppState) -> anyhow::Result<usize> {
    if !state.tmdb.is_configured() {
        return Ok(0);
    }
    let monitored = media::list_monitored_movies(&state.db).await?;
    let mut refreshed = 0usize;
    for movie in monitored {
        if movie.status == "available" {
            continue;
        }
        let Ok(details) = state.tmdb.movie_details_fresh(movie.tmdb_id).await else {
            continue;
        };
        let _ = media::upsert_movie(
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
        refreshed += 1;
    }
    Ok(refreshed)
}

/// Searches Prowlarr for monitored movies that have reached their release date (or qualify for
/// a quality upgrade under their resolved quality profile).
pub async fn search_wanted_movies_once(state: &AppState) -> anyhow::Result<MovieSearchSummary> {
    search_wanted_movies_at(state, Utc::now().date_naive()).await
}

pub async fn search_wanted_movies_at(
    state: &AppState,
    today_utc: NaiveDate,
) -> anyhow::Result<MovieSearchSummary> {
    let mut summary = MovieSearchSummary::default();
    if !state.prowlarr.is_configured() || !state.qbittorrent.is_configured() {
        return Ok(summary);
    }

    let cutoff = air_date_cutoff(today_utc, state.config.monitoring.movie_release_delay_days);
    let movies = media::list_monitored_movies(&state.db).await?;
    let mut consecutive_errors = 0usize;

    for movie in movies {
        if consecutive_errors >= MAX_CONSECUTIVE_SEARCH_ERRORS {
            break;
        }
        summary.movies_checked += 1;

        if movie.status == "downloading" {
            continue;
        }

        // Skip if an active download already exists for this movie
        let has_active_dl = downloads::list_active(&state.db)
            .await?
            .into_iter()
            .any(|d| d.movie_id == Some(movie.id));
        if has_active_dl {
            continue;
        }

        if movie.status == "available" {
            // Quality upgrade path if configured on resolved quality profile
            let Some((_, profile)) = state
                .config
                .indexers
                .resolved_profile(movie.quality_profile.as_deref())
            else {
                continue;
            };
            let current_score = movie.quality_score.unwrap_or(0);
            if !profile.upgrade_allowed || current_score >= profile.upgrade_until_score {
                continue;
            }
            summary.movies_searched += 1;
            let lang_pref = movie
                .language_override()
                .resolve(&state.config.media.languages);
            let bl = blocklist::blocklist_set_for_movie(&state.db, movie.id)
                .await
                .unwrap_or_default();
            match requests::search_movie_releases_ex(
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
            .await
            {
                Ok(scored) => {
                    consecutive_errors = 0;
                    if let Some(best) = pick_best_release(&scored)
                        && best.score >= current_score + UPGRADE_SCORE_MARGIN
                    {
                        let target = GrabTarget {
                            media_type: "movie".to_string(),
                            movie_id: Some(movie.id),
                            tv_show_id: None,
                            season_number: None,
                            episode_number: None,
                            request_id: None,
                        };
                        let quality_label = best.meta.quality_label();
                        if requests::grab_release_with_quality(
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
                        .await
                        .is_ok()
                        {
                            summary.torrents_grabbed += 1;
                            summary.upgrades_grabbed += 1;
                        }
                    }
                }
                Err(err) => {
                    consecutive_errors += 1;
                    warn!(
                        movie_id = movie.id,
                        error = %err,
                        "Movie quality upgrade search failed"
                    );
                }
            }
            continue;
        }

        // Missing / upcoming movie path: wait until release date <= cutoff
        if !is_episode_aired(movie.release_date.as_deref(), cutoff) {
            continue;
        }

        // Never auto-grab if the only request is pending admin approval
        let latest_req = db_requests::find_latest_for_media(&state.db, "movie", movie.tmdb_id)
            .await
            .ok()
            .flatten();
        if let Some(ref req) = latest_req
            && matches!(req.status.as_str(), "pending" | "declined")
        {
            continue;
        }

        summary.movies_searched += 1;
        let req_id = latest_req.map(|r| r.id);
        match requests::auto_grab_movie(state, &movie, req_id).await {
            Ok(Some(_)) => {
                consecutive_errors = 0;
                summary.torrents_grabbed += 1;
            }
            Ok(None) => {
                consecutive_errors = 0;
            }
            Err(err) => {
                consecutive_errors += 1;
                warn!(
                    movie_id = movie.id,
                    title = %movie.title,
                    error = %err,
                    "Failed to auto-grab monitored movie"
                );
            }
        }
    }

    Ok(summary)
}

pub async fn run_full_monitor_cycle(state: &AppState) -> anyhow::Result<FullMonitorCycleSummary> {
    let today = Utc::now().date_naive();
    let tv = run_tv_monitor_cycle_at(state, today).await?;
    let movies_refreshed = refresh_movie_metadata_once(state).await?;
    let movies = search_wanted_movies_at(state, today).await?;
    Ok(FullMonitorCycleSummary {
        tv,
        movies_refreshed,
        movies,
    })
}
