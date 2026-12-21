use std::collections::HashMap;

use serde::Deserialize;
use topcoat::Result;
use topcoat::context::{Cx, context, memoize};
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::request::Bytes;
use topcoat::router::{StatusCode, href, module_param, page, query_params, route};
use topcoat::runtime::{Signal, shard, signal};
use topcoat::view::{View, class, emit, live, view};

use crate::components::{
    alert_box, app_shell, detected_audio_badges, language_override_panel, media_card,
    quality_profile_panel, release_filter_bar, status_badge,
};
use crate::db::blocklist;
use crate::db::media::{self, Episode, UpsertEpisode, UpsertSeason, UpsertTvShow};
use crate::db::requests::EpisodeRef;
use crate::i18n::{active_locale_code, strip_isolates, t};
use crate::integrations::tmdb::{TvDetails, TvSeasonDetails, is_not_found_error};
use crate::services::auth::{current_user, require_admin, require_tv_manager, require_user};
use crate::services::flash::{FlashMessage, FlashText, set_flash, take_flash};
use crate::services::importer;
use crate::services::languages::{
    MediaLanguageOverride, format_preference_summary, language_display_name,
    normalize_language_code, normalize_language_list,
};
use crate::services::monitor::{self, TrackMode};
use crate::services::requests::{self, GrabTarget};
use crate::services::scorer::{ScoredRelease, format_bytes};
use crate::state::AppState;

module_param!(pub tmdb_id: i64 else bad_request);

#[derive(Deserialize)]
pub struct GrabTvForm {
    pub season_number: i32,
    #[serde(default)]
    pub episode_number: i32,
    pub title: String,
    pub indexer: String,
    pub download_url: String,
    #[serde(default)]
    pub info_hash: String,
    #[serde(default)]
    pub size_bytes: i64,
    #[serde(default)]
    pub quality_score: Option<i32>,
}

#[derive(Deserialize)]
pub struct QualityProfileForm {
    #[serde(default)]
    pub quality_profile: String,
}

#[derive(Deserialize)]
pub struct LanguageOverrideForm {
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub lang_1: String,
    #[serde(default)]
    pub lang_2: String,
    #[serde(default)]
    pub lang_3: String,
    #[serde(default)]
    pub prefer_dual_audio: String,
    #[serde(default)]
    pub strict_languages: String,
}

#[derive(Deserialize)]
pub struct RemoveLibraryForm {
    #[serde(default)]
    pub delete_files: String,
}

#[derive(Deserialize)]
pub struct TrackTvForm {
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub mode: String,
}

#[derive(Deserialize)]
pub struct MonitorSeasonForm {
    pub season_number: i32,
    #[serde(default)]
    pub monitored: String,
}

#[derive(Deserialize)]
pub struct MonitorEpisodeForm {
    pub season_number: i32,
    pub episode_number: i32,
    #[serde(default)]
    pub monitored: String,
}

#[query_params]
struct TvDetailQuery {
    season: Option<i32>,
}

