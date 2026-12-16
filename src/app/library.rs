use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, page, route};
use topcoat::view::{View, view};

use crate::components::{alert_box, app_shell, media_card};
use crate::db::media;
use crate::i18n::t;
use crate::integrations::tmdb::{MediaKind, MediaSummary};
use crate::services::auth::{require_admin, require_user};
use crate::services::flash::{FlashMessage, FlashText, set_flash, take_flash};
use crate::services::importer;
use crate::state::AppState;

#[page(with(Metadata::new().title(t!(title_library))))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let user = require_user(cx).await?;
    let state: &AppState = context(cx);
    let flash = take_flash(cx);

    let movies = media::list_movies(&state.db, None)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    let shows = media::list_tv_shows(&state.db, None)
        .await
        .map_err(topcoat::Error::from_anyhow)?;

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
                },
                status,
            )
        })
        .collect();

    let show_cards: Vec<(MediaSummary, String)> = shows
        .into_iter()
        .map(|t| {
            let status = t.status.clone();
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
            )
        })
        .collect();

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
                                media_card(item: item, local_status: Some(status.as_str()))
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
                            for (item, status) in &show_cards {
                                media_card(item: item, local_status: Some(status.as_str()))
                            }
                        </div>
                    }
                </section>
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
