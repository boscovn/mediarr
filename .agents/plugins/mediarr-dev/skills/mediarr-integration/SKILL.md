---
name: mediarr-integration
description: >-
  Runbook for implementing, modifying, or debugging Mediarr external integrations
  (TMDB metadata, Prowlarr torrent-only indexers, qBittorrent Web API v2, and
  OIDC/Authelia+LLDAP auth) and writing wiremock integration tests.
---

# Mediarr External Integrations

Use this skill when adding or changing HTTP clients in `src/integrations/` or `src/services/oidc.rs`, release scoring in `src/services/scorer.rs`, or post-download importing in `src/services/importer.rs`.

## Integration Contracts

1. **Configuration first (`src/config.rs` & `config.example.toml`)**:
   - Every integration URL, credential, and tuning parameter belongs in `config.toml`.
   - Always make `base_url` / `url` configurable so `wiremock::MockServer` tests can point at `server.uri()`.
   - Add validation in `Config::validate()` and surface a `health_check() -> HealthStatus` on `/admin/status` (redacting secrets).

2. **TMDB (`src/integrations/tmdb.rs`)**:
   - Auto-detects v4 JWT Read Access Token (`Bearer`) vs v3 API key (`?api_key=`).
   - Uses `append_to_response=external_ids` on movie/TV details to obtain `imdb_id`.

3. **Prowlarr (`src/integrations/prowlarr.rs` & `src/services/scorer.rs`)**:
   - **Torrent-only invariant**: Always filter `r.is_torrent() && r.preferred_download_link().is_some()`. Never pass through NZB/Usenet releases.
   - Use `score_releases_for_target` with `ReleaseTarget::Movie`, `ReleaseTarget::TvSeason(s)`, or `ReleaseTarget::TvEpisode { season, episode }` so season packs and individual episodes rank accurately and wrong episodes/seasons are rejected.

4. **qBittorrent Web API v2 (`src/integrations/qbittorrent.rs`)**:
   - Tag every submitted torrent with `mediarr-{download_id}` so `src/services/worker.rs` can reconcile `info_hash` reliably even for redirect `.torrent` URLs.
   - **qBittorrent 5.3+ compatibility**:
     - Always send `Referer` and `Origin` headers matching `base_url` on POST requests (`login`, `add`, `delete`) to satisfy CSRF protection.
     - Accept **both** `HTTP 204 No Content` (qBittorrent 5.3+) and `HTTP 200` with `"Ok."` (older versions) on `/api/v2/auth/login`, while rejecting `"Fails."` or non-2xx.
   - Automatically re-login and retry once on `403 Forbidden`.

5. **OIDC / Authelia + LLDAP (`src/services/oidc.rs`)**:
   - Use Authorization Code + PKCE (`S256`) with single-use `oidc_states` stored in SQLite.
   - Use HTTP Basic Auth (`client_secret_basic`, Authelia's default) at `token_endpoint`.
   - Merge ID token claims (validated for `iss`, `aud`, `nonce`, `exp`) with `userinfo_endpoint` claims so LLDAP `groups` always populate.

## Verification
1. Add or update `wiremock` tests in `tests/core_tests.rs` (clients/importer) or `tests/web_tests.rs` (OIDC HTTP flow).
2. Run:
   ```bash
   nix develop --impure --command bash -c "cargo clippy --all-targets -- -D warnings && cargo test"
   ```
