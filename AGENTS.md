# Mediarr — Agent & Developer Guide

Mediarr is a self-hosted, single-binary Rust alternative to MediaManager + Jellyseerr built with **Tokio Topcoat (`0.12`)** for Server-Side Rendered (SSR) HTML with zero-Wasm reactivity, **SQLite (`sqlx 0.9`)**, and **Tailwind CSS v4**, developed on **NixOS with `devenv.sh`**.

## Core Product Principles
1. **Declarative configuration**: All settings live in `config.toml` (see `config.example.toml`). Never add Radarr/Sonarr-style UI-mutated integration settings.
2. **Torrent-only (no NZB/Usenet)**: Prowlarr queries strictly filter `protocol == "torrent"`.
3. **Both whole-season and individual-episode TV workflows**: Users can request complete seasons (MediaManager/Jellyseerr style) or individual episodes (Sonarr style); auto-grab prefers season packs for full seasons and falls back to individual episodes when no pack exists.
4. **External or local auth**: Supports OIDC with PKCE (`S256`) + LLDAP/Authelia `groups` → role & auto-approve mapping, alongside toggleable local Argon2id accounts.
5. **Pure SSR + lightweight reactivity**: Render HTML on the server with Topcoat `#[page]` / `#[layout]` / `#[component]` / `#[shard]`. No SPA frameworks or client Wasm bundles.

## Environment & Commands (NixOS + Flakes + `tack` + `devenv`)
Rust, `cargo`, `tailwindcss_4`, `sqlite`, `pkg-config`, and `tack` are provisioned by `flake.nix` (`nix/devshell.nix`) via `devenv.flakeModule`, **not** globally on PATH. Always execute Cargo commands inside the Nix dev shell:

```bash
nix flake check --accept-flake-config           # pure Nix CI: mediarr + clippy + nextest + treefmt + deny-offline + docs + shellcheck
nix build --accept-flake-config .#docker-image  # reproducible minimal OCI container image (load with `docker load < result`)
nix build --accept-flake-config .#release-tarball # static musl release archive + sha256
nix develop --impure --command check            # treefmt + clippy + nextest + cargo-deny + mdbook + shellcheck + nix flake eval
nix develop --impure --command cargo clippy --all-targets -- -D warnings
nix develop --impure --command cargo test
nix fmt                                         # nixfmt + taplo + shfmt + yamlfmt + rustfmt + topcoat fmt
nix develop --impure --command dev              # topcoat dev (bundles assets + hot reload on :3000)
nix develop --impure --command bootstrap-dev    # initialize config.toml and data/ directories
nix develop --impure --command docs-serve       # live mdBook docs preview on :3001
nix develop --impure --command db-reset         # wipe local data/mediarr.db* for clean-slate testing
nix develop --impure --command bundle-release   # release binary + topcoat asset bundle --release
nix develop --impure --command release patch    # dry-run version bump via cargo-release (--execute [--no-push] to commit, tag vX.Y.Z & push)
nix run --impure .#devenv-up                    # start local qBittorrent (:8080) (or `devenv-up` inside `nix develop --impure`)
tack update                                     # update all pinned Nix / iconify / topcoat inputs in .tack/
```

- `build.rs` passes `TAILWIND_CLI` (`pkgs.tailwindcss_4`) to `topcoat::tailwind::BuildConfig::executable(...)` and `ICONIFY_CACHE_DIR` (pinned `@iconify-json/lucide`) to `topcoat::icon::iconify::BuildConfig::cache_dir(...)` for offline Nix builds.
- Never commit `config.toml`, `data/`, `*.db*`, `/assets`, or `/target`.

## Repository Map
- `flake.nix`, `.tack/` — Minimal recomposable Nix flake entry (`nixConfig` binary caches + `tack` pin resolver)
- `nix/` — Modular `flake-parts` definitions (`default.nix`, `rust.nix`, `packages.nix`, `docker.nix`, `checks.nix`, `nixos.nix`, `nixos-module.nix`, `treefmt.nix`, `devshell.nix`)
- `config.example.toml` — Documented configuration template (pre-wired for `devenv-up` dev defaults)
- `migrations/` — Embedded SQLite migrations (`0001_initial.sql`, `0002_oidc.sql`, `0003_episode_requests.sql`). **Never edit applied migrations; always add a new numbered file.**
- `src/config.rs` — Typed TOML config loader & startup validator
- `src/state.rs` — Shared `AppState` (`Config`, `SqlitePool`, `TmdbClient`, `ProwlarrClient`, `QbittorrentClient`, `OidcClient`, `worker_notify`)
- `src/db/` — SQLite repositories (`users`, `media`, `requests`, `downloads`)
- `src/integrations/` — HTTP clients (`tmdb`, `prowlarr`, `qbittorrent`) + `HealthStatus`
- `src/services/` — Domain logic (`auth`, `oidc`, `scorer`, `requests`, `importer`, `worker`)
- `src/components/mod.rs` — Lucide icons (`iconify::include!("lucide")`) + shared SSR components (`app_shell`, `media_card`, `status_badge`, `alert_box`)
- `src/app.rs` & `src/app/**` — Topcoat `module_router!()` routes:
  - `/` (`discover` + live TMDB `#[shard]` search)
  - `/login`, `/register`, `/logout`, `/auth/oidc/{login,callback}`
  - `/movie/{tmdb_id}` & `/tv/{tmdb_id}` (whole-season + episode browser `#[shard]` + Prowlarr release picker `#[shard]`)
  - `/requests`, `/library`, `/activity`
  - `/admin/users`, `/admin/status`
