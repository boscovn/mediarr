<p align="center">
  <img src="images/logo-banner.jpg" alt="Mediarr" width="560" />
</p>

# Introduction

**Mediarr** is a self-hosted, single-binary Rust alternative to [MediaManager](https://github.com/maxdorninger/MediaManager) and [Seerr](https://docs.seerr.dev/) / [Jellyseerr](https://docs.jellyseerr.dev/). It combines multi-user movie and TV show requests, torrent release scoring via Prowlarr, qBittorrent download tracking, and automatic Jellyfin/Plex-compatible post-download importing into one lightweight server.

<p align="center">
  <img src="images/screenshots/discover.webp" alt="Mediarr Discover page" />
</p>

> **Status & Inspiration**
>
> Mediarr is directly inspired by **[MediaManager](https://github.com/maxdorninger/MediaManager)** and builds on the workflows popularized by **[Radarr](https://radarr.video/)**, **[Sonarr](https://sonarr.tv/)**, and **[Seerr](https://docs.seerr.dev/) / [Overseerr](https://overseerr.dev/) / [Jellyseerr](https://docs.jellyseerr.dev/)**.
>
> Note that Mediarr is **vibecoded (AI-assisted)** and **less stable and less battle-tested** than MediaManager or the classic `*arr` stack. Its goal is to offer a smaller, simpler-to-deploy alternative:
> - **Rust** single binary with a minimal memory and CPU footprint.
> - **SQLite** instead of PostgreSQL — no external database daemon to manage.
> - **Server-Side Rendered (SSR) UI** (Tokio Topcoat + Tailwind CSS v4) — no SPA bundle or separate frontend container.

## Core Principles

- **Declarative `config.toml`**: All integration endpoints, API keys, library directories, scoring rules, quality profiles, and language preferences live in a single TOML file—no UI-mutated configuration drift.
- **Torrent-only**: Prowlarr queries strictly filter `protocol == "torrent"` (no Usenet/NZB).
- **Whole-season and individual-episode TV workflows**: Request complete seasons (preferring season packs with episode fallback) or individual episodes, with background monitoring and private `/calendar.ics` feeds.
- **Pure SSR + lightweight reactivity**: Built with [Tokio Topcoat](https://github.com/tokio-rs/topcoat) and Tailwind CSS v4—zero SPA frameworks and zero client Wasm bundles.
- **Embedded SQLite**: Uses SQLite in WAL mode with automatic schema migrations.

## Architecture Overview

1. **Discover & Request**: Users browse trending movies/TV, personalized "For You" recommendations, or search TMDB and submit requests. Admins (or users with auto-approve permissions) approve requests.
2. **Search & Score**: Mediarr queries Prowlarr for torrent releases and ranks them using your declarative `[[indexers.scoring_rules]]`, named quality profiles, and `[media.languages]` rules. Admins can also pick releases manually.
3. **Download & Poll**: Grabbed releases are sent to qBittorrent with a dedicated category and `mediarr-<id>` tag. A background worker polls qBittorrent for progress, auto-blocklists stalled/failed torrents with automatic retry, and tracks completion.
4. **Import & Notify**: Completed downloads are hardlinked (or copied/moved) into Jellyfin/Plex-compatible movie and TV folder structures alongside companion subtitles, then Jellyfin and ntfy are notified.
