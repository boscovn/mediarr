use std::path::{Path, PathBuf};

use anyhow::bail;
use reqwest::{ClientBuilder, RequestBuilder, Url};

/// Resolved HTTP/HTTPS or Unix domain socket endpoint for an integration client.
#[derive(Debug, Clone)]
pub struct ResolvedEndpoint {
    /// Base HTTP(S) URL passed to `reqwest` (never ends with `/`).
    /// When `unix_socket` is set, this uses plain `http://` so `reqwest` speaks HTTP over
    /// the local socket while preserving the target `Host` header and optional base path.
    pub base_url: String,
    /// Optional Unix domain socket path used as the underlying transport.
    pub unix_socket: Option<PathBuf>,
    /// True when the configured URL used `https://` and was mapped to plain `http://` over UDS.
    pub forwarded_https: bool,
    /// Original host[:port] from the configured URL when `forwarded_https` is true.
    pub forwarded_host: Option<String>,
    /// Human-readable target for logs and `/admin/status` (contains no secrets).
    pub display_target: String,
}

impl ResolvedEndpoint {
    /// Resolves an integration `url` and optional `unix_socket` into a concrete transport config.
    ///
    /// - If `unix_socket` is provided, all requests route over that Unix socket. When `url` is
    ///   empty or equals one of `default_urls_for_uds` (e.g. `"https://ntfy.sh"`), the request
    ///   base URL defaults to `"http://localhost"` so TLS is not mistakenly attempted on a local
    ///   plain-HTTP socket.
    /// - If `unix_socket` is `None` and `url` begins with `unix://`, the socket path is extracted
    ///   from the URL and the request base URL defaults to `"http://localhost"`.
    /// - If `unix_socket` is set and `url` uses `https://`, the scheme is mapped to `http://` for
    ///   the local UDS transport and `X-Forwarded-Proto: https` + `X-Forwarded-Host` are attached.
    pub fn resolve(
        url: &str,
        unix_socket: Option<&Path>,
        default_urls_for_uds: &[&str],
    ) -> anyhow::Result<Self> {
        let trimmed_url = url.trim().trim_end_matches('/');
        let configured_socket = unix_socket
            .filter(|p| !p.as_os_str().to_string_lossy().trim().is_empty())
            .map(Path::to_path_buf);

        let url_socket = strip_unix_scheme(trimmed_url);

        if configured_socket.is_some() && url_socket.is_some() {
            bail!("configure either unix_socket or a unix:// URL, not both");
        }

        if let Some(raw_sock) = url_socket {
            let sock = raw_sock.trim();
            if sock.is_empty() {
                bail!("unix:// socket path cannot be empty");
            }
            let path = PathBuf::from(sock);
            return Ok(Self {
                base_url: "http://localhost".to_string(),
                display_target: format!("unix:{}", path.display()),
                unix_socket: Some(path),
                forwarded_https: false,
                forwarded_host: None,
            });
        }

        if let Some(sock_path) = configured_socket {
            let is_default_url = trimmed_url.is_empty()
                || default_urls_for_uds.iter().any(|default_url| {
                    trimmed_url.eq_ignore_ascii_case(default_url.trim().trim_end_matches('/'))
                });

            if is_default_url {
                return Ok(Self {
                    base_url: "http://localhost".to_string(),
                    display_target: format!("unix:{}", sock_path.display()),
                    unix_socket: Some(sock_path),
                    forwarded_https: false,
                    forwarded_host: None,
                });
            }

            let (base_url, forwarded_https, forwarded_host) = downgrade_https_for_uds(trimmed_url);
            let display_target = if trimmed_url.eq_ignore_ascii_case("http://localhost") {
                format!("unix:{}", sock_path.display())
            } else {
                format!("{trimmed_url} (via unix:{})", sock_path.display())
            };

            return Ok(Self {
                base_url,
                unix_socket: Some(sock_path),
                forwarded_https,
                forwarded_host,
                display_target,
            });
        }

        Ok(Self {
            base_url: trimmed_url.to_string(),
            unix_socket: None,
            forwarded_https: false,
            forwarded_host: None,
            display_target: trimmed_url.to_string(),
        })
    }

    pub fn is_configured(&self) -> bool {
        !self.base_url.is_empty() || self.unix_socket.is_some()
    }

    pub fn is_unix_socket(&self) -> bool {
        self.unix_socket.is_some()
    }

    pub fn unix_socket_path(&self) -> Option<&Path> {
        self.unix_socket.as_deref()
    }

    pub fn url_for_path(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    pub fn apply_to_builder(&self, builder: ClientBuilder) -> anyhow::Result<ClientBuilder> {
        if let Some(ref sock) = self.unix_socket {
            #[cfg(unix)]
            {
                return Ok(builder.unix_socket(sock.as_path()));
            }
            #[cfg(not(unix))]
            {
                let _ = sock;
                bail!("Unix domain sockets are only supported on Unix platforms");
            }
        }
        Ok(builder)
    }

    /// Rewrites a dynamic URL (such as an OIDC discovery endpoint or Prowlarr download link)
    /// to plain `http://` when this endpoint communicates over a local Unix domain socket.
    pub fn rewrite_url_for_transport(&self, raw_url: &str) -> (String, bool, Option<String>) {
        if self.unix_socket.is_none() {
            return (raw_url.to_string(), false, None);
        }
        let (rewritten, downgraded, host) = downgrade_https_for_uds(raw_url);
        if downgraded {
            (
                rewritten,
                true,
                host.or_else(|| self.forwarded_host.clone()),
            )
        } else {
            (rewritten, self.forwarded_https, self.forwarded_host.clone())
        }
    }

    /// Applies reverse-proxy forwarding headers (`X-Forwarded-Proto` / `X-Forwarded-Host`)
    /// when communicating over a Unix domain socket on behalf of an `https://` logical origin.
    pub fn apply_headers(
        &self,
        mut req: RequestBuilder,
        forwarded_https: bool,
        forwarded_host: Option<&str>,
    ) -> RequestBuilder {
        if self.unix_socket.is_some() && forwarded_https {
            req = req.header("X-Forwarded-Proto", "https");
            if let Some(host) = forwarded_host
                && !host.trim().is_empty()
            {
                req = req.header("X-Forwarded-Host", host);
            }
        }
        req
    }

    pub fn apply_default_headers(&self, req: RequestBuilder) -> RequestBuilder {
        self.apply_headers(req, self.forwarded_https, self.forwarded_host.as_deref())
    }
}

fn strip_unix_scheme(url: &str) -> Option<&str> {
    if url.len() >= 7 && url[..7].eq_ignore_ascii_case("unix://") {
        Some(&url[7..])
    } else {
        None
    }
}

fn downgrade_https_for_uds(url: &str) -> (String, bool, Option<String>) {
    if url.len() >= 8 && url[..8].eq_ignore_ascii_case("https://") {
        let rewritten = format!("http://{}", &url[8..]);
        let host = extract_host_header(&rewritten);
        (rewritten, true, host)
    } else {
        (url.to_string(), false, None)
    }
}

fn extract_host_header(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    let host = parsed.host_str()?;
    match parsed.port() {
        Some(port) => Some(format!("{host}:{port}")),
        None => Some(host.to_string()),
    }
}