fn parse_tri_bool(val: &str) -> Option<bool> {
    match val.trim() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

#[memoize(as_ref)]
async fn load_tv_details(cx: &Cx, id: i64) -> std::result::Result<TvDetails, (String, bool)> {
    let state: &AppState = context(cx);
    state
        .tmdb
        .tv_details(id)
        .await
        .map_err(|err| (err.to_string(), is_not_found_error(&err)))
}

#[page(
    with(Metadata::from_fn(
        async |cx| {
            if current_user(cx).await.ok().and_then(|u| u.as_ref()).is_some()
                && let Ok(&id) = tmdb_id(cx)
                && let Ok(show) = load_tv_details(cx, id).await
                && !show.name.is_empty() {
                return Ok(Metadata::new().title(format!("{} — Mediarr", show.name)));
            }
            Ok(Metadata::new().title(t!(title_series)))
        },
    ))
)]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let user = require_user(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);
    let ui_locale = active_locale_code(cx);
    let flash = take_flash(cx);

    let local_show = media::find_tv_show_by_tmdb(&state.db, id)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    let local_seasons = match local_show.as_ref() {
        Some(show) => media::list_seasons(&state.db, show.id)
            .await
            .unwrap_or_default(),
        None => Vec::new(),
    };
    let local_episodes_all = match local_show.as_ref() {
        Some(show) => media::list_episodes(&state.db, show.id)
            .await
            .unwrap_or_default(),
        None => Vec::new(),
    };
    let local_files_count: usize = local_episodes_all
        .iter()
        .filter(|e| e.file_path.as_deref().is_some_and(|p| !p.trim().is_empty()))
        .count();

    let season_status_map: HashMap<i32, String> = local_seasons
        .iter()
        .map(|s| (s.season_number, s.status.clone()))
        .collect();

    let tmdb_show = load_tv_details(cx, id).await.cloned().map_err(Clone::clone);
    if let Err((_, true)) = tmdb_show {
        crate::app::set_response_status(cx, StatusCode::NOT_FOUND);
    }
    let requested_season = query_params::<TvDetailQuery>(cx)
        .ok()
        .and_then(|q| q.season);
    let default_season = requested_season
        .filter(|&sn| {
            tmdb_show
                .as_ref()
                .ok()
                .is_some_and(|s| s.seasons.iter().any(|item| item.season_number == sn))
        })
        .or_else(|| {
            tmdb_show.as_ref().ok().and_then(|s| {
                s.seasons
                    .iter()
                    .find(|sn| sn.season_number > 0)
                    .map(|sn| sn.season_number)
            })
        })
        .unwrap_or(1);

    let is_tracked = local_show.as_ref().is_some_and(|s| s.monitored);
    let has_monitored_scope = is_tracked
        || local_seasons.iter().any(|s| s.monitored)
        || local_episodes_all.iter().any(|e| e.monitored);
    let can_manage_tracking = user.can_auto_approve_tv();

    let active_season = signal(cx, move || default_season);
    let search_season = signal(cx, || 0i32);
    let search_episode = signal(cx, || 0i32);
    let remove_open = signal(cx, || false);

    let current_override = local_show
        .as_ref()
        .map(|s| s.language_override())
        .unwrap_or_default();
    let effective_lang = current_override.resolve(&state.config.media.languages);
    let lang_action = href!(update_language, tmdb_id: id).resolve(cx);
    let quality_action = href!(update_quality_profile, tmdb_id: id).resolve(cx);
    let available_profiles: Vec<String> = state
        .config
        .indexers
        .quality_profiles
        .keys()
        .cloned()
        .collect();
    let default_profile = state.config.indexers.default_quality_profile.clone();
    let current_quality_profile = local_show.as_ref().and_then(|s| s.quality_profile.clone());

    let recommendations = if tmdb_show.is_ok() && state.tmdb.is_configured() {
        state.tmdb.tv_recommendations(id).await.unwrap_or_default()
    } else {
        Vec::new()
    };
    let rec_ids: Vec<i64> = recommendations.iter().take(12).map(|t| t.tmdb_id).collect();
    let rec_statuses = media::tv_statuses_by_tmdb(&state.db, &rec_ids)
        .await
        .unwrap_or_default();

    let tv_note_placeholder = t!(tv_note_placeholder).resolve(cx).into_owned();

    Ok(view! {
        app_shell(
            user: &user,
            active: "tv",
            match tmdb_show {
                Err((err_str, _)) => {
                    let err_text = t!(tv_load_error, error: err_str.as_str())
                        .resolve(cx)
                        .into_owned();
                    <div class="space-y-4">
                        alert_box(kind: "error", message: &err_text)
                        <a
                            href=(href!(crate::app::discover))
                            class="text-sm text-zinc-300 hover:text-white"
                        >
                            "← "
                            (t!(media_back_discover))
                        </a>
                    </div>
                }
                Ok(show) => {
                    let poster = state.tmdb.poster_url(
                        show.poster_path.as_deref(),
                        "w500",
                    );
                    let backdrop = state.tmdb.backdrop_url(show.backdrop_path.as_deref());
                    let year = show.year();
                    let regular_seasons: Vec<_> = show
                        .seasons
                        .iter()
                        .filter(|s| s.season_number > 0)
                        .collect();
                    let all_seasons_available = !regular_seasons.is_empty()
                        && regular_seasons
                            .iter()
                            .all(
                                |s| {
                                    season_status_map.get(&s.season_number).map(String::as_str)
                                        == Some("available")
                                },
                            );
                    let orig_lang_code = show
                        .original_language
                        .as_deref()
                        .or_else(
                            || local_show
                                    .as_ref()
                                    .and_then(|s| s.original_language.as_deref()),
                        )
                        .and_then(normalize_language_code);
                    let orig_lang_badge = orig_lang_code
                        .as_deref()
                        .map(
                            |code| {
                                let name = language_display_name(code, &ui_locale);
                                strip_isolates(
                                    &t!(lang_original_badge, lang: name.as_str()).resolve(cx),
                                )
                            },
                        );
                    let audio_summary = format_preference_summary(
                        &effective_lang,
                        orig_lang_code.as_deref(),
                        &ui_locale,
                    );
                    let audio_badge_text = strip_isolates(
                        &t!(lang_audio_label, summary: audio_summary.as_str()).resolve(
                            cx,
                        ),
                    );

                    <div class="space-y-6">
                        if let Some(ref fl) = flash {
                            alert_box(kind: fl.kind.as_str(), message: &fl.message)
                        }

                        <section
                            class="relative overflow-hidden rounded-2xl border border-white/[0.08] bg-zinc-900"
                        >
                            if let Some(bg) = backdrop {
                                <div class="absolute inset-0">
                                    <img
                                        src=(bg)
                                        alt=""
                                        class="h-full w-full object-cover opacity-35"
                                    >
                                    <div
                                        class="absolute inset-0 bg-gradient-to-r from-zinc-950 via-zinc-950/90 to-zinc-950/45"
                                    ></div>
                                    <div
                                        class="absolute inset-0 bg-gradient-to-t from-zinc-950 via-zinc-950/35 to-transparent"
                                    ></div>
                                </div>
                            }

                            <div
                                class="relative flex flex-col gap-6 p-6 md:flex-row md:items-end md:p-8"
                            >
                                <div
                                    class="w-36 shrink-0 overflow-hidden rounded-xl bg-zinc-900 ring-1 ring-white/10 shadow-xl shadow-black/50 md:w-44"
                                >
                                    if let Some(p) = poster {
                                        <img
                                            src=(p)
                                            alt=(&show.name)
                                            class="aspect-[2/3] w-full object-cover"
                                        >
                                    } else {
                                        <div
                                            class="flex aspect-[2/3] items-center justify-center text-xs text-zinc-500"
                                        >
                                            (t!(media_no_poster))
                                        </div>
                                    }
                                </div>

                                <div
                                    class="flex flex-1 flex-col justify-between space-y-4"
                                >
                                    <div class="space-y-2.5">
                                        <div
                                            class="flex flex-wrap items-center gap-x-2.5 gap-y-1.5 text-xs text-zinc-400"
                                        >
                                            <span
                                                class="rounded-md bg-white/10 px-2 py-0.5 text-[11px] font-medium text-zinc-200"
                                            >
                                                (t!(media_series))
                                            </span>
                                            if let Some(ref ls) = local_show {
                                                status_badge(status: &ls.status)
                                            }
                                            if is_tracked {
                                                <span
                                                    class="inline-flex items-center gap-1.5 rounded-full bg-amber-500/12 px-2 py-0.5 text-[11px] font-medium text-amber-300 ring-1 ring-amber-500/25"
                                                >
                                                    <span class="h-1.5 w-1.5 rounded-full bg-amber-400"></span>
                                                    (t!(tv_tracking_badge))
                                                </span>
                                            }
                                            if let Some(ref ol) = orig_lang_badge {
                                                <span
                                                    class="rounded-md border border-zinc-700/80 bg-zinc-950/70 px-2 py-0.5 text-[11px] font-medium text-zinc-200"
                                                >
                                                    (ol)
                                                </span>
                                            }
                                            if let Some(y) = year {
                                                <span class="font-mono tabular-nums text-zinc-300">
                                                    (y)
                                                </span>
                                            }
                                            <span class="font-mono tabular-nums text-zinc-300">
                                                (t!(media_seasons_count, count: show.number_of_seasons))
                                            </span>
                                            if show.vote_average > 0.0 {
                                                <span
                                                    class="font-mono font-medium tabular-nums text-zinc-200"
                                                >
                                                    (format!("★ {:.1}", show.vote_average))
                                                </span>
                                            }
                                        </div>

                                        <h1
                                            class="text-3xl font-semibold tracking-tight text-white sm:text-4xl"
                                        >
                                            (&show.name)
                                        </h1>

                                        if !show.genres.is_empty() {
                                            <div class="flex flex-wrap gap-1.5 pt-0.5">
                                                for g in &show.genres {
                                                    <span
                                                        class="rounded-md border border-zinc-800 bg-zinc-950/60 px-2.5 py-0.5 text-xs text-zinc-300"
                                                    >
                                                        (&g.name)
                                                    </span>
                                                }
                                            </div>
                                        }

                                        <p class="max-w-3xl text-sm leading-relaxed text-zinc-300">
                                            if show.overview.is_empty() {
                                                (t!(media_no_synopsis))
                                            } else {
                                                (&show.overview)
                                            }
                                        </p>

                                        <div class="flex flex-wrap items-center gap-2 text-xs">
                                            <span
                                                class="rounded-md border border-zinc-800 bg-zinc-950/75 px-2.5 py-1 text-zinc-300"
                                            >
                                                (&audio_badge_text)
                                            </span>
                                            if !current_override.is_empty() {
                                                <span
                                                    class="rounded-md bg-amber-500/12 px-2 py-1 text-[11px] font-medium text-amber-300"
                                                >
                                                    (t!(lang_source_override))
                                                </span>
                                            }
                                        </div>

                                        if user.is_admin() && local_show.is_some() {
                                            <div class="pt-1">
                                                <button
                                                    type="button"
                                                    @click=$(|_e| remove_open.set(true))
                                                    class="h-9 rounded-lg border border-rose-500/35 bg-rose-950/30 px-3.5 text-sm font-medium text-rose-300 transition hover:border-rose-500/50 hover:bg-rose-950/60 hover:text-rose-200"
                                                >
                                                    (t!(library_remove_button))
                                                </button>
                                            </div>
                                        }
                                    </div>
                                </div>
                            </div>
                        </section>

                        if user.is_admin() {
                            if local_show.is_some() {
                                let remove_modal_title = strip_isolates(
                                    &t!(library_remove_modal_title, title: show.name.as_str()).resolve(
                                        cx,
                                    ),
                                );
                                <div
                                    :class=$(if remove_open.get() {
                                        "fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
                                    } else {
                                        "hidden"
                                    })
                                    role="dialog"
                                    aria-modal="true"
                                >
                                    <div
                                        class="w-full max-w-md space-y-4 rounded-2xl border border-zinc-800 bg-zinc-950 p-6 shadow-2xl shadow-black/80"
                                    >
                                        <div class="space-y-1.5">
                                            <h2
                                                class="text-lg font-semibold tracking-tight text-white"
                                            >
                                                (remove_modal_title)
                                            </h2>
                                            <p class="text-sm leading-relaxed text-zinc-400">
                                                (t!(library_remove_modal_desc))
                                            </p>
                                        </div>

                                        <form
                                            method="POST"
                                            action=(href!(remove_tv, tmdb_id: id))
                                            class="space-y-4"
                                        >
                                            <label
                                                class="flex cursor-pointer items-start gap-3 rounded-xl border border-rose-500/25 bg-rose-950/20 p-3.5 transition hover:border-rose-500/40"
                                            >
                                                <input
                                                    type="checkbox"
                                                    name="delete_files"
                                                    value="true"
                                                    class="mt-0.5 h-4 w-4 rounded border-zinc-700 bg-zinc-900 accent-rose-500"
                                                >
                                                <div class="space-y-1">
                                                    <div class="text-sm font-medium text-rose-200">
                                                        (t!(library_remove_local_files_label))
                                                    </div>
                                                    <p class="text-xs leading-relaxed text-zinc-400">
                                                        (t!(library_remove_local_files_warning))
                                                    </p>
                                                    <p class="font-mono text-[11px] text-zinc-400">
                                                        if local_files_count > 0 {
                                                            (t!(library_remove_local_files_count, count: local_files_count))
                                                        } else {
                                                            (t!(library_remove_no_local_files))
                                                        }
                                                    </p>
                                                </div>
                                            </label>

                                            <div class="flex items-center justify-end gap-2 pt-1">
                                                <button
                                                    type="button"
                                                    @click=$(|_e| remove_open.set(false))
                                                    class="h-9 rounded-lg border border-zinc-800 bg-zinc-900 px-4 text-sm font-medium text-zinc-300 transition hover:border-zinc-700 hover:text-white"
                                                >
                                                    (t!(library_remove_cancel))
                                                </button>
                                                <button
                                                    type="submit"
                                                    class="h-9 rounded-lg bg-rose-600 px-4 text-sm font-medium text-white transition hover:bg-rose-500"
                                                >
                                                    (t!(library_remove_confirm))
                                                </button>
                                            </div>
                                        </form>
                                    </div>
                                </div>
                            }
                            language_override_panel(
                                action: &lang_action,
                                original_language: orig_lang_code.as_deref(),
                                current_override: &current_override,
                                effective: &effective_lang
                            )
                        }

                        if can_manage_tracking {
                            <section
                                class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-5 sm:p-6"
                            >
                                <div
                                    class="flex flex-col gap-4 sm:flex-row sm:items-center sm:justify-between"
                                >
                                    <div class="space-y-1">
                                        <div class="flex flex-wrap items-center gap-2">
                                            <h2
                                                class="text-base font-semibold tracking-tight text-zinc-100"
                                            >
                                                (t!(tv_tracking_panel_title))
                                            </h2>
                                            if is_tracked {
                                                <span
                                                    class="inline-flex items-center gap-1.5 rounded-full bg-amber-500/12 px-2 py-0.5 text-[11px] font-medium text-amber-300 ring-1 ring-amber-500/25"
                                                >
                                                    <span class="h-1.5 w-1.5 rounded-full bg-amber-400"></span>
                                                    (t!(tv_tracking_active))
                                                </span>
                                            } else {
                                                <span
                                                    class="rounded-full bg-zinc-800 px-2 py-0.5 text-[11px] font-medium text-zinc-400 ring-1 ring-zinc-700"
                                                >
                                                    (t!(tv_tracking_inactive))
                                                </span>
                                            }
                                        </div>
                                        <p class="text-xs text-zinc-400">
                                            (t!(tv_tracking_panel_hint))
                                        </p>
                                    </div>

                                    <div class="flex flex-wrap items-center gap-2">
                                        if is_tracked {
                                            <form
                                                method="POST"
                                                action=(href!(search_missing_tv, tmdb_id: id))
                                            >
                                                <button
                                                    type="submit"
                                                    class="h-9 rounded-lg border border-amber-400/35 bg-amber-500/12 px-3.5 text-xs font-semibold text-amber-200 transition hover:border-amber-400/60 hover:bg-amber-500/20 hover:text-amber-100"
                                                >
                                                    (t!(tv_search_missing_button))
                                                </button>
                                            </form>
                                            <form method="POST" action=(href!(track_tv, tmdb_id: id))>
                                                <input type="hidden" name="action" value="untrack">
                                                <button
                                                    type="submit"
                                                    class="h-9 rounded-lg border border-zinc-700 bg-zinc-950 px-3.5 text-xs font-medium text-zinc-300 transition hover:border-zinc-600 hover:bg-zinc-800 hover:text-white"
                                                >
                                                    (t!(tv_untrack_button))
                                                </button>
                                            </form>
                                        } else {
                                            <form
                                                method="POST"
                                                action=(href!(track_tv, tmdb_id: id))
                                                class="flex flex-wrap items-center gap-2"
                                            >
                                                <input type="hidden" name="action" value="track">
                                                <label class="sr-only" for="tv-track-mode">
                                                    (t!(tv_tracking_mode_label))
                                                </label>
                                                <select
                                                    id="tv-track-mode"
                                                    name="mode"
                                                    class="h-9 rounded-lg border border-zinc-800 bg-zinc-950 pl-3 pr-8 text-xs text-zinc-100 outline-none focus:border-zinc-600"
                                                >
                                                    <option value="all_missing" selected=(true)>
                                                        (t!(tv_tracking_mode_all))
                                                    </option>
                                                    <option value="future_only">
                                                        (t!(tv_tracking_mode_future))
                                                    </option>
                                                </select>
                                                <button
                                                    type="submit"
                                                    class="h-9 rounded-lg bg-amber-400 px-4 text-xs font-semibold text-zinc-950 transition hover:bg-amber-300"
                                                >
                                                    (t!(tv_track_button))
                                                </button>
                                            </form>
                                            if has_monitored_scope && local_show.is_some() {
                                                <form
                                                    method="POST"
                                                    action=(href!(search_missing_tv, tmdb_id: id))
                                                >
                                                    <button
                                                        type="submit"
                                                        class="h-9 rounded-lg border border-zinc-700 bg-zinc-950 px-3.5 text-xs font-medium text-zinc-200 transition hover:border-zinc-600 hover:bg-zinc-800 hover:text-white"
                                                    >
                                                        (t!(tv_search_missing_button))
                                                    </button>
                                                </form>
                                            }
                                        }
                                    </div>
                                </div>
                            </section>
                        }

                        <section
                            class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-5 sm:p-6"
                        >
                            <div class="border-b border-zinc-800/80 pb-3">
                                <h2
                                    class="text-base font-semibold tracking-tight text-zinc-100"
                                >
                                    (t!(tv_request_seasons_title))
                                </h2>
                                <p class="mt-0.5 text-xs text-zinc-400">
                                    (t!(tv_request_seasons_hint))
                                </p>
                            </div>

                            <form
                                method="POST"
                                action=(href!(request_tv, tmdb_id: id))
                                class="mt-4 space-y-4"
                            >
                                <div
                                    class="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-3"
                                >
                                    for s in &regular_seasons {
                                        let season_status = season_status_map
                                            .get(&s.season_number)
                                            .map(String::as_str);
                                        let is_available = season_status == Some("available");
                                        <label
                                            class=(class!(
                                                "flex items-center justify-between gap-3 rounded-lg border border-zinc-800/90 bg-zinc-950/60 px-3.5 py-3 transition",
                                                "cursor-not-allowed opacity-60" if is_available else "cursor-pointer hover:border-zinc-700",
                                            ))
                                        >
                                            <div class="flex items-center gap-3">
                                                <input
                                                    type="checkbox"
                                                    name="season"
                                                    value=(s.season_number)
                                                    checked=(!is_available)
                                                    disabled=(is_available)
                                                    class="h-4 w-4 rounded border-zinc-700 bg-zinc-900 accent-zinc-100 disabled:opacity-35"
                                                >
                                                <div>
                                                    <div class="text-sm font-medium text-zinc-100">
                                                        if s.name.is_empty() {
                                                            (t!(media_season_n, number: s.season_number))
                                                        } else {
                                                            (&s.name)
                                                        }
                                                    </div>
                                                    <div class="font-mono text-xs tabular-nums text-zinc-500">
                                                        (t!(media_episodes_count, count: s.episode_count))
                                                    </div>
                                                </div>
                                            </div>
                                            if let Some(st) = season_status {
                                                status_badge(status: st)
                                            }
                                        </label>
                                    }
                                </div>

                                <div class="flex flex-wrap items-center gap-2.5">
                                    <input
                                        type="text"
                                        name="note"
                                        placeholder=(&tv_note_placeholder)
                                        disabled=(all_seasons_available)
                                        class="h-9 w-full max-w-sm rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 placeholder-zinc-500 outline-none focus:border-zinc-600 disabled:opacity-45"
                                    >
                                    <button
                                        type="submit"
                                        disabled=(all_seasons_available)
                                        class="h-9 rounded-lg bg-zinc-100 px-4 text-sm font-medium text-zinc-950 transition hover:bg-white disabled:cursor-not-allowed disabled:opacity-45"
                                    >
                                        if all_seasons_available {
                                            (t!(tv_all_seasons_available))
                                        } else if user.can_auto_approve_tv() {
                                            (t!(tv_request_seasons_auto))
                                        } else {
                                            (t!(tv_request_seasons_submit))
                                        }
                                    </button>
                                </div>
                            </form>
                        </section>

                        if !regular_seasons.is_empty() {
                            <section
                                class="space-y-4 rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-5 sm:p-6"
                            >
                                <div
                                    class="flex flex-wrap items-center justify-between gap-3 border-b border-zinc-800/80 pb-4"
                                >
                                    <h2
                                        class="text-base font-semibold tracking-tight text-zinc-100"
                                    >
                                        (t!(tv_episodes_heading))
                                    </h2>
                                    <div class="flex flex-wrap gap-1.5">
                                        for s in &regular_seasons {
                                            let snum = s.season_number;
                                            <button
                                                type="button"
                                                @click=$(|_e| {
                                                    active_season.set(snum);
                                                    search_season.set(0i32);
                                                    search_episode.set(0i32);
                                                })
                                                :class=$(if active_season.get() == snum {
                                                    "rounded-lg bg-zinc-100 px-3 py-1 text-xs font-medium text-zinc-950 transition"
                                                } else {
                                                    "rounded-lg border border-zinc-800 bg-zinc-950 px-3 py-1 text-xs font-medium text-zinc-400 transition hover:border-zinc-700 hover:text-zinc-100"
                                                })
                                            >
                                                "S"
                                                (s.season_number)
                                            </button>
                                        }
                                    </div>
                                </div>

                                tv_season_episodes_shard(
                                    tmdb_id: id,
                                    season: $(active_season.get()),
                                    active_season: active_season.clone(),
                                    search_season: search_season.clone(),
                                    search_episode: search_episode.clone()
                                )
                            </section>
                        }

                        if user.is_admin() {
                            quality_profile_panel(
                                action: &quality_action,
                                current_override: current_quality_profile.as_deref(),
                                available_profiles: &available_profiles,
                                default_profile: default_profile.as_deref()
                            )
                            tv_releases_shard(
                                tmdb_id: id,
                                season: $(search_season.get()),
                                episode: $(search_episode.get()),
                                search_season: search_season.clone(),
                                search_episode: search_episode.clone()
                            )
                        }

                        if !recommendations.is_empty() {
                            <section class="space-y-4 pt-2">
                                <h2
                                    class="text-base font-semibold tracking-tight text-zinc-100"
                                >
                                    (t!(detail_recommendations))
                                </h2>
                                <div
                                    class="grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6"
                                >
                                    for rec in recommendations.iter().take(12) {
                                        media_card(
                                            item: rec,
                                            local_status: rec_statuses
                                                .get(&rec.tmdb_id)
                                                .map(String::as_str)
                                        )
                                    }
                                </div>
                            </section>
                        }
                    </div>
                }
            }
        )
    })
}

