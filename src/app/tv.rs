pub mod tmdb_id;

use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, page, query_params, route};
use topcoat::view::{View, class, view};

use crate::components::{alert_box, app_shell, media_card};
use crate::db::media;
use crate::i18n::t;
use crate::integrations::tmdb::{MediaKind, MediaSummary};
use crate::services::auth::{require_admin, require_user};
use crate::services::flash::{FlashMessage, FlashText, set_flash, take_flash};
use crate::services::importer;
use crate::state::AppState;

#[query_params]
struct TvShowsQuery {
    status: Option<String>,
    q: Option<String>,
    sort: Option<String>,
    page: Option<usize>,
}

const PAGE_SIZE: usize = 36;

fn build_tv_url(base: &str, status: &str, q: &str, sort: &str, page_num: usize) -> String {
    let mut params = Vec::new();
    if status != "all" {
        params.push(format!("status={}", urlencoding::encode(status)));
    }
    if !q.is_empty() {
        params.push(format!("q={}", urlencoding::encode(q)));
    }
    if sort != "recent" {
        params.push(format!("sort={}", urlencoding::encode(sort)));
    }
    if page_num > 1 {
        params.push(format!("page={page_num}"));
    }
    if params.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", params.join("&"))
    }
}

#[page(with(Metadata::new().title(t!(title_tv))))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let user = require_user(cx).await?;
    let state: &AppState = context(cx);

    let qp = query_params::<TvShowsQuery>(cx).ok();
    let status_filter = qp
        .as_ref()
        .and_then(|q| q.status.clone())
        .unwrap_or_else(|| "all".to_string());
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
    let req_page = qp.as_ref().and_then(|q| q.page).unwrap_or(1).max(1);
    let flash = take_flash(cx);

    let mut shows = media::list_tv_shows(
        &state.db,
        if status_filter == "all" {
            None
        } else {
            Some(status_filter.as_str())
        },
    )
    .await
    .map_err(topcoat::Error::from_anyhow)?;

    if !search_q.is_empty() {
        let needle = search_q.to_ascii_lowercase();
        shows.retain(|s| {
            s.title.to_ascii_lowercase().contains(&needle)
                || s.original_name
                    .as_deref()
                    .is_some_and(|o| o.to_ascii_lowercase().contains(&needle))
        });
    }

    match sort_key.as_str() {
        "title" => shows.sort_by(|a, b| {
            a.title
                .to_ascii_lowercase()
                .cmp(&b.title.to_ascii_lowercase())
        }),
        "year_desc" => {
            shows.sort_by(|a, b| b.year.cmp(&a.year).then_with(|| a.title.cmp(&b.title)))
        }
        "year_asc" => shows.sort_by(|a, b| {
            a.year
                .unwrap_or(i32::MAX)
                .cmp(&b.year.unwrap_or(i32::MAX))
                .then_with(|| a.title.cmp(&b.title))
        }),
        _ => {}
    }

    let total_count = shows.len();
    let total_pages = total_count.div_ceil(PAGE_SIZE).max(1);
    let current_page = req_page.min(total_pages);
    let start = (current_page - 1) * PAGE_SIZE;

    let show_cards: Vec<(MediaSummary, String, bool)> = shows
        .into_iter()
        .skip(start)
        .take(PAGE_SIZE)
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

    let base_href = href!(page).resolve(cx);
    let filter_placeholder = t!(filter_title_placeholder).resolve(cx).into_owned();
    let prev_href = (current_page > 1).then(|| {
        build_tv_url(
            &base_href,
            &status_filter,
            &search_q,
            &sort_key,
            current_page - 1,
        )
    });
    let next_href = (current_page < total_pages).then(|| {
        build_tv_url(
            &base_href,
            &status_filter,
            &search_q,
            &sort_key,
            current_page + 1,
        )
    });

    let tabs = [
        ("all", t!(media_all).resolve(cx).into_owned()),
        ("available", t!(status_available).resolve(cx).into_owned()),
        ("partial", t!(status_partial).resolve(cx).into_owned()),
        (
            "downloading",
            t!(status_downloading).resolve(cx).into_owned(),
        ),
        ("requested", t!(status_requested).resolve(cx).into_owned()),
        ("failed", t!(status_failed).resolve(cx).into_owned()),
    ];

    Ok(view! {
        app_shell(
            user: &user,
            active: "tv",
            <div class="space-y-6">
                <div class="flex flex-wrap items-center justify-between gap-4">
                    <div>
                        <div class="flex items-baseline gap-2.5">
                            <h1
                                class="text-2xl font-semibold tracking-tight text-zinc-50"
                            >
                                (t!(nav_tv))
                            </h1>
                            <span class="font-mono text-xs tabular-nums text-zinc-500">
                                (total_count)
                            </span>
                        </div>
                        <p class="mt-1 text-sm text-zinc-400">(t!(tv_subtitle))</p>
                    </div>

                    if user.is_admin() {
                        <form method="POST" action=(href!(scan))>
                            <button
                                type="submit"
                                class="rounded-lg border border-zinc-800 bg-zinc-900 px-3.5 py-2 text-xs font-medium text-zinc-200 transition hover:border-zinc-700 hover:bg-zinc-800 hover:text-white"
                            >
                                (t!(library_scan_button))
                            </button>
                        </form>
                    }
                </div>

                if let Some(ref fl) = flash {
                    alert_box(kind: fl.kind.as_str(), message: &fl.message)
                }

                <div class="flex flex-wrap items-center justify-between gap-3">
                    <div
                        class="inline-flex flex-wrap gap-1 rounded-lg border border-zinc-800/80 bg-zinc-900/50 p-1"
                    >
                        for (key, label) in tabs {
                            let tab_href = build_tv_url(
                                &base_href,
                                key,
                                &search_q,
                                &sort_key,
                                1,
                            );
                            <a
                                href=(tab_href)
                                class=(class!(
                                    "rounded-md px-3 py-1.5 text-xs font-medium transition",
                                    "bg-zinc-800 text-zinc-50" if status_filter == key else "text-zinc-400 hover:text-zinc-100",
                                ))
                            >
                                (label)
                            </a>
                        }
                    </div>

                    <form
                        method="GET"
                        action=(&base_href)
                        class="flex flex-wrap items-center gap-2"
                    >
                        if status_filter != "all" {
                            <input type="hidden" name="status" value=(&status_filter)>
                        }
                        <input
                            type="search"
                            name="q"
                            value=(&search_q)
                            placeholder=(&filter_placeholder)
                            class="h-9 w-44 rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-xs text-zinc-100 placeholder-zinc-500 outline-none focus:border-zinc-600 sm:w-52"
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
                            <option
                                value="year_desc"
                                selected=(sort_key == "year_desc")
                            >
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
                </div>

                if show_cards.is_empty() {
                    <div
                        class="rounded-xl border border-dashed border-zinc-800 bg-zinc-900/30 p-12 text-center"
                    >
                        <p class="text-sm text-zinc-400">
                            if status_filter == "all" {
                                (t!(tv_empty_all))
                            } else {
                                (t!(tv_empty_filtered))
                            }
                        </p>
                        <a
                            href=(href!(crate::app::discover))
                            class="mt-2.5 inline-block text-sm font-medium text-zinc-200 hover:text-white"
                        >
                            (t!(media_browse_discover))
                            " →"
                        </a>
                    </div>
                } else {
                    <div
                        class="grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6"
                    >
                        for (item, status, monitored) in &show_cards {
                            <div class="relative">
                                media_card(item: item, local_status: Some(status.as_str()))
                                if *monitored {
                                    <span
                                        class="pointer-events-none absolute left-2 top-2 z-10 inline-flex items-center gap-1.5 rounded-full bg-zinc-950/85 px-2 py-0.5 text-[11px] font-medium text-amber-300 ring-1 ring-amber-400/40 shadow-sm shadow-black/60 backdrop-blur-md"
                                    >
                                        <span class="h-1.5 w-1.5 rounded-full bg-amber-400"></span>
                                        (t!(tv_tracking_badge))
                                    </span>
                                }
                            </div>
                        }
                    </div>
                    if total_pages > 1 {
                        <div
                            class="flex items-center justify-between border-t border-zinc-800/80 pt-4 text-xs text-zinc-400"
                        >
                            <span class="font-mono tabular-nums">
                                (t!(
                                    pagination_page,
                                    page: current_page as i64,
                                    total: total_pages as i64,
                                ))
                            </span>
                            <div class="flex items-center gap-2">
                                if let Some(ref href_prev) = prev_href {
                                    <a
                                        href=(href_prev)
                                        class="rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-1.5 font-medium text-zinc-200 transition hover:border-zinc-700 hover:text-white"
                                    >
                                        (t!(pagination_prev))
                                    </a>
                                }
                                if let Some(ref href_next) = next_href {
                                    <a
                                        href=(href_next)
                                        class="rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-1.5 font-medium text-zinc-200 transition hover:border-zinc-700 hover:text-white"
                                    >
                                        (t!(pagination_next))
                                    </a>
                                }
                            </div>
                        </div>
                    }
                }
            </div>
        )
    })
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
