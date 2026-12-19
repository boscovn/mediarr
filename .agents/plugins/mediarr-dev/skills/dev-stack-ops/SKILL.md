---
name: dev-stack-ops
description: >-
  Operations runbook for managing Mediarr's NixOS devenv.sh environment,
  managed qBittorrent process, Topcoat dev server, asset bundling,
  and live stack health verification.
---

# Mediarr Dev Stack Operations (NixOS + `devenv.sh`)

Use this skill when starting, stopping, troubleshooting, or verifying the local Mediarr + qBittorrent dev stack.

## Quick Health Check
Run the bundled health-check script from the repository root:
```bash
.agents/plugins/mediarr-dev/skills/dev-stack-ops/scripts/check-stack.sh
```
It probes Mediarr (`:3000`), qBittorrent (`:8080` login + version), `config.toml`, and `./data/mediarr.db`.

## Standard Workflows

1. **Start local qBittorrent process** (isolated under `.devenv/state/qbittorrent`):
   ```bash
   nix develop --impure --command devenv up
   ```
   - qBittorrent UI: `http://127.0.0.1:8080` (pre-seeded dev login: `admin` / `adminadmin`, save path `./data/downloads`)
   - Prowlarr is configured as an external server instance in `config.toml` (`[indexers.prowlarr]`)
   - Inside `nix develop --impure`, you can also run `devenv up` directly.

2. **Start Mediarr with hot-reload + bundled Tailwind v4 CSS**:
   ```bash
   nix develop --impure --command dev
   ```

3. **Build production binary + hashed asset bundle**:
   ```bash
   nix develop --impure --command bundle-release
   ```

4. **Full quality gate**:
   ```bash
   nix develop --impure --command check
   ```

## Troubleshooting
- **Tailwind CSS not loading (`404` or unstyled page)**: Run via `dev` (`topcoat dev`) or run `topcoat asset bundle` so `assets/` sits next to the binary.
- **qBittorrent auth failing**: Check `.devenv/state/qbittorrent/qBittorrent/data/logs/qbittorrent.log` and ensure `[downloads.qbittorrent]` in `config.toml` matches `admin` / `adminadmin` (or your custom password).
- **Prowlarr returns 0 search results**: Verify `[indexers.prowlarr]` in `config.toml` points to your Prowlarr server instance with at least one enabled **torrent** indexer (Usenet indexers are intentionally filtered out).
- **Reset local dev qBittorrent state**: Stop `devenv up`, remove `.devenv/state/qbittorrent`, and run `nix develop --impure --command devenv up` to re-seed defaults.