#[route(POST "./quality-profile")]
pub async fn update_quality_profile(
    cx: &Cx,
    Form(form): Form<QualityProfileForm>,
) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);
    let base = href!(page, tmdb_id: id).resolve(cx);

    let show = match media::find_tv_show_by_tmdb(&state.db, id)
        .await
        .map_err(topcoat::Error::from_anyhow)?
    {
        Some(s) => s,
        None => {
            let details = state
                .tmdb
                .tv_details(id)
                .await
                .map_err(topcoat::Error::from_anyhow)?;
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
            .map_err(topcoat::Error::from_anyhow)?
        }
    };

    let prof = form.quality_profile.trim();
    let chosen = (!prof.is_empty() && state.config.indexers.quality_profiles.contains_key(prof))
        .then_some(prof);
    media::update_tv_show_quality_profile(&state.db, show.id, chosen)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    set_flash(cx, FlashMessage::success(FlashText::QualityProfileSaved));
    Ok(see_other(base))
}

#[route(POST "./language")]
pub async fn update_language(cx: &Cx, Form(form): Form<LanguageOverrideForm>) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);
    let base = href!(page, tmdb_id: id).resolve(cx);

    let show = match media::find_tv_show_by_tmdb(&state.db, id)
        .await
        .map_err(topcoat::Error::from_anyhow)?
    {
        Some(s) => s,
        None => {
            let details = state
                .tmdb
                .tv_details(id)
                .await
                .map_err(topcoat::Error::from_anyhow)?;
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
            .map_err(topcoat::Error::from_anyhow)?
        }
    };

    let (override_cfg, flash_text) = if form.mode == "reset" {
        (
            MediaLanguageOverride::default(),
            FlashText::LangOverrideReset,
        )
    } else {
        let raw_langs = vec![form.lang_1, form.lang_2, form.lang_3];
        let normalized = normalize_language_list(&raw_langs);
        let preferred = if normalized.is_empty() {
            None
        } else {
            Some(normalized)
        };
        (
            MediaLanguageOverride {
                preferred,
                prefer_dual_audio: parse_tri_bool(&form.prefer_dual_audio),
                strict: parse_tri_bool(&form.strict_languages),
            },
            FlashText::LangOverrideSaved,
        )
    };

    media::update_tv_show_language_override(&state.db, show.id, &override_cfg)
        .await
        .map_err(topcoat::Error::from_anyhow)?;

    set_flash(cx, FlashMessage::success(flash_text));
    Ok(see_other(base))
}

