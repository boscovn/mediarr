pub mod tmdb_id;

use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, page, query_params, route};
use topcoat::view::{View, class, view};

use crate::components::{alert_box, app_shell, media_card};
use crate::db::media;
use crate::integrations::tmdb::{MediaKind, MediaSummary};
use crate::services::auth::{require_admin, require_user};
use crate::services::importer;
use crate::state::AppState;

#[query_params]
struct TvShowsQuery {
    status: Option<String>,
    msg: Option<String>,
    err: Option<String>,
}

#[page(with(Metadata::new().title("TV Shows — Mediarr")))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let user = require_user(cx).await?;
    let state: &AppState = context(cx);

    let q = query_params::<TvShowsQuery>(cx).ok();
    let status_filter = q
        .and_then(|q| q.status.clone())
        .unwrap_or_else(|| "all".to_string());
    let msg = q.and_then(|q| q.msg.clone());
    let err_msg = q.and_then(|q| q.err.clone());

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
                },
                status,
            )
        })
        .collect();

    let tabs = [
        ("all", "All"),
        ("available", "Available"),
        ("partial", "Partial"),
        ("downloading", "Downloading"),
        ("requested", "Requested"),
    ];

    Ok(view! {
        app_shell(
            user: &user,
            active: "tv",
            <div class="space-y-6">
                <div class="flex flex-wrap items-center justify-between gap-4">
                    <div>
                        <div class="flex items-baseline gap-2.5">
                            <h1 class="text-2xl font-semibold tracking-tight text-zinc-50">"TV Shows"</h1>
                            <span class="font-mono text-xs tabular-nums text-zinc-500">(show_cards.len())</span>
                        </div>
                        <p class="mt-1 text-sm text-zinc-400">
                            "Tracked series across your configured library folder."
                        </p>
                    </div>

                    if user.is_admin() {
                        <form method="POST" action=(href!(scan))>
                            <button
                                type="submit"
                                class="rounded-lg border border-zinc-800 bg-zinc-900 px-3.5 py-2 text-xs font-medium text-zinc-200 transition hover:border-zinc-700 hover:bg-zinc-800 hover:text-white"
                            >
                                "Scan Libraries"
                            </button>
                        </form>
                    }
                </div>

                if let Some(m) = msg {
                    alert_box(kind: "success", message: &m)
                }
                if let Some(e) = err_msg {
                    alert_box(kind: "error", message: &e)
                }

                <div class="inline-flex flex-wrap gap-1 rounded-lg border border-zinc-800/80 bg-zinc-900/50 p-1">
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
                                "bg-zinc-800 text-zinc-50" if status_filter == key
                                else "text-zinc-400 hover:text-zinc-100"
                            ))
                        >
                            (label)
                        </a>
                    }
                </div>

                if show_cards.is_empty() {
                    <div class="rounded-xl border border-dashed border-zinc-800 bg-zinc-900/30 p-12 text-center">
                        <p class="text-sm text-zinc-400">
                            if status_filter == "all" {
                                "No TV shows tracked yet. Request a series from Discover to get started."
                            } else {
                                "No TV shows match this status filter."
                            }
                        </p>
                        <a href=(href!(crate::app::discover)) class="mt-2.5 inline-block text-sm font-medium text-zinc-200 hover:text-white">
                            "Browse Discover →"
                        </a>
                    </div>
                } else {
                    <div class="grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
                        for (item, status) in &show_cards {
                            media_card(item: item, local_status: Some(status.as_str()))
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

    match importer::scan_libraries(&state.db, &state.config.media).await {
        Ok(summary) => {
            let msg = format!(
                "Library scan complete: {} movie(s) and {} episode(s) matched.",
                summary.movies_matched, summary.episodes_matched
            );
            Ok(see_other(format!("{base}?msg={}", urlencoding::encode(&msg))))
        }
        Err(err) => Ok(see_other(format!(
            "{base}?err={}",
            urlencoding::encode(&err.to_string())
        ))),
    }
}
