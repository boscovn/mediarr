pub mod activity;
pub mod admin;
pub mod auth;
pub mod library;
pub mod locale;
pub mod login;
pub mod logout;
pub mod movie;
pub mod register;
pub mod requests;
pub mod tv;

use std::collections::HashMap;

use topcoat::Result;
use topcoat::asset::{AssetBundle, RouterBuilderAssetExt};
use topcoat::context::{Cx, context};
use topcoat::cookie::CookieLayer;
use topcoat::l10n::locale as request_locale;
use topcoat::metadata::Metadata;
use topcoat::router::{
    Router, RouterBuilderDiscoverExt, Slot, TrustedProxies, href, layout, module_router, page,
};
use topcoat::runtime::{RuntimeLayer, Signal, shard};
use topcoat::session::{SessionLifetime, SessionTokenStore};
use topcoat::tailwind;
use topcoat::view::{View, view};

use crate::components::{alert_box, app_shell, media_card, status_badge};
use crate::db::media;
use crate::i18n::{LocaleLayer, t};
use crate::integrations::tmdb::{MediaKind, MediaSummary};
use crate::services::auth::{MediarrCookieTokenStore, require_user};
use crate::state::AppState;

#[derive(Clone, Copy)]
struct AssetsEnabled(bool);

pub fn build_router(state: AppState, assets: Option<AssetBundle>) -> Router {
    let secure_cookies = state.config.auth.secure_cookies;
    let session_lifetime = state.config.session_lifetime();
    let behind_unix_socket = state.config.server.unix_socket_path().is_some();
    let has_assets = assets.is_some();

    let mut builder = module_router!()
        .discover()
        .with(state)
        .with(AssetsEnabled(has_assets))
        .with(SessionTokenStore::new(MediarrCookieTokenStore::new(
            secure_cookies,
        )))
        .with(SessionLifetime(session_lifetime))
        // For same-path layers (`/`), Topcoat executes the most recently registered layer first.
        // Register LocaleLayer before CookieLayer so cookies(cx) is ready when LocaleLayer runs.
        .layer(LocaleLayer)
        .layer(CookieLayer::new())
        .layer(RuntimeLayer::new());

    if behind_unix_socket {
        // Unix domain socket listeners have no peer IP address; trust the immediate reverse proxy.
        builder = builder.trusted_proxies(TrustedProxies::new().nearest(1));
    }

    if let Some(bundle) = assets {
        builder = builder.assets(bundle);
    }

    builder.build()
}

#[layout(with(Metadata::new().title(t!(title_app))))]
async fn root(cx: &Cx, slot: Slot<'_>) -> Result<impl View> {
    let has_assets = context::<AssetsEnabled>(cx).0;
    let loc = request_locale(cx);
    Ok(view! {
        <!DOCTYPE html>
        <html lang=(loc.id()) dir=(loc.id().direction()) class="dark">
            <head>
                <meta charset="utf-8">
                <meta name="viewport" content="width=device-width, initial-scale=1">
                <link
                    rel="icon"
                    type="image/svg+xml"
                    href="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Crect width='32' height='32' rx='7' fill='%23f4f4f5'/%3E%3Ctext x='16' y='22' text-anchor='middle' font-family='system-ui,sans-serif' font-size='18' font-weight='700' fill='%2309090b'%3EM%3C/text%3E%3C/svg%3E"
                >
                topcoat::metadata::tags()
                if has_assets {
                    <link rel="stylesheet" href=(tailwind::stylesheet!())>
                    topcoat::runtime::script()
                }
                topcoat::dev::script()
            </head>
            <body>(slot)</body>
        </html>
    })
}

