use std::fs;

use mediarr::config::{Config, ImportMode, JellyfinUpdateMode, LanguageConfig, MediaConfig};
use mediarr::db::requests::EpisodeRef;
use mediarr::db::{self, downloads, media, requests as db_requests, users};
use mediarr::integrations::jellyfin::JellyfinClient;
use mediarr::integrations::ntfy::{NtfyClient, NtfyPayload};
use mediarr::integrations::prowlarr::{ProwlarrClient, ProwlarrRelease, TorrentPayload};
use mediarr::integrations::qbittorrent::QbittorrentClient;
use mediarr::integrations::tmdb::{MediaKind, TmdbClient};
use mediarr::services::auth::{authenticate, register_user};
use mediarr::services::importer::{
    import_download_with_min_bytes, map_download_path, parse_media_folder_name,
    parse_season_episode, remove_movie_from_library, remove_tv_show_from_library,
    sanitize_filename, scan_libraries, scan_libraries_with_tmdb,
};
use mediarr::services::monitor;
use mediarr::services::requests;
use mediarr::services::scorer::{
    ReleaseTarget, parse_release_title, pick_best_release, score_releases,
    score_releases_for_target, score_releases_for_target_with_title,
};
use mediarr::services::worker;
use mediarr::state::AppState;
use tempfile::TempDir;
use wiremock::matchers::{header, header_exists, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[test]
fn config_example_parses_and_validates() {
    let raw = include_str!("../config.example.toml");
    let cfg = Config::parse_str(raw).expect("config.example.toml should parse cleanly");
    assert_eq!(cfg.server.port, 3000);
    assert_eq!(cfg.media.import_mode, ImportMode::Hardlink);
    assert!(cfg.is_admin_email("ADMIN@example.com"));
    assert!(!cfg.is_admin_email("other@example.com"));
    assert!(!cfg.indexers.scoring_rules.is_empty());
}

#[test]
fn config_rejects_partial_path_mapping() {
    let raw = r#"
[media]
remote_download_prefix = "/downloads"
"#;
    let err = Config::parse_str(raw).unwrap_err();
    assert!(err.to_string().contains("remote_download_prefix"));
}

#[test]
fn release_parser_and_scorer_rank_and_reject_correctly() {
    let cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();

    let cam_meta = parse_release_title("Dune.Part.Two.2024.HDCAM.x264-BAD");
    assert_eq!(cam_meta.source.as_deref(), Some("CAM/TS"));

    let tv_pack = parse_release_title("Severance.S01.1080p.WEB-DL.HEVC-GROUP");
    assert_eq!(tv_pack.season, Some(1));
    assert_eq!(tv_pack.episode, None);
    assert!(tv_pack.is_season_pack);
    assert_eq!(tv_pack.resolution.as_deref(), Some("1080p"));
    assert_eq!(tv_pack.codec.as_deref(), Some("HEVC"));

    let ep = parse_release_title("Severance.S01E02.1080p.WEB-DL.x264");
    assert_eq!(ep.season, Some(1));
    assert_eq!(ep.episode, Some(2));
    assert!(!ep.is_season_pack);

    let releases = vec![
        ProwlarrRelease {
            guid: "1".into(),
            title: "Dune.Part.Two.2024.HDCAM.1080p-BAD".into(),
            indexer: "TestIdx".into(),
            indexer_id: 1,
            size: 1_500_000_000,
            seeders: Some(500),
            leechers: Some(10),
            protocol: "torrent".into(),
            download_url: Some("https://idx/1.torrent".into()),
            magnet_url: None,
            info_hash: None,
            info_url: None,
            publish_date: None,
            indexer_flags: vec![],
        },
        ProwlarrRelease {
            guid: "2".into(),
            title: "Dune.Part.Two.2024.1080p.BluRay.x265-GOOD".into(),
            indexer: "TestIdx".into(),
            indexer_id: 1,
            size: 8_000_000_000,
            seeders: Some(45),
            leechers: Some(5),
            protocol: "torrent".into(),
            download_url: None,
            magnet_url: Some("magnet:?xt=urn:btih:abcdef".into()),
            info_hash: Some("abcdef".into()),
            info_url: None,
            publish_date: None,
            indexer_flags: vec![],
        },
        ProwlarrRelease {
            guid: "3".into(),
            title: "Dune.Part.Two.2024.720p.WEBRip-LOW".into(),
            indexer: "TestIdx".into(),
            indexer_id: 1,
            size: 2_000_000_000,
            seeders: Some(0),
            leechers: Some(0),
            protocol: "torrent".into(),
            download_url: Some("https://idx/3.torrent".into()),
            magnet_url: None,
            info_hash: None,
            info_url: None,
            publish_date: None,
            indexer_flags: vec![],
        },
    ];

    let scored = score_releases(releases, &cfg.indexers, None);
    let best = pick_best_release(&scored).expect("should pick valid release");
    assert!(best.release.title.contains("BluRay.x265-GOOD"));
    assert!(
        scored
            .iter()
            .find(|r| r.release.guid == "1")
            .unwrap()
            .rejected
    );
    assert!(
        scored
            .iter()
            .find(|r| r.release.guid == "3")
            .unwrap()
            .rejected
    );
}

#[tokio::test]
async fn prowlarr_filters_out_usenet_nzb_releases() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .and(header("X-Api-Key", "secret-key"))
        .and(query_param("type", "movie"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "guid": "nzb-1",
                "title": "Inception.2010.2160p.REMUX",
                "indexer": "NZBgeek",
                "indexerId": 1,
                "size": 50000000000i64,
                "protocol": "usenet",
                "downloadUrl": "https://nzb.example/1.nzb"
            },
            {
                "guid": "tor-1",
                "title": "Inception.2010.1080p.BluRay.x265",
                "indexer": "1337x",
                "indexerId": 2,
                "size": 4500000000i64,
                "seeders": 80,
                "protocol": "torrent",
                "magnetUrl": "magnet:?xt=urn:btih:123456"
            }
        ])))
        .mount(&server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.indexers.prowlarr.url = server.uri();
    cfg.indexers.prowlarr.api_key = "secret-key".into();

    let client = ProwlarrClient::new(cfg.indexers.prowlarr).unwrap();
    let results = client
        .search_movie("Inception", Some(2010), None)
        .await
        .unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].guid, "tor-1");
    assert!(results[0].is_torrent());
}

#[tokio::test]
async fn prowlarr_handles_nullable_fields_and_mixed_indexer_flags() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .and(header("X-Api-Key", "secret-key"))
        .and(header("Accept", "application/json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "guid": null,
                "title": "Dune.2021.1080p.WEB-DL.x265",
                "indexer": null,
                "indexerId": null,
                "size": null,
                "seeders": null,
                "leechers": null,
                "protocol": "torrent",
                "downloadUrl": "https://idx.example/1.torrent",
                "magnetUrl": null,
                "indexerFlags": null
            },
            {
                "guid": "tor-2",
                "title": "Dune.2021.2160p.BluRay.x265",
                "indexer": "TrackerB",
                "indexerId": 5,
                "size": 12000000000i64,
                "seeders": 42,
                "protocol": "torrent",
                "magnetUrl": "magnet:?xt=urn:btih:abcdef",
                "indexerFlags": ["freeleech", 1, null]
            }
        ])))
        .mount(&server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.indexers.prowlarr.url = server.uri();
    cfg.indexers.prowlarr.api_key = "secret-key".into();

    let client = ProwlarrClient::new(cfg.indexers.prowlarr).unwrap();
    let results = client.search_movie("Dune", Some(2021), None).await.unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].guid, "");
    assert!(results[0].indexer_flags.is_empty());
    assert_eq!(results[1].indexer_flags, vec!["freeleech", "1"]);
}

#[tokio::test]
async fn prowlarr_reports_sso_auth_block_and_html_redirects_clearly() {
    // 1. Authelia-style 401 with Location header
    let auth_401 = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .and(header("Accept", "application/json"))
        .respond_with(
            ResponseTemplate::new(401)
                .insert_header("Content-Type", "text/html; charset=utf-8")
                .insert_header(
                    "Location",
                    "https://auth.example.com/?rd=https://prow.example.com",
                ),
        )
        .mount(&auth_401)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/system/status"))
        .and(header("Accept", "application/json"))
        .respond_with(
            ResponseTemplate::new(401)
                .insert_header("Content-Type", "text/html; charset=utf-8")
                .insert_header("Location", "https://auth.example.com/?rd=secret"),
        )
        .mount(&auth_401)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.indexers.prowlarr.url = auth_401.uri();
    cfg.indexers.prowlarr.api_key = "secret-key".into();
    let client_401 = ProwlarrClient::new(cfg.indexers.prowlarr.clone()).unwrap();

    let err = client_401
        .search_movie("Inception", Some(2010), None)
        .await
        .unwrap_err();
    let err_msg = format!("{err:#}");
    assert!(err_msg.contains("401"), "unexpected error: {err_msg}");
    assert!(
        err_msg.contains("https://auth.example.com/"),
        "expected sanitized auth redirect host, got: {err_msg}"
    );
    assert!(
        !err_msg.contains("?rd="),
        "query string should be stripped: {err_msg}"
    );

    let health_401 = client_401.health_check().await;
    assert!(!health_401.ok);
    assert!(health_401.message.contains("401"));
    assert!(health_401.message.contains("https://auth.example.com/"));

    // 2. Proxy redirecting to a 200 OK HTML login page must NOT be reported healthy
    let html_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Content-Type", "text/html; charset=utf-8")
                .set_body_string("<!doctype html><html><body>Authelia Login</body></html>"),
        )
        .mount(&html_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/system/status"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Content-Type", "text/html; charset=utf-8")
                .set_body_string("<!doctype html><html><body>Authelia Login</body></html>"),
        )
        .mount(&html_server)
        .await;

    cfg.indexers.prowlarr.url = html_server.uri();
    let client_html = ProwlarrClient::new(cfg.indexers.prowlarr).unwrap();

    let html_err = client_html
        .search_movie("Inception", Some(2010), None)
        .await
        .unwrap_err();
    let html_err_msg = format!("{html_err:#}");
    assert!(
        html_err_msg.contains("HTML instead of JSON"),
        "expected HTML diagnostic, got: {html_err_msg}"
    );

    let health_html = client_html.health_check().await;
    assert!(
        !health_html.ok,
        "health_check must fail on 200 OK HTML login page"
    );
    assert!(health_html.message.contains("HTML instead of JSON"));
}

#[tokio::test]
async fn qbittorrent_auto_reauthenticates_and_adds_torrent() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v2/auth/login"))
        .respond_with(
            ResponseTemplate::new(204).insert_header("Set-Cookie", "QBT_SID_8080=test-sid; Path=/"),
        )
        .mount(&server)
        .await;

    // First call without cookie returns 403; authenticated call returns 200 Ok.
    Mock::given(method("POST"))
        .and(path("/api/v2/torrents/add"))
        .and(header("cookie", "QBT_SID_8080=test-sid"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(403))
        .with_priority(10)
        .mount(&server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.downloads.qbittorrent.url = server.uri();
    cfg.downloads.qbittorrent.username = "admin".into();
    cfg.downloads.qbittorrent.password = "adminpass".into();

    let client = QbittorrentClient::new(cfg.downloads.qbittorrent).unwrap();
    client
        .add_torrent_url("magnet:?xt=urn:btih:1234", "mediarr-movies", "mediarr-1")
        .await
        .expect("should login on 403 and retry add_torrent_url");
}

#[tokio::test]
async fn tmdb_client_search_and_details_work_with_mock_server() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/search/multi"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [
                {
                    "id": 603,
                    "media_type": "movie",
                    "title": "The Matrix",
                    "release_date": "1999-03-31",
                    "overview": "A hacker learns the truth.",
                    "poster_path": "/matrix.jpg",
                    "vote_average": 8.7
                },
                {
                    "id": 999,
                    "media_type": "person",
                    "name": "Keanu Reeves"
                }
            ]
        })))
        .mount(&server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.metadata.tmdb.base_url = server.uri();
    cfg.metadata.tmdb.api_key = "test-v3-key".into();

    let client = TmdbClient::new(cfg.metadata.tmdb).unwrap();
    let results = client.search_multi("matrix").await.unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].tmdb_id, 603);
    assert_eq!(results[0].kind, MediaKind::Movie);
    assert_eq!(results[0].year, Some(1999));
}

#[tokio::test]
async fn user_roles_and_request_approval_workflow() {
    let tmdb_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/movie/603"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 603,
            "title": "The Matrix",
            "overview": "Welcome to the real world.",
            "release_date": "1999-03-31",
            "runtime": 136,
            "external_ids": { "imdb_id": "tt0133093" }
        })))
        .mount(&tmdb_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.metadata.tmdb.base_url = tmdb_server.uri();
    cfg.metadata.tmdb.api_key = "test-key".into();
    cfg.indexers.prowlarr.api_key = String::new(); // skip actual grab

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool).unwrap();

    // First user becomes admin automatically
    let admin = register_user(&state, "first@local.test", "boss", "supersecret1", false)
        .await
        .unwrap();
    assert!(admin.is_admin());
    assert!(admin.can_auto_approve_movies());

    // Second user is a regular user without auto-approve
    let regular = register_user(&state, "bob@local.test", "bob", "supersecret2", false)
        .await
        .unwrap();
    assert!(!regular.is_admin());
    assert!(!regular.can_auto_approve_movies());

    // Authentication works with email or username
    assert!(
        authenticate(&state, "bob", "supersecret2")
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        authenticate(&state, "bob@local.test", "wrongpass")
            .await
            .unwrap()
            .is_none()
    );

    // Regular user submits movie request -> pending
    let req = requests::request_movie(&state, &regular, 603, Some("1080p please".into()))
        .await
        .unwrap();
    assert_eq!(req.status, "pending");
    assert_eq!(db_requests::count_pending(&state.db).await.unwrap(), 1);

    // Admin approves request -> approved
    requests::approve_request(&state, &admin, req.id, false)
        .await
        .unwrap();
    let updated = db_requests::find_by_id(&state.db, req.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(updated.status, "approved");
    assert_eq!(db_requests::count_pending(&state.db).await.unwrap(), 0);
}

#[tokio::test]
async fn importer_hardlinks_movie_and_tv_season_pack_with_jellyfin_naming() {
    let tmp = TempDir::new().unwrap();
    let dl_dir = tmp.path().join("downloads");
    let movies_dir = tmp.path().join("movies");
    let tv_dir = tmp.path().join("tv");
    fs::create_dir_all(&dl_dir).unwrap();

    let media_cfg = MediaConfig {
        movie_directory: movies_dir.clone(),
        tv_directory: tv_dir.clone(),
        download_directory: dl_dir.clone(),
        import_mode: ImportMode::Hardlink,
        remote_download_prefix: Some("/remote/downloads".into()),
        local_download_prefix: Some(dl_dir.clone()),
        languages: LanguageConfig::default(),
    };

    // Verify path mapping and filename helpers
    assert_eq!(
        map_download_path(&media_cfg, "/remote/downloads/foo"),
        dl_dir.join("foo")
    );
    assert_eq!(
        sanitize_filename("Spider-Man: No Way Home?"),
        "Spider-Man No Way Home"
    );
    assert_eq!(parse_season_episode("Show.S02E05.1080p.mkv"), Some((2, 5)));
    assert_eq!(parse_season_episode("Show.1x03.720p.mp4"), Some((1, 3)));

    let pool = db::connect_in_memory().await.unwrap();
    let user = users::create_user(&pool, "a@b.c", "admin", "hash", "admin", true, true)
        .await
        .unwrap();

    // --- Movie import ---
    let movie = media::upsert_movie(
        &pool,
        &media::UpsertMovie {
            tmdb_id: 603,
            imdb_id: Some("tt0133093".into()),
            title: "The Matrix".into(),
            original_title: None,
            original_language: Some("en".into()),
            overview: String::new(),
            release_date: Some("1999-03-31".into()),
            year: Some(1999),
            poster_path: None,
            backdrop_path: None,
            runtime_minutes: Some(136),
        },
    )
    .await
    .unwrap();

    let movie_req = db_requests::create_request(
        &pool,
        user.id,
        "movie",
        603,
        Some(movie.id),
        None,
        None,
        "downloading",
        None,
    )
    .await
    .unwrap();

    let movie_dl_folder = dl_dir.join("The.Matrix.1999.1080p");
    fs::create_dir_all(&movie_dl_folder).unwrap();
    fs::write(
        movie_dl_folder.join("The.Matrix.1999.1080p.mkv"),
        vec![0u8; 2048],
    )
    .unwrap();
    fs::write(
        movie_dl_folder.join("The.Matrix.1999.1080p.en.srt"),
        b"1\n00:00:01,000 --> 00:00:02,000\nWake up",
    )
    .unwrap();
    fs::write(movie_dl_folder.join("sample.mkv"), vec![0u8; 4096]).unwrap();

    let dl = downloads::create_download(
        &pool,
        &downloads::NewDownload {
            media_type: "movie".into(),
            movie_id: Some(movie.id),
            tv_show_id: None,
            season_number: None,
            episode_number: None,
            request_id: Some(movie_req.id),
            title: "The.Matrix.1999.1080p".into(),
            indexer_name: "Test".into(),
            info_hash: Some("abc".into()),
            download_url: "magnet:?xt=urn:btih:abc".into(),
            size_bytes: 2048,
        },
    )
    .await
    .unwrap();
    downloads::update_progress(
        &pool,
        dl.id,
        Some("abc"),
        "uploading",
        1.0,
        Some("/remote/downloads/The.Matrix.1999.1080p"),
        "completed",
    )
    .await
    .unwrap();

    let dl_ready = downloads::find_by_id(&pool, dl.id).await.unwrap().unwrap();
    let summary = import_download_with_min_bytes(&pool, &media_cfg, &dl_ready, 100)
        .await
        .unwrap();
    assert_eq!(summary.files_imported, 1);

    let expected_movie = movies_dir.join("The Matrix (1999)/The Matrix (1999).mkv");
    let expected_sub = movies_dir.join("The Matrix (1999)/The Matrix (1999).en.srt");
    assert!(expected_movie.exists());
    assert!(expected_sub.exists());

    let movie_after = media::find_movie_by_id(&pool, movie.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(movie_after.status, "available");
    let req_after = db_requests::find_by_id(&pool, movie_req.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(req_after.status, "available");

    // --- TV season pack import ---
    let show = media::upsert_tv_show(
        &pool,
        &media::UpsertTvShow {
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
    let season = media::upsert_season(
        &pool,
        &media::UpsertSeason {
            tv_show_id: show.id,
            season_number: 1,
            name: "Season 1".into(),
            overview: String::new(),
            poster_path: None,
            air_date: None,
            episode_count: 2,
            monitored: true,
        },
    )
    .await
    .unwrap();
    for (ep_num, ep_title) in [(1, "Good News About Hell"), (2, "Half Loop")] {
        media::upsert_episode(
            &pool,
            &media::UpsertEpisode {
                tv_show_id: show.id,
                season_id: season.id,
                season_number: 1,
                episode_number: ep_num,
                title: ep_title.into(),
                overview: String::new(),
                air_date: None,
                still_path: None,
                monitored: true,
            },
        )
        .await
        .unwrap();
    }

    let tv_pack_dir = dl_dir.join("Severance.S01.1080p");
    fs::create_dir_all(&tv_pack_dir).unwrap();
    fs::write(
        tv_pack_dir.join("Severance.S01E01.1080p.mkv"),
        vec![0u8; 2048],
    )
    .unwrap();
    fs::write(
        tv_pack_dir.join("Severance.S01E02.1080p.mkv"),
        vec![0u8; 2048],
    )
    .unwrap();

    let tv_dl = downloads::create_download(
        &pool,
        &downloads::NewDownload {
            media_type: "tv".into(),
            movie_id: None,
            tv_show_id: Some(show.id),
            season_number: Some(1),
            episode_number: None,
            request_id: None,
            title: "Severance.S01.1080p".into(),
            indexer_name: "Test".into(),
            info_hash: Some("def".into()),
            download_url: "magnet:?xt=urn:btih:def".into(),
            size_bytes: 4096,
        },
    )
    .await
    .unwrap();
    downloads::update_progress(
        &pool,
        tv_dl.id,
        Some("def"),
        "uploading",
        1.0,
        Some(tv_pack_dir.to_str().unwrap()),
        "completed",
    )
    .await
    .unwrap();

    let tv_dl_ready = downloads::find_by_id(&pool, tv_dl.id)
        .await
        .unwrap()
        .unwrap();
    let tv_summary = import_download_with_min_bytes(&pool, &media_cfg, &tv_dl_ready, 100)
        .await
        .unwrap();
    assert_eq!(tv_summary.files_imported, 2);
    assert!(
        tv_dir
            .join("Severance (2022)/Season 01/Severance - S01E01 - Good News About Hell.mkv")
            .exists()
    );
    assert!(
        tv_dir
            .join("Severance (2022)/Season 01/Severance - S01E02 - Half Loop.mkv")
            .exists()
    );

    let show_after = media::find_tv_show_by_id(&pool, show.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(show_after.status, "available");

    // Library scan helper works cleanly on existing folders
    let scan = scan_libraries(&pool, &media_cfg).await.unwrap();
    assert_eq!(scan.movies_matched, 0); // already available
}

#[test]
fn scorer_distinguishes_individual_episodes_from_season_packs() {
    let cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    let mk = |guid: &str, title: &str, seeds: i64| ProwlarrRelease {
        guid: guid.into(),
        title: title.into(),
        indexer: "TestIdx".into(),
        indexer_id: 1,
        size: 1_500_000_000,
        seeders: Some(seeds),
        leechers: Some(2),
        protocol: "torrent".into(),
        download_url: Some(format!("https://idx/{guid}.torrent")),
        magnet_url: None,
        info_hash: None,
        info_url: None,
        publish_date: None,
        indexer_flags: vec![],
    };

    let releases = vec![
        mk("pack-s1", "Severance.S01.1080p.WEB-DL.x265", 100),
        mk("ep-s1e2", "Severance.S01E02.1080p.WEB-DL.x265", 40),
        mk("ep-s1e3", "Severance.S01E03.1080p.WEB-DL.x265", 80),
        mk("pack-s2", "Severance.S02.1080p.WEB-DL.x265", 120),
    ];

    // Individual episode target picks S01E02 over S01 pack and rejects S01E03 / S02
    let ep_scored = score_releases_for_target(
        releases.clone(),
        &cfg.indexers,
        ReleaseTarget::TvEpisode {
            season: 1,
            episode: 2,
        },
    );
    let ep_best = pick_best_release(&ep_scored).unwrap();
    assert_eq!(ep_best.release.guid, "ep-s1e2");
    assert!(
        ep_scored
            .iter()
            .find(|r| r.release.guid == "ep-s1e3")
            .unwrap()
            .rejected
    );
    assert!(
        ep_scored
            .iter()
            .find(|r| r.release.guid == "pack-s2")
            .unwrap()
            .rejected
    );

    // Whole season target picks S01 pack over S01E02 and rejects S02 pack
    let season_scored =
        score_releases_for_target(releases, &cfg.indexers, ReleaseTarget::TvSeason(1));
    let season_best = pick_best_release(&season_scored).unwrap();
    assert_eq!(season_best.release.guid, "pack-s1");
    assert!(
        season_scored
            .iter()
            .find(|r| r.release.guid == "pack-s2")
            .unwrap()
            .rejected
    );
}

#[tokio::test]
async fn individual_episode_request_monitors_only_requested_episode_and_completes() {
    let tmp = TempDir::new().unwrap();
    let dl_dir = tmp.path().join("downloads");
    let tv_dir = tmp.path().join("tv");
    fs::create_dir_all(&dl_dir).unwrap();

    let tmdb_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/tv/95396"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 95396,
            "name": "Severance",
            "overview": "Work-life balance taken literally.",
            "first_air_date": "2022-02-18",
            "number_of_seasons": 1,
            "seasons": [
                { "season_number": 1, "name": "Season 1", "episode_count": 2 }
            ]
        })))
        .mount(&tmdb_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/tv/95396/season/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "season_number": 1,
            "name": "Season 1",
            "episodes": [
                { "season_number": 1, "episode_number": 1, "name": "Good News About Hell" },
                { "season_number": 1, "episode_number": 2, "name": "Half Loop" }
            ]
        })))
        .mount(&tmdb_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.metadata.tmdb.base_url = tmdb_server.uri();
    cfg.metadata.tmdb.api_key = "test-key".into();
    cfg.indexers.prowlarr.api_key = String::new();
    cfg.media.tv_directory = tv_dir.clone();
    cfg.media.download_directory = dl_dir.clone();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg.clone(), pool.clone()).unwrap();

    let admin = register_user(&state, "admin@test.local", "admin", "supersecret1", false)
        .await
        .unwrap();

    // Request ONLY S01E02 (not the whole season)
    let req = requests::request_tv_episodes(
        &state,
        &admin,
        95396,
        vec![EpisodeRef {
            season: 1,
            episode: 2,
        }],
        Some("Just episode 2".into()),
    )
    .await
    .unwrap();

    assert!(req.parsed_seasons().is_empty());
    assert_eq!(
        req.parsed_episodes(),
        vec![EpisodeRef {
            season: 1,
            episode: 2
        }]
    );

    let show = media::find_tv_show_by_tmdb(&pool, 95396)
        .await
        .unwrap()
        .unwrap();
    let eps = media::list_episodes(&pool, show.id).await.unwrap();
    assert_eq!(eps.len(), 2);
    // S01E01 stays unmonitored; S01E02 is monitored/wanted
    assert!(!eps[0].monitored);
    assert_eq!(eps[0].status, "unmonitored");
    assert!(eps[1].monitored);
    assert_eq!(eps[1].status, "wanted");

    // Simulate single-episode download completing and importing
    let ep_file = dl_dir.join("Severance.S01E02.1080p.WEB-DL.mkv");
    fs::write(&ep_file, vec![0u8; 2048]).unwrap();

    let dl = downloads::create_download(
        &pool,
        &downloads::NewDownload {
            media_type: "tv".into(),
            movie_id: None,
            tv_show_id: Some(show.id),
            season_number: Some(1),
            episode_number: Some(2),
            request_id: Some(req.id),
            title: "Severance.S01E02.1080p.WEB-DL".into(),
            indexer_name: "Test".into(),
            info_hash: Some("ep2hash".into()),
            download_url: "magnet:?xt=urn:btih:ep2hash".into(),
            size_bytes: 2048,
        },
    )
    .await
    .unwrap();
    downloads::update_progress(
        &pool,
        dl.id,
        Some("ep2hash"),
        "uploading",
        1.0,
        Some(ep_file.to_str().unwrap()),
        "completed",
    )
    .await
    .unwrap();

    let dl_ready = downloads::find_by_id(&pool, dl.id).await.unwrap().unwrap();
    let summary = import_download_with_min_bytes(&pool, &cfg.media, &dl_ready, 100)
        .await
        .unwrap();
    assert_eq!(summary.files_imported, 1);
    assert!(
        tv_dir
            .join("Severance (2022)/Season 01/Severance - S01E02 - Half Loop.mkv")
            .exists()
    );

    // The individual episode request is now `available`!
    let req_after = db_requests::find_by_id(&pool, req.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(req_after.status, "available");
}

