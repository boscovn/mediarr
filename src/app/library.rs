use serde::Deserialize;
use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, page, query_params, route};
use topcoat::runtime::{Signal, shard, signal};
use topcoat::view::{View, view};

use crate::components::{alert_box, app_shell, media_card};
use crate::db::media;
use crate::i18n::{strip_isolates, t};
use crate::integrations::tmdb::{MediaKind, MediaSummary};
use crate::services::auth::{require_admin, require_user};
use crate::services::flash::{FlashMessage, FlashText, set_flash, take_flash};
use crate::services::importer;
use crate::state::AppState;

#[query_params]
struct LibraryQuery {
    q: Option<String>,
    sort: Option<String>,
}

#[derive(Deserialize)]
pub struct RemoveLibraryItemForm {
    pub media_type: String,
    pub tmdb_id: i64,
    #[serde(default)]
    pub delete_files: String,
}

#[page(with(Metadata::new().title(t!(title_library))))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let user = require_user(cx).await?;
    let state: &AppState = context(cx);
    let flash = take_flash(cx);

    let qp = query_params::<LibraryQuery>(cx).ok();
    let search_q = qp
        .as_ref()
        .and_then(|q| q.q.clone())
        .unwrap_or_default()
        .trim()
        .to_string();
    let sort_key = qp
        .as_ref()
        .and_then(|q| q.sort.clone())
        .unwrap_or_else(|| "recent".to_string());

    let mut movies = media::list_movies(&state.db, None)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    let mut shows = media::list_tv_shows(&state.db, None)
        .await
        .map_err(topcoat::Error::from_anyhow)?;

    if !search_q.is_empty() {
        let needle = search_q.to_ascii_lowercase();
        movies.retain(|m| {
            m.title.to_ascii_lowercase().contains(&needle)
                || m.original_title
                    .as_deref()
                    .is_some_and(|o| o.to_ascii_lowercase().contains(&needle))
        });
        shows.retain(|s| {
            s.title.to_ascii_lowercase().contains(&needle)
                || s.original_name
                    .as_deref()
                    .is_some_and(|o| o.to_ascii_lowercase().contains(&needle))
        });
    }

    match sort_key.as_str() {
        "title" => {
            movies.sort_by(|a, b| {
                a.title
                    .to_ascii_lowercase()
                    .cmp(&b.title.to_ascii_lowercase())
            });
            shows.sort_by(|a, b| {
                a.title
                    .to_ascii_lowercase()
                    .cmp(&b.title.to_ascii_lowercase())
            });
        }
        "year_desc" => {
            movies.sort_by(|a, b| b.year.cmp(&a.year).then_with(|| a.title.cmp(&b.title)));
            shows.sort_by(|a, b| b.year.cmp(&a.year).then_with(|| a.title.cmp(&b.title)));
        }
        "year_asc" => {
            movies.sort_by(|a, b| {
                a.year
                    .unwrap_or(i32::MAX)
                    .cmp(&b.year.unwrap_or(i32::MAX))
                    .then_with(|| a.title.cmp(&b.title))
            });
            shows.sort_by(|a, b| {
                a.year
                    .unwrap_or(i32::MAX)
                    .cmp(&b.year.unwrap_or(i32::MAX))
                    .then_with(|| a.title.cmp(&b.title))
            });
        }
        _ => {}
    }

    let base_href = href!(page).resolve(cx);
    let filter_placeholder = t!(filter_title_placeholder).resolve(cx).into_owned();

    let movie_cards: Vec<(MediaSummary, String)> = movies
        .into_iter()
        .map(|m| {
            let status = m.status.clone();
            (
                MediaSummary {
                    tmdb_id: m.tmdb_id,
                    kind: MediaKind::Movie,
                    title: m.title,
                    overview: m.overview,
                    year: m.year,
                    poster_path: m.poster_path,
                    backdrop_path: m.backdrop_path,
                    vote_average: 0.0,
                    original_language: m.original_language,
                    genre_ids: Vec::new(),
                },
                status,
            )
        })
        .collect();

    let show_cards: Vec<(MediaSummary, String, bool)> = shows
        .into_iter()
        .map(|t| {
            let status = t.status.clone();
            let monitored = t.monitored;
            (
                MediaSummary {
                    tmdb_id: t.tmdb_id,
                    kind: MediaKind::Tv,
                    title: t.title,
                    overview: t.overview,
                    year: t.year,
                    poster_path: t.poster_path,
                    backdrop_path: t.backdrop_path,
                    vote_average: 0.0,
                    original_language: t.original_language,
                    genre_ids: Vec::new(),
                },
                status,
                monitored,
            )
        })
        .collect();

    let remove_kind = signal(cx, || 0i32);
    let remove_tmdb_id = signal(cx, || 0i64);
    let remove_label = t!(library_remove_button).resolve(cx).into_owned();

    Ok(view! {
        app_shell(
            user: &user,
            active: "library",
            <div class="space-y-8">
                <div class="flex flex-wrap items-center justify-between gap-4">
                    <div>
                        <h1 class="text-2xl font-semibold tracking-tight text-zinc-50">
                            (t!(nav_library))
                        </h1>
                        <p class="mt-1 text-sm text-zinc-400">(t!(library_subtitle))</p>
                    </div>

                    if user.is_admin() {
                        <form method="POST" action=(href!(scan))>
                            <button
                                type="submit"
                                class="rounded-lg border border-zinc-800 bg-zinc-900 px-3.5 py-2 text-xs font-medium text-zinc-200 transition hover:border-zinc-700 hover:bg-zinc-800 hover:text-white"
                            >
                                (t!(library_scan_local_button))
                            </button>
                        </form>
                    }
                </div>

                if let Some(ref fl) = flash {
                    alert_box(kind: fl.kind.as_str(), message: &fl.message)
                }

                <form
                    method="GET"
                    action=(&base_href)
                    class="flex flex-wrap items-center gap-2"
                >
                    <input
                        type="search"
                        name="q"
                        value=(&search_q)
                        placeholder=(&filter_placeholder)
                        class="h-9 w-52 rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-xs text-zinc-100 placeholder-zinc-500 outline-none focus:border-zinc-600 sm:w-64"
                    >
                    <select
                        name="sort"
                        class="h-9 rounded-lg border border-zinc-800 bg-zinc-950 pl-2.5 pr-8 text-xs text-zinc-100 outline-none focus:border-zinc-600"
                    >
                        <option value="recent" selected=(sort_key == "recent")>
                            (t!(sort_recent))
                        </option>
                        <option value="title" selected=(sort_key == "title")>
                            (t!(sort_title))
                        </option>
                        <option value="year_desc" selected=(sort_key == "year_desc")>
                            (t!(sort_year_desc))
                        </option>
                        <option value="year_asc" selected=(sort_key == "year_asc")>
                            (t!(sort_year_asc))
                        </option>
                    </select>
                    <button
                        type="submit"
                        class="h-9 rounded-lg border border-zinc-800 bg-zinc-900 px-3 text-xs font-medium text-zinc-200 transition hover:border-zinc-700 hover:text-white"
                    >
                        (t!(filter_apply))
                    </button>
                </form>

                <section class="space-y-4">
                    <div class="flex items-baseline gap-2.5">
                        <h2
                            class="text-base font-semibold tracking-tight text-zinc-100"
                        >
                            (t!(nav_movies))
                        </h2>
                        <span class="font-mono text-xs tabular-nums text-zinc-500">
                            (movie_cards.len())
                        </span>
                    </div>

                    if movie_cards.is_empty() {
                        <p
                            class="rounded-xl border border-dashed border-zinc-800 bg-zinc-900/30 p-8 text-sm text-zinc-400"
                        >
                            (t!(movies_empty_all))
                        </p>
                    } else {
                        <div
                            class="grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6"
                        >
                            for (item, status) in &movie_cards {
                                let item_id = item.tmdb_id;
                                <div class="group/card relative">
                                    media_card(item: item, local_status: Some(status.as_str()))
                                    if user.is_admin() {
                                        <button
                                            type="button"
                                            title=(&remove_label)
                                            aria-label=(&remove_label)
                                            @click=$(|_e| {
                                                remove_kind.set(1i32);
                                                remove_tmdb_id.set(item_id);
                                            })
                                            class="absolute right-2 top-2 z-10 flex h-7 w-7 items-center justify-center rounded-full border border-rose-500/40 bg-zinc-950/85 text-xs font-semibold text-rose-300 opacity-0 backdrop-blur-sm transition hover:border-rose-400 hover:bg-rose-600 hover:text-white focus:opacity-100 group-hover/card:opacity-100"
                                        >
                                            "×"
                                        </button>
                                    }
                                </div>
                            }
                        </div>
                    }
                </section>

                <section class="space-y-4">
                    <div class="flex items-baseline gap-2.5">
                        <h2
                            class="text-base font-semibold tracking-tight text-zinc-100"
                        >
                            (t!(nav_tv))
                        </h2>
                        <span class="font-mono text-xs tabular-nums text-zinc-500">
                            (show_cards.len())
                        </span>
                    </div>

                    if show_cards.is_empty() {
                        <p
                            class="rounded-xl border border-dashed border-zinc-800 bg-zinc-900/30 p-8 text-sm text-zinc-400"
                        >
                            (t!(library_series_empty))
                        </p>
                    } else {
                        <div
                            class="grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6"
                        >
                            for (item, status, monitored) in &show_cards {
                                let item_id = item.tmdb_id;
                                <div class="group/card relative">
                                    media_card(item: item, local_status: Some(status.as_str()))
                                    if *monitored {
                                        <span
                                            class="pointer-events-none absolute left-2 top-2 z-10 inline-flex items-center gap-1.5 rounded-full bg-zinc-950/85 px-2 py-0.5 text-[11px] font-medium text-amber-300 ring-1 ring-amber-400/40 shadow-sm shadow-black/60 backdrop-blur-md"
                                        >
                                            <span class="h-1.5 w-1.5 rounded-full bg-amber-400"></span>
                                            (t!(tv_tracking_badge))
                                        </span>
                                    }
                                    if user.is_admin() {
                                        <button
                                            type="button"
                                            title=(&remove_label)
                                            aria-label=(&remove_label)
                                            @click=$(|_e| {
                                                remove_kind.set(2i32);
                                                remove_tmdb_id.set(item_id);
                                            })
                                            class="absolute right-2 top-2 z-10 flex h-7 w-7 items-center justify-center rounded-full border border-rose-500/40 bg-zinc-950/85 text-xs font-semibold text-rose-300 opacity-0 backdrop-blur-sm transition hover:border-rose-400 hover:bg-rose-600 hover:text-white focus:opacity-100 group-hover/card:opacity-100"
                                        >
                                            "×"
                                        </button>
                                    }
                                </div>
                            }
                        </div>
                    }
                </section>

                if user.is_admin() {
                    remove_library_modal_shard(
                        media_kind: $(remove_kind.get()),
                        tmdb_id: $(remove_tmdb_id.get()),
                        remove_kind: remove_kind.clone(),
                        remove_tmdb_id: remove_tmdb_id.clone()
                    )
                }
            </div>
        )
    })
}

