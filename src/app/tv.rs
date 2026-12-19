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
}

#[page(with(Metadata::new().title(t!(title_tv))))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let user = require_user(cx).await?;
    let state: &AppState = context(cx);

    let q = query_params::<TvShowsQuery>(cx).ok();
    let status_filter = q
        .and_then(|q| q.status.clone())
        .unwrap_or_else(|| "all".to_string());
    let flash = take_flash(cx);

    let shows = media::list_tv_shows(
        &state.db,
        if status_filter == "all" {
            None
        } else {
            Some(status_filter.as_str())
        },
    )
    .await
    .map_err(topcoat::Error::from_anyhow)?;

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
                },
                status,
                monitored,
            )
        })
        .collect();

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
                                (show_cards.len())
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

                <div
                    class="inline-flex flex-wrap gap-1 rounded-lg border border-zinc-800/80 bg-zinc-900/50 p-1"
                >
                    for (key, label) in tabs {
                        let tab_href = if key == "all" {
                            href!(page).resolve(cx)
                        } else {
                            format!("{}?status={key}", href!(page).resolve(cx))
                        };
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
