# Configuration Reference

Mediarr resolves its configuration file in order:

1. `--config <PATH>` CLI flag
2. `MEDIARR_CONFIG` environment variable
3. `./config.toml` (when present in the current working directory, convenient for local development)
4. XDG user config: `$XDG_CONFIG_HOME/mediarr/config.toml` (or `~/.config/mediarr/config.toml` for regular users)
5. Systemd / distro default: `$CONFIGURATION_DIRECTORY/{config.toml,config}`, `/etc/mediarr/config.toml`, or `/etc/mediarr/config`
6. `$XDG_CONFIG_DIRS` (`<dir>/mediarr/config.toml`, default `/etc/xdg/mediarr/config.toml`)

Validate your file at any time with:

```bash
mediarr --check-config
```

## `[server]`

| Key | Default | Description |
| --- | --- | --- |
| `host` | `"127.0.0.1"` | TCP bind address (ignored when `unix_socket` is set). Use `"0.0.0.0"` inside Docker. |
| `port` | `3000` | TCP port (ignored when `unix_socket` is set). |
| `unix_socket` | _unset_ | Optional Unix domain socket path (e.g. `"/run/mediarr/mediarr.sock"`). Cleaned up on graceful shutdown. |
| `unix_socket_mode` | _unset_ | Optional octal permissions on the Unix socket (e.g. `"0660"` or `0o660`). |
| `base_url` | `"http://localhost:3000"` | Public URL used for OIDC callback URIs and notification click-through links. |
| `trusted_proxies` | `[]` | List of trusted reverse-proxy IPs or CIDRs (e.g. `["127.0.0.1", "::1", "172.16.0.0/12"]`). |

## `[database]`

App data (the SQLite database and caches) defaults to `<data_dir>`, which resolves in order:
`MEDIARR_DATA_DIR` → systemd `STATE_DIRECTORY` (`/var/lib/mediarr`) → `$XDG_DATA_HOME/mediarr` → `~/.local/share/mediarr` (regular users) → `/var/lib/mediarr` (system services).

| Key | Default | Description |
| --- | --- | --- |
| `path` | `<data_dir>/mediarr.db` | Path to the SQLite database file (parent directories are created automatically; WAL mode enabled). Recommended on fast SSD storage. |

## `[media]`

Bulk media libraries and downloads can live under `<data_dir>` by default, or be pointed to a separate bulk drive/HDD/NAS (keep downloads and libraries on the same filesystem so `hardlink` works without copying).

| Key | Default | Description |
| --- | --- | --- |
| `movie_directory` | `<data_dir>/media/movies` | Destination root for imported movies. |
| `tv_directory` | `<data_dir>/media/tv` | Destination root for imported TV shows. |
| `download_directory` | `<data_dir>/downloads` | Local path where completed downloads are read from. |
| `import_mode` | `"hardlink"` | `"hardlink"` (falls back to copy across filesystems), `"copy"`, or `"move"`. |
| `remote_download_prefix` | _unset_ | Optional qBittorrent path prefix to remap (must be paired with `local_download_prefix`). |
| `local_download_prefix` | _unset_ | Local filesystem prefix corresponding to `remote_download_prefix`. |

See [Audio Languages & Release Scoring](languages-and-scoring.md) for `[media.languages]`.

## `[auth]` & `[auth.oidc]`

| Key | Default | Description |
| --- | --- | --- |
| `local_enabled` | `true` | Enable local Argon2id email/password accounts. |
| `registration_enabled` | `true` | Allow public signups on `/register` (always allowed when 0 users exist and `local_enabled = true`). |
| `session_lifetime_hours` | `336` | Session cookie and DB lifetime in hours (default: 14 days). |
| `secure_cookies` | `false` | Set `true` behind HTTPS (switches session cookie to `__Host-mediarr_session` with `Secure`). |
| `admin_emails` | `[]` | Emails automatically granted Admin role on registration or OIDC sign-in. |
| `login_rate_limit_attempts` | `10` | Maximum failed `/login` or `/register` attempts per IP/account within the rate-limit window (`0` disables rate limiting). |
| `login_rate_limit_window_seconds` | `300` | Sliding window duration in seconds for auth rate limiting. |

See [Authentication](../guides/authentication.md) for `[auth.oidc]` options.

## `[metadata.tmdb]`

| Key | Default | Description |
| --- | --- | --- |
| `api_key` | `""` | TMDB v3 API Key or v4 Read Access Token. |
| `base_url` | `"https://api.themoviedb.org/3"` | TMDB API base URL. |
| `image_base_url` | `"https://image.tmdb.org/t/p"` | TMDB poster/backdrop image base URL. |
| `language` | `"en-US"` | Default TMDB metadata language. |

## `[indexers.prowlarr]`

| Key | Default | Description |
| --- | --- | --- |
| `url` | `"http://localhost:9696"` | Prowlarr URL (or `unix:///path/to.sock`). |
| `unix_socket` | _unset_ | Optional local Unix domain socket for Prowlarr. |
| `api_key` | `""` | Prowlarr API key. |
| `timeout_seconds` | `30` | HTTP request timeout. |
| `min_seeders` | `1` | Minimum seeders required for auto-grab. |
| `min_size_mb` | _unset_ | Optional minimum release size in MiB (rejects undersized/fake torrents when size > 0). |
| `max_size_mb` | _unset_ | Optional maximum movie / single-episode release size in MiB. |
| `max_season_size_mb` | _unset_ | Optional maximum TV season-pack release size in MiB. |
| `preferred_resolutions` | `["1080p", "2160p", "720p"]` | Resolution preference order. |
| `indexer_ids` | `[]` | Optional allowlist of Prowlarr indexer IDs (empty = all enabled torrent indexers). |

## `[downloads.qbittorrent]`

| Key | Default | Description |
| --- | --- | --- |
| `url` | `"http://localhost:8080"` | qBittorrent Web UI URL (or `unix:///path/to.sock`). |
| `unix_socket` | _unset_ | Optional local Unix domain socket bridge. |
| `username` / `password` | `"admin"` / `""` | qBittorrent Web API credentials. |
| `category_movies` | `"mediarr-movies"` | Category assigned to movie downloads. |
| `category_tv` | `"mediarr-tv"` | Category assigned to TV downloads. |
| `poll_interval_seconds` | `15` | Background poller interval (minimum 5s). |
| `auto_import` | `true` | Automatically import completed torrents into your library. |
| `stalled_timeout_minutes` | `0` (`120` in `config.example.toml`) | Minutes a torrent may stay in `stalledDL` / `metaDL` with `0 B/s` speed before failing (`0` disables stalled timeout). |
| `auto_retry_failed` | `true` | Automatically blocklist stalled or errored (`error` / `missingFiles`) torrents and grab the next-best release (capped at 3 automatic retries per target). |

## `[notifications.ntfy]` & `[notifications.jellyfin]`

See [Notifications](../guides/notifications.md) for all notification keys and event toggles.