#[route(POST "./remove")]
pub async fn remove_tv(cx: &Cx, Form(form): Form<RemoveLibraryForm>) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);
    let delete_files = matches!(form.delete_files.trim(), "true" | "1" | "on");

    match importer::remove_tv_show_from_library(&state.db, &state.config.media, id, delete_files)
        .await
    {
        Ok(summary) => {
            set_flash(
                cx,
                FlashMessage::success(FlashText::LibraryItemRemoved {
                    title: summary.title,
                    files_deleted: summary.files_deleted,
                }),
            );
            Ok(see_other(href!(crate::app::library::page).resolve(cx)))
        }
        Err(err) => {
            set_flash(
                cx,
                FlashMessage::error(FlashText::Raw {
                    message: err.to_string(),
                }),
            );
            Ok(see_other(href!(page, tmdb_id: id).resolve(cx)))
        }
    }
}

#[shard]
async fn tv_season_episodes_shard(
    cx: &Cx,
    tmdb_id: i64,
    season: i32,
    active_season: Signal<i32>,
    search_season: Signal<i32>,
    search_episode: Signal<i32>,
) -> Result<impl View> {
    let user = require_user(cx).await?;
    let state: &AppState = context(cx);

    let season_details: std::result::Result<TvSeasonDetails, String> = state
        .tmdb
        .season_details(tmdb_id, season)
        .await
        .map_err(|e| {
            let err_str = e.to_string();
            t!(season_load_error, season: season, error: err_str.as_str())
                .resolve(cx)
                .into_owned()
        });

    let (local_season_monitored, local_episodes): (bool, HashMap<i32, Episode>) =
        match media::find_tv_show_by_tmdb(&state.db, tmdb_id)
            .await
            .ok()
            .flatten()
        {
            Some(show) => {
                let s_mon = media::list_seasons(&state.db, show.id)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .find(|s| s.season_number == season)
                    .is_some_and(|s| s.monitored);
                let eps = media::list_episodes(&state.db, show.id)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|e| e.season_number == season)
                    .map(|e| (e.episode_number, e))
                    .collect();
                (s_mon, eps)
            }
            None => (false, HashMap::new()),
        };
    let can_manage_tracking = user.can_auto_approve_tv();

    let season_code = format!("S{season:02}");
    let search_whole_label = t!(tv_search_whole_season, code: season_code.as_str())
        .resolve(cx)
        .into_owned();
    let ep_note_placeholder = t!(tv_episodes_note_placeholder).resolve(cx).into_owned();

    Ok(view! {
        match season_details {
            Err(err) => {
                alert_box(kind: "error", message: &err)
            }
            Ok(sd) => {
                let no_selectable_episodes = sd
                    .episodes
                    .iter()
                    .all(
                        |ep| {
                            local_episodes
                                    .get(&ep.episode_number)
                                    .map(|e| e.status.as_str())
                                == Some("available")
                        },
                    );
                <div class="space-y-4">
                    <div class="flex flex-wrap items-center justify-between gap-3">
                        <div class="text-sm font-medium text-zinc-200">
                            if sd.name.is_empty() {
                                (t!(media_season_n, number: season))
                            } else {
                                (&sd.name)
                            }
                            <span
                                class="ml-2 font-mono text-xs tabular-nums text-zinc-500"
                            >
                                (t!(media_episodes_count, count: sd.episodes.len()))
                            </span>
                        </div>
                        <div class="flex flex-wrap items-center gap-2">
                            if can_manage_tracking {
                                <form
                                    method="POST"
                                    action=(href!(toggle_season_monitor, tmdb_id: tmdb_id))
                                >
                                    <input type="hidden" name="season_number" value=(season)>
                                    <input
                                        type="hidden"
                                        name="monitored"
                                        value=(if local_season_monitored {
                                            "false"
                                        } else {
                                            "true"
                                        })
                                    >
                                    <button
                                        type="submit"
                                        class=(class!(
                                            "inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-xs font-medium transition",
                                            "border-amber-400/35 bg-amber-500/12 text-amber-200 hover:border-amber-400/60 hover:bg-amber-500/20" if local_season_monitored else "border-zinc-700 bg-zinc-900 text-zinc-300 hover:border-zinc-600 hover:bg-zinc-800 hover:text-white",
                                        ))
                                    >
                                        if local_season_monitored {
                                            <span class="h-1.5 w-1.5 rounded-full bg-amber-400"></span>
                                            (t!(tv_season_monitor_off))
                                        } else {
                                            (t!(tv_season_monitor_on))
                                        }
                                    </button>
                                </form>
                            }
                            if user.is_admin() {
                                <button
                                    type="button"
                                    @click=$(|_e| {
                                        search_season.set(season);
                                        search_episode.set(0i32);
                                    })
                                    class="rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs font-medium text-zinc-200 transition hover:border-zinc-600 hover:bg-zinc-800 hover:text-white"
                                >
                                    (&search_whole_label)
                                </button>
                            }
                        </div>
                    </div>

                    <form
                        id="tv-episodes-request-form"
                        method="POST"
                        action=(href!(request_tv, tmdb_id: tmdb_id))
                    >
                        <input type="hidden" name="active_season" value=(season)>
                    </form>

                    <div class="space-y-4">
                        <div
                            class="divide-y divide-zinc-800/70 rounded-lg border border-zinc-800/80 bg-zinc-950/70"
                        >
                            for ep in &sd.episodes {
                                let ep_num = ep.episode_number;
                                let local = local_episodes.get(&ep_num);
                                let local_status = local.map(|e| e.status.as_str());
                                let ep_monitored = local.is_some_and(|e| e.monitored);
                                let is_available = local_status == Some("available");
                                let is_downloading = local_status == Some("downloading");
                                let ep_code = format!(
                                    "S{:02}E{:02}",
                                    ep.season_number,
                                    ep_num,
                                );
                                let ep_value = format!("{}:{}", ep.season_number, ep_num);
                                let ep_row_id = format!(
                                    "ep-row-{}-{}",
                                    ep.season_number,
                                    ep_num,
                                );
                                let ep_cb_id = format!(
                                    "ep-cb-{}-{}",
                                    ep.season_number,
                                    ep_num,
                                );
                                let search_ep_label = t!(tv_search_episode, code: ep_code.as_str())
                                    .resolve(cx)
                                    .into_owned();

                                <div
                                    id=(ep_row_id)
                                    class="flex flex-col gap-3 px-4 py-3 transition hover:bg-zinc-900/60 sm:flex-row sm:items-center sm:justify-between"
                                >
                                    <label
                                        class="flex min-w-0 flex-1 cursor-pointer items-start gap-3"
                                    >
                                        <input
                                            id=(ep_cb_id)
                                            form="tv-episodes-request-form"
                                            type="checkbox"
                                            name="episode"
                                            value=(ep_value)
                                            :checked=$(active_season.get() < 0i32)
                                            disabled=(is_available)
                                            class="mt-1 h-4 w-4 rounded border-zinc-700 bg-zinc-900 accent-zinc-100 disabled:opacity-35"
                                        >
                                        <div class="min-w-0 flex-1">
                                            <div class="flex flex-wrap items-center gap-2">
                                                <span
                                                    class="font-mono text-xs font-medium tabular-nums text-zinc-400"
                                                >
                                                    (&ep_code)
                                                </span>
                                                <span class="text-sm font-medium text-zinc-100">
                                                    if ep.name.is_empty() {
                                                        (t!(media_episode_n, number: ep_num))
                                                    } else {
                                                        (&ep.name)
                                                    }
                                                </span>
                                                if let Some(ref air) = ep.air_date {
                                                    if !air.is_empty() {
                                                        <span
                                                            class="font-mono text-[11px] tabular-nums text-zinc-500"
                                                        >
                                                            (air)
                                                        </span>
                                                    }
                                                }
                                            </div>
                                            if !ep.overview.is_empty() {
                                                <p
                                                    class="mt-1 line-clamp-2 text-xs leading-relaxed text-zinc-400"
                                                >
                                                    (&ep.overview)
                                                </p>
                                            }
                                            if let Some(local_ep) = local {
                                                if let Some(ref ql) = local_ep.quality_label {
                                                    <span
                                                        class="mt-1 inline-block rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-[10px] text-zinc-300"
                                                    >
                                                        (ql)
                                                    </span>
                                                }
                                                if let Some(ref file_path) = local_ep.file_path {
                                                    <div
                                                        class="mt-1 truncate font-mono text-[11px] text-emerald-400/80"
                                                    >
                                                        (file_path)
                                                    </div>
                                                }
                                            }
                                        </div>
                                    </label>

                                    <div class="flex shrink-0 items-center gap-2 pl-7 sm:pl-0">
                                        if let Some(st) = local_status {
                                            status_badge(status: st)
                                        }
                                        if can_manage_tracking && !is_available && !is_downloading {
                                            <form
                                                method="POST"
                                                action=(href!(toggle_episode_monitor, tmdb_id: tmdb_id))
                                            >
                                                <input
                                                    type="hidden"
                                                    name="season_number"
                                                    value=(ep.season_number)
                                                >
                                                <input type="hidden" name="episode_number" value=(ep_num)>
                                                <input
                                                    type="hidden"
                                                    name="monitored"
                                                    value=(if ep_monitored { "false" } else { "true" })
                                                >
                                                <button
                                                    type="submit"
                                                    class=(class!(
                                                        "rounded-md border px-2 py-1 text-[11px] font-medium transition",
                                                        "border-amber-400/35 bg-amber-500/12 text-amber-200 hover:border-amber-400/60 hover:bg-amber-500/20" if ep_monitored else "border-zinc-800 bg-zinc-900 text-zinc-400 hover:border-zinc-700 hover:bg-zinc-800 hover:text-zinc-100",
                                                    ))
                                                >
                                                    if ep_monitored {
                                                        (t!(tv_episode_monitor_off))
                                                    } else {
                                                        (t!(tv_episode_monitor_on))
                                                    }
                                                </button>
                                            </form>
                                        }
                                        if user.is_admin() {
                                            <button
                                                type="button"
                                                @click=$(|_e| {
                                                    search_season.set(season);
                                                    search_episode.set(ep_num);
                                                })
                                                class="rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1 font-mono text-[11px] text-zinc-300 transition hover:border-zinc-700 hover:bg-zinc-800 hover:text-white"
                                            >
                                                (&search_ep_label)
                                            </button>
                                        }
                                    </div>
                                </div>
                            }
                        </div>

                        <div class="flex flex-wrap items-center gap-2.5">
                            <input
                                form="tv-episodes-request-form"
                                type="text"
                                name="note"
                                placeholder=(&ep_note_placeholder)
                                disabled=(no_selectable_episodes)
                                class="h-9 w-full max-w-sm rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 placeholder-zinc-500 outline-none focus:border-zinc-600 disabled:cursor-not-allowed disabled:opacity-50"
                            >
                            <button
                                form="tv-episodes-request-form"
                                type="submit"
                                disabled=(no_selectable_episodes)
                                class="h-9 rounded-lg bg-zinc-100 px-4 text-sm font-medium text-zinc-950 transition hover:bg-white disabled:cursor-not-allowed disabled:opacity-50"
                            >
                                if user.can_auto_approve_tv() {
                                    (t!(tv_request_episodes_auto))
                                } else {
                                    (t!(tv_request_episodes_submit))
                                }
                            </button>
                        </div>
                    </div>
                </div>
            }
        }
    })
}

