use std::collections::{BTreeMap, BTreeSet};

use chrono::{Duration, NaiveDate, Utc};
use tracing::{debug, info, warn};

use crate::db::downloads;
use crate::db::media::{self, Episode, UpsertEpisode, UpsertSeason, UpsertTvShow};
use crate::db::requests::{self as db_requests, EpisodeRef, MediaRequest};
use crate::services::requests::{self, GrabTarget};
use crate::state::AppState;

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
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TvMonitorCycleSummary {
    pub metadata: MetadataRefreshSummary,
    pub search: EpisodeSearchSummary,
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

fn should_refresh_show(
    show: &media::TvShow,
    seasons: &[media::Season],
    episodes: &[Episode],
) -> bool {
    let has_monitored_scope =
        seasons.iter().any(|s| s.monitored) || episodes.iter().any(|e| e.monitored);
    if !has_monitored_scope {
        return false;
    }

    let is_ended = matches!(show.show_status.as_deref(), Some("Ended" | "Canceled"));
    !(is_ended && show.status == "available")
}

/// Refreshes TMDB metadata for tracked TV shows with monitored seasons/episodes,
/// discovering newly announced episodes and updated air dates.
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

        let details = match state.tmdb.tv_details(show.tmdb_id).await {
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

        let _ = media::upsert_tv_show(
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

        for season_summary in &details.seasons {
            let whole_season_monitored = monitored_seasons.contains(&season_summary.season_number);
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

            if !whole_season_monitored
                && !seasons_with_monitored_eps.contains(&season_summary.season_number)
            {
                continue;
            }

            summary.seasons_synced += 1;
            match state
                .tmdb
                .season_details(show.tmdb_id, season_summary.season_number)
                .await
            {
                Ok(sd) => {
                    for ep in sd.episodes {
                        let key = (ep.season_number, ep.episode_number);
                        if !existing_ep_keys.contains(&key) {
                            summary.episodes_discovered += 1;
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
                                monitored: whole_season_monitored,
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

/// Searches Prowlarr for monitored, wanted, already-aired TV episodes covered by an approved
/// request and auto-grabs the best matching torrent release.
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

    for show in shows {
        let approved_reqs = db_requests::list_approved_for_tv_show(&state.db, show.id).await?;
        if approved_reqs.is_empty() {
            continue;
        }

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
            let is_approved = approved_seasons.contains(&ep.season_number)
                || approved_episodes.contains(&(ep.season_number, ep.episode_number));
            if !is_approved {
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

        if wanted_by_season.is_empty() {
            continue;
        }

        summary.shows_checked += 1;
        let lang_pref = show
            .language_override()
            .resolve(&state.config.media.languages);

        for (season_num, wanted_eps) in wanted_by_season {
            let season_monitored = seasons
                .iter()
                .any(|s| s.season_number == season_num && s.monitored);
            let season_eps: Vec<&Episode> = episodes
                .iter()
                .filter(|e| e.season_number == season_num)
                .collect();

            let eligible_for_season_pack = season_monitored
                && approved_seasons.contains(&season_num)
                && season_eps.len() > 1
                && season_eps
                    .iter()
                    .all(|e| is_episode_aired(e.air_date.as_deref(), cutoff))
                && season_eps
                    .iter()
                    .all(|e| e.status != "available" && e.status != "downloading");

            if eligible_for_season_pack {
                match requests::search_tv_releases(
                    state,
                    &show.title,
                    show.original_name.as_deref(),
                    season_num,
                    None,
                    show.imdb_id.as_deref(),
                    show.original_language.as_deref(),
                    &lang_pref,
                )
                .await
                {
                    Ok(scored) => {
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
                            match requests::grab_release(
                                state,
                                target,
                                &best.release.title,
                                &best.release.indexer,
                                best.release.info_hash.as_deref(),
                                best.release.preferred_download_link().unwrap_or_default(),
                                best.release.size,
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
                        warn!(
                            tv_show_id = show.id,
                            season = season_num,
                            error = %err,
                            "Prowlarr season pack search failed during background monitor"
                        );
                    }
                }
            }

            for ep in wanted_eps {
                summary.episodes_searched += 1;
                let ep_ref = EpisodeRef {
                    season: ep.season_number,
                    episode: ep.episode_number,
                };
                let req_id = find_covering_request_id(
                    &approved_reqs,
                    ep.season_number,
                    Some(ep.episode_number),
                );
                match requests::auto_grab_tv_episodes(state, &show, &[ep_ref], req_id).await {
                    Ok(grabbed) => {
                        summary.torrents_grabbed += grabbed;
                    }
                    Err(err) => {
                        warn!(
                            tv_show_id = show.id,
                            season = ep.season_number,
                            episode = ep.episode_number,
                            error = %err,
                            "Failed to auto-grab monitored episode"
                        );
                    }
                }
            }
        }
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