#[tokio::test]
async fn prowlarr_resolve_download_handles_magnet_redirect_torrent_file_and_sso_html() {
    let prowlarr_server = MockServer::start().await;
    let qbit_server = MockServer::start().await;

    // 1. Prowlarr /7/download redirecting to a magnet URI (e.g. YTS / public indexers)
    Mock::given(method("GET"))
        .and(path("/7/download"))
        .and(header("x-api-key", "test-prowlarr-key"))
        .respond_with(ResponseTemplate::new(302).insert_header(
            "Location",
            "magnet:?xt=urn:btih:198f19430f3c0418ca5164158c1f988d0329403a&dn=Un+Chien+Andalou",
        ))
        .mount(&prowlarr_server)
        .await;

    // 2. Prowlarr /8/download returning raw bencoded .torrent bytes
    let fake_torrent = b"d8:announce25:http://tracker.test/annce4:infod4:name4:teste4:size1:0ee";
    Mock::given(method("GET"))
        .and(path("/8/download"))
        .and(header("x-api-key", "test-prowlarr-key"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Content-Type", "application/x-bittorrent")
                .set_body_bytes(fake_torrent.as_slice()),
        )
        .mount(&prowlarr_server)
        .await;

    // 3. Prowlarr /9/download intercepted by an SSO login page
    Mock::given(method("GET"))
        .and(path("/9/download"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Content-Type", "text/html; charset=utf-8")
                .set_body_string("<!doctype html><html><body>Authelia Login</body></html>"),
        )
        .mount(&prowlarr_server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&qbit_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.indexers.prowlarr.url = prowlarr_server.uri();
    cfg.indexers.prowlarr.api_key = "test-prowlarr-key".into();
    cfg.downloads.qbittorrent.url = qbit_server.uri();

    let prowlarr = ProwlarrClient::new(cfg.indexers.prowlarr).unwrap();
    let qbit = QbittorrentClient::new(cfg.downloads.qbittorrent).unwrap();

    let mag_payload = prowlarr
        .resolve_download(
            &format!("{}/7/download?apikey=secret", prowlarr_server.uri()),
            "Un Chien Andalou",
        )
        .await
        .unwrap();
    assert_eq!(
        mag_payload,
        TorrentPayload::Magnet(
            "magnet:?xt=urn:btih:198f19430f3c0418ca5164158c1f988d0329403a&dn=Un+Chien+Andalou"
                .into()
        )
    );

    let file_payload = prowlarr
        .resolve_download(
            &format!("{}/8/download", prowlarr_server.uri()),
            "Un Chien Andalou",
        )
        .await
        .unwrap();
    match file_payload {
        TorrentPayload::TorrentFile { filename, bytes } => {
            assert_eq!(filename, "Un Chien Andalou.torrent");
            assert_eq!(bytes, fake_torrent);
            qbit.add_torrent_file(&filename, &bytes, "mediarr-movies", "mediarr-8")
                .await
                .expect("multipart .torrent upload should succeed");
        }
        other => panic!("expected TorrentFile, got {other:?}"),
    }

    let html_err = prowlarr
        .resolve_download(
            &format!("{}/9/download", prowlarr_server.uri()),
            "Blocked Release",
        )
        .await
        .unwrap_err();
    assert!(
        html_err
            .to_string()
            .contains("HTML instead of a .torrent file"),
        "expected HTML diagnostic, got: {html_err}"
    );
}

#[tokio::test]
async fn worker_marks_missing_qbittorrent_download_as_failed_and_reconciles_movie() {
    let qbit_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v2/torrents/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
        .mount(&qbit_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.downloads.qbittorrent.url = qbit_server.uri();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();

    let user = users::create_user(&pool, "a@b.c", "admin", "hash", "admin", true, true)
        .await
        .unwrap();
    let movie = media::upsert_movie(
        &pool,
        &media::UpsertMovie {
            tmdb_id: 626,
            imdb_id: Some("tt0020530".into()),
            title: "Un Chien Andalou".into(),
            original_title: None,
            original_language: Some("fr".into()),
            overview: String::new(),
            release_date: Some("1929-06-06".into()),
            year: Some(1929),
            poster_path: None,
            backdrop_path: None,
            runtime_minutes: Some(16),
        },
    )
    .await
    .unwrap();
    media::update_movie_status(&pool, movie.id, "downloading", None)
        .await
        .unwrap();

    let req = db_requests::create_request(
        &pool,
        user.id,
        "movie",
        626,
        Some(movie.id),
        None,
        None,
        "downloading",
        None,
    )
    .await
    .unwrap();

    let dl = downloads::create_download(
        &pool,
        &downloads::NewDownload {
            media_type: "movie".into(),
            movie_id: Some(movie.id),
            tv_show_id: None,
            season_number: None,
            episode_number: None,
            request_id: Some(req.id),
            title: "Un chien andalou (1929) 1080p".into(),
            indexer_name: "YTS".into(),
            info_hash: Some("198f19430f3c0418ca5164158c1f988d0329403a".into()),
            download_url: "https://prow.example/7/download".into(),
            size_bytes: 250_000_000,
        },
    )
    .await
    .unwrap();
    downloads::update_status(&pool, dl.id, "downloading", None)
        .await
        .unwrap();

    // With 0s grace period, worker marks the missing torrent failed and reconciles movie & request
    worker::sync_downloads_once_with_grace(&state, 0)
        .await
        .unwrap();

    let dl_after = downloads::find_by_id(&pool, dl.id).await.unwrap().unwrap();
    assert_eq!(dl_after.status, "failed");
    assert!(
        dl_after
            .error_message
            .as_deref()
            .unwrap_or("")
            .contains("Torrent not found in qBittorrent")
    );

    let movie_after = media::find_movie_by_id(&pool, movie.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(movie_after.status, "failed");

    let req_after = db_requests::find_by_id(&pool, req.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(req_after.status, "failed");
}

#[tokio::test]
async fn cancel_request_cleans_up_orphaned_media_but_preserves_available_items() {
    let cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();

    let admin = users::create_user(&pool, "a@b.c", "admin", "hash", "admin", true, true)
        .await
        .unwrap();

    // 1. Orphaned TV show (requested, no downloads/files) is deleted when its sole request is cancelled
    let show = media::upsert_tv_show(
        &pool,
        &media::UpsertTvShow {
            tmdb_id: 124364,
            imdb_id: None,
            title: "FROM".into(),
            original_name: None,
            original_language: Some("en".into()),
            overview: String::new(),
            first_air_date: Some("2022-02-20".into()),
            year: Some(2022),
            poster_path: None,
            backdrop_path: None,
            show_status: None,
        },
    )
    .await
    .unwrap();
    let season = media::upsert_season(
        &pool,
        &media::UpsertSeason {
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
    media::upsert_episode(
        &pool,
        &media::UpsertEpisode {
            tv_show_id: show.id,
            season_id: season.id,
            season_number: 1,
            episode_number: 1,
            title: "Pilot".into(),
            overview: String::new(),
            air_date: None,
            still_path: None,
            monitored: true,
        },
    )
    .await
    .unwrap();

    let tv_req = db_requests::create_request(
        &pool,
        admin.id,
        "tv",
        124364,
        None,
        Some(show.id),
        Some(&[1]),
        "pending",
        None,
    )
    .await
    .unwrap();

    requests::cancel_request(&state, &admin, tv_req.id)
        .await
        .unwrap();
    assert!(
        media::find_tv_show_by_id(&pool, show.id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        media::list_seasons(&pool, show.id)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        media::list_episodes(&pool, show.id)
            .await
            .unwrap()
            .is_empty()
    );

    // 2. Available movie is preserved even when its request is deleted
    let movie = media::upsert_movie(
        &pool,
        &media::UpsertMovie {
            tmdb_id: 626,
            imdb_id: None,
            title: "Un Chien Andalou".into(),
            original_title: None,
            original_language: Some("fr".into()),
            overview: String::new(),
            release_date: Some("1929-06-06".into()),
            year: Some(1929),
            poster_path: None,
            backdrop_path: None,
            runtime_minutes: Some(16),
        },
    )
    .await
    .unwrap();
    media::update_movie_status(
        &pool,
        movie.id,
        "available",
        Some("/movies/Un Chien Andalou.mp4"),
    )
    .await
    .unwrap();

    let movie_req = db_requests::create_request(
        &pool,
        admin.id,
        "movie",
        626,
        Some(movie.id),
        None,
        None,
        "available",
        None,
    )
    .await
    .unwrap();

    requests::cancel_request(&state, &admin, movie_req.id)
        .await
        .unwrap();
    assert!(
        media::find_movie_by_id(&pool, movie.id)
            .await
            .unwrap()
            .is_some()
    );
}

#[test]
fn scorer_handles_multi_season_packs_spaced_codecs_and_title_mismatch() {
    let cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();

    // 1. Space-separated H 264 / H 265 codec detection
    let h264_spaced = parse_release_title(
        "Smiling Friends S01E01 Desmonds Big Day Out 1080p AMZN WEB-DL DDP5 1 H 264-Kitsune",
    );
    assert_eq!(h264_spaced.codec.as_deref(), Some("H264"));
    assert_eq!(h264_spaced.season, Some(1));
    assert_eq!(h264_spaced.episode, Some(1));
    assert!(!h264_spaced.is_multi_season);

    let h265_spaced = parse_release_title("Show S01E02 1080p WEB-DL H 265-GRP");
    assert_eq!(h265_spaced.codec.as_deref(), Some("HEVC"));

    // 2. Multi-season pack detection (`S01 S03`, `S01-S03`, `Complete Series`)
    let multi_space = parse_release_title(
        "Smiling Friends (2020) S01 S03 (1080p Mixed x265 10bit EAC3 5.1 Celdra) [QxR]",
    );
    assert!(multi_space.is_season_pack);
    assert!(multi_space.is_multi_season);
    assert_eq!(multi_space.season, Some(1));
    assert_eq!(multi_space.season_end, Some(3));

    let multi_range = parse_release_title("Smiling.Friends.S01-S03.1080p.WEB-DL.x264");
    assert!(multi_range.is_multi_season);
    assert_eq!(multi_range.season, Some(1));
    assert_eq!(multi_range.season_end, Some(3));

    let complete_series = parse_release_title("Smiling Friends Complete Series 1080p WEB-DL");
    assert!(complete_series.is_multi_season);
    assert!(complete_series.is_season_pack);

    let single_s1 = parse_release_title("Smiling.Friends.S01.COMPLETE.720p.WEBRip.x264-GalaxyTV");
    assert!(single_s1.is_season_pack);
    assert!(!single_s1.is_multi_season);
    assert_eq!(single_s1.season, Some(1));

    let mk = |guid: &str, title: &str, seeds: i64| ProwlarrRelease {
        guid: guid.into(),
        title: title.into(),
        indexer: "TestIdx".into(),
        indexer_id: 1,
        size: 1_000_000_000,
        seeders: Some(seeds),
        leechers: Some(1),
        protocol: "torrent".into(),
        download_url: Some(format!("https://idx/{guid}.torrent")),
        magnet_url: None,
        info_hash: None,
        info_url: None,
        publish_date: None,
        indexer_flags: vec![],
    };

    // Single-season S01 pack outranks higher-seeded multi-season S01 S03 pack
    let s1_scored = score_releases_for_target_with_title(
        vec![
            mk(
                "multi",
                "Smiling Friends (2020) S01 S03 (1080p Mixed x265 10bit EAC3 5.1 Celdra) [QxR]",
                200,
            ),
            mk("s1-only", "Smiling Friends S01 1080p WEBRip x265", 80),
        ],
        &cfg.indexers,
        ReleaseTarget::TvSeason(1),
        Some("Smiling Friends"),
    );
    assert_eq!(
        pick_best_release(&s1_scored).unwrap().release.guid,
        "s1-only"
    );
    assert!(s1_scored[0].score > s1_scored[1].score);

    // Multi-season S01-S03 pack is rejected when searching Season 4
    let s4_scored = score_releases_for_target_with_title(
        vec![mk(
            "multi",
            "Smiling Friends (2020) S01 S03 1080p x265",
            200,
        )],
        &cfg.indexers,
        ReleaseTarget::TvSeason(4),
        Some("Smiling Friends"),
    );
    assert!(s4_scored[0].rejected);

    // 3. Unrelated show title (`A Killer Among Friends`) is rejected for `Smiling Friends`
    let ep_scored = score_releases_for_target_with_title(
        vec![
            mk(
                "wrong-show",
                "A Killer Among Friends S01E02 Your Smiles and Your Lies 1080p AMZN WEB-DL H 264",
                500,
            ),
            mk(
                "right-show",
                "Smiling Friends S01E02 Mr Frog 1080p AMZN WEB-DL DDP5 1 H 264-Kitsune",
                25,
            ),
        ],
        &cfg.indexers,
        ReleaseTarget::TvEpisode {
            season: 1,
            episode: 2,
        },
        Some("Smiling Friends"),
    );
    assert_eq!(
        pick_best_release(&ep_scored).unwrap().release.guid,
        "right-show"
    );
    assert!(
        ep_scored
            .iter()
            .find(|r| r.release.guid == "wrong-show")
            .unwrap()
            .rejected
    );
}

#[tokio::test]
async fn declining_or_canceling_tv_request_reconciles_unmonitored_episodes() {
    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.indexers.prowlarr.api_key = String::new();
    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();

    let admin = users::create_user(&pool, "a@test.local", "admin", "hash", "admin", true, true)
        .await
        .unwrap();
    let member = users::create_user(
        &pool,
        "m@test.local",
        "member",
        "hash",
        "user",
        false,
        false,
    )
    .await
    .unwrap();

    let show = media::upsert_tv_show(
        &pool,
        &media::UpsertTvShow {
            tmdb_id: 126506,
            imdb_id: None,
            title: "Smiling Friends".into(),
            original_name: None,
            original_language: Some("en".into()),
            overview: String::new(),
            first_air_date: Some("2020-04-01".into()),
            year: Some(2020),
            poster_path: None,
            backdrop_path: None,
            show_status: Some("Returning Series".into()),
        },
    )
    .await
    .unwrap();
    let s2 = media::upsert_season(
        &pool,
        &media::UpsertSeason {
            tv_show_id: show.id,
            season_number: 2,
            name: "Season 2".into(),
            overview: String::new(),
            poster_path: None,
            air_date: None,
            episode_count: 3,
            monitored: true,
        },
    )
    .await
    .unwrap();
    for ep_num in 1..=3 {
        media::upsert_episode(
            &pool,
            &media::UpsertEpisode {
                tv_show_id: show.id,
                season_id: s2.id,
                season_number: 2,
                episode_number: ep_num,
                title: format!("Ep {ep_num}"),
                overview: String::new(),
                air_date: None,
                still_path: None,
                monitored: true,
            },
        )
        .await
        .unwrap();
    }
    // S02E01 is already available; S02E02 & S02E03 were only wanted because of the pending S02 request
    media::mark_episode_available(&pool, show.id, 2, 1, "/tv/s02e01.mkv")
        .await
        .unwrap();
    let pending_s2 = db_requests::create_request(
        &pool,
        member.id,
        "tv",
        126506,
        None,
        Some(show.id),
        Some(&[2]),
        "pending",
        None,
    )
    .await
    .unwrap();

    requests::decline_request(&state, &admin, pending_s2.id, None)
        .await
        .unwrap();

    let eps = media::list_episodes(&pool, show.id).await.unwrap();
    assert_eq!(eps[0].status, "available");
    assert_eq!(eps[1].status, "unmonitored");
    assert!(!eps[1].monitored);
    assert_eq!(eps[2].status, "unmonitored");
    assert!(!eps[2].monitored);
    let seasons = media::list_seasons(&pool, show.id).await.unwrap();
    assert!(!seasons[0].monitored);
    assert_eq!(seasons[0].status, "partial");
}

#[tokio::test]
async fn season_pack_import_missing_an_episode_reverts_missing_episode_from_downloading() {
    let tmp = TempDir::new().unwrap();
    let dl_dir = tmp.path().join("downloads");
    let tv_dir = tmp.path().join("tv");
    fs::create_dir_all(&dl_dir).unwrap();

    let media_cfg = MediaConfig {
        movie_directory: tmp.path().join("movies"),
        tv_directory: tv_dir.clone(),
        download_directory: dl_dir.clone(),
        import_mode: ImportMode::Hardlink,
        remote_download_prefix: None,
        local_download_prefix: None,
        languages: LanguageConfig::default(),
    };

    let pool = db::connect_in_memory().await.unwrap();
    let show = media::upsert_tv_show(
        &pool,
        &media::UpsertTvShow {
            tmdb_id: 126506,
            imdb_id: None,
            title: "Smiling Friends".into(),
            original_name: None,
            original_language: Some("en".into()),
            overview: String::new(),
            first_air_date: Some("2020-04-01".into()),
            year: Some(2020),
            poster_path: None,
            backdrop_path: None,
            show_status: None,
        },
    )
    .await
    .unwrap();
    let s1 = media::upsert_season(
        &pool,
        &media::UpsertSeason {
            tv_show_id: show.id,
            season_number: 1,
            name: "Season 1".into(),
            overview: String::new(),
            poster_path: None,
            air_date: None,
            episode_count: 3,
            monitored: true,
        },
    )
    .await
    .unwrap();
    for ep_num in 1..=3 {
        media::upsert_episode(
            &pool,
            &media::UpsertEpisode {
                tv_show_id: show.id,
                season_id: s1.id,
                season_number: 1,
                episode_number: ep_num,
                title: format!("Episode {ep_num}"),
                overview: String::new(),
                air_date: None,
                still_path: None,
                monitored: true,
            },
        )
        .await
        .unwrap();
    }
    media::mark_season_episodes_downloading(&pool, show.id, 1, None)
        .await
        .unwrap();

    // Pack only contains S01E01 and S01E02 (omits S01E03)
    let pack_dir = dl_dir.join("Smiling.Friends.S01.720p");
    fs::create_dir_all(&pack_dir).unwrap();
    fs::write(
        pack_dir.join("Smiling.Friends.S01E01.720p.mkv"),
        vec![0u8; 2048],
    )
    .unwrap();
    fs::write(
        pack_dir.join("Smiling.Friends.S01E02.720p.mkv"),
        vec![0u8; 2048],
    )
    .unwrap();

    let dl = downloads::create_download(
        &pool,
        &downloads::NewDownload {
            media_type: "tv".into(),
            movie_id: None,
            tv_show_id: Some(show.id),
            season_number: Some(1),
            episode_number: None,
            request_id: None,
            title: "Smiling.Friends.S01.720p".into(),
            indexer_name: "Test".into(),
            info_hash: Some("packhash".into()),
            download_url: "magnet:?xt=urn:btih:packhash".into(),
            size_bytes: 4096,
        },
    )
    .await
    .unwrap();
    downloads::update_progress(
        &pool,
        dl.id,
        Some("packhash"),
        "uploading",
        1.0,
        Some(pack_dir.to_str().unwrap()),
        "completed",
    )
    .await
    .unwrap();

    let dl_ready = downloads::find_by_id(&pool, dl.id).await.unwrap().unwrap();
    let summary = import_download_with_min_bytes(&pool, &media_cfg, &dl_ready, 100)
        .await
        .unwrap();
    assert_eq!(summary.files_imported, 2);

    let eps = media::list_episodes(&pool, show.id).await.unwrap();
    assert_eq!(eps[0].status, "available");
    assert_eq!(eps[1].status, "available");
    assert_eq!(
        eps[2].status, "wanted",
        "episode omitted from completed season pack should revert from downloading to wanted"
    );
}

#[test]
fn language_detection_distinguishes_castellano_latino_dual_vose_and_ignores_title_words() {
    use mediarr::services::languages::detect_release_audio;

    let cast_dual = detect_release_audio(
        "Dune.Part.Two.2024.1080p.BluRay.DUAL.Castellano.Ingles.x265",
        &["Dune: Part Two"],
    );
    assert!(cast_dual.is_dual);
    assert!(cast_dual.languages.contains(&"es-ES".to_string()));
    assert!(cast_dual.languages.contains(&"en".to_string()));

    let latino = detect_release_audio("Shrek.2001.1080p.WEB-DL.Latino.H264", &["Shrek"]);
    assert_eq!(latino.languages, vec!["es-419".to_string()]);
    assert!(!latino.is_dual, "WEB-DL must not trigger dual audio");

    let vose = detect_release_audio(
        "Parasite.2019.1080p.BluRay.VOSE.SUB.ESP.x265",
        &["Parasite"],
    );
    assert!(vose.is_vose);
    assert!(
        vose.languages.is_empty(),
        "SUB.ESP should be treated as subtitles (VOSE), not a Spanish audio dub"
    );

    // Language words inside the movie's own title must not be misread as foreign dubs
    let title_word = detect_release_audio(
        "The.French.Dispatch.2021.1080p.BluRay.x265-GROUP",
        &["The French Dispatch"],
    );
    assert!(title_word.languages.is_empty());

    let pair = detect_release_audio("Matrix.1999.1080p.BluRay.[Cast+Ing].mkv", &["The Matrix"]);
    assert!(pair.is_dual);
    assert!(pair.languages.contains(&"es-ES".to_string()));
    assert!(pair.languages.contains(&"en".to_string()));
}

#[test]
fn language_scoring_resolves_original_language_prefers_dubs_and_rejects_wrong_dubs() {
    use mediarr::services::languages::LanguagePreference;
    use mediarr::services::scorer::{ReleaseScoringContext, score_releases_with_context};

    let cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();

    let make_rel = |guid: &str, title: &str, seeders: i64| ProwlarrRelease {
        guid: guid.into(),
        title: title.into(),
        indexer: "Idx".into(),
        indexer_id: 1,
        size: 5_000_000_000,
        seeders: Some(seeders),
        leechers: Some(2),
        protocol: "torrent".into(),
        download_url: None,
        magnet_url: Some(format!("magnet:?xt=urn:btih:{guid}")),
        info_hash: Some(guid.into()),
        info_url: None,
        publish_date: None,
        indexer_flags: vec![],
    };

    // 1. Korean original film (Parasite) with default ["original", "es-ES", "en"], prefer_dual_audio=true
    let default_pref = LanguagePreference {
        preferred: vec!["original".into(), "es-ES".into(), "en".into()],
        prefer_dual_audio: true,
        strict: false,
    };
    let parasite_releases = vec![
        make_rel("fr", "Parasite.2019.1080p.BluRay.FRENCH.x265", 200),
        make_rel("lat", "Parasite.2019.1080p.BluRay.Latino.x265", 150),
        make_rel("cast", "Parasite.2019.1080p.BluRay.Castellano.x265", 60),
        make_rel("orig", "Parasite.2019.1080p.BluRay.KOREAN.x265", 40),
        make_rel(
            "dual",
            "Parasite.2019.1080p.BluRay.DUAL.Castellano.Korean.x265",
            30,
        ),
    ];
    let ctx = ReleaseScoringContext {
        accepted_titles: vec!["Parasite"],
        original_language: Some("ko"),
        language_preference: Some(&default_pref),
        blocklist: None,
    };
    let scored =
        score_releases_with_context(parasite_releases, &cfg.indexers, ReleaseTarget::Movie, &ctx);
    assert_eq!(
        pick_best_release(&scored).unwrap().release.guid,
        "dual",
        "Dual Castellano + Original Korean should beat single-audio releases"
    );
    assert!(
        scored
            .iter()
            .find(|r| r.release.guid == "orig")
            .unwrap()
            .score
            > scored
                .iter()
                .find(|r| r.release.guid == "cast")
                .unwrap()
                .score,
        "Original Korean should outrank single-audio Castellano when 'original' is rank 0"
    );
    assert!(
        scored
            .iter()
            .find(|r| r.release.guid == "fr")
            .unwrap()
            .rejected
    );
    assert!(
        scored
            .iter()
            .find(|r| r.release.guid == "lat")
            .unwrap()
            .rejected
    );

    // 2. Per-item override for an English movie (Shrek) preferring Castellano dub first
    let dub_override = LanguagePreference {
        preferred: vec!["es-ES".into(), "original".into()],
        prefer_dual_audio: true,
        strict: false,
    };
    let shrek_releases = vec![
        make_rel("en_unmarked", "Shrek.2001.1080p.BluRay.x265", 100),
        make_rel("es_generic", "Shrek.2001.1080p.BluRay.Spanish.x265", 40),
        make_rel("es_cast", "Shrek.2001.1080p.BluRay.Castellano.x265", 30),
        make_rel("es_lat", "Shrek.2001.1080p.BluRay.Latino.x265", 120),
    ];
    let ctx_dub = ReleaseScoringContext {
        accepted_titles: vec!["Shrek"],
        original_language: Some("en"),
        language_preference: Some(&dub_override),
        blocklist: None,
    };
    let scored_shrek = score_releases_with_context(
        shrek_releases,
        &cfg.indexers,
        ReleaseTarget::Movie,
        &ctx_dub,
    );
    assert_eq!(
        pick_best_release(&scored_shrek).unwrap().release.guid,
        "es_cast"
    );
    assert!(
        !scored_shrek
            .iter()
            .find(|r| r.release.guid == "es_generic")
            .unwrap()
            .rejected
    );
    assert!(
        scored_shrek
            .iter()
            .find(|r| r.release.guid == "es_lat")
            .unwrap()
            .rejected
    );

    // 3. Strict mode vs non-strict fallback when only unmarked original exists and override asks only for es-ES
    let strict_pref = LanguagePreference {
        preferred: vec!["es-ES".into()],
        prefer_dual_audio: true,
        strict: true,
    };
    let fallback_pref = LanguagePreference {
        preferred: vec!["es-ES".into()],
        prefer_dual_audio: true,
        strict: false,
    };
    let unmarked_only = vec![make_rel("unmarked", "Shrek.2001.1080p.BluRay.x265", 50)];
    let strict_res = score_releases_with_context(
        unmarked_only.clone(),
        &cfg.indexers,
        ReleaseTarget::Movie,
        &ReleaseScoringContext {
            accepted_titles: vec!["Shrek"],
            original_language: Some("en"),
            language_preference: Some(&strict_pref),
            blocklist: None,
        },
    );
    assert!(
        pick_best_release(&strict_res).is_none(),
        "strict mode should reject unmarked release"
    );

    let fallback_res = score_releases_with_context(
        unmarked_only,
        &cfg.indexers,
        ReleaseTarget::Movie,
        &ReleaseScoringContext {
            accepted_titles: vec!["Shrek"],
            original_language: Some("en"),
            language_preference: Some(&fallback_pref),
            blocklist: None,
        },
    );
    assert!(
        pick_best_release(&fallback_res).is_some(),
        "non-strict mode should allow unmarked fallback"
    );

    // 4. Localized Spanish title + original English title both match release titles
    let dark_knight = vec![make_rel("dk", "The.Dark.Knight.2008.1080p.BluRay.x265", 50)];
    let localized_res = score_releases_with_context(
        dark_knight,
        &cfg.indexers,
        ReleaseTarget::Movie,
        &ReleaseScoringContext {
            accepted_titles: vec!["El Caballero Oscuro", "The Dark Knight"],
            original_language: Some("en"),
            language_preference: Some(&default_pref),
            blocklist: None,
        },
    );
    assert!(pick_best_release(&localized_res).is_some());
}

#[tokio::test]
async fn per_movie_and_tv_language_overrides_persist_and_drive_auto_grab() {
    use mediarr::services::languages::MediaLanguageOverride;

    let prowlarr = MockServer::start().await;
    let qbit = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "guid": "orig-en",
                "title": "Spirited.Away.2001.1080p.BluRay.JAPANESE.x265",
                "indexer": "Idx",
                "indexerId": 1,
                "size": 4500000000i64,
                "seeders": 120,
                "protocol": "torrent",
                "magnetUrl": "magnet:?xt=urn:btih:111111"
            },
            {
                "guid": "dub-es",
                "title": "Spirited.Away.2001.1080p.BluRay.Castellano.x265",
                "indexer": "Idx",
                "indexerId": 1,
                "size": 4500000000i64,
                "seeders": 30,
                "protocol": "torrent",
                "magnetUrl": "magnet:?xt=urn:btih:222222"
            }
        ])))
        .mount(&prowlarr)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/auth/login"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&qbit)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&qbit)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.indexers.prowlarr.url = prowlarr.uri();
    cfg.indexers.prowlarr.api_key = "prow-key".into();
    cfg.downloads.qbittorrent.url = qbit.uri();
    cfg.media.languages.preferred = vec!["original".into(), "es-ES".into()];

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();

    let movie = media::upsert_movie(
        &pool,
        &media::UpsertMovie {
            tmdb_id: 129,
            imdb_id: Some("tt0245429".into()),
            title: "Spirited Away".into(),
            original_title: Some("千と千尋の神隠し".into()),
            original_language: Some("ja".into()),
            overview: String::new(),
            release_date: Some("2001-07-20".into()),
            year: Some(2001),
            poster_path: None,
            backdrop_path: None,
            runtime_minutes: Some(125),
        },
    )
    .await
    .unwrap();

    // Override this specific movie to prefer Castellano dub over original Japanese
    media::update_movie_language_override(
        &pool,
        movie.id,
        &MediaLanguageOverride {
            preferred: Some(vec!["es-ES".into(), "original".into()]),
            prefer_dual_audio: Some(true),
            strict: Some(false),
        },
    )
    .await
    .unwrap();

    let reloaded = media::find_movie_by_id(&pool, movie.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        reloaded.language_override().preferred,
        Some(vec!["es-ES".to_string(), "original".to_string()])
    );

    let grabbed = requests::auto_grab_movie(&state, &reloaded, None)
        .await
        .unwrap()
        .expect("should auto-grab Castellano release");
    assert!(
        grabbed.title.contains("Castellano"),
        "expected per-movie override to grab Castellano over Japanese, got {}",
        grabbed.title
    );
}

#[test]
fn ntfy_config_validation_checks_required_fields_and_auth() {
    let missing_topic = r#"
[notifications.ntfy]
enabled = true
url = "https://ntfy.sh"
topic = ""
"#;
    assert!(
        Config::parse_str(missing_topic)
            .unwrap_err()
            .to_string()
            .contains("notifications.ntfy.topic")
    );

    let bad_topic = r#"
[notifications.ntfy]
enabled = true
url = "https://ntfy.sh"
topic = "bad/topic"
"#;
    assert!(
        Config::parse_str(bad_topic)
            .unwrap_err()
            .to_string()
            .contains("slashes or whitespace")
    );

    let bad_priority = r#"
[notifications.ntfy]
priority = 6
"#;
    assert!(
        Config::parse_str(bad_priority)
            .unwrap_err()
            .to_string()
            .contains("priority")
    );

    let zero_timeout = r#"
[notifications.ntfy]
timeout_seconds = 0
"#;
    assert!(
        Config::parse_str(zero_timeout)
            .unwrap_err()
            .to_string()
            .contains("timeout_seconds")
    );

    let both_auth = r#"
[notifications.ntfy]
enabled = true
topic = "mediarr"
token = "tk_abc"
username = "alice"
password = "secret"
"#;
    assert!(
        Config::parse_str(both_auth)
            .unwrap_err()
            .to_string()
            .contains("not both")
    );

    let half_basic = r#"
[notifications.ntfy]
enabled = true
topic = "mediarr"
username = "alice"
"#;
    assert!(
        Config::parse_str(half_basic)
            .unwrap_err()
            .to_string()
            .contains("both be set or both be empty")
    );

    let valid_token = r#"
[notifications.ntfy]
enabled = true
url = "https://ntfy.example.com"
topic = "mediarr-alerts"
token = "tk_valid"
priority = 4
tags = ["mediarr"]
"#;
    let parsed = Config::parse_str(valid_token).expect("valid token ntfy config should parse");
    assert!(parsed.notifications.ntfy.enabled);
    assert_eq!(parsed.notifications.ntfy.priority, 4);
    assert!(parsed.notifications.ntfy.events.media_available);

    let valid_basic = r#"
[notifications.ntfy]
enabled = true
url = "https://ntfy.example.com"
topic = "mediarr-alerts"
username = "alice"
password = "secret"
"#;
    Config::parse_str(valid_basic).expect("valid basic auth ntfy config should parse");
}

#[tokio::test]
async fn ntfy_client_sends_json_with_auth_and_checks_health() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/v1/health"))
        .and(header("Authorization", "Bearer tk_secret_token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "healthy": true
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("Authorization", "Bearer tk_secret_token"))
        .and(wiremock::matchers::body_json(serde_json::json!({
            "topic": "mediarr-alerts",
            "title": "Available: Dune (2021)",
            "message": "Imported and ready to watch.",
            "priority": 4,
            "tags": ["popcorn", "mediarr"],
            "click": "https://mediarr.example/movie/438631",
            "attach": "https://image.tmdb.org/t/p/w342/poster.jpg"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "abc123"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.notifications.ntfy.enabled = true;
    cfg.notifications.ntfy.url = server.uri();
    cfg.notifications.ntfy.topic = "mediarr-alerts".into();
    cfg.notifications.ntfy.token = "tk_secret_token".into();
    cfg.notifications.ntfy.priority = 4;
    cfg.notifications.ntfy.tags = vec!["mediarr".into(), "popcorn".into()];

    let client = NtfyClient::new(cfg.notifications.ntfy.clone()).unwrap();
    let debug_str = format!("{client:?}");
    assert!(
        !debug_str.contains("tk_secret_token"),
        "Debug output must never leak token"
    );

    let health = client.health_check().await;
    assert!(health.ok, "expected healthy ntfy: {}", health.message);
    assert!(health.message.contains("mediarr-alerts"));

    client
        .send(NtfyPayload {
            title: "Available: Dune (2021)".into(),
            message: "Imported and ready to watch.".into(),
            priority: None,
            tags: vec!["popcorn".into()],
            click: Some("https://mediarr.example/movie/438631".into()),
            attach: Some("https://image.tmdb.org/t/p/w342/poster.jpg".into()),
        })
        .await
        .expect("ntfy send should succeed");

    // Basic auth and error reporting
    let basic_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("Authorization", "Basic YWxpY2U6c2VjcmV0"))
        .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
            "error": "forbidden"
        })))
        .expect(1)
        .mount(&basic_server)
        .await;

    let mut basic_cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    basic_cfg.notifications.ntfy.enabled = true;
    basic_cfg.notifications.ntfy.url = basic_server.uri();
    basic_cfg.notifications.ntfy.topic = "private-topic".into();
    basic_cfg.notifications.ntfy.username = "alice".into();
    basic_cfg.notifications.ntfy.password = "secret".into();

    let basic_client = NtfyClient::new(basic_cfg.notifications.ntfy).unwrap();
    let err = basic_client
        .send(NtfyPayload {
            title: "Test".into(),
            message: "Body".into(),
            priority: None,
            tags: vec![],
            click: None,
            attach: None,
        })
        .await
        .unwrap_err();
    assert!(err.to_string().contains("403"));
    assert!(err.to_string().contains("forbidden"));

    // Disabled client returns healthy "Disabled" and refuses to send
    let disabled = NtfyClient::new(Default::default()).unwrap();
    assert!(!disabled.is_enabled());
    let disabled_health = disabled.health_check().await;
    assert!(disabled_health.ok);
    assert_eq!(disabled_health.message, "Disabled");
}

#[tokio::test]
async fn ntfy_notifications_fire_across_request_download_and_import_lifecycle() {
    let tmdb = MockServer::start().await;
    let prowlarr = MockServer::start().await;
    let qbit = MockServer::start().await;
    let ntfy = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/movie/438631"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 438631,
            "title": "Dune",
            "original_title": "Dune",
            "original_language": "en",
            "overview": "Desert planet.",
            "release_date": "2021-09-15",
            "poster_path": "/dune.jpg",
            "runtime": 155,
            "external_ids": { "imdb_id": "tt1160419" }
        })))
        .mount(&tmdb)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "guid": "rel-1",
                "title": "Dune.2021.1080p.BluRay.x265-GRP",
                "indexer": "TestTracker",
                "indexerId": 1,
                "size": 5000000000i64,
                "seeders": 42,
                "protocol": "torrent",
                "magnetUrl": "magnet:?xt=urn:btih:abcdef123456"
            }
        ])))
        .mount(&prowlarr)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/auth/login"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&qbit)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&qbit)
        .await;

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "ok"
        })))
        .mount(&ntfy)
        .await;

    let tmp = TempDir::new().unwrap();
    let dl_dir = tmp.path().join("downloads");
    let movie_dir = tmp.path().join("movies");
    fs::create_dir_all(&dl_dir).unwrap();
    fs::create_dir_all(&movie_dir).unwrap();

    // Create a completed video file larger than MIN_VIDEO_BYTES (10 MiB)
    let completed_file = dl_dir.join("Dune.2021.1080p.BluRay.x265.mkv");
    fs::write(&completed_file, vec![0u8; 10 * 1024 * 1024 + 1024]).unwrap();

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.server.base_url = "https://mediarr.local".into();
    cfg.media.movie_directory = movie_dir.clone();
    cfg.media.download_directory = dl_dir.clone();
    cfg.metadata.tmdb.base_url = tmdb.uri();
    cfg.metadata.tmdb.api_key = "tmdb-key".into();
    cfg.indexers.prowlarr.url = prowlarr.uri();
    cfg.indexers.prowlarr.api_key = "prow-key".into();
    cfg.downloads.qbittorrent.url = qbit.uri();
    cfg.notifications.ntfy.enabled = true;
    cfg.notifications.ntfy.url = ntfy.uri();
    cfg.notifications.ntfy.topic = "mediarr-events".into();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg.clone(), pool.clone()).unwrap();

    let admin = register_user(&state, "admin@test.local", "admin", "password123", false)
        .await
        .unwrap();
    let member = register_user(&state, "bob@test.local", "bob", "password123", false)
        .await
        .unwrap();

    // 1. Member requests Dune -> triggers request_created (pending)
    let req = requests::request_movie(&state, &member, 438631, Some("Please!".into()))
        .await
        .unwrap();
    assert_eq!(req.status, "pending");

    // 2. Admin approves + auto-grabs -> triggers request_approved + download_grabbed
    requests::approve_request(&state, &admin, req.id, true)
        .await
        .unwrap();

    // 3. qBittorrent reports completed download -> worker auto-imports -> triggers media_available
    let dl_rows = downloads::list_active(&pool).await.unwrap();
    assert_eq!(dl_rows.len(), 1);
    let dl_tag = dl_rows[0].tag.clone();

    Mock::given(method("GET"))
        .and(path("/api/v2/torrents/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "hash": "abcdef123456",
                "name": "Dune.2021.1080p.BluRay.x265-GRP",
                "state": "uploading",
                "progress": 1.0,
                "save_path": dl_dir.to_string_lossy(),
                "content_path": completed_file.to_string_lossy(),
                "tags": dl_tag
            }
        ])))
        .mount(&qbit)
        .await;

    worker::sync_downloads_once(&state).await.unwrap();

    // 4. Another request declined -> triggers request_declined
    let req2 = db_requests::create_request(
        &pool,
        member.id,
        "movie",
        438631,
        req.movie_id,
        None,
        None,
        "pending",
        None,
    )
    .await
    .unwrap();
    requests::decline_request(&state, &admin, req2.id, Some("Already own it"))
        .await
        .unwrap();

    let received = ntfy.received_requests().await.unwrap();
    let titles: Vec<String> = received
        .iter()
        .map(|r| {
            let v: serde_json::Value = r.body_json().unwrap();
            assert_eq!(v["topic"], "mediarr-events");
            v["title"].as_str().unwrap().to_string()
        })
        .collect();

    assert_eq!(
        titles,
        vec![
            "New Movie Request: Dune (2021)",
            "Request Approved: Dune (2021)",
            "Download Grabbed: Dune (2021)",
            "Available: Dune (2021)",
            "Request Declined: Dune (2021)",
        ]
    );

    // 5. Event toggle disables specific notifications (e.g. request_declined = false)
    let mut muted_cfg = cfg.clone();
    muted_cfg.notifications.ntfy.events.request_declined = false;
    let muted_state = AppState::new(muted_cfg, pool.clone()).unwrap();

    let req3 = db_requests::create_request(
        &pool,
        member.id,
        "movie",
        438631,
        req.movie_id,
        None,
        None,
        "pending",
        None,
    )
    .await
    .unwrap();
    requests::decline_request(&muted_state, &admin, req3.id, None)
        .await
        .unwrap();

    assert_eq!(
        ntfy.received_requests().await.unwrap().len(),
        5,
        "muted request_declined event should not dispatch a notification"
    );

    // 6. Missing torrent after grace period triggers download_failed notification
    let failed_dl = downloads::create_download(
        &pool,
        &downloads::NewDownload {
            media_type: "movie".into(),
            movie_id: req.movie_id,
            tv_show_id: None,
            season_number: None,
            episode_number: None,
            request_id: Some(req.id),
            title: "Dune.2021.BROKEN.TORRENT".into(),
            indexer_name: "TestTracker".into(),
            info_hash: Some("deadbeef".into()),
            download_url: "magnet:?xt=urn:btih:deadbeef".into(),
            size_bytes: 1_000_000_000,
        },
    )
    .await
    .unwrap();
    downloads::update_status(&pool, failed_dl.id, "downloading", None)
        .await
        .unwrap();

    worker::sync_downloads_once_with_grace(&state, 0)
        .await
        .unwrap();

    let all_received = ntfy.received_requests().await.unwrap();
    assert_eq!(all_received.len(), 6);
    let last: serde_json::Value = all_received.last().unwrap().body_json().unwrap();
    assert_eq!(last["title"], "Download Failed: Dune (2021)");
    assert!(
        last["message"]
            .as_str()
            .unwrap()
            .contains("Dune.2021.BROKEN.TORRENT")
    );
}

