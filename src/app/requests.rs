use serde::Deserialize;
use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, page, query_params, route};
use topcoat::view::{View, class, view};

use crate::components::{alert_box, app_shell, status_badge};
use crate::db::requests as db_requests;
use crate::i18n::t;
use crate::services::auth::{require_admin, require_user};
use crate::services::flash::{FlashMessage, FlashText, set_flash, take_flash};
use crate::services::requests;
use crate::state::AppState;

#[query_params]
struct RequestsQuery {
    status: Option<String>,
}

#[derive(Deserialize)]
pub struct ApproveForm {
    pub request_id: i64,
    #[serde(default)]
    pub auto_search: bool,
}

#[derive(Deserialize)]
pub struct DeclineForm {
    pub request_id: i64,
    #[serde(default)]
    pub note: String,
}

#[derive(Deserialize)]
pub struct CancelForm {
    pub request_id: i64,
}

#[page(with(Metadata::new().title(t!(title_requests))))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let user = require_user(cx).await?;
    let state: &AppState = context(cx);

    let q = query_params::<RequestsQuery>(cx).ok();
    let status_filter = q
        .and_then(|q| q.status.clone())
        .unwrap_or_else(|| "all".to_string());
    let flash = take_flash(cx);

    let user_scope = if user.is_admin() { None } else { Some(user.id) };
    let list = db_requests::list_requests(
        &state.db,
        if status_filter == "all" {
            None
        } else {
            Some(status_filter.as_str())
        },
        user_scope,
    )
    .await
    .map_err(topcoat::Error::from_anyhow)?;

    let tabs = [
        ("all", t!(media_all).resolve(cx).into_owned()),
        ("pending", t!(media_pending).resolve(cx).into_owned()),
        ("approved", t!(status_approved).resolve(cx).into_owned()),
        (
            "downloading",
            t!(status_downloading).resolve(cx).into_owned(),
        ),
        (
            "partially_available",
            t!(status_partial).resolve(cx).into_owned(),
        ),
        ("available", t!(status_available).resolve(cx).into_owned()),
        ("declined", t!(status_declined).resolve(cx).into_owned()),
    ];

    Ok(view! {
        app_shell(
            user: &user,
            active: "requests",
            <div class="space-y-6">
                <div>
                    <h1 class="text-2xl font-semibold tracking-tight text-zinc-50">
                        (t!(nav_requests))
                    </h1>
                    <p class="mt-1 text-sm text-zinc-400">
                        if user.is_admin() {
                            (t!(requests_subtitle_admin))
                        } else {
                            (t!(requests_subtitle_user))
                        }
                    </p>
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

                if list.is_empty() {
                    <div
                        class="rounded-xl border border-dashed border-zinc-800 bg-zinc-900/30 p-12 text-center"
                    >
                        <p class="text-sm text-zinc-400">(t!(requests_empty))</p>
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
                        class="divide-y divide-zinc-800/70 rounded-xl border border-zinc-800/80 bg-zinc-900/40"
                    >
                        for req in &list {
                            let poster = state.tmdb.poster_url(
                                req.poster_path.as_deref(),
                                "w154",
                            );
                            let detail_href = if req.media_type == "movie" {
                                href!(
                                    crate::app::movie::tmdb_id::page,
                                    crate::app::movie::tmdb_id::tmdb_id: req.tmdb_id,
                                ).resolve(
                                    cx,
                                )
                            } else {
                                href!(
                                    crate::app::tv::tmdb_id::page,
                                    crate::app::tv::tmdb_id::tmdb_id: req.tmdb_id,
                                ).resolve(
                                    cx,
                                )
                            };
                            let seasons = req.parsed_seasons();
                            let episodes = req.parsed_episodes();
                            let media_label = if req.media_type == "movie" {
                                t!(media_movie).resolve(cx).into_owned()
                            } else {
                                t!(media_series).resolve(cx).into_owned()
                            };
                            let reviewed_text = req
                                .reviewer_username
                                .as_deref()
                                .map(
                                    |rev| {
                                        t!(requests_reviewed_by, reviewer: rev)
                                            .resolve(cx)
                                            .into_owned()
                                    },
                                );

                            <div
                                class="flex flex-col gap-4 p-4 transition hover:bg-zinc-900/70 sm:flex-row sm:items-center sm:justify-between"
                            >
                                <div class="flex items-center gap-4">
                                    <a
                                        href=(detail_href.clone())
                                        class="h-16 w-11 shrink-0 overflow-hidden rounded-md bg-zinc-800 ring-1 ring-white/[0.08]"
                                    >
                                        if let Some(p) = poster {
                                            <img
                                                src=(p)
                                                alt=(&req.title)
                                                class="h-full w-full object-cover"
                                            >
                                        }
                                    </a>
                                    <div class="min-w-0 space-y-1">
                                        <div class="flex flex-wrap items-center gap-2">
                                            <a
                                                href=(detail_href)
                                                class="text-sm font-semibold text-zinc-100 transition hover:text-white"
                                            >
                                                (&req.title)
                                            </a>
                                            if let Some(y) = req.year {
                                                <span class="font-mono text-xs tabular-nums text-zinc-500">
                                                    (y)
                                                </span>
                                            }
                                            <span
                                                class="rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] font-medium uppercase tracking-wider text-zinc-400"
                                            >
                                                (&media_label)
                                            </span>
                                            status_badge(status: &req.status)
                                        </div>

                                        <div
                                            class="flex flex-wrap items-center gap-2.5 text-xs text-zinc-400"
                                        >
                                            <span>
                                                (t!(requests_by))
                                                " "
                                                <strong class="font-medium text-zinc-200">
                                                    (&req.requester_username)
                                                </strong>
                                            </span>
                                            if !seasons.is_empty() {
                                                <span
                                                    class="rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-[11px] text-zinc-300"
                                                >
                                                    (t!(requests_seasons_prefix))
                                                    " "
                                                    (seasons
                                                        .iter()
                                                        .map(|s| format!("S{s:02}"))
                                                        .collect::<Vec<_>>()
                                                        .join(", "))
                                                </span>
                                            }
                                            if !episodes.is_empty() {
                                                <span
                                                    class="rounded bg-sky-500/10 px-1.5 py-0.5 font-mono text-[11px] text-sky-300"
                                                >
                                                    (t!(requests_episodes_prefix))
                                                    " "
                                                    (episodes
                                                        .iter()
                                                        .map(|e| e.code())
                                                        .collect::<Vec<_>>()
                                                        .join(", "))
                                                </span>
                                            }
                                            if let Some(ref rev_text) = reviewed_text {
                                                <span>
                                                    "· "
                                                    (rev_text)
                                                </span>
                                            }
                                        </div>

                                        if let Some(ref note) = req.note {
                                            if !note.is_empty() {
                                                <p class="text-xs text-zinc-400">
                                                    "“"
                                                    (note)
                                                    "”"
                                                </p>
                                            }
                                        }
                                    </div>
                                </div>

                                <div class="flex flex-wrap items-center gap-2">
                                    if user.is_admin()
                                        && (req.status == "pending"
                                                || req.status == "approved"
                                                || req.status == "failed") {
                                        <form method="POST" action=(href!(approve))>
                                            <input type="hidden" name="request_id" value=(req.id)>
                                            <input type="hidden" name="auto_search" value="true">
                                            <button
                                                type="submit"
                                                class="rounded-md bg-zinc-100 px-3 py-1.5 text-xs font-medium text-zinc-950 transition hover:bg-white"
                                            >
                                                if req.status == "pending" {
                                                    (t!(requests_approve_grab))
                                                } else {
                                                    (t!(requests_retry_grab))
                                                }
                                            </button>
                                        </form>
                                    }

                                    if user.is_admin() && req.status == "pending" {
                                        <form method="POST" action=(href!(approve))>
                                            <input type="hidden" name="request_id" value=(req.id)>
                                            <input type="hidden" name="auto_search" value="false">
                                            <button
                                                type="submit"
                                                class="rounded-md border border-zinc-800 bg-zinc-900 px-3 py-1.5 text-xs font-medium text-zinc-200 transition hover:border-zinc-700 hover:bg-zinc-800"
                                            >
                                                (t!(requests_approve))
                                            </button>
                                        </form>
                                        <form method="POST" action=(href!(decline))>
                                            <input type="hidden" name="request_id" value=(req.id)>
                                            <button
                                                type="submit"
                                                class="rounded-md border border-rose-500/25 bg-rose-500/10 px-3 py-1.5 text-xs font-medium text-rose-300 transition hover:bg-rose-500/20"
                                            >
                                                (t!(requests_decline))
                                            </button>
                                        </form>
                                    }

                                    if user.is_admin() || req.user_id == user.id {
                                        <form method="POST" action=(href!(cancel))>
                                            <input type="hidden" name="request_id" value=(req.id)>
                                            <button
                                                type="submit"
                                                class="rounded-md border border-zinc-800 px-2.5 py-1.5 text-xs text-zinc-400 transition hover:border-rose-500/30 hover:text-rose-300"
                                            >
                                                (t!(requests_delete))
                                            </button>
                                        </form>
                                    }
                                </div>
                            </div>
                        }
                    </div>
                }
            </div>
        )
    })
}

