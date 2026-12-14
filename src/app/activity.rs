use serde::Deserialize;
use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, page, query_params, route};
use topcoat::view::{View, class, view};

use crate::components::{alert_box, app_shell, status_badge};
use crate::db::downloads;
use crate::services::auth::{require_admin, require_user};
use crate::services::importer;
use crate::services::scorer::format_bytes;
use crate::services::worker;
use crate::state::AppState;

#[query_params]
struct ActivityQuery {
    msg: Option<String>,
    err: Option<String>,
}

#[derive(Deserialize)]
pub struct DownloadIdForm {
    pub download_id: i64,
    #[serde(default)]
    pub delete_from_client: bool,
}

#[page(with(Metadata::new().title("Activity — Mediarr")))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let user = require_user(cx).await?;
    let state: &AppState = context(cx);

    let q = query_params::<ActivityQuery>(cx).ok();
    let msg = q.and_then(|q| q.msg.clone());
    let err_msg = q.and_then(|q| q.err.clone());

    let list = downloads::list_all(&state.db, 100)
        .await
        .map_err(topcoat::Error::from_anyhow)?;

    Ok(view! {
        app_shell(
            user: &user,
            active: "activity",
            <div class="space-y-6">
                <div class="flex flex-wrap items-center justify-between gap-4">
                    <div>
                        <h1 class="text-2xl font-semibold tracking-tight text-zinc-50">"Activity"</h1>
                        <p class="mt-1 text-sm text-zinc-400">
                            "qBittorrent transfer progress and automated post-download imports."
                        </p>
                    </div>

                    if user.is_admin() {
                        <form method="POST" action=(href!(sync))>
                            <button
                                type="submit"
                                class="rounded-lg border border-zinc-800 bg-zinc-900 px-3.5 py-2 text-xs font-medium text-zinc-200 transition hover:border-zinc-700 hover:bg-zinc-800 hover:text-white"
                            >
                                "Sync qBittorrent"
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

                if list.is_empty() {
                    <div class="rounded-xl border border-dashed border-zinc-800 bg-zinc-900/30 p-12 text-center text-sm text-zinc-400">
                        "No downloads tracked yet."
                    </div>
                } else {
                    <div class="divide-y divide-zinc-800/70 rounded-xl border border-zinc-800/80 bg-zinc-900/40">
                        for dl in &list {
                            let pct = (dl.progress.clamp(0.0, 1.0) * 100.0).round() as i32;
                            let is_done = pct >= 100 || dl.status == "imported" || dl.status == "completed";
                            <div class="p-4 sm:p-5">
                                <div class="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
                                    <div class="min-w-0 flex-1 space-y-1.5">
                                        <div class="flex flex-wrap items-center gap-2">
                                            <span class="rounded bg-zinc-800 px-1.5 py-0.5 text-[10px] font-medium uppercase tracking-wider text-zinc-400">
                                                (&dl.media_type)
                                            </span>
                                            if let Some(s) = dl.season_number {
                                                <span class="rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-[10px] font-medium text-zinc-200">
                                                    if let Some(e) = dl.episode_number {
                                                        (format!("S{s:02}E{e:02}"))
                                                    } else {
                                                        (format!("S{s:02} Pack"))
                                                    }
                                                </span>
                                            }
                                            status_badge(status: &dl.status)
                                            <span class="font-mono text-xs text-zinc-500">(&dl.tag)</span>
                                        </div>
                                        <div class="truncate text-sm font-medium text-zinc-100">(&dl.title)</div>
                                        <div class="flex flex-wrap gap-3 font-mono text-xs tabular-nums text-zinc-500">
                                            if !dl.indexer_name.is_empty() {
                                                <span>"Indexer: " (&dl.indexer_name)</span>
                                            }
                                            if dl.size_bytes > 0 {
                                                <span>"Size: " (format_bytes(dl.size_bytes))</span>
                                            }
                                            <span>"qBit: " (&dl.qbittorrent_state)</span>
                                        </div>
                                        if let Some(ref err) = dl.error_message {
                                            <div class="rounded-lg border border-rose-500/25 bg-rose-500/10 px-3 py-2 text-xs text-rose-300">
                                                (err)
                                            </div>
                                        }
                                    </div>

                                    if user.is_admin() {
                                        <div class="flex shrink-0 flex-wrap items-center gap-2">
                                            if dl.status == "completed" || (dl.status == "failed" && dl.progress >= 0.99) {
                                                <form method="POST" action=(href!(retry_import))>
                                                    <input type="hidden" name="download_id" value=(dl.id)>
                                                    <button
                                                        type="submit"
                                                        class="rounded-md bg-zinc-100 px-3 py-1.5 text-xs font-medium text-zinc-950 transition hover:bg-white"
                                                    >
                                                        "Import Now"
                                                    </button>
                                                </form>
                                            }
                                            <form method="POST" action=(href!(remove))>
                                                <input type="hidden" name="download_id" value=(dl.id)>
                                                <input type="hidden" name="delete_from_client" value="false">
                                                <button
                                                    type="submit"
                                                    class="rounded-md border border-zinc-800 px-2.5 py-1.5 text-xs text-zinc-400 transition hover:border-rose-500/30 hover:text-rose-300"
                                                >
                                                    "Remove"
                                                </button>
                                            </form>
                                        </div>
                                    }
                                </div>

                                <div class="mt-3.5 flex items-center gap-3">
                                    <div class="h-1 flex-1 overflow-hidden rounded-full bg-zinc-800">
                                        <div
                                            class=(class!(
                                                "h-full rounded-full transition-all",
                                                "bg-emerald-400" if is_done else "bg-zinc-200"
                                            ))
                                            style=(format!("width: {pct}%"))
                                        ></div>
                                    </div>
                                    <span class="w-10 text-right font-mono text-xs tabular-nums text-zinc-400">
                                        (pct) "%"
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
        Ok(()) => Ok(see_other(format!(
            "{base}?msg={}",
            urlencoding::encode("Synced download status with qBittorrent")
        ))),
        Err(err) => Ok(see_other(format!(
            "{base}?err={}",
            urlencoding::encode(&err.to_string())
        ))),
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
        return Ok(see_other(format!(
            "{base}?err={}",
            urlencoding::encode("Download not found")
        )));
    };

    match importer::import_download(&state.db, &state.config.media, &dl).await {
        Ok(summary) => Ok(see_other(format!(
            "{base}?msg={}",
            urlencoding::encode(&format!("Imported {} file(s)", summary.files_imported))
        ))),
        Err(err) => Ok(see_other(format!(
            "{base}?err={}",
            urlencoding::encode(&err.to_string())
        ))),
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
        if form.delete_from_client
            && let Some(hash) = dl.info_hash.as_deref()
        {
            let _ = state.qbittorrent.delete_torrent(hash, false).await;
        }
        if matches!(dl.status.as_str(), "queued" | "downloading") {
            let _ = worker::reconcile_failed_download_media(&state.db, dl).await;
        }
    }

    downloads::delete_download(&state.db, form.download_id)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    Ok(see_other(format!(
        "{base}?msg={}",
        urlencoding::encode("Download entry removed")
    )))
}
