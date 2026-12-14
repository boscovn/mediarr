topcoat::icon::iconify::include!("lucide");

use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::icon::icon;
use topcoat::router::href;
use topcoat::runtime::{Event, signal};
use topcoat::view::{Child, View, class, component, view};

use crate::db::requests;
use crate::db::users::User;
use crate::integrations::tmdb::{MediaKind, MediaSummary};
use crate::state::AppState;

#[component]
pub async fn status_badge(cx: &Cx, status: &str) -> Result<impl View> {
    let (label, pill_tone, dot_tone) = match status {
        "available" | "imported" => (
            "Available",
            "bg-emerald-500/12 text-emerald-300 ring-emerald-500/25",
            "bg-emerald-400",
        ),
        "partial" | "partially_available" => (
            "Partial",
            "bg-teal-500/12 text-teal-300 ring-teal-500/25",
            "bg-teal-400",
        ),
        "downloading" | "importing" => (
            "Downloading",
            "bg-sky-500/12 text-sky-300 ring-sky-500/25",
            "bg-sky-400",
        ),
        "completed" => (
            "Completed",
            "bg-emerald-500/12 text-emerald-300 ring-emerald-500/25",
            "bg-emerald-400",
        ),
        "approved" => (
            "Approved",
            "bg-zinc-100/10 text-zinc-200 ring-white/15",
            "bg-zinc-200",
        ),
        "pending" | "requested" | "wanted" | "queued" => (
            "Requested",
            "bg-amber-500/12 text-amber-300 ring-amber-500/25",
            "bg-amber-400",
        ),
        "declined" | "failed" => (
            if status == "declined" {
                "Declined"
            } else {
                "Failed"
            },
            "bg-rose-500/12 text-rose-300 ring-rose-500/25",
            "bg-rose-400",
        ),
        "unmonitored" => (
            "Unmonitored",
            "bg-zinc-900/90 text-zinc-400 ring-zinc-800",
            "bg-zinc-500",
        ),
        other => (
            other,
            "bg-zinc-900/90 text-zinc-300 ring-zinc-800",
            "bg-zinc-400",
        ),
    };

    Ok(view! {
        <span class=(class!("inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 text-[11px] font-medium ring-1 backdrop-blur-md", pill_tone))>
            <span class=(class!("h-1.5 w-1.5 rounded-full", dot_tone))></span>
            (label)
        </span>
    })
}

#[component]
pub async fn media_card(
    cx: &Cx,
    item: &MediaSummary,
    local_status: Option<&str>,
) -> Result<impl View> {
    let state: &AppState = context(cx);
    let poster = state.tmdb.poster_url(item.poster_path.as_deref(), "w342");
    let detail_href = match item.kind {
        MediaKind::Movie => href!(
            crate::app::movie::tmdb_id::page,
            crate::app::movie::tmdb_id::tmdb_id: item.tmdb_id
        )
        .resolve(cx),
        MediaKind::Tv => href!(
            crate::app::tv::tmdb_id::page,
            crate::app::tv::tmdb_id::tmdb_id: item.tmdb_id
        )
        .resolve(cx),
    };
    let kind_label = match item.kind {
        MediaKind::Movie => "Movie",
        MediaKind::Tv => "Series",
    };

    Ok(view! {
        <a
            href=(detail_href)
            class="group flex flex-col focus:outline-none"
        >
            <div class="relative aspect-[2/3] w-full overflow-hidden rounded-lg bg-zinc-900 ring-1 ring-white/[0.08] transition duration-200 group-hover:ring-white/25">
                if let Some(url) = poster {
                    <img
                        src=(url)
                        alt=(&item.title)
                        loading="lazy"
                        class="h-full w-full object-cover transition duration-300 ease-out group-hover:scale-[1.03]"
                    >
                } else {
                    <div class="flex h-full w-full flex-col items-center justify-center gap-2 text-zinc-600">
                        <span class="block h-5 w-5">icon(data: lucide::FILM)</span>
                        <span class="text-xs">"No poster"</span>
                    </div>
                }

                if let Some(st) = local_status {
                    <div class="absolute right-2 top-2">
                        status_badge(status: st)
                    </div>
                }
            </div>

            <div class="mt-2 space-y-0.5">
                <h3 class="line-clamp-1 text-[13px] font-medium text-zinc-100 transition group-hover:text-white">
                    (&item.title)
                </h3>
                <div class="flex items-center gap-1.5 font-mono text-[11px] tabular-nums text-zinc-500">
                    if let Some(y) = item.year {
                        <span>(y)</span>
                    } else {
                        <span>"—"</span>
                    }
                    <span>"·"</span>
                    <span class="font-sans">(kind_label)</span>
                    if item.vote_average > 0.0 {
                        <span>"·"</span>
                        <span class="text-zinc-400">(format!("★ {:.1}", item.vote_average))</span>
                    }
                </div>
            </div>
        </a>
    })
}

