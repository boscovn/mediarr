# Docker & Compose

Mediarr publishes multi-architecture (`linux/amd64`, `linux/arm64`) distroless container images to GitHub Container Registry:

```text
ghcr.io/boscovn/mediarr:latest
```

The published release image packages a statically linked `musl` binary on top of `gcr.io/distroless/static-debian13:nonroot` (UID/GID `65532`) with no shell and a built-in `HEALTHCHECK` powered by `/app/mediarr healthcheck`.

## Quick Start with Docker Compose

1. Create directories and copy `config.example.toml`:

```bash
mkdir -p config data/downloads data/media/movies data/media/tv
curl -fsSL https://raw.githubusercontent.com/boscovn/mediarr/main/config.example.toml -o config/config.toml
```

2. Edit `config/config.toml`:
   - Set `[server].host = "0.0.0.0"` (required inside a container so published ports reach Mediarr)
   - Set `[database].path = "/data/mediarr.db"`
   - Set `[media].movie_directory = "/data/media/movies"`, `tv_directory = "/data/media/tv"`, `download_directory = "/data/downloads"`
   - Fill in `[metadata.tmdb].api_key`, `[indexers.prowlarr]`, and `[downloads.qbittorrent]`

3. Ensure the non-root container user (`65532:65532`) can read `/config` and write `/data`:

```bash
chown -R 65532:65532 config data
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
      RUST_LOG: mediarr=info,topcoat=info,sqlx=warn
    volumes:
      - ./config:/config:ro
      - ./data:/data
```

5. Start Mediarr:

```bash
docker compose up -d
```

> **Tip (Hardlinks):** Keep your downloads and media libraries on the same mounted volume (e.g. `/data/downloads` and `/data/media/{movies,tv}`) so `import_mode = "hardlink"` creates instant zero-space hardlinks instead of falling back to file copies.

## Validating Configuration Inside Docker

```bash
docker compose run --rm mediarr --check-config
```
