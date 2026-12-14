use topcoat::context::Cx;
use topcoat::cookie::{Cookie, Cookies, SameSite, cookies};
use topcoat::l10n::{Locale, accept_language, locale, negotiate};
use topcoat::router::{Body, Layer, LayerFuture, Next, Path};

use crate::services::auth::current_user;

topcoat::l10n::fluent::messages!(pub(crate) "l10n/{locale}.ftl");

pub const LOCALE_COOKIE_NAME: &str = "mediarr_lang";

#[derive(Debug, Clone, Copy)]
pub struct UiLocaleOption {
    pub code: &'static str,
    pub short_label: &'static str,
    pub native_name: &'static str,
}

/// Supported UI languages. Adding a new language only requires adding `l10n/<code>.ftl`
/// and an entry here for its native switcher label.
pub const SUPPORTED_UI_LOCALES: &[UiLocaleOption] = &[
    UiLocaleOption {
        code: "en",
        short_label: "EN",
        native_name: "English",
    },
    UiLocaleOption {
        code: "es",
        short_label: "ES",
        native_name: "Español",
    },
];

pub fn parse_supported_locale(raw: &str) -> Option<Locale> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed: Locale = trimmed.parse().ok()?;
    negotiate([&parsed], t::locales()).cloned()
}

/// Resolves the active request locale using:
/// 1. Explicit `mediarr_lang` cookie (works on both public and authenticated pages)
/// 2. Signed-in user's persisted `ui_locale` preference in SQLite
/// 3. Browser `Accept-Language` header negotiated against available Fluent bundles
/// 4. English (`en`) fallback
pub async fn resolve_request_locale(cx: &Cx) -> Locale {
    if let Some(cookie) = cookies(cx).get(LOCALE_COOKIE_NAME)
        && let Some(matched) = parse_supported_locale(cookie.value())
    {
        return matched;
    }

    if let Ok(Some(user)) = current_user(cx).await.map(|u| u.as_ref())
        && let Some(ref saved) = user.ui_locale
        && let Some(matched) = parse_supported_locale(saved)
    {
        return matched;
    }

    negotiate(accept_language(cx), t::locales())
        .cloned()
        .unwrap_or(locale!("en"))
}

pub fn write_locale_cookie(cx: &Cx, code: &str, secure: bool) {
    let cookie = Cookie::build((LOCALE_COOKIE_NAME, code.to_string()))
        .path("/")
        .http_only(false)
        .same_site(SameSite::Lax)
        .secure(secure)
        .max_age(topcoat::cookie::time::Duration::days(365))
        .build();
    cookies(cx).add(cookie);
}

pub fn active_locale_code(cx: &Cx) -> String {
    topcoat::l10n::locale(cx).id().to_string()
}

/// Strips Unicode BiDi isolation marks (`\u{2068}` / `\u{2069}`) that Fluent inserts
/// around interpolated variables so plain strings and URL query messages stay clean.
pub fn strip_isolates(raw: &str) -> String {
    raw.chars()
        .filter(|&c| c != '\u{2068}' && c != '\u{2069}')
        .collect()
}

pub fn sanitize_redirect_target(raw: Option<&str>) -> String {
    match raw.map(str::trim) {
        Some(target) if target.starts_with('/') && !target.starts_with("//") => target.to_string(),
        _ => "/".to_string(),
    }
}

/// Router layer that resolves the active request `Locale` and attaches it to `Cx`.
///
/// Register BEFORE `CookieLayer` in `RouterBuilder` (since Topcoat runs the most
/// recently registered same-path layer first), so `cookies(cx)` is already populated.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocaleLayer;

impl Layer for LocaleLayer {
    fn path(&self) -> Option<&Path> {
        Some(Path::new("/"))
    }

    fn handle<'a>(&'a self, cx: &'a Cx, body: Body, next: Next<'a>) -> LayerFuture<'a> {
        Box::pin(async move {
            let active = resolve_request_locale(cx).await;
            next.run(&cx.with(active), body).await
        })
    }
}
