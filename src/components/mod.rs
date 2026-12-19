topcoat::icon::iconify::include!("lucide");

use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::icon::icon;
use topcoat::router::href;
use topcoat::router::request::try_original_uri;
use topcoat::runtime::{Event, signal};
use topcoat::view::{Child, View, class, component, view};

use crate::db::requests;
use crate::db::users::User;
use crate::i18n::{SUPPORTED_UI_LOCALES, active_locale_code, t};
use crate::integrations::tmdb::{MediaKind, MediaSummary};
use crate::services::languages::{
    DetectedAudio, LanguagePreference, MediaLanguageOverride, ORIGINAL_LANGUAGE_TOKEN,
    SELECTABLE_LANGUAGES, format_preference_summary, language_display_name,
    normalize_language_code, short_badge_code,
};
use crate::state::AppState;

#[component]
pub async fn locale_switcher(cx: &Cx) -> Result<impl View> {
    let active = active_locale_code(cx);
    let redirect_to = try_original_uri(cx)
        .and_then(|u| u.path_and_query())
        .map(|pq| pq.as_str().to_owned())
        .unwrap_or_else(|| "/".to_string());
    let label = t!(ui_language_label).resolve(cx).into_owned();

    Ok(view! {
        <div
            class="inline-flex items-center gap-0.5 rounded-lg border border-zinc-800 bg-zinc-900/90 p-0.5"
            aria-label=(label)
        >
            for opt in SUPPORTED_UI_LOCALES {
                let is_active = active == opt.code
                    || active.starts_with(&format!("{}-", opt.code));
                <form
                    method="POST"
                    action=(href!(crate::app::locale::switch))
                    class="inline"
                >
                    <input type="hidden" name="locale" value=(opt.code)>
                    <input type="hidden" name="redirect" value=(&redirect_to)>
                    <button
                        type="submit"
                        title=(opt.native_name)
                        class=(class!(
                            "rounded-md px-2 py-1 font-mono text-[11px] font-medium transition",
                            "bg-zinc-100 text-zinc-950" if is_active else "text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100",
                        ))
                    >
                        (opt.short_label)
                    </button>
                </form>
            }
        </div>
    })
}

#[component]
pub async fn status_badge(cx: &Cx, status: &str) -> Result<impl View> {
    let (label, pill_tone, dot_tone) = match status {
        "available" | "imported" => (
            t!(status_available).resolve(cx).into_owned(),
            "bg-emerald-500/12 text-emerald-300 ring-emerald-500/25",
            "bg-emerald-400",
        ),
        "partial" | "partially_available" => (
            t!(status_partial).resolve(cx).into_owned(),
            "bg-teal-500/12 text-teal-300 ring-teal-500/25",
            "bg-teal-400",
        ),
        "downloading" | "importing" => (
            t!(status_downloading).resolve(cx).into_owned(),
            "bg-sky-500/12 text-sky-300 ring-sky-500/25",
            "bg-sky-400",
        ),
        "completed" => (
            t!(status_completed).resolve(cx).into_owned(),
            "bg-emerald-500/12 text-emerald-300 ring-emerald-500/25",
            "bg-emerald-400",
        ),
        "approved" => (
            t!(status_approved).resolve(cx).into_owned(),
            "bg-zinc-100/10 text-zinc-200 ring-white/15",
            "bg-zinc-200",
        ),
        "pending" => (
            t!(status_pending).resolve(cx).into_owned(),
            "bg-amber-500/12 text-amber-300 ring-amber-500/25",
            "bg-amber-400",
        ),
        "requested" | "wanted" | "queued" => (
            t!(status_requested).resolve(cx).into_owned(),
            "bg-amber-500/12 text-amber-300 ring-amber-500/25",
            "bg-amber-400",
        ),
        "declined" | "failed" => (
            if status == "declined" {
                t!(status_declined).resolve(cx).into_owned()
            } else {
                t!(status_failed).resolve(cx).into_owned()
            },
            "bg-rose-500/12 text-rose-300 ring-rose-500/25",
            "bg-rose-400",
        ),
        "unmonitored" => (
            t!(status_unmonitored).resolve(cx).into_owned(),
            "bg-zinc-900/90 text-zinc-400 ring-zinc-800",
            "bg-zinc-500",
        ),
        other => (
            other.to_string(),
            "bg-zinc-900/90 text-zinc-300 ring-zinc-800",
            "bg-zinc-400",
        ),
    };

    Ok(view! {
        <span
            class=(class!(
                "inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 text-[11px] font-medium ring-1 backdrop-blur-md",
                pill_tone,
            ))
        >
            <span class=(class!("h-1.5 w-1.5 rounded-full", dot_tone))></span>
            (label)
        </span>
    })
}