#[test]
fn config_validates_jellyfin_settings() {
    let zero_timeout = r#"
[notifications.jellyfin]
timeout_seconds = 0
"#;
    assert!(
        Config::parse_str(zero_timeout)
            .unwrap_err()
            .to_string()
            .contains("timeout_seconds")
    );

    let missing_url = r#"
[notifications.jellyfin]
enabled = true
url = "   "
api_key = "jf_key"
"#;
    assert!(
        Config::parse_str(missing_url)
            .unwrap_err()
            .to_string()
            .contains("notifications.jellyfin.url")
    );

    let missing_key = r#"
[notifications.jellyfin]
enabled = true
url = "http://jellyfin.local:8096"
api_key = ""
"#;
    assert!(
        Config::parse_str(missing_key)
            .unwrap_err()
            .to_string()
            .contains("notifications.jellyfin.api_key")
    );

    let valid_targeted = r#"
[notifications.jellyfin]
enabled = true
url = "http://jellyfin.local:8096"
api_key = "jf_valid_key"
update_mode = "targeted"
remote_movie_directory = "/media/movies"
remote_tv_directory = "/media/tv"
"#;
    let parsed = Config::parse_str(valid_targeted).expect("valid targeted jellyfin config");
    assert!(parsed.notifications.jellyfin.enabled);
    assert_eq!(
        parsed.notifications.jellyfin.update_mode,
        JellyfinUpdateMode::Targeted
    );
    assert_eq!(
        parsed
            .notifications
            .jellyfin
            .remote_movie_directory
            .as_deref()
            .and_then(|p| p.to_str()),
        Some("/media/movies")
    );

    let valid_full = r#"
[notifications.jellyfin]
enabled = true
url = "http://jellyfin.local:8096"
api_key = "jf_valid_key"
update_mode = "full"
"#;
    let parsed_full = Config::parse_str(valid_full).expect("valid full jellyfin config");
    assert_eq!(
        parsed_full.notifications.jellyfin.update_mode,
        JellyfinUpdateMode::Full
    );
}

