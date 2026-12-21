use std::collections::HashMap;

use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::request::Bytes;
use topcoat::router::{href, page, query_params, route};
use topcoat::view::{View, view};

use crate::components::{alert_box, app_shell};
use crate::db::{downloads, media};
use crate::i18n::t;
use crate::services::auth::require_admin;
use crate::services::flash::{FlashMessage, FlashText, set_flash, take_flash};
use crate::services::importer::{self, ManualImportMapping};
use crate::services::notifications;
use crate::services::scorer::format_bytes;
use crate::state::AppState;

#[query_params]
struct ManualImportQuery {
    download_id: Option<i64>,
}

fn parse_urlencoded_pairs(raw: &[u8]) -> Vec<(String, String)> {
    let body = String::from_utf8_lossy(raw);
    body.split('&')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            let key = urlencoding::decode(&k.replace('+', " ")).ok()?.into_owned();
            let val = urlencoding::decode(&v.replace('+', " ")).ok()?.into_owned();
            Some((key, val))
        })
        .collect()
}

#[page(with(Metadata::new().title(t!(title_activity))))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let flash = take_flash(cx);

    let q = query_params::<ManualImportQuery>(cx).ok();
    let download_id = q.and_then(|q| q.download_id).unwrap_or(0);
    let dl = if download_id > 0 {
        downloads::find_by_id(&state.db, download_id)
            .await
            .map_err(topcoat::Error::from_anyhow)?
    } else {
        None
    };

    let (candidates, episodes, load_err) = match dl.as_ref() {
        None => (
            Vec::new(),
            Vec::new(),
            Some(t!(activity_msg_not_found).resolve(cx).into_owned()),
        ),
        Some(dl) => {
            let eps = if let Some(show_id) = dl.tv_show_id {
                media::list_episodes(&state.db, show_id)
                    .await
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            match importer::list_download_video_candidates(&state.config.media, dl, &eps) {
                Ok(list) => (list, eps, None),
                Err(err) => (Vec::new(), eps, Some(err.to_string())),
            }
        }
    };

    let is_tv = dl.as_ref().is_some_and(|d| d.media_type == "tv");

    Ok(view! {
        app_shell(
            user: &admin,
            active: "activity",
            <div class="space-y-6">
                <div class="flex flex-wrap items-center justify-between gap-4">
                    <div>
                        <h1 class="text-2xl font-semibold tracking-tight text-zinc-50">
                            (t!(manual_import_title))
                        </h1>
                        <p class="mt-1 text-sm text-zinc-400">
                            (t!(manual_import_subtitle))
                        </p>
                    </div>
                    <a
                        href=(href!(crate::app::activity::page))
                        class="rounded-lg border border-zinc-800 bg-zinc-900 px-3.5 py-2 text-xs font-medium text-zinc-200 transition hover:border-zinc-700 hover:text-white"
                    >
                        "← "
                        (t!(manual_import_back))
                    </a>
                </div>

                if let Some(ref fl) = flash {
                    alert_box(kind: fl.kind.as_str(), message: &fl.message)
                }

                if let Some(ref dl_row) = dl {
                    <div
                        class="rounded-xl border border-zinc-800/80 bg-zinc-900/40 px-4 py-3 text-xs text-zinc-300"
                    >
                        <div class="font-medium text-zinc-100">(&dl_row.title)</div>
                        if let Some(ref path) = dl_row.content_path {
                            <div class="mt-1 font-mono text-[11px] text-zinc-500">
                                (path)
                            </div>
                        }
                    </div>
                }

                if let Some(ref err) = load_err {
                    alert_box(kind: "error", message: err)
                } else if candidates.is_empty() {
                    <div
                        class="rounded-xl border border-dashed border-zinc-800 bg-zinc-900/30 p-10 text-center text-sm text-zinc-400"
                    >
                        (t!(manual_import_no_files))
                    </div>
                } else if let Some(ref dl_row) = dl {
                    <form
                        method="POST"
                        action=(href!(apply))
                        class="space-y-4 rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-5"
                    >
                        <input type="hidden" name="download_id" value=(dl_row.id)>
                        <input type="hidden" name="file_count" value=(candidates.len())>

                        <div class="overflow-x-auto">
                            <table class="w-full text-left text-sm">
                                <thead
                                    class="border-b border-zinc-800 text-[11px] font-medium uppercase tracking-wider text-zinc-500"
                                >
                                    <tr>
                                        <th class="py-2 pr-3">(t!(manual_import_col_include))</th>
                                        <th class="py-2 pr-4">(t!(manual_import_col_file))</th>
                                        <th class="px-3 py-2">(t!(manual_import_col_size))</th>
                                        if is_tv {
                                            <th class="px-3 py-2">(t!(manual_import_col_season))</th>
                                            <th class="px-3 py-2">(t!(manual_import_col_episode))</th>
                                        }
                                    </tr>
                                </thead>
                                <tbody class="divide-y divide-zinc-800/60">
                                    for (idx, cand) in candidates.iter().enumerate() {
                                        let include_checked = if is_tv {
                                            cand.guessed_season.is_some()
                                                && cand.guessed_episode.is_some()
                                        } else {
                                            idx == 0
                                        };
                                        let season_val = cand
                                            .guessed_season
                                            .or(dl_row.season_number)
                                            .map(|n| n.to_string())
                                            .unwrap_or_default();
                                        let ep_val = cand
                                            .guessed_episode
                                            .or(dl_row.episode_number)
                                            .map(|n| n.to_string())
                                            .unwrap_or_default();
                                        <tr>
                                            <td class="py-2.5 pr-3">
                                                <input
                                                    type="checkbox"
                                                    name=(format!("include_{idx}"))
                                                    value="1"
                                                    checked=(include_checked)
                                                    class="h-4 w-4 rounded border-zinc-700 bg-zinc-950 accent-zinc-100"
                                                >
                                                <input
                                                    type="hidden"
                                                    name=(format!("path_{idx}"))
                                                    value=(&cand.rel_path)
                                                >
                                            </td>
                                            <td class="py-2.5 pr-4 font-mono text-xs text-zinc-200">
                                                (&cand.rel_path)
                                            </td>
                                            <td
                                                class="whitespace-nowrap px-3 py-2.5 font-mono text-xs tabular-nums text-zinc-400"
                                            >
                                                (format_bytes(cand.size_bytes as i64))
                                            </td>
                                            if is_tv {
                                                <td class="px-3 py-2.5">
                                                    <input
                                                        type="number"
                                                        min="0"
                                                        name=(format!("season_{idx}"))
                                                        value=(&season_val)
                                                        class="h-8 w-20 rounded-md border border-zinc-800 bg-zinc-950 px-2 font-mono text-xs text-zinc-100 outline-none focus:border-zinc-600"
                                                    >
                                                </td>
                                                <td class="px-3 py-2.5">
                                                    <input
                                                        type="number"
                                                        min="1"
                                                        name=(format!("episode_{idx}"))
                                                        value=(&ep_val)
                                                        class="h-8 w-20 rounded-md border border-zinc-800 bg-zinc-950 px-2 font-mono text-xs text-zinc-100 outline-none focus:border-zinc-600"
                                                    >
                                                </td>
                                            }
                                        </tr>
                                    }
                                </tbody>
                            </table>
                        </div>

                        if is_tv && !episodes.is_empty() {
                            <div class="text-[11px] font-mono text-zinc-500">
                                (format!("DB episodes available: {}", episodes.len()))
                            </div>
                        }

                        <div class="flex items-center gap-2 pt-1">
                            <button
                                type="submit"
                                class="h-9 rounded-lg bg-zinc-100 px-4 text-xs font-medium text-zinc-950 transition hover:bg-white"
                            >
                                (t!(manual_import_submit))
                            </button>
                        </div>
                    </form>
                }
            </div>
        )
    })
}

