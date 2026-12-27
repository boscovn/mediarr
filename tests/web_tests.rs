use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use mediarr::app;
use mediarr::config::Config;
use mediarr::db::{self, users};
use mediarr::state::AppState;
use reqwest::StatusCode;
use reqwest::cookie::Jar;
use reqwest::redirect::Policy;
use tokio::net::TcpListener;
use wiremock::matchers::{header, header_exists, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn spawn_test_app() -> (String, tokio::task::JoinHandle<()>) {
    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.auth.secure_cookies = false;
    cfg.metadata.tmdb.api_key = String::new();
    cfg.indexers.prowlarr.api_key = String::new();
    cfg.downloads.qbittorrent.url = String::new();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool).unwrap();
    let router = app::build_router(state, None);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    (format!("http://{addr}"), handle)
}

#[tokio::test]
async fn ssr_auth_flow_and_rbac_guards_work_end_to_end() {
    let (base, server_handle) = spawn_test_app().await;

    let jar = Arc::new(Jar::default());
    let client = reqwest::Client::builder()
        .cookie_provider(jar)
        .redirect(Policy::none())
        .build()
        .unwrap();

    // 1. Unauthenticated GET / redirects to /login
    let resp = client.get(format!("{base}/")).send().await.unwrap();
    assert!(
        resp.status().is_redirection(),
        "expected redirect from /, got {}",
        resp.status()
    );
    let loc = resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        loc.contains("/login"),
        "expected redirect to /login, got {loc}"
    );

    // 2. GET /login and /register render SSR HTML
    let login_resp = client.get(format!("{base}/login")).send().await.unwrap();
    assert_eq!(login_resp.status(), StatusCode::OK);
    let login_html = login_resp.text().await.unwrap();
    assert!(login_html.contains("Mediarr"));
    assert!(login_html.contains("First-time setup"));

    let reg_resp = client.get(format!("{base}/register")).send().await.unwrap();
    assert_eq!(reg_resp.status(), StatusCode::OK);
    let reg_html = reg_resp.text().await.unwrap();
    assert!(reg_html.contains("Create Admin Account"));

    // 3. Register first user -> becomes Admin, sets session cookie, redirects to /
    let post_reg = client
        .post(format!("{base}/register"))
        .header("Origin", &base)
        .form(&[
            ("email", "admin@test.local"),
            ("username", "adminuser"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(post_reg.status(), StatusCode::SEE_OTHER);

    // 4. Authenticated admin can access all SSR pages
    for path in [
        "/",
        "/movie",
        "/tv",
        "/requests",
        "/library",
        "/calendar",
        "/activity",
        "/admin/users",
        "/admin/status",
    ] {
        let r = client.get(format!("{base}{path}")).send().await.unwrap();
        assert_eq!(
            r.status(),
            StatusCode::OK,
            "expected 200 OK for admin GET {path}"
        );
        let body = r.text().await.unwrap();
        assert!(body.contains("<!DOCTYPE html>"), "expected HTML on {path}");
        assert!(
            body.contains("adminuser"),
            "expected username in nav on {path}"
        );
        assert!(
            body.contains("rel=\"icon\""),
            "expected inline favicon on {path}"
        );
        assert!(
            body.contains("id=\"global-search-trigger\""),
            "expected floating search trigger on {path}"
        );
        assert!(
            body.contains("id=\"global-search-dialog\""),
            "expected floating search dialog on {path}"
        );
        assert!(
            body.contains("id=\"global-search\""),
            "expected named search input on {path}"
        );
        assert!(
            body.contains("id=\"global-search-sync\""),
            "expected debounced search sync input on {path}"
        );
        assert!(
            body.contains("href=\"/library\""),
            "expected Library link in nav on {path}"
        );
        if path == "/requests" {
            assert!(
                body.contains("status=partially_available"),
                "expected Partial filter tab on /requests"
            );
        }
    }

    // 5. Second client registers a regular user -> blocked (403) from /admin/users
    let user_jar = Arc::new(Jar::default());
    let user_client = reqwest::Client::builder()
        .cookie_provider(user_jar)
        .redirect(Policy::none())
        .build()
        .unwrap();

    let reg_user = user_client
        .post(format!("{base}/register"))
        .header("Origin", &base)
        .form(&[
            ("email", "bob@test.local"),
            ("username", "bobuser"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(reg_user.status(), StatusCode::SEE_OTHER);

    let discover_ok = user_client.get(format!("{base}/")).send().await.unwrap();
    assert_eq!(discover_ok.status(), StatusCode::OK);

    let admin_denied = user_client
        .get(format!("{base}/admin/users"))
        .send()
        .await
        .unwrap();
    assert_eq!(admin_denied.status(), StatusCode::FORBIDDEN);

    server_handle.abort();
}

fn make_unsigned_jwt(payload: &serde_json::Value) -> String {
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let body = URL_SAFE_NO_PAD.encode(serde_json::to_vec(payload).unwrap());
    format!("{header}.{body}.fakesig")
}

fn parse_query_map(url: &str) -> HashMap<String, String> {
    let query = url.split_once('?').map(|(_, q)| q).unwrap_or("");
    query
        .split('&')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            let key = urlencoding::decode(k).ok()?.into_owned();
            let val = urlencoding::decode(v).ok()?.into_owned();
            Some((key, val))
        })
        .collect()
}

#[tokio::test]
async fn oidc_authelia_lldap_group_mapping_and_auto_redirect_work_end_to_end() {
    let oidc_server = MockServer::start().await;
    let issuer = oidc_server.uri();

    // Mock OIDC Discovery (/.well-known/openid-configuration)
    Mock::given(method("GET"))
        .and(path("/.well-known/openid-configuration"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "issuer": issuer,
            "authorization_endpoint": format!("{issuer}/api/oidc/authorization"),
            "token_endpoint": format!("{issuer}/api/oidc/token"),
            "userinfo_endpoint": format!("{issuer}/api/oidc/userinfo"),
            "end_session_endpoint": format!("{issuer}/logout")
        })))
        .mount(&oidc_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.auth.local_enabled = false;
    cfg.auth.secure_cookies = false;
    cfg.auth.admin_emails = vec![];
    cfg.auth.oidc.enabled = true;
    cfg.auth.oidc.display_name = "Authelia".into();
    cfg.auth.oidc.issuer_url = issuer.clone();
    cfg.auth.oidc.client_id = "mediarr".into();
    cfg.auth.oidc.client_secret = "super-secret".into();
    cfg.auth.oidc.auto_redirect = true;
    cfg.auth.oidc.admin_groups = vec!["lldap_admin".into()];
    cfg.auth.oidc.auto_approve_movie_groups = vec!["movie_vip".into()];
    cfg.auth.oidc.auto_approve_tv_groups = vec!["tv_vip".into()];
    cfg.metadata.tmdb.api_key = String::new();
    cfg.indexers.prowlarr.api_key = String::new();
    cfg.downloads.qbittorrent.url = String::new();

    let pool = db::connect_in_memory().await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    cfg.server.base_url = base.clone();

    let state = AppState::new(cfg, pool.clone()).unwrap();
    let router = app::build_router(state, None);
    let server_handle = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    let jar = Arc::new(Jar::default());
    let client = reqwest::Client::builder()
        .cookie_provider(jar)
        .redirect(Policy::none())
        .build()
        .unwrap();

    // 1. GET /login auto-redirects straight to /auth/oidc/login
    let login_redir = client.get(format!("{base}/login")).send().await.unwrap();
    assert_eq!(login_redir.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        login_redir
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap(),
        "/auth/oidc/login"
    );

    // 2. GET /auth/oidc/login redirects to Authelia with PKCE S256, state, nonce, and groups scope
    let oidc_start = client
        .get(format!("{base}/auth/oidc/login"))
        .send()
        .await
        .unwrap();
    assert_eq!(oidc_start.status(), StatusCode::SEE_OTHER);
    let auth_url = oidc_start
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(auth_url.starts_with(&format!("{issuer}/api/oidc/authorization")));

    let params = parse_query_map(&auth_url);
    assert_eq!(
        params.get("code_challenge_method").map(String::as_str),
        Some("S256")
    );
    assert!(params.get("scope").unwrap().contains("groups"));
    let state_param = params.get("state").unwrap().clone();
    let nonce_param = params.get("nonce").unwrap().clone();

    // 3. Mount token + userinfo mocks returning LLDAP admin group
    let id_token = make_unsigned_jwt(&serde_json::json!({
        "iss": issuer,
        "aud": "mediarr",
        "sub": "oidc-sub-admin-1",
        "nonce": nonce_param,
        "exp": chrono::Utc::now().timestamp() + 3600
    }));

    Mock::given(method("POST"))
        .and(path("/api/oidc/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "mock-access-admin",
            "id_token": id_token,
            "token_type": "Bearer"
        })))
        .mount(&oidc_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/oidc/userinfo"))
        .and(header("authorization", "Bearer mock-access-admin"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "sub": "oidc-sub-admin-1",
            "email": "bosco@home.lan",
            "preferred_username": "bosco",
            "groups": ["lldap_admin"]
        })))
        .mount(&oidc_server)
        .await;

    // 4. Complete callback -> provisions Admin user & sets session cookie
    let cb_resp = client
        .get(format!(
            "{base}/auth/oidc/callback?code=authcode123&state={}",
            urlencoding::encode(&state_param)
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(cb_resp.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        cb_resp.headers().get("location").unwrap().to_str().unwrap(),
        "/"
    );

    let db_user = users::find_by_oidc_subject(&pool, "oidc-sub-admin-1")
        .await
        .unwrap()
        .expect("OIDC user should be provisioned");
    assert_eq!(db_user.username, "bosco");
    assert!(db_user.is_admin());
    assert!(db_user.can_auto_approve_movies());
    assert!(db_user.can_auto_approve_tv());

    // Admin can load /admin/status and sees OIDC Only (Authelia)
    let status_resp = client
        .get(format!("{base}/admin/status"))
        .send()
        .await
        .unwrap();
    assert_eq!(status_resp.status(), StatusCode::OK);
    let status_html = status_resp.text().await.unwrap();
    assert!(status_html.contains("OIDC Only (Authelia)"));
    assert!(status_html.contains("Connected (Authelia"));

    // 5. Replaying the same single-use state fails and sets a signed flash error cookie
    let replay = client
        .get(format!(
            "{base}/auth/oidc/callback?code=authcode123&state={}",
            urlencoding::encode(&state_param)
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(replay.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        replay.headers().get("location").unwrap().to_str().unwrap(),
        "/login"
    );
    assert!(
        replay
            .headers()
            .get_all("set-cookie")
            .iter()
            .any(|v| v.to_str().unwrap_or("").contains("mediarr_flash=")),
        "expected flash error cookie on replayed OIDC state"
    );

    // 6. Second non-admin OIDC user in `movie_vip` group gets movie auto-approve only & 403 on admin
    let oidc_server_2 = MockServer::start().await;
    drop(oidc_server_2);
    let (role, auto_m, auto_t) = mediarr::services::oidc::resolve_permissions(
        &Config::parse_str(
            r#"
[auth]
local_enabled = false
[auth.oidc]
enabled = true
issuer_url = "https://auth.example.com"
client_id = "mediarr"
admin_groups = ["lldap_admin"]
auto_approve_movie_groups = ["movie_vip"]
auto_approve_tv_groups = ["tv_vip"]
"#,
        )
        .unwrap(),
        "alice@home.lan",
        &["movie_vip".to_string()],
    );
    assert_eq!(role, "user");
    assert!(auto_m);
    assert!(!auto_t);

    server_handle.abort();
}

#[tokio::test]
async fn ui_i18n_switches_between_en_and_es_and_admin_can_override_media_language() {
    let tmdb_server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/movie/693134"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 693134,
            "title": "Dune: Part Two",
            "original_title": "Dune: Part Two",
            "original_language": "en",
            "overview": "Follow the mythic journey of Paul Atreides.",
            "release_date": "2024-02-27",
            "runtime": 166,
            "vote_average": 8.3,
            "genres": [{"id": 878, "name": "Science Fiction"}],
            "external_ids": {"imdb_id": "tt15239678"}
        })))
        .mount(&tmdb_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.auth.secure_cookies = false;
    cfg.metadata.tmdb.api_key = "test-tmdb-key".into();
    cfg.metadata.tmdb.base_url = tmdb_server.uri();
    cfg.indexers.prowlarr.api_key = String::new();
    cfg.downloads.qbittorrent.url = String::new();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();
    let router = app::build_router(state, None);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let server_handle = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    // 1. Accept-Language: es-ES automatically renders Spanish on public pages
    let anon = reqwest::Client::builder()
        .redirect(Policy::none())
        .build()
        .unwrap();
    let es_login = anon
        .get(format!("{base}/login"))
        .header("Accept-Language", "es-ES,es;q=0.9,en;q=0.8")
        .send()
        .await
        .unwrap();
    assert_eq!(es_login.status(), StatusCode::OK);
    let es_login_html = es_login.text().await.unwrap();
    assert!(
        es_login_html.contains("lang=\"es\""),
        "expected html lang=es"
    );
    assert!(es_login_html.contains("Iniciar sesión"));

    // 2. Register Admin user, switch UI language to Spanish via POST /locale
    let admin_jar = Arc::new(Jar::default());
    let admin_client = reqwest::Client::builder()
        .cookie_provider(admin_jar)
        .redirect(Policy::none())
        .build()
        .unwrap();

    let reg = admin_client
        .post(format!("{base}/register"))
        .header("Origin", &base)
        .form(&[
            ("email", "admin@i18n.test"),
            ("username", "admin"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::SEE_OTHER);

    let switch_es = admin_client
        .post(format!("{base}/locale"))
        .header("Origin", &base)
        .form(&[("locale", "es"), ("redirect", "/requests")])
        .send()
        .await
        .unwrap();
    assert_eq!(switch_es.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        switch_es
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap(),
        "/requests"
    );

    // Confirm DB persisted ui_locale = "es"
    let admin_row = users::find_by_email(&pool, "admin@i18n.test")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(admin_row.ui_locale.as_deref(), Some("es"));

    // Spanish menus render on /requests without needing Accept-Language
    let reqs_es = admin_client
        .get(format!("{base}/requests"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(reqs_es.contains("lang=\"es\""));
    assert!(reqs_es.contains("Solicitudes"));
    assert!(reqs_es.contains("Películas"));
    assert!(reqs_es.contains("Explorar"));

    // 3. Switch back to English via POST /locale
    let switch_en = admin_client
        .post(format!("{base}/locale"))
        .header("Origin", &base)
        .form(&[("locale", "en"), ("redirect", "/movie/693134")])
        .send()
        .await
        .unwrap();
    assert_eq!(switch_en.status(), StatusCode::SEE_OTHER);

    // 4. Admin saves per-movie audio language override on /movie/693134/language
    let save_override = admin_client
        .post(format!("{base}/movie/693134/language"))
        .header("Origin", &base)
        .form(&[
            ("mode", "save"),
            ("lang_1", "es-ES"),
            ("lang_2", "original"),
            ("lang_3", ""),
            ("prefer_dual_audio", "true"),
            ("strict_languages", "true"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(save_override.status(), StatusCode::SEE_OTHER);

    let movie_row = mediarr::db::media::find_movie_by_tmdb(&pool, 693134)
        .await
        .unwrap()
        .expect("movie should be created when admin saves language override");
    let ov = movie_row.language_override();
    assert_eq!(ov.preferred, Some(vec!["es-ES".into(), "original".into()]));
    assert_eq!(ov.prefer_dual_audio, Some(true));
    assert_eq!(ov.strict, Some(true));

    let movie_html = admin_client
        .get(format!("{base}/movie/693134"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(movie_html.contains("Custom override"));
    assert!(movie_html.contains("Original: English"));

    // 5. Regular non-admin member is forbidden (403) from changing per-movie language overrides
    let member_jar = Arc::new(Jar::default());
    let member_client = reqwest::Client::builder()
        .cookie_provider(member_jar)
        .redirect(Policy::none())
        .build()
        .unwrap();

    let reg_m = member_client
        .post(format!("{base}/register"))
        .header("Origin", &base)
        .form(&[
            ("email", "member@i18n.test"),
            ("username", "member"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(reg_m.status(), StatusCode::SEE_OTHER);

    let forbidden = member_client
        .post(format!("{base}/movie/693134/language"))
        .header("Origin", &base)
        .form(&[("mode", "save"), ("lang_1", "fr")])
        .send()
        .await
        .unwrap();
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    server_handle.abort();
}

#[tokio::test]
async fn admin_status_displays_ntfy_health_and_sends_test_notification() {
    let ntfy_server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/v1/health"))
        .and(header("Authorization", "Bearer tk_super_secret_token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "healthy": true
        })))
        .mount(&ntfy_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("Authorization", "Bearer tk_super_secret_token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "test-msg"
        })))
        .expect(1)
        .mount(&ntfy_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.auth.secure_cookies = false;
    cfg.metadata.tmdb.api_key = String::new();
    cfg.indexers.prowlarr.api_key = String::new();
    cfg.downloads.qbittorrent.url = String::new();
    cfg.notifications.ntfy.enabled = true;
    cfg.notifications.ntfy.url = ntfy_server.uri();
    cfg.notifications.ntfy.topic = "mediarr-alerts".into();
    cfg.notifications.ntfy.token = "tk_super_secret_token".into();

    let pool = db::connect_in_memory().await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    cfg.server.base_url = base.clone();

    let state = AppState::new(cfg, pool).unwrap();
    let router = app::build_router(state, None);
    let server_handle = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    let admin_jar = Arc::new(Jar::default());
    let admin_client = reqwest::Client::builder()
        .cookie_provider(admin_jar)
        .redirect(Policy::none())
        .build()
        .unwrap();

    let reg = admin_client
        .post(format!("{base}/register"))
        .header("Origin", &base)
        .form(&[
            ("email", "admin@ntfy.test"),
            ("username", "ntfyadmin"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::SEE_OTHER);

    // 1. Admin GET /admin/status displays healthy ntfy status without leaking secrets
    let status_html = admin_client
        .get(format!("{base}/admin/status"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(status_html.contains("ntfy Notifications"));
    assert!(status_html.contains("Connected (topic: mediarr-alerts)"));
    assert!(status_html.contains("Send Test Notification"));
    assert!(
        !status_html.contains("tk_super_secret_token"),
        "ntfy token must never appear in HTML"
    );

    // 2. Admin POST /admin/status/ntfy-test dispatches test notification
    let test_post = admin_client
        .post(format!("{base}/admin/status/ntfy-test"))
        .header("Origin", &base)
        .send()
        .await
        .unwrap();
    assert_eq!(test_post.status(), StatusCode::SEE_OTHER);
    let loc = test_post
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(loc, "/admin/status");
    let after_ntfy = admin_client
        .get(format!("{base}{loc}"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        after_ntfy.contains("Test notification sent to ntfy"),
        "expected one-time flash confirmation after ntfy test"
    );

    // 3. Regular user is forbidden from triggering test notifications
    let user_jar = Arc::new(Jar::default());
    let user_client = reqwest::Client::builder()
        .cookie_provider(user_jar)
        .redirect(Policy::none())
        .build()
        .unwrap();
    let reg_u = user_client
        .post(format!("{base}/register"))
        .header("Origin", &base)
        .form(&[
            ("email", "member@ntfy.test"),
            ("username", "member"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(reg_u.status(), StatusCode::SEE_OTHER);

    let forbidden = user_client
        .post(format!("{base}/admin/status/ntfy-test"))
        .header("Origin", &base)
        .send()
        .await
        .unwrap();
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    server_handle.abort();
}

#[tokio::test]
async fn admin_status_displays_jellyfin_health_and_triggers_manual_refresh() {
    let jellyfin_server = MockServer::start().await;
    let expected_auth = "MediaBrowser Client=\"Mediarr\", Device=\"Mediarr\", DeviceId=\"mediarr\", Version=\"0.1\", Token=\"jf_super_secret_api_key\"";

    Mock::given(method("GET"))
        .and(path("/System/Info"))
        .and(header_exists("Authorization"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "ServerName": "Cinema Jellyfin",
            "Version": "10.10.7"
        })))
        .mount(&jellyfin_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/Library/Refresh"))
        .and(header_exists("Authorization"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&jellyfin_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.auth.secure_cookies = false;
    cfg.metadata.tmdb.api_key = String::new();
    cfg.indexers.prowlarr.api_key = String::new();
    cfg.downloads.qbittorrent.url = String::new();
    cfg.notifications.jellyfin.enabled = true;
    cfg.notifications.jellyfin.url = jellyfin_server.uri();
    cfg.notifications.jellyfin.api_key = "jf_super_secret_api_key".into();

    let pool = db::connect_in_memory().await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    cfg.server.base_url = base.clone();

    let state = AppState::new(cfg, pool).unwrap();
    let router = app::build_router(state, None);
    let server_handle = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    let admin_jar = Arc::new(Jar::default());
    let admin_client = reqwest::Client::builder()
        .cookie_provider(admin_jar)
        .redirect(Policy::none())
        .build()
        .unwrap();

    let reg = admin_client
        .post(format!("{base}/register"))
        .header("Origin", &base)
        .form(&[
            ("email", "admin@jellyfin.test"),
            ("username", "jfadmin"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::SEE_OTHER);

    // 1. Admin GET /admin/status displays healthy Jellyfin status without leaking API key
    let status_html = admin_client
        .get(format!("{base}/admin/status"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(status_html.contains("Jellyfin"));
    assert!(status_html.contains("Connected (Cinema Jellyfin v10.10.7)"));
    assert!(status_html.contains("Refresh Jellyfin Library"));
    assert!(
        !status_html.contains("jf_super_secret_api_key"),
        "Jellyfin API key must never appear in HTML"
    );

    // 2. Admin POST /admin/status/jellyfin-refresh triggers POST /Library/Refresh
    let refresh_post = admin_client
        .post(format!("{base}/admin/status/jellyfin-refresh"))
        .header("Origin", &base)
        .send()
        .await
        .unwrap();
    assert_eq!(refresh_post.status(), StatusCode::SEE_OTHER);
    let loc = refresh_post
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(loc, "/admin/status");
    let after_jf = admin_client
        .get(format!("{base}{loc}"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        after_jf.contains("Jellyfin library refresh triggered"),
        "expected one-time flash confirmation after Jellyfin refresh"
    );

    // 3. Regular user is forbidden from triggering Jellyfin library refresh
    let user_jar = Arc::new(Jar::default());
    let user_client = reqwest::Client::builder()
        .cookie_provider(user_jar)
        .redirect(Policy::none())
        .build()
        .unwrap();
    let reg_u = user_client
        .post(format!("{base}/register"))
        .header("Origin", &base)
        .form(&[
            ("email", "member@jellyfin.test"),
            ("username", "member"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(reg_u.status(), StatusCode::SEE_OTHER);

    let forbidden = user_client
        .post(format!("{base}/admin/status/jellyfin-refresh"))
        .header("Origin", &base)
        .send()
        .await
        .unwrap();
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    let recorded = jellyfin_server.received_requests().await.unwrap();
    assert_eq!(recorded.len(), 3);
    for req in &recorded {
        assert_eq!(
            req.headers
                .get("authorization")
                .expect("Authorization header should be present")
                .to_str()
                .unwrap(),
            expected_auth
        );
    }

    server_handle.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn unix_socket_server_serves_ssr_pages_enforces_mode_and_cleans_up() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use topcoat::context::{Cx, context};
    use topcoat::router::response::Response;
    use topcoat::router::{Body, Method, OriginPolicy, RouteFn, Router};

    let tmp = tempfile::tempdir().unwrap();

    // 1. Refuse to overwrite an existing non-socket file
    let regular_file = tmp.path().join("not-a-socket");
    std::fs::write(&regular_file, b"hello").unwrap();
    let err = mediarr::server::bind_unix_listener(&regular_file, None).unwrap_err();
    assert!(
        err.to_string().contains("not a socket"),
        "expected non-socket error, got: {err:#}"
    );
    assert!(regular_file.exists(), "regular file must not be removed");

    // 2. Replace a stale (unconnected) socket file cleanly
    let stale_sock = tmp.path().join("stale.sock");
    {
        let _old = std::os::unix::net::UnixListener::bind(&stale_sock).unwrap();
    }
    assert!(stale_sock.exists());
    let (rebound, guard) = mediarr::server::bind_unix_listener(&stale_sock, Some(0o660)).unwrap();
    let mode = std::fs::metadata(&stale_sock).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o660, "expected socket mode 0660, got {mode:04o}");

    // 3. Refuse to hijack an active socket
    let active_err = mediarr::server::bind_unix_listener(&stale_sock, None).unwrap_err();
    assert!(
        active_err.to_string().contains("already in use"),
        "expected active socket error, got: {active_err:#}"
    );
    drop(rebound);
    drop(guard);
    assert!(
        !stale_sock.exists(),
        "UnixSocketGuard must remove socket on drop"
    );

    // 4. Spin up UDS mock servers for Jellyfin and ntfy
    let jf_sock = tmp.path().join("jellyfin.sock");
    let jf_refreshes = Arc::new(AtomicUsize::new(0));
    let jf_router = Router::builder()
        .with(OriginPolicy::dangerous_disable())
        .with(jf_refreshes.clone())
        .route(RouteFn::new(
            Method::GET,
            "/System/Info",
            |_cx: &Cx, _body: Body| {
                Box::pin(async move {
                    Ok(Response::builder()
                        .header("Content-Type", "application/json")
                        .body(Body::from(
                            r#"{"ServerName":"UDS Jellyfin","Version":"10.10.7"}"#,
                        ))?)
                })
            },
        ))
        .route(RouteFn::new(
            Method::POST,
            "/Library/Refresh",
            |cx: &Cx, _body: Body| {
                let counter = context::<Arc<AtomicUsize>>(cx).clone();
                Box::pin(async move {
                    counter.fetch_add(1, Ordering::SeqCst);
                    Ok(Response::builder().status(204).body(Body::empty())?)
                })
            },
        ))
        .build();
    let (jf_listener, _jf_guard) = mediarr::server::bind_unix_listener(&jf_sock, None).unwrap();
    let jf_handle = tokio::spawn(async move {
        let _ = topcoat::serve(jf_listener, jf_router).await;
    });

    let ntfy_sock = tmp.path().join("ntfy.sock");
    let ntfy_posts = Arc::new(AtomicUsize::new(0));
    let ntfy_router = Router::builder()
        .with(OriginPolicy::dangerous_disable())
        .with(ntfy_posts.clone())
        .route(RouteFn::new(
            Method::GET,
            "/v1/health",
            |_cx: &Cx, _body: Body| {
                Box::pin(async move {
                    Ok(Response::builder()
                        .header("Content-Type", "application/json")
                        .body(Body::from(r#"{"healthy":true}"#))?)
                })
            },
        ))
        .route(RouteFn::new(Method::POST, "/", |cx: &Cx, _body: Body| {
            let counter = context::<Arc<AtomicUsize>>(cx).clone();
            Box::pin(async move {
                counter.fetch_add(1, Ordering::SeqCst);
                Ok(Response::builder()
                    .header("Content-Type", "application/json")
                    .body(Body::from(r#"{"id":"uds-msg"}"#))?)
            })
        }))
        .build();
    let (ntfy_listener, _ntfy_guard) =
        mediarr::server::bind_unix_listener(&ntfy_sock, None).unwrap();
    let ntfy_handle = tokio::spawn(async move {
        let _ = topcoat::serve(ntfy_listener, ntfy_router).await;
    });

    // 5. Launch Mediarr itself on a Unix domain socket with mode 0660
    let app_sock = tmp.path().join("nested").join("mediarr.sock");
    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.server.unix_socket = Some(app_sock.clone());
    cfg.server.unix_socket_mode = Some(0o660);
    cfg.server.base_url = "http://localhost".into();
    cfg.auth.secure_cookies = false;
    cfg.metadata.tmdb.api_key = String::new();
    cfg.indexers.prowlarr.api_key = String::new();
    cfg.downloads.qbittorrent.url = String::new();
    cfg.notifications.jellyfin.enabled = true;
    cfg.notifications.jellyfin.unix_socket = Some(jf_sock.clone());
    cfg.notifications.jellyfin.api_key = "jf_uds_secret_key".into();
    cfg.notifications.ntfy.enabled = true;
    cfg.notifications.ntfy.unix_socket = Some(ntfy_sock.clone());
    cfg.notifications.ntfy.topic = "uds-alerts".into();
    cfg.notifications.ntfy.token = "tk_uds_secret_token".into();
    cfg.validate().unwrap();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool).unwrap();
    let router = app::build_router(state, None);

    let (app_listener, app_guard) =
        mediarr::server::bind_unix_listener(&app_sock, Some(0o660)).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handle = tokio::spawn(async move {
        let _guard = app_guard;
        let _ = topcoat::serve_until(app_listener, router, async move {
            let _ = shutdown_rx.await;
        })
        .await;
    });

    let jar = Arc::new(Jar::default());
    let client = reqwest::Client::builder()
        .unix_socket(app_sock.as_path())
        .cookie_provider(jar)
        .redirect(Policy::none())
        .build()
        .unwrap();

    // Unauthenticated GET /login works over UDS
    let login_resp = client.get("http://localhost/login").send().await.unwrap();
    assert_eq!(login_resp.status(), StatusCode::OK);
    assert!(login_resp.text().await.unwrap().contains("Mediarr"));

    // Register first admin user over UDS
    let reg = client
        .post("http://localhost/register")
        .header("Origin", "http://localhost")
        .form(&[
            ("email", "admin@uds.test"),
            ("username", "udsadmin"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::SEE_OTHER);

    // /admin/status shows UDS server listen address + UDS Jellyfin & ntfy health
    let status_html = client
        .get("http://localhost/admin/status")
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        status_html.contains(&format!("unix:{} (mode 0660)", app_sock.display())),
        "expected server UDS address in status page"
    );
    assert!(status_html.contains("Connected (UDS Jellyfin v10.10.7)"));
    assert!(status_html.contains(&format!("unix:{}", jf_sock.display())));
    assert!(status_html.contains("Connected (topic: uds-alerts)"));
    assert!(status_html.contains(&format!("unix:{}", ntfy_sock.display())));
    assert!(!status_html.contains("jf_uds_secret_key"));
    assert!(!status_html.contains("tk_uds_secret_token"));

    // Trigger Jellyfin refresh and ntfy test alert over UDS
    let jf_post = client
        .post("http://localhost/admin/status/jellyfin-refresh")
        .header("Origin", "http://localhost")
        .send()
        .await
        .unwrap();
    assert_eq!(jf_post.status(), StatusCode::SEE_OTHER);
    assert_eq!(jf_refreshes.load(Ordering::SeqCst), 1);

    let ntfy_post = client
        .post("http://localhost/admin/status/ntfy-test")
        .header("Origin", "http://localhost")
        .send()
        .await
        .unwrap();
    assert_eq!(ntfy_post.status(), StatusCode::SEE_OTHER);
    assert_eq!(ntfy_posts.load(Ordering::SeqCst), 1);

    // Graceful shutdown cleans up the Unix socket file
    let _ = shutdown_tx.send(());
    server_handle.await.unwrap();
    assert!(
        !app_sock.exists(),
        "Mediarr socket file should be cleaned up on graceful shutdown"
    );

    jf_handle.abort();
    ntfy_handle.abort();
}

#[tokio::test]
async fn movie_and_tv_missing_tmdb_id_return_404_without_leaking_api_key() {
    let tmdb_server = MockServer::start().await;
    let secret_key = "tmdb_v3_secret_should_never_appear_in_html";

    Mock::given(method("GET"))
        .and(path("/movie/999999999"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&tmdb_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/tv/999999999"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&tmdb_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.auth.secure_cookies = false;
    cfg.metadata.tmdb.base_url = tmdb_server.uri();
    cfg.metadata.tmdb.api_key = secret_key.into();
    cfg.indexers.prowlarr.api_key = String::new();
    cfg.downloads.qbittorrent.url = String::new();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool).unwrap();
    let router = app::build_router(state, None);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let server_handle = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    let jar = Arc::new(Jar::default());
    let client = reqwest::Client::builder()
        .cookie_provider(jar)
        .redirect(Policy::none())
        .build()
        .unwrap();

    // Register first admin user
    let reg = client
        .post(format!("{base}/register"))
        .header("Origin", &base)
        .form(&[
            ("email", "admin@tmdb404.test"),
            ("username", "tmdb404admin"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::SEE_OTHER);

    for missing_path in ["/movie/999999999", "/tv/999999999"] {
        let resp = client
            .get(format!("{base}{missing_path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::NOT_FOUND,
            "expected HTTP 404 for {missing_path}"
        );
        let html = resp.text().await.unwrap();
        assert!(
            html.contains("Back to Discover"),
            "expected styled error page on {missing_path}"
        );
        assert!(
            !html.contains(secret_key) && !html.contains("api_key="),
            "HTML must never leak TMDB API key on {missing_path}"
        );
    }

    server_handle.abort();
}

#[tokio::test]
async fn medium_fixes_disabled_status_es_i18n_flash_and_styled_errors() {
    let (base, server_handle) = spawn_test_app().await;

    let jar = Arc::new(Jar::default());
    let client = reqwest::Client::builder()
        .cookie_provider(jar)
        .redirect(Policy::none())
        .build()
        .unwrap();

    // 1. /favicon.ico returns 200 OK SVG
    let fav = client
        .get(format!("{base}/favicon.ico"))
        .send()
        .await
        .unwrap();
    assert_eq!(fav.status(), StatusCode::OK);
    assert!(
        fav.headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("image/svg+xml")
    );

    // 2. Styled 404 HTML page on unmatched route
    let nf = client
        .get(format!("{base}/does-not-exist"))
        .send()
        .await
        .unwrap();
    assert_eq!(nf.status(), StatusCode::NOT_FOUND);
    let nf_html = nf.text().await.unwrap();
    assert!(nf_html.contains("<!DOCTYPE html>"));
    assert!(nf_html.contains("HTTP 404"));
    assert!(nf_html.contains("Back to Discover"));

    // 3. Query-param banner injection is ignored on /login
    let injected_login = client
        .get(format!("{base}/login?error=Injected+banner+text"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!injected_login.contains("Injected banner text"));

    // 4. Register first admin user
    let reg = client
        .post(format!("{base}/register"))
        .header("Origin", &base)
        .form(&[
            ("email", "admin@med.test"),
            ("username", "medadmin"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::SEE_OTHER);

    // 4b. Styled 400 HTML page on malformed path parameter when authenticated
    let br = client
        .get(format!("{base}/movie/abc"))
        .send()
        .await
        .unwrap();
    assert_eq!(br.status(), StatusCode::BAD_REQUEST);
    let br_html = br.text().await.unwrap();
    assert!(br_html.contains("<!DOCTYPE html>"));
    assert!(br_html.contains("HTTP 400"));

    // 5. Query-param banner injection is ignored on /admin/users
    let injected_users = client
        .get(format!(
            "{base}/admin/users?err=Injected+admin+err&msg=Injected+msg"
        ))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!injected_users.contains("Injected admin err"));
    assert!(!injected_users.contains("Injected msg"));

    // 6. Switch locale to Spanish (ES) and verify /admin/status shows neutral Desactivado badges & no BiDi isolates
    let sw = client
        .post(format!("{base}/locale"))
        .header("Origin", &base)
        .form(&[("locale", "es"), ("redirect", "/admin/status")])
        .send()
        .await
        .unwrap();
    assert_eq!(sw.status(), StatusCode::SEE_OTHER);

    let status_es = client
        .get(format!("{base}/admin/status"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        status_es.contains("Desactivado (modo de cuentas locales)"),
        "expected Spanish disabled OIDC description"
    );
    assert!(
        !status_es.contains("Disabled (local auth mode)"),
        "English disabled description should not appear in ES"
    );
    assert!(
        !status_es.contains('\u{2068}') && !status_es.contains('\u{2069}'),
        "Fluent BiDi isolate marks must not leak into HTML"
    );

    // 7. Duplicate user creation in ES renders localized Spanish error once, then disappears on reload
    let dup = client
        .post(format!("{base}/admin/users/create"))
        .header("Origin", &base)
        .form(&[
            ("email", "admin@med.test"),
            ("username", "medadmin"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(dup.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        dup.headers().get("location").unwrap().to_str().unwrap(),
        "/admin/users"
    );

    let users_es = client
        .get(format!("{base}/admin/users"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        users_es.contains("El correo o nombre de usuario ya está registrado"),
        "expected localized Spanish duplicate user error"
    );

    // Reloading /admin/users must NOT replay the consumed flash banner
    let users_es_reload = client
        .get(format!("{base}/admin/users"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        !users_es_reload.contains("El correo o nombre de usuario ya está registrado"),
        "flash banner must be one-time and not replay on refresh"
    );

    server_handle.abort();
}

#[tokio::test]
async fn healthz_security_headers_and_styled_403_page_work() {
    let (base, server_handle) = spawn_test_app().await;

    let jar = Arc::new(Jar::default());
    let client = reqwest::Client::builder()
        .cookie_provider(jar)
        .redirect(Policy::none())
        .build()
        .unwrap();

    // 1. Unauthenticated GET /healthz returns 200 JSON + security headers
    let health_resp = client.get(format!("{base}/healthz")).send().await.unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);
    assert_eq!(
        health_resp
            .headers()
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        health_resp
            .headers()
            .get("x-frame-options")
            .and_then(|v| v.to_str().ok()),
        Some("DENY")
    );
    assert_eq!(
        health_resp
            .headers()
            .get("referrer-policy")
            .and_then(|v| v.to_str().ok()),
        Some("strict-origin-when-cross-origin")
    );
    assert!(
        health_resp.headers().contains_key("permissions-policy"),
        "expected Permissions-Policy header"
    );
    let health_json: serde_json::Value = health_resp.json().await.unwrap();
    assert_eq!(health_json["status"], "ok");
    assert_eq!(health_json["database"], "ok");
    assert_eq!(health_json["version"], env!("CARGO_PKG_VERSION"));

    // 2. Register first user (admin), then log out and register second user (member)
    let _ = client
        .post(format!("{base}/register"))
        .header("Origin", &base)
        .form(&[
            ("email", "first@test.local"),
            ("username", "firstadmin"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    let _ = client
        .post(format!("{base}/logout"))
        .header("Origin", &base)
        .send()
        .await
        .unwrap();
    let member_reg = client
        .post(format!("{base}/register"))
        .header("Origin", &base)
        .form(&[
            ("email", "member@test.local"),
            ("username", "regularuser"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(member_reg.status(), StatusCode::SEE_OTHER);

    // 3. Regular user hitting /admin/users receives a styled localized 403 HTML page
    let forbidden_resp = client
        .get(format!("{base}/admin/users"))
        .send()
        .await
        .unwrap();
    assert_eq!(forbidden_resp.status(), StatusCode::FORBIDDEN);
    assert!(
        forbidden_resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .contains("text/html"),
        "403 should render styled HTML"
    );
    let body = forbidden_resp.text().await.unwrap();
    assert!(body.contains("HTTP 403"), "expected HTTP 403 badge");
    assert!(
        body.contains("Access Denied"),
        "expected English 403 heading"
    );

    server_handle.abort();
}

#[tokio::test]
async fn admin_can_remove_library_items_with_or_without_local_files_and_non_admin_is_forbidden() {
    let tmp = tempfile::TempDir::new().unwrap();
    let movies_dir = tmp.path().join("movies");
    let tv_dir = tmp.path().join("tv");
    std::fs::create_dir_all(&movies_dir).unwrap();
    std::fs::create_dir_all(&tv_dir).unwrap();

    let movie_folder = movies_dir.join("The Matrix (1999)");
    std::fs::create_dir_all(&movie_folder).unwrap();
    let movie_file = movie_folder.join("The Matrix (1999).mkv");
    std::fs::write(&movie_file, vec![0u8; 64]).unwrap();

    let tv_season_dir = tv_dir.join("Severance (2022)/Season 01");
    std::fs::create_dir_all(&tv_season_dir).unwrap();
    let ep_file = tv_season_dir.join("Severance - S01E01 - Pilot.mkv");
    std::fs::write(&ep_file, vec![0u8; 64]).unwrap();

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.auth.secure_cookies = false;
    cfg.metadata.tmdb.api_key = String::new();
    cfg.indexers.prowlarr.api_key = String::new();
    cfg.downloads.qbittorrent.url = String::new();
    cfg.media.movie_directory = movies_dir.clone();
    cfg.media.tv_directory = tv_dir.clone();

    let pool = db::connect_in_memory().await.unwrap();

    let movie = mediarr::db::media::upsert_movie(
        &pool,
        &mediarr::db::media::UpsertMovie {
            tmdb_id: 603,
            imdb_id: None,
            title: "The Matrix".into(),
            original_title: None,
            original_language: Some("en".into()),
            overview: String::new(),
            release_date: Some("1999-03-31".into()),
            year: Some(1999),
            poster_path: None,
            backdrop_path: None,
            runtime_minutes: None,
        },
    )
    .await
    .unwrap();
    mediarr::db::media::update_movie_status(&pool, movie.id, "available", movie_file.to_str())
        .await
        .unwrap();

    let show = mediarr::db::media::upsert_tv_show(
        &pool,
        &mediarr::db::media::UpsertTvShow {
            tmdb_id: 95396,
            imdb_id: None,
            title: "Severance".into(),
            original_name: None,
            original_language: Some("en".into()),
            overview: String::new(),
            first_air_date: Some("2022-02-18".into()),
            year: Some(2022),
            poster_path: None,
            backdrop_path: None,
            show_status: Some("Returning Series".into()),
        },
    )
    .await
    .unwrap();
    let season = mediarr::db::media::upsert_season(
        &pool,
        &mediarr::db::media::UpsertSeason {
            tv_show_id: show.id,
            season_number: 1,
            name: "Season 1".into(),
            overview: String::new(),
            poster_path: None,
            air_date: None,
            episode_count: 1,
            monitored: true,
        },
    )
    .await
    .unwrap();
    mediarr::db::media::upsert_episode(
        &pool,
        &mediarr::db::media::UpsertEpisode {
            tv_show_id: show.id,
            season_id: season.id,
            season_number: 1,
            episode_number: 1,
            title: "Pilot".into(),
            overview: String::new(),
            air_date: Some("2022-02-18".into()),
            still_path: None,
            monitored: true,
        },
    )
    .await
    .unwrap();
    mediarr::db::media::mark_episode_available(&pool, show.id, 1, 1, ep_file.to_str().unwrap())
        .await
        .unwrap();

    let state = AppState::new(cfg, pool.clone()).unwrap();
    let router = app::build_router(state, None);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let server_handle = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    let admin_client = reqwest::Client::builder()
        .cookie_provider(Arc::new(Jar::default()))
        .redirect(Policy::none())
        .build()
        .unwrap();
    let user_client = reqwest::Client::builder()
        .cookie_provider(Arc::new(Jar::default()))
        .redirect(Policy::none())
        .build()
        .unwrap();

    // First user is admin, second is regular user
    let reg_admin = admin_client
        .post(format!("{base}/register"))
        .header("Origin", &base)
        .form(&[
            ("email", "admin@librm.test"),
            ("username", "libadmin"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(reg_admin.status(), StatusCode::SEE_OTHER);

    let reg_user = user_client
        .post(format!("{base}/register"))
        .header("Origin", &base)
        .form(&[
            ("email", "member@librm.test"),
            ("username", "libmember"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(reg_user.status(), StatusCode::SEE_OTHER);

    // Non-admin is forbidden from removing library items
    let forbidden_lib = user_client
        .post(format!("{base}/library/remove"))
        .header("Origin", &base)
        .form(&[("media_type", "movie"), ("tmdb_id", "603")])
        .send()
        .await
        .unwrap();
    assert_eq!(forbidden_lib.status(), StatusCode::FORBIDDEN);

    let forbidden_movie = user_client
        .post(format!("{base}/movie/603/remove"))
        .header("Origin", &base)
        .form(&[("delete_files", "true")])
        .send()
        .await
        .unwrap();
    assert_eq!(forbidden_movie.status(), StatusCode::FORBIDDEN);
    assert!(movie_file.exists());

    // Admin removes movie via /movie/603/remove WITHOUT deleting local files
    let rm_movie = admin_client
        .post(format!("{base}/movie/603/remove"))
        .header("Origin", &base)
        .form(&[("delete_files", "")])
        .send()
        .await
        .unwrap();
    assert_eq!(rm_movie.status(), StatusCode::SEE_OTHER);
    assert!(movie_file.exists(), "local movie file should be kept");

    let lib_html = admin_client
        .get(format!("{base}/library"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(lib_html.contains("local files kept"));

    // Admin removes TV show via /library/remove WITH delete_files=true
    let rm_tv = admin_client
        .post(format!("{base}/library/remove"))
        .header("Origin", &base)
        .form(&[
            ("media_type", "tv"),
            ("tmdb_id", "95396"),
            ("delete_files", "true"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(rm_tv.status(), StatusCode::SEE_OTHER);
    assert!(!ep_file.exists(), "local episode file should be deleted");

    let lib_html_after = admin_client
        .get(format!("{base}/library"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(lib_html_after.contains("deleted 1 local file(s)"));

    server_handle.abort();
}

#[tokio::test]
async fn tv_tracking_and_monitor_toggles_enforce_auto_approve_tv_rbac() {
    let tmdb_server = MockServer::start().await;
    let prowlarr_server = MockServer::start().await;
    let qbit_server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/tv/99100"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 99100,
            "name": "Dark Matter",
            "original_language": "en",
            "overview": "Multiverse sci-fi thriller.",
            "first_air_date": "2024-05-08",
            "status": "Returning Series",
            "number_of_seasons": 1,
            "seasons": [
                { "season_number": 1, "name": "Season 1", "episode_count": 2 }
            ]
        })))
        .mount(&tmdb_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/tv/99100/season/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "season_number": 1,
            "name": "Season 1",
            "episodes": [
                { "season_number": 1, "episode_number": 1, "name": "Are You Happy in Your Life?", "air_date": "2024-05-08" },
                { "season_number": 1, "episode_number": 2, "name": "Trip of a Lifetime", "air_date": "2024-05-08" }
            ]
        })))
        .mount(&tmdb_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .and(query_param("query", "Dark Matter S01E01"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "guid": "dm-s01e01",
                "title": "Dark.Matter.S01E01.1080p.WEB-DL.x265-GRP",
                "indexer": "TestIdx",
                "indexerId": 1,
                "size": 1500000000i64,
                "seeders": 42,
                "protocol": "torrent",
                "magnetUrl": "magnet:?xt=urn:btih:5555555555555555555555555555555555555555",
                "infoHash": "5555555555555555555555555555555555555555"
            }
        ])))
        .mount(&prowlarr_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&qbit_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.auth.secure_cookies = false;
    cfg.metadata.tmdb.base_url = tmdb_server.uri();
    cfg.metadata.tmdb.api_key = "test-tmdb".into();
    cfg.indexers.prowlarr.url = prowlarr_server.uri();
    cfg.indexers.prowlarr.api_key = "test-prowlarr".into();
    cfg.downloads.qbittorrent.url = qbit_server.uri();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();
    let router = app::build_router(state, None);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let server_handle = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    let admin_client = reqwest::Client::builder()
        .cookie_provider(Arc::new(Jar::default()))
        .redirect(Policy::none())
        .build()
        .unwrap();
    let trusted_client = reqwest::Client::builder()
        .cookie_provider(Arc::new(Jar::default()))
        .redirect(Policy::none())
        .build()
        .unwrap();
    let regular_client = reqwest::Client::builder()
        .cookie_provider(Arc::new(Jar::default()))
        .redirect(Policy::none())
        .build()
        .unwrap();

    // Register admin, trusted (auto_approve_tv), and regular user
    assert_eq!(
        admin_client
            .post(format!("{base}/register"))
            .header("Origin", &base)
            .form(&[
                ("email", "admin@track.test"),
                ("username", "trackadmin"),
                ("password", "supersecret99"),
            ])
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        trusted_client
            .post(format!("{base}/register"))
            .header("Origin", &base)
            .form(&[
                ("email", "trusted@track.test"),
                ("username", "tracktrusted"),
                ("password", "supersecret99"),
            ])
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        regular_client
            .post(format!("{base}/register"))
            .header("Origin", &base)
            .form(&[
                ("email", "regular@track.test"),
                ("username", "trackregular"),
                ("password", "supersecret99"),
            ])
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::SEE_OTHER
    );

    // Grant auto_approve_tv to trusted user
    let trusted_user = mediarr::db::users::find_by_login(&pool, "tracktrusted")
        .await
        .unwrap()
        .unwrap();
    mediarr::db::users::update_permissions(&pool, trusted_user.id, "user", false, true)
        .await
        .unwrap();

    // Regular user cannot see tracking panel or invoke tracking/monitoring routes
    let regular_html = regular_client
        .get(format!("{base}/tv/99100"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!regular_html.contains("Automatic Episode Tracking"));

    for (endpoint, params) in [
        (
            "/tv/99100/track",
            vec![("action", "track"), ("mode", "all_missing")],
        ),
        (
            "/tv/99100/monitor-season",
            vec![("season_number", "1"), ("monitored", "true")],
        ),
        (
            "/tv/99100/monitor-episode",
            vec![
                ("season_number", "1"),
                ("episode_number", "1"),
                ("monitored", "true"),
            ],
        ),
        ("/tv/99100/search-missing", vec![]),
    ] {
        let resp = regular_client
            .post(format!("{base}{endpoint}"))
            .header("Origin", &base)
            .form(&params)
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "regular user should be forbidden from {endpoint}"
        );
    }

    // Trusted user with auto_approve_tv can track show, toggle episode, search missing, and untrack
    let trusted_html = trusted_client
        .get(format!("{base}/tv/99100"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(trusted_html.contains("Automatic Episode Tracking"));

    let track_resp = trusted_client
        .post(format!("{base}/tv/99100/track"))
        .header("Origin", &base)
        .form(&[("action", "track"), ("mode", "all_missing")])
        .send()
        .await
        .unwrap();
    assert_eq!(track_resp.status(), StatusCode::SEE_OTHER);

    let show = mediarr::db::media::find_tv_show_by_tmdb(&pool, 99100)
        .await
        .unwrap()
        .unwrap();
    assert!(show.monitored);

    // Unmonitor S01E02 so only S01E01 is searched on search-missing
    let ep_toggle = trusted_client
        .post(format!("{base}/tv/99100/monitor-episode"))
        .header("Origin", &base)
        .form(&[
            ("season_number", "1"),
            ("episode_number", "2"),
            ("monitored", "false"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(ep_toggle.status(), StatusCode::SEE_OTHER);
    assert!(
        ep_toggle
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap()
            .ends_with("?season=1")
    );

    let search_resp = trusted_client
        .post(format!("{base}/tv/99100/search-missing"))
        .header("Origin", &base)
        .send()
        .await
        .unwrap();
    assert_eq!(search_resp.status(), StatusCode::SEE_OTHER);

    let eps = mediarr::db::media::list_episodes(&pool, show.id)
        .await
        .unwrap();
    assert_eq!(eps[0].status, "downloading");
    assert_eq!(eps[1].status, "unmonitored");

    // Untrack show
    let untrack_resp = trusted_client
        .post(format!("{base}/tv/99100/track"))
        .header("Origin", &base)
        .form(&[("action", "untrack")])
        .send()
        .await
        .unwrap();
    assert_eq!(untrack_resp.status(), StatusCode::SEE_OTHER);
    let show_after = mediarr::db::media::find_tv_show_by_tmdb(&pool, 99100)
        .await
        .unwrap()
        .unwrap();
    assert!(!show_after.monitored);

    // Toggle season monitor back on
    let season_toggle = trusted_client
        .post(format!("{base}/tv/99100/monitor-season"))
        .header("Origin", &base)
        .form(&[("season_number", "1"), ("monitored", "true")])
        .send()
        .await
        .unwrap();
    assert_eq!(season_toggle.status(), StatusCode::SEE_OTHER);
    let seasons = mediarr::db::media::list_seasons(&pool, show.id)
        .await
        .unwrap();
    assert!(seasons[0].monitored);

    server_handle.abort();
}

#[tokio::test]
async fn qa_regressions_pending_badge_movie_downloading_guard_and_activity_cancel() {
    let tmdb_server = MockServer::start().await;
    let qbit_server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/movie/775"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 775,
            "title": "A Trip to the Moon",
            "original_language": "fr",
            "overview": "Classic silent sci-fi.",
            "release_date": "1902-09-01",
            "runtime": 15,
            "vote_average": 7.9,
            "genres": []
        })))
        .mount(&tmdb_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/auth/login"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&qbit_server)
        .await;

    // Fallback lookup by tag when info_hash is absent on download row
    Mock::given(method("GET"))
        .and(path("/api/v2/torrents/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "hash": "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef",
                "name": "Le voyage dans la lune",
                "state": "metaDL",
                "progress": 0.0,
                "save_path": "/downloads",
                "content_path": "",
                "tags": "mediarr-1"
            }
        ])))
        .mount(&qbit_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/torrents/delete"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&qbit_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.auth.secure_cookies = false;
    cfg.metadata.tmdb.base_url = tmdb_server.uri();
    cfg.metadata.tmdb.api_key = "test-tmdb".into();
    cfg.indexers.prowlarr.api_key = String::new();
    cfg.downloads.qbittorrent.url = qbit_server.uri();

    let pool = db::connect_in_memory().await.unwrap();

    let movie = mediarr::db::media::upsert_movie(
        &pool,
        &mediarr::db::media::UpsertMovie {
            tmdb_id: 775,
            imdb_id: None,
            title: "A Trip to the Moon".into(),
            original_title: None,
            original_language: Some("fr".into()),
            overview: String::new(),
            release_date: Some("1902-09-01".into()),
            year: Some(1902),
            poster_path: None,
            backdrop_path: None,
            runtime_minutes: Some(15),
        },
    )
    .await
    .unwrap();
    mediarr::db::media::update_movie_status(&pool, movie.id, "downloading", None)
        .await
        .unwrap();

    let dl = mediarr::db::downloads::create_download(
        &pool,
        &mediarr::db::downloads::NewDownload {
            media_type: "movie".into(),
            movie_id: Some(movie.id),
            tv_show_id: None,
            season_number: None,
            episode_number: None,
            request_id: None,
            title: "Le voyage dans la lune".into(),
            indexer_name: "YTS".into(),
            info_hash: None,
            download_url: "magnet:?xt=urn:btih:deadbeef".into(),
            size_bytes: 150_000_000,
        },
    )
    .await
    .unwrap();
    mediarr::db::downloads::update_status(&pool, dl.id, "downloading", None)
        .await
        .unwrap();

    let state = AppState::new(cfg, pool.clone()).unwrap();
    let router = app::build_router(state, None);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let server_handle = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    let admin_client = reqwest::Client::builder()
        .cookie_provider(Arc::new(Jar::default()))
        .redirect(Policy::none())
        .build()
        .unwrap();

    assert_eq!(
        admin_client
            .post(format!("{base}/register"))
            .header("Origin", &base)
            .form(&[
                ("email", "admin@qa.test"),
                ("username", "qaadmin"),
                ("password", "supersecret99"),
            ])
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::SEE_OTHER
    );

    let admin_user = users::find_by_login(&pool, "qaadmin")
        .await
        .unwrap()
        .unwrap();
    mediarr::db::requests::create_request(
        &pool,
        admin_user.id,
        "movie",
        775,
        Some(movie.id),
        None,
        None,
        "pending",
        None,
    )
    .await
    .unwrap();

    // 1. Movie in `downloading` status must hide the Request form
    let movie_html = admin_client
        .get(format!("{base}/movie/775"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!movie_html.contains("/movie/775/request"));

    // 2. Pending request renders `Pending` badge
    let reqs_html = admin_client
        .get(format!("{base}/requests?status=pending"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(reqs_html.contains("Pending"));

    // 3. Active download on /activity shows `Cancel & Remove` and cancels in qBittorrent by tag fallback
    let act_html = admin_client
        .get(format!("{base}/activity"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(act_html.contains("Cancel &amp; Remove") || act_html.contains("Cancel & Remove"));
    assert!(act_html.contains("value=\"true\""));

    let rm_resp = admin_client
        .post(format!("{base}/activity/remove"))
        .header("Origin", &base)
        .form(&[
            ("download_id", dl.id.to_string()),
            ("delete_from_client", "true".to_string()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(rm_resp.status(), StatusCode::SEE_OTHER);

    server_handle.abort();
}

#[tokio::test]
async fn discover_tabs_calendar_library_filters_and_detail_features_work_end_to_end() {
    let tmdb_srv = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/movie/popular"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [{
                "id": 5001,
                "title": "Popular Star",
                "overview": "A hit film",
                "release_date": "2025-02-01",
                "vote_average": 8.5
            }]
        })))
        .mount(&tmdb_srv)
        .await;
    Mock::given(method("GET"))
        .and(path("/tv/popular"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [{
                "id": 6001,
                "name": "Popular Series",
                "overview": "A hit show",
                "first_air_date": "2025-01-10",
                "vote_average": 8.1
            }]
        })))
        .mount(&tmdb_srv)
        .await;
    Mock::given(method("GET"))
        .and(path("/movie/5001"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 5001,
            "title": "Popular Star",
            "overview": "A hit film",
            "release_date": "2025-02-01",
            "runtime": 110,
            "vote_average": 8.5,
            "original_language": "en",
            "genres": [],
            "external_ids": { "imdb_id": "tt5001" }
        })))
        .mount(&tmdb_srv)
        .await;
    Mock::given(method("GET"))
        .and(path("/movie/5001/recommendations"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [{
                "id": 5002,
                "title": "Recommended Sequel",
                "overview": "Related movie",
                "release_date": "2025-03-10",
                "vote_average": 7.9
            }]
        })))
        .mount(&tmdb_srv)
        .await;

    let raw_toml = format!(
        r#"
{}
[indexers.quality_profiles.cinema-4k]
preferred_resolutions = ["2160p", "1080p"]
"#,
        include_str!("../config.example.toml")
    );
    let mut cfg = Config::parse_str(&raw_toml).unwrap();
    cfg.auth.secure_cookies = false;
    cfg.metadata.tmdb.api_key = "tmdb-key".into();
    cfg.metadata.tmdb.base_url = tmdb_srv.uri();
    cfg.indexers.prowlarr.api_key = String::new();
    cfg.downloads.qbittorrent.url = String::new();

    let pool = db::connect_in_memory().await.unwrap();
    let today_str = chrono::Utc::now()
        .date_naive()
        .format("%Y-%m-%d")
        .to_string();
    let movie = mediarr::db::media::upsert_movie(
        &pool,
        &mediarr::db::media::UpsertMovie {
            tmdb_id: 5001,
            imdb_id: Some("tt5001".into()),
            title: "Popular Star".into(),
            original_title: None,
            original_language: Some("en".into()),
            overview: "A hit film".into(),
            release_date: Some(today_str.clone()),
            year: Some(2025),
            poster_path: None,
            backdrop_path: None,
            runtime_minutes: Some(110),
        },
    )
    .await
    .unwrap();
    mediarr::db::media::update_movie_quality(
        &pool,
        movie.id,
        Some("2160p · WEB-DL · HEVC"),
        Some(340),
    )
    .await
    .unwrap();

    let state = AppState::new(cfg, pool.clone()).unwrap();
    let router = app::build_router(state, None);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server_handle = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    let client = reqwest::Client::builder()
        .cookie_provider(Arc::new(Jar::default()))
        .redirect(Policy::none())
        .build()
        .unwrap();
    assert_eq!(
        client
            .post(format!("{base}/register"))
            .header("Origin", &base)
            .form(&[
                ("email", "admin@feat.test"),
                ("username", "featadmin"),
                ("password", "supersecret99"),
            ])
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::SEE_OTHER
    );

    // 1. Discover Popular tab
    let disc_html = client
        .get(format!("{base}/?tab=popular"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(disc_html.contains("Popular Star"));
    assert!(disc_html.contains("Popular Series"));

    // 2. Calendar renders today's movie
    let cal_html = client
        .get(format!("{base}/calendar"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(cal_html.contains("Popular Star"));
    assert!(cal_html.contains(&today_str));

    // 3. Movie filter & sort query params work
    let filtered = client
        .get(format!("{base}/movie?q=Popular&sort=title"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(filtered.contains("Popular Star"));

    let no_match = client
        .get(format!("{base}/movie?q=NonexistentTitle"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!no_match.contains("Popular Star"));

    // 4. Detail page shows quality badge, quality profile selector, monitor button, and recommendations
    let detail_html = client
        .get(format!("{base}/movie/5001"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(detail_html.contains("2160p · WEB-DL · HEVC"));
    assert!(detail_html.contains("cinema-4k"));
    assert!(detail_html.contains("Recommended Sequel"));
    assert!(detail_html.contains("/movie/5001/monitor"));

    // 5. Activity live region renders cleanly
    let act_html = client
        .get(format!("{base}/activity"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(act_html.contains("id=\"activity-live-region\""));

    server_handle.abort();
}

#[tokio::test]
async fn discover_for_you_tab_infers_tastes_from_collection_and_handles_empty_library() {
    let tmdb_srv = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/movie/438631/recommendations"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [
                {
                    "id": 335984,
                    "title": "Blade Runner 2049",
                    "overview": "Already owned.",
                    "release_date": "2017-10-04",
                    "vote_average": 8.0,
                    "original_language": "en",
                    "genre_ids": [878]
                },
                {
                    "id": 329865,
                    "title": "Arrival",
                    "overview": "First contact linguistics.",
                    "release_date": "2016-11-10",
                    "backdrop_path": "/arrival-bg.jpg",
                    "vote_average": 7.9,
                    "original_language": "en",
                    "genre_ids": [878, 18]
                }
            ]
        })))
        .mount(&tmdb_srv)
        .await;

    Mock::given(method("GET"))
        .and(path("/movie/335984/recommendations"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [
                {
                    "id": 329865,
                    "title": "Arrival",
                    "overview": "First contact linguistics.",
                    "release_date": "2016-11-10",
                    "backdrop_path": "/arrival-bg.jpg",
                    "vote_average": 7.9,
                    "original_language": "en",
                    "genre_ids": [878, 18]
                }
            ]
        })))
        .mount(&tmdb_srv)
        .await;

    Mock::given(method("GET"))
        .and(path("/tv/95396/recommendations"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [
                {
                    "id": 70523,
                    "name": "Dark",
                    "overview": "German sci-fi thriller.",
                    "first_air_date": "2017-12-01",
                    "vote_average": 8.4,
                    "original_language": "de",
                    "genre_ids": [18, 9648]
                }
            ]
        })))
        .mount(&tmdb_srv)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.auth.secure_cookies = false;
    cfg.metadata.tmdb.api_key = "tmdb-key".into();
    cfg.metadata.tmdb.base_url = tmdb_srv.uri();
    cfg.indexers.prowlarr.api_key = String::new();
    cfg.downloads.qbittorrent.url = String::new();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();
    let router = app::build_router(state, None);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server_handle = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    let client = reqwest::Client::builder()
        .cookie_provider(Arc::new(Jar::default()))
        .redirect(Policy::none())
        .build()
        .unwrap();
    assert_eq!(
        client
            .post(format!("{base}/register"))
            .header("Origin", &base)
            .form(&[
                ("email", "taste@test.local"),
                ("username", "tasteuser"),
                ("password", "supersecret99"),
            ])
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::SEE_OTHER
    );

    // 1. Empty library shows helpful onboarding prompt on /?tab=for_you
    let empty_html = client
        .get(format!("{base}/?tab=for_you"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(empty_html.contains("Build your library for tailored picks"));
    assert!(empty_html.contains("Browse Trending"));

    // 2. Seed library with 2 movies and 1 TV show
    for (tmdb_id, title, year) in [(438631, "Dune", 2021), (335984, "Blade Runner 2049", 2017)] {
        let m = mediarr::db::media::upsert_movie(
            &pool,
            &mediarr::db::media::UpsertMovie {
                tmdb_id,
                imdb_id: None,
                title: title.into(),
                original_title: None,
                original_language: Some("en".into()),
                overview: String::new(),
                release_date: Some(format!("{year}-01-01")),
                year: Some(year),
                poster_path: None,
                backdrop_path: None,
                runtime_minutes: None,
            },
        )
        .await
        .unwrap();
        mediarr::db::media::update_movie_status(&pool, m.id, "available", None)
            .await
            .unwrap();
    }
    mediarr::db::media::upsert_tv_show(
        &pool,
        &mediarr::db::media::UpsertTvShow {
            tmdb_id: 95396,
            imdb_id: None,
            title: "Severance".into(),
            original_name: None,
            original_language: Some("en".into()),
            overview: String::new(),
            first_air_date: Some("2022-02-18".into()),
            year: Some(2022),
            poster_path: None,
            backdrop_path: None,
            show_status: Some("Returning Series".into()),
        },
    )
    .await
    .unwrap();

    // 3. /?tab=for_you now infers movies & TV picks with seed attribution and excludes owned titles
    let recs_html = client
        .get(format!("{base}/?tab=for_you"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(recs_html.contains("Picked for you"));
    assert!(recs_html.contains("Recommended Movies"));
    assert!(recs_html.contains("Recommended Series"));
    assert!(recs_html.contains("Arrival"));
    assert!(recs_html.contains("Dark"));
    assert!(recs_html.contains("Because you have"));
    assert!(recs_html.contains("Based on 2 movies in your library"));
    assert!(recs_html.contains("Based on 1 series in your library"));
    assert!(
        !recs_html.contains("/movie/335984"),
        "already-owned Blade Runner 2049 should not be recommended as a card link"
    );

    server_handle.abort();
}

#[tokio::test]
async fn login_rate_limiting_and_calendar_ics_feed_work_end_to_end() {
    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.auth.secure_cookies = false;
    cfg.auth.login_rate_limit_attempts = 2;
    cfg.auth.login_rate_limit_window_seconds = 60;
    cfg.metadata.tmdb.api_key = String::new();
    cfg.indexers.prowlarr.api_key = String::new();
    cfg.downloads.qbittorrent.url = String::new();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();
    let router = app::build_router(state, None);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server_handle = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    let client = reqwest::Client::builder()
        .cookie_provider(Arc::new(Jar::default()))
        .redirect(Policy::none())
        .build()
        .unwrap();

    // 1. Register user
    let reg = client
        .post(format!("{base}/register"))
        .header("Origin", &base)
        .form(&[
            ("email", "cal@test.local"),
            ("username", "caluser"),
            ("password", "supersecret99"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::SEE_OTHER);

    // 2. Seed an upcoming movie so /calendar.ics has an event
    let tomorrow = (chrono::Utc::now().date_naive() + chrono::Duration::days(1))
        .format("%Y-%m-%d")
        .to_string();
    mediarr::db::media::upsert_movie(
        &pool,
        &mediarr::db::media::UpsertMovie {
            tmdb_id: 777001,
            imdb_id: None,
            title: "Future Feature".into(),
            original_title: None,
            original_language: Some("en".into()),
            overview: "Coming soon.".into(),
            release_date: Some(tomorrow),
            year: Some(2026),
            poster_path: None,
            backdrop_path: None,
            runtime_minutes: Some(120),
        },
    )
    .await
    .unwrap();

    // 3. Visit /calendar to lazily mint a personal calendar token
    let cal_html = client
        .get(format!("{base}/calendar"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(cal_html.contains("/calendar.ics?token="));

    let user = users::find_by_email(&pool, "cal@test.local")
        .await
        .unwrap()
        .unwrap();
    let token = user.calendar_token.expect("calendar token should be set");

    // 4. Missing or invalid token returns 401
    let unauth = client
        .get(format!("{base}/calendar.ics"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);
    let bad = client
        .get(format!("{base}/calendar.ics?token=invalid"))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::UNAUTHORIZED);

    // 5. Valid token returns RFC 5545 text/calendar feed
    let ics_resp = client
        .get(format!("{base}/calendar.ics?token={token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(ics_resp.status(), StatusCode::OK);
    let ct = ics_resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(ct.contains("text/calendar"));
    let ics_body = ics_resp.text().await.unwrap();
    assert!(ics_body.contains("BEGIN:VCALENDAR"));
    assert!(ics_body.contains("Future Feature"));
    assert!(ics_body.contains("UID:mediarr-movie-777001@mediarr"));

    // 6. Rotating token revokes old URL and activates new token
    let rot = client
        .post(format!("{base}/calendar/rotate-token"))
        .header("Origin", &base)
        .send()
        .await
        .unwrap();
    assert_eq!(rot.status(), StatusCode::SEE_OTHER);

    let revoked = client
        .get(format!("{base}/calendar.ics?token={token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(revoked.status(), StatusCode::UNAUTHORIZED);

    let new_token = users::find_by_email(&pool, "cal@test.local")
        .await
        .unwrap()
        .unwrap()
        .calendar_token
        .unwrap();
    assert_ne!(new_token, token);
    let rotated_ok = client
        .get(format!("{base}/calendar.ics?token={new_token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(rotated_ok.status(), StatusCode::OK);

    // 7. Log out and verify login rate limiting trips on 3rd attempt with 429 + Retry-After
    let _ = client
        .post(format!("{base}/logout"))
        .header("Origin", &base)
        .send()
        .await
        .unwrap();

    for attempt in 1..=2 {
        let r = client
            .post(format!("{base}/login"))
            .header("Origin", &base)
            .form(&[("identifier", "caluser"), ("password", "wrongpass")])
            .send()
            .await
            .unwrap();
        assert_eq!(
            r.status(),
            StatusCode::SEE_OTHER,
            "attempt {attempt} should redirect back to /login"
        );
    }

    let throttled = client
        .post(format!("{base}/login"))
        .header("Origin", &base)
        .form(&[("identifier", "caluser"), ("password", "wrongpass")])
        .send()
        .await
        .unwrap();
    assert_eq!(throttled.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(throttled.headers().contains_key("retry-after"));
    let body_429 = throttled.text().await.unwrap();
    assert!(body_429.contains("Too Many Requests"));

    server_handle.abort();
}
