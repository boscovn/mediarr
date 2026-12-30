<p align="center">
  <img src="docs/src/images/logo-banner.jpg" alt="Mediarr" width="560" />
</p>

<h3 align="center">A single-binary Rust media manager &amp; request portal.</h3>

<p align="center">
  Combine multi-user movie &amp; TV requests, Prowlarr torrent scoring, qBittorrent tracking, and automatic Jellyfin/Plex importing into one lightweight server — configured from a single <code>config.toml</code>.
</p>

<p align="center">
  <a href="https://github.com/boscovn/mediarr/actions/workflows/ci.yml"><img src="https://github.com/boscovn/mediarr/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/boscovn/mediarr/releases/latest"><img src="https://img.shields.io/github/v/release/boscovn/mediarr?color=f59e0b" alt="Latest Release" /></a>
  <a href="https://boscovn.github.io/mediarr/installation/docker.html"><img src="https://img.shields.io/badge/ghcr.io-mediarr-2563eb?logo=docker&logoColor=white" alt="Docker Image" /></a>
  <a href="https://boscovn.github.io/mediarr/"><img src="https://img.shields.io/badge/docs-mdBook-f59e0b" alt="Documentation" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/boscovn/mediarr" alt="MIT License" /></a>
</p>

<p align="center">
  <a href="#screenshots">Screenshots</a> ·
  <a href="#why-mediarr">Why Mediarr</a> ·
  <a href="#features">Features</a> ·
  <a href="#quick-start-docker-compose">Quick Start</a> ·
  <a href="https://boscovn.github.io/mediarr/">Documentation</a> ·
  <a href="#development">Development</a>
</p>

<p align="center">
  <img src="docs/src/images/screenshots/discover.webp" alt="Mediarr Discover page showing featured hero, trending movies, live search, and status badges" width="100%" />
</p>

---

## Why Mediarr?

Managing a classic self-hosted media stack often means wiring together **Radarr + Sonarr + Jellyseerr/Seerr** (plus separate databases, frontend bundles, and click-configured settings). Mediarr explores a smaller, declarative alternative built for homelabs and NixOS/Docker setups:

