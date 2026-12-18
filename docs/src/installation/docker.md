# Docker & Compose

Mediarr publishes multi-architecture (`linux/amd64`, `linux/arm64`) distroless container images to GitHub Container Registry:

```text
ghcr.io/boscovn/mediarr:latest
```

The published release image is built reproducibly with Nix (`nix build .#docker-image`) and packages a statically linked `musl` binary, CA certificates, and timezone data running as non-root UID/GID `65532` with no shell and a built-in `HEALTHCHECK` powered by `/app/mediarr healthcheck`.

## Quick Start with Docker Compose

Keep **app data** (SQLite database & caches in `/data`, ideally on an SSD) separate from **bulk media & downloads** (e.g. `/media` on an HDD or NAS):

1. Create directories and copy `config.example.toml`:

```bash
mkdir -p config data /srv/media/downloads /srv/media/movies /srv/media/tv
curl -fsSL https://raw.githubusercontent.com/boscovn/mediarr/main/config.example.toml -o config/config.toml
```

2. Edit `config/config.toml`:
   - Set `[server].host = "0.0.0.0"` (required inside a container so published ports reach Mediarr)
   - Leave `[database].path` unset (the container sets `MEDIARR_DATA_DIR=/data`, so SQLite defaults to `/data/mediarr.db`)
   - Set `[media].movie_directory = "/media/movies"`, `tv_directory = "/media/tv"`, `download_directory = "/media/downloads"`
   - Fill in `[metadata.tmdb].api_key`, `[indexers.prowlarr]`, and `[downloads.qbittorrent]`

3. Ensure the non-root container user (`65532:65532`) can read `/config` and write `/data` and your bulk media volume:

```bash
chown -R 65532:65532 config data /srv/media
```

4. Create `compose.yaml`:

```yaml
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
      RUST_LOG: mediarr=info,topcoat=info,sqlx=warn
    volumes:
      - ./config:/config:ro
      - ./data:/data          # App data (SQLite DB & caches — recommended on SSD)
      - /srv/media:/media     # Bulk downloads & libraries (HDD/NAS; single mount for hardlinks)
```

5. Start Mediarr:

```bash
docker compose up -d
```

> **Tip (SSD + HDD Split & Hardlinks):** Keeping `/data` on fast SSD storage keeps SQLite responsive, while mounting downloads and media libraries under one bulk volume (`/media/downloads`, `/media/movies`, `/media/tv`) allows `import_mode = "hardlink"` to create instant zero-space hardlinks instead of falling back to file copies.

## Validating Configuration Inside Docker

```bash
docker compose run --rm mediarr --check-config
```
