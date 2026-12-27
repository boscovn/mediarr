pub mod activity;
pub mod admin;
pub mod auth;
pub mod calendar;
pub mod library;
pub mod locale;
pub mod login;
pub mod logout;
pub mod movie;
pub mod register;
pub mod requests;
pub mod tv;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use topcoat::Result;
use topcoat::asset::{AssetBundle, RouterBuilderAssetExt};
use topcoat::context::{Cx, context, try_context};
use topcoat::cookie::CookieLayer;
use topcoat::l10n::{accept_language, locale as request_locale, negotiate};
use topcoat::metadata::Metadata;
use topcoat::router::error::{
    BadRequestError, ContentTooLargeError, ForbiddenError, InternalServerError,
    MethodNotAllowedError, NotFoundError, RedirectError, SeeOther, ServiceUnavailableError,
    TooManyRequestsError, UnauthorizedError,
};
use topcoat::router::header::{HeaderName, HeaderValue};
use topcoat::router::request::{try_headers, try_original_uri};
use topcoat::router::response::Response;
use topcoat::router::{
    Body, Layer, LayerFuture, Method, Next, Path, RouteFn, Router, RouterBuilderDiscoverExt, Slot,
    StatusCode, TrustedProxies, header, href, layout, module_router, page, query_params,
};
use topcoat::runtime::{RuntimeLayer, shard};
use topcoat::session::{SessionLifetime, SessionTokenStore};
use topcoat::tailwind;
use topcoat::view::{View, class, emit, live, view};

use crate::components::{alert_box, app_shell, media_card, search_result_row, status_badge};
use crate::db::{media, users};
use crate::i18n::{LOCALE_COOKIE_NAME, LocaleLayer, parse_supported_locale, t};
use crate::integrations::tmdb::{MediaKind, MediaSummary};
use crate::services::auth::{MediarrCookieTokenStore, require_user};
use crate::services::calendar::{CalendarFeedKind, render_icalendar};
use crate::services::recommendations;
use crate::state::AppState;

const FAVICON_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect x="0.5" y="0.5" width="31" height="31" rx="7" fill="#111114" stroke="#27272a" stroke-width="1"/><path fill="#f4f4f5" fill-rule="evenodd" d="M5 8h4.5v16H5V8zm1.25 1.6v2.4h2V9.6h-2zm0 5.2v2.4h2v-2.4h-2zm0 5.2v2.4h2V20h-2z"/><path fill="#f4f4f5" fill-rule="evenodd" d="M22.5 8H27v16h-4.5V8zm1.25 1.6v2.4h2V9.6h-2zm0 5.2v2.4h2v-2.4h-2zm0 5.2v2.4h2V20h-2z"/><path fill="none" stroke="#f4f4f5" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" d="M23 9.3l-5.8 4.2"/><path fill="none" stroke="#f4f4f5" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" d="M9 9.3l9.7 6.7-5 3.6v-5.7"/><polygon points="14.6,13.5 18.6,16.1 14.6,18.7" fill="#f59e0b"/></svg>"##;

#[derive(Clone, Copy)]
struct AssetsEnabled(bool);

#[derive(Default)]
struct ResponseStatusSlot(Mutex<Option<StatusCode>>);

#[derive(Debug, Clone, Copy, Default)]
struct ResponseStatusLayer;

impl Layer for ResponseStatusLayer {
    fn path(&self) -> Option<&Path> {
        Some(Path::new("/"))
    }

    fn handle<'a>(&'a self, cx: &'a Cx, body: Body, next: Next<'a>) -> LayerFuture<'a> {
        Box::pin(async move {
            let slot = Arc::new(ResponseStatusSlot::default());
            let mut response = next.run(&cx.with(slot.clone()), body).await?;
            if let Some(status) = *slot.0.lock().unwrap_or_else(|e| e.into_inner()) {
                *response.status_mut() = status;
            }
            Ok(response)
        })
    }
}

