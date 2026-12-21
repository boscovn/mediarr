use serde::Deserialize;
use topcoat::Result;
use topcoat::context::{Cx, context, memoize};
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{StatusCode, href, module_param, page, route};
use topcoat::runtime::{Signal, shard, signal};
use topcoat::view::{View, class, emit, live, view};

use crate::components::{
    alert_box, app_shell, detected_audio_badges, language_override_panel, media_card,
    quality_profile_panel, release_filter_bar, status_badge,
};
use crate::db::blocklist;
use crate::db::media::{self, UpsertMovie};
use crate::db::requests as db_requests;
use crate::i18n::{active_locale_code, strip_isolates, t};
use crate::integrations::tmdb::{MovieDetails, is_not_found_error};
use crate::services::auth::{current_user, require_admin, require_user};
use crate::services::flash::{FlashMessage, FlashText, set_flash, take_flash};
use crate::services::importer;
use crate::services::languages::{
    MediaLanguageOverride, format_preference_summary, language_display_name,
    normalize_language_code, normalize_language_list,
};
use crate::services::monitor;
use crate::services::requests::{self, GrabTarget};
use crate::services::scorer::{ScoredRelease, format_bytes};
use crate::state::AppState;

module_param!(pub tmdb_id: i64 else bad_request);

#[derive(Deserialize)]
pub struct RequestMovieForm {
    #[serde(default)]
    pub note: String,
}

#[derive(Deserialize)]
pub struct GrabMovieForm {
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
pub struct MonitorMovieForm {
    #[serde(default)]
    pub monitored: String,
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

fn parse_tri_bool(val: &str) -> Option<bool> {
    match val.trim() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

#[memoize(as_ref)]
async fn load_movie_details(cx: &Cx, id: i64) -> std::result::Result<MovieDetails, (String, bool)> {
    let state: &AppState = context(cx);
    state
        .tmdb
        .movie_details(id)
        .await
        .map_err(|err| (err.to_string(), is_not_found_error(&err)))
}

#[page(
    with(Metadata::from_fn(
        async |cx| {
            if current_user(cx).await.ok().and_then(|u| u.as_ref()).is_some()
                && let Ok(&id) = tmdb_id(cx)
                && let Ok(movie) = load_movie_details(cx, id).await
                && !movie.title.is_empty() {
                return Ok(Metadata::new().title(format!("{} — Mediarr", movie.title)));
            }
            Ok(Metadata::new().title(t!(title_movie)))
        },
    ))
)]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let user = require_user(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);
    let ui_locale = active_locale_code(cx);
    let flash = take_flash(cx);

    let local_movie = media::find_movie_by_tmdb(&state.db, id)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    let latest_request = db_requests::find_latest_for_media(&state.db, "movie", id)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    let tmdb_details = load_movie_details(cx, id)
        .await
        .cloned()
        .map_err(Clone::clone);
    if let Err((_, true)) = tmdb_details {
        crate::app::set_response_status(cx, StatusCode::NOT_FOUND);
    }

    let search_open = signal(cx, || false);
    let remove_open = signal(cx, || false);
    let local_files_count: usize = local_movie
        .as_ref()
        .and_then(|m| m.file_path.as_deref())
        .filter(|p| !p.trim().is_empty())
        .map_or(0, |_| 1);

    let current_status = local_movie
        .as_ref()
        .map(|m| m.status.clone())
        .or_else(|| latest_request.as_ref().map(|r| r.status.clone()));
    let current_override = local_movie
        .as_ref()
        .map(|m| m.language_override())
        .unwrap_or_default();
    let effective_lang = current_override.resolve(&state.config.media.languages);
    let lang_action = href!(update_language, tmdb_id: id).resolve(cx);
    let quality_action = href!(update_quality_profile, tmdb_id: id).resolve(cx);
    let monitor_action = href!(toggle_monitor, tmdb_id: id).resolve(cx);
    let available_profiles: Vec<String> = state
        .config
        .indexers
        .quality_profiles
        .keys()
        .cloned()
        .collect();
    let default_profile = state.config.indexers.default_quality_profile.clone();
    let current_quality_profile = local_movie.as_ref().and_then(|m| m.quality_profile.clone());
    let current_quality_label = local_movie.as_ref().and_then(|m| m.quality_label.clone());
    let movie_monitored = local_movie.as_ref().is_some_and(|m| m.monitored);
    let can_monitor_movie = user.can_auto_approve_movies();