#[route(POST "./track")]
pub async fn track_tv(cx: &Cx, Form(form): Form<TrackTvForm>) -> Result<SeeOther> {
    let _user = require_tv_manager(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);
    let base = href!(page, tmdb_id: id).resolve(cx);

    if form.action.trim() == "untrack" {
        match monitor::untrack_tv_show(state, id).await {
            Ok(Some(show)) => {
                set_flash(
                    cx,
                    FlashMessage::success(FlashText::TvUntracked { title: show.title }),
                );
            }
            Ok(None) => {}
            Err(err) => {
                set_flash(
                    cx,
                    FlashMessage::error(FlashText::Raw {
                        message: err.to_string(),
                    }),
                );
            }
        }
        return Ok(see_other(base));
    }

    let mode = TrackMode::from_form_str(&form.mode);
    match monitor::track_tv_show(state, id, mode).await {
        Ok(show) => {
            let text = match mode {
                TrackMode::AllMissing => FlashText::TvTrackedAll { title: show.title },
                TrackMode::FutureOnly => FlashText::TvTrackedFuture { title: show.title },
            };
            set_flash(cx, FlashMessage::success(text));
        }
        Err(err) => {
            set_flash(
                cx,
                FlashMessage::error(FlashText::Raw {
                    message: err.to_string(),
                }),
            );
        }
    }
    Ok(see_other(base))
}

