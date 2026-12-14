use serde::Deserialize;
use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, module_param, page, query_params, route};
use topcoat::runtime::{shard, signal};
use topcoat::view::{View, view};

use crate::components::{alert_box, app_shell, status_badge};
use crate::db::media::{self, UpsertMovie};
use crate::db::requests as db_requests;
use crate::services::auth::{require_admin, require_user};
use crate::services::requests::{self, GrabTarget};
use crate::services::scorer::{ScoredRelease, format_bytes};
use crate::state::AppState;

module_param!(pub tmdb_id: i64 else bad_request);

#[query_params]
struct DetailQuery {
    msg: Option<String>,
    err: Option<String>,
}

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
}

#[page(with(Metadata::new().title("Movie — Mediarr")))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let user = require_user(cx).await?;
    let id = *tmdb_id(cx)?;
    let state: &AppState = context(cx);

    let q = query_params::<DetailQuery>(cx).ok();
    let msg = q.and_then(|q| q.msg.clone());
    let err_msg = q.and_then(|q| q.err.clone());

    let local_movie = media::find_movie_by_tmdb(&state.db, id)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    let latest_request = db_requests::find_latest_for_media(&state.db, "movie", id)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    let tmdb_details = state.tmdb.movie_details(id).await;

    let search_open = signal(cx, || false);

    let current_status = local_movie
        .as_ref()
        .map(|m| m.status.clone())
        .or_else(|| latest_request.as_ref().map(|r| r.status.clone()));

    Ok(view! {
        app_shell(
            user: &user,
            active: "movies",
            match tmdb_details {
                Err(err) => {
                    let err_text = format!("Failed to load movie from TMDB: {err}");
                    <div class="space-y-4">
                        alert_box(kind: "error", message: &err_text)
                        <a href=(href!(crate::app::discover)) class="text-sm text-zinc-300 hover:text-white">"← Back to Discover"</a>
                    </div>
                }
                Ok(movie) => {
                    let poster = state.tmdb.poster_url(movie.poster_path.as_deref(), "w500");
                    let backdrop = state.tmdb.backdrop_url(movie.backdrop_path.as_deref());
                    let year = movie.year();
                    let runtime = movie.runtime;
                    let imdb_id = movie.imdb_id();

                    <div class="space-y-6">
                        if let Some(m) = msg {
                            alert_box(kind: "success", message: &m)
                        }
                        if let Some(e) = err_msg {
                            alert_box(kind: "error", message: &e)
                        }

                        <section class="relative overflow-hidden rounded-2xl border border-white/[0.08] bg-zinc-900">
                            if let Some(bg) = backdrop {
                                <div class="absolute inset-0">
                                    <img src=(bg) alt="" class="h-full w-full object-cover opacity-35">
                                    <div class="absolute inset-0 bg-gradient-to-r from-zinc-950 via-zinc-950/90 to-zinc-950/45"></div>
                                    <div class="absolute inset-0 bg-gradient-to-t from-zinc-950 via-zinc-950/35 to-transparent"></div>
                                </div>
                            }

                            <div class="relative flex flex-col gap-6 p-6 md:flex-row md:items-end md:p-8">
                                <div class="w-36 shrink-0 overflow-hidden rounded-xl bg-zinc-900 ring-1 ring-white/10 shadow-xl shadow-black/50 md:w-44">
                                    if let Some(p) = poster {
                                        <img src=(p) alt=(&movie.title) class="aspect-[2/3] w-full object-cover">
                                    } else {
                                        <div class="flex aspect-[2/3] items-center justify-center text-xs text-zinc-500">"No poster"</div>
                                    }
                                </div>

                                <div class="flex flex-1 flex-col justify-between space-y-4">
                                    <div class="space-y-2.5">
                                        <div class="flex flex-wrap items-center gap-2 text-xs text-zinc-400">
                                            <span class="rounded-md bg-white/10 px-2 py-0.5 text-[11px] font-medium text-zinc-200">"Movie"</span>
                                            if let Some(ref st) = current_status {
                                                status_badge(status: st)
                                            }
                                            if let Some(y) = year {
                                                <span class="font-mono tabular-nums text-zinc-300">(y)</span>
                                            }
                                            if let Some(rt) = runtime {
                                                <span class="text-zinc-600">"·"</span>
                                                <span class="font-mono tabular-nums">(rt) " min"</span>
                                            }
                                            if movie.vote_average > 0.0 {
                                                <span class="text-zinc-600">"·"</span>
                                                <span class="font-mono font-medium tabular-nums text-zinc-200">(format!("★ {:.1}", movie.vote_average))</span>
                                            }
                                        </div>

                                        <h1 class="text-3xl font-semibold tracking-tight text-white sm:text-4xl">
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
                                                    <span class="rounded-md border border-zinc-800 bg-zinc-950/60 px-2.5 py-0.5 text-xs text-zinc-300">
                                                        (&g.name)
                                                    </span>
                                                }
                                            </div>
                                        }

                                        <p class="max-w-3xl text-sm leading-relaxed text-zinc-300">
                                            if movie.overview.is_empty() {
                                                "No synopsis available."
                                            } else {
                                                (&movie.overview)
                                            }
                                        </p>

                                        if let Some(ref lm) = local_movie {
                                            if let Some(ref path) = lm.file_path {
                                                <div class="inline-block rounded-lg border border-emerald-500/20 bg-emerald-500/10 px-3 py-1.5 font-mono text-xs text-emerald-300">
                                                    "Library · " (path)
                                                </div>
                                            }
                                        }
                                    </div>

                                    <div class="flex flex-wrap items-center gap-2.5 pt-1">
                                        if current_status.as_deref() != Some("available") {
                                            <form
                                                method="POST"
                                                action=(href!(request_movie, tmdb_id: id))
                                                class="flex flex-wrap items-center gap-2"
                                            >
                                                <input
                                                    type="text"
                                                    name="note"
                                                    placeholder="Optional note (e.g. 4K preferred)"
                                                    class="h-9 rounded-lg border border-zinc-800 bg-zinc-950/80 px-3 text-sm text-zinc-100 placeholder-zinc-500 outline-none transition focus:border-zinc-600"
                                                >
                                                <button
                                                    type="submit"
                                                    class="h-9 rounded-lg bg-zinc-100 px-4 text-sm font-medium text-zinc-950 transition hover:bg-white"
                                                >
                                                    if user.can_auto_approve_movies() {
                                                        "Request & Auto-Grab"
                                                    } else {
                                                        "Request Movie"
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
                                                $(if search_open.get() { "Hide Releases" } else { "Search Prowlarr" })
                                            </button>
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
                            movie_releases_shard(tmdb_id: id, active: $(search_open.get()))
                        }
                    </div>
                }
            }
        )
    })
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
                "downloading" => "Request auto-approved and sent to qBittorrent!",
                "approved" => "Request auto-approved. You can grab a release manually from Prowlarr.",
                "available" => "Movie is already available in your library.",
                _ => "Movie request submitted and is awaiting admin approval.",
            };
            Ok(see_other(format!("{base}?msg={}", urlencoding::encode(text))))
        }
        Err(err) => Ok(see_other(format!(
            "{base}?err={}",
            urlencoding::encode(&err.to_string())
        ))),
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

    match requests::grab_release(
        state,
        target,
        &form.title,
        &form.indexer,
        info_hash,
        &form.download_url,
        form.size_bytes,
    )
    .await
    {
        Ok(dl) => Ok(see_other(format!(
            "{base}?msg={}",
            urlencoding::encode(&format!("Sent '{}' to qBittorrent", dl.title))
        ))),
        Err(err) => Ok(see_other(format!(
            "{base}?err={}",
            urlencoding::encode(&err.to_string())
        ))),
    }
}