| | Classic `*arr` Stack | Mediarr |
| :--- | :--- | :--- |
| **Services to run** | Radarr + Sonarr + Seerr/Jellyseerr | **1 static Rust binary** (or distroless container) |
| **Database** | Multiple SQLite / PostgreSQL instances | **Embedded SQLite** (WAL mode, auto-migrating) |
| **Configuration** | Web UI click-ops & XML/JSON state | **Single declarative `config.toml`** (Git & NixOS friendly) |
| **Web UI** | Separate JS SPA build pipelines | **Pure SSR** ([Tokio Topcoat](https://github.com/tokio-rs/topcoat) + Tailwind CSS v4, zero Wasm) |
| **Protocols** | Torrents & Usenet | **Torrent-only** (Prowlarr + qBittorrent) |

> [!NOTE]
> **Project Status & Inspiration**
>
> Mediarr is directly inspired by **[MediaManager](https://github.com/maxdorninger/MediaManager)**, and stands on the shoulders of **[Radarr](https://radarr.video/)**, **[Sonarr](https://sonarr.tv/)**, and **[Seerr](https://docs.seerr.dev/) / [Overseerr](https://overseerr.dev/) / [Jellyseerr](https://docs.jellyseerr.dev/)**.
>
> **Fair warning:** Mediarr is **vibecoded (AI-assisted)** and **less mature and less battle-tested** than MediaManager or the classic `*arr` stack. If you need a rock-solid production setup today, use those projects!

## Screenshots

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/src/images/screenshots/movie-detail.webp"><img src="docs/src/images/screenshots/movie-detail.webp" alt="Movie detail page with quality profile and audio language overrides" /></a>
      <p align="center"><strong>Movies, Quality Profiles &amp; Audio/Dub Overrides</strong></p>
    </td>
    <td width="50%" valign="top">
      <a href="docs/src/images/screenshots/tv-episodes.webp"><img src="docs/src/images/screenshots/tv-episodes.webp" alt="TV show season and episode browser with monitoring and per-episode search" /></a>
      <p align="center"><strong>Whole-Season &amp; Individual-Episode TV Browser</strong></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/src/images/screenshots/requests.webp"><img src="docs/src/images/screenshots/requests.webp" alt="Multi-user media requests queue with admin approval actions" /></a>
      <p align="center"><strong>Multi-User Requests &amp; Approval Queue</strong></p>
    </td>
    <td width="50%" valign="top">
      <a href="docs/src/images/screenshots/activity.webp"><img src="docs/src/images/screenshots/activity.webp" alt="Live qBittorrent activity queue, auto-import progress, and release blocklist" /></a>
      <p align="center"><strong>Live qBittorrent Activity, Auto-Retry &amp; Blocklist</strong></p>
    </td>
  </tr>
</table>

<details>
  <summary><strong>More screenshots — Upcoming Release Calendar &amp; Private iCalendar (.ics) Feed</strong></summary>
  <br />
  <p align="center">
    <a href="docs/src/images/screenshots/calendar.webp"><img src="docs/src/images/screenshots/calendar.webp" alt="Upcoming release calendar with private iCalendar subscription feed" width="100%" /></a>
  </p>
</details>

## Features

### Discovery & Multi-User Requests
- **Rich TMDB discovery** — Trending, Popular, Upcoming, Top Rated, live `Ctrl+K` search, and **"For You"** collection-based recommendations.
- **Whole-season & individual-episode TV** — Request complete seasons (preferring season packs with automatic episode fallback) or pick specific episodes.
- **Approval workflows & auto-approve** — Review pending requests with notes, or grant per-user / OIDC-group auto-approval for movies and TV.

### Smart Release Scoring & Downloads
- **Torrent-only Prowlarr + qBittorrent** — Declarative TOML scoring rules, named per-title **quality profiles** with automatic quality upgrades, indexer flag bonuses (`freeleech`, `internal`, etc.), and release size guardrails.
- **Audio & dub language scoring** — Supports `original` (resolved dynamically per TMDB title), `es-ES` (Castellano), `es-419` (Latino), dual/multi-audio bonuses, and per-title admin overrides.
- **Manual release picker & resilient retries** — Inspect scored releases manually, or let Mediarr auto-blocklist stalled/failed torrents and grab the next-best release.

### Automation, Calendar & Library
- **Automatic monitoring & release calendar** — Tracks monitored movies and ongoing TV shows as new episodes air, with a built-in calendar UI and per-user private **`/calendar.ics`** iCalendar subscription feeds.
- **Zero-copy importing & local library scanning** — Hardlinks (or copies/moves) completed downloads and companion subtitles into Jellyfin/Plex folder layouts, plus a manual import UI when torrents need human matching.
- **Instant notifications & Jellyfin sync** — Push alerts via `ntfy` and automatic targeted/full Jellyfin library refreshes.

### Auth & Self-Hosting Operations
- **Local & OIDC authentication** — Local Argon2id accounts (with brute-force rate limiting) or external OIDC with PKCE (`S256`), tested with **Authelia + LLDAP** group-to-role and auto-approve mapping.
- **Multi-language UI** — English and Spanish (`en`, `es`) powered by Fluent (`l10n/`).
- **Unix Domain Sockets & distroless containers** — Optional UDS listener and UDS upstream connections (Jellyfin, ntfy, Authelia, Prowlarr, qBittorrent), multi-arch (`amd64`/`arm64`) distroless Docker images, NixOS module, and static `musl` Linux binaries.

## Quick Start (Docker Compose)

Grab [`config.example.toml`](config.example.toml), fill in your TMDB, Prowlarr, and qBittorrent settings, and start the multi-arch distroless container (`ghcr.io/boscovn/mediarr:latest`):

```bash
mkdir -p config data /srv/media/downloads /srv/media/movies /srv/media/tv
curl -fsSL https://raw.githubusercontent.com/boscovn/mediarr/main/config.example.toml -o config/config.toml
# Edit config/config.toml: set host = "0.0.0.0", media paths under /media, and your API keys
chown -R 65532:65532 config data /srv/media
```

```yaml
# compose.yaml
services:
  mediarr:
    image: ghcr.io/boscovn/mediarr:latest
    container_name: mediarr
    restart: unless-stopped
    ports:
      - "127.0.0.1:3000:3000"
    environment:
      MEDIARR_CONFIG: /config/config.toml
      MEDIARR_DATA_DIR: /data
    volumes:
      - ./config:/config:ro
      - ./data:/data          # SQLite DB & caches (SSD recommended)
      - /srv/media:/media     # Downloads & libraries on one mount for instant hardlinks
```

```bash
docker compose run --rm mediarr --check-config
docker compose up -d
```

Open `http://localhost:3000` to register the first admin user. See the **[Docker & Compose guide](https://boscovn.github.io/mediarr/installation/docker.html)** for full details, or install via **[NixOS & Flakes](https://boscovn.github.io/mediarr/installation/nixos.html)** or a **[Static Linux Binary & Systemd](https://boscovn.github.io/mediarr/installation/binary.html)**.

## Documentation

Full deployment, configuration, and operations guides live in the **[Mediarr Documentation](https://boscovn.github.io/mediarr/)** (source in [`docs/`](docs/src/SUMMARY.md)):

- **Installation**: [Docker & Compose](https://boscovn.github.io/mediarr/installation/docker.html) (`ghcr.io/boscovn/mediarr`) · [NixOS & Flakes](https://boscovn.github.io/mediarr/installation/nixos.html) · [Linux Binary & Systemd](https://boscovn.github.io/mediarr/installation/binary.html)
- **Configuration**: [Configuration Reference](https://boscovn.github.io/mediarr/configuration/reference.html) · [Audio Languages & Release Scoring](https://boscovn.github.io/mediarr/configuration/languages-and-scoring.html)
- **Guides**: [Authentication (Local & OIDC)](https://boscovn.github.io/mediarr/guides/authentication.html) · [Reverse Proxies & UDS](https://boscovn.github.io/mediarr/guides/reverse-proxy.html) · [Notifications (ntfy & Jellyfin)](https://boscovn.github.io/mediarr/guides/notifications.html)
- **Operations**: [Healthchecks, Backups & Upgrading](https://boscovn.github.io/mediarr/operations/maintenance.html)

### Nix Binary Cache (Cachix)

Prebuilt `x86_64-linux` and `aarch64-linux` Nix outputs are cached on Cachix (`https://mediarr.cachix.org`):

```nix
nix.settings = {
  extra-substituters = [ "https://mediarr.cachix.org" ];
  extra-trusted-public-keys = [
    "mediarr.cachix.org-1:3rPq+TKsHDcHyyIw6VPfTIy1z6UQ+mgijw89PsSLyg4="
  ];
};
```

For standalone Nix, run `cachix use mediarr` or pass `--accept-flake-config` to `nix build` / `nix develop`.

## Development

Mediarr uses Nix Flakes + [`tack`](https://github.com/manic-systems/tack) + [`devenv.sh`](https://devenv.sh) to provision Rust, Tailwind CSS v4, SQLite, and a local qBittorrent instance:

```bash
nix develop --impure
cp config.example.toml config.toml   # add your TMDB & Prowlarr keys
devenv up                            # local qBittorrent on :8080 (admin / adminadmin)
dev                                  # Topcoat dev server with hot reload on :3000
```

Common commands inside `nix develop --impure`: `dev`, `check`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `treefmt` (or `nix fmt`), `bundle-release`, `test-release`, `release`, `tack update`.

Pure Nix outputs: `nix flake check --accept-flake-config`, `nix build .#mediarr-static`, `nix build .#release-tarball`, `nix build .#docker-image`, `nix build .#docs`.

## Contributing

Contributions, bug reports, and ideas are welcome — including AI-assisted / vibecoded PRs — as long as they stay small, verified, and easy to review. Please read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.

## Credits & Acknowledgements

- **[MediaManager](https://github.com/maxdorninger/MediaManager)** — primary inspiration for Mediarr's unified, config-driven design.
- **[Radarr](https://radarr.video/)**, **[Sonarr](https://sonarr.tv/)**, and **[Seerr](https://docs.seerr.dev/) / [Overseerr](https://overseerr.dev/) / [Jellyseerr](https://docs.jellyseerr.dev/)** — the original ecosystem that pioneered automated media requests and library management.
- **[Prowlarr](https://prowlarr.com/)**, **[qBittorrent](https://www.qbittorrent.org/)**, **[TMDB](https://www.themoviedb.org/)**, **[Jellyfin](https://jellyfin.org/)**, and **[Tokio Topcoat](https://github.com/tokio-rs/topcoat)** — the tools and frameworks that make Mediarr possible.

## License

Licensed under the [MIT License](LICENSE).