#[route(POST "./monitor-season")]
pub async fn toggle_season_monitor(
    cx: &Cx,
    Form(form): Form<MonitorSeasonForm>,
) -> Result<SeeOther> {
    let _user = require_tv_manager(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);
    let base = href!(page, tmdb_id: id).resolve(cx);
    let redirect = format!("{base}?season={}", form.season_number);
    let monitored = matches!(form.monitored.trim(), "true" | "1" | "on");

    match monitor::toggle_season_monitoring(state, id, form.season_number, monitored).await {
        Ok(_) => {
            let text = if monitored {
                FlashText::TvSeasonMonitored {
                    season: form.season_number,
                }
            } else {
                FlashText::TvSeasonUnmonitored {
                    season: form.season_number,
                }
            };
            set_flash(cx, FlashMessage::success(text));
        }
        Err(err) => {
            set_flash(
                cx,
                FlashMessage::error(FlashText::Raw {
                    message: err.to_string(),
                }),
            );
        }
    }
    Ok(see_other(redirect))
}

#[route(POST "./monitor-episode")]
pub async fn toggle_episode_monitor(
    cx: &Cx,
    Form(form): Form<MonitorEpisodeForm>,
) -> Result<SeeOther> {
    let _user = require_tv_manager(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);
    let base = href!(page, tmdb_id: id).resolve(cx);
    let redirect = format!("{base}?season={}", form.season_number);
    let monitored = matches!(form.monitored.trim(), "true" | "1" | "on");
    let code = format!("S{:02}E{:02}", form.season_number, form.episode_number);

    match monitor::toggle_episode_monitoring(
        state,
        id,
        form.season_number,
        form.episode_number,
        monitored,
    )
    .await
    {
        Ok(_) => {
            let text = if monitored {
                FlashText::TvEpisodeMonitored { code }
            } else {
                FlashText::TvEpisodeUnmonitored { code }
            };
            set_flash(cx, FlashMessage::success(text));
        }
        Err(err) => {
            set_flash(
                cx,
                FlashMessage::error(FlashText::Raw {
                    message: err.to_string(),
                }),
            );
        }
    }
    Ok(see_other(redirect))
}

#[route(POST "./search-missing")]
pub async fn search_missing_tv(cx: &Cx) -> Result<SeeOther> {
    let _user = require_tv_manager(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);
    let base = href!(page, tmdb_id: id).resolve(cx);

    let show = match media::find_tv_show_by_tmdb(&state.db, id)
        .await
        .map_err(topcoat::Error::from_anyhow)?
    {
        Some(s) => s,
        None => {
            set_flash(cx, FlashMessage::info(FlashText::TvSearchMissingNone));
            return Ok(see_other(base));
        }
    };

    match monitor::search_wanted_episodes_for_show(state, show.id).await {
        Ok(summary) if summary.episodes_searched > 0 => {
            set_flash(
                cx,
                FlashMessage::success(FlashText::TvSearchMissingDone {
                    searched: summary.episodes_searched,
                    grabbed: summary.torrents_grabbed,
                }),
            );
        }
        Ok(_) => {
            set_flash(cx, FlashMessage::info(FlashText::TvSearchMissingNone));
        }
        Err(err) => {
            set_flash(
                cx,
                FlashMessage::error(FlashText::Raw {
                    message: err.to_string(),
                }),
            );
        }
    }
    Ok(see_other(base))
}

