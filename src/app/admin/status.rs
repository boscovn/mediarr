use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, page, route};
use topcoat::view::{View, class, view};

use crate::components::{alert_box, app_shell};
use crate::db;
use crate::i18n::{active_locale_code, strip_isolates, t};
use crate::integrations::{HealthState, HealthStatus};
use crate::services::auth::require_admin;
use crate::services::flash::{FlashMessage, FlashText, set_flash, take_flash};
use crate::services::languages::{LanguagePreference, format_preference_summary};
use crate::services::monitor;
use crate::services::notifications;
use crate::services::oidc::OidcClient;
use crate::state::AppState;

fn localize_health_message(cx: &Cx, raw: &str) -> String {
    match raw {
        "Connected to TMDB API" => t!(health_tmdb_connected).resolve(cx).into_owned(),
        "Disabled (local auth mode)" => t!(health_disabled_local_auth).resolve(cx).into_owned(),
        "Disabled" => t!(admin_status_disabled).resolve(cx).into_owned(),
        "API key not configured in config.toml" => {
            t!(health_api_key_missing).resolve(cx).into_owned()
        }
        "URL or API key not configured in config.toml" => {
            t!(health_url_or_api_key_missing).resolve(cx).into_owned()
        }
        "URL or topic not configured in config.toml" => {
            t!(health_url_or_topic_missing).resolve(cx).into_owned()
        }
        "URL not configured in config.toml" => t!(health_url_missing).resolve(cx).into_owned(),
        other => {
            if let Some(inner) = other
                .strip_prefix("Connected (")
                .and_then(|s| s.strip_suffix(')'))
            {
                t!(health_connected_detail, detail: inner)
                    .resolve(cx)
                    .into_owned()
            } else {
                other.to_string()
            }
        }
    }
}