#[route(POST "./apply")]
pub async fn apply(cx: &Cx, raw: Bytes) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let activity_href = href!(crate::app::activity::page).resolve(cx);

    let map: HashMap<String, String> = parse_urlencoded_pairs(&raw).into_iter().collect();
    let download_id: i64 = map
        .get("download_id")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let file_count: usize = map
        .get("file_count")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    let Some(dl) = downloads::find_by_id(&state.db, download_id)
        .await
        .map_err(topcoat::Error::from_anyhow)?
    else {
        set_flash(cx, FlashMessage::error(FlashText::ActivityNotFound));
        return Ok(see_other(activity_href));
    };

    let mut mappings = Vec::new();
    for idx in 0..file_count {
        if map.get(&format!("include_{idx}")).map(String::as_str) != Some("1") {
            continue;
        }
        let Some(rel_path) = map.get(&format!("path_{idx}")).cloned() else {
            continue;
        };
        let season_number = map
            .get(&format!("season_{idx}"))
            .and_then(|s| s.trim().parse::<i32>().ok());
        let episode_number = map
            .get(&format!("episode_{idx}"))
            .and_then(|s| s.trim().parse::<i32>().ok());
        mappings.push(ManualImportMapping {
            rel_path,
            season_number,
            episode_number,
        });
    }

    match importer::import_download_manual(&state.db, &state.config.media, &dl, &mappings).await {
        Ok(summary) => {
            notifications::notify_media_available(state, &dl, &summary).await;
            set_flash(
                cx,
                FlashMessage::success(FlashText::ActivityImported {
                    count: summary.files_imported,
                }),
            );
            Ok(see_other(activity_href))
        }
        Err(err) => {
            set_flash(
                cx,
                FlashMessage::error(FlashText::Raw {
                    message: err.to_string(),
                }),
            );
            Ok(see_other(format!(
                "{}?download_id={download_id}",
                href!(page).resolve(cx)
            )))
        }
    }
}
