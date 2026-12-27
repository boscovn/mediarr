<p align="center">
  <img src="docs/src/images/logo-banner.jpg" alt="Mediarr" width="600" />
</p>

# Mediarr

A self-hosted, single-binary Rust alternative to [MediaManager](https://github.com/maxdorninger/MediaManager) built with [Tokio Topcoat](https://github.com/tokio-rs/topcoat) (SSR + zero-Wasm reactivity), SQLite (`sqlx`), and Tailwind CSS v4.

> **Project Status & Inspiration**
>
> Mediarr is directly inspired by **[MediaManager](https://github.com/maxdorninger/MediaManager)**, and stands on the shoulders of **[Radarr](https://radarr.video/)**, **[Sonarr](https://sonarr.tv/)**, and **[Seerr](https://docs.seerr.dev/) / [Overseerr](https://overseerr.dev/) / [Jellyseerr](https://docs.jellyseerr.dev/)**.
>
> **Fair warning:** Mediarr is **vibecoded (AI-assisted)** and **less mature and less stable** than MediaManager or the classic `*arr` stack. If you want a battle-tested setup, use those projects!
>
> Mediarr explores a smaller, simpler-to-deploy take on the same idea:
> - **Single Rust binary** — tiny memory and CPU footprint.
> - **Embedded SQLite** — zero external database server to provision, tune, or back up.
> - **Pure Server-Side Rendered (SSR) web UI** — Tokio Topcoat + Tailwind CSS v4 with no SPA build pipeline or separate frontend service.

## Features

- **Declarative `config.toml`** — no arr-style UI config drift.
- **Embedded SQLite (`sqlx`)** — WAL mode with automatic migrations.
- **Multi-user requests & auth** — local Argon2id accounts or external OIDC (Authelia + LLDAP) with PKCE (`S256`) and group-to-role / auto-approve mapping.
- **Movies & TV workflows** — TMDB metadata, whole-season and individual-episode TV requests, and local library scanning.
- **Torrent-only Prowlarr + qBittorrent** — configurable release & audio/dub language scoring (including `original`, `es-ES`, `es-419`, dual-audio bonuses, and per-title overrides), manual admin release picker, and automatic hardlink/copy/move importing into Jellyfin/Plex layouts.
- **Notifications & library sync** — push alerts via `ntfy` and automatic targeted/full Jellyfin library updates.
- **Multi-language UI** — English and Spanish (`en`, `es`) via Fluent (`l10n/`).
- **Unix Domain Sockets** — optional UDS listener and UDS integration support (Jellyfin, ntfy, Authelia, Prowlarr, qBittorrent).

## Documentation & Installation

Full deployment, configuration, and operations guides live in the **[Mediarr Documentation](https://boscovn.github.io/mediarr/)** (source in [`docs/`](docs/src/SUMMARY.md)):

- **Installation**: [Docker & Compose](https://boscovn.github.io/mediarr/installation/docker.html) (`ghcr.io/boscovn/mediarr`) · [NixOS & Flakes](https://boscovn.github.io/mediarr/installation/nixos.html) · [Linux Binary & Systemd](https://boscovn.github.io/mediarr/installation/binary.html)
- **Configuration**: [Configuration Reference](https://boscovn.github.io/mediarr/configuration/reference.html) · [Audio Languages & Release Scoring](https://boscovn.github.io/mediarr/configuration/languages-and-scoring.html)
- **Guides**: [Authentication (Local & OIDC)](https://boscovn.github.io/mediarr/guides/authentication.html) · [Reverse Proxies & UDS](https://boscovn.github.io/mediarr/guides/reverse-proxy.html) · [Notifications (ntfy & Jellyfin)](https://boscovn.github.io/mediarr/guides/notifications.html)
- **Operations**: [Healthchecks, Backups & Upgrading](https://boscovn.github.io/mediarr/operations/maintenance.html)

### Nix Binary Cache (Cachix)

Prebuilt `x86_64-linux` and `aarch64-linux` Nix outputs are cached on Cachix:

- **URL**: `https://mediarr.cachix.org`
- **Public key**: `mediarr.cachix.org-1:3rPq+TKsHDcHyyIw6VPfTIy1z6UQ+mgijw89PsSLyg4=`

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

Common commands inside `nix develop --impure`: `dev`, `check`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `treefmt` (or `nix fmt`), `bundle-release`, `test-release`, `release` (dry-run version bump via `cargo-release`; pass `--execute [--no-push]` to bump `Cargo.toml`, `Cargo.lock`, and docs, commit, tag `vX.Y.Z`, and push), `tack update`.

Pure Nix outputs: `nix flake check --accept-flake-config` (runs `mediarr`, `clippy`, `nextest`, `treefmt`, `deny-offline`, `docs`, `shellcheck`), `nix build .#mediarr-static`, `nix build .#release-tarball`, `nix build .#docker-image`, `nix build .#docs`.

## Contributing

Contributions, bug reports, and ideas are welcome — including AI-assisted / vibecoded PRs — as long as they stay small, verified, and easy to review. Please read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.

## Credits & Acknowledgements

- **[MediaManager](https://github.com/maxdorninger/MediaManager)** — primary inspiration for Mediarr's unified, config-driven design.
- **[Radarr](https://radarr.video/)**, **[Sonarr](https://sonarr.tv/)**, and **[Seerr](https://docs.seerr.dev/) / [Overseerr](https://overseerr.dev/) / [Jellyseerr](https://docs.jellyseerr.dev/)** — the original ecosystem that pioneered automated media requests and library management.
- **[Prowlarr](https://prowlarr.com/)**, **[qBittorrent](https://www.qbittorrent.org/)**, **[TMDB](https://www.themoviedb.org/)**, **[Jellyfin](https://jellyfin.org/)**, and **[Tokio Topcoat](https://github.com/tokio-rs/topcoat)** — the tools and frameworks that make Mediarr possible.

## License

Licensed under the [MIT License](LICENSE).
