use serde::Deserialize;
use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, page, route};
use topcoat::view::{View, class, view};

use crate::components::{alert_box, app_shell, status_badge};
use crate::db::downloads;
use crate::i18n::t;
use crate::services::auth::{require_admin, require_user};
use crate::services::flash::{FlashMessage, FlashText, set_flash, take_flash};
use crate::services::scorer::format_bytes;
use crate::services::worker;
use crate::services::{importer, notifications};
use crate::state::AppState;

#[derive(Deserialize)]
pub struct DownloadIdForm {
    pub download_id: i64,
    #[serde(default)]
    pub delete_from_client: bool,
}

#[page(with(Metadata::new().title(t!(title_activity))))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let user = require_user(cx).await?;
    let state: &AppState = context(cx);
    let flash = take_flash(cx);

    let list = downloads::list_all_with_tmdb(&state.db, 100)
        .await
        .map_err(topcoat::Error::from_anyhow)?;

    Ok(view! {
        app_shell(
            user: &user,
            active: "activity",
            <div class="space-y-6">
                <div class="flex flex-wrap items-center justify-between gap-4">
                    <div>
                        <h1 class="text-2xl font-semibold tracking-tight text-zinc-50">
                            (t!(nav_activity))
                        </h1>
                        <p class="mt-1 text-sm text-zinc-400">
                            (t!(activity_subtitle))
                        </p>
                    </div>

                    if user.is_admin() {
                        <form method="POST" action=(href!(sync))>
                            <button
                                type="submit"
                                class="rounded-lg border border-zinc-800 bg-zinc-900 px-3.5 py-2 text-xs font-medium text-zinc-200 transition hover:border-zinc-700 hover:bg-zinc-800 hover:text-white"
                            >
                                (t!(activity_sync))
                            </button>
                        </form>
                    }
                </div>

                if let Some(ref fl) = flash {
                    alert_box(kind: fl.kind.as_str(), message: &fl.message)
                }

                if list.is_empty() {
                    <div
                        class="rounded-xl border border-dashed border-zinc-800 bg-zinc-900/30 p-12 text-center text-sm text-zinc-400"
                    >
                        (t!(activity_empty))
                    </div>
                } else {
                    <div
                        class="divide-y divide-zinc-800/70 rounded-xl border border-zinc-800/80 bg-zinc-900/40"
                    >
                        for dl in &list {
                            let pct = (dl.progress.clamp(0.0, 1.0) * 100.0).round() as i32;
                            let is_done = pct >= 100
                                || dl.status == "imported"
                                || dl.status == "completed";
                            let media_label = if dl.media_type == "movie" {
                                t!(media_movie).resolve(cx).into_owned()
                            } else {
                                t!(media_series).resolve(cx).into_owned()
                            };
                            let detail_href = dl.tmdb_id.map(
                                |id| {
                                    if dl.media_type == "movie" {
                                        href!(
                                            crate::app::movie::tmdb_id::page,
                                            crate::app::movie::tmdb_id::tmdb_id: id,
                                        ).resolve(
                                            cx,
                                        )
                                    } else {
                                        href!(
                                            crate::app::tv::tmdb_id::page,
                                            crate::app::tv::tmdb_id::tmdb_id: id,
                                        ).resolve(
                                            cx,
                                        )
                                    }
                                },
                            );
                            let season_chip = dl.season_number.map(
                                |s| match dl.episode_number {
                                    Some(e) => format!("S{s:02}E{e:02}"),
                                    None => {
                                        let code = format!("S{s:02}");
                                        t!(activity_pack, code: code.as_str())
                                            .resolve(cx)
                                            .into_owned()
                                    }
                                },
                            );
                            let indexer_text = t!(activity_indexer, name: dl.indexer_name.as_str())
                                .resolve(cx)
                                .into_owned();
                            let size_fmt = format_bytes(dl.size_bytes);
                            let size_text = t!(activity_size, size: size_fmt.as_str())
                                .resolve(cx)
                                .into_owned();
                            let qbit_text = t!(activity_qbit, state: dl.qbittorrent_state.as_str())
                                .resolve(cx)
                                .into_owned();

                            <div class="p-4 sm:p-5">
                                <div
                                    class="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between"
                                >
                                    <div class="min-w-0 flex-1 space-y-1.5">
                                        <div class="flex flex-wrap items-center gap-2">
                                            <span
                                                class="rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] font-medium uppercase tracking-wider text-zinc-400"
                                            >
                                                (&media_label)
                                            </span>
                                            if let Some(ref chip) = season_chip {
                                                <span
                                                    class="rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-[10px] font-medium text-zinc-200"
                                                >
                                                    (chip)
                                                </span>
                                            }
                                            status_badge(status: &dl.status)
                                            <span class="font-mono text-xs text-zinc-500">
                                                (&dl.tag)
                                            </span>
                                        </div>
                                        <div class="truncate text-sm font-medium text-zinc-100">
                                            if let Some(link) = detail_href {
                                                <a
                                                    href=(link)
                                                    class="transition hover:text-white hover:underline"
                                                >
                                                    (&dl.title)
                                                </a>
                                            } else {
                                                (&dl.title)
                                            }
                                        </div>
                                        <div
                                            class="flex flex-wrap gap-3 font-mono text-xs tabular-nums text-zinc-500"
                                        >
                                            if !dl.indexer_name.is_empty() {
                                                <span>(&indexer_text)</span>
                                            }
                                            if dl.size_bytes > 0 {
                                                <span>(&size_text)</span>
                                            }
                                            <span>(&qbit_text)</span>
                                        </div>
                                        if let Some(ref err) = dl.error_message {
                                            <div
                                                class="rounded-lg border border-rose-500/25 bg-rose-500/10 px-3 py-2 text-xs text-rose-300"
                                            >
                                                (err)
                                            </div>
                                        }
                                    </div>

                                    if user.is_admin() {
                                        <div class="flex shrink-0 flex-wrap items-center gap-2">
                                            if dl.status == "completed"
                                                || (dl.status == "failed" && dl.progress >= 0.99) {
                                                <form method="POST" action=(href!(retry_import))>
                                                    <input type="hidden" name="download_id" value=(dl.id)>
                                                    <button
                                                        type="submit"
                                                        class="rounded-md bg-zinc-100 px-3 py-1.5 text-xs font-medium text-zinc-950 transition hover:bg-white"
                                                    >
                                                        (t!(activity_import_now))
                                                    </button>
                                                </form>
                                            }
                                            let is_active_dl = matches!(
                                                dl.status.as_str(),
                                                "queued" | "downloading",
                                            );
                                            <form method="POST" action=(href!(remove))>
                                                <input type="hidden" name="download_id" value=(dl.id)>
                                                <input
                                                    type="hidden"
                                                    name="delete_from_client"
                                                    value=(if is_active_dl { "true" } else { "false" })
                                                >
                                                <button
                                                    type="submit"
                                                    class="rounded-md border border-zinc-800 px-2.5 py-1.5 text-xs text-zinc-400 transition hover:border-rose-500/30 hover:text-rose-300"
                                                >
                                                    if is_active_dl {
                                                        (t!(activity_cancel_remove))
                                                    } else {
                                                        (t!(activity_remove))
                                                    }
                                                </button>
                                            </form>
                                        </div>
                                    }
                                </div>

                                <div class="mt-3.5 flex items-center gap-3">
                                    <div
                                        class="h-1 flex-1 overflow-hidden rounded-full bg-zinc-800"
                                    >
                                        <div
                                            class=(class!(
                                                "h-full rounded-full transition-all",
                                                "bg-emerald-400" if is_done else "bg-zinc-200",
                                            ))
                                            style=(format!("width: {pct}%"))
                                        ></div>
                                    </div>
                                    <span
                                        class="w-10 text-right font-mono text-xs tabular-nums text-zinc-400"
                                    >
                                        (pct)
                                        "%"
                                    </span>
                                </div>
                            </div>
                        }
                    </div>
                }
            </div>
        )
    })
}