#[tokio::test]
async fn jellyfin_client_notifies_targeted_paths_full_refresh_and_checks_health() {
    let server = MockServer::start().await;
    let expected_auth = "MediaBrowser Client=\"Mediarr\", Device=\"Mediarr\", DeviceId=\"mediarr\", Version=\"0.1\", Token=\"jf_secret_key\"";

    Mock::given(method("GET"))
        .and(path("/System/Info"))
        .and(header_exists("Authorization"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "ServerName": "Home Jellyfin",
            "Version": "10.10.6"
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/Library/Media/Updated"))
        .and(header_exists("Authorization"))
        .and(wiremock::matchers::body_json(serde_json::json!({
            "Updates": [
                {
                    "Path": "/media/movies/Dune (2021)/Dune (2021).mkv",
                    "UpdateType": "Created"
                }
            ]
        })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/Library/Refresh"))
        .and(header_exists("Authorization"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.media.movie_directory = "/local/movies".into();
    cfg.notifications.jellyfin.enabled = true;
    cfg.notifications.jellyfin.url = server.uri();
    cfg.notifications.jellyfin.api_key = "jf_secret_key".into();
    cfg.notifications.jellyfin.update_mode = JellyfinUpdateMode::Targeted;
    cfg.notifications.jellyfin.remote_movie_directory = Some("/media/movies".into());

    let client = JellyfinClient::new(cfg.notifications.jellyfin.clone()).unwrap();
    let debug_str = format!("{client:?}");
    assert!(
        !debug_str.contains("jf_secret_key"),
        "Debug output must never leak Jellyfin API key"
    );

    let health = client.health_check().await;
    assert!(health.ok, "expected healthy Jellyfin: {}", health.message);
    assert_eq!(health.message, "Connected (Home Jellyfin v10.10.6)");

    client
        .notify_imported(
            &cfg.media,
            "movie",
            &[
                "/local/movies/Dune (2021)/Dune (2021).mkv".into(),
                "/local/movies/Dune (2021)/Dune (2021).mkv".into(),
            ],
        )
        .await
        .expect("targeted Jellyfin update should succeed");

    let mut full_cfg = cfg.notifications.jellyfin.clone();
    full_cfg.update_mode = JellyfinUpdateMode::Full;
    let full_client = JellyfinClient::new(full_cfg).unwrap();
    full_client
        .notify_imported(
            &cfg.media,
            "movie",
            &["/local/movies/Dune (2021)/Dune (2021).mkv".into()],
        )
        .await
        .expect("full Jellyfin refresh should succeed");

    let recorded = server.received_requests().await.unwrap();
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

    // Unauthorized API key reports unhealthy without leaking secret
    let unauth_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/System/Info"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&unauth_server)
        .await;
    let mut bad_cfg = cfg.notifications.jellyfin.clone();
    bad_cfg.url = unauth_server.uri();
    let bad_client = JellyfinClient::new(bad_cfg).unwrap();
    let bad_health = bad_client.health_check().await;
    assert!(!bad_health.ok);
    assert!(bad_health.message.contains("Unauthorized"));
    assert!(!bad_health.message.contains("jf_secret_key"));

    // Disabled client returns healthy "Disabled" and refuses requests
    let disabled = JellyfinClient::new(Default::default()).unwrap();
    assert!(!disabled.is_enabled());
    let disabled_health = disabled.health_check().await;
    assert!(disabled_health.ok);
    assert_eq!(disabled_health.message, "Disabled");
    assert!(disabled.refresh_library().await.is_err());
}

#[tokio::test]
async fn jellyfin_notified_when_worker_auto_imports_movie_and_tv() {
    let qbit = MockServer::start().await;
    let jellyfin = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/Library/Media/Updated"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&jellyfin)
        .await;

    let tmp = TempDir::new().unwrap();
    let dl_dir = tmp.path().join("downloads");
    let movie_dir = tmp.path().join("movies");
    let tv_dir = tmp.path().join("tv");
    fs::create_dir_all(&dl_dir).unwrap();
    fs::create_dir_all(&movie_dir).unwrap();
    fs::create_dir_all(&tv_dir).unwrap();

    let completed_movie = dl_dir.join("Dune.2021.1080p.BluRay.mkv");
    fs::write(&completed_movie, vec![0u8; 10 * 1024 * 1024 + 1024]).unwrap();

    let completed_tv_dir = dl_dir.join("Severance.S01.1080p");
    fs::create_dir_all(&completed_tv_dir).unwrap();
    fs::write(
        completed_tv_dir.join("Severance.S01E01.1080p.mkv"),
        vec![0u8; 10 * 1024 * 1024 + 1024],
    )
    .unwrap();
    fs::write(
        completed_tv_dir.join("Severance.S01E02.1080p.mkv"),
        vec![0u8; 10 * 1024 * 1024 + 1024],
    )
    .unwrap();

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.media.movie_directory = movie_dir.clone();
    cfg.media.tv_directory = tv_dir.clone();
    cfg.media.download_directory = dl_dir.clone();
    cfg.downloads.qbittorrent.url = qbit.uri();
    cfg.notifications.ntfy.enabled = false;
    cfg.notifications.jellyfin.enabled = true;
    cfg.notifications.jellyfin.url = jellyfin.uri();
    cfg.notifications.jellyfin.api_key = "jf_worker_key".into();
    cfg.notifications.jellyfin.update_mode = JellyfinUpdateMode::Targeted;
    cfg.notifications.jellyfin.remote_movie_directory = Some("/jellyfin/movies".into());
    cfg.notifications.jellyfin.remote_tv_directory = Some("/jellyfin/tv".into());

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();

    let movie = media::upsert_movie(
        &pool,
        &media::UpsertMovie {
            tmdb_id: 438631,
            imdb_id: Some("tt1160419".into()),
            title: "Dune".into(),
            original_title: None,
            original_language: Some("en".into()),
            overview: String::new(),
            release_date: Some("2021-09-15".into()),
            year: Some(2021),
            poster_path: None,
            backdrop_path: None,
            runtime_minutes: Some(155),
        },
    )
    .await
    .unwrap();

    let movie_dl = downloads::create_download(
        &pool,
        &downloads::NewDownload {
            media_type: "movie".into(),
            movie_id: Some(movie.id),
            tv_show_id: None,
            season_number: None,
            episode_number: None,
            request_id: None,
            title: "Dune.2021.1080p.BluRay".into(),
            indexer_name: "Test".into(),
            info_hash: Some("moviehash123".into()),
            download_url: "magnet:?xt=urn:btih:moviehash123".into(),
            size_bytes: 11_000_000,
        },
    )
    .await
    .unwrap();

    let show = media::upsert_tv_show(
        &pool,
        &media::UpsertTvShow {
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
    let season = media::upsert_season(
        &pool,
        &media::UpsertSeason {
            tv_show_id: show.id,
            season_number: 1,
            name: "Season 1".into(),
            overview: String::new(),
            poster_path: None,
            air_date: None,
            episode_count: 2,
            monitored: true,
        },
    )
    .await
    .unwrap();
    for (ep_num, ep_title) in [(1, "Good News About Hell"), (2, "Half Loop")] {
        media::upsert_episode(
            &pool,
            &media::UpsertEpisode {
                tv_show_id: show.id,
                season_id: season.id,
                season_number: 1,
                episode_number: ep_num,
                title: ep_title.into(),
                overview: String::new(),
                air_date: None,
                still_path: None,
                monitored: true,
            },
        )
        .await
        .unwrap();
    }

    let tv_dl = downloads::create_download(
        &pool,
        &downloads::NewDownload {
            media_type: "tv".into(),
            movie_id: None,
            tv_show_id: Some(show.id),
            season_number: Some(1),
            episode_number: None,
            request_id: None,
            title: "Severance.S01.1080p".into(),
            indexer_name: "Test".into(),
            info_hash: Some("tvhash456".into()),
            download_url: "magnet:?xt=urn:btih:tvhash456".into(),
            size_bytes: 22_000_000,
        },
    )
    .await
    .unwrap();

    Mock::given(method("GET"))
        .and(path("/api/v2/torrents/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "hash": "moviehash123",
                "name": "Dune.2021.1080p.BluRay",
                "state": "uploading",
                "progress": 1.0,
                "save_path": dl_dir.to_string_lossy(),
                "content_path": completed_movie.to_string_lossy(),
                "tags": movie_dl.tag
            },
            {
                "hash": "tvhash456",
                "name": "Severance.S01.1080p",
                "state": "uploading",
                "progress": 1.0,
                "save_path": dl_dir.to_string_lossy(),
                "content_path": completed_tv_dir.to_string_lossy(),
                "tags": tv_dl.tag
            }
        ])))
        .mount(&qbit)
        .await;

    worker::sync_downloads_once(&state).await.unwrap();

    let received = jellyfin.received_requests().await.unwrap();
    assert_eq!(
        received.len(),
        2,
        "expected one Jellyfin update per completed download"
    );

    let all_paths: Vec<String> = received
        .iter()
        .flat_map(|req| {
            let v: serde_json::Value = req.body_json().unwrap();
            v["Updates"]
                .as_array()
                .unwrap()
                .iter()
                .map(|u| {
                    assert_eq!(u["UpdateType"], "Created");
                    u["Path"].as_str().unwrap().to_string()
                })
                .collect::<Vec<_>>()
        })
        .collect();

    assert!(
        all_paths.contains(&"/jellyfin/movies/Dune (2021)/Dune (2021).mkv".to_string()),
        "missing movie path in {all_paths:?}"
    );
    assert!(
        all_paths.contains(
            &"/jellyfin/tv/Severance (2022)/Season 01/Severance - S01E01 - Good News About Hell.mkv"
                .to_string()
        ),
        "missing S01E01 path in {all_paths:?}"
    );
    assert!(
        all_paths.contains(
            &"/jellyfin/tv/Severance (2022)/Season 01/Severance - S01E02 - Half Loop.mkv"
                .to_string()
        ),
        "missing S01E02 path in {all_paths:?}"
    );
}

#[test]
fn config_unix_socket_server_and_integrations_validate() {
    // 1. Server UDS with octal string mode ("0660") and omitted host/port
    let cfg = Config::parse_str(
        r#"
[server]
host = ""
port = 0
unix_socket = "/run/mediarr/mediarr.sock"
unix_socket_mode = "0660"
base_url = "https://mediarr.example.com"

[notifications.jellyfin]
enabled = true
url = ""
unix_socket = "/run/jellyfin/jellyfin.sock"
api_key = "jf-key"

[notifications.ntfy]
enabled = true
url = ""
unix_socket = "/run/ntfy/ntfy.sock"
topic = "mediarr"

[auth.oidc]
enabled = true
issuer_url = "https://auth.example.com"
unix_socket = "/run/authelia/authelia.sock"
client_id = "mediarr"

[indexers.prowlarr]
url = "unix:///run/prowlarr/prowlarr.sock"
api_key = "prowlarr-key"

[downloads.qbittorrent]
url = "unix:///run/qbittorrent/qbittorrent.sock"
"#,
    )
    .expect("valid UDS config should parse and validate");

    assert_eq!(
        cfg.server.unix_socket_path().unwrap().to_str().unwrap(),
        "/run/mediarr/mediarr.sock"
    );
    assert_eq!(cfg.server.unix_socket_mode, Some(0o660));
    assert_eq!(
        cfg.server.listen_display(),
        "unix:/run/mediarr/mediarr.sock (mode 0660)"
    );

    // 2. Integer octal mode (0o640) and "0o600" string mode both parse cleanly
    let cfg_int = Config::parse_str(
        r#"
[server]
unix_socket = "/run/mediarr/mediarr.sock"
unix_socket_mode = 0o640
"#,
    )
    .unwrap();
    assert_eq!(cfg_int.server.unix_socket_mode, Some(0o640));

    let cfg_prefixed = Config::parse_str(
        r#"
[server]
unix_socket = "/run/mediarr/mediarr.sock"
unix_socket_mode = "0o600"
"#,
    )
    .unwrap();
    assert_eq!(cfg_prefixed.server.unix_socket_mode, Some(0o600));

    // 3. Invalid octal string or out-of-range mode is rejected
    assert!(
        Config::parse_str(
            r#"
[server]
unix_socket = "/run/mediarr/mediarr.sock"
unix_socket_mode = "0999"
"#
        )
        .is_err()
    );
    let err_range = Config::parse_str(
        r#"
[server]
unix_socket = "/run/mediarr/mediarr.sock"
unix_socket_mode = 0o10000
"#,
    )
    .unwrap_err();
    assert!(err_range.to_string().contains("unix_socket_mode"));

    // 4. Empty unix_socket is rejected
    let err_empty = Config::parse_str(
        r#"
[server]
unix_socket = "   "
"#,
    )
    .unwrap_err();
    assert!(err_empty.to_string().contains("server.unix_socket"));

    // 5. Configuring both unix_socket and unix:// URL is rejected
    let err_both = Config::parse_str(
        r#"
[notifications.jellyfin]
enabled = true
url = "unix:///run/jellyfin/a.sock"
unix_socket = "/run/jellyfin/b.sock"
api_key = "secret"
"#,
    )
    .unwrap_err();
    assert!(err_both.to_string().contains("not both"));

    // 6. OIDC rejects unix:// in issuer_url (must remain external HTTP(S) URL + unix_socket)
    let err_oidc_url = Config::parse_str(
        r#"
[auth.oidc]
enabled = true
issuer_url = "unix:///run/authelia/authelia.sock"
client_id = "mediarr"
"#,
    )
    .unwrap_err();
    assert!(err_oidc_url.to_string().contains("auth.oidc.issuer_url"));
}

#[cfg(unix)]
#[tokio::test]
async fn jellyfin_client_communicates_over_unix_domain_socket() {
    use std::sync::{Arc, Mutex};

    use topcoat::context::{Cx, context};
    use topcoat::router::request::headers;
    use topcoat::router::response::Response;
    use topcoat::router::{Body, Method, OriginPolicy, RouteFn, Router, to_bytes};

    type CapturedJson = Arc<Mutex<Vec<serde_json::Value>>>;

    let tmp = TempDir::new().unwrap();
    let sock_path = tmp.path().join("jellyfin.sock");
    let captured_updates: CapturedJson = Arc::new(Mutex::new(Vec::new()));

    let router = Router::builder()
        .with(OriginPolicy::dangerous_disable())
        .with(captured_updates.clone())
        .route(RouteFn::new(
            Method::GET,
            "/System/Info",
            |cx: &Cx, _body: Body| {
                let auth = headers(cx)
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                Box::pin(async move {
                    assert!(auth.contains("Token=\"jf-uds-key\""));
                    Ok(Response::builder()
                        .header("Content-Type", "application/json")
                        .body(Body::from(
                            r#"{"ServerName":"Local UDS Jellyfin","Version":"10.10.7"}"#,
                        ))?)
                })
            },
        ))
        .route(RouteFn::new(
            Method::POST,
            "/Library/Media/Updated",
            |cx: &Cx, body: Body| {
                let store = context::<CapturedJson>(cx).clone();
                Box::pin(async move {
                    let bytes = to_bytes(body, usize::MAX).await?;
                    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                    store.lock().unwrap().push(json);
                    Ok(Response::builder().status(204).body(Body::empty())?)
                })
            },
        ))
        .route(RouteFn::new(
            Method::GET,
            "/jellyfin/System/Info",
            |_cx: &Cx, _body: Body| {
                Box::pin(async move {
                    Ok(Response::builder()
                        .header("Content-Type", "application/json")
                        .body(Body::from(
                            r#"{"ServerName":"Subpath UDS Jellyfin","Version":"10.10.7"}"#,
                        ))?)
                })
            },
        ))
        .build();

    let (listener, _guard) = mediarr::server::bind_unix_listener(&sock_path, None).unwrap();
    let server = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    // 1. Default URL + unix_socket
    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.notifications.jellyfin.enabled = true;
    cfg.notifications.jellyfin.unix_socket = Some(sock_path.clone());
    cfg.notifications.jellyfin.api_key = "jf-uds-key".into();
    let client = JellyfinClient::new(cfg.notifications.jellyfin.clone()).unwrap();
    assert_eq!(
        client.display_target(),
        format!("unix:{}", sock_path.display())
    );

    let health = client.health_check().await;
    assert!(
        health.ok,
        "expected healthy Jellyfin UDS: {}",
        health.message
    );
    assert!(health.message.contains("Local UDS Jellyfin v10.10.7"));

    let media_cfg = MediaConfig {
        movie_directory: tmp.path().join("movies"),
        ..MediaConfig::default()
    };
    let imported = media_cfg
        .movie_directory
        .join("Dune (2021)/Dune (2021).mkv");
    client
        .notify_imported(&media_cfg, "movie", std::slice::from_ref(&imported))
        .await
        .unwrap();
    {
        let updates = captured_updates.lock().unwrap();
        assert_eq!(updates.len(), 1);
        assert_eq!(
            updates[0]["Updates"][0]["Path"].as_str().unwrap(),
            imported.to_string_lossy()
        );
    }

    // 2. Custom BaseUrl path (/jellyfin) + unix_socket
    let mut subpath_cfg = cfg.notifications.jellyfin.clone();
    subpath_cfg.url = "http://localhost/jellyfin".into();
    let subpath_client = JellyfinClient::new(subpath_cfg).unwrap();
    let sub_health = subpath_client.health_check().await;
    assert!(
        sub_health.ok,
        "expected subpath UDS healthy: {}",
        sub_health.message
    );
    assert!(sub_health.message.contains("Subpath UDS Jellyfin"));

    // 3. url = "unix:///..." shorthand
    let mut url_cfg = cfg.notifications.jellyfin.clone();
    url_cfg.unix_socket = None;
    url_cfg.url = format!("unix://{}", sock_path.display());
    let url_client = JellyfinClient::new(url_cfg).unwrap();
    let url_health = url_client.health_check().await;
    assert!(
        url_health.ok,
        "expected unix:// URL healthy: {}",
        url_health.message
    );

    server.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn ntfy_client_communicates_over_unix_domain_socket() {
    use std::sync::{Arc, Mutex};

    use topcoat::context::{Cx, context};
    use topcoat::router::request::headers;
    use topcoat::router::response::Response;
    use topcoat::router::{Body, Method, OriginPolicy, RouteFn, Router, to_bytes};

    type CapturedHeaders = Arc<Mutex<Vec<(String, String, String)>>>;

    let tmp = TempDir::new().unwrap();
    let sock_path = tmp.path().join("ntfy.sock");
    let captured_headers: CapturedHeaders = Arc::new(Mutex::new(Vec::new()));

    let router = Router::builder()
        .with(OriginPolicy::dangerous_disable())
        .with(captured_headers.clone())
        .route(RouteFn::new(
            Method::GET,
            "/v1/health",
            |cx: &Cx, _body: Body| {
                let auth = headers(cx)
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                Box::pin(async move {
                    assert_eq!(auth, "Bearer tk_uds_test");
                    Ok(Response::builder()
                        .header("Content-Type", "application/json")
                        .body(Body::from(r#"{"healthy":true}"#))?)
                })
            },
        ))
        .route(RouteFn::new(Method::POST, "/", |cx: &Cx, body: Body| {
            let store = context::<CapturedHeaders>(cx).clone();
            let host = headers(cx)
                .get("host")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            let fwd_proto = headers(cx)
                .get("x-forwarded-proto")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            let fwd_host = headers(cx)
                .get("x-forwarded-host")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            Box::pin(async move {
                let bytes = to_bytes(body, usize::MAX).await?;
                let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(json["topic"], "mediarr-uds");
                assert_eq!(json["title"], "Hello UDS");
                store.lock().unwrap().push((host, fwd_proto, fwd_host));
                Ok(Response::builder()
                    .header("Content-Type", "application/json")
                    .body(Body::from(r#"{"id":"ok-1"}"#))?)
            })
        }))
        .build();

    let (listener, _guard) = mediarr::server::bind_unix_listener(&sock_path, None).unwrap();
    let server = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    // 1. Default URL ("https://ntfy.sh") + unix_socket MUST NOT attempt TLS over UDS
    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.notifications.ntfy.enabled = true;
    cfg.notifications.ntfy.unix_socket = Some(sock_path.clone());
    cfg.notifications.ntfy.topic = "mediarr-uds".into();
    cfg.notifications.ntfy.token = "tk_uds_test".into();
    let client = NtfyClient::new(cfg.notifications.ntfy.clone()).unwrap();
    assert_eq!(
        client.display_target(),
        format!("unix:{}", sock_path.display())
    );

    let health = client.health_check().await;
    assert!(health.ok, "expected healthy ntfy UDS: {}", health.message);
    client
        .send(NtfyPayload {
            title: "Hello UDS".into(),
            message: "Sent over Unix socket".into(),
            priority: None,
            tags: vec![],
            click: None,
            attach: None,
        })
        .await
        .unwrap();

    // 2. Custom HTTPS URL + unix_socket downgrades to plain HTTP on socket & sets X-Forwarded-*
    let mut https_cfg = cfg.notifications.ntfy.clone();
    https_cfg.url = "https://ntfy.example.com".into();
    let https_client = NtfyClient::new(https_cfg).unwrap();
    https_client
        .send(NtfyPayload {
            title: "Hello UDS".into(),
            message: "Sent with forwarded headers".into(),
            priority: None,
            tags: vec![],
            click: None,
            attach: None,
        })
        .await
        .unwrap();

    {
        let seen = captured_headers.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0], ("localhost".into(), "".into(), "".into()));
        assert_eq!(
            seen[1],
            (
                "ntfy.example.com".into(),
                "https".into(),
                "ntfy.example.com".into()
            )
        );
    }

    // 3. url = "unix:///..." shorthand
    let mut url_cfg = cfg.notifications.ntfy.clone();
    url_cfg.unix_socket = None;
    url_cfg.url = format!("unix://{}", sock_path.display());
    let url_client = NtfyClient::new(url_cfg).unwrap();
    assert!(url_client.health_check().await.ok);

    server.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn oidc_client_communicates_over_unix_domain_socket_while_preserving_https_browser_redirect()
{
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use mediarr::services::oidc::OidcClient;
    use topcoat::context::Cx;
    use topcoat::router::request::headers;
    use topcoat::router::response::Response;
    use topcoat::router::{Body, Method, OriginPolicy, RouteFn, Router, to_bytes};

    let tmp = TempDir::new().unwrap();
    let sock_path = tmp.path().join("authelia.sock");

    let router = Router::builder()
        .with(OriginPolicy::dangerous_disable())
        .route(RouteFn::new(
            Method::GET,
            "/.well-known/openid-configuration",
            move |cx: &Cx, _body: Body| {
                let host = headers(cx)
                    .get("host")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                let proto = headers(cx)
                    .get("x-forwarded-proto")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                let fwd_host = headers(cx)
                    .get("x-forwarded-host")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                Box::pin(async move {
                    assert_eq!(host, "auth.example.com");
                    assert_eq!(proto, "https");
                    assert_eq!(fwd_host, "auth.example.com");
                    let doc = serde_json::json!({
                        "issuer": "https://auth.example.com",
                        "authorization_endpoint": "https://auth.example.com/api/oidc/authorization",
                        "token_endpoint": "https://auth.example.com/api/oidc/token",
                        "userinfo_endpoint": "https://auth.example.com/api/oidc/userinfo",
                        "end_session_endpoint": "https://auth.example.com/logout"
                    });
                    Ok(Response::builder()
                        .header("Content-Type", "application/json")
                        .body(Body::from(doc.to_string()))?)
                })
            },
        ))
        .route(RouteFn::new(
            Method::POST,
            "/api/oidc/token",
            move |cx: &Cx, body: Body| {
                let proto = headers(cx)
                    .get("x-forwarded-proto")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                Box::pin(async move {
                    assert_eq!(proto, "https");
                    let body_bytes = to_bytes(body, usize::MAX).await?;
                    let body_str = String::from_utf8_lossy(&body_bytes);
                    assert!(body_str.contains("code=auth-code-123"));

                    // Encode a JWT whose payload matches issuer & client_id
                    let header_b64 = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
                    let payload_b64 = URL_SAFE_NO_PAD.encode(
                        serde_json::json!({
                            "sub": "oidc-uds-user-1",
                            "iss": "https://auth.example.com",
                            "aud": "mediarr",
                            "exp": chrono::Utc::now().timestamp() + 300,
                            "email": "uds@example.com",
                            "preferred_username": "uds_admin"
                        })
                        .to_string()
                        .as_bytes(),
                    );
                    let id_token = format!("{header_b64}.{payload_b64}.sig");
                    let resp = serde_json::json!({
                        "access_token": "at-uds-123",
                        "id_token": id_token
                    });
                    Ok(Response::builder()
                        .header("Content-Type", "application/json")
                        .body(Body::from(resp.to_string()))?)
                })
            },
        ))
        .route(RouteFn::new(
            Method::GET,
            "/api/oidc/userinfo",
            move |cx: &Cx, _body: Body| {
                let auth = headers(cx)
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                let proto = headers(cx)
                    .get("x-forwarded-proto")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                Box::pin(async move {
                    assert_eq!(auth, "Bearer at-uds-123");
                    assert_eq!(proto, "https");
                    let ui = serde_json::json!({
                        "sub": "oidc-uds-user-1",
                        "email": "uds@example.com",
                        "preferred_username": "uds_admin",
                        "groups": ["mediarr_admin"]
                    });
                    Ok(Response::builder()
                        .header("Content-Type", "application/json")
                        .body(Body::from(ui.to_string()))?)
                })
            },
        ))
        .build();

    let (listener, _guard) = mediarr::server::bind_unix_listener(&sock_path, None).unwrap();
    let server = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.server.base_url = "https://mediarr.example.com".into();
    cfg.auth.oidc.enabled = true;
    cfg.auth.oidc.issuer_url = "https://auth.example.com".into();
    cfg.auth.oidc.unix_socket = Some(sock_path.clone());
    cfg.auth.oidc.client_id = "mediarr".into();
    cfg.auth.oidc.client_secret = "oidc-secret".into();
    cfg.auth.oidc.admin_groups = vec!["mediarr_admin".into()];

    let oidc = OidcClient::new(cfg.auth.oidc.clone()).unwrap();
    let pool = db::connect_in_memory().await.unwrap();

    // Health check reports UDS transport
    let health = oidc.health_check().await;
    assert!(health.ok, "expected healthy OIDC UDS: {}", health.message);
    assert!(health.message.contains("via unix:"));

    // Browser redirect URL MUST remain public HTTPS
    let auth_url = oidc.begin_login(&pool, &cfg.server.base_url).await.unwrap();
    assert!(
        auth_url.starts_with("https://auth.example.com/api/oidc/authorization?"),
        "expected public HTTPS authorization redirect, got {auth_url}"
    );
    let state_param = auth_url
        .split('&')
        .find_map(|p| p.strip_prefix("state="))
        .expect("state query param missing")
        .to_string();

    // Complete callback over UDS (token + userinfo endpoints downgraded to plain HTTP on UDS)
    let user = oidc
        .finish_login(&pool, &cfg, "auth-code-123", &state_param)
        .await
        .unwrap();
    assert_eq!(user.username, "uds_admin");
    assert_eq!(user.role, "admin");
    assert_eq!(
        oidc.end_session_url().await.as_deref(),
        Some("https://auth.example.com/logout")
    );

    server.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn prowlarr_client_communicates_over_unix_domain_socket_and_follows_external_tcp_redirects() {
    use topcoat::context::{Cx, context};
    use topcoat::router::request::headers;
    use topcoat::router::response::Response;
    use topcoat::router::{Body, Method, OriginPolicy, RouteFn, Router};

    // External tracker over TCP that serves a real bencoded .torrent payload
    let external_tracker = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/dl/movie.torrent"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Content-Type", "application/x-bittorrent")
                .set_body_bytes(b"d8:announce19:http://tracker.test4:infod4:name4:testee".to_vec()),
        )
        .mount(&external_tracker)
        .await;
    let external_url = format!("{}/dl/movie.torrent", external_tracker.uri());

    // Local Prowlarr over UDS
    let tmp = TempDir::new().unwrap();
    let sock_path = tmp.path().join("prowlarr.sock");

    let router = Router::builder()
        .with(OriginPolicy::dangerous_disable())
        .with(external_url)
        .route(RouteFn::new(
            Method::GET,
            "/api/v1/system/status",
            |cx: &Cx, _body: Body| {
                let key = headers(cx)
                    .get("x-api-key")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                Box::pin(async move {
                    assert_eq!(key, "prowlarr-uds-key");
                    Ok(Response::builder()
                        .header("Content-Type", "application/json")
                        .body(Body::from(r#"{"version":"1.32.0"}"#))?)
                })
            },
        ))
        .route(RouteFn::new(
            Method::GET,
            "/api/v1/search",
            |_cx: &Cx, _body: Body| {
                Box::pin(async move {
                    let body = serde_json::json!([{
                        "guid": "uds-tor-1",
                        "title": "Dune.2021.1080p.BluRay.x265",
                        "indexer": "UdsTracker",
                        "indexerId": 1,
                        "size": 4500000000i64,
                        "seeders": 25,
                        "protocol": "torrent",
                        "downloadUrl": "http://localhost/1/download?link=abc"
                    }]);
                    Ok(Response::builder()
                        .header("Content-Type", "application/json")
                        .body(Body::from(body.to_string()))?)
                })
            },
        ))
        .route(RouteFn::new(
            Method::GET,
            "/1/download",
            |cx: &Cx, _body: Body| {
                let loc = context::<String>(cx).clone();
                let key = headers(cx)
                    .get("x-api-key")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                Box::pin(async move {
                    assert_eq!(key, "prowlarr-uds-key");
                    Ok(Response::builder()
                        .status(302)
                        .header("Location", loc)
                        .body(Body::empty())?)
                })
            },
        ))
        .build();

    let (listener, _guard) = mediarr::server::bind_unix_listener(&sock_path, None).unwrap();
    let server = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.indexers.prowlarr.unix_socket = Some(sock_path.clone());
    cfg.indexers.prowlarr.api_key = "prowlarr-uds-key".into();

    let client = ProwlarrClient::new(cfg.indexers.prowlarr).unwrap();
    let health = client.health_check().await;
    assert!(
        health.ok,
        "expected healthy Prowlarr UDS: {}",
        health.message
    );
    assert!(health.message.contains("1.32.0"));

    let releases = client.search_movie("Dune", Some(2021), None).await.unwrap();
    assert_eq!(releases.len(), 1);
    let dl_url = releases[0].preferred_download_link().unwrap();

    // Resolves Prowlarr UDS download URL -> 302 redirect to external TCP tracker -> .torrent bytes
    let payload = client.resolve_download(dl_url, "Dune.2021").await.unwrap();
    match payload {
        TorrentPayload::TorrentFile { filename, bytes } => {
            assert_eq!(filename, "Dune.2021.torrent");
            assert!(bytes.starts_with(b"d8:announce"));
        }
        other => panic!("expected TorrentFile, got {other:?}"),
    }

    server.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn qbittorrent_client_communicates_over_unix_domain_socket() {
    use topcoat::context::Cx;
    use topcoat::router::request::headers;
    use topcoat::router::response::Response;
    use topcoat::router::{Body, Method, OriginPolicy, RouteFn, Router};

    let tmp = TempDir::new().unwrap();
    let sock_path = tmp.path().join("qbit.sock");

    let router = Router::builder()
        .with(OriginPolicy::dangerous_disable())
        .route(RouteFn::new(
            Method::POST,
            "/api/v2/auth/login",
            move |cx: &Cx, _body: Body| {
                let origin = headers(cx)
                    .get("origin")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                Box::pin(async move {
                    assert_eq!(origin, "http://localhost");
                    Ok(Response::builder()
                        .status(204)
                        .header("Set-Cookie", "SID=uds-qbit-sid; Path=/")
                        .body(Body::empty())?)
                })
            },
        ))
        .route(RouteFn::new(
            Method::POST,
            "/api/v2/torrents/add",
            move |cx: &Cx, _body: Body| {
                let cookie = headers(cx)
                    .get("cookie")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                Box::pin(async move {
                    if !cookie.contains("SID=uds-qbit-sid") {
                        return Ok(Response::builder().status(403).body(Body::empty())?);
                    }
                    Ok(Response::builder().status(200).body(Body::from("Ok."))?)
                })
            },
        ))
        .route(RouteFn::new(
            Method::GET,
            "/api/v2/app/version",
            move |cx: &Cx, _body: Body| {
                let cookie = headers(cx)
                    .get("cookie")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                Box::pin(async move {
                    if !cookie.contains("SID=uds-qbit-sid") {
                        return Ok(Response::builder().status(403).body(Body::empty())?);
                    }
                    Ok(Response::builder().status(200).body(Body::from("v5.3.0"))?)
                })
            },
        ))
        .build();

    let (listener, _guard) = mediarr::server::bind_unix_listener(&sock_path, None).unwrap();
    let server = tokio::spawn(async move {
        let _ = topcoat::serve(listener, router).await;
    });

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.downloads.qbittorrent.unix_socket = Some(sock_path.clone());
    cfg.downloads.qbittorrent.username = "admin".into();
    cfg.downloads.qbittorrent.password = "adminpass".into();

    let client = QbittorrentClient::new(cfg.downloads.qbittorrent).unwrap();
    client
        .add_torrent_url("magnet:?xt=urn:btih:uds123", "mediarr-movies", "mediarr-9")
        .await
        .expect("should auto-login over UDS and add torrent");

    let health = client.health_check().await;
    assert!(
        health.ok,
        "expected healthy qBittorrent UDS: {}",
        health.message
    );
    assert!(health.message.contains("v5.3.0"));

    server.abort();
}

#[tokio::test]
async fn tmdb_errors_never_leak_api_key_and_detect_not_found() {
    let tmdb_server = MockServer::start().await;
    let secret_key = "super_secret_v3_tmdb_key_12345";

    Mock::given(method("GET"))
        .and(path("/movie/999999999"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&tmdb_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/tv/123"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&tmdb_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.metadata.tmdb.base_url = tmdb_server.uri();
    cfg.metadata.tmdb.api_key = secret_key.into();

    let client = TmdbClient::new(cfg.metadata.tmdb).unwrap();

    let not_found_err = client.movie_details(999_999_999).await.unwrap_err();
    assert!(mediarr::integrations::tmdb::is_not_found_error(
        &not_found_err
    ));
    let nf_msg = format!("{not_found_err:#}");
    assert!(
        !nf_msg.contains(secret_key) && !nf_msg.contains("api_key"),
        "TMDB 404 error must not leak API key: {nf_msg}"
    );

    let auth_err = client.tv_details(123).await.unwrap_err();
    assert!(!mediarr::integrations::tmdb::is_not_found_error(&auth_err));
    let auth_msg = format!("{auth_err:#}");
    assert!(
        !auth_msg.contains(secret_key) && !auth_msg.contains("api_key="),
        "TMDB 401 error must not leak API key: {auth_msg}"
    );
}

#[tokio::test]
async fn prowlarr_timeout_errors_never_leak_internal_url() {
    let prowlarr_server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(std::time::Duration::from_secs(2))
                .set_body_json(serde_json::json!([])),
        )
        .mount(&prowlarr_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.indexers.prowlarr.url = prowlarr_server.uri();
    cfg.indexers.prowlarr.api_key = "secret-prowlarr-key".into();
    cfg.indexers.prowlarr.timeout_seconds = 1;

    let client = ProwlarrClient::new(cfg.indexers.prowlarr).unwrap();
    let err = client
        .search_tv_episode("Smiling Friends", 2, 5, None)
        .await
        .unwrap_err();
    let msg = format!("{err:#}");
    assert!(
        msg.contains("timed out"),
        "expected timeout diagnostic, got: {msg}"
    );
    assert!(
        !msg.contains(&prowlarr_server.uri()) && !msg.contains("/api/v1/search"),
        "Prowlarr timeout error must not leak internal URL/query: {msg}"
    );
}

#[test]
fn config_validates_trusted_proxies_and_reports_startup_warnings() {
    let valid_toml = format!(
        "{}\n",
        include_str!("../config.example.toml").replace(
            "trusted_proxies = []",
            r#"trusted_proxies = ["127.0.0.1", "::1", "172.16.0.0/12", "fd00::/8"]"#
        )
    );
    let mut cfg = Config::parse_str(&valid_toml).expect("valid trusted_proxies should parse");
    assert_eq!(cfg.server.trusted_proxies.len(), 4);

    // Default example config triggers warnings for dev qBittorrent password and empty TMDB/Prowlarr keys
    let warnings = cfg.startup_warnings();
    assert!(
        warnings.iter().any(|w| w.contains("adminadmin")),
        "expected default qBittorrent password warning, got: {warnings:?}"
    );

    // HTTPS base_url with secure_cookies = false triggers a warning
    cfg.server.base_url = "https://mediarr.example.com".into();
    cfg.auth.secure_cookies = false;
    let warnings = cfg.startup_warnings();
    assert!(
        warnings.iter().any(|w| w.contains("secure_cookies")),
        "expected https/secure_cookies warning, got: {warnings:?}"
    );

    // Invalid CIDR/IP is rejected
    let invalid_toml = include_str!("../config.example.toml")
        .replace("trusted_proxies = []", r#"trusted_proxies = ["not-an-ip"]"#);
    let err = Config::parse_str(&invalid_toml).unwrap_err().to_string();
    assert!(
        err.contains("server.trusted_proxies"),
        "expected trusted_proxies validation error, got: {err}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn serve_until_shuts_down_gracefully_and_cleans_unix_socket() {
    let dir = tempfile::tempdir().unwrap();
    let sock_path = dir.path().join("mediarr-test.sock");

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.server.unix_socket = Some(sock_path.clone());
    cfg.server.unix_socket_mode = Some(0o660);
    cfg.metadata.tmdb.api_key = String::new();
    cfg.indexers.prowlarr.api_key = String::new();
    cfg.downloads.qbittorrent.url = String::new();

    let server_cfg = cfg.server.clone();
    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool).unwrap();
    let router = mediarr::app::build_router(state, None);

    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let handle = tokio::spawn(async move {
        mediarr::server::serve_until(&server_cfg, router, async {
            let _ = rx.await;
        })
        .await
    });

    // Wait briefly for the socket to be bound
    for _ in 0..40 {
        if sock_path.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(sock_path.exists(), "Unix socket should exist while serving");

    // Probe /healthz over the Unix socket
    let client = reqwest::Client::builder()
        .unix_socket(sock_path.as_path())
        .build()
        .unwrap();
    let resp = client.get("http://localhost/healthz").send().await.unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(body["status"], "ok");
    assert_eq!(body["database"], "ok");

    // Trigger graceful shutdown and verify clean exit + socket removal
    let _ = tx.send(());
    handle
        .await
        .expect("server task should not panic")
        .expect("serve_until should exit cleanly");
    assert!(
        !sock_path.exists(),
        "Unix socket should be removed on graceful shutdown"
    );
}

#[test]
fn xdg_and_distro_path_resolution_respects_precedence() {
    use mediarr::config::{resolve_config_path_with, resolve_data_dir_with};
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;

    let env_map = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    };

    // 1. CLI --config wins over everything
    let env = env_map(&[
        ("MEDIARR_CONFIG", "/env/config.toml"),
        ("XDG_CONFIG_HOME", "/xdg"),
    ]);
    assert_eq!(
        resolve_config_path_with(
            Some(PathBuf::from("/cli/config.toml")),
            |k| env.get(k).cloned(),
            |_| true
        ),
        PathBuf::from("/cli/config.toml")
    );

    // 2. MEDIARR_CONFIG wins when CLI flag is omitted
    assert_eq!(
        resolve_config_path_with(None, |k| env.get(k).cloned(), |_| true),
        PathBuf::from("/env/config.toml")
    );

    // 3. Regular user with XDG_CONFIG_HOME
    let xdg_env = env_map(&[
        ("XDG_CONFIG_HOME", "/home/alice/.mycfg"),
        ("HOME", "/home/alice"),
    ]);
    let files: HashSet<PathBuf> = [PathBuf::from("/home/alice/.mycfg/mediarr/config.toml")]
        .into_iter()
        .collect();
    assert_eq!(
        resolve_config_path_with(None, |k| xdg_env.get(k).cloned(), |p| files.contains(p)),
        PathBuf::from("/home/alice/.mycfg/mediarr/config.toml")
    );

    // 4. Regular user without XDG_CONFIG_HOME falls back to $HOME/.config/mediarr/config.toml
    let user_env = env_map(&[("HOME", "/home/alice")]);
    assert_eq!(
        resolve_config_path_with(None, |k| user_env.get(k).cloned(), |_| false),
        PathBuf::from("/home/alice/.config/mediarr/config.toml")
    );

    // 5. Systemd / distro service user falls back to /etc/mediarr/config.toml (or /etc/mediarr/config)
    let sys_env = env_map(&[("HOME", "/var/lib/mediarr")]);
    assert_eq!(
        resolve_config_path_with(None, |k| sys_env.get(k).cloned(), |_| false),
        PathBuf::from("/etc/mediarr/config.toml")
    );
    let alt_files: HashSet<PathBuf> = [PathBuf::from("/etc/mediarr/config")].into_iter().collect();
    assert_eq!(
        resolve_config_path_with(None, |k| sys_env.get(k).cloned(), |p| alt_files.contains(p)),
        PathBuf::from("/etc/mediarr/config")
    );

    // 6. Data dir precedence: MEDIARR_DATA_DIR > STATE_DIRECTORY > XDG_DATA_HOME > HOME > /var/lib/mediarr
    let d1 = env_map(&[
        ("MEDIARR_DATA_DIR", "/data"),
        ("STATE_DIRECTORY", "/var/lib/mediarr"),
        ("XDG_DATA_HOME", "/home/alice/.data"),
    ]);
    assert_eq!(
        resolve_data_dir_with(|k| d1.get(k).cloned()),
        PathBuf::from("/data")
    );

    let d2 = env_map(&[
        ("STATE_DIRECTORY", "/var/lib/mediarr:/var/lib/other"),
        ("XDG_DATA_HOME", "/home/alice/.data"),
    ]);
    assert_eq!(
        resolve_data_dir_with(|k| d2.get(k).cloned()),
        PathBuf::from("/var/lib/mediarr")
    );

    let d3 = env_map(&[
        ("XDG_DATA_HOME", "/home/alice/.data"),
        ("HOME", "/home/alice"),
    ]);
    assert_eq!(
        resolve_data_dir_with(|k| d3.get(k).cloned()),
        PathBuf::from("/home/alice/.data/mediarr")
    );

    let d4 = env_map(&[("HOME", "/home/alice")]);
    assert_eq!(
        resolve_data_dir_with(|k| d4.get(k).cloned()),
        PathBuf::from("/home/alice/.local/share/mediarr")
    );

    let d5 = env_map(&[("HOME", "/var/lib/mediarr")]);
    assert_eq!(
        resolve_data_dir_with(|k| d5.get(k).cloned()),
        PathBuf::from("/var/lib/mediarr")
    );

    let d6 = env_map(&[]);
    assert_eq!(
        resolve_data_dir_with(|k| d6.get(k).cloned()),
        PathBuf::from("/var/lib/mediarr")
    );
}

#[test]
fn media_folder_name_parser_extracts_title_year_and_tmdb_id() {
    let p1 = parse_media_folder_name("28 Days Later (2002) [tmdbid-170]");
    assert_eq!(p1.title, "28 Days Later");
    assert_eq!(p1.year, Some(2002));
    assert_eq!(p1.tmdb_id, Some(170));

    let p2 = parse_media_folder_name("Mike Judge's Beavis and Butt-Head (2022)  [tmdbid-203489]");
    assert_eq!(p2.title, "Mike Judge's Beavis and Butt-Head");
    assert_eq!(p2.year, Some(2022));
    assert_eq!(p2.tmdb_id, Some(203489));

    let p3 = parse_media_folder_name("Airbag (1997)");
    assert_eq!(p3.title, "Airbag");
    assert_eq!(p3.year, Some(1997));
    assert_eq!(p3.tmdb_id, None);

    let p4 = parse_media_folder_name("The Matrix (1999) {tmdb-603}");
    assert_eq!(p4.title, "The Matrix");
    assert_eq!(p4.year, Some(1999));
    assert_eq!(p4.tmdb_id, Some(603));

    let p5 = parse_media_folder_name("Minions The Rise Of Gru (2022) [1080p] [WEBRip]");
    assert_eq!(p5.title, "Minions The Rise Of Gru");
    assert_eq!(p5.year, Some(2022));
    assert_eq!(p5.tmdb_id, None);

    let p6 = parse_media_folder_name("BOBOBO");
    assert_eq!(p6.title, "BOBOBO");
    assert_eq!(p6.year, None);
    assert_eq!(p6.tmdb_id, None);
}

#[tokio::test]
async fn library_scan_discovers_untracked_movies_and_tv_via_tmdb_and_skips_hidden() {
    let server = MockServer::start().await;

    // Movie with explicit [tmdbid-170]
    Mock::given(method("GET"))
        .and(path("/movie/170"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 170,
            "title": "28 Days Later",
            "overview": "Rage virus",
            "release_date": "2002-10-31",
            "poster_path": "/28days.jpg",
            "runtime": 113,
            "original_language": "en",
            "external_ids": { "imdb_id": "tt0289043" }
        })))
        .mount(&server)
        .await;

    // Movie without tmdbid tag -> search + details
    Mock::given(method("GET"))
        .and(path("/search/movie"))
        .and(query_param("query", "Airbag"))
        .and(query_param("year", "1997"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [{
                "id": 9999,
                "title": "Airbag",
                "overview": "Spanish road comedy",
                "release_date": "1997-06-20",
                "original_language": "es"
            }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/movie/9999"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 9999,
            "title": "Airbag",
            "overview": "Spanish road comedy",
            "release_date": "1997-06-20",
            "poster_path": "/airbag.jpg",
            "runtime": 125,
            "original_language": "es"
        })))
        .mount(&server)
        .await;

    // TV show with explicit [tmdbid-2190]
    Mock::given(method("GET"))
        .and(path("/tv/2190"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 2190,
            "name": "South Park",
            "overview": "Colorado town",
            "first_air_date": "1997-08-13",
            "poster_path": "/sp.jpg",
            "status": "Returning Series",
            "original_language": "en",
            "seasons": [
                { "season_number": 28, "name": "Season 28", "episode_count": 2 }
            ]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/tv/2190/season/28"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "season_number": 28,
            "name": "Season 28",
            "episodes": [
                { "season_number": 28, "episode_number": 2, "name": "Ep Two" },
                { "season_number": 28, "episode_number": 3, "name": "Ep Three" }
            ]
        })))
        .mount(&server)
        .await;

    // TV show without year/tmdbid and Spanish "Capítulo" episode naming
    Mock::given(method("GET"))
        .and(path("/search/tv"))
        .and(query_param("query", "BOBOBO"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [{
                "id": 30001,
                "name": "Bobobo-bo Bo-bobo",
                "overview": "Absurd anime",
                "first_air_date": "2003-11-08",
                "original_language": "ja"
            }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/tv/30001"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 30001,
            "name": "Bobobo-bo Bo-bobo",
            "overview": "Absurd anime",
            "first_air_date": "2003-11-08",
            "status": "Ended",
            "original_language": "ja",
            "seasons": [
                { "season_number": 1, "name": "Season 1", "episode_count": 1 }
            ]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/tv/30001/season/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "season_number": 1,
            "name": "Season 1",
            "episodes": [
                { "season_number": 1, "episode_number": 1, "name": "The Bo-nafide" }
            ]
        })))
        .mount(&server)
        .await;

    let tmp = TempDir::new().unwrap();
    let movies_dir = tmp.path().join("movies");
    let tv_dir = tmp.path().join("tv");
    let dl_dir = tmp.path().join("torrents");
    fs::create_dir_all(&dl_dir).unwrap();

    // Populate movies
    let m1_dir = movies_dir.join("28 Days Later (2002) [tmdbid-170]");
    fs::create_dir_all(&m1_dir).unwrap();
    fs::write(m1_dir.join("28 Days Later (2002).mkv"), vec![0u8; 1024]).unwrap();

    let m2_dir = movies_dir.join("Airbag (1997)");
    fs::create_dir_all(&m2_dir).unwrap();
    fs::write(m2_dir.join("Airbag (1997).mp4"), vec![0u8; 1024]).unwrap();

    // Hidden dot-directory and empty directory should both be ignored
    let hidden_m = movies_dir.join(".28 Days Later (2002)");
    fs::create_dir_all(&hidden_m).unwrap();
    fs::write(hidden_m.join("old.mkv"), vec![0u8; 1024]).unwrap();
    fs::create_dir_all(movies_dir.join("Empty Movie (2025)")).unwrap();

    // Populate TV shows
    let sp_s28 = tv_dir.join("South Park (1997) [tmdbid-2190]/Season 28");
    fs::create_dir_all(&sp_s28).unwrap();
    fs::write(
        sp_s28.join("South Park S28E02 - IMPORTED.mkv"),
        vec![0u8; 1024],
    )
    .unwrap();
    fs::write(
        sp_s28.join("South Park S28E03 - IMPORTED.mkv"),
        vec![0u8; 1024],
    )
    .unwrap();

    let bobobo_dir = tv_dir.join("BOBOBO/Bobobo ");
    fs::create_dir_all(&bobobo_dir).unwrap();
    fs::write(bobobo_dir.join("BoBoBo Capítulo 01.mp4"), vec![0u8; 1024]).unwrap();

    let hidden_tv = tv_dir.join(".Dilbert (1999)/Season 1");
    fs::create_dir_all(&hidden_tv).unwrap();
    fs::write(hidden_tv.join("Dilbert S01E01.mkv"), vec![0u8; 1024]).unwrap();

    let media_cfg = MediaConfig {
        movie_directory: movies_dir,
        tv_directory: tv_dir,
        download_directory: dl_dir,
        import_mode: ImportMode::Hardlink,
        remote_download_prefix: None,
        local_download_prefix: None,
        languages: LanguageConfig::default(),
    };

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.metadata.tmdb.base_url = server.uri();
    cfg.metadata.tmdb.api_key = "test-tmdb-key".into();
    let tmdb = TmdbClient::new(cfg.metadata.tmdb).unwrap();

    let pool = db::connect_in_memory().await.unwrap();

    // First scan discovers all 2 movies and 3 episodes across 2 TV shows
    let summary = scan_libraries_with_tmdb(&pool, &media_cfg, Some(&tmdb))
        .await
        .unwrap();
    assert_eq!(summary.movies_matched, 2);
    assert_eq!(summary.episodes_matched, 3);

    let movies = media::list_movies(&pool, None).await.unwrap();
    assert_eq!(movies.len(), 2);
    assert!(
        movies
            .iter()
            .all(|m| m.status == "available" && m.file_path.is_some())
    );

    let shows = media::list_tv_shows(&pool, None).await.unwrap();
    assert_eq!(shows.len(), 2);
    let sp = shows.iter().find(|s| s.tmdb_id == 2190).unwrap();
    assert_eq!(sp.status, "available");
    let sp_eps = media::list_episodes(&pool, sp.id).await.unwrap();
    assert_eq!(sp_eps.len(), 2);
    assert!(sp_eps.iter().all(|e| e.status == "available"));

    let bobobo = shows.iter().find(|s| s.tmdb_id == 30001).unwrap();
    assert_eq!(bobobo.status, "available");

    // Re-running scan is idempotent and matches 0 new items
    let second = scan_libraries_with_tmdb(&pool, &media_cfg, Some(&tmdb))
        .await
        .unwrap();
    assert_eq!(second.movies_matched, 0);
    assert_eq!(second.episodes_matched, 0);
}

#[test]
fn monitoring_config_validates_intervals_and_air_date_helpers() {
    let cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    assert!(cfg.monitoring.enabled);
    assert_eq!(cfg.monitoring.metadata_refresh_interval_minutes, 360);
    assert_eq!(cfg.monitoring.episode_search_interval_minutes, 60);
    assert_eq!(cfg.monitoring.air_date_delay_days, 0);

    let bad_refresh = r#"
[monitoring]
metadata_refresh_interval_minutes = 0
"#;
    assert!(
        Config::parse_str(bad_refresh)
            .unwrap_err()
            .to_string()
            .contains("metadata_refresh_interval_minutes")
    );

    let bad_search = r#"
[monitoring]
episode_search_interval_minutes = 0
"#;
    assert!(
        Config::parse_str(bad_search)
            .unwrap_err()
            .to_string()
            .contains("episode_search_interval_minutes")
    );

    let today = chrono::NaiveDate::from_ymd_opt(2025, 1, 24).unwrap();
    let cutoff_0 = monitor::air_date_cutoff(today, 0);
    let cutoff_1 = monitor::air_date_cutoff(today, 1);

    assert!(monitor::is_episode_aired(Some("2025-01-24"), cutoff_0));
    assert!(!monitor::is_episode_aired(Some("2025-01-24"), cutoff_1));
    assert!(monitor::is_episode_aired(Some("2025-01-23"), cutoff_1));
    assert!(!monitor::is_episode_aired(Some("2025-01-25"), cutoff_0));
    assert!(!monitor::is_episode_aired(None, cutoff_0));
    assert!(!monitor::is_episode_aired(Some(""), cutoff_0));

    assert!(monitor::is_episode_future(Some("2025-01-25"), cutoff_0));
    assert!(!monitor::is_episode_future(Some("2025-01-24"), cutoff_0));
    assert!(!monitor::is_episode_future(None, cutoff_0));
}

#[tokio::test]
async fn tv_monitor_discovers_new_episodes_and_grabs_only_aired_approved_ones() {
    let tmdb_server = MockServer::start().await;
    let prowlarr_server = MockServer::start().await;
    let qbit_server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/tv/95396"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 95396,
            "name": "Severance",
            "original_language": "en",
            "overview": "Work-life balance taken literally.",
            "first_air_date": "2022-02-18",
            "status": "Returning Series",
            "number_of_seasons": 2,
            "seasons": [
                { "season_number": 1, "name": "Season 1", "episode_count": 4 },
                { "season_number": 2, "name": "Season 2", "episode_count": 2 }
            ]
        })))
        .mount(&tmdb_server)
        .await;

    // Season 1 now has 3 newly added episodes: E02 (aired today), E03 (next week), E04 (TBA)
    Mock::given(method("GET"))
        .and(path("/tv/95396/season/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "season_number": 1,
            "name": "Season 1",
            "episodes": [
                { "season_number": 1, "episode_number": 1, "name": "Good News About Hell", "air_date": "2025-01-17" },
                { "season_number": 1, "episode_number": 2, "name": "Half Loop", "air_date": "2025-01-24" },
                { "season_number": 1, "episode_number": 3, "name": "In Perpetuity", "air_date": "2025-01-31" },
                { "season_number": 1, "episode_number": 4, "name": "TBA Episode", "air_date": null }
            ]
        })))
        .mount(&tmdb_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .and(query_param("query", "Severance S01E02"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "guid": "ep2-tor",
                "title": "Severance.S01E02.1080p.WEB-DL.x265-GRP",
                "indexer": "TestIdx",
                "indexerId": 1,
                "size": 1500000000i64,
                "seeders": 45,
                "protocol": "torrent",
                "magnetUrl": "magnet:?xt=urn:btih:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "infoHash": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            }
        ])))
        .mount(&prowlarr_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .and(query_param("query", "Severance S01E03"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "guid": "ep3-tor",
                "title": "Severance.S01E03.1080p.WEB-DL.x265-GRP",
                "indexer": "TestIdx",
                "indexerId": 1,
                "size": 1600000000i64,
                "seeders": 60,
                "protocol": "torrent",
                "magnetUrl": "magnet:?xt=urn:btih:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "infoHash": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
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
    cfg.metadata.tmdb.base_url = tmdb_server.uri();
    cfg.metadata.tmdb.api_key = "test-tmdb".into();
    cfg.indexers.prowlarr.url = prowlarr_server.uri();
    cfg.indexers.prowlarr.api_key = "test-prowlarr".into();
    cfg.downloads.qbittorrent.url = qbit_server.uri();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();

    let admin = users::create_user(&pool, "a@b.c", "admin", "hash", "admin", true, true)
        .await
        .unwrap();

    // Seed show with only S01E01 known and already available, and an approved Season 1 request
    let show = media::upsert_tv_show(
        &pool,
        &media::UpsertTvShow {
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
    let season1 = media::upsert_season(
        &pool,
        &media::UpsertSeason {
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
    media::upsert_episode(
        &pool,
        &media::UpsertEpisode {
            tv_show_id: show.id,
            season_id: season1.id,
            season_number: 1,
            episode_number: 1,
            title: "Good News About Hell".into(),
            overview: String::new(),
            air_date: Some("2025-01-17".into()),
            still_path: None,
            monitored: true,
        },
    )
    .await
    .unwrap();
    media::mark_episode_available(&pool, show.id, 1, 1, "/tv/Severance/S01E01.mkv")
        .await
        .unwrap();
    media::recompute_tv_show_statuses(&pool, show.id)
        .await
        .unwrap();

    let req = db_requests::create_request(
        &pool,
        admin.id,
        "tv",
        95396,
        None,
        Some(show.id),
        Some(&[1]),
        "available",
        None,
    )
    .await
    .unwrap();

    // Run full monitor cycle on 2025-01-24: discovers E02, E03, E04; grabs ONLY E02
    let jan_24 = chrono::NaiveDate::from_ymd_opt(2025, 1, 24).unwrap();
    let cycle = monitor::run_tv_monitor_cycle_at(&state, jan_24)
        .await
        .unwrap();
    assert_eq!(cycle.metadata.shows_checked, 1);
    assert_eq!(cycle.metadata.seasons_synced, 1);
    assert_eq!(cycle.metadata.episodes_discovered, 3);
    assert_eq!(cycle.search.episodes_searched, 1);
    assert_eq!(cycle.search.torrents_grabbed, 1);

    let eps = media::list_episodes(&pool, show.id).await.unwrap();
    assert_eq!(eps.len(), 4);
    assert_eq!(eps[0].status, "available");
    assert_eq!(eps[1].status, "downloading");
    assert_eq!(eps[2].status, "wanted");
    assert_eq!(eps[3].status, "wanted");

    // Request transitioned from `available` to `partially_available`
    let req_after = db_requests::find_by_id(&pool, req.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(req_after.status, "partially_available");

    // Re-running on the same day grabs 0 duplicates
    let repeat = monitor::search_wanted_episodes_at(&state, jan_24)
        .await
        .unwrap();
    assert_eq!(repeat.torrents_grabbed, 0);

    // One week later (2025-01-31): E03 has now aired and gets grabbed automatically
    let jan_31 = chrono::NaiveDate::from_ymd_opt(2025, 1, 31).unwrap();
    let next_week = monitor::search_wanted_episodes_at(&state, jan_31)
        .await
        .unwrap();
    assert_eq!(next_week.episodes_searched, 1);
    assert_eq!(next_week.torrents_grabbed, 1);

    let eps_after = media::list_episodes(&pool, show.id).await.unwrap();
    assert_eq!(eps_after[2].status, "downloading");
    assert_eq!(eps_after[3].status, "wanted");
}

#[tokio::test]
async fn tv_monitor_never_grabs_pending_unapproved_tv_requests() {
    let prowlarr_server = MockServer::start().await;
    let qbit_server = MockServer::start().await;

    // Prowlarr should never be called for a pending request
    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&prowlarr_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.indexers.prowlarr.url = prowlarr_server.uri();
    cfg.indexers.prowlarr.api_key = "test-prowlarr".into();
    cfg.downloads.qbittorrent.url = qbit_server.uri();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();

    let regular_user = users::create_user(&pool, "u@b.c", "viewer", "hash", "user", false, false)
        .await
        .unwrap();

    let show = media::upsert_tv_show(
        &pool,
        &media::UpsertTvShow {
            tmdb_id: 124364,
            imdb_id: None,
            title: "FROM".into(),
            original_name: None,
            original_language: Some("en".into()),
            overview: String::new(),
            first_air_date: Some("2022-02-20".into()),
            year: Some(2022),
            poster_path: None,
            backdrop_path: None,
            show_status: Some("Returning Series".into()),
        },
    )
    .await
    .unwrap();
    let season1 = media::upsert_season(
        &pool,
        &media::UpsertSeason {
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
    media::upsert_episode(
        &pool,
        &media::UpsertEpisode {
            tv_show_id: show.id,
            season_id: season1.id,
            season_number: 1,
            episode_number: 1,
            title: "Long Day's Journey Into Night".into(),
            overview: String::new(),
            air_date: Some("2022-02-20".into()),
            still_path: None,
            monitored: true,
        },
    )
    .await
    .unwrap();

    let _pending_req = db_requests::create_request(
        &pool,
        regular_user.id,
        "tv",
        124364,
        None,
        Some(show.id),
        Some(&[1]),
        "pending",
        None,
    )
    .await
    .unwrap();

    let today = chrono::NaiveDate::from_ymd_opt(2025, 1, 24).unwrap();
    let summary = monitor::search_wanted_episodes_at(&state, today)
        .await
        .unwrap();
    assert_eq!(summary.shows_checked, 0);
    assert_eq!(summary.torrents_grabbed, 0);
}

#[tokio::test]
async fn library_removal_supports_db_only_local_file_cleanup_and_path_confinement() {
    let tmp = TempDir::new().unwrap();
    let movies_dir = tmp.path().join("movies");
    let tv_dir = tmp.path().join("tv");
    let outside_dir = tmp.path().join("outside");
    fs::create_dir_all(&movies_dir).unwrap();
    fs::create_dir_all(&tv_dir).unwrap();
    fs::create_dir_all(&outside_dir).unwrap();

    let media_cfg = MediaConfig {
        movie_directory: movies_dir.clone(),
        tv_directory: tv_dir.clone(),
        download_directory: tmp.path().join("downloads"),
        import_mode: ImportMode::Hardlink,
        remote_download_prefix: None,
        local_download_prefix: None,
        languages: LanguageConfig::default(),
    };

    let pool = db::connect_in_memory().await.unwrap();

    // 1. DB-only movie removal keeps local file on disk
    let keep_dir = movies_dir.join("Keep Me (2020)");
    fs::create_dir_all(&keep_dir).unwrap();
    let keep_file = keep_dir.join("Keep Me (2020).mkv");
    fs::write(&keep_file, vec![0u8; 64]).unwrap();

    let m_keep = media::upsert_movie(
        &pool,
        &media::UpsertMovie {
            tmdb_id: 1001,
            imdb_id: None,
            title: "Keep Me".into(),
            original_title: None,
            original_language: Some("en".into()),
            overview: String::new(),
            release_date: Some("2020-01-01".into()),
            year: Some(2020),
            poster_path: None,
            backdrop_path: None,
            runtime_minutes: None,
        },
    )
    .await
    .unwrap();
    media::update_movie_status(&pool, m_keep.id, "available", keep_file.to_str())
        .await
        .unwrap();

    let res_keep = remove_movie_from_library(&pool, &media_cfg, 1001, false)
        .await
        .unwrap();
    assert_eq!(res_keep.files_deleted, 0);
    assert!(keep_file.exists());
    assert!(
        media::find_movie_by_tmdb(&pool, 1001)
            .await
            .unwrap()
            .is_none()
    );

    // 2. Movie removal with delete_files = true deletes video + companion subtitle & empty dir
    let del_dir = movies_dir.join("Delete Me (2021)");
    fs::create_dir_all(&del_dir).unwrap();
    let del_video = del_dir.join("Delete Me (2021).mkv");
    let del_sub = del_dir.join("Delete Me (2021).en.srt");
    fs::write(&del_video, vec![0u8; 64]).unwrap();
    fs::write(&del_sub, b"1\n00:00:01,000 --> 00:00:02,000\nHi").unwrap();

    let m_del = media::upsert_movie(
        &pool,
        &media::UpsertMovie {
            tmdb_id: 1002,
            imdb_id: None,
            title: "Delete Me".into(),
            original_title: None,
            original_language: Some("en".into()),
            overview: String::new(),
            release_date: Some("2021-01-01".into()),
            year: Some(2021),
            poster_path: None,
            backdrop_path: None,
            runtime_minutes: None,
        },
    )
    .await
    .unwrap();
    media::update_movie_status(&pool, m_del.id, "available", del_video.to_str())
        .await
        .unwrap();

    let res_del = remove_movie_from_library(&pool, &media_cfg, 1002, true)
        .await
        .unwrap();
    assert_eq!(res_del.files_deleted, 2);
    assert!(!del_video.exists());
    assert!(!del_sub.exists());
    assert!(!del_dir.exists());
    assert!(movies_dir.exists());

    // 3. Path confinement: file outside movie_directory is NEVER deleted
    let outside_file = outside_dir.join("important.mkv");
    fs::write(&outside_file, vec![0u8; 64]).unwrap();

    let m_out = media::upsert_movie(
        &pool,
        &media::UpsertMovie {
            tmdb_id: 1003,
            imdb_id: None,
            title: "Outside".into(),
            original_title: None,
            original_language: Some("en".into()),
            overview: String::new(),
            release_date: None,
            year: None,
            poster_path: None,
            backdrop_path: None,
            runtime_minutes: None,
        },
    )
    .await
    .unwrap();
    media::update_movie_status(&pool, m_out.id, "available", outside_file.to_str())
        .await
        .unwrap();

    let res_out = remove_movie_from_library(&pool, &media_cfg, 1003, true)
        .await
        .unwrap();
    assert_eq!(res_out.files_deleted, 0);
    assert!(outside_file.exists());
    assert!(
        media::find_movie_by_tmdb(&pool, 1003)
            .await
            .unwrap()
            .is_none()
    );

    // 4. TV show removal with delete_files = true deletes episode files, subtitles & empty folders
    let show_dir = tv_dir.join("Severance (2022)");
    let season_dir = show_dir.join("Season 01");
    fs::create_dir_all(&season_dir).unwrap();
    let ep1 = season_dir.join("Severance - S01E01 - Pilot.mkv");
    let ep1_sub = season_dir.join("Severance - S01E01 - Pilot.es.srt");
    fs::write(&ep1, vec![0u8; 64]).unwrap();
    fs::write(&ep1_sub, b"1\n00:00:01,000 --> 00:00:02,000\nHola").unwrap();

    let show = media::upsert_tv_show(
        &pool,
        &media::UpsertTvShow {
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
    let season = media::upsert_season(
        &pool,
        &media::UpsertSeason {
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
    media::upsert_episode(
        &pool,
        &media::UpsertEpisode {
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
    media::mark_episode_available(&pool, show.id, 1, 1, ep1.to_str().unwrap())
        .await
        .unwrap();

    let res_tv = remove_tv_show_from_library(&pool, &media_cfg, 95396, true)
        .await
        .unwrap();
    assert_eq!(res_tv.files_deleted, 2);
    assert_eq!(res_tv.dirs_removed, 2);
    assert!(!ep1.exists());
    assert!(!ep1_sub.exists());
    assert!(!season_dir.exists());
    assert!(!show_dir.exists());
    assert!(tv_dir.exists());
    assert!(
        media::find_tv_show_by_tmdb(&pool, 95396)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn tracked_tv_show_all_missing_and_future_seasons_auto_download_without_request() {
    let tmdb_server = MockServer::start().await;
    let prowlarr_server = MockServer::start().await;
    let qbit_server = MockServer::start().await;

    // Initial TMDB state: only Season 1 (E01 available, E02 aired missing, E03 future)
    let tv_s1_only = Mock::given(method("GET"))
        .and(path("/tv/99001"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 99001,
            "name": "Silo",
            "original_language": "en",
            "overview": "Underground silo drama.",
            "first_air_date": "2025-01-10",
            "status": "Returning Series",
            "number_of_seasons": 1,
            "seasons": [
                { "season_number": 1, "name": "Season 1", "episode_count": 3 }
            ]
        })))
        .mount_as_scoped(&tmdb_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/tv/99001/season/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "season_number": 1,
            "name": "Season 1",
            "episodes": [
                { "season_number": 1, "episode_number": 1, "name": "Freedom Day", "air_date": "2025-01-10" },
                { "season_number": 1, "episode_number": 2, "name": "Holston's Pick", "air_date": "2025-01-24" },
                { "season_number": 1, "episode_number": 3, "name": "Machines", "air_date": "2025-02-07" }
            ]
        })))
        .mount(&tmdb_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .and(query_param("query", "Silo S01E02"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "guid": "silo-s01e02",
                "title": "Silo.S01E02.1080p.WEB-DL.x265-GRP",
                "indexer": "TestIdx",
                "indexerId": 1,
                "size": 1400000000i64,
                "seeders": 40,
                "protocol": "torrent",
                "magnetUrl": "magnet:?xt=urn:btih:1111111111111111111111111111111111111111",
                "infoHash": "1111111111111111111111111111111111111111"
            }
        ])))
        .mount(&prowlarr_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .and(query_param("query", "Silo S02E01"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "guid": "silo-s02e01",
                "title": "Silo.S02E01.1080p.WEB-DL.x265-GRP",
                "indexer": "TestIdx",
                "indexerId": 1,
                "size": 1500000000i64,
                "seeders": 55,
                "protocol": "torrent",
                "magnetUrl": "magnet:?xt=urn:btih:2222222222222222222222222222222222222222",
                "infoHash": "2222222222222222222222222222222222222222"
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
    cfg.metadata.tmdb.base_url = tmdb_server.uri();
    cfg.metadata.tmdb.api_key = "test-tmdb".into();
    cfg.indexers.prowlarr.url = prowlarr_server.uri();
    cfg.indexers.prowlarr.api_key = "test-prowlarr".into();
    cfg.downloads.qbittorrent.url = qbit_server.uri();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();

    // Simulate a scanned library show with S01E01 already on disk and ZERO media_requests
    let show = media::upsert_tv_show(
        &pool,
        &media::UpsertTvShow {
            tmdb_id: 99001,
            imdb_id: None,
            title: "Silo".into(),
            original_name: None,
            original_language: Some("en".into()),
            overview: String::new(),
            first_air_date: Some("2025-01-10".into()),
            year: Some(2025),
            poster_path: None,
            backdrop_path: None,
            show_status: Some("Returning Series".into()),
        },
    )
    .await
    .unwrap();
    let s1 = media::upsert_season(
        &pool,
        &media::UpsertSeason {
            tv_show_id: show.id,
            season_number: 1,
            name: "Season 1".into(),
            overview: String::new(),
            poster_path: None,
            air_date: None,
            episode_count: 1,
            monitored: false,
        },
    )
    .await
    .unwrap();
    media::upsert_episode(
        &pool,
        &media::UpsertEpisode {
            tv_show_id: show.id,
            season_id: s1.id,
            season_number: 1,
            episode_number: 1,
            title: "Freedom Day".into(),
            overview: String::new(),
            air_date: Some("2025-01-10".into()),
            still_path: None,
            monitored: false,
        },
    )
    .await
    .unwrap();
    media::mark_episode_available(&pool, show.id, 1, 1, "/tv/Silo/Season 01/S01E01.mkv")
        .await
        .unwrap();

    let jan_24 = chrono::NaiveDate::from_ymd_opt(2025, 1, 24).unwrap();
    let tracked = monitor::track_tv_show_at(&state, 99001, monitor::TrackMode::AllMissing, jan_24)
        .await
        .unwrap();
    assert!(tracked.monitored);

    // Search grabs aired missing S01E02 even though no media_request exists
    let first_search = monitor::search_wanted_episodes_at(&state, jan_24)
        .await
        .unwrap();
    assert_eq!(first_search.shows_checked, 1);
    assert_eq!(first_search.episodes_searched, 1);
    assert_eq!(first_search.torrents_grabbed, 1);

    let eps = media::list_episodes(&pool, show.id).await.unwrap();
    assert_eq!(eps[0].status, "available");
    assert_eq!(eps[1].status, "downloading");
    assert_eq!(eps[2].status, "wanted");

    // User explicitly unmonitors S01E03
    monitor::toggle_episode_monitoring(&state, 99001, 1, 3, false)
        .await
        .unwrap();

    // Now TMDB announces Season 2!
    drop(tv_s1_only);
    Mock::given(method("GET"))
        .and(path("/tv/99001"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 99001,
            "name": "Silo",
            "original_language": "en",
            "overview": "Underground silo drama.",
            "first_air_date": "2025-01-10",
            "status": "Returning Series",
            "number_of_seasons": 2,
            "seasons": [
                { "season_number": 1, "name": "Season 1", "episode_count": 3 },
                { "season_number": 2, "name": "Season 2", "episode_count": 2 }
            ]
        })))
        .mount(&tmdb_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/tv/99001/season/2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "season_number": 2,
            "name": "Season 2",
            "episodes": [
                { "season_number": 2, "episode_number": 1, "name": "The Engineer", "air_date": "2025-02-14" },
                { "season_number": 2, "episode_number": 2, "name": "Order", "air_date": "2025-02-21" }
            ]
        })))
        .mount(&tmdb_server)
        .await;

    let feb_14 = chrono::NaiveDate::from_ymd_opt(2025, 2, 14).unwrap();
    let cycle = monitor::run_tv_monitor_cycle_at(&state, feb_14)
        .await
        .unwrap();
    assert_eq!(cycle.metadata.episodes_discovered, 2);
    // Only S02E01 is searched & grabbed (S01E03 stayed unmonitored; S02E02 is still future)
    assert_eq!(cycle.search.episodes_searched, 1);
    assert_eq!(cycle.search.torrents_grabbed, 1);

    let seasons_after = media::list_seasons(&pool, show.id).await.unwrap();
    assert!(
        seasons_after
            .iter()
            .any(|s| s.season_number == 2 && s.monitored)
    );
    let eps_after = media::list_episodes(&pool, show.id).await.unwrap();
    let s1e3 = eps_after
        .iter()
        .find(|e| e.season_number == 1 && e.episode_number == 3)
        .unwrap();
    assert!(!s1e3.monitored);
    assert_eq!(s1e3.status, "unmonitored");
    let s2e1 = eps_after
        .iter()
        .find(|e| e.season_number == 2 && e.episode_number == 1)
        .unwrap();
    assert_eq!(s2e1.status, "downloading");
    let s2e2 = eps_after
        .iter()
        .find(|e| e.season_number == 2 && e.episode_number == 2)
        .unwrap();
    assert!(s2e2.monitored);
    assert_eq!(s2e2.status, "wanted");
}

#[tokio::test]
async fn tracked_tv_show_future_only_skips_old_missing_and_discovers_new_episodes() {
    let tmdb_server = MockServer::start().await;
    let prowlarr_server = MockServer::start().await;
    let qbit_server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/tv/99002"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 99002,
            "name": "Andor",
            "original_language": "en",
            "overview": "Rebellion beginnings.",
            "first_air_date": "2025-01-10",
            "status": "Returning Series",
            "number_of_seasons": 1,
            "seasons": [
                { "season_number": 1, "name": "Season 1", "episode_count": 2 }
            ]
        })))
        .mount(&tmdb_server)
        .await;

    let s1_initial = Mock::given(method("GET"))
        .and(path("/tv/99002/season/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "season_number": 1,
            "name": "Season 1",
            "episodes": [
                { "season_number": 1, "episode_number": 1, "name": "Kassa", "air_date": "2025-01-10" },
                { "season_number": 1, "episode_number": 2, "name": "That Would Be Me", "air_date": "2025-02-01" }
            ]
        })))
        .mount_as_scoped(&tmdb_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .and(query_param("query", "Andor S01E02"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "guid": "andor-s01e02",
                "title": "Andor.S01E02.1080p.WEB-DL.x265-GRP",
                "indexer": "TestIdx",
                "indexerId": 1,
                "size": 1500000000i64,
                "seeders": 30,
                "protocol": "torrent",
                "magnetUrl": "magnet:?xt=urn:btih:3333333333333333333333333333333333333333",
                "infoHash": "3333333333333333333333333333333333333333"
            }
        ])))
        .mount(&prowlarr_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .and(query_param("query", "Andor S01E03"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "guid": "andor-s01e03",
                "title": "Andor.S01E03.1080p.WEB-DL.x265-GRP",
                "indexer": "TestIdx",
                "indexerId": 1,
                "size": 1550000000i64,
                "seeders": 35,
                "protocol": "torrent",
                "magnetUrl": "magnet:?xt=urn:btih:4444444444444444444444444444444444444444",
                "infoHash": "4444444444444444444444444444444444444444"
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
    cfg.metadata.tmdb.base_url = tmdb_server.uri();
    cfg.metadata.tmdb.api_key = "test-tmdb".into();
    cfg.indexers.prowlarr.url = prowlarr_server.uri();
    cfg.indexers.prowlarr.api_key = "test-prowlarr".into();
    cfg.downloads.qbittorrent.url = qbit_server.uri();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();

    let jan_24 = chrono::NaiveDate::from_ymd_opt(2025, 1, 24).unwrap();
    let show = monitor::track_tv_show_at(&state, 99002, monitor::TrackMode::FutureOnly, jan_24)
        .await
        .unwrap();
    assert!(show.monitored);

    let eps = media::list_episodes(&pool, show.id).await.unwrap();
    assert!(!eps[0].monitored);
    assert_eq!(eps[0].status, "unmonitored");
    assert!(eps[1].monitored);
    assert_eq!(eps[1].status, "wanted");

    // Nothing grabbed on Jan 24 (E01 is unmonitored, E02 is future)
    let jan_search = monitor::search_wanted_episodes_at(&state, jan_24)
        .await
        .unwrap();
    assert_eq!(jan_search.torrents_grabbed, 0);

    // TMDB adds a newly announced E03 to Season 1
    drop(s1_initial);
    Mock::given(method("GET"))
        .and(path("/tv/99002/season/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "season_number": 1,
            "name": "Season 1",
            "episodes": [
                { "season_number": 1, "episode_number": 1, "name": "Kassa", "air_date": "2025-01-10" },
                { "season_number": 1, "episode_number": 2, "name": "That Would Be Me", "air_date": "2025-02-01" },
                { "season_number": 1, "episode_number": 3, "name": "Reckoning", "air_date": "2025-02-01" }
            ]
        })))
        .mount(&tmdb_server)
        .await;

    let feb_01 = chrono::NaiveDate::from_ymd_opt(2025, 2, 1).unwrap();
    let cycle = monitor::run_tv_monitor_cycle_at(&state, feb_01)
        .await
        .unwrap();
    assert_eq!(cycle.metadata.episodes_discovered, 1);
    assert_eq!(cycle.search.episodes_searched, 2);
    assert_eq!(cycle.search.torrents_grabbed, 2);

    let eps_after = media::list_episodes(&pool, show.id).await.unwrap();
    assert!(!eps_after[0].monitored);
    assert_eq!(eps_after[0].status, "unmonitored");
    assert_eq!(eps_after[1].status, "downloading");
    assert_eq!(eps_after[2].status, "downloading");

    // Untracking turns off show-level monitoring
    let untracked = monitor::untrack_tv_show(&state, 99002)
        .await
        .unwrap()
        .unwrap();
    assert!(!untracked.monitored);
}

#[tokio::test]
async fn track_future_only_preserves_approved_requests_and_partial_show_status() {
    let tmdb_server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/tv/99003"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": 99003,
            "name": "Smiling Test",
            "original_language": "en",
            "overview": "Test show.",
            "first_air_date": "2025-01-01",
            "status": "Returning Series",
            "number_of_seasons": 1,
            "seasons": [
                { "season_number": 1, "name": "Season 1", "episode_count": 4 }
            ]
        })))
        .mount(&tmdb_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/tv/99003/season/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "season_number": 1,
            "name": "Season 1",
            "episodes": [
                { "season_number": 1, "episode_number": 1, "name": "Ep 1", "air_date": "2025-01-01" },
                { "season_number": 1, "episode_number": 2, "name": "Ep 2", "air_date": "2025-01-08" },
                { "season_number": 1, "episode_number": 3, "name": "Ep 3", "air_date": "2025-01-15" },
                { "season_number": 1, "episode_number": 4, "name": "Ep 4", "air_date": "2025-02-15" }
            ]
        })))
        .mount(&tmdb_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.metadata.tmdb.base_url = tmdb_server.uri();
    cfg.metadata.tmdb.api_key = "test-tmdb".into();
    cfg.indexers.prowlarr.api_key = String::new();
    cfg.downloads.qbittorrent.url = String::new();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();

    let user = users::create_user(&pool, "u@test.local", "user1", "hash", "user", false, false)
        .await
        .unwrap();

    let show = media::upsert_tv_show(
        &pool,
        &media::UpsertTvShow {
            tmdb_id: 99003,
            imdb_id: None,
            title: "Smiling Test".into(),
            original_name: None,
            original_language: Some("en".into()),
            overview: String::new(),
            first_air_date: Some("2025-01-01".into()),
            year: Some(2025),
            poster_path: None,
            backdrop_path: None,
            show_status: Some("Returning Series".into()),
        },
    )
    .await
    .unwrap();
    let s1 = media::upsert_season(
        &pool,
        &media::UpsertSeason {
            tv_show_id: show.id,
            season_number: 1,
            name: "Season 1".into(),
            overview: String::new(),
            poster_path: None,
            air_date: None,
            episode_count: 4,
            monitored: false,
        },
    )
    .await
    .unwrap();
    media::upsert_episode(
        &pool,
        &media::UpsertEpisode {
            tv_show_id: show.id,
            season_id: s1.id,
            season_number: 1,
            episode_number: 1,
            title: "Ep 1".into(),
            overview: String::new(),
            air_date: Some("2025-01-01".into()),
            still_path: None,
            monitored: false,
        },
    )
    .await
    .unwrap();
    media::mark_episode_available(&pool, show.id, 1, 1, "/tv/Smiling/S01E01.mkv")
        .await
        .unwrap();

    // Approved single-episode request for S01E02
    db_requests::create_request_with_episodes(
        &pool,
        user.id,
        "tv",
        99003,
        None,
        Some(show.id),
        None,
        Some(&[EpisodeRef {
            season: 1,
            episode: 2,
        }]),
        "approved",
        None,
    )
    .await
    .unwrap();

    let jan_24 = chrono::NaiveDate::from_ymd_opt(2025, 1, 24).unwrap();
    let tracked = monitor::track_tv_show_at(&state, 99003, monitor::TrackMode::FutureOnly, jan_24)
        .await
        .unwrap();

    assert!(tracked.monitored);
    assert_eq!(tracked.status, "partial");

    let eps = media::list_episodes(&pool, show.id).await.unwrap();
    assert_eq!(eps[0].status, "available");
    // Approved S01E02 must remain monitored & wanted!
    assert!(eps[1].monitored);
    assert_eq!(eps[1].status, "wanted");
    // Unrequested past S01E03 stays unmonitored
    assert!(!eps[2].monitored);
    assert_eq!(eps[2].status, "unmonitored");
    // Future S01E04 is monitored & wanted
    assert!(eps[3].monitored);
    assert_eq!(eps[3].status, "wanted");
}