#[page(with(Metadata::new().title(t!(title_discover))))]
pub async fn discover(cx: &Cx) -> Result<impl View> {
    let user = require_user(cx).await?;
    let state: &AppState = context(cx);

    let (trending_movies, trending_tv, tmdb_error) = if state.tmdb.is_configured() {
        match tokio::try_join!(state.tmdb.trending_movies(), state.tmdb.trending_tv()) {
            Ok((m, t)) => (m, t, None),
            Err(err) => (Vec::new(), Vec::new(), Some(err.to_string())),
        }
    } else {
        (
            Vec::new(),
            Vec::new(),
            Some(t!(discover_tmdb_missing).resolve(cx).into_owned()),
        )
    };

    let movie_ids: Vec<i64> = trending_movies.iter().map(|m| m.tmdb_id).collect();
    let tv_ids: Vec<i64> = trending_tv.iter().map(|t| t.tmdb_id).collect();
    let movie_statuses = media::movie_statuses_by_tmdb(&state.db, &movie_ids)
        .await
        .unwrap_or_default();
    let tv_statuses = media::tv_statuses_by_tmdb(&state.db, &tv_ids)
        .await
        .unwrap_or_default();

    let hero = trending_movies
        .iter()
        .find(|m| m.backdrop_path.is_some())
        .or_else(|| trending_movies.first())
        .cloned();
    let hero_backdrop = hero
        .as_ref()
        .and_then(|h| state.tmdb.backdrop_url(h.backdrop_path.as_deref()));
    let hero_href = hero.as_ref().map(|h| {
        href!(
            crate::app::movie::tmdb_id::page,
            crate::app::movie::tmdb_id::tmdb_id: h.tmdb_id,
        )
        .resolve(cx)
    });
    let hero_status = hero
        .as_ref()
        .and_then(|h| movie_statuses.get(&h.tmdb_id).cloned());

    Ok(view! {
        app_shell(
            user: &user,
            active: "discover",
            <div class="space-y-9">
                if let Some(ref feat) = hero {
                    <section
                        class="relative overflow-hidden rounded-2xl border border-white/[0.08] bg-zinc-900"
                    >
                        if let Some(ref bg) = hero_backdrop {
                            <img
                                src=(bg)
                                alt=""
                                class="absolute inset-0 h-full w-full object-cover object-center opacity-55"
                            >
                        }
                        <div
                            class="absolute inset-0 bg-gradient-to-r from-zinc-950 via-zinc-950/80 to-zinc-950/20"
                        ></div>
                        <div
                            class="absolute inset-0 bg-gradient-to-t from-zinc-950 via-zinc-950/25 to-transparent"
                        ></div>

                        <div
                            class="relative flex min-h-[240px] flex-col justify-end p-6 sm:min-h-[270px] sm:p-8"
                        >
                            <div class="max-w-xl space-y-3">
                                <div
                                    class="flex flex-wrap items-center gap-2 text-xs text-zinc-300"
                                >
                                    <span
                                        class="rounded-md bg-white/10 px-2 py-0.5 text-[11px] font-medium text-zinc-100 backdrop-blur-sm"
                                    >
                                        (t!(discover_featured))
                                    </span>
                                    if let Some(y) = feat.year {
                                        <span class="font-mono tabular-nums">(y)</span>
                                    }
                                    if feat.vote_average > 0.0 {
                                        <span class="text-zinc-500">"·"</span>
                                        <span class="font-mono tabular-nums text-zinc-200">
                                            (format!("★ {:.1}", feat.vote_average))
                                        </span>
                                    }
                                    if let Some(ref st) = hero_status {
                                        status_badge(status: st)
                                    }
                                </div>

                                <h1
                                    class="text-2xl font-semibold tracking-tight text-white sm:text-3xl"
                                >
                                    (&feat.title)
                                </h1>

                                if !feat.overview.is_empty() {
                                    <p
                                        class="line-clamp-2 text-sm leading-relaxed text-zinc-300"
                                    >
                                        (&feat.overview)
                                    </p>
                                }

                                if let Some(ref link) = hero_href {
                                    <div class="pt-1">
                                        <a
                                            href=(link)
                                            class="inline-flex items-center gap-1.5 rounded-lg bg-zinc-100 px-4 py-2 text-sm font-medium text-zinc-950 transition hover:bg-white"
                                        >
                                            <span>(t!(discover_view_details))</span>
                                            <span>"→"</span>
                                        </a>
                                    </div>
                                }
                            </div>
                        </div>
                    </section>
                }

                if let Some(err) = tmdb_error {
                    alert_box(kind: "warning", message: &err)
                }

                if !trending_movies.is_empty() {
                    <section class="space-y-4">
                        <div class="flex items-center justify-between">
                            <h2
                                class="text-base font-semibold tracking-tight text-zinc-100"
                            >
                                (t!(discover_trending_movies))
                            </h2>
                            <span class="font-mono text-xs tabular-nums text-zinc-500">
                                (t!(discover_this_week))
                            </span>
                        </div>
                        <div
                            class="grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6"
                        >
                            for item in trending_movies.iter().take(12) {
                                media_card(
                                    item: item,
                                    local_status: movie_statuses
                                        .get(&item.tmdb_id)
                                        .map(String::as_str)
                                )
                            }
                        </div>
                    </section>
                }

                if !trending_tv.is_empty() {
                    <section class="space-y-4">
                        <div class="flex items-center justify-between">
                            <h2
                                class="text-base font-semibold tracking-tight text-zinc-100"
                            >
                                (t!(discover_trending_tv))
                            </h2>
                            <span class="font-mono text-xs tabular-nums text-zinc-500">
                                (t!(discover_this_week))
                            </span>
                        </div>
                        <div
                            class="grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6"
                        >
                            for item in trending_tv.iter().take(12) {
                                media_card(
                                    item: item,
                                    local_status: tv_statuses
                                        .get(&item.tmdb_id)
                                        .map(String::as_str)
                                )
                            }
                        </div>
                    </section>
                }
            </div>
        )
    })
}