#[route(POST "./request")]
pub async fn request_tv(cx: &Cx, raw: Bytes) -> Result<SeeOther> {
    let user = require_user(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);

    let body_str = String::from_utf8_lossy(&raw);
    let mut seasons = Vec::new();
    let mut episodes = Vec::new();
    let mut note: Option<String> = None;
    let mut active_season: Option<i32> = None;

    for pair in body_str.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            let key = urlencoding::decode(k).unwrap_or_default();
            let plus_fixed = v.replace('+', " ");
            let val = urlencoding::decode(&plus_fixed).unwrap_or_default();
            if key == "season"
                && let Ok(num) = val.parse::<i32>()
            {
                seasons.push(num);
            } else if key == "episode"
                && let Some((s_str, e_str)) = val.split_once(':')
                && let (Ok(season), Ok(episode)) = (s_str.parse::<i32>(), e_str.parse::<i32>())
            {
                episodes.push(EpisodeRef { season, episode });
            } else if key == "active_season"
                && let Ok(num) = val.parse::<i32>()
            {
                active_season = Some(num);
            } else if key == "note" && !val.trim().is_empty() {
                note = Some(val.into_owned());
            }
        }
    }

    let base = href!(page, tmdb_id: id).resolve(cx);
    let redirect = match active_season {
        Some(s) if s > 0 => format!("{base}?season={s}"),
        _ => base.to_string(),
    };
    if seasons.is_empty() && episodes.is_empty() {
        set_flash(cx, FlashMessage::error(FlashText::TvSelectRequired));
        return Ok(see_other(redirect));
    }

    match requests::request_tv_selection(state, &user, id, seasons, episodes, note).await {
        Ok(req) => {
            let text = match req.status.as_str() {
                "downloading" => FlashText::TvReqDownloading,
                "approved" => FlashText::TvReqApproved,
                _ => FlashText::TvReqPending,
            };
            set_flash(cx, FlashMessage::success(text));
            Ok(see_other(redirect))
        }
        Err(err) => {
            set_flash(
                cx,
                FlashMessage::error(FlashText::Raw {
                    message: err.to_string(),
                }),
            );
            Ok(see_other(redirect))
        }
    }
}

#[route(POST "./grab")]
pub async fn grab_tv(cx: &Cx, Form(form): Form<GrabTvForm>) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);

    let base = href!(page, tmdb_id: id).resolve(cx);

    let show = match media::find_tv_show_by_tmdb(&state.db, id)
        .await
        .map_err(topcoat::Error::from_anyhow)?
    {
        Some(s) => s,
        None => {
            let details = state
                .tmdb
                .tv_details(id)
                .await
                .map_err(topcoat::Error::from_anyhow)?;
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
            .map_err(topcoat::Error::from_anyhow)?
        }
    };

    let ep_num = if form.episode_number > 0 {
        Some(form.episode_number)
    } else {
        None
    };

    if let Ok(sd) = state.tmdb.season_details(id, form.season_number).await {
        let season_row = media::upsert_season(
            &state.db,
            &UpsertSeason {
                tv_show_id: show.id,
                season_number: sd.season_number,
                name: sd.name,
                overview: sd.overview,
                poster_path: sd.poster_path,
                air_date: sd.air_date,
                episode_count: sd.episodes.len() as i32,
                monitored: ep_num.is_none(),
            },
        )
        .await
        .map_err(topcoat::Error::from_anyhow)?;

        for ep in sd.episodes {
            let monitored = ep_num.is_none() || ep_num == Some(ep.episode_number);
            let _ = media::upsert_episode(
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
                    monitored,
                },
            )
            .await;
        }
    }

    let info_hash = if form.info_hash.trim().is_empty() {
        None
    } else {
        Some(form.info_hash.as_str())
    };

    let target = GrabTarget {
        media_type: "tv".to_string(),
        movie_id: None,
        tv_show_id: Some(show.id),
        season_number: Some(form.season_number),
        episode_number: ep_num,
        request_id: None,
    };

    match requests::grab_release_with_quality(
        state,
        target,
        &form.title,
        &form.indexer,
        info_hash,
        &form.download_url,
        form.size_bytes,
        None,
        form.quality_score,
    )
    .await
    {
        Ok(dl) => {
            set_flash(
                cx,
                FlashMessage::success(FlashText::GrabSent { title: dl.title }),
            );
            Ok(see_other(base))
        }
        Err(err) => {
            set_flash(
                cx,
                FlashMessage::error(FlashText::Raw {
                    message: err.to_string(),
                }),
            );
            Ok(see_other(base))
        }
    }
}