#[tokio::test]
async fn tv_monitor_circuit_breaker_aborts_after_consecutive_prowlarr_errors() {
    let prowlarr_server = MockServer::start().await;
    let qbit_server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .respond_with(ResponseTemplate::new(500).set_body_string("indexer error"))
        .expect(3)
        .mount(&prowlarr_server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.indexers.prowlarr.url = prowlarr_server.uri();
    cfg.indexers.prowlarr.api_key = "test-prowlarr".into();
    cfg.downloads.qbittorrent.url = qbit_server.uri();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();

    let show = media::upsert_tv_show(
        &pool,
        &media::UpsertTvShow {
            tmdb_id: 99004,
            imdb_id: None,
            title: "Timeout Show".into(),
            original_name: None,
            original_language: Some("en".into()),
            overview: String::new(),
            first_air_date: Some("2025-01-01".into()),
            year: Some(2025),
            poster_path: None,
            backdrop_path: None,
            show_status: Some("Returning Series".into()),
        },
    )
    .await
    .unwrap();
    media::set_tv_show_monitored(&pool, show.id, true)
        .await
        .unwrap();
    let s1 = media::upsert_season(
        &pool,
        &media::UpsertSeason {
            tv_show_id: show.id,
            season_number: 1,
            name: "Season 1".into(),
            overview: String::new(),
            poster_path: None,
            air_date: None,
            episode_count: 5,
            monitored: false,
        },
    )
    .await
    .unwrap();
    for ep_num in 1..=5 {
        media::upsert_episode(
            &pool,
            &media::UpsertEpisode {
                tv_show_id: show.id,
                season_id: s1.id,
                season_number: 1,
                episode_number: ep_num,
                title: format!("Ep {ep_num}"),
                overview: String::new(),
                air_date: Some("2025-01-01".into()),
                still_path: None,
                monitored: true,
            },
        )
        .await
        .unwrap();
    }

    let jan_24 = chrono::NaiveDate::from_ymd_opt(2025, 1, 24).unwrap();
    let summary = monitor::search_wanted_episodes_at(&state, jan_24)
        .await
        .unwrap();
    assert_eq!(summary.episodes_searched, 3);
    assert_eq!(summary.torrents_grabbed, 0);
}

#[tokio::test]
async fn tmdb_client_caches_discover_and_details_responses() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/trending/movie/week"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [{
                "id": 101,
                "title": "Cached Cinema",
                "overview": "Test",
                "release_date": "2025-05-01",
                "vote_average": 8.2
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/movie/101/recommendations"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [{
                "id": 202,
                "title": "Similar Film",
                "overview": "Recommended",
                "release_date": "2024-11-10",
                "vote_average": 7.6
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.metadata.tmdb.api_key = "test-tmdb-key".into();
    cfg.metadata.tmdb.base_url = server.uri();
    let client = TmdbClient::new(cfg.metadata.tmdb).unwrap();

    // Repeated calls must hit the wiremock server only once each
    let first = client.trending_movies().await.unwrap();
    let second = client.trending_movies().await.unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(second[0].title, "Cached Cinema");

    let recs1 = client.movie_recommendations(101).await.unwrap();
    let recs2 = client.movie_recommendations(101).await.unwrap();
    assert_eq!(recs1.len(), 1);
    assert_eq!(recs2[0].title, "Similar Film");
}

