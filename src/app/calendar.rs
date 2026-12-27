use std::collections::BTreeMap;

use chrono::{Duration, Utc};
use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, page, query_params, route};
use topcoat::view::{View, class, view};

use crate::components::{alert_box, app_shell, status_badge};
use crate::db::{media, users};
use crate::i18n::t;
use crate::services::auth::require_user;
use crate::services::flash::{FlashMessage, FlashText, set_flash, take_flash};
use crate::state::AppState;

#[query_params]
struct CalendarQuery {
    kind: Option<String>,
}

struct CalendarEntry {
    date: String,
    kind: &'static str,
    title: String,
    subtitle: String,
    code: Option<String>,
    status: String,
    href: String,
    poster: Option<String>,
}

#[page(with(Metadata::new().title(t!(title_calendar))))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let user = require_user(cx).await?;
    let state: &AppState = context(cx);
    let flash = take_flash(cx);

    let q = query_params::<CalendarQuery>(cx).ok();
    let kind_filter = q
        .and_then(|q| q.kind.clone())
        .unwrap_or_else(|| "all".to_string());

    let calendar_token = users::ensure_calendar_token(&state.db, user.id)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    let ical_path = if kind_filter == "all" {
        format!("/calendar.ics?token={calendar_token}")
    } else {
        format!("/calendar.ics?token={calendar_token}&kind={kind_filter}")
    };
    let base_url = state.config.server.base_url.trim().trim_end_matches('/');
    let ical_full_url = if base_url.is_empty() {
        ical_path.clone()
    } else {
        format!("{base_url}{ical_path}")
    };

    let today = Utc::now().date_naive();
    let today_str = today.format("%Y-%m-%d").to_string();
    let from_str = (today - Duration::days(7)).format("%Y-%m-%d").to_string();
    let to_str = (today + Duration::days(45)).format("%Y-%m-%d").to_string();

    let (episodes, movies) = tokio::try_join!(
        media::list_calendar_episodes(&state.db, &from_str, &to_str),
        media::list_calendar_movies(&state.db, &from_str, &to_str),
    )
    .map_err(topcoat::Error::from_anyhow)?;

    let mut grouped: BTreeMap<String, Vec<CalendarEntry>> = BTreeMap::new();

    if kind_filter != "movie" {
        for ep in episodes {
            let link = href!(
                crate::app::tv::tmdb_id::page,
                crate::app::tv::tmdb_id::tmdb_id: ep.tmdb_id,
            )
            .resolve(cx);
            let poster = state.tmdb.poster_url(ep.poster_path.as_deref(), "w185");
            let entry = CalendarEntry {
                date: ep.air_date.clone(),
                kind: "tv",
                title: ep.show_title,
                subtitle: ep.episode_title,
                code: Some(format!("S{:02}E{:02}", ep.season_number, ep.episode_number)),
                status: ep.status,
                href: link,
                poster,
            };
            grouped.entry(ep.air_date).or_default().push(entry);
        }
    }

    if kind_filter != "tv" {
        for m in movies {
            let Some(rel_date) = m.release_date.clone() else {
                continue;
            };
            let link = href!(
                crate::app::movie::tmdb_id::page,
                crate::app::movie::tmdb_id::tmdb_id: m.tmdb_id,
            )
            .resolve(cx);
            let poster = state.tmdb.poster_url(m.poster_path.as_deref(), "w185");
            let entry = CalendarEntry {
                date: rel_date.clone(),
                kind: "movie",
                title: m.title,
                subtitle: m.year.map(|y| y.to_string()).unwrap_or_default(),
                code: None,
                status: m.status,
                href: link,
                poster,
            };
            grouped.entry(rel_date).or_default().push(entry);
        }
    }

    let tabs = [
        ("all", t!(media_all).resolve(cx).into_owned()),
        ("tv", t!(nav_tv).resolve(cx).into_owned()),
        ("movie", t!(nav_movies).resolve(cx).into_owned()),
    ];
    let movie_label = t!(media_movie).resolve(cx).into_owned();
    let tv_label = t!(media_series).resolve(cx).into_owned();

    Ok(view! {
        app_shell(
            user: &user,
            active: "calendar",
            <div class="space-y-6">
                <div class="flex flex-wrap items-center justify-between gap-4">
                    <div>
                        <h1 class="text-2xl font-semibold tracking-tight text-zinc-50">
                            (t!(nav_calendar))
                        </h1>
                        <p class="mt-1 text-sm text-zinc-400">
                            (t!(calendar_subtitle))
                        </p>
                    </div>
                    <span class="font-mono text-xs text-zinc-500">
                        (t!(calendar_window_hint))
                    </span>
                </div>

                if let Some(ref fl) = flash {
                    alert_box(kind: fl.kind.as_str(), message: &fl.message)
                }

                <section
                    class="flex flex-col gap-3 rounded-xl border border-zinc-800/80 bg-zinc-900/40 p-4 sm:flex-row sm:items-center sm:justify-between"
                >
                    <div class="min-w-0 flex-1 space-y-1">
                        <div class="text-xs font-medium text-zinc-200">
                            (t!(calendar_ical_heading))
                        </div>
                        <p class="text-xs text-zinc-400">(t!(calendar_ical_hint))</p>
                        <input
                            type="text"
                            readonly=(true)
                            value=(&ical_full_url)
                            aria-label=(t!(calendar_ical_heading))
                            class="mt-1.5 h-8 w-full rounded-md border border-zinc-800 bg-zinc-950 px-2.5 font-mono text-[11px] text-zinc-300 outline-none focus:border-zinc-600"
                        >
                    </div>
                    <div class="flex shrink-0 flex-wrap items-center gap-2">
                        <a
                            href=(&ical_path)
                            class="rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-1.5 text-xs font-medium text-zinc-200 transition hover:border-zinc-700 hover:bg-zinc-800 hover:text-white"
                        >
                            (t!(calendar_ical_download))
                        </a>
                        <form method="POST" action=(href!(rotate_token))>
                            <button
                                type="submit"
                                class="rounded-lg border border-zinc-800 bg-zinc-950 px-3 py-1.5 text-xs font-medium text-zinc-400 transition hover:border-zinc-700 hover:text-zinc-100"
                            >
                                (t!(calendar_ical_rotate))
                            </button>
                        </form>
                    </div>
                </section>

                <div
                    class="inline-flex flex-wrap gap-1 rounded-lg border border-zinc-800/80 bg-zinc-900/50 p-1"
                >
                    for (key, label) in tabs {
                        let tab_href = if key == "all" {
                            href!(page).resolve(cx)
                        } else {
                            format!("{}?kind={key}", href!(page).resolve(cx))
                        };
                        <a
                            href=(tab_href)
                            class=(class!(
                                "rounded-md px-3 py-1.5 text-xs font-medium transition",
                                "bg-zinc-800 text-zinc-50" if kind_filter == key else "text-zinc-400 hover:text-zinc-100",
                            ))
                        >
                            (label)
                        </a>
                    }
                </div>

                if grouped.is_empty() {
                    <div
                        class="rounded-xl border border-dashed border-zinc-800 bg-zinc-900/30 p-12 text-center"
                    >
                        <p class="text-sm text-zinc-400">(t!(calendar_empty))</p>
                        <a
                            href=(href!(crate::app::discover))
                            class="mt-2.5 inline-block text-sm font-medium text-zinc-200 hover:text-white"
                        >
                            (t!(media_browse_discover))
                            " →"
                        </a>
                    </div>
                } else {
                    <div class="space-y-6">
                        for (date, entries) in &grouped {
                            let is_today = date == &today_str;
                            <section class="space-y-2.5">
                                <div class="flex items-center gap-2.5">
                                    <h2
                                        class="font-mono text-xs font-semibold tracking-wide text-zinc-300"
                                    >
                                        (date)
                                    </h2>
                                    if is_today {
                                        <span
                                            class="rounded-full bg-amber-500/15 px-2 py-0.5 text-[10px] font-semibold uppercase tracking-wider text-amber-300 ring-1 ring-amber-500/30"
                                        >
                                            (t!(calendar_today))
                                        </span>
                                    }
                                </div>
                                <div
                                    class="divide-y divide-zinc-800/70 rounded-xl border border-zinc-800/80 bg-zinc-900/40"
                                >
                                    for item in entries {
                                        <a
                                            href=(&item.href)
                                            class="group flex items-center gap-3.5 p-3.5 transition hover:bg-zinc-900/80"
                                        >
                                            <div
                                                class="h-14 w-9 shrink-0 overflow-hidden rounded-md bg-zinc-900 ring-1 ring-white/[0.08]"
                                            >
                                                if let Some(ref url) = item.poster {
                                                    <img
                                                        src=(url)
                                                        alt=(&item.title)
                                                        loading="lazy"
                                                        class="h-full w-full object-cover"
                                                    >
                                                }
                                            </div>
                                            <div class="min-w-0 flex-1">
                                                <div class="flex flex-wrap items-center gap-2">
                                                    <span
                                                        class="rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] font-medium uppercase tracking-wider text-zinc-400"
                                                    >
                                                        if item.kind == "movie" {
                                                            (&movie_label)
                                                        } else {
                                                            (&tv_label)
                                                        }
                                                    </span>
                                                    if let Some(ref code) = item.code {
                                                        <span
                                                            class="rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-[10px] font-medium text-zinc-200"
                                                        >
                                                            (code)
                                                        </span>
                                                    }
                                                    <span
                                                        class="truncate text-sm font-medium text-zinc-100 group-hover:text-white"
                                                    >
                                                        (&item.title)
                                                    </span>
                                                </div>
                                                if !item.subtitle.is_empty() {
                                                    <p class="mt-0.5 truncate text-xs text-zinc-400">
                                                        (&item.subtitle)
                                                    </p>
                                                }
                                            </div>
                                            <div class="flex shrink-0 items-center gap-2">
                                                status_badge(status: &item.status)
                                                <span class="font-mono text-[11px] text-zinc-600">
                                                    (&item.date)
                                                </span>
                                            </div>
                                        </a>
                                    }
                                </div>
                            </section>
                        }
                    </div>
                }
            </div>
        )
    })
}

#[route(POST "./rotate-token")]
pub async fn rotate_token(cx: &Cx) -> Result<SeeOther> {
    let user = require_user(cx).await?;
    let state: &AppState = context(cx);

    users::rotate_calendar_token(&state.db, user.id)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    set_flash(cx, FlashMessage::success(FlashText::CalendarTokenRotated));
    Ok(see_other(href!(page).resolve(cx)))
}