    let recommendations = if tmdb_details.is_ok() && state.tmdb.is_configured() {
        state
            .tmdb
            .movie_recommendations(id)
            .await
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let rec_ids: Vec<i64> = recommendations.iter().take(12).map(|m| m.tmdb_id).collect();
    let rec_statuses = media::movie_statuses_by_tmdb(&state.db, &rec_ids)
        .await
        .unwrap_or_default();

    let hide_releases_label = t!(movie_hide_releases).resolve(cx).into_owned();
    let search_prowlarr_label = t!(movie_search_prowlarr).resolve(cx).into_owned();
    let note_placeholder = t!(movie_note_placeholder).resolve(cx).into_owned();

    Ok(view! {
        app_shell(
            user: &user,
            active: "movies",
            match tmdb_details {
                Err((err_str, _)) => {
                    let err_text = t!(movie_load_error, error: err_str.as_str())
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
                Ok(movie) => {
                    let poster = state.tmdb.poster_url(
                        movie.poster_path.as_deref(),
                        "w500",
                    );
                    let backdrop = state.tmdb.backdrop_url(
                        movie.backdrop_path.as_deref(),
                    );
                    let year = movie.year();
                    let runtime = movie.runtime;
                    let imdb_id = movie.imdb_id();
                    let orig_lang_code = movie
                        .original_language
                        .as_deref()
                        .or_else(
                            || local_movie
                                    .as_ref()
                                    .and_then(|m| m.original_language.as_deref()),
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
                                            alt=(&movie.title)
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
                                                (t!(media_movie))
                                            </span>
                                            if let Some(ref st) = current_status {
                                                status_badge(status: st)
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
                                            if let Some(rt) = runtime {
                                                <span class="font-mono tabular-nums text-zinc-300">
                                                    (t!(media_minutes, count: rt))
                                                </span>
                                            }
                                            if movie.vote_average > 0.0 {
                                                <span
                                                    class="font-mono font-medium tabular-nums text-zinc-200"
                                                >
                                                    (format!("★ {:.1}", movie.vote_average))
                                                </span>
                                            }
                                        </div>

                                        <h1
                                            class="text-3xl font-semibold tracking-tight text-white sm:text-4xl"
                                        >
                                            (&movie.title)
                                        </h1>

                                        if let Some(ref tag) = movie.tagline {
                                            if !tag.is_empty() {
                                                <p class="text-sm text-zinc-400">(tag)</p>
                                            }
                                        }

                                        if !movie.genres.is_empty() {
                                            <div class="flex flex-wrap gap-1.5 pt-0.5">
                                                for g in &movie.genres {
                                                    <span
                                                        class="rounded-md border border-zinc-800 bg-zinc-950/60 px-2.5 py-0.5 text-xs text-zinc-300"
                                                    >
                                                        (&g.name)
                                                    </span>
                                                }
                                            </div>
                                        }

                                        <p class="max-w-3xl text-sm leading-relaxed text-zinc-300">
                                            if movie.overview.is_empty() {
                                                (t!(media_no_synopsis))
                                            } else {
                                                (&movie.overview)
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
                                            if let Some(ref ql) = current_quality_label {
                                                <span
                                                    class="rounded-md border border-emerald-500/25 bg-emerald-500/10 px-2.5 py-1 font-mono text-[11px] text-emerald-300"
                                                >
                                                    (t!(quality_current_label, quality: ql.as_str()))
                                                </span>
                                            }
                                        </div>

                                        if let Some(ref lm) = local_movie {
                                            if let Some(ref path) = lm.file_path {
                                                <div
                                                    class="inline-block rounded-lg border border-emerald-500/20 bg-emerald-500/10 px-3 py-1.5 font-mono text-xs text-emerald-300"
                                                >
                                                    (t!(library_path_prefix))
                                                    " · "
                                                    (path)
                                                </div>
                                            }
                                        }
                                    </div>

                                    <div class="flex flex-wrap items-center gap-2.5 pt-1">
                                        if !matches!(
                                                current_status.as_deref(),
                                                Some("available" | "downloading"),
                                            )
                                            && (user.is_admin()
                                                    || current_status.as_deref() != Some("requested")) {
                                            <form
                                                method="POST"
                                                action=(href!(request_movie, tmdb_id: id))
                                                class="flex flex-wrap items-center gap-2"
                                            >
                                                <input
                                                    type="text"
                                                    name="note"
                                                    placeholder=(&note_placeholder)
                                                    class="h-9 rounded-lg border border-zinc-800 bg-zinc-950/80 px-3 text-sm text-zinc-100 placeholder-zinc-500 outline-none transition focus:border-zinc-600"
                                                >
                                                <button
                                                    type="submit"
                                                    class="h-9 rounded-lg bg-zinc-100 px-4 text-sm font-medium text-zinc-950 transition hover:bg-white"
                                                >
                                                    if user.can_auto_approve_movies() {
                                                        (t!(movie_request_auto))
                                                    } else {
                                                        (t!(movie_request_submit))
                                                    }
                                                </button>
                                            </form>
                                        }

                                        if can_monitor_movie {
                                            <form method="POST" action=(&monitor_action)>
                                                <input
                                                    type="hidden"
                                                    name="monitored"
                                                    value=(if movie_monitored { "false" } else { "true" })
                                                >
                                                <button
                                                    type="submit"
                                                    class=(class!(
                                                        "h-9 rounded-lg border px-3.5 text-sm font-medium transition",
                                                        "border-amber-400/40 bg-amber-500/12 text-amber-200 hover:border-amber-400/60 hover:bg-amber-500/20" if movie_monitored else "border-zinc-800 bg-zinc-900/90 text-zinc-200 hover:border-zinc-700 hover:bg-zinc-800 hover:text-white",
                                                    ))
                                                >
                                                    if movie_monitored {
                                                        (t!(movie_monitor_off))
                                                    } else {
                                                        (t!(movie_monitor_on))
                                                    }
                                                </button>
                                            </form>
                                        }

                                        if user.is_admin() {
                                            <button
                                                type="button"
                                                @click=$(|_e| search_open.set(!search_open.get()))
                                                class="h-9 rounded-lg border border-zinc-800 bg-zinc-900/90 px-3.5 text-sm font-medium text-zinc-200 transition hover:border-zinc-700 hover:bg-zinc-800 hover:text-white"
                                            >
                                                $(if search_open.get() {
                                                    hide_releases_label
                                                } else {
                                                    search_prowlarr_label
                                                })
                                            </button>
                                            if local_movie.is_some() {
                                                <button
                                                    type="button"
                                                    @click=$(|_e| remove_open.set(true))
                                                    class="h-9 rounded-lg border border-rose-500/35 bg-rose-950/30 px-3.5 text-sm font-medium text-rose-300 transition hover:border-rose-500/50 hover:bg-rose-950/60 hover:text-rose-200"
                                                >
                                                    (t!(library_remove_button))
                                                </button>
                                            }
                                        }

                                        if let Some(ref imdb) = imdb_id {
                                            <a
                                                href=(format!("https://www.imdb.com/title/{imdb}/"))
                                                target="_blank"
                                                rel="noreferrer"
                                                class="inline-flex h-9 items-center rounded-lg border border-zinc-800 px-3 font-mono text-xs text-zinc-400 transition hover:border-zinc-700 hover:text-zinc-100"
                                            >
                                                "IMDb ↗"
                                            </a>
                                        }
                                    </div>
                                </div>
                            </div>
                        </section>

                        if user.is_admin() {
                            if local_movie.is_some() {
                                let remove_modal_title = strip_isolates(
                                    &t!(library_remove_modal_title, title: movie.title.as_str()).resolve(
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
                                            action=(href!(remove_movie, tmdb_id: id))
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
                            quality_profile_panel(
                                action: &quality_action,
                                current_override: current_quality_profile.as_deref(),
                                available_profiles: &available_profiles,
                                default_profile: default_profile.as_deref()
                            )
                            language_override_panel(
                                action: &lang_action,
                                original_language: orig_lang_code.as_deref(),
                                current_override: &current_override,
                                effective: &effective_lang
                            )
                            movie_releases_shard(
                                tmdb_id: id,
                                active: $(search_open.get()),
                                search_open: search_open.clone()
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

    let movie = match media::find_movie_by_tmdb(&state.db, id)
        .await
        .map_err(topcoat::Error::from_anyhow)?
    {
        Some(m) => m,
        None => {
            let details = state
                .tmdb
                .movie_details(id)
                .await
                .map_err(topcoat::Error::from_anyhow)?;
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
            .await
            .map_err(topcoat::Error::from_anyhow)?
        }
    };

    let prof = form.quality_profile.trim();
    let chosen = (!prof.is_empty() && state.config.indexers.quality_profiles.contains_key(prof))
        .then_some(prof);
    media::update_movie_quality_profile(&state.db, movie.id, chosen)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    set_flash(cx, FlashMessage::success(FlashText::QualityProfileSaved));
    Ok(see_other(base))
}

#[route(POST "./monitor")]
pub async fn toggle_monitor(cx: &Cx, Form(form): Form<MonitorMovieForm>) -> Result<SeeOther> {
    let user = require_user(cx).await?;
    if !user.can_auto_approve_movies() {
        return Err(topcoat::router::error::forbidden().into());
    }
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);
    let base = href!(page, tmdb_id: id).resolve(cx);
    let monitored = matches!(form.monitored.trim(), "true" | "1" | "on");

    match monitor::toggle_movie_monitoring(state, id, monitored).await {
        Ok(Some(movie)) => {
            let msg = if monitored {
                FlashText::MovieMonitored { title: movie.title }
            } else {
                FlashText::MovieUnmonitored { title: movie.title }
            };
            set_flash(cx, FlashMessage::success(msg));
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
    Ok(see_other(base))
}

#[route(POST "./language")]
pub async fn update_language(cx: &Cx, Form(form): Form<LanguageOverrideForm>) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);
    let base = href!(page, tmdb_id: id).resolve(cx);

    let movie = match media::find_movie_by_tmdb(&state.db, id)
        .await
        .map_err(topcoat::Error::from_anyhow)?
    {
        Some(m) => m,
        None => {
            let details = state
                .tmdb
                .movie_details(id)
                .await
                .map_err(topcoat::Error::from_anyhow)?;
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

    media::update_movie_language_override(&state.db, movie.id, &override_cfg)
        .await
        .map_err(topcoat::Error::from_anyhow)?;

    set_flash(cx, FlashMessage::success(flash_text));
    Ok(see_other(base))
}

#[route(POST "./remove")]
pub async fn remove_movie(cx: &Cx, Form(form): Form<RemoveLibraryForm>) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);
    let delete_files = matches!(form.delete_files.trim(), "true" | "1" | "on");

    match importer::remove_movie_from_library(&state.db, &state.config.media, id, delete_files)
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

#[route(POST "./request")]
pub async fn request_movie(cx: &Cx, Form(form): Form<RequestMovieForm>) -> Result<SeeOther> {
    let user = require_user(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);

    let note = if form.note.trim().is_empty() {
        None
    } else {
        Some(form.note)
    };

    let base = href!(page, tmdb_id: id).resolve(cx);
    match requests::request_movie(state, &user, id, note).await {
        Ok(req) => {
            let text = match req.status.as_str() {
                "downloading" => FlashText::MovieReqDownloading,
                "approved" => FlashText::MovieReqApproved,
                "available" => FlashText::MovieReqAvailable,
                _ => FlashText::MovieReqPending,
            };
            set_flash(cx, FlashMessage::success(text));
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

#[route(POST "./grab")]
pub async fn grab_movie(cx: &Cx, Form(form): Form<GrabMovieForm>) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);

    let base = href!(page, tmdb_id: id).resolve(cx);

    let movie = match media::find_movie_by_tmdb(&state.db, id)
        .await
        .map_err(topcoat::Error::from_anyhow)?
    {
        Some(m) => m,
        None => {
            let details = state
                .tmdb
                .movie_details(id)
                .await
                .map_err(topcoat::Error::from_anyhow)?;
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
            .await
            .map_err(topcoat::Error::from_anyhow)?
        }
    };

    let info_hash = if form.info_hash.trim().is_empty() {
        None
    } else {
        Some(form.info_hash.as_str())
    };

    let target = GrabTarget {
        media_type: "movie".to_string(),
        movie_id: Some(movie.id),
        tv_show_id: None,
        season_number: None,
        episode_number: None,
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
async fn movie_releases_shard(
    cx: &Cx,
    tmdb_id: i64,
    active: bool,
    search_open: Signal<bool>,
) -> Result<impl View> {
    let _admin = require_admin(cx).await?;

    Ok(view! {
        if active {
            (live! {
                let close_loading = search_open.clone();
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
                                </h2>
                                <p class="mt-0.5 text-xs text-zinc-400">
                                    (t!(releases_subtitle))
                                </p>
                            </div>
                            <button
                                type="button"
                                @click=$(|_e| close_loading.set(false))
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
                let local_movie_row = media::find_movie_by_tmdb(&state.db, tmdb_id)
                    .await
                    .ok()
                    .flatten();
                let local_override = local_movie_row
                    .as_ref()
                    .map(|m| m.language_override())
                    .unwrap_or_default();
                let quality_profile = local_movie_row
                    .as_ref()
                    .and_then(|m| m.quality_profile.clone());
                let bl = match local_movie_row.as_ref() {
                    Some(m) => blocklist::blocklist_set_for_movie(&state.db, m.id).await.unwrap_or_default(

                    ),
                    None => blocklist::BlocklistSet::default(),
                };
                let lang_pref = local_override.resolve(&state.config.media.languages);

                let res: std::result::Result<Vec<ScoredRelease>, String> = match state.tmdb.movie_details(
                    tmdb_id,
                ).await {
                    Ok(details) => requests::search_movie_releases_ex(
                        state,
                        &details.title,
                        details.original_title.as_deref(),
                        details.year(),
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
                    ),
                    Err(err) => {
                        let msg = err.to_string();
                        Err(
                            t!(releases_tmdb_error, error: msg.as_str())
                                .resolve(cx)
                                .into_owned(),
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
                                    (t!(releases_title))
                                </h2>
                                <p class="mt-0.5 text-xs text-zinc-400">
                                    (t!(releases_subtitle))
                                </p>
                            </div>
                            <button
                                type="button"
                                @click=$(|_e| search_open.set(false))
                                class="rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1 text-xs font-medium text-zinc-400 transition hover:border-zinc-700 hover:text-zinc-100"
                            >
                                (t!(releases_close))
                            </button>
                        </div>

                        match res {
                            Err(err) => {
                                alert_box(kind: "error", message: &err)
                            }
                            Ok(_list) if _list.is_empty() => {
                                <p class="py-3 text-sm text-zinc-400">
                                    (t!(releases_none))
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
                                                            if let Some(ref res_tag) = scored.meta.resolution {
                                                                <span
                                                                    class="rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-zinc-200"
                                                                >
                                                                    (res_tag)
                                                                </span>
                                                            }
                                                            if let Some(ref src) = scored.meta.source {
                                                                <span
                                                                    class="rounded bg-zinc-800/80 px-1.5 py-0.5 text-zinc-300"
                                                                >
                                                                    (src)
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
                                                                action=(href!(grab_movie, tmdb_id: tmdb_id))
                                                            >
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