#[shard]
async fn tv_releases_shard(
    cx: &Cx,
    tmdb_id: i64,
    season: i32,
    episode: i32,
    search_season: Signal<i32>,
    search_episode: Signal<i32>,
) -> Result<impl View> {
    let _admin = require_admin(cx).await?;
    let ep_opt = if episode > 0 { Some(episode) } else { None };
    let heading_target = match ep_opt {
        Some(ep) => {
            let code = format!("S{season:02}E{ep:02}");
            t!(releases_episode_target, code: code.as_str())
                .resolve(cx)
                .into_owned()
        }
        None => t!(releases_season_target, season: season)
            .resolve(cx)
            .into_owned(),
    };

    Ok(view! {
        if season > 0 {
            (live! {
                let close_loading_season = search_season.clone();
                let close_loading_episode = search_episode.clone();
                emit! {
                    <section
                        data-release-filter-root="1"
                        class="space-y-4 rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-5"
                    >
                        <div
                            class="flex items-start justify-between gap-3 border-b border-zinc-800/80 pb-3"
                        >
                            <div>
                                <h2
                                    class="text-base font-semibold tracking-tight text-zinc-100"
                                >
                                    (t!(releases_title))
                                    " — "
                                    (&heading_target)
                                </h2>
                                <p class="mt-0.5 text-xs text-zinc-400">
                                    (t!(releases_subtitle))
                                </p>
                            </div>
                            <button
                                type="button"
                                @click=$(|_e| {
                                    close_loading_season.set(0i32);
                                    close_loading_episode.set(0i32);
                                })
                                class="rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1 text-xs font-medium text-zinc-400 transition hover:border-zinc-700 hover:text-zinc-100"
                            >
                                (t!(releases_close))
                            </button>
                        </div>
                        <div
                            class="flex items-center gap-3 py-4 text-sm text-zinc-400"
                            role="status"
                            aria-live="polite"
                        >
                            <span
                                class="inline-block h-4 w-4 animate-spin rounded-full border-2 border-zinc-700 border-t-zinc-100"
                            ></span>
                            <span>(t!(releases_searching))</span>
                        </div>
                    </section>
                }?;

                let state: &AppState = context(cx);
                let local_show_row = media::find_tv_show_by_tmdb(&state.db, tmdb_id)
                    .await
                    .ok()
                    .flatten();
                let local_override = local_show_row
                    .as_ref()
                    .map(|s| s.language_override())
                    .unwrap_or_default();
                let quality_profile = local_show_row
                    .as_ref()
                    .and_then(|s| s.quality_profile.clone());
                let bl = match local_show_row.as_ref() {
                    Some(s) => blocklist::blocklist_set_for_tv(
                        &state.db,
                        s.id,
                        Some(season),
                        ep_opt,
                    ).await.unwrap_or_default(),
                    None => blocklist::BlocklistSet::default(),
                };
                let lang_pref = local_override.resolve(&state.config.media.languages);

                let (show_name, releases): (
                    String,
                    std::result::Result<Vec<ScoredRelease>, String>,
                ) = match state.tmdb.tv_details(tmdb_id).await {
                    Ok(details) => {
                        let res = requests::search_tv_releases_ex(
                            state,
                            &details.name,
                            details.original_name.as_deref(),
                            season,
                            ep_opt,
                            details.imdb_id().as_deref(),
                            details.original_language.as_deref(),
                            &lang_pref,
                            quality_profile.as_deref(),
                            Some(&bl),
                        ).await.map_err(
                            |e| {
                                let msg = e.to_string();
                                t!(releases_prowlarr_error, error: msg.as_str())
                                    .resolve(cx)
                                    .into_owned()
                            },
                        );
                        (details.name, res)
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        (
                            format!("TMDB #{tmdb_id}"),
                            Err(
                                t!(releases_tmdb_error, error: msg.as_str())
                                    .resolve(cx)
                                    .into_owned(),
                            ),
                        )
                    }
                };

                emit! {
                    <section
                        data-release-filter-root="1"
                        class="space-y-4 rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-5"
                    >
                        <div
                            class="flex items-start justify-between gap-3 border-b border-zinc-800/80 pb-3"
                        >
                            <div>
                                <h2
                                    class="text-base font-semibold tracking-tight text-zinc-100"
                                >
                                    (&show_name)
                                    " — "
                                    (&heading_target)
                                </h2>
                                <p class="mt-0.5 text-xs text-zinc-400">
                                    (t!(releases_subtitle))
                                </p>
                            </div>
                            <button
                                type="button"
                                @click=$(|_e| {
                                    search_season.set(0i32);
                                    search_episode.set(0i32);
                                })
                                class="rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1 text-xs font-medium text-zinc-400 transition hover:border-zinc-700 hover:text-zinc-100"
                            >
                                (t!(releases_close))
                            </button>
                        </div>

                        match releases {
                            Err(err) => {
                                alert_box(kind: "error", message: &err)
                            }
                            Ok(_list) if _list.is_empty() => {
                                <p class="py-3 text-sm text-zinc-400">
                                    (t!(releases_none_query))
                                </p>
                            }
                            Ok(list) => {
                                release_filter_bar()
                                <div class="overflow-x-auto">
                                    <table class="w-full text-left text-sm">
                                        <thead
                                            class="border-b border-zinc-800 text-[11px] font-medium uppercase tracking-wider text-zinc-500"
                                        >
                                            <tr>
                                                <th class="py-2.5 pr-4">(t!(releases_col_release))</th>
                                                <th class="px-3 py-2.5">(t!(releases_col_indexer))</th>
                                                <th class="px-3 py-2.5">(t!(releases_col_size))</th>
                                                <th class="px-3 py-2.5">(t!(releases_col_seeds))</th>
                                                <th class="px-3 py-2.5">(t!(releases_col_score))</th>
                                                <th class="py-2.5 pl-3 text-right">
                                                    (t!(releases_col_action))
                                                </th>
                                            </tr>
                                        </thead>
                                        <tbody class="divide-y divide-zinc-800/60">
                                            for scored in list.iter().take(40) {
                                                let seeders = scored.release.seeder_count();
                                                let grab_ep = if scored.meta.is_season_pack {
                                                    0
                                                } else {
                                                    ep_opt.or(scored.meta.episode).unwrap_or(0)
                                                };
                                                let row_res = scored
                                                    .meta
                                                    .resolution
                                                    .as_deref()
                                                    .unwrap_or("");
                                                <tr
                                                    data-release-row="1"
                                                    data-release-title=(&scored.release.title)
                                                    data-release-res=(row_res)
                                                    data-release-rejected=(if scored.rejected {
                                                        "1"
                                                    } else {
                                                        "0"
                                                    })
                                                    class="transition hover:bg-zinc-900/80"
                                                >
                                                    <td class="py-3 pr-4">
                                                        <div class="text-sm font-medium text-zinc-100">
                                                            (&scored.release.title)
                                                        </div>
                                                        <div class="mt-1.5 flex flex-wrap gap-1.5 text-[11px]">
                                                            if scored.meta.is_multi_season {
                                                                <span
                                                                    class="rounded bg-amber-500/15 px-1.5 py-0.5 text-amber-300"
                                                                >
                                                                    (t!(releases_multi_season))
                                                                </span>
                                                            } else if scored.meta.is_season_pack {
                                                                <span
                                                                    class="rounded bg-zinc-100/10 px-1.5 py-0.5 text-zinc-200"
                                                                >
                                                                    (t!(releases_season_pack))
                                                                </span>
                                                            } else if let (Some(s), Some(e)) = (
                                                                scored.meta.season,
                                                                scored.meta.episode,
                                                            ) {
                                                                <span
                                                                    class="rounded bg-sky-500/15 px-1.5 py-0.5 font-mono text-sky-300"
                                                                >
                                                                    (format!("S{s:02}E{e:02}"))
                                                                </span>
                                                            }
                                                            if let Some(ref res_tag) = scored.meta.resolution {
                                                                <span
                                                                    class="rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-zinc-200"
                                                                >
                                                                    (res_tag)
                                                                </span>
                                                            }
                                                            if let Some(ref codec) = scored.meta.codec {
                                                                <span
                                                                    class="rounded bg-zinc-800/80 px-1.5 py-0.5 font-mono text-zinc-400"
                                                                >
                                                                    (codec)
                                                                </span>
                                                            }
                                                            detected_audio_badges(audio: &scored.meta.audio)
                                                            if scored.blocklisted {
                                                                <span
                                                                    class="rounded bg-amber-500/15 px-1.5 py-0.5 text-amber-300"
                                                                >
                                                                    (t!(releases_blocklisted))
                                                                </span>
                                                            }
                                                            if scored.rejected {
                                                                <span
                                                                    class="rounded bg-rose-500/15 px-1.5 py-0.5 text-rose-300"
                                                                >
                                                                    (t!(releases_rejected))
                                                                </span>
                                                            }
                                                        </div>
                                                    </td>
                                                    <td
                                                        class="whitespace-nowrap px-3 py-3 text-xs text-zinc-400"
                                                    >
                                                        (&scored.release.indexer)
                                                    </td>
                                                    <td
                                                        class="whitespace-nowrap px-3 py-3 font-mono text-xs tabular-nums text-zinc-300"
                                                    >
                                                        (format_bytes(scored.release.size))
                                                    </td>
                                                    <td
                                                        class=(class!(
                                                            "whitespace-nowrap px-3 py-3 font-mono text-xs font-medium tabular-nums",
                                                            "text-emerald-400" if seeders > 0 else "text-red-400",
                                                        ))
                                                    >
                                                        (seeders)
                                                    </td>
                                                    <td
                                                        class="whitespace-nowrap px-3 py-3 font-mono text-xs font-medium tabular-nums text-zinc-200"
                                                    >
                                                        (scored.score)
                                                    </td>
                                                    <td class="whitespace-nowrap py-3 pl-3 text-right">
                                                        if let Some(dl_url) = scored.release.preferred_download_link(

                                                        ) {
                                                            <form
                                                                method="POST"
                                                                action=(href!(grab_tv, tmdb_id: tmdb_id))
                                                            >
                                                                <input type="hidden" name="season_number" value=(season)>
                                                                <input type="hidden" name="episode_number" value=(grab_ep)>
                                                                <input
                                                                    type="hidden"
                                                                    name="title"
                                                                    value=(&scored.release.title)
                                                                >
                                                                <input
                                                                    type="hidden"
                                                                    name="indexer"
                                                                    value=(&scored.release.indexer)
                                                                >
                                                                <input type="hidden" name="download_url" value=(dl_url)>
                                                                <input
                                                                    type="hidden"
                                                                    name="info_hash"
                                                                    value=(scored.release.info_hash.as_deref().unwrap_or(""))
                                                                >
                                                                <input
                                                                    type="hidden"
                                                                    name="size_bytes"
                                                                    value=(scored.release.size)
                                                                >
                                                                <input
                                                                    type="hidden"
                                                                    name="quality_score"
                                                                    value=(scored.score)
                                                                >
                                                                <button
                                                                    type="submit"
                                                                    class="rounded-md bg-zinc-100 px-3 py-1 text-xs font-medium text-zinc-950 transition hover:bg-white"
                                                                >
                                                                    (t!(releases_grab))
                                                                </button>
                                                            </form>
                                                        }
                                                    </td>
                                                </tr>
                                            }
                                        </tbody>
                                    </table>
                                </div>
                            }
                        }
                    </section>
                }
            })
        }
    })
}