#[shard]
async fn remove_library_modal_shard(
    cx: &Cx,
    media_kind: i32,
    tmdb_id: i64,
    remove_kind: Signal<i32>,
    remove_tmdb_id: Signal<i64>,
) -> Result<impl View> {
    let _admin = require_admin(cx).await?;
    let state: &AppState = context(cx);

    let target: Option<(&'static str, String, usize)> = if media_kind == 1 && tmdb_id > 0 {
        media::find_movie_by_tmdb(&state.db, tmdb_id)
            .await
            .ok()
            .flatten()
            .map(|m| {
                let count = m
                    .file_path
                    .as_deref()
                    .filter(|p| !p.trim().is_empty())
                    .map_or(0, |_| 1);
                ("movie", m.title, count)
            })
    } else if media_kind == 2 && tmdb_id > 0 {
        match media::find_tv_show_by_tmdb(&state.db, tmdb_id)
            .await
            .ok()
            .flatten()
        {
            Some(show) => {
                let count = media::list_episodes(&state.db, show.id)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|e| e.file_path.as_deref().is_some_and(|p| !p.trim().is_empty()))
                    .count();
                Some(("tv", show.title, count))
            }
            None => None,
        }
    } else {
        None
    };

    Ok(view! {
        if let Some((media_type, title, local_files_count)) = target {
            let remove_modal_title = strip_isolates(
                &t!(library_remove_modal_title, title: title.as_str()).resolve(cx),
            );
            <div
                class="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
                role="dialog"
                aria-modal="true"
            >
                <div
                    class="w-full max-w-md space-y-4 rounded-2xl border border-zinc-800 bg-zinc-950 p-6 shadow-2xl shadow-black/80"
                >
                    <div class="space-y-1.5">
                        <h2 class="text-lg font-semibold tracking-tight text-white">
                            (&remove_modal_title)
                        </h2>
                        <p class="text-sm leading-relaxed text-zinc-400">
                            (t!(library_remove_modal_desc))
                        </p>
                    </div>

                    <form method="POST" action=(href!(remove_item)) class="space-y-4">
                        <input type="hidden" name="media_type" value=(media_type)>
                        <input type="hidden" name="tmdb_id" value=(tmdb_id)>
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
                                @click=$(|_e| {
                                    remove_kind.set(0i32);
                                    remove_tmdb_id.set(0i64);
                                })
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
    })
}

