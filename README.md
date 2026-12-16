<p align="center">
  <img src="docs/src/images/logo-banner.jpg" alt="Mediarr" width="600" />
</p>

# Mediarr

A self-hosted, single-binary Rust alternative to [MediaManager](https://github.com/maxdorninger/MediaManager) built with [Tokio Topcoat](https://github.com/tokio-rs/topcoat) (SSR + zero-Wasm reactivity), SQLite (`sqlx`), and Tailwind CSS v4.

> **Project Status & Inspiration**
>
> Mediarr is directly inspired by **[MediaManager](https://github.com/maxdorninger/MediaManager)**, and stands on the shoulders of the original self-hosted media stack: **[Radarr](https://radarr.video/)**, **[Sonarr](https://sonarr.tv/)**, and **[Seerr](https://docs.seerr.dev/) / [Overseerr](https://overseerr.dev/) / [Jellyseerr](https://docs.jellyseerr.dev/)**.
>
> **Fair warning:** Mediarr is **vibecoded (AI-assisted)** and **less mature and less stable** than MediaManager or the classic `*arr` stack. If you want a battle-tested setup, use those projects!
>
> Mediarr exists to explore a smaller, simpler-to-deploy take on the same idea:
> - **Written in Rust** — compiles to a single native binary with a tiny memory and CPU footprint.
> - **Embedded SQLite instead of PostgreSQL** — zero external database server to provision, tune, or back up.
> - **Server-Side Rendered (SSR) web UI** — built with Tokio Topcoat and Tailwind CSS v4 (no SPA build pipeline or separate frontend service) to keep deployment minimal and lightweight.

## Features

- **Declarative `config.toml` configuration** (no arr-style UI config drift)
- **Embedded SQLite (`sqlx`)** with WAL mode and automatic migrations
- **Jellyseerr-style multi-user requests**:
  - Local accounts (Argon2id + Topcoat cookie sessions)
  - Admin & User roles, first-user auto-admin bootstrap, `admin_emails` config promotion
  - Per-user auto-approve permissions for Movies and TV Shows
  - Per-season TV show request selection
- **Movies & TV Shows** backed by TMDB metadata (v3 API key or v4 Read Access Token, configurable `base_url`)
- **Prowlarr (torrent-only, no NZB)** search + MediaManager-style configurable keyword/seeder scoring rules + interactive Admin manual release picker
- **qBittorrent Web API v2** integration (automatic cookie auth/re-auth, category + unique `mediarr-{id}` tagging, progress polling)
- **Automatic post-download importer**: hardlinks (or copies/moves) completed movies and TV episodes/season packs into Jellyfin/Plex-compatible folder layouts, plus companion subtitles and a local library scanner
- **Server-Side Rendered UI** with Topcoat `#[page]` / `#[layout]` / `#[component]` / `#[shard]` and Tailwind CSS v4
- **Multi-language UI (`en`, `es`, extensible)** powered by Topcoat's built-in Fluent (`l10n-fluent`) catalogs under `l10n/{locale}.ftl`, with automatic `Accept-Language` negotiation and a persistent per-user/cookie language switcher
- **Audio & dub language preferences**: declarative `[media.languages]` defaults in `config.toml` with ordered priorities, dynamic `"original"` resolution against TMDB's `original_language`, Spanish Castellano (`es-ES`) vs. Latino (`es-419`) distinction, Dual/Multi audio bonus, optional strict mode, and Admin per-movie / per-TV-show overrides on detail pages
- **Push notifications via ntfy**: declarative `[notifications.ntfy]` integration supporting `ntfy.sh` and self-hosted ntfy instances (TCP or Unix domain sockets, with optional access token or Basic Auth), per-event toggles (`request_created`, `request_approved`, `request_declined`, `download_grabbed`, `media_available`, `download_failed`), poster previews, click-through links, `/admin/status` health checks, and a one-click test notification button
- **Jellyfin library notifications**: declarative `[notifications.jellyfin]` integration that automatically notifies Jellyfin when movies or TV episodes finish importing (targeted `POST /Library/Media/Updated` with optional Docker/remote path prefix mapping, or full `POST /Library/Refresh` mode; supports TCP or Kestrel Unix domain sockets), plus `/admin/status` health checks and a manual refresh button
- **Unix Domain Socket (UDS) support**: listen on a local Unix domain socket instead of a TCP port (`[server].unix_socket` + optional `unix_socket_mode`), and connect to self-hosted integrations over UDS (Jellyfin, ntfy, Authelia/OIDC, Prowlarr, qBittorrent)

## Installation & Documentation

Full deployment, configuration, and operations guides live in the [mdBook documentation](docs/src/SUMMARY.md) (published via GitHub Pages at `https://boscovn.github.io/mediarr/`).

- **Docker / GHCR**: Multi-arch distroless image (`ghcr.io/boscovn/mediarr:latest`) with built-in `HEALTHCHECK` — see [Docker & Compose](docs/src/installation/docker.md).
- **NixOS & Flakes**: Self-contained `flake.nix` with offline-bundled assets and a hardened `services.mediarr` module — see [NixOS & Flakes](docs/src/installation/nixos.md).
- **Linux Binary & Systemd**: Pre-built `x86_64` and `aarch64` tarballs on [GitHub Releases](https://github.com/boscovn/mediarr/releases) plus ready-to-use templates in [`contrib/`](contrib/) (`mediarr.service`, `caddy.Caddyfile`, `nginx.conf`) — see [Linux Binary & Systemd](docs/src/installation/binary.md).

### CLI & Healthcheck

```bash
mediarr                                     # auto-discovers ./config.toml, XDG, or /etc/mediarr/config.toml
mediarr --config /etc/mediarr/config.toml   # explicit config path (or set MEDIARR_CONFIG)
mediarr --check-config                      # validate config.toml and print warnings
mediarr healthcheck                         # probe GET /healthz (TCP or UDS) and exit 0/1
mediarr --version                           # print version
```

Mediarr exposes an unauthenticated `GET /healthz` endpoint returning JSON (`200 OK` / `503 Service Unavailable`) and handles `SIGINT`/`SIGTERM` with coordinated HTTP + background worker shutdown.

## Development (NixOS + `devenv.sh`)

```bash
# 1. Enter the NixOS dev environment (provides Rust, Tailwind CSS v4, SQLite, OpenSSL, pkg-config)
devenv shell

# 2. Create your configuration file (pre-wired for the local devenv qBittorrent process)
cp config.example.toml config.toml
# Fill in your [metadata.tmdb].api_key and [indexers.prowlarr] server URL / API key in config.toml

# 3. Start local qBittorrent (:8080) via devenv (in another terminal or with `-d`)
devenv up

# 4. Start Mediarr dev server (installs topcoat-cli on first run, bundles assets, and hot-reloads)
dev
```

Then visit:
- **Mediarr**: `http://127.0.0.1:3000` (create your initial Administrator account on first visit)
- **qBittorrent Web UI**: `http://127.0.0.1:8080` (pre-seeded dev login: `admin` / `adminadmin`)

Local qBittorrent state is stored under `.devenv/state/qbittorrent` and downloads default to `./data/downloads`.

## Useful Commands (inside `devenv shell`)

- `devenv up` / `devenv up -d` — Start managed qBittorrent dev process
- `dev` — Run `topcoat dev` (builds, bundles Tailwind CSS & runtime assets, hot-reloads)
- `bundle-release` — Build release binary and bundle hashed assets via `topcoat asset bundle --release`
- `cargo test` — Run all unit, mock-integration (`wiremock`), importer, and Topcoat SSR web tests
- `fmt-all` — Run `cargo fmt` and `topcoat fmt`

## External Authentication (LLDAP + Authelia OIDC)

Mediarr supports OpenID Connect with PKCE (`S256`) and declarative LLDAP group → role/permission mapping in `config.toml`:

```toml
[server]
base_url = "https://mediarr.example.com"

[auth]
local_enabled = false
secure_cookies = true

[auth.oidc]
enabled = true
display_name = "Authelia"
issuer_url = "https://auth.example.com"
client_id = "mediarr"
client_secret = "YOUR_CLIENT_SECRET"
scopes = ["openid", "profile", "email", "groups"]
auto_redirect = true
admin_groups = ["mediarr_admin", "lldap_admin"]
auto_approve_movie_groups = ["mediarr_auto_movies"]
auto_approve_tv_groups = ["mediarr_auto_tv"]
```

Matching client block for Authelia's `configuration.yml`:

```yaml
identity_providers:
  oidc:
    clients:
      - client_id: mediarr
        client_name: Mediarr
        client_secret: '$pbkdf2-sha512$...' # generate with `authelia crypto hash generate pbkdf2 --variant sha512`
        public: false
        authorization_policy: two_factor
        require_pkce: true
        pkce_challenge_method: S256
        redirect_uris:
          - https://mediarr.example.com/auth/oidc/callback
        scopes:
          - openid
          - profile
          - email
          - groups
        token_endpoint_auth_method: client_secret_basic
```

## Push Notifications (ntfy)

Mediarr can send push notifications to [ntfy.sh](https://ntfy.sh) or your own self-hosted ntfy server via `[notifications.ntfy]` in `config.toml`:

```toml
[notifications.ntfy]
enabled = true
url = "https://ntfy.sh" # or your self-hosted ntfy URL
topic = "my-mediarr-alerts"
# Optional: configure either an access token (tk_...) OR username + password
token = ""
priority = 3
tags = ["mediarr"]

[notifications.ntfy.events]
request_created = true
request_approved = true
request_declined = true
download_grabbed = true
media_available = true
download_failed = true
```

Once enabled, verify connectivity and send a test alert from **System (`/admin/status`)**.

## Jellyfin Library Notifications

Mediarr can notify Jellyfin immediately whenever a downloaded movie or TV episode is imported into your library (just like Radarr/Sonarr) via `[notifications.jellyfin]` in `config.toml`:

```toml
[notifications.jellyfin]
enabled = true
url = "http://127.0.0.1:8096"
api_key = "YOUR_JELLYFIN_API_KEY"
# "targeted" (default; POST /Library/Media/Updated for imported paths) or "full" (POST /Library/Refresh)
update_mode = "targeted"
# Optional remote path prefixes if Jellyfin mounts your libraries at different paths (e.g. Docker):
# remote_movie_directory = "/media/movies"
# remote_tv_directory = "/media/tv"
timeout_seconds = 15
```

Once enabled, verify Jellyfin connectivity or trigger a manual library scan from **System (`/admin/status`)**.

## Unix Domain Sockets (UDS)

Mediarr can bind its HTTP server to a local Unix domain socket instead of a TCP port (ideal behind Nginx, Caddy, or Traefik on the same host):

```toml
[server]
unix_socket = "/run/mediarr/mediarr.sock"
unix_socket_mode = "0660" # optional octal permissions (string or 0o660)
base_url = "https://mediarr.example.com"
```

Self-hosted integrations can also communicate over Unix domain sockets via `unix_socket` (or `url = "unix:///path/to.sock"` for Jellyfin, ntfy, Prowlarr, and qBittorrent):

```toml
[notifications.jellyfin]
enabled = true
unix_socket = "/run/jellyfin/jellyfin.sock"
# Optional: keep `url = "http://localhost/jellyfin"` if Jellyfin uses a custom BaseUrl.
api_key = "YOUR_JELLYFIN_API_KEY"

[notifications.ntfy]
enabled = true
unix_socket = "/run/ntfy/ntfy.sock"
topic = "my-mediarr-alerts"

[auth.oidc]
enabled = true
issuer_url = "https://auth.example.com" # public HTTPS URL for browser redirects & iss validation
unix_socket = "/run/authelia/authelia.sock" # local UDS for discovery/token/userinfo calls
client_id = "mediarr"
client_secret = "YOUR_CLIENT_SECRET"
```

`[indexers.prowlarr]` and `[downloads.qbittorrent]` also accept `unix_socket` (or `unix://` URLs) if exposed via Kestrel or a local socket bridge (`socat`); Prowlarr automatically uses standard TCP/HTTPS when a download link redirects to an external tracker.

## Contributing

Contributions, bug reports, and ideas are welcome — including AI-assisted / vibecoded PRs — as long as they stay small, verified, and easy to review. Please read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.

## Credits & Acknowledgements

- **[MediaManager](https://github.com/maxdorninger/MediaManager)** — the primary inspiration for Mediarr's unified, declarative, config-driven approach to self-hosted media management.
- **[Radarr](https://radarr.video/)**, **[Sonarr](https://sonarr.tv/)**, and **[Seerr](https://docs.seerr.dev/) / [Overseerr](https://overseerr.dev/) / [Jellyseerr](https://docs.jellyseerr.dev/)** — the original ecosystem that pioneered automated media requests, release grabbing, and library management.
- **[Prowlarr](https://prowlarr.com/)**, **[qBittorrent](https://www.qbittorrent.org/)**, **[TMDB](https://www.themoviedb.org/)**, **[Jellyfin](https://jellyfin.org/)**, and **[Tokio Topcoat](https://github.com/tokio-rs/topcoat)** — the tools and frameworks that make Mediarr possible.

## License

Licensed under the [MIT License](LICENSE).