#[tokio::test]
async fn quality_profiles_and_blocklist_drive_scoring_and_retry() {
    let prowlarr_srv = MockServer::start().await;
    let qbit_srv = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "title": "Orbit.2025.2160p.WEB-DL.HEVC-BAD",
                "indexer": "IndexerA",
                "protocol": "torrent",
                "size": 8000000000i64,
                "seeders": 40,
                "infoHash": "aaaa1111bbbb2222cccc3333dddd4444eeee5555",
                "magnetUrl": "magnet:?xt=urn:btih:aaaa1111bbbb2222cccc3333dddd4444eeee5555"
            },
            {
                "title": "Orbit.2025.1080p.BluRay.x265-GOOD",
                "indexer": "IndexerB",
                "protocol": "torrent",
                "size": 4000000000i64,
                "seeders": 25,
                "infoHash": "1111222233334444555566667777888899990000",
                "magnetUrl": "magnet:?xt=urn:btih:1111222233334444555566667777888899990000"
            }
        ])))
        .mount(&prowlarr_srv)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/auth/login"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&qbit_srv)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&qbit_srv)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/torrents/delete"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&qbit_srv)
        .await;

    let raw_toml = format!(
        r#"
{}
[indexers.quality_profiles.4k-cinema]
preferred_resolutions = ["2160p", "1080p"]
upgrade_allowed = true
upgrade_until_score = 450
scoring_rules = [
  {{ name = "prefer_4k", keywords = ["2160p"], score = 260, negate = false }},
  {{ name = "prefer_1080p", keywords = ["1080p"], score = 120, negate = false }},
]
"#,
        include_str!("../config.example.toml")
    );
    let mut cfg = Config::parse_str(&raw_toml).unwrap();
    cfg.indexers.prowlarr.url = prowlarr_srv.uri();
    cfg.indexers.prowlarr.api_key = "prowlarr-key".into();
    cfg.downloads.qbittorrent.url = qbit_srv.uri();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();

    let movie = media::upsert_movie(
        &pool,
        &media::UpsertMovie {
            tmdb_id: 77701,
            imdb_id: None,
            title: "Orbit".into(),
            original_title: None,
            original_language: Some("en".into()),
            overview: String::new(),
            release_date: Some("2025-01-01".into()),
            year: Some(2025),
            poster_path: None,
            backdrop_path: None,
            runtime_minutes: Some(115),
        },
    )
    .await
    .unwrap();
    media::update_movie_quality_profile(&pool, movie.id, Some("4k-cinema"))
        .await
        .unwrap();
    let movie = media::find_movie_by_id(&pool, movie.id)
        .await
        .unwrap()
        .unwrap();

    // First auto-grab selects the 2160p release due to the 4k-cinema profile
    let first_dl = requests::auto_grab_movie(&state, &movie, None)
        .await
        .unwrap()
        .expect("should grab 4k release");
    assert!(first_dl.title.contains("2160p"));
    assert_eq!(
        first_dl.quality_label.as_deref(),
        Some("2160p · WEB-DL · HEVC")
    );

    // Blocklist & Retry cancels the 4k release, records it in blocklist, and grabs the 1080p fallback
    let next_dl = requests::blocklist_and_retry_download(&state, first_dl.id, "stalled")
        .await
        .unwrap()
        .expect("should grab fallback 1080p release");
    assert!(next_dl.title.contains("1080p"));
    let bl = mediarr::db::blocklist::list_for_movie(&pool, movie.id)
        .await
        .unwrap();
    assert_eq!(bl.len(), 1);
    assert!(bl[0].release_title.contains("2160p"));
}