#[component]
pub async fn detected_audio_badges(cx: &Cx, audio: &DetectedAudio) -> Result<impl View> {
    let dual_label = t!(lang_tag_dual).resolve(cx).into_owned();
    let multi_label = t!(lang_tag_multi).resolve(cx).into_owned();
    let vose_label = t!(lang_tag_vose).resolve(cx).into_owned();

    Ok(view! {
        for lang in &audio.languages {
            <span
                class="rounded bg-indigo-500/15 px-1.5 py-0.5 font-mono text-indigo-300"
            >
                (short_badge_code(lang))
            </span>
        }
        if audio.is_dual {
            <span
                class="rounded bg-emerald-500/15 px-1.5 py-0.5 font-mono text-emerald-300"
            >
                (&dual_label)
            </span>
        }
        if audio.is_multi {
            <span
                class="rounded bg-emerald-500/15 px-1.5 py-0.5 font-mono text-emerald-300"
            >
                (&multi_label)
            </span>
        }
        if audio.is_vose {
            <span
                class="rounded bg-amber-500/15 px-1.5 py-0.5 font-mono text-amber-300"
            >
                (&vose_label)
            </span>
        }
    })
}

#[component]
pub async fn language_override_panel(
    cx: &Cx,
    action: &str,
    original_language: Option<&str>,
    current_override: &MediaLanguageOverride,
    effective: &LanguagePreference,
) -> Result<impl View> {
    let ui_locale = active_locale_code(cx);
    let norm_orig = original_language.and_then(normalize_language_code);
    let is_custom = !current_override.is_empty();
    let effective_summary = format_preference_summary(effective, norm_orig.as_deref(), &ui_locale);

    let selected_pref = current_override
        .preferred
        .as_deref()
        .unwrap_or(effective.preferred.as_slice());
    let slot_1 = selected_pref
        .first()
        .cloned()
        .unwrap_or_else(|| ORIGINAL_LANGUAGE_TOKEN.to_string());
    let slot_2 = selected_pref.get(1).cloned().unwrap_or_default();
    let slot_3 = selected_pref.get(2).cloned().unwrap_or_default();

    let dual_val = match current_override.prefer_dual_audio {
        None => "inherit",
        Some(true) => "true",
        Some(false) => "false",
    };
    let strict_val = match current_override.strict {
        None => "inherit",
        Some(true) => "true",
        Some(false) => "false",
    };

    let options: Vec<(&'static str, String)> = SELECTABLE_LANGUAGES
        .iter()
        .map(|&code| {
            let label = if code == ORIGINAL_LANGUAGE_TOKEN {
                match norm_orig.as_deref() {
                    Some(orig) => format!(
                        "{} ({})",
                        language_display_name(ORIGINAL_LANGUAGE_TOKEN, &ui_locale),
                        language_display_name(orig, &ui_locale)
                    ),
                    None => language_display_name(ORIGINAL_LANGUAGE_TOKEN, &ui_locale),
                }
            } else {
                language_display_name(code, &ui_locale)
            };
            (code, label)
        })
        .collect();

    Ok(view! {
        <section class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-5">
            <div
                class="flex flex-wrap items-start justify-between gap-3 border-b border-zinc-800/80 pb-3"
            >
                <div>
                    <div class="flex flex-wrap items-center gap-2">
                        <h2 class="text-sm font-semibold text-zinc-100">
                            (t!(lang_panel_title))
                        </h2>
                        <span
                            class=(class!(
                                "rounded-full px-2 py-0.5 text-[11px] font-medium ring-1",
                                "bg-amber-500/12 text-amber-300 ring-amber-500/25" if is_custom else "bg-zinc-800 text-zinc-400 ring-zinc-700",
                            ))
                        >
                            if is_custom {
                                (t!(lang_source_override))
                            } else {
                                (t!(lang_source_global))
                            }
                        </span>
                    </div>
                    <p class="mt-1 text-xs text-zinc-400">(t!(lang_panel_hint))</p>
                </div>
                <div class="flex flex-wrap items-center gap-1.5 text-xs text-zinc-300">
                    <span
                        class="rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1 font-mono text-[11px] text-zinc-200"
                    >
                        (effective_summary)
                    </span>
                    if effective.prefer_dual_audio {
                        <span
                            class="rounded-md bg-emerald-500/12 px-2 py-1 text-[11px] font-medium text-emerald-300"
                        >
                            (t!(lang_dual_badge))
                        </span>
                    }
                    if effective.strict {
                        <span
                            class="rounded-md bg-rose-500/12 px-2 py-1 text-[11px] font-medium text-rose-300"
                        >
                            (t!(lang_strict_badge))
                        </span>
                    }
                </div>
            </div>

            <form method="POST" action=(action) class="mt-4 space-y-4">
                <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
                    <div class="min-w-0">
                        <label
                            for="lang-priority-1"
                            class="block text-[11px] font-medium text-zinc-400"
                        >
                            (t!(lang_priority_1))
                        </label>
                        <select
                            id="lang-priority-1"
                            name="lang_1"
                            class="mt-1.5 h-9 w-full rounded-lg border border-zinc-800 bg-zinc-950 pl-2.5 pr-8 text-xs text-zinc-100 text-ellipsis outline-none focus:border-zinc-600"
                        >
                            for (code, label) in &options {
                                <option value=(*code) selected=(slot_1 == *code)>
                                    (label)
                                </option>
                            }
                        </select>
                    </div>

                    <div class="min-w-0">
                        <label
                            for="lang-priority-2"
                            class="block text-[11px] font-medium text-zinc-400"
                        >
                            (t!(lang_priority_2))
                        </label>
                        <select
                            id="lang-priority-2"
                            name="lang_2"
                            class="mt-1.5 h-9 w-full rounded-lg border border-zinc-800 bg-zinc-950 pl-2.5 pr-8 text-xs text-zinc-100 text-ellipsis outline-none focus:border-zinc-600"
                        >
                            <option value="" selected=(slot_2.is_empty())>
                                (t!(lang_none_option))
                            </option>
                            for (code, label) in &options {
                                <option value=(*code) selected=(slot_2 == *code)>
                                    (label)
                                </option>
                            }
                        </select>
                    </div>

                    <div class="min-w-0">
                        <label
                            for="lang-priority-3"
                            class="block text-[11px] font-medium text-zinc-400"
                        >
                            (t!(lang_priority_3))
                        </label>
                        <select
                            id="lang-priority-3"
                            name="lang_3"
                            class="mt-1.5 h-9 w-full rounded-lg border border-zinc-800 bg-zinc-950 pl-2.5 pr-8 text-xs text-zinc-100 text-ellipsis outline-none focus:border-zinc-600"
                        >
                            <option value="" selected=(slot_3.is_empty())>
                                (t!(lang_none_option))
                            </option>
                            for (code, label) in &options {
                                <option value=(*code) selected=(slot_3 == *code)>
                                    (label)
                                </option>
                            }
                        </select>
                    </div>

                    <div class="min-w-0">
                        <label
                            for="lang-prefer-dual"
                            class="block text-[11px] font-medium text-zinc-400"
                        >
                            (t!(lang_dual_option))
                        </label>
                        <select
                            id="lang-prefer-dual"
                            name="prefer_dual_audio"
                            class="mt-1.5 h-9 w-full rounded-lg border border-zinc-800 bg-zinc-950 pl-2.5 pr-8 text-xs text-zinc-100 text-ellipsis outline-none focus:border-zinc-600"
                        >
                            <option value="inherit" selected=(dual_val == "inherit")>
                                (t!(lang_inherit_default))
                            </option>
                            <option value="true" selected=(dual_val == "true")>
                                (t!(lang_enabled))
                            </option>
                            <option value="false" selected=(dual_val == "false")>
                                (t!(lang_disabled))
                            </option>
                        </select>
                    </div>

                    <div class="min-w-0">
                        <label
                            for="lang-reject-unlisted"
                            class="block text-[11px] font-medium text-zinc-400"
                        >
                            (t!(lang_strict_option))
                        </label>
                        <select
                            id="lang-reject-unlisted"
                            name="strict_languages"
                            class="mt-1.5 h-9 w-full rounded-lg border border-zinc-800 bg-zinc-950 pl-2.5 pr-8 text-xs text-zinc-100 text-ellipsis outline-none focus:border-zinc-600"
                        >
                            <option value="inherit" selected=(strict_val == "inherit")>
                                (t!(lang_inherit_default))
                            </option>
                            <option value="true" selected=(strict_val == "true")>
                                (t!(lang_strict_on))
                            </option>
                            <option value="false" selected=(strict_val == "false")>
                                (t!(lang_strict_off))
                            </option>
                        </select>
                    </div>
                </div>

                <div class="flex flex-wrap items-center gap-2">
                    <button
                        type="submit"
                        name="mode"
                        value="save"
                        class="h-8 rounded-lg bg-zinc-100 px-3.5 text-xs font-medium text-zinc-950 transition hover:bg-white"
                    >
                        (t!(lang_save_override))
                    </button>
                    if is_custom {
                        <button
                            type="submit"
                            name="mode"
                            value="reset"
                            class="h-8 rounded-lg border border-zinc-800 bg-zinc-950 px-3.5 text-xs font-medium text-zinc-300 transition hover:border-zinc-700 hover:text-white"
                        >
                            (t!(lang_reset_default))
                        </button>
                    }
                </div>
            </form>
        </section>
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
            crate::app::movie::tmdb_id::tmdb_id: item.tmdb_id,
        )
        .resolve(cx),
        MediaKind::Tv => href!(
            crate::app::tv::tmdb_id::page,
            crate::app::tv::tmdb_id::tmdb_id: item.tmdb_id,
        )
        .resolve(cx),
    };
    let kind_label = match item.kind {
        MediaKind::Movie => t!(media_movie).resolve(cx).into_owned(),
        MediaKind::Tv => t!(media_series).resolve(cx).into_owned(),
    };

    Ok(view! {
        <a href=(detail_href) class="group flex flex-col focus:outline-none">
            <div
                class="relative aspect-[2/3] w-full overflow-hidden rounded-lg bg-zinc-900 ring-1 ring-white/[0.08] transition duration-200 group-hover:ring-white/25"
            >
                if let Some(url) = poster {
                    <img
                        src=(url)
                        alt=(&item.title)
                        loading="lazy"
                        class="h-full w-full object-cover transition duration-300 ease-out group-hover:scale-[1.03]"
                    >
                } else {
                    <div
                        class="flex h-full w-full flex-col items-center justify-center gap-2 text-zinc-600"
                    >
                        <span class="block h-5 w-5">icon(data: lucide::FILM)</span>
                        <span class="text-xs">(t!(media_no_poster))</span>
                    </div>
                }

                if let Some(st) = local_status {
                    <div
                        class="absolute right-2 top-2 rounded-full bg-zinc-950/80 shadow-sm shadow-black/60"
                    >
                        status_badge(status: st)
                    </div>
                }
            </div>

            <div class="mt-2 space-y-0.5">
                <h3
                    class="line-clamp-1 text-[13px] font-medium text-zinc-100 transition group-hover:text-white"
                >
                    (&item.title)
                </h3>
                <div
                    class="flex items-center gap-1.5 font-mono text-[11px] tabular-nums text-zinc-500"
                >
                    if let Some(y) = item.year {
                        <span>(y)</span>
                    } else {
                        <span>"—"</span>
                    }
                    <span>"·"</span>
                    <span class="font-sans">(kind_label)</span>
                    if item.vote_average > 0.0 {
                        <span>"·"</span>
                        <span class="text-zinc-400">
                            (format!("★ {:.1}", item.vote_average))
                        </span>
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
    let sign_out_title = t!(action_sign_out).resolve(cx).into_owned();
    let search_placeholder = t!(search_placeholder).resolve(cx).into_owned();

    let sidebar_link = move |key: &str| {
        class!(
            "flex items-center justify-between gap-2.5 rounded-lg px-2.5 py-2 text-sm transition",
            "bg-zinc-900 font-medium text-zinc-50 ring-1 ring-white/[0.06]" if active
                == key else "text-zinc-400 hover:bg-zinc-900/60 hover:text-zinc-100",
        )
    };

    let mobile_link = move |key: &str| {
        class!(
            "inline-flex shrink-0 items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition",
            "bg-zinc-800 text-zinc-50" if active == key else "text-zinc-400 hover:bg-zinc-900 hover:text-zinc-100",
        )
    };

    let aria_current = move |key: &str| if active == key { "page" } else { "false" };

    Ok(view! {
        <div class="flex min-h-screen bg-zinc-950 text-zinc-200">
            <aside
                class="sticky top-0 hidden h-screen w-56 shrink-0 flex-col border-r border-zinc-800/80 bg-zinc-950 md:flex lg:w-60"
            >
                <div
                    class="flex h-14 items-center justify-between border-b border-zinc-800/80 px-4"
                >
                    <a
                        href=(href!(crate::app::discover))
                        class="group flex items-center gap-2.5"
                    >
                        <img
                            src="/favicon.ico"
                            alt="Mediarr"
                            class="h-7 w-7 rounded-md transition group-hover:brightness-110"
                        >
                        <span
                            class="text-[15px] font-semibold tracking-tight text-zinc-50"
                        >
                            "Mediarr"
                        </span>
                    </a>
                </div>

                <nav class="flex-1 space-y-6 overflow-y-auto px-3 py-4">
                    <div class="space-y-0.5">
                        <a
                            href=(href!(crate::app::discover))
                            class=(sidebar_link("discover"))
                        >
                            <span class="flex items-center gap-2.5">
                                <span class="block h-4 w-4 shrink-0">
                                    icon(data: lucide::COMPASS)
                                </span>
                                <span>(t!(nav_discover))</span>
                            </span>
                        </a>
                        <a
                            href=(href!(crate::app::movie::page))
                            class=(sidebar_link("movies"))
                        >
                            <span class="flex items-center gap-2.5">
                                <span class="block h-4 w-4 shrink-0">
                                    icon(data: lucide::FILM)
                                </span>
                                <span>(t!(nav_movies))</span>
                            </span>
                        </a>
                        <a
                            href=(href!(crate::app::tv::page))
                            class=(sidebar_link("tv"))
                        >
                            <span class="flex items-center gap-2.5">
                                <span class="block h-4 w-4 shrink-0">
                                    icon(data: lucide::TV)
                                </span>
                                <span>(t!(nav_tv))</span>
                            </span>
                        </a>
                        <a
                            href=(href!(crate::app::library::page))
                            class=(sidebar_link("library"))
                        >
                            <span class="flex items-center gap-2.5">
                                <span class="block h-4 w-4 shrink-0">
                                    icon(data: lucide::LIBRARY)
                                </span>
                                <span>(t!(nav_library))</span>
                            </span>
                        </a>
                        <a
                            href=(href!(crate::app::requests::page))
                            class=(sidebar_link("requests"))
                        >
                            <span class="flex items-center gap-2.5">
                                <span class="block h-4 w-4 shrink-0">
                                    icon(data: lucide::INBOX)
                                </span>
                                <span>(t!(nav_requests))</span>
                            </span>
                            if pending_count > 0 {
                                <span
                                    class="rounded-full bg-zinc-100 px-1.5 py-0.5 font-mono text-[10px] font-semibold leading-none tabular-nums text-zinc-950"
                                >
                                    (pending_count)
                                </span>
                            }
                        </a>
                        <a
                            href=(href!(crate::app::activity::page))
                            class=(sidebar_link("activity"))
                        >
                            <span class="flex items-center gap-2.5">
                                <span class="block h-4 w-4 shrink-0">
                                    icon(data: lucide::ACTIVITY)
                                </span>
                                <span>(t!(nav_activity))</span>
                            </span>
                        </a>
                    </div>

                    if user.is_admin() {
                        <div class="space-y-1">
                            <div
                                class="px-2.5 pb-1 text-[11px] font-medium tracking-wide text-zinc-500"
                            >
                                (t!(nav_admin))
                            </div>
                            <div class="space-y-0.5">
                                <a
                                    href=(href!(crate::app::admin::users::page))
                                    class=(sidebar_link("admin-users"))
                                >
                                    <span class="flex items-center gap-2.5">
                                        <span class="block h-4 w-4 shrink-0">
                                            icon(data: lucide::USERS)
                                        </span>
                                        <span>(t!(nav_users))</span>
                                    </span>
                                </a>
                                <a
                                    href=(href!(crate::app::admin::status::page))
                                    class=(sidebar_link("admin-status"))
                                >
                                    <span class="flex items-center gap-2.5">
                                        <span class="block h-4 w-4 shrink-0">
                                            icon(data: lucide::SERVER)
                                        </span>
                                        <span>(t!(nav_system))</span>
                                    </span>
                                </a>
                            </div>
                        </div>
                    }
                </nav>

                <div class="space-y-2 border-t border-zinc-800/80 p-3">
                    <div class="flex items-center justify-between px-2">
                        <span class="text-[11px] font-medium text-zinc-500">
                            (t!(ui_language_label))
                        </span>
                        locale_switcher()
                    </div>

                    <div
                        class="flex items-center justify-between gap-2 rounded-lg px-2 py-1.5"
                    >
                        <div class="flex min-w-0 items-center gap-2.5">
                            <span
                                class="flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-zinc-800 text-xs font-medium text-zinc-200 ring-1 ring-white/[0.08]"
                            >
                                (&user_initial)
                            </span>
                            <div class="min-w-0">
                                <div class="truncate text-xs font-medium text-zinc-100">
                                    (&user.username)
                                </div>
                                <div class="text-[11px] text-zinc-500">
                                    if user.is_admin() {
                                        (t!(role_admin))
                                    } else {
                                        (t!(role_member))
                                    }
                                </div>
                            </div>
                        </div>
                        <form method="POST" action=(href!(crate::app::logout::logout))>
                            <button
                                type="submit"
                                title=(&sign_out_title)
                                class="flex h-7 w-7 items-center justify-center rounded-md text-zinc-500 transition hover:bg-zinc-800 hover:text-zinc-100"
                            >
                                <span class="block h-3.5 w-3.5">
                                    icon(data: lucide::LOG_OUT)
                                </span>
                            </button>
                        </form>
                    </div>
                </div>
            </aside>

            <div class="flex min-w-0 flex-1 flex-col">
                <header
                    class="sticky top-0 z-30 border-b border-zinc-800/80 bg-zinc-950/85 backdrop-blur-md"
                >
                    <div
                        class="mx-auto flex w-full max-w-[1320px] flex-wrap items-center justify-between gap-x-3 gap-y-2.5 px-4 py-2.5 sm:px-6 md:h-14 md:flex-nowrap md:py-0 lg:px-8"
                    >
                        <a
                            href=(href!(crate::app::discover))
                            class="order-1 flex shrink-0 items-center gap-2 md:hidden"
                        >
                            <img
                                src="/favicon.ico"
                                alt="Mediarr"
                                class="h-7 w-7 rounded-md"
                            >
                            <span
                                class="text-sm font-semibold tracking-tight text-zinc-50"
                            >
                                "Mediarr"
                            </span>
                        </a>

                        <div
                            class="relative order-3 w-full basis-full md:order-none md:max-w-md md:flex-1 md:basis-auto"
                        >
                            <span
                                class="pointer-events-none absolute left-3 top-1/2 block h-4 w-4 -translate-y-1/2 text-zinc-500"
                            >
                                icon(data: lucide::SEARCH)
                            </span>
                            <input
                                id="global-search"
                                name="q"
                                type="search"
                                placeholder=(&search_placeholder)
                                :value=$(query.get())
                                @input=$(|e: Event| query.set(e.target.value))
                                class="h-9 w-full rounded-lg border border-zinc-800 bg-zinc-900/90 pl-9 pr-3 text-sm text-zinc-100 placeholder-zinc-500 outline-none transition focus:border-zinc-600 focus:bg-zinc-900"
                            >
                        </div>

                        <div class="order-2 flex shrink-0 items-center gap-2 md:hidden">
                            locale_switcher()
                            <form
                                method="POST"
                                action=(href!(crate::app::logout::logout))
                            >
                                <button
                                    type="submit"
                                    title=(&sign_out_title)
                                    class="flex h-8 w-8 items-center justify-center rounded-lg border border-zinc-800 bg-zinc-900 text-zinc-400 transition hover:text-zinc-100"
                                >
                                    <span class="block h-3.5 w-3.5">
                                        icon(data: lucide::LOG_OUT)
                                    </span>
                                </button>
                            </form>
                        </div>
                    </div>

                    <nav
                        id="mobile-nav"
                        class="flex items-center gap-1.5 overflow-x-auto scroll-smooth scroll-px-4 whitespace-nowrap border-t border-zinc-800/60 px-4 py-2 md:hidden"
                    >
                        <a
                            href=(href!(crate::app::discover))
                            aria-current=(aria_current("discover"))
                            class=(mobile_link("discover"))
                        >
                            (t!(nav_discover))
                        </a>
                        <a
                            href=(href!(crate::app::movie::page))
                            aria-current=(aria_current("movies"))
                            class=(mobile_link("movies"))
                        >
                            (t!(nav_movies))
                        </a>
                        <a
                            href=(href!(crate::app::tv::page))
                            aria-current=(aria_current("tv"))
                            class=(mobile_link("tv"))
                        >
                            (t!(nav_tv))
                        </a>
                        <a
                            href=(href!(crate::app::library::page))
                            aria-current=(aria_current("library"))
                            class=(mobile_link("library"))
                        >
                            (t!(nav_library))
                        </a>
                        <a
                            href=(href!(crate::app::requests::page))
                            aria-current=(aria_current("requests"))
                            class=(mobile_link("requests"))
                        >
                            (t!(nav_requests))
                            if pending_count > 0 {
                                <span
                                    class="rounded-full bg-zinc-100 px-1.5 font-mono text-[10px] font-semibold text-zinc-950"
                                >
                                    (pending_count)
                                </span>
                            }
                        </a>
                        <a
                            href=(href!(crate::app::activity::page))
                            aria-current=(aria_current("activity"))
                            class=(mobile_link("activity"))
                        >
                            (t!(nav_activity))
                        </a>
                        if user.is_admin() {
                            <a
                                href=(href!(crate::app::admin::users::page))
                                aria-current=(aria_current("admin-users"))
                                class=(mobile_link("admin-users"))
                            >
                                (t!(nav_users))
                            </a>
                            <a
                                href=(href!(crate::app::admin::status::page))
                                aria-current=(aria_current("admin-status"))
                                class=(mobile_link("admin-status"))
                            >
                                (t!(nav_system))
                            </a>
                        }
                    </nav>
                    <script>
                        "(function(){var n=document.getElementById(`mobile-nav`);if(n){if(n.offsetParent){var a=n.querySelector(`[aria-current=page]`);if(a){if(a.scrollIntoView){a.scrollIntoView({inline:`center`,block:`nearest`});}}}}})();"
                    </script>
                </header>

                <main
                    class="mx-auto w-full max-w-[1320px] flex-1 px-4 py-6 sm:px-6 lg:px-8 lg:py-8"
                >
                    crate::app::global_search_results(
                        query: $(query.get()),
                        query_signal: query.clone()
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
        <div class=(class!("rounded-lg border px-4 py-3 text-sm", tone))>(message)</div>
    })
}