#[page(with(Metadata::new().title(t!(title_admin_status))))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let ui_locale = active_locale_code(cx);
    let flash = take_flash(cx);

    let (
        tmdb_health,
        prowlarr_health,
        qbit_health,
        oidc_health,
        ntfy_health,
        jellyfin_health,
        db_stats,
    ) = tokio::join!(
        state.tmdb.health_check(),
        state.prowlarr.health_check(),
        state.qbittorrent.health_check(),
        state.oidc.health_check(),
        state.ntfy.health_check(),
        state.jellyfin.health_check(),
        db::stats(&state.db),
    );
    let stats = db_stats.unwrap_or_default();

    let cfg = &state.config;
    let oidc_name = cfg.auth.oidc.display_name.as_str();
    let auth_mode = match (cfg.auth.local_enabled, cfg.auth.oidc.enabled) {
        (true, true) => {
            strip_isolates(&t!(admin_status_auth_local_oidc, provider: oidc_name).resolve(cx))
        }
        (false, true) => {
            strip_isolates(&t!(admin_status_auth_oidc_only, provider: oidc_name).resolve(cx))
        }
        (true, false) => t!(admin_status_auth_local).resolve(cx).into_owned(),
        (false, false) => t!(admin_status_auth_none).resolve(cx).into_owned(),
    };
    let redirect_uri = OidcClient::redirect_uri(&cfg.server.base_url);
    let default_lang_pref = LanguagePreference::from_config(&cfg.media.languages);
    let default_lang_summary = format_preference_summary(&default_lang_pref, None, &ui_locale);
    let ntfy_summary = if state.ntfy.is_enabled() {
        let target = state.ntfy.display_target();
        if target.contains("unix:") {
            format!(
                "{} (topic: {}, auth: {}, priority: {})",
                target,
                cfg.notifications.ntfy.topic.trim(),
                state.ntfy.auth_mode(),
                cfg.notifications.ntfy.priority
            )
        } else {
            format!(
                "{}/{} (auth: {}, priority: {})",
                target,
                cfg.notifications.ntfy.topic.trim(),
                state.ntfy.auth_mode(),
                cfg.notifications.ntfy.priority
            )
        }
    } else {
        t!(admin_status_ntfy_disabled).resolve(cx).into_owned()
    };
    let jellyfin_summary = if state.jellyfin.is_enabled() {
        format!(
            "{} (mode: {})",
            state.jellyfin.display_target(),
            cfg.notifications.jellyfin.update_mode.as_str()
        )
    } else {
        t!(admin_status_jellyfin_disabled).resolve(cx).into_owned()
    };
    let server_listen = cfg.server.listen_display();
    let tv_monitor_summary = if cfg.monitoring.enabled {
        strip_isolates(
            &t!(
                admin_status_tv_monitor_enabled,
                refresh: cfg.monitoring.metadata_refresh_interval_minutes,
                search: cfg.monitoring.episode_search_interval_minutes,
                delay: cfg.monitoring.air_date_delay_days,
            )
            .resolve(cx),
        )
    } else {
        t!(admin_status_tv_monitor_disabled)
            .resolve(cx)
            .into_owned()
    };

    let checks: [(String, HealthStatus); 6] = [
        (t!(admin_status_tmdb).resolve(cx).into_owned(), tmdb_health),
        (
            t!(admin_status_prowlarr).resolve(cx).into_owned(),
            prowlarr_health,
        ),
        (t!(admin_status_qbit).resolve(cx).into_owned(), qbit_health),
        (t!(admin_status_oidc).resolve(cx).into_owned(), oidc_health),
        (t!(admin_status_ntfy).resolve(cx).into_owned(), ntfy_health),
        (
            t!(admin_status_jellyfin).resolve(cx).into_owned(),
            jellyfin_health,
        ),
    ];

    Ok(view! {
        app_shell(
            user: &admin,
            active: "admin-status",
            <div class="space-y-6">
                <div class="flex flex-wrap items-center justify-between gap-4">
                    <div>
                        <h1 class="text-2xl font-semibold tracking-tight text-zinc-50">
                            (t!(nav_system))
                        </h1>
                        <p class="mt-1 text-sm text-zinc-400">
                            (t!(admin_status_subtitle))
                        </p>
                    </div>

                    <div class="flex flex-wrap items-center gap-2">
                        <form method="POST" action=(href!(run_tv_monitor))>
                            <button
                                type="submit"
                                class="rounded-lg border border-zinc-800 bg-zinc-900 px-3.5 py-2 text-xs font-medium text-zinc-200 transition hover:border-zinc-700 hover:bg-zinc-800 hover:text-white"
                            >
                                (t!(admin_status_tv_monitor_run))
                            </button>
                        </form>
                        if state.jellyfin.is_enabled() {
                            <form method="POST" action=(href!(refresh_jellyfin))>
                                <button
                                    type="submit"
                                    class="rounded-lg border border-zinc-800 bg-zinc-900 px-3.5 py-2 text-xs font-medium text-zinc-200 transition hover:border-zinc-700 hover:bg-zinc-800 hover:text-white"
                                >
                                    (t!(admin_status_jellyfin_refresh))
                                </button>
                            </form>
                        }
                        if state.ntfy.is_enabled() {
                            <form method="POST" action=(href!(test_ntfy))>
                                <button
                                    type="submit"
                                    class="rounded-lg border border-zinc-800 bg-zinc-900 px-3.5 py-2 text-xs font-medium text-zinc-200 transition hover:border-zinc-700 hover:bg-zinc-800 hover:text-white"
                                >
                                    (t!(admin_status_ntfy_test))
                                </button>
                            </form>
                        }
                    </div>
                </div>

                if let Some(ref fl) = flash {
                    alert_box(kind: fl.kind.as_str(), message: &fl.message)
                }

                <section class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
                    for (name, health) in checks {
                        let (pill_tone, dot_tone) = match health.state {
                            HealthState::Healthy => (
                                "bg-emerald-500/12 text-emerald-300 ring-emerald-500/25",
                                "bg-emerald-400",
                            ),
                            HealthState::Disabled => (
                                "bg-zinc-800/80 text-zinc-400 ring-zinc-700",
                                "bg-zinc-500",
                            ),
                            HealthState::Unhealthy => (
                                "bg-rose-500/12 text-rose-300 ring-rose-500/25",
                                "bg-rose-400",
                            ),
                        };
                        let health_msg = localize_health_message(cx, &health.message);
                        <div
                            class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-4"
                        >
                            <div class="flex items-center justify-between gap-2">
                                <h2 class="text-sm font-medium text-zinc-100">(name)</h2>
                                <span
                                    class=(class!(
                                        "inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 text-[11px] font-medium ring-1",
                                        pill_tone,
                                    ))
                                >
                                    <span class=(class!("h-1.5 w-1.5 rounded-full", dot_tone))></span>
                                    match health.state {
                                        HealthState::Healthy => (t!(admin_status_healthy)),
                                        HealthState::Disabled => (t!(admin_status_disabled)),
                                        HealthState::Unhealthy => (t!(admin_status_offline)),
                                    }
                                </span>
                            </div>
                            <p class="mt-2 font-mono text-xs text-zinc-400">
                                (&health_msg)
                            </p>
                        </div>
                    }
                </section>

                <section class="grid grid-cols-2 gap-3 sm:grid-cols-4">
                    <div
                        class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-4"
                    >
                        <div class="text-xs text-zinc-500">(t!(nav_users))</div>
                        <div
                            class="mt-1 font-mono text-2xl font-semibold tabular-nums text-zinc-50"
                        >
                            (stats.users)
                        </div>
                    </div>
                    <div
                        class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-4"
                    >
                        <div class="text-xs text-zinc-500">
                            (t!(admin_status_movies_ratio))
                        </div>
                        <div
                            class="mt-1 font-mono text-2xl font-semibold tabular-nums text-zinc-50"
                        >
                            (stats.movies_available)
                            " / "
                            (stats.movies)
                        </div>
                    </div>
                    <div
                        class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-4"
                    >
                        <div class="text-xs text-zinc-500">
                            (t!(admin_status_series_episodes))
                        </div>
                        <div
                            class="mt-1 font-mono text-2xl font-semibold tabular-nums text-zinc-50"
                        >
                            (stats.tv_shows)
                            " / "
                            (stats.episodes_available)
                        </div>
                    </div>
                    <div
                        class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-4"
                    >
                        <div class="text-xs text-zinc-500">
                            (t!(admin_status_pending_active))
                        </div>
                        <div
                            class="mt-1 font-mono text-2xl font-semibold tabular-nums text-zinc-50"
                        >
                            (stats.pending_requests)
                            " / "
                            (stats.active_downloads)
                        </div>
                    </div>
                </section>

                <section
                    class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-5 sm:p-6"
                >
                    <h2 class="text-sm font-semibold text-zinc-100">
                        (t!(admin_status_config_heading))
                    </h2>
                    <dl
                        class="mt-4 grid grid-cols-1 gap-x-8 gap-y-4 text-sm sm:grid-cols-2"
                    >
                        <div>
                            <dt class="text-xs text-zinc-500">
                                (t!(admin_status_server_addr))
                            </dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">
                                (&server_listen)
                            </dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">
                                (t!(admin_status_auth_mode))
                            </dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-100">
                                (&auth_mode)
                            </dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">
                                (t!(admin_status_oidc_redirect))
                            </dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">
                                (&redirect_uri)
                            </dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">
                                (t!(admin_status_sqlite))
                            </dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">
                                (cfg.database.path.display().to_string())
                            </dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">
                                (t!(admin_status_movies_dir))
                            </dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">
                                (cfg.media.movie_directory.display().to_string())
                            </dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">
                                (t!(admin_status_tv_dir))
                            </dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">
                                (cfg.media.tv_directory.display().to_string())
                            </dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">
                                (t!(admin_status_import_mode))
                            </dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">
                                (cfg.media.import_mode.as_str())
                            </dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">
                                (t!(admin_status_audio_languages))
                            </dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">
                                (&default_lang_summary)
                            </dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">
                                (t!(admin_status_prowlarr_url))
                            </dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">
                                (state.prowlarr.display_target())
                            </dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">
                                (t!(admin_status_qbit_url))
                            </dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">
                                (state.qbittorrent.display_target())
                            </dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">
                                (t!(admin_status_ntfy_config))
                            </dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">
                                (&ntfy_summary)
                            </dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">
                                (t!(admin_status_jellyfin_config))
                            </dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">
                                (&jellyfin_summary)
                            </dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">
                                (t!(admin_status_scoring_rules))
                            </dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">
                                (t!(
                                    admin_status_rules_count,
                                    count: cfg.indexers.scoring_rules.len(),
                                ))
                            </dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">
                                (t!(admin_status_quality_profiles))
                            </dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">
                                if cfg.indexers.quality_profiles.is_empty() {
                                    (t!(quality_profile_default))
                                } else {
                                    (cfg.indexers.profile_names().join(", "))
                                }
                            </dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">
                                (t!(admin_status_tv_monitor_config))
                            </dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">
                                (&tv_monitor_summary)
                            </dd>
                        </div>
                    </dl>
                </section>
            </div>
        )
    })
}

#[route(POST "./ntfy-test")]
pub async fn test_ntfy(cx: &Cx) -> Result<SeeOther> {
    let admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);

    match notifications::send_test(state, &admin.username).await {
        Ok(()) => {
            set_flash(cx, FlashMessage::success(FlashText::AdminNtfyTestSent));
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

#[route(POST "./jellyfin-refresh")]
pub async fn refresh_jellyfin(cx: &Cx) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);

    match notifications::trigger_jellyfin_refresh(state).await {
        Ok(()) => {
            set_flash(cx, FlashMessage::success(FlashText::AdminJellyfinRefreshed));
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

#[route(POST "./tv-monitor-run")]
pub async fn run_tv_monitor(cx: &Cx) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);

    match monitor::run_full_monitor_cycle(state).await {
        Ok(summary) => {
            set_flash(
                cx,
                FlashMessage::success(FlashText::AdminMonitorAllDone {
                    discovered: summary.tv.metadata.episodes_discovered,
                    tv_grabbed: summary.tv.search.torrents_grabbed,
                    movie_grabbed: summary.movies.torrents_grabbed,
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