#[tokio::test]
async fn monitored_upcoming_movie_waits_for_release_date_and_supports_upgrade() {
    let prowlarr_srv = MockServer::start().await;
    let qbit_srv = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "title": "Future.Film.2025.2160p.BluRay.HEVC-UPG",
                "indexer": "IndexerA",
                "protocol": "torrent",
                "size": 9000000000i64,
                "seeders": 30,
                "infoHash": "ffff111122223333444455556666777788889999",
                "magnetUrl": "magnet:?xt=urn:btih:ffff111122223333444455556666777788889999"
            }
        ])))
        .mount(&prowlarr_srv)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/auth/login"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&qbit_srv)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&qbit_srv)
        .await;

    let raw_toml = format!(
        r#"
{}
[indexers.quality_profiles.upgradeable]
preferred_resolutions = ["2160p", "1080p"]
upgrade_allowed = true
upgrade_until_score = 400
"#,
        include_str!("../config.example.toml")
    );
    let mut cfg = Config::parse_str(&raw_toml).unwrap();
    cfg.indexers.prowlarr.url = prowlarr_srv.uri();
    cfg.indexers.prowlarr.api_key = "key".into();
    cfg.downloads.qbittorrent.url = qbit_srv.uri();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();

    let movie = media::upsert_movie(
        &pool,
        &media::UpsertMovie {
            tmdb_id: 77702,
            imdb_id: None,
            title: "Future Film".into(),
            original_title: None,
            original_language: Some("en".into()),
            overview: String::new(),
            release_date: Some("2025-06-15".into()),
            year: Some(2025),
            poster_path: None,
            backdrop_path: None,
            runtime_minutes: Some(120),
        },
    )
    .await
    .unwrap();
    media::set_movie_monitored(&pool, movie.id, true)
        .await
        .unwrap();

    // Before release date: must not search or grab
    let june_10 = chrono::NaiveDate::from_ymd_opt(2025, 6, 10).unwrap();
    let before = monitor::search_wanted_movies_at(&state, june_10)
        .await
        .unwrap();
    assert_eq!(before.movies_searched, 0);
    assert_eq!(before.torrents_grabbed, 0);

    // On release date: searches and grabs
    let june_15 = chrono::NaiveDate::from_ymd_opt(2025, 6, 15).unwrap();
    let on_day = monitor::search_wanted_movies_at(&state, june_15)
        .await
        .unwrap();
    assert_eq!(on_day.movies_searched, 1);
    assert_eq!(on_day.torrents_grabbed, 1);

    // Mark movie available at a low quality score under an upgradeable profile -> monitor grabs upgrade
    for dl in mediarr::db::downloads::list_active(&pool).await.unwrap() {
        mediarr::db::downloads::update_status(&pool, dl.id, "imported", None)
            .await
            .unwrap();
    }
    media::update_movie_status(&pool, movie.id, "available", Some("/tmp/old.mkv"))
        .await
        .unwrap();
    media::update_movie_quality(&pool, movie.id, Some("720p · WEBRip"), Some(50))
        .await
        .unwrap();
    media::update_movie_quality_profile(&pool, movie.id, Some("upgradeable"))
        .await
        .unwrap();

    let upgrade = monitor::search_wanted_movies_at(&state, june_15)
        .await
        .unwrap();
    assert_eq!(upgrade.upgrades_grabbed, 1);
}

#[tokio::test]
async fn anime_absolute_episode_and_manual_import_with_quality_recording() {
    use mediarr::services::importer;

    let tmp = TempDir::new().unwrap();
    let dl_dir = tmp.path().join("downloads").join("anime_pack");
    let tv_dir = tmp.path().join("tv");
    fs::create_dir_all(&dl_dir).unwrap();
    fs::create_dir_all(&tv_dir).unwrap();

    // Anime absolute episode 4 maps to S02E01 when Season 1 has 3 episodes
    let ep4_file = dl_dir.join("[SubGroup] Starblade - 004 [1080p][HEVC].mkv");
    fs::write(&ep4_file, vec![0u8; 2048]).unwrap();
    let unparseable = dl_dir.join("weird_bonus_clip.mkv");
    fs::write(&unparseable, vec![0u8; 2048]).unwrap();

    assert_eq!(
        importer::parse_absolute_episode_number("[SubGroup] Starblade - 004 [1080p][HEVC].mkv"),
        Some(4)
    );

    let pool = db::connect_in_memory().await.unwrap();
    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.media.tv_directory = tv_dir.clone();
    cfg.media.download_directory = tmp.path().join("downloads");

    let show = media::upsert_tv_show(
        &pool,
        &media::UpsertTvShow {
            tmdb_id: 88801,
            imdb_id: None,
            title: "Starblade".into(),
            original_name: None,
            original_language: Some("ja".into()),
            overview: String::new(),
            first_air_date: Some("2024-01-01".into()),
            year: Some(2024),
            poster_path: None,
            backdrop_path: None,
            show_status: Some("Returning Series".into()),
        },
    )
    .await
    .unwrap();
    let s1 = media::upsert_season(
        &pool,
        &media::UpsertSeason {
            tv_show_id: show.id,
            season_number: 1,
            name: "Season 1".into(),
            overview: String::new(),
            poster_path: None,
            air_date: None,
            episode_count: 3,
            monitored: true,
        },
    )
    .await
    .unwrap();
    let s2 = media::upsert_season(
        &pool,
        &media::UpsertSeason {
            tv_show_id: show.id,
            season_number: 2,
            name: "Season 2".into(),
            overview: String::new(),
            poster_path: None,
            air_date: None,
            episode_count: 2,
            monitored: true,
        },
    )
    .await
    .unwrap();
    for ep in 1..=3 {
        media::upsert_episode(
            &pool,
            &media::UpsertEpisode {
                tv_show_id: show.id,
                season_id: s1.id,
                season_number: 1,
                episode_number: ep,
                title: format!("Arc1 Ep{ep}"),
                overview: String::new(),
                air_date: None,
                still_path: None,
                monitored: true,
            },
        )
        .await
        .unwrap();
    }
    for ep in 1..=2 {
        media::upsert_episode(
            &pool,
            &media::UpsertEpisode {
                tv_show_id: show.id,
                season_id: s2.id,
                season_number: 2,
                episode_number: ep,
                title: format!("Arc2 Ep{ep}"),
                overview: String::new(),
                air_date: None,
                still_path: None,
                monitored: true,
            },
        )
        .await
        .unwrap();
    }

    let dl = mediarr::db::downloads::create_download_with_quality(
        &pool,
        &mediarr::db::downloads::NewDownload {
            media_type: "tv".into(),
            movie_id: None,
            tv_show_id: Some(show.id),
            season_number: Some(2),
            episode_number: None,
            request_id: None,
            title: "[SubGroup] Starblade - 004 [1080p][HEVC]".into(),
            indexer_name: "Nyaa".into(),
            info_hash: None,
            download_url: "magnet:?xt=urn:btih:1234".into(),
            size_bytes: 2048,
        },
        Some("1080p · HEVC"),
        Some(260),
    )
    .await
    .unwrap();
    mediarr::db::downloads::update_progress(
        &pool,
        dl.id,
        None,
        "uploading",
        1.0,
        Some(dl_dir.to_str().unwrap()),
        "completed",
    )
    .await
    .unwrap();
    let dl = mediarr::db::downloads::find_by_id(&pool, dl.id)
        .await
        .unwrap()
        .unwrap();

    // Auto-import matches absolute episode 004 -> S02E01 and records quality metadata
    let auto_sum = importer::import_download_with_min_bytes(&pool, &cfg.media, &dl, 0)
        .await
        .unwrap();
    assert_eq!(auto_sum.files_imported, 1);
    let eps = media::list_episodes(&pool, show.id).await.unwrap();
    let s2e1 = eps
        .iter()
        .find(|e| e.season_number == 2 && e.episode_number == 1)
        .unwrap();
    assert_eq!(s2e1.status, "available");
    assert_eq!(s2e1.quality_label.as_deref(), Some("1080p · HEVC"));
    assert_eq!(s2e1.quality_score, Some(260));

    // Manual import maps the unparseable clip explicitly to S02E02
    let manual_sum = importer::import_download_manual(
        &pool,
        &cfg.media,
        &dl,
        &[importer::ManualImportMapping {
            rel_path: "weird_bonus_clip.mkv".into(),
            season_number: Some(2),
            episode_number: Some(2),
        }],
    )
    .await
    .unwrap();
    assert_eq!(manual_sum.files_imported, 1);
    let eps_after = media::list_episodes(&pool, show.id).await.unwrap();
    let s2e2 = eps_after
        .iter()
        .find(|e| e.season_number == 2 && e.episode_number == 2)
        .unwrap();
    assert_eq!(s2e2.status, "available");
}

