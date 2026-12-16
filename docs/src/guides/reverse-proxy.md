# Reverse Proxies & Unix Domain Sockets

In production, run Mediarr behind an HTTPS-terminating reverse proxy such as Caddy, Nginx, or Traefik.

## Required Mediarr Settings Behind HTTPS

```toml
[server]
base_url = "https://mediarr.example.com"
trusted_proxies = ["127.0.0.1", "::1"]

[auth]
secure_cookies = true
```

- `trusted_proxies` accepts individual IP addresses (`"127.0.0.1"`, `"::1"`) and CIDR blocks (`"172.16.0.0/12"`, `"10.0.0.0/8"`, `"fd00::/8"`).
- `secure_cookies = true` upgrades the session cookie to `__Host-mediarr_session` with the `Secure` attribute.

## Unix Domain Sockets (UDS)

On a single host, Mediarr can listen on a local Unix domain socket instead of a TCP port:

```toml
[server]
unix_socket = "/run/mediarr/mediarr.sock"
unix_socket_mode = "0660"
base_url = "https://mediarr.example.com"
```

When listening on a Unix domain socket, Mediarr automatically trusts the immediate reverse proxy (`nearest(1)`), removes stale socket files on startup, and unlinks the socket on graceful shutdown. Add your reverse proxy user (`caddy` or `nginx`) to the `mediarr` group so it can connect to a `0660` socket.

## Caddy Example

See [`contrib/caddy.Caddyfile`](https://github.com/boscovn/mediarr/blob/main/contrib/caddy.Caddyfile):

```caddyfile
mediarr.example.com {
    encode zstd gzip
    reverse_proxy 127.0.0.1:3000 {
        flush_interval -1
    }
}
```

For Unix sockets, replace `127.0.0.1:3000` with `unix//run/mediarr/mediarr.sock`.

## Nginx Example

See [`contrib/nginx.conf`](https://github.com/boscovn/mediarr/blob/main/contrib/nginx.conf) for a complete TLS + HTTP/2 server block with `proxy_buffering off` so Topcoat's reactive NDJSON updates stream immediately.

## Integration Unix Domain Sockets

Self-hosted integrations can also communicate over UDS via `unix_socket` (or `url = "unix:///path/to.sock"`):
- `[notifications.jellyfin]` (Kestrel Unix socket; keep `url = "http://localhost/jellyfin"` if using a custom BaseUrl)
- `[notifications.ntfy]` (`listen-unix`)
- `[auth.oidc]` (backend discovery/token/userinfo calls over UDS while keeping public HTTPS `issuer_url` for browser redirects)
- `[indexers.prowlarr]` and `[downloads.qbittorrent]` (local UDS or `socat` bridge)