#[route(POST "./remove")]
pub async fn remove_item(cx: &Cx, Form(form): Form<RemoveLibraryItemForm>) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);
    let delete_files = matches!(form.delete_files.trim(), "true" | "1" | "on");

    let result = match form.media_type.as_str() {
        "movie" => {
            importer::remove_movie_from_library(
                &state.db,
                &state.config.media,
                form.tmdb_id,
                delete_files,
            )
            .await
        }
        "tv" => {
            importer::remove_tv_show_from_library(
                &state.db,
                &state.config.media,
                form.tmdb_id,
                delete_files,
            )
            .await
        }
        other => Err(anyhow::anyhow!("Unsupported media type: {other}")),
    };

    match result {
        Ok(summary) => {
            set_flash(
                cx,
                FlashMessage::success(FlashText::LibraryItemRemoved {
                    title: summary.title,
                    files_deleted: summary.files_deleted,
                }),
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

#[route(POST "./scan")]
pub async fn scan(cx: &Cx) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);

    match importer::scan_libraries_with_tmdb(&state.db, &state.config.media, Some(&state.tmdb))
        .await
    {
        Ok(summary) => {
            set_flash(
                cx,
                FlashMessage::success(FlashText::LibraryScanDone {
                    movies: summary.movies_matched,
                    episodes: summary.episodes_matched,
                }),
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