#[test]
fn taste_recommendations_rank_by_consensus_exclude_owned_and_apply_language_affinity() {
    use std::collections::HashSet;

    use mediarr::integrations::tmdb::MediaSummary;
    use mediarr::services::recommendations::{
        RecommendationSeed, compute_language_shares, rank_recommendations, select_diverse_seeds,
    };

    let make_movie = |id: i64, title: &str, vote: f64, lang: &str, genres: Vec<i64>| MediaSummary {
        tmdb_id: id,
        kind: MediaKind::Movie,
        title: title.into(),
        overview: String::new(),
        year: Some(2020),
        poster_path: None,
        backdrop_path: None,
        vote_average: vote,
        original_language: Some(lang.into()),
        genre_ids: genres,
    };

    let seeds = vec![
        RecommendationSeed {
            tmdb_id: 10,
            title: "Dune".into(),
            weight: 1.35,
        },
        RecommendationSeed {
            tmdb_id: 20,
            title: "Blade Runner 2049".into(),
            weight: 1.20,
        },
    ];

    let seed_candidates = vec![
        (
            10,
            vec![
                make_movie(20, "Blade Runner 2049", 8.0, "en", vec![878]), // already owned
                make_movie(101, "Solo Hit", 8.5, "fr", vec![18]),
                make_movie(102, "Arrival", 7.9, "en", vec![878, 18]),
            ],
        ),
        (
            20,
            vec![
                make_movie(103, "Japanese Sci-Fi", 7.8, "ja", vec![878]),
                make_movie(102, "Arrival", 7.9, "en", vec![878, 18]),
            ],
        ),
    ];

    let owned: HashSet<i64> = [10, 20].into_iter().collect();
    let lang_shares = compute_language_shares([Some("en"), Some("en"), Some("ja")].into_iter());

    let ranked = rank_recommendations(&seeds, &seed_candidates, &owned, &lang_shares, 10);
    assert!(
        ranked.iter().all(|r| !owned.contains(&r.summary.tmdb_id)),
        "owned library titles must be excluded"
    );
    assert_eq!(ranked.len(), 3);
    assert_eq!(
        ranked[0].summary.title, "Arrival",
        "multi-seed consensus candidate should rank first"
    );
    assert_eq!(ranked[0].matched_seeds.len(), 2);
    assert!(ranked[0].matched_seeds.contains(&"Dune".to_string()));
    assert!(
        ranked[0]
            .matched_seeds
            .contains(&"Blade Runner 2049".to_string())
    );

    // Diverse seed selection keeps recent items and samples across older entries
    let many_seeds: Vec<RecommendationSeed> = (1..=20)
        .map(|i| RecommendationSeed {
            tmdb_id: i,
            title: format!("Movie {i}"),
            weight: 1.0,
        })
        .collect();
    let picked = select_diverse_seeds(many_seeds, 8);
    assert_eq!(picked.len(), 8);
    assert_eq!(picked[0].tmdb_id, 1);
    assert_eq!(picked[4].tmdb_id, 5);
    assert_eq!(
        picked.last().unwrap().tmdb_id,
        20,
        "should sample all the way to the oldest entries in the library"
    );
}

#[tokio::test]
async fn infer_collection_recommendations_combines_movies_tv_and_similar_fallback() {
    use mediarr::services::recommendations;

    let tmdb = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/movie/438631/recommendations"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [
                {
                    "id": 335984,
                    "title": "Blade Runner 2049",
                    "overview": "Owned seed.",
                    "release_date": "2017-10-04",
                    "vote_average": 8.0,
                    "original_language": "en",
                    "genre_ids": [878, 18]
                },
                {
                    "id": 329865,
                    "title": "Arrival",
                    "overview": "Linguist meets aliens.",
                    "release_date": "2016-11-10",
                    "vote_average": 7.9,
                    "original_language": "en",
                    "genre_ids": [878, 18]
                }
            ]
        })))
        .mount(&tmdb)
        .await;

    Mock::given(method("GET"))
        .and(path("/movie/335984/recommendations"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [
                {
                    "id": 329865,
                    "title": "Arrival",
                    "overview": "Linguist meets aliens.",
                    "release_date": "2016-11-10",
                    "vote_average": 7.9,
                    "original_language": "en",
                    "genre_ids": [878, 18]
                },
                {
                    "id": 264660,
                    "title": "Ex Machina",
                    "overview": "AI Turing test.",
                    "release_date": "2015-01-21",
                    "vote_average": 7.6,
                    "original_language": "en",
                    "genre_ids": [878, 18]
                }
            ]
        })))
        .mount(&tmdb)
        .await;

    // Severance has empty /recommendations -> should automatically fall back to /similar
    Mock::given(method("GET"))
        .and(path("/tv/95396/recommendations"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": []
        })))
        .mount(&tmdb)
        .await;
    Mock::given(method("GET"))
        .and(path("/tv/95396/similar"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "results": [
                {
                    "id": 70523,
                    "name": "Dark",
                    "overview": "Time travel mystery.",
                    "first_air_date": "2017-12-01",
                    "vote_average": 8.4,
                    "original_language": "de",
                    "genre_ids": [18, 9648, 10765]
                }
            ]
        })))
        .mount(&tmdb)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.metadata.tmdb.base_url = tmdb.uri();
    cfg.metadata.tmdb.api_key = "tmdb-key".into();

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();
    let user = register_user(&state, "alice@test.local", "alice", "password123", false)
        .await
        .unwrap();

    for (tmdb_id, title, year) in [(438631, "Dune", 2021), (335984, "Blade Runner 2049", 2017)] {
        let m = media::upsert_movie(
            &pool,
            &media::UpsertMovie {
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
        media::update_movie_status(&pool, m.id, "available", None)
            .await
            .unwrap();
    }

    media::upsert_tv_show(
        &pool,
        &media::UpsertTvShow {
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

    let recs = recommendations::infer_collection_recommendations(&state, user.id, 12).await;
    assert!(recs.error.is_none());
    assert_eq!(recs.movie_library_count, 2);
    assert_eq!(recs.tv_library_count, 1);
    assert_eq!(recs.movies.len(), 2);
    assert_eq!(recs.movies[0].summary.title, "Arrival");
    assert_eq!(recs.movies[0].matched_seeds.len(), 2);
    assert!(
        recs.movies.iter().all(|m| m.summary.tmdb_id != 335984),
        "owned movie must not be suggested"
    );
    assert_eq!(recs.tv.len(), 1);
    assert_eq!(recs.tv[0].summary.title, "Dark");
    assert_eq!(recs.tv[0].matched_seeds, vec!["Severance".to_string()]);
}

#[test]
fn scorer_enforces_size_guardrails_and_indexer_flag_bonuses() {
    use std::collections::BTreeMap;

    let bad_cfg = r#"
[indexers.prowlarr]
min_size_mb = 5000
max_size_mb = 1000
"#;
    assert!(Config::parse_str(bad_cfg).is_err());

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.indexers.prowlarr.min_size_mb = Some(500);
    cfg.indexers.prowlarr.max_size_mb = Some(10_000);
    cfg.indexers.prowlarr.max_season_size_mb = Some(40_000);
    cfg.indexers.indexer_flag_scores =
        BTreeMap::from([("freeleech".to_string(), 40), ("internal".to_string(), 15)]);

    let mib: i64 = 1024 * 1024;
    let releases = vec![
        ProwlarrRelease {
            guid: "tiny".into(),
            title: "Dune.2021.1080p.WEB-DL.x265".into(),
            indexer: "Tracker".into(),
            indexer_id: 1,
            size: 120 * mib,
            seeders: Some(50),
            leechers: Some(2),
            protocol: "torrent".into(),
            download_url: Some("magnet:?xt=urn:btih:111".into()),
            magnet_url: None,
            info_hash: Some("111".into()),
            info_url: None,
            publish_date: None,
            indexer_flags: vec![],
        },
        ProwlarrRelease {
            guid: "huge".into(),
            title: "Dune.2021.2160p.REMUX.BluRay".into(),
            indexer: "Tracker".into(),
            indexer_id: 1,
            size: 30_000 * mib,
            seeders: Some(50),
            leechers: Some(2),
            protocol: "torrent".into(),
            download_url: Some("magnet:?xt=urn:btih:222".into()),
            magnet_url: None,
            info_hash: Some("222".into()),
            info_url: None,
            publish_date: None,
            indexer_flags: vec![],
        },
        ProwlarrRelease {
            guid: "normal".into(),
            title: "Dune.2021.1080p.WEB-DL.x265".into(),
            indexer: "Tracker".into(),
            indexer_id: 1,
            size: 4_000 * mib,
            seeders: Some(20),
            leechers: Some(2),
            protocol: "torrent".into(),
            download_url: Some("magnet:?xt=urn:btih:333".into()),
            magnet_url: None,
            info_hash: Some("333".into()),
            info_url: None,
            publish_date: None,
            indexer_flags: vec![],
        },
        ProwlarrRelease {
            guid: "freeleech".into(),
            title: "Dune.2021.1080p.WEB-DL.x265".into(),
            indexer: "Tracker".into(),
            indexer_id: 1,
            size: 4_000 * mib,
            seeders: Some(20),
            leechers: Some(2),
            protocol: "torrent".into(),
            download_url: Some("magnet:?xt=urn:btih:444".into()),
            magnet_url: None,
            info_hash: Some("444".into()),
            info_url: None,
            publish_date: None,
            indexer_flags: vec!["G_Freeleech".into(), "freeleech".into(), "Internal".into()],
        },
    ];

    let scored = score_releases_for_target_with_title(
        releases,
        &cfg.indexers,
        ReleaseTarget::Movie,
        Some("Dune"),
    );

    assert_eq!(scored[0].release.guid, "freeleech");
    assert!(!scored[0].rejected);
    assert_eq!(scored[1].release.guid, "normal");
    assert_eq!(
        scored[0].score - scored[1].score,
        55,
        "freeleech (+40) + internal (+15) should apply once each"
    );

    let tiny = scored.iter().find(|r| r.release.guid == "tiny").unwrap();
    assert!(tiny.rejected);
    assert!(
        tiny.matched_rules
            .iter()
            .any(|m| m.contains("below-min-size"))
    );

    let huge = scored.iter().find(|r| r.release.guid == "huge").unwrap();
    assert!(huge.rejected);
    assert!(
        huge.matched_rules
            .iter()
            .any(|m| m.contains("above-max-size"))
    );

    // TV season pack uses max_season_size_mb (40 GiB) rather than max_size_mb (10 GiB)
    let season_pack = ProwlarrRelease {
        guid: "s01-pack".into(),
        title: "Severance.S01.1080p.WEB-DL.x265".into(),
        indexer: "Tracker".into(),
        indexer_id: 1,
        size: 25_000 * mib,
        seeders: Some(15),
        leechers: Some(1),
        protocol: "torrent".into(),
        download_url: Some("magnet:?xt=urn:btih:555".into()),
        magnet_url: None,
        info_hash: Some("555".into()),
        info_url: None,
        publish_date: None,
        indexer_flags: vec![],
    };
    let tv_scored = score_releases_for_target_with_title(
        vec![season_pack],
        &cfg.indexers,
        ReleaseTarget::TvSeason(1),
        Some("Severance"),
    );
    assert!(!tv_scored[0].rejected);
}

#[tokio::test]
async fn tv_monitor_upgrades_available_episodes_under_upgrade_profile() {
    let prowlarr = MockServer::start().await;
    let qbit = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "guid": "ep-4k",
                "title": "Severance.S01E01.2160p.WEB-DL.x265",
                "indexer": "MockTracker",
                "indexerId": 1,
                "size": 4500000000i64,
                "seeders": 30,
                "leechers": 2,
                "protocol": "torrent",
                "magnetUrl": "magnet:?xt=urn:btih:aaa111222333444555666777888999000aaabbb",
                "infoHash": "aaa111222333444555666777888999000aaabbb"
            }
        ])))
        .mount(&prowlarr)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/auth/login"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&qbit)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&qbit)
        .await;

    let toml = format!(
        r#"
[indexers]
default_quality_profile = "4k-upgrade"

[indexers.prowlarr]
url = "{prowlarr}"
api_key = "prowlarr-key"
min_seeders = 1

[indexers.quality_profiles.4k-upgrade]
preferred_resolutions = ["2160p", "1080p"]
upgrade_allowed = true
upgrade_until_score = 450
scoring_rules = [
  {{ name = "prefer_4k", keywords = ["2160p"], score = 260, negate = false }},
  {{ name = "prefer_webdl", keywords = ["web-dl"], score = 80, negate = false }},
]

[downloads.qbittorrent]
url = "{qbit}"
username = "admin"
password = "secret"
"#,
        prowlarr = prowlarr.uri(),
        qbit = qbit.uri(),
    );

    let cfg = Config::parse_str(&toml).unwrap();
    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();

    let show = media::upsert_tv_show(
        &pool,
        &media::UpsertTvShow {
            tmdb_id: 95396,
            imdb_id: Some("tt11280740".into()),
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
    let season = media::upsert_season(
        &pool,
        &media::UpsertSeason {
            tv_show_id: show.id,
            season_number: 1,
            name: "Season 1".into(),
            overview: String::new(),
            poster_path: None,
            air_date: Some("2022-02-18".into()),
            episode_count: 1,
            monitored: true,
        },
    )
    .await
    .unwrap();
    media::upsert_episode(
        &pool,
        &media::UpsertEpisode {
            tv_show_id: show.id,
            season_id: season.id,
            season_number: 1,
            episode_number: 1,
            title: "Good News About Hell".into(),
            overview: String::new(),
            air_date: Some("2022-02-18".into()),
            still_path: None,
            monitored: true,
        },
    )
    .await
    .unwrap();
    media::mark_episode_available_with_quality(
        &pool,
        show.id,
        1,
        1,
        "/tv/Severance/Season 01/S01E01.mkv",
        Some("720p · HDTV"),
        Some(120),
    )
    .await
    .unwrap();

    let first = mediarr::services::monitor::search_wanted_episodes_at(
        &state,
        chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(first.torrents_grabbed, 1);
    assert_eq!(first.upgrades_grabbed, 1);

    // Episode remains available while the upgrade is downloading
    let eps = media::list_episodes(&pool, show.id).await.unwrap();
    assert_eq!(eps[0].status, "available");

    // Second pass while upgrade download is active grabs nothing
    let second = mediarr::services::monitor::search_wanted_episodes_at(
        &state,
        chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(second.torrents_grabbed, 0);
    assert_eq!(second.upgrades_grabbed, 0);
}

#[tokio::test]
async fn stalled_torrent_auto_blocklists_and_grabs_replacement() {
    use mediarr::db::{blocklist, downloads};
    use mediarr::services::worker;

    let prowlarr = MockServer::start().await;
    let qbit = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v2/auth/login"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&qbit)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/torrents/delete"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&qbit)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/torrents/add"))
        .respond_with(ResponseTemplate::new(200).set_body_string("Ok."))
        .mount(&qbit)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "guid": "stalled-one",
                "title": "Dune.2021.1080p.WEB-DL.DEAD",
                "indexer": "MockTracker",
                "indexerId": 1,
                "size": 4000000000i64,
                "seeders": 40,
                "leechers": 0,
                "protocol": "torrent",
                "magnetUrl": "magnet:?xt=urn:btih:deadbeef00000000000000000000000000000001",
                "infoHash": "deadbeef00000000000000000000000000000001"
            },
            {
                "guid": "healthy-alt",
                "title": "Dune.2021.1080p.BluRay.HEALTHY",
                "indexer": "MockTracker",
                "indexerId": 1,
                "size": 4500000000i64,
                "seeders": 25,
                "leechers": 1,
                "protocol": "torrent",
                "magnetUrl": "magnet:?xt=urn:btih:feedface00000000000000000000000000000002",
                "infoHash": "feedface00000000000000000000000000000002"
            }
        ])))
        .mount(&prowlarr)
        .await;

    let mut cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    cfg.indexers.prowlarr.url = prowlarr.uri();
    cfg.indexers.prowlarr.api_key = "prowlarr-key".into();
    cfg.downloads.qbittorrent.url = qbit.uri();
    cfg.downloads.qbittorrent.stalled_timeout_minutes = 60;
    cfg.downloads.qbittorrent.auto_retry_failed = true;

    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();

    let movie = media::upsert_movie(
        &pool,
        &media::UpsertMovie {
            tmdb_id: 438631,
            imdb_id: Some("tt1160419".into()),
            title: "Dune".into(),
            original_title: None,
            original_language: Some("en".into()),
            overview: String::new(),
            release_date: Some("2021-10-22".into()),
            year: Some(2021),
            poster_path: None,
            backdrop_path: None,
            runtime_minutes: Some(155),
        },
    )
    .await
    .unwrap();
    media::update_movie_status(&pool, movie.id, "downloading", None)
        .await
        .unwrap();

    let dl = downloads::create_download(
        &pool,
        &downloads::NewDownload {
            media_type: "movie".into(),
            movie_id: Some(movie.id),
            tv_show_id: None,
            season_number: None,
            episode_number: None,
            request_id: None,
            title: "Dune.2021.1080p.WEB-DL.DEAD".into(),
            indexer_name: "MockTracker".into(),
            info_hash: Some("deadbeef00000000000000000000000000000001".into()),
            download_url: "magnet:?xt=urn:btih:deadbeef00000000000000000000000000000001".into(),
            size_bytes: 4_000_000_000,
        },
    )
    .await
    .unwrap();
    downloads::update_status(&pool, dl.id, "downloading", None)
        .await
        .unwrap();

    Mock::given(method("GET"))
        .and(path("/api/v2/torrents/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {
                "hash": "deadbeef00000000000000000000000000000001",
                "name": "Dune.2021.1080p.WEB-DL.DEAD",
                "state": "stalledDL",
                "progress": 0.12,
                "size": 4000000000i64,
                "dlspeed": 0,
                "eta": 8640000,
                "category": "mediarr-movies",
                "tags": dl.tag,
                "save_path": "/downloads",
                "content_path": "/downloads/dune"
            }
        ])))
        .mount(&qbit)
        .await;

    let t0 = chrono::Utc::now();
    // 1. First poll marks stalled_since without failing yet
    worker::sync_downloads_once_at(&state, 60, t0)
        .await
        .unwrap();
    let after_t0 = downloads::find_by_id(&pool, dl.id).await.unwrap().unwrap();
    assert_eq!(after_t0.status, "downloading");
    assert!(after_t0.stalled_since.is_some());

    // 2. Poll after 30 minutes is still within the 60-minute timeout
    worker::sync_downloads_once_at(&state, 60, t0 + chrono::Duration::minutes(30))
        .await
        .unwrap();
    let after_t30 = downloads::find_by_id(&pool, dl.id).await.unwrap().unwrap();
    assert_eq!(after_t30.status, "downloading");

    // 3. Poll after 65 minutes triggers auto-blocklist + replacement grab
    worker::sync_downloads_once_at(&state, 60, t0 + chrono::Duration::minutes(65))
        .await
        .unwrap();
    let old_dl = downloads::find_by_id(&pool, dl.id).await.unwrap().unwrap();
    assert_eq!(old_dl.status, "failed");

    let bl = blocklist::list_for_movie(&pool, movie.id).await.unwrap();
    assert_eq!(bl.len(), 1);
    assert!(bl[0].reason.starts_with("Auto-blocklisted:"));

    let all_dls = downloads::list_all(&pool, 10).await.unwrap();
    assert_eq!(all_dls.len(), 2);
    let replacement = all_dls.iter().find(|d| d.id != dl.id).unwrap();
    assert_eq!(replacement.title, "Dune.2021.1080p.BluRay.HEALTHY");
    assert_eq!(replacement.status, "downloading");
}

#[tokio::test]
async fn auth_rate_limiter_and_session_purge_work() {
    use mediarr::db::users;
    use mediarr::services::rate_limit::AuthRateLimiter;
    use mediarr::services::worker;
    use std::time::{Duration, Instant};

    let limiter = AuthRateLimiter::new(2, Duration::from_secs(60));
    let t0 = Instant::now();
    let keys = vec![
        "login-ip:1.2.3.4".to_string(),
        "login-acct:alice".to_string(),
    ];

    assert!(limiter.check_at(&keys, t0).is_none());
    limiter.record_attempt_at(&keys, t0);
    assert!(
        limiter
            .check_at(&keys, t0 + Duration::from_secs(1))
            .is_none()
    );
    limiter.record_attempt_at(&keys, t0 + Duration::from_secs(2));
    let retry = limiter.check_at(&keys, t0 + Duration::from_secs(10));
    assert!(retry.is_some_and(|s| (49..=60).contains(&s)));

    // Clearing account key alone still leaves IP blocked until window expires
    limiter.clear("login-acct:alice");
    assert!(
        limiter
            .check_at(&keys, t0 + Duration::from_secs(10))
            .is_some()
    );
    // After window passes, both buckets expire cleanly
    assert!(
        limiter
            .check_at(&keys, t0 + Duration::from_secs(65))
            .is_none()
    );

    // Verify expired session & OIDC state purge leaves active rows untouched
    let cfg = Config::parse_str(include_str!("../config.example.toml")).unwrap();
    let pool = db::connect_in_memory().await.unwrap();
    let state = AppState::new(cfg, pool.clone()).unwrap();
    let user = register_user(&state, "alice@test.local", "alice", "password123", false)
        .await
        .unwrap();

    let past = chrono::Utc::now() - chrono::Duration::hours(2);
    let future = chrono::Utc::now() + chrono::Duration::hours(2);
    users::create_session(&pool, "expired_hash", user.id, past)
        .await
        .unwrap();
    users::create_session(&pool, "active_hash", user.id, future)
        .await
        .unwrap();
    users::save_oidc_state(&pool, "new_state", "n2", "v2", future)
        .await
        .unwrap();
    users::save_oidc_state(&pool, "old_state", "n1", "v1", past)
        .await
        .unwrap();

    let (sessions_purged, oidc_purged) = worker::purge_expired_auth_records(&state).await.unwrap();
    assert_eq!(sessions_purged, 1);
    assert_eq!(oidc_purged, 1);
    assert!(
        users::find_user_by_session(&pool, "active_hash")
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        users::take_oidc_state(&pool, "new_state")
            .await
            .unwrap()
            .is_some()
    );
}

#[test]
fn icalendar_renderer_produces_valid_rfc5545_feed() {
    use mediarr::db::media::{CalendarEpisodeItem, Movie};
    use mediarr::services::calendar::{CalendarFeedKind, render_icalendar};

    let ep = CalendarEpisodeItem {
        tv_show_id: 1,
        tmdb_id: 95396,
        show_title: "Severance; Part, 1".into(),
        poster_path: None,
        season_number: 2,
        episode_number: 3,
        episode_title: "Who Is Alive?".into(),
        air_date: "2026-05-10".into(),
        status: "wanted".into(),
        monitored: true,
    };
    let movie = Movie {
        id: 1,
        tmdb_id: 438631,
        imdb_id: None,
        title: "Dune: Messiah".into(),
        original_title: None,
        original_language: Some("en".into()),
        preferred_languages: None,
        prefer_dual_audio: None,
        strict_languages: None,
        quality_profile: None,
        quality_label: None,
        quality_score: None,
        monitored: true,
        overview: "Long journey across Arrakis.".into(),
        release_date: Some("2026-12-18".into()),
        year: Some(2026),
        poster_path: None,
        backdrop_path: None,
        runtime_minutes: Some(160),
        status: "requested".into(),
        file_path: None,
        created_at: String::new(),
        updated_at: String::new(),
    };

    let now = chrono::DateTime::parse_from_rfc3339("2026-05-01T12:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let ics = render_icalendar(
        std::slice::from_ref(&ep),
        std::slice::from_ref(&movie),
        CalendarFeedKind::All,
        "https://media.example.com/",
        now,
    );

    assert!(ics.starts_with("BEGIN:VCALENDAR\r\n"));
    assert!(ics.ends_with("END:VCALENDAR\r\n"));
    assert!(ics.contains("UID:mediarr-tv-95396-s02e03@mediarr\r\n"));
    assert!(ics.contains("DTSTART;VALUE=DATE:20260510\r\n"));
    assert!(ics.contains("DTEND;VALUE=DATE:20260511\r\n"));
    assert!(ics.contains("Severance\\; Part\\, 1"));
    assert!(ics.contains("UID:mediarr-movie-438631@mediarr\r\n"));
    assert!(ics.contains("DTSTART;VALUE=DATE:20261218\r\n"));
    assert!(ics.contains("DTEND;VALUE=DATE:20261219\r\n"));
    assert!(ics.contains("URL:https://media.example.com/movie/438631\r\n"));

    // Verify RFC 5545 75-octet line folding
    for line in ics.split("\r\n") {
        assert!(line.len() <= 75, "ICS line exceeded 75 octets: {line}");
    }

    let movies_only = render_icalendar(
        &[ep],
        &[movie],
        CalendarFeedKind::Movie,
        "https://media.example.com",
        now,
    );
    assert!(!movies_only.contains("mediarr-tv-95396"));
    assert!(movies_only.contains("mediarr-movie-438631"));
}
