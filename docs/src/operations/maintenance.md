# Healthchecks, Backups & Upgrading

## CLI Reference

```text
mediarr [OPTIONS] [COMMAND]

COMMANDS:
  healthcheck              Probe the running server's /healthz endpoint and exit 0/1

OPTIONS:
  -c, --config <PATH>      Path to config.toml (overrides MEDIARR_CONFIG, XDG, and /etc/mediarr/config.toml)
      --assets-dir <DIR>   Path to bundled Topcoat assets (overrides MEDIARR_ASSETS_DIR)
      --check-config       Validate configuration, print warnings, and exit
  -V, --version            Print version and exit
  -h, --help               Print help message and exit
```

## Healthcheck Endpoint (`GET /healthz`)

Mediarr exposes an unauthenticated `GET /healthz` endpoint that verifies SQLite connectivity:

```json
{"status":"ok","version":"0.1.4-rc.1","database":"ok"}
```

It returns `200 OK` when healthy and `503 Service Unavailable` if the database check fails.

For distroless Docker containers (no `curl`) or systemd monitors, run:

```bash
mediarr healthcheck --config /path/to/config.toml
```

This automatically probes `/healthz` over either the configured TCP address or Unix domain socket.

## Graceful Shutdown

Sending `SIGINT` or `SIGTERM` triggers a coordinated shutdown:
1. The HTTP server stops accepting new connections and drains active requests.
2. The background qBittorrent poller & importer finishes any in-flight import before exiting cleanly (up to 15s grace window).
3. If listening on a Unix domain socket, the socket file is removed cleanly.

## Backing Up SQLite

Because Mediarr uses SQLite in WAL mode, use SQLite's online backup command rather than copying raw files while the server is running:

```bash
sqlite3 /var/lib/mediarr/mediarr.db ".backup '/backups/mediarr-$(date +%F).db'"
```

## Upgrading

1. Back up your SQLite database.
2. Pull the new Docker image (`docker compose pull && docker compose up -d`), rebuild your NixOS flake (`nix flake update mediarr`), or replace the binary **and** its `assets/` directory from the release tarball.
3. Start Mediarr—embedded SQLite migrations run automatically on startup.