#[component]
pub async fn app_shell(
    cx: &Cx,
    user: &User,
    active: &str,
    #[default] child: Child<'_>,
) -> Result<impl View> {
    let state: &AppState = context(cx);
    let query = signal(cx, String::new);
    let pending_count = if user.is_admin() {
        requests::count_pending(&state.db).await.unwrap_or(0)
    } else {
        0
    };
    let user_initial = user
        .username
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "U".to_string());

    let sidebar_link = move |key: &str| {
        class!(
            "flex items-center justify-between gap-2.5 rounded-lg px-2.5 py-2 text-sm transition",
            "bg-zinc-900 font-medium text-zinc-50 ring-1 ring-white/[0.06]" if active == key
            else "text-zinc-400 hover:bg-zinc-900/60 hover:text-zinc-100"
        )
    };

    let mobile_link = move |key: &str| {
        class!(
            "inline-flex shrink-0 items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition",
            "bg-zinc-800 text-zinc-50" if active == key
            else "text-zinc-400 hover:bg-zinc-900 hover:text-zinc-100"
        )
    };

    Ok(view! {
        <div class="flex min-h-screen bg-zinc-950 text-zinc-200">
            <aside class="sticky top-0 hidden h-screen w-56 shrink-0 flex-col border-r border-zinc-800/80 bg-zinc-950 md:flex lg:w-60">
                <div class="flex h-14 items-center border-b border-zinc-800/80 px-4">
                    <a href=(href!(crate::app::discover)) class="group flex items-center gap-2.5">
                        <span class="flex h-7 w-7 items-center justify-center rounded-md bg-zinc-100 text-zinc-950 transition group-hover:bg-white">
                            <span class="block h-3.5 w-3.5">icon(data: lucide::FILM)</span>
                        </span>
                        <span class="text-[15px] font-semibold tracking-tight text-zinc-50">
                            "Mediarr"
                        </span>
                    </a>
                </div>

                <nav class="flex-1 space-y-6 overflow-y-auto px-3 py-4">
                    <div class="space-y-0.5">
                        <a href=(href!(crate::app::discover)) class=(sidebar_link("discover"))>
                            <span class="flex items-center gap-2.5">
                                <span class="block h-4 w-4 shrink-0">icon(data: lucide::COMPASS)</span>
                                <span>"Discover"</span>
                            </span>
                        </a>
                        <a href=(href!(crate::app::movie::page)) class=(sidebar_link("movies"))>
                            <span class="flex items-center gap-2.5">
                                <span class="block h-4 w-4 shrink-0">icon(data: lucide::FILM)</span>
                                <span>"Movies"</span>
                            </span>
                        </a>
                        <a href=(href!(crate::app::tv::page)) class=(sidebar_link("tv"))>
                            <span class="flex items-center gap-2.5">
                                <span class="block h-4 w-4 shrink-0">icon(data: lucide::TV)</span>
                                <span>"TV Shows"</span>
                            </span>
                        </a>
                        <a href=(href!(crate::app::library::page)) class=(sidebar_link("library"))>
                            <span class="flex items-center gap-2.5">
                                <span class="block h-4 w-4 shrink-0">icon(data: lucide::LIBRARY)</span>
                                <span>"Library"</span>
                            </span>
                        </a>
                        <a href=(href!(crate::app::requests::page)) class=(sidebar_link("requests"))>
                            <span class="flex items-center gap-2.5">
                                <span class="block h-4 w-4 shrink-0">icon(data: lucide::INBOX)</span>
                                <span>"Requests"</span>
                            </span>
                            if pending_count > 0 {
                                <span class="rounded-full bg-zinc-100 px-1.5 py-0.5 font-mono text-[10px] font-semibold leading-none tabular-nums text-zinc-950">
                                    (pending_count)
                                </span>
                            }
                        </a>
                        <a href=(href!(crate::app::activity::page)) class=(sidebar_link("activity"))>
                            <span class="flex items-center gap-2.5">
                                <span class="block h-4 w-4 shrink-0">icon(data: lucide::ACTIVITY)</span>
                                <span>"Activity"</span>
                            </span>
                        </a>
                    </div>

                    if user.is_admin() {
                        <div class="space-y-1">
                            <div class="px-2.5 pb-1 text-[11px] font-medium tracking-wide text-zinc-500">
                                "Admin"
                            </div>
                            <div class="space-y-0.5">
                                <a href=(href!(crate::app::admin::users::page)) class=(sidebar_link("admin-users"))>
                                    <span class="flex items-center gap-2.5">
                                        <span class="block h-4 w-4 shrink-0">icon(data: lucide::USERS)</span>
                                        <span>"Users"</span>
                                    </span>
                                </a>
                                <a href=(href!(crate::app::admin::status::page)) class=(sidebar_link("admin-status"))>
                                    <span class="flex items-center gap-2.5">
                                        <span class="block h-4 w-4 shrink-0">icon(data: lucide::SERVER)</span>
                                        <span>"System"</span>
                                    </span>
                                </a>
                            </div>
                        </div>
                    }
                </nav>

                <div class="border-t border-zinc-800/80 p-3">
                    <div class="flex items-center justify-between gap-2 rounded-lg px-2 py-1.5">
                        <div class="flex min-w-0 items-center gap-2.5">
                            <span class="flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-zinc-800 text-xs font-medium text-zinc-200 ring-1 ring-white/[0.08]">
                                (&user_initial)
                            </span>
                            <div class="min-w-0">
                                <div class="truncate text-xs font-medium text-zinc-100">(&user.username)</div>
                                <div class="text-[11px] text-zinc-500">
                                    if user.is_admin() { "Admin" } else { "Member" }
                                </div>
                            </div>
                        </div>
                        <form method="POST" action=(href!(crate::app::logout::logout))>
                            <button
                                type="submit"
                                title="Sign out"
                                class="flex h-7 w-7 items-center justify-center rounded-md text-zinc-500 transition hover:bg-zinc-800 hover:text-zinc-100"
                            >
                                <span class="block h-3.5 w-3.5">icon(data: lucide::LOG_OUT)</span>
                            </button>
                        </form>
                    </div>
                </div>
            </aside>

            <div class="flex min-w-0 flex-1 flex-col">
                <header class="sticky top-0 z-30 border-b border-zinc-800/80 bg-zinc-950/85 backdrop-blur-md">
                    <div class="mx-auto flex h-14 w-full max-w-[1320px] items-center justify-between gap-3 px-4 sm:px-6 lg:px-8">
                        <a href=(href!(crate::app::discover)) class="flex shrink-0 items-center gap-2 md:hidden">
                            <span class="flex h-7 w-7 items-center justify-center rounded-md bg-zinc-100 text-zinc-950">
                                <span class="block h-3.5 w-3.5">icon(data: lucide::FILM)</span>
                            </span>
                            <span class="text-sm font-semibold tracking-tight text-zinc-50">"Mediarr"</span>
                        </a>

                        <div class="relative flex-1 max-w-md">
                            <span class="pointer-events-none absolute left-3 top-1/2 block h-4 w-4 -translate-y-1/2 text-zinc-500">
                                icon(data: lucide::SEARCH)
                            </span>
                            <input
                                id="global-search"
                                name="q"
                                type="search"
                                placeholder="Search movies and series..."
                                :value=$(query.get())
                                @input=$(|e: Event| query.set(e.target.value))
                                class="h-9 w-full rounded-lg border border-zinc-800 bg-zinc-900/90 pl-9 pr-3 text-sm text-zinc-100 placeholder-zinc-500 outline-none transition focus:border-zinc-600 focus:bg-zinc-900"
                            >
                        </div>

                        <div class="flex items-center gap-2 md:hidden">
                            <form method="POST" action=(href!(crate::app::logout::logout))>
                                <button
                                    type="submit"
                                    title="Sign out"
                                    class="flex h-8 w-8 items-center justify-center rounded-lg border border-zinc-800 bg-zinc-900 text-zinc-400 transition hover:text-zinc-100"
                                >
                                    <span class="block h-3.5 w-3.5">icon(data: lucide::LOG_OUT)</span>
                                </button>
                            </form>
                        </div>
                    </div>

                    <nav class="flex items-center gap-1 overflow-x-auto border-t border-zinc-800/60 px-4 py-2 md:hidden">
                        <a href=(href!(crate::app::discover)) class=(mobile_link("discover"))>"Discover"</a>
                        <a href=(href!(crate::app::movie::page)) class=(mobile_link("movies"))>"Movies"</a>
                        <a href=(href!(crate::app::tv::page)) class=(mobile_link("tv"))>"TV Shows"</a>
                        <a href=(href!(crate::app::library::page)) class=(mobile_link("library"))>"Library"</a>
                        <a href=(href!(crate::app::requests::page)) class=(mobile_link("requests"))>
                            "Requests"
                            if pending_count > 0 {
                                <span class="rounded-full bg-zinc-100 px-1.5 font-mono text-[10px] font-semibold text-zinc-950">(pending_count)</span>
                            }
                        </a>
                        <a href=(href!(crate::app::activity::page)) class=(mobile_link("activity"))>"Activity"</a>
                        if user.is_admin() {
                            <a href=(href!(crate::app::admin::users::page)) class=(mobile_link("admin-users"))>"Users"</a>
                            <a href=(href!(crate::app::admin::status::page)) class=(mobile_link("admin-status"))>"System"</a>
                        }
                    </nav>
                </header>

                <main class="mx-auto w-full max-w-[1320px] flex-1 px-4 py-6 sm:px-6 lg:px-8 lg:py-8">
                    crate::app::global_search_results(
                        query: $(query.get()),
                        query_signal: query.clone(),
                    )
                    (child)
                </main>
            </div>
        </div>
    })
}

#[component]
pub async fn alert_box(cx: &Cx, kind: &str, message: &str) -> Result<impl View> {
    let tone = match kind {
        "error" => "border-rose-500/25 bg-rose-500/10 text-rose-200",
        "success" => "border-emerald-500/25 bg-emerald-500/10 text-emerald-200",
        "warning" => "border-amber-500/25 bg-amber-500/10 text-amber-200",
        _ => "border-zinc-800 bg-zinc-900/90 text-zinc-300",
    };

    Ok(view! {
        <div class=(class!("rounded-lg border px-4 py-3 text-sm", tone))>
            (message)
        </div>
    })
}