- `tests/core_tests.rs` — Unit, `wiremock` integration, DB workflow, and `tempfile` hardlink importer tests
- `tests/web_tests.rs` — Live Topcoat HTTP SSR tests (local auth, RBAC, and mock Authelia/LLDAP OIDC flow)

## Critical Framework & Dependency Idioms
### Topcoat `0.12.x`
- Every `#[page]`, `#[layout]`, `#[component]`, `#[shard]`, and `#[route]` takes `cx: &Cx` first.
- Positional children in a `#[component]` **must** be named `#[default] child: Child<'_>`.
- Import `query_params` directly: `use topcoat::router::query_params;` (not a submodule).
- Every `#[shard]` and `#[procedure]` bypasses page/layout guards — **explicitly call `require_user(cx)` or `require_admin(cx)` inside every shard/procedure**.
- Inside `$(...)` runtime expressions, unsuffixed integer literals are `usize` — always annotate `i32` literals (e.g., `0i32`).
- `Signal<T>` is `Clone` (not `Copy`); call `.clone()` when passing the same signal into both a child shard and another expression.
- `href!` targeting a `module_param!` route from another module requires the full parameter path (e.g., `href!(crate::app::movie::tmdb_id::page, crate::app::movie::tmdb_id::tmdb_id: id)`); call `.resolve(cx)` when unifying different `href!` targets across `if`/`match` arms.
- Convert `anyhow::Error` into `topcoat::Error` with `.map_err(topcoat::Error::from_anyhow)?`.
- `TokenHash` derefs to `[u8; 32]` (`&hash[..]`). Start custom listeners with `topcoat::serve(listener, router)`.
- Keep a single `view! { ... }` return expression per function (put `if`/`match` inside `view!`) so all branches return one concrete `impl View` type.
- Guard `tailwind::stylesheet!()` and `topcoat::runtime::script()` behind `AssetsEnabled` in `root` layout so tests without an `AssetBundle` render cleanly.

### SQLx `0.9.x` & Reqwest `0.13.x` & qBittorrent `5.3+`
- `sqlx 0.9` enforces `SqlSafeStr`: pass `&'static str` literals to `sqlx::query*` or use `sqlx::QueryBuilder` for dynamic SQL.
- `reqwest 0.13` requires explicit `rustls`, `query`, `form`, `json`, `cookies`, `multipart` features.
- qBittorrent `5.3+` returns `HTTP 204 No Content` (empty body) on `/api/v2/auth/login` and enforces `Referer`/`Origin` CSRF checks on mutating endpoints.

## UI Design System ("Editorial Cinema")
- **Palette**: Warm obsidian (`obsidian-950` `#0b0a09`, `obsidian-900` `#13110f`, `obsidian-850` `#1a1714`), warm cream (`cream-100` `#f6f1e7`), cinema amber-gold (`amber-400` / `amber-300`), warm stone borders (`stone-800`). Avoid generic blue/indigo-slate *arr palettes.
- **Layout**: Sticky translucent top navbar (no left sidebar), centered `max-w-[1400px]` canvas, full-bleed vignette hero banners, frameless `aspect-[2/3]` poster cards with dot-indicator status pills.
- **Typography**: `font-display` serif for titles/section headers, clean sans for body copy, `font-mono` for years, ratings, `S01E02` codes, sizes, and scores.

## Definition of Done
Before considering any code change complete, verify inside the Nix dev shell:
1. `nix develop --impure --command cargo clippy --all-targets -- -D warnings` passes with 0 warnings.
2. `nix develop --impure --command cargo test` passes all unit, integration, and web SSR tests.
3. Update `config.example.toml` and `README.md` if configuration keys or workflows changed.
