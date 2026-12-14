use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::page;
use topcoat::view::{View, class, view};

use crate::components::app_shell;
use crate::db;
use crate::integrations::HealthStatus;
use crate::services::auth::require_admin;
use crate::services::oidc::OidcClient;
use crate::state::AppState;

#[page(with(Metadata::new().title("System & Config — Mediarr Admin")))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let admin = require_admin(cx).await?;
    let state: &AppState = context(cx);

    let (tmdb_health, prowlarr_health, qbit_health, oidc_health, db_stats) = tokio::join!(
        state.tmdb.health_check(),
        state.prowlarr.health_check(),
        state.qbittorrent.health_check(),
        state.oidc.health_check(),
        db::stats(&state.db),
    );
    let stats = db_stats.unwrap_or_default();

    let cfg = &state.config;
    let auth_mode = match (cfg.auth.local_enabled, cfg.auth.oidc.enabled) {
        (true, true) => format!("Local + OIDC ({})", cfg.auth.oidc.display_name),
        (false, true) => format!("OIDC Only ({})", cfg.auth.oidc.display_name),
        (true, false) => "Local Accounts".to_string(),
        (false, false) => "None".to_string(),
    };
    let redirect_uri = OidcClient::redirect_uri(&cfg.server.base_url);

    let checks: [(&str, HealthStatus); 4] = [
        ("TMDB Metadata", tmdb_health),
        ("Prowlarr (Torrents)", prowlarr_health),
        ("qBittorrent Web", qbit_health),
        ("OIDC Auth", oidc_health),
    ];

    Ok(view! {
        app_shell(
            user: &admin,
            active: "admin-status",
            <div class="space-y-6">
                <div>
                    <h1 class="text-2xl font-semibold tracking-tight text-zinc-50">"System"</h1>
                    <p class="mt-1 text-sm text-zinc-400">
                        "Integration health and read-only configuration loaded from config.toml (secrets redacted)."
                    </p>
                </div>

                <section class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
                    for (name, health) in checks {
                        <div class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-4">
                            <div class="flex items-center justify-between gap-2">
                                <h2 class="text-sm font-medium text-zinc-100">(name)</h2>
                                <span class=(class!(
                                    "inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 text-[11px] font-medium ring-1",
                                    "bg-emerald-500/12 text-emerald-300 ring-emerald-500/25" if health.ok
                                    else "bg-rose-500/12 text-rose-300 ring-rose-500/25"
                                ))>
                                    <span class=(class!(
                                        "h-1.5 w-1.5 rounded-full",
                                        "bg-emerald-400" if health.ok else "bg-rose-400"
                                    ))></span>
                                    if health.ok { "Healthy" } else { "Offline" }
                                </span>
                            </div>
                            <p class="mt-2 font-mono text-xs text-zinc-400">(&health.message)</p>
                        </div>
                    }
                </section>

                <section class="grid grid-cols-2 gap-3 sm:grid-cols-4">
                    <div class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-4">
                        <div class="text-xs text-zinc-500">"Users"</div>
                        <div class="mt-1 font-mono text-2xl font-semibold tabular-nums text-zinc-50">(stats.users)</div>
                    </div>
                    <div class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-4">
                        <div class="text-xs text-zinc-500">"Movies (Avail / Total)"</div>
                        <div class="mt-1 font-mono text-2xl font-semibold tabular-nums text-zinc-50">
                            (stats.movies_available) " / " (stats.movies)
                        </div>
                    </div>
                    <div class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-4">
                        <div class="text-xs text-zinc-500">"Series / Episodes"</div>
                        <div class="mt-1 font-mono text-2xl font-semibold tabular-nums text-zinc-50">
                            (stats.tv_shows) " / " (stats.episodes_available)
                        </div>
                    </div>
                    <div class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-4">
                        <div class="text-xs text-zinc-500">"Pending / Active DLs"</div>
                        <div class="mt-1 font-mono text-2xl font-semibold tabular-nums text-zinc-50">
                            (stats.pending_requests) " / " (stats.active_downloads)
                        </div>
                    </div>
                </section>

                <section class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-5 sm:p-6">
                    <h2 class="text-sm font-semibold text-zinc-100">"Active config.toml Settings"</h2>
                    <dl class="mt-4 grid grid-cols-1 gap-x-8 gap-y-4 text-sm sm:grid-cols-2">
                        <div>
                            <dt class="text-xs text-zinc-500">"Server Address"</dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">(format!("{}:{}", cfg.server.host, cfg.server.port))</dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">"Authentication Mode"</dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-100">(&auth_mode)</dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">"OIDC Callback Redirect URI"</dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">(&redirect_uri)</dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">"SQLite Database"</dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">(cfg.database.path.display().to_string())</dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">"Movies Directory"</dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">(cfg.media.movie_directory.display().to_string())</dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">"TV Directory"</dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">(cfg.media.tv_directory.display().to_string())</dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">"Import Mode"</dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">(cfg.media.import_mode.as_str())</dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">"Prowlarr URL (Torrents only)"</dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">(&cfg.indexers.prowlarr.url)</dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">"qBittorrent URL"</dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">(&cfg.downloads.qbittorrent.url)</dd>
                        </div>
                        <div>
                            <dt class="text-xs text-zinc-500">"Scoring Rules Loaded"</dt>
                            <dd class="mt-0.5 font-mono text-xs text-zinc-200">(cfg.indexers.scoring_rules.len()) " rules"</dd>
                        </div>
                    </dl>
                </section>
            </div>
        )
    })
}