#[shard]
pub async fn global_search_results(
    cx: &Cx,
    query: String,
    query_signal: Signal<String>,
) -> Result<impl View> {
    let _user = require_user(cx).await?;
    let trimmed = query.trim().to_string();

    let (active, items, error_msg, movie_statuses, tv_statuses) = if trimmed.len() < 2 {
        (false, Vec::new(), None, HashMap::new(), HashMap::new())
    } else {
        let state: &AppState = context(cx);
        let results: std::result::Result<Vec<MediaSummary>, String> = if !state.tmdb.is_configured()
        {
            Err(t!(search_tmdb_missing).resolve(cx).into_owned())
        } else {
            state
                .tmdb
                .search_multi(&trimmed)
                .await
                .map_err(|e| e.to_string())
        };

        match results {
            Ok(items) => {
                let m_ids: Vec<i64> = items
                    .iter()
                    .filter(|i| i.kind == MediaKind::Movie)
                    .map(|i| i.tmdb_id)
                    .collect();
                let t_ids: Vec<i64> = items
                    .iter()
                    .filter(|i| i.kind == MediaKind::Tv)
                    .map(|i| i.tmdb_id)
                    .collect();
                let ms = media::movie_statuses_by_tmdb(&state.db, &m_ids)
                    .await
                    .unwrap_or_default();
                let ts = media::tv_statuses_by_tmdb(&state.db, &t_ids)
                    .await
                    .unwrap_or_default();
                (true, items, None, ms, ts)
            }
            Err(e) => (true, Vec::new(), Some(e), HashMap::new(), HashMap::new()),
        }
    };

    let empty_query = String::new();
    let results_heading = t!(search_results_for, query: trimmed.as_str())
        .resolve(cx)
        .into_owned();

    Ok(view! {
        if active {
            <section
                class="mb-8 space-y-4 rounded-xl border border-zinc-800 bg-zinc-900/80 p-5"
            >
                <div
                    class="flex items-center justify-between gap-3 border-b border-zinc-800/80 pb-3"
                >
                    <div class="flex items-baseline gap-2.5">
                        <h2 class="text-sm font-semibold text-zinc-100">
                            (&results_heading)
                        </h2>
                        <span class="font-mono text-xs tabular-nums text-zinc-500">
                            (items.len())
                        </span>
                    </div>
                    <button
                        type="button"
                        @click=$(|_e| query_signal.set(empty_query))
                        class="rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1 text-xs font-medium text-zinc-400 transition hover:border-zinc-700 hover:text-zinc-100"
                    >
                        (t!(search_clear))
                    </button>
                </div>

                if let Some(err) = error_msg {
                    alert_box(kind: "error", message: &err)
                } else if items.is_empty() {
                    <p class="py-4 text-sm text-zinc-400">(t!(search_no_results))</p>
                } else {
                    <div
                        class="grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6"
                    >
                        for item in items.iter().take(18) {
                            media_card(
                                item: item,
                                local_status: match item.kind {
                                    MediaKind::Movie => movie_statuses
                                        .get(&item.tmdb_id)
                                        .map(String::as_str),
                                    MediaKind::Tv => tv_statuses
                                        .get(&item.tmdb_id)
                                        .map(String::as_str),
                                }
                            )
                        }
                    </div>
                }
            </section>
        }
    })
}