#[shard]
async fn movie_releases_shard(cx: &Cx, tmdb_id: i64, active: bool) -> Result<impl View> {
    let _admin = require_admin(cx).await?;

    let releases: Option<std::result::Result<Vec<ScoredRelease>, String>> = if !active {
        None
    } else {
        let state: &AppState = context(cx);
        match state.tmdb.movie_details(tmdb_id).await {
            Ok(details) => Some(
                requests::search_movie_releases(
                    state,
                    &details.title,
                    details.year(),
                    details.imdb_id().as_deref(),
                )
                .await
                .map_err(|e| format!("Prowlarr search failed: {e:#}")),
            ),
            Err(err) => Some(Err(format!("TMDB lookup failed: {err}"))),
        }
    };

    Ok(view! {
        if let Some(res) = releases {
            <section class="space-y-4 rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-5">
                <div class="border-b border-zinc-800/80 pb-3">
                    <h2 class="text-base font-semibold tracking-tight text-zinc-100">"Prowlarr Releases"</h2>
                    <p class="mt-0.5 text-xs text-zinc-400">"Torrent results ranked by your config.toml scoring rules and seeders."</p>
                </div>

                match res {
                    Err(err) => {
                        alert_box(kind: "error", message: &err)
                    }
                    Ok(_list) if _list.is_empty() => {
                        <p class="py-3 text-sm text-zinc-400">"No torrent releases found on Prowlarr."</p>
                    }
                    Ok(list) => {
                        <div class="overflow-x-auto">
                            <table class="w-full text-left text-sm">
                                <thead class="border-b border-zinc-800 text-[11px] font-medium uppercase tracking-wider text-zinc-500">
                                    <tr>
                                        <th class="py-2.5 pr-4">"Release"</th>
                                        <th class="px-3 py-2.5">"Indexer"</th>
                                        <th class="px-3 py-2.5">"Size"</th>
                                        <th class="px-3 py-2.5">"Seeds"</th>
                                        <th class="px-3 py-2.5">"Score"</th>
                                        <th class="py-2.5 pl-3 text-right">"Action"</th>
                                    </tr>
                                </thead>
                                <tbody class="divide-y divide-zinc-800/60">
                                    for scored in list.iter().take(40) {
                                        <tr class="transition hover:bg-zinc-900/80">
                                            <td class="py-3 pr-4">
                                                <div class="text-sm font-medium text-zinc-100">(&scored.release.title)</div>
                                                <div class="mt-1.5 flex flex-wrap gap-1.5 text-[11px]">
                                                    if let Some(ref res_tag) = scored.meta.resolution {
                                                        <span class="rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-zinc-200">(res_tag)</span>
                                                    }
                                                    if let Some(ref src) = scored.meta.source {
                                                        <span class="rounded bg-zinc-800/80 px-1.5 py-0.5 text-zinc-300">(src)</span>
                                                    }
                                                    if let Some(ref codec) = scored.meta.codec {
                                                        <span class="rounded bg-zinc-800/80 px-1.5 py-0.5 font-mono text-zinc-400">(codec)</span>
                                                    }
                                                    if scored.rejected {
                                                        <span class="rounded bg-rose-500/15 px-1.5 py-0.5 text-rose-300">"Rejected"</span>
                                                    }
                                                </div>
                                            </td>
                                            <td class="whitespace-nowrap px-3 py-3 text-xs text-zinc-400">(&scored.release.indexer)</td>
                                            <td class="whitespace-nowrap px-3 py-3 font-mono text-xs tabular-nums text-zinc-300">(format_bytes(scored.release.size))</td>
                                            <td class="whitespace-nowrap px-3 py-3 font-mono text-xs font-medium tabular-nums text-emerald-400">(scored.release.seeder_count())</td>
                                            <td class="whitespace-nowrap px-3 py-3 font-mono text-xs font-medium tabular-nums text-zinc-200">(scored.score)</td>
                                            <td class="whitespace-nowrap py-3 pl-3 text-right">
                                                if let Some(dl_url) = scored.release.preferred_download_link() {
                                                    <form method="POST" action=(href!(grab_movie, tmdb_id: tmdb_id))>
                                                        <input type="hidden" name="title" value=(&scored.release.title)>
                                                        <input type="hidden" name="indexer" value=(&scored.release.indexer)>
                                                        <input type="hidden" name="download_url" value=(dl_url)>
                                                        <input type="hidden" name="info_hash" value=(scored.release.info_hash.as_deref().unwrap_or(""))>
                                                        <input type="hidden" name="size_bytes" value=(scored.release.size)>
                                                        <button
                                                            type="submit"
                                                            class="rounded-md bg-zinc-100 px-3 py-1 text-xs font-medium text-zinc-950 transition hover:bg-white"
                                                        >
                                                            "Grab"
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