#[route(POST "./approve")]
pub async fn approve(cx: &Cx, Form(form): Form<ApproveForm>) -> Result<SeeOther> {
    let admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);

    match requests::approve_request(state, &admin, form.request_id, form.auto_search).await {
        Ok(Some(info)) => {
            let msg = if info.contains("auto-grab error") {
                FlashMessage::error(FlashText::Raw { message: info })
            } else if info.contains("no matching") {
                FlashMessage::warning(FlashText::Raw { message: info })
            } else {
                FlashMessage::success(FlashText::Raw { message: info })
            };
            set_flash(cx, msg);
            Ok(see_other(base))
        }
        Ok(None) => {
            set_flash(cx, FlashMessage::success(FlashText::RequestsApproved));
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

#[route(POST "./decline")]
pub async fn decline(cx: &Cx, Form(form): Form<DeclineForm>) -> Result<SeeOther> {
    let admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);
    let note = if form.note.trim().is_empty() {
        None
    } else {
        Some(form.note.as_str())
    };

    match requests::decline_request(state, &admin, form.request_id, note).await {
        Ok(()) => {
            set_flash(cx, FlashMessage::success(FlashText::RequestsDeclined));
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

#[route(POST "./cancel")]
pub async fn cancel(cx: &Cx, Form(form): Form<CancelForm>) -> Result<SeeOther> {
    let user = require_user(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);

    match requests::cancel_request(state, &user, form.request_id).await {
        Ok(()) => {
            set_flash(cx, FlashMessage::success(FlashText::RequestsRemoved));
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