#[route(POST "./sync")]
pub async fn sync(cx: &Cx) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);

    match worker::sync_downloads_once(state).await {
        Ok(()) => {
            set_flash(cx, FlashMessage::success(FlashText::ActivitySynced));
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

#[route(POST "./retry")]
pub async fn retry_import(cx: &Cx, Form(form): Form<DownloadIdForm>) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);

    let Some(dl) = downloads::find_by_id(&state.db, form.download_id)
        .await
        .map_err(topcoat::Error::from_anyhow)?
    else {
        set_flash(cx, FlashMessage::error(FlashText::ActivityNotFound));
        return Ok(see_other(base));
    };

    match importer::import_download(&state.db, &state.config.media, &dl).await {
        Ok(summary) => {
            notifications::notify_media_available(state, &dl, &summary).await;
            set_flash(
                cx,
                FlashMessage::success(FlashText::ActivityImported {
                    count: summary.files_imported,
                }),
            );
            Ok(see_other(base))
        }
        Err(err) => {
            let reason = err.to_string();
            notifications::notify_download_failed(state, &dl, &reason).await;
            set_flash(cx, FlashMessage::error(FlashText::Raw { message: reason }));
            Ok(see_other(base))
        }
    }
}

#[route(POST "./remove")]
pub async fn remove(cx: &Cx, Form(form): Form<DownloadIdForm>) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);

    let existing = downloads::find_by_id(&state.db, form.download_id)
        .await
        .ok()
        .flatten();

    if let Some(ref dl) = existing {
        if form.delete_from_client && state.qbittorrent.is_configured() {
            if let Some(hash) = dl.info_hash.as_deref().filter(|h| !h.trim().is_empty()) {
                let _ = state.qbittorrent.delete_torrent(hash, false).await;
            } else if let Ok(torrents) = state.qbittorrent.list_torrents(None, Some(&dl.tag)).await
            {
                for torrent in torrents {
                    let _ = state.qbittorrent.delete_torrent(&torrent.hash, false).await;
                }
            }
        }
        if matches!(dl.status.as_str(), "queued" | "downloading") {
            let _ = worker::reconcile_failed_download_media(&state.db, dl).await;
        }
    }

    downloads::delete_download(&state.db, form.download_id)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    set_flash(cx, FlashMessage::success(FlashText::ActivityRemoved));
    Ok(see_other(base))
}