pub fn set_response_status(cx: &Cx, status: StatusCode) {
    if let Some(slot) = try_context::<Arc<ResponseStatusSlot>>(cx) {
        *slot.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(status);
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct SecurityHeadersLayer;

impl Layer for SecurityHeadersLayer {
    fn path(&self) -> Option<&Path> {
        None
    }

    fn handle<'a>(&'a self, cx: &'a Cx, body: Body, next: Next<'a>) -> LayerFuture<'a> {
        Box::pin(async move {
            let mut response = next.run(cx, body).await?;
            let headers = response.headers_mut();
            headers
                .entry(header::X_CONTENT_TYPE_OPTIONS)
                .or_insert(HeaderValue::from_static("nosniff"));
            headers
                .entry(header::X_FRAME_OPTIONS)
                .or_insert(HeaderValue::from_static("DENY"));
            headers
                .entry(header::REFERRER_POLICY)
                .or_insert(HeaderValue::from_static("strict-origin-when-cross-origin"));
            headers
                .entry(HeaderName::from_static("permissions-policy"))
                .or_insert(HeaderValue::from_static(
                    "camera=(), microphone=(), geolocation=()",
                ));
            Ok(response)
        })
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct ErrorPageLayer;

fn wants_runtime_frame(cx: &Cx) -> bool {
    let Some(hdrs) = try_headers(cx) else {
        return false;
    };
    if hdrs.contains_key("x-topcoat-runtime") {
        return true;
    }
    hdrs.get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|a| a.contains("application/x-ndjson"))
}

fn error_page_locale(cx: &Cx) -> topcoat::l10n::Locale {
    if let Some(hdrs) = try_headers(cx)
        && let Some(cookie_hdr) = hdrs.get(header::COOKIE).and_then(|v| v.to_str().ok())
    {
        for part in cookie_hdr.split(';') {
            if let Some((k, v)) = part.trim().split_once('=')
                && k.trim() == LOCALE_COOKIE_NAME
                && let Some(matched) = parse_supported_locale(v.trim())
            {
                return matched;
            }
        }
    }
    negotiate(accept_language(cx), t::locales())
        .cloned()
        .unwrap_or(topcoat::l10n::locale!("en"))
}

fn build_styled_error_response(
    cx: &Cx,
    status: StatusCode,
    retry_after: Option<HeaderValue>,
) -> Result<Response> {
    let loc = error_page_locale(cx);
    let lang = loc.id().to_string();
    let code = status.as_u16();
    let (heading, detail) = match status {
        StatusCode::BAD_REQUEST => (
            t!(error_400_title).resolve_in(&loc).into_owned(),
            t!(error_400_body).resolve_in(&loc).into_owned(),
        ),
        StatusCode::FORBIDDEN => (
            t!(error_403_title).resolve_in(&loc).into_owned(),
            t!(error_403_body).resolve_in(&loc).into_owned(),
        ),
        StatusCode::TOO_MANY_REQUESTS => (
            t!(error_429_title).resolve_in(&loc).into_owned(),
            t!(error_429_body).resolve_in(&loc).into_owned(),
        ),
        StatusCode::INTERNAL_SERVER_ERROR => (
            t!(error_500_title).resolve_in(&loc).into_owned(),
            t!(error_500_body).resolve_in(&loc).into_owned(),
        ),
        _ => (
            t!(error_404_title).resolve_in(&loc).into_owned(),
            t!(error_404_body).resolve_in(&loc).into_owned(),
        ),
    };
    let back_label = t!(media_back_discover).resolve_in(&loc).into_owned();

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="{lang}" class="dark">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{code} — {heading} — Mediarr</title>
<link rel="icon" type="image/svg+xml" href="/favicon.ico">
<style>
  *,*::before,*::after{{box-sizing:border-box}}
  body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;padding:1.5rem;background:#0b0a09;color:#f6f1e7;font-family:ui-sans-serif,system-ui,-apple-system,sans-serif}}
  .card{{width:100%;max-width:26rem;border-radius:1rem;border:1px solid rgba(41,37,36,.95);background:#13110f;padding:2rem;text-align:center}}
  .logo{{margin:0 auto 1rem;width:2.25rem;height:2.25rem;border-radius:.5rem;background:#f59e0b;color:#0b0a09;display:flex;align-items:center;justify-content:center;font-weight:700;font-size:.95rem}}
  .code{{display:inline-block;margin-bottom:.75rem;padding:.2rem .6rem;border-radius:9999px;background:rgba(245,158,11,.12);color:#fcd34d;border:1px solid rgba(245,158,11,.3);font-family:ui-monospace,SFMono-Regular,monospace;font-size:.75rem;font-weight:600}}
  h1{{margin:0;font-size:1.35rem;font-weight:600;color:#f6f1e7;letter-spacing:-.01em}}
  p{{margin:.65rem 0 1.5rem;font-size:.875rem;line-height:1.5;color:#a8a29e}}
  a{{display:inline-flex;align-items:center;gap:.4rem;padding:.55rem 1rem;border-radius:.5rem;background:#f6f1e7;color:#0b0a09;font-size:.875rem;font-weight:600;text-decoration:none;transition:background .15s}}
  a:hover{{background:#fff}}
</style>
</head>
<body>
  <main class="card">
    <div class="logo">M</div>
    <div class="code">HTTP {code}</div>
    <h1>{heading}</h1>
    <p>{detail}</p>
    <a href="/">&larr; {back_label}</a>
  </main>
</body>
</html>"#
    );

    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8");
    if let Some(ra) = retry_after {
        builder = builder.header(header::RETRY_AFTER, ra);
    }
    Ok(builder.body(Body::from(html))?)
}

impl Layer for ErrorPageLayer {
    fn path(&self) -> Option<&Path> {
        None
    }

    fn handle<'a>(&'a self, cx: &'a Cx, body: Body, next: Next<'a>) -> LayerFuture<'a> {
        Box::pin(async move {
            let res = next.run(cx, body).await;
            if wants_runtime_frame(cx) {
                return res;
            }
            match res {
                Ok(resp) => {
                    let status = resp.status();
                    if matches!(
                        status,
                        StatusCode::BAD_REQUEST
                            | StatusCode::FORBIDDEN
                            | StatusCode::NOT_FOUND
                            | StatusCode::TOO_MANY_REQUESTS
                            | StatusCode::INTERNAL_SERVER_ERROR
                    ) {
                        let ct = resp
                            .headers()
                            .get(header::CONTENT_TYPE)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if !ct.contains("text/html") && !ct.contains("application/json") {
                            let retry_after = resp.headers().get(header::RETRY_AFTER).cloned();
                            return build_styled_error_response(cx, status, retry_after);
                        }
                    }
                    Ok(resp)
                }
                Err(err) => {
                    let err = match err.downcast_cloned::<NotFoundError>() {
                        Ok(_) => {
                            return build_styled_error_response(cx, StatusCode::NOT_FOUND, None);
                        }
                        Err(err) => err,
                    };
                    let err = match err.downcast_cloned::<BadRequestError>() {
                        Ok(_) => {
                            return build_styled_error_response(cx, StatusCode::BAD_REQUEST, None);
                        }
                        Err(err) => err,
                    };
                    let err = match err.downcast_cloned::<ForbiddenError>() {
                        Ok(_) => {
                            return build_styled_error_response(cx, StatusCode::FORBIDDEN, None);
                        }
                        Err(err) => err,
                    };
                    let err = match err.downcast_cloned::<InternalServerError>() {
                        Ok(inner) => {
                            tracing::error!(error = %inner, "Internal server error");
                            return build_styled_error_response(
                                cx,
                                StatusCode::INTERNAL_SERVER_ERROR,
                                None,
                            );
                        }
                        Err(err) => err,
                    };
                    // Let Topcoat handle framework control-flow / non-page HTTP errors natively.
                    if err.is::<RedirectError>()
                        || err.is::<SeeOther>()
                        || err.is::<MethodNotAllowedError>()
                        || err.is::<UnauthorizedError>()
                        || err.is::<ContentTooLargeError>()
                        || err.is::<ServiceUnavailableError>()
                        || err.is::<TooManyRequestsError>()
                    {
                        return Err(err);
                    }
                    tracing::error!(error = %err, "Unhandled request error");
                    build_styled_error_response(cx, StatusCode::INTERNAL_SERVER_ERROR, None)
                }
            }
        })
    }
}

pub fn build_router(state: AppState, assets: Option<AssetBundle>) -> Router {
    let secure_cookies = state.config.auth.secure_cookies;
    let session_lifetime = state.config.session_lifetime();
    let behind_unix_socket = state.config.server.unix_socket_path().is_some();
    let configured_proxies = state.config.server.trusted_proxies.clone();
    let has_assets = assets.is_some();

    let mut builder = module_router!()
        .discover()
        .route(RouteFn::new(
            Method::GET,
            "/healthz",
            |cx: &Cx, _body: Body| {
                Box::pin(async move {
                    let state: &AppState = context(cx);
                    let db_ok = sqlx::query_scalar::<_, i64>("SELECT 1")
                        .fetch_one(&state.db)
                        .await
                        .is_ok();
                    let (status, body) = if db_ok {
                        (
                            StatusCode::OK,
                            serde_json::json!({
                                "status": "ok",
                                "version": env!("CARGO_PKG_VERSION"),
                                "database": "ok",
                            })
                            .to_string(),
                        )
                    } else {
                        (
                            StatusCode::SERVICE_UNAVAILABLE,
                            serde_json::json!({
                                "status": "degraded",
                                "version": env!("CARGO_PKG_VERSION"),
                                "database": "error",
                            })
                            .to_string(),
                        )
                    };
                    Ok(Response::builder()
                        .status(status)
                        .header(header::CONTENT_TYPE, "application/json")
                        .header(header::CACHE_CONTROL, "no-store")
                        .body(Body::from(body))?)
                })
            },
        ))
        .route(RouteFn::new(
            Method::GET,
            "/calendar.ics",
            |cx: &Cx, _body: Body| {
                Box::pin(async move {
                    let state: &AppState = context(cx);
                    let query = try_original_uri(cx).and_then(|u| u.query()).unwrap_or("");
                    let mut token = String::new();
                    let mut kind_raw: Option<String> = None;
                    for pair in query.split('&') {
                        if let Some((k, v)) = pair.split_once('=') {
                            let decoded = urlencoding::decode(v)
                                .map(|c| c.into_owned())
                                .unwrap_or_else(|_| v.to_string());
                            match k {
                                "token" => token = decoded,
                                "kind" => kind_raw = Some(decoded),
                                _ => {}
                            }
                        }
                    }

                    let authed = if token.trim().is_empty() {
                        None
                    } else {
                        users::find_by_calendar_token(&state.db, &token)
                            .await
                            .ok()
                            .flatten()
                    };
                    if authed.is_none() {
                        return Ok(Response::builder()
                            .status(StatusCode::UNAUTHORIZED)
                            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                            .header(header::CACHE_CONTROL, "no-store")
                            .body(Body::from("Invalid or missing calendar feed token"))?);
                    }

                    let kind = CalendarFeedKind::from_query(kind_raw.as_deref());
                    let now = chrono::Utc::now();
                    let today = now.date_naive();
                    let from_str = (today - chrono::Duration::days(14))
                        .format("%Y-%m-%d")
                        .to_string();
                    let to_str = (today + chrono::Duration::days(90))
                        .format("%Y-%m-%d")
                        .to_string();

                    let (episodes, movies) = tokio::try_join!(
                        media::list_calendar_episodes(&state.db, &from_str, &to_str),
                        media::list_calendar_movies(&state.db, &from_str, &to_str),
                    )
                    .map_err(topcoat::Error::from_anyhow)?;

                    let ics = render_icalendar(
                        &episodes,
                        &movies,
                        kind,
                        &state.config.server.base_url,
                        now,
                    );

                    Ok(Response::builder()
                        .status(StatusCode::OK)
                        .header(header::CONTENT_TYPE, "text/calendar; charset=utf-8")
                        .header(
                            header::CONTENT_DISPOSITION,
                            "inline; filename=\"mediarr-calendar.ics\"",
                        )
                        .header(header::CACHE_CONTROL, "private, max-age=900")
                        .body(Body::from(ics))?)
                })
            },
        ))
        .route(RouteFn::new(
            Method::GET,
            "/favicon.ico",
            |_cx: &Cx, _body: Body| {
                Box::pin(async move {
                    Ok(Response::builder()
                        .status(StatusCode::OK)
                        .header(header::CONTENT_TYPE, "image/svg+xml")
                        .header(header::CACHE_CONTROL, "public, max-age=86400")
                        .body(Body::from(FAVICON_SVG))?)
                })
            },
        ))
        .with(state)
        .with(AssetsEnabled(has_assets))
        .with(SessionTokenStore::new(MediarrCookieTokenStore::new(
            secure_cookies,
        )))
        .with(SessionLifetime(session_lifetime))
        // Pathless layers apply to all responses (including error pages and /healthz).
        .layer(SecurityHeadersLayer)
        .layer(ErrorPageLayer)
        // For same-path layers (`/`), Topcoat executes the most recently registered layer first.
        // Register LocaleLayer before CookieLayer so cookies(cx) is ready when LocaleLayer runs.
        .layer(ResponseStatusLayer)
        .layer(LocaleLayer)
        .layer(CookieLayer::new())
        .layer(RuntimeLayer::new());

    if behind_unix_socket || !configured_proxies.is_empty() {
        let mut proxies = TrustedProxies::new();
        if behind_unix_socket {
            // Unix domain socket listeners have no peer IP address; trust the immediate reverse proxy.
            proxies = proxies.nearest(1);
        }
        if !configured_proxies.is_empty() {
            proxies = proxies.networks(configured_proxies.iter().map(|s| s.trim()));
        }
        builder = builder.trusted_proxies(proxies);
    }

    if let Some(bundle) = assets {
        builder = builder.assets(bundle);
    }

    builder.build()
}

#[layout(with(Metadata::new().title(t!(title_app))))]
async fn root(cx: &Cx, slot: Slot<'_>) -> Result<impl View> {
    let has_assets = context::<AssetsEnabled>(cx).0;
    let loc = request_locale(cx);
    Ok(view! {
        <!DOCTYPE html>
        <html lang=(loc.id()) dir=(loc.id().direction()) class="dark">
            <head>
                <meta charset="utf-8">
                <meta name="viewport" content="width=device-width, initial-scale=1">
                <link rel="icon" type="image/svg+xml" href="/favicon.ico">
                topcoat::metadata::tags()
                if has_assets {
                    <link rel="stylesheet" href=(tailwind::stylesheet!())>
                    topcoat::runtime::script()
                }
                topcoat::dev::script()
            </head>
            <body>(slot)</body>
        </html>
    })
}

#[query_params]
struct DiscoverQuery {
    tab: Option<String>,
}

fn format_recommendation_reason(cx: &Cx, matched_seeds: &[String]) -> Option<String> {
    match matched_seeds {
        [] => None,
        [only] => Some(
            t!(discover_because_one, title: only.as_str())
                .resolve(cx)
                .into_owned(),
        ),
        [first, second] => Some(
            t!(discover_because_two, first: first.as_str(), second: second.as_str())
                .resolve(cx)
                .into_owned(),
        ),
        [first, rest @ ..] => Some(
            t!(discover_because_many, first: first.as_str(), extra: rest.len() as i64)
                .resolve(cx)
                .into_owned(),
        ),
    }
}

#[page(with(Metadata::new().title(t!(title_discover))))]
pub async fn discover(cx: &Cx) -> Result<impl View> {
    let user = require_user(cx).await?;
    let state: &AppState = context(cx);

    let q = query_params::<DiscoverQuery>(cx).ok();
    let active_tab = match q.and_then(|q| q.tab.clone()).as_deref() {
        Some("for_you") => "for_you",
        Some("popular") => "popular",
        Some("upcoming") => "upcoming",
        Some("top_rated") => "top_rated",
        _ => "trending",
    };

    let mut movie_reasons: HashMap<i64, String> = HashMap::new();
    let mut tv_reasons: HashMap<i64, String> = HashMap::new();
    let mut for_you_empty_library = false;
    let mut for_you_movie_hint: Option<String> = None;
    let mut for_you_tv_hint: Option<String> = None;

    let (movies_list, tv_list, tmdb_error) = if !state.tmdb.is_configured() {
        (
            Vec::new(),
            Vec::new(),
            Some(t!(discover_tmdb_missing).resolve(cx).into_owned()),
        )
    } else if active_tab == "for_you" {
        let recs = recommendations::infer_collection_recommendations(
            state,
            user.id,
            recommendations::DEFAULT_RECOMMENDATION_LIMIT,
        )
        .await;
        for_you_empty_library = recs.is_empty_library();
        if recs.movie_library_count > 0 {
            for_you_movie_hint = Some(
                t!(discover_for_you_movies_hint, count: recs.movie_library_count as i64)
                    .resolve(cx)
                    .into_owned(),
            );
        }
        if recs.tv_library_count > 0 {
            for_you_tv_hint = Some(
                t!(discover_for_you_tv_hint, count: recs.tv_library_count as i64)
                    .resolve(cx)
                    .into_owned(),
            );
        }

        let mut movies = Vec::with_capacity(recs.movies.len());
        for rec in recs.movies {
            if let Some(reason) = format_recommendation_reason(cx, &rec.matched_seeds) {
                movie_reasons.insert(rec.summary.tmdb_id, reason);
            }
            movies.push(rec.summary);
        }
        let mut tv = Vec::with_capacity(recs.tv.len());
        for rec in recs.tv {
            if let Some(reason) = format_recommendation_reason(cx, &rec.matched_seeds) {
                tv_reasons.insert(rec.summary.tmdb_id, reason);
            }
            tv.push(rec.summary);
        }
        (movies, tv, recs.error)
    } else {
        let fetched = match active_tab {
            "popular" => tokio::try_join!(state.tmdb.popular_movies(), state.tmdb.popular_tv()),
            "upcoming" => {
                tokio::try_join!(state.tmdb.upcoming_movies(), state.tmdb.on_the_air_tv())
            }
            "top_rated" => {
                tokio::try_join!(state.tmdb.top_rated_movies(), state.tmdb.top_rated_tv())
            }
            _ => tokio::try_join!(state.tmdb.trending_movies(), state.tmdb.trending_tv()),
        };
        match fetched {
            Ok((m, t)) => (m, t, None),
            Err(err) => (Vec::new(), Vec::new(), Some(err.to_string())),
        }
    };

    let movie_heading = match active_tab {
        "for_you" => t!(discover_for_you_movies).resolve(cx).into_owned(),
        "popular" => t!(discover_popular_movies).resolve(cx).into_owned(),
        "upcoming" => t!(discover_upcoming_movies).resolve(cx).into_owned(),
        "top_rated" => t!(discover_top_rated_movies).resolve(cx).into_owned(),
        _ => t!(discover_trending_movies).resolve(cx).into_owned(),
    };
    let tv_heading = match active_tab {
        "for_you" => t!(discover_for_you_tv).resolve(cx).into_owned(),
        "popular" => t!(discover_popular_tv).resolve(cx).into_owned(),
        "upcoming" => t!(discover_on_the_air_tv).resolve(cx).into_owned(),
        "top_rated" => t!(discover_top_rated_tv).resolve(cx).into_owned(),
        _ => t!(discover_trending_tv).resolve(cx).into_owned(),
    };
    let discover_tabs = [
        (
            "trending",
            t!(discover_tab_trending).resolve(cx).into_owned(),
        ),
        ("for_you", t!(discover_tab_for_you).resolve(cx).into_owned()),
        ("popular", t!(discover_tab_popular).resolve(cx).into_owned()),
        (
            "upcoming",
            t!(discover_tab_upcoming).resolve(cx).into_owned(),
        ),
        (
            "top_rated",
            t!(discover_tab_top_rated).resolve(cx).into_owned(),
        ),
    ];

    let max_cards = if active_tab == "for_you" {
        recommendations::DEFAULT_RECOMMENDATION_LIMIT
    } else {
        12
    };

    let movie_ids: Vec<i64> = movies_list.iter().map(|m| m.tmdb_id).collect();
    let tv_ids: Vec<i64> = tv_list.iter().map(|t| t.tmdb_id).collect();
    let movie_statuses = media::movie_statuses_by_tmdb(&state.db, &movie_ids)
        .await
        .unwrap_or_default();
    let tv_statuses = media::tv_statuses_by_tmdb(&state.db, &tv_ids)
        .await
        .unwrap_or_default();

    let hero = movies_list
        .iter()
        .find(|m| m.backdrop_path.is_some())
        .or_else(|| tv_list.iter().find(|t| t.backdrop_path.is_some()))
        .or_else(|| movies_list.first())
        .or_else(|| tv_list.first())
        .cloned();
    let hero_backdrop = hero
        .as_ref()
        .and_then(|h| state.tmdb.backdrop_url(h.backdrop_path.as_deref()));
    let hero_href = hero.as_ref().map(|h| match h.kind {
        MediaKind::Movie => href!(
            crate::app::movie::tmdb_id::page,
            crate::app::movie::tmdb_id::tmdb_id: h.tmdb_id,
        )
        .resolve(cx),
        MediaKind::Tv => href!(
            crate::app::tv::tmdb_id::page,
            crate::app::tv::tmdb_id::tmdb_id: h.tmdb_id,
        )
        .resolve(cx),
    });
    let hero_status = hero.as_ref().and_then(|h| match h.kind {
        MediaKind::Movie => movie_statuses.get(&h.tmdb_id).cloned(),
        MediaKind::Tv => tv_statuses.get(&h.tmdb_id).cloned(),
    });
    let hero_reason = hero.as_ref().and_then(|h| match h.kind {
        MediaKind::Movie => movie_reasons.get(&h.tmdb_id).cloned(),
        MediaKind::Tv => tv_reasons.get(&h.tmdb_id).cloned(),
    });
    let trending_href = href!(discover).resolve(cx);

    Ok(view! {
        app_shell(
            user: &user,
            active: "discover",
            <div class="space-y-8">
                <div
                    class="inline-flex flex-wrap gap-1 rounded-lg border border-zinc-800/80 bg-zinc-900/50 p-1"
                >
                    for (key, label) in discover_tabs {
                        let tab_href = if key == "trending" {
                            trending_href.clone()
                        } else {
                            format!("{trending_href}?tab={key}")
                        };
                        <a
                            href=(tab_href)
                            class=(class!(
                                "rounded-md px-3 py-1.5 text-xs font-medium transition",
                                "bg-zinc-800 text-zinc-50" if active_tab == key else "text-zinc-400 hover:text-zinc-100",
                            ))
                        >
                            (label)
                        </a>
                    }
                </div>

                if let Some(ref feat) = hero {
                    <section
                        class="relative overflow-hidden rounded-2xl border border-white/[0.08] bg-zinc-900"
                    >
                        if let Some(ref bg) = hero_backdrop {
                            <img
                                src=(bg)
                                alt=""
                                class="absolute inset-0 h-full w-full object-cover object-center opacity-55"
                            >
                        }
                        <div
                            class="absolute inset-0 bg-gradient-to-r from-zinc-950 via-zinc-950/80 to-zinc-950/20"
                        ></div>
                        <div
                            class="absolute inset-0 bg-gradient-to-t from-zinc-950 via-zinc-950/25 to-transparent"
                        ></div>

                        <div
                            class="relative flex min-h-[240px] flex-col justify-end p-6 sm:min-h-[270px] sm:p-8"
                        >
                            <div class="max-w-xl space-y-3">
                                <div
                                    class="flex flex-wrap items-center gap-2 text-xs text-zinc-300"
                                >
                                    <span
                                        class=(class!(
                                            "rounded-md px-2 py-0.5 text-[11px] font-medium backdrop-blur-sm",
                                            "bg-amber-400/15 text-amber-300 ring-1 ring-amber-400/30" if active_tab
                                                == "for_you" else "bg-white/10 text-zinc-100",
                                        ))
                                    >
                                        if active_tab == "for_you" {
                                            (t!(discover_for_you_featured))
                                        } else {
                                            (t!(discover_featured))
                                        }
                                    </span>
                                    if let Some(ref reason) = hero_reason {
                                        <span class="text-xs text-amber-200/90">(reason)</span>
                                    }
                                    if let Some(y) = feat.year {
                                        <span class="font-mono tabular-nums">(y)</span>
                                    }
                                    if feat.vote_average > 0.0 {
                                        <span class="text-zinc-500">"·"</span>
                                        <span class="font-mono tabular-nums text-zinc-200">
                                            (format!("★ {:.1}", feat.vote_average))
                                        </span>
                                    }
                                    if let Some(ref st) = hero_status {
                                        status_badge(status: st)
                                    }
                                </div>

                                <h1
                                    class="text-2xl font-semibold tracking-tight text-white sm:text-3xl"
                                >
                                    (&feat.title)
                                </h1>

                                if !feat.overview.is_empty() {
                                    <p
                                        class="line-clamp-2 text-sm leading-relaxed text-zinc-300"
                                    >
                                        (&feat.overview)
                                    </p>
                                }

                                if let Some(ref link) = hero_href {
                                    <div class="pt-1">
                                        <a
                                            href=(link)
                                            class="inline-flex items-center gap-1.5 rounded-lg bg-zinc-100 px-4 py-2 text-sm font-medium text-zinc-950 transition hover:bg-white"
                                        >
                                            <span>(t!(discover_view_details))</span>
                                            <span>"→"</span>
                                        </a>
                                    </div>
                                }
                            </div>
                        </div>
                    </section>
                }

                if let Some(err) = tmdb_error {
                    alert_box(kind: "warning", message: &err)
                }

                if active_tab == "for_you"
                    && state.tmdb.is_configured()
                    && movies_list.is_empty()
                    && tv_list.is_empty() {
                    <section
                        class="rounded-2xl border border-zinc-800/80 bg-zinc-900/40 px-6 py-10 text-center"
                    >
                        <div class="mx-auto max-w-md space-y-3">
                            <h2
                                class="text-base font-semibold tracking-tight text-zinc-100"
                            >
                                if for_you_empty_library {
                                    (t!(discover_for_you_empty_title))
                                } else {
                                    (t!(discover_tab_for_you))
                                }
                            </h2>
                            <p class="text-sm leading-relaxed text-zinc-400">
                                if for_you_empty_library {
                                    (t!(discover_for_you_empty_body))
                                } else {
                                    (t!(discover_for_you_none))
                                }
                            </p>
                            <div class="pt-1">
                                <a
                                    href=(&trending_href)
                                    class="inline-flex items-center gap-1.5 rounded-lg bg-zinc-100 px-4 py-2 text-xs font-medium text-zinc-950 transition hover:bg-white"
                                >
                                    <span>(t!(discover_for_you_browse_trending))</span>
                                    <span>"→"</span>
                                </a>
                            </div>
                        </div>
                    </section>
                }

                if !movies_list.is_empty() {
                    <section class="space-y-4">
                        <div class="flex flex-wrap items-center justify-between gap-2">
                            <h2
                                class="text-base font-semibold tracking-tight text-zinc-100"
                            >
                                (&movie_heading)
                            </h2>
                            if active_tab == "trending" {
                                <span class="font-mono text-xs tabular-nums text-zinc-500">
                                    (t!(discover_this_week))
                                </span>
                            } else if let Some(ref hint) = for_you_movie_hint {
                                <span class="text-xs text-zinc-400">(hint)</span>
                            }
                        </div>
                        <div
                            class="grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6"
                        >
                            for item in movies_list.iter().take(max_cards) {
                                <div class="flex flex-col">
                                    media_card(
                                        item: item,
                                        local_status: movie_statuses
                                            .get(&item.tmdb_id)
                                            .map(String::as_str)
                                    )
                                    if let Some(reason) = movie_reasons.get(&item.tmdb_id) {
                                        <p
                                            title=(reason)
                                            class="mt-1 line-clamp-1 text-[11px] text-amber-300/80"
                                        >
                                            (reason)
                                        </p>
                                    }
                                </div>
                            }
                        </div>
                    </section>
                }

                if !tv_list.is_empty() {
                    <section class="space-y-4">
                        <div class="flex flex-wrap items-center justify-between gap-2">
                            <h2
                                class="text-base font-semibold tracking-tight text-zinc-100"
                            >
                                (&tv_heading)
                            </h2>
                            if active_tab == "trending" {
                                <span class="font-mono text-xs tabular-nums text-zinc-500">
                                    (t!(discover_this_week))
                                </span>
                            } else if let Some(ref hint) = for_you_tv_hint {
                                <span class="text-xs text-zinc-400">(hint)</span>
                            }
                        </div>
                        <div
                            class="grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6"
                        >
                            for item in tv_list.iter().take(max_cards) {
                                <div class="flex flex-col">
                                    media_card(
                                        item: item,
                                        local_status: tv_statuses
                                            .get(&item.tmdb_id)
                                            .map(String::as_str)
                                    )
                                    if let Some(reason) = tv_reasons.get(&item.tmdb_id) {
                                        <p
                                            title=(reason)
                                            class="mt-1 line-clamp-1 text-[11px] text-amber-300/80"
                                        >
                                            (reason)
                                        </p>
                                    }
                                </div>
                            }
                        </div>
                    </section>
                }
            </div>
        )
    })
}

#[shard]
pub async fn global_search_results(cx: &Cx, query: String) -> Result<impl View> {
    let _user = require_user(cx).await?;
    let trimmed = query.trim().to_string();

    Ok(view! {
        if trimmed.len() < 2 {
            <div
                class="flex flex-col items-center justify-center gap-2 px-4 py-10 text-center"
            >
                <p class="text-sm text-zinc-400">(t!(search_prompt_hint))</p>
            </div>
        } else {
            (live! {
                emit! {
                    <div
                        class="flex items-center justify-center gap-3 px-4 py-10 text-sm text-zinc-400"
                        role="status"
                        aria-live="polite"
                    >
                        <span
                            class="inline-block h-4 w-4 animate-spin rounded-full border-2 border-zinc-700 border-t-zinc-100"
                        ></span>
                        <span>(t!(search_searching))</span>
                    </div>
                }?;

                let state: &AppState = context(cx);
                let results: std::result::Result<Vec<MediaSummary>, String> = if !state.tmdb.is_configured(

                ) {
                    Err(t!(search_tmdb_missing).resolve(cx).into_owned())
                } else {
                    state.tmdb.search_multi(&trimmed).await.map_err(|e| e.to_string())
                };

                let (items, error_msg, movie_statuses, tv_statuses) = match results {
                    Ok(items) => {
                        let m_ids: Vec<i64> = items
                            .iter()
                            .filter(|i| i.kind == MediaKind::Movie)
                            .map(|i| i.tmdb_id)
                            .collect();
                        let t_ids: Vec<i64> = items
                            .iter()
                            .filter(|i| i.kind == MediaKind::Tv)
                            .map(|i| i.tmdb_id)
                            .collect();
                        let ms = media::movie_statuses_by_tmdb(&state.db, &m_ids).await.unwrap_or_default(

                        );
                        let ts = media::tv_statuses_by_tmdb(&state.db, &t_ids).await.unwrap_or_default(

                        );
                        (items, None, ms, ts)
                    }
                    Err(e) => (Vec::new(), Some(e), HashMap::new(), HashMap::new()),
                };

                let results_heading = t!(search_results_for, query: trimmed.as_str())
                    .resolve(cx)
                    .into_owned();

                emit! {
                    <div class="space-y-3">
                        <div class="flex items-center justify-between gap-2 px-1">
                            <h2 class="truncate text-xs font-medium text-zinc-400">
                                (&results_heading)
                            </h2>
                            <span
                                class="shrink-0 font-mono text-[11px] tabular-nums text-zinc-500"
                            >
                                (items.len())
                            </span>
                        </div>

                        if let Some(err) = error_msg {
                            alert_box(kind: "error", message: &err)
                        } else if items.is_empty() {
                            <p class="px-2 py-8 text-center text-sm text-zinc-400">
                                (t!(search_no_results))
                            </p>
                        } else {
                            <div class="space-y-1">
                                for item in items.iter().take(18) {
                                    search_result_row(
                                        item: item,
                                        local_status: match item.kind {
                                            MediaKind::Movie => movie_statuses
                                                .get(&item.tmdb_id)
                                                .map(String::as_str),
                                            MediaKind::Tv => tv_statuses
                                                .get(&item.tmdb_id)
                                                .map(String::as_str),
                                        }
                                    )
                                }
                            </div>
                        }
                    </div>
                }
            })
        }
    })
}
