use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{Duration as ChronoDuration, Utc};
use reqwest::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tokio::sync::RwLock;
use tracing::{info, warn};

use crate::config::{Config, OidcConfig};
use crate::db::users::{self, User};
use crate::integrations::HealthStatus;
use crate::integrations::transport::ResolvedEndpoint;

#[derive(Debug, Clone, Deserialize)]
pub struct OidcDiscovery {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    #[serde(default)]
    pub userinfo_endpoint: Option<String>,
    #[serde(default)]
    pub end_session_endpoint: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    id_token: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Claims {
    #[serde(default)]
    sub: String,
    #[serde(default)]
    iss: Option<String>,
    #[serde(default)]
    aud: Option<Audience>,
    #[serde(default)]
    exp: Option<i64>,
    #[serde(default)]
    nonce: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    preferred_username: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    groups: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Audience {
    Single(String),
    Multiple(Vec<String>),
}

impl Audience {
    fn contains(&self, client_id: &str) -> bool {
        match self {
            Self::Single(s) => s == client_id,
            Self::Multiple(list) => list.iter().any(|s| s == client_id),
        }
    }
}

#[derive(Debug, Clone)]
pub struct OidcClient {
    http: Client,
    endpoint: ResolvedEndpoint,
    config: OidcConfig,
    discovery: Arc<RwLock<Option<OidcDiscovery>>>,
}

impl OidcClient {
    pub fn new(config: OidcConfig) -> anyhow::Result<Self> {
        let endpoint =
            ResolvedEndpoint::resolve(&config.issuer_url, config.unix_socket.as_deref(), &[])
                .context("invalid OIDC endpoint configuration")?;
        let builder = Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent("mediarr/0.1");
        let http = endpoint
            .apply_to_builder(builder)?
            .build()
            .context("failed to build OIDC HTTP client")?;
        Ok(Self {
            http,
            endpoint,
            config,
            discovery: Arc::new(RwLock::new(None)),
        })
    }

    pub fn is_enabled(&self) -> bool {
        self.config.enabled
    }

    pub fn config(&self) -> &OidcConfig {
        &self.config
    }

    pub fn display_target(&self) -> &str {
        &self.endpoint.display_target
    }

    pub fn redirect_uri(base_url: &str) -> String {
        format!("{}/auth/oidc/callback", base_url.trim_end_matches('/'))
    }

    pub async fn discover(&self) -> anyhow::Result<OidcDiscovery> {
        if !self.config.enabled {
            bail!("OIDC is disabled in config.toml");
        }
        if let Some(cached) = self.discovery.read().await.clone() {
            return Ok(cached);
        }

        let issuer = self.endpoint.base_url.trim_end_matches('/');
        let url = if issuer.ends_with("/.well-known/openid-configuration") {
            issuer.to_string()
        } else {
            format!("{issuer}/.well-known/openid-configuration")
        };

        let req = self.endpoint.apply_default_headers(self.http.get(&url));
        let doc = req
            .send()
            .await
            .with_context(|| {
                format!(
                    "failed to fetch OIDC discovery document from {}",
                    self.endpoint.display_target
                )
            })?
            .error_for_status()
            .context("OIDC discovery endpoint returned an error status")?
            .json::<OidcDiscovery>()
            .await
            .context("failed to parse OIDC discovery document")?;

        *self.discovery.write().await = Some(doc.clone());
        Ok(doc)
    }

    /// Starts an OIDC Authorization Code + PKCE (S256) flow and returns the provider redirect URL.
    pub async fn begin_login(&self, db: &SqlitePool, base_url: &str) -> anyhow::Result<String> {
        let doc = self.discover().await?;
        let state = random_url_token(32)?;
        let nonce = random_url_token(32)?;
        let code_verifier = random_url_token(32)?;
        let code_challenge = pkce_s256_challenge(&code_verifier);

        let expires_at = Utc::now() + ChronoDuration::minutes(10);
        users::save_oidc_state(db, &state, &nonce, &code_verifier, expires_at).await?;

        let redirect_uri = Self::redirect_uri(base_url);
        let scope = if self.config.scopes.is_empty() {
            "openid profile email groups".to_string()
        } else {
            self.config.scopes.join(" ")
        };

        let sep = if doc.authorization_endpoint.contains('?') {
            "&"
        } else {
            "?"
        };

        let url = format!(
            "{}{sep}response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&nonce={}&code_challenge={}&code_challenge_method=S256",
            doc.authorization_endpoint,
            urlencoding::encode(self.config.client_id.trim()),
            urlencoding::encode(&redirect_uri),
            urlencoding::encode(&scope),
            urlencoding::encode(&state),
            urlencoding::encode(&nonce),
            urlencoding::encode(&code_challenge),
        );
        Ok(url)
    }

    /// Completes the OIDC callback, exchanges the code, validates claims, syncs LLDAP groups -> roles,
    /// and returns the authenticated Mediarr `User`.
    pub async fn finish_login(
        &self,
        db: &SqlitePool,
        app_config: &Config,
        code: &str,
        state: &str,
    ) -> anyhow::Result<User> {
        let Some(stored) = users::take_oidc_state(db, state).await? else {
            bail!("Invalid or expired OIDC login state; please try signing in again");
        };

        let doc = self.discover().await?;
        let redirect_uri = Self::redirect_uri(&app_config.server.base_url);

        // Exchange authorization code at token_endpoint using HTTP Basic Auth (Authelia's default `client_secret_basic`)
        // plus form body parameters for broad provider compatibility.
        let (token_url, token_fwd_https, token_fwd_host) =
            self.endpoint.rewrite_url_for_transport(&doc.token_endpoint);
        let mut token_req = self.endpoint.apply_headers(
            self.http.post(&token_url).form(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", redirect_uri.as_str()),
                ("code_verifier", stored.code_verifier.as_str()),
                ("client_id", self.config.client_id.trim()),
            ]),
            token_fwd_https,
            token_fwd_host.as_deref(),
        );

        if !self.config.client_secret.is_empty() {
            token_req = token_req.basic_auth(
                self.config.client_id.trim(),
                Some(self.config.client_secret.as_str()),
            );
        }

        let token_resp = token_req
            .send()
            .await
            .context("failed to exchange authorization code at OIDC token endpoint")?
            .error_for_status()
            .context("OIDC token endpoint rejected authorization code")?
            .json::<TokenResponse>()
            .await
            .context("failed to parse OIDC token response")?;

        let mut merged_claims = Claims::default();

        if let Some(ref id_token) = token_resp.id_token {
            let id_claims = decode_jwt_payload(id_token)?;
            validate_id_token_claims(
                &id_claims,
                &doc.issuer,
                self.config.client_id.trim(),
                &stored.nonce,
            )?;
            merged_claims = id_claims;
        }

        // Fetch UserInfo endpoint as well — in Authelia + LLDAP, `groups`, `email`, and
        // `preferred_username` are reliably returned from UserInfo even if omitted from id_token.
        if let Some(ref userinfo_url) = doc.userinfo_endpoint {
            let (ui_url, ui_fwd_https, ui_fwd_host) =
                self.endpoint.rewrite_url_for_transport(userinfo_url);
            let ui_req = self.endpoint.apply_headers(
                self.http.get(&ui_url).bearer_auth(&token_resp.access_token),
                ui_fwd_https,
                ui_fwd_host.as_deref(),
            );
            match ui_req.send().await {
                Ok(resp) if resp.status().is_success() => {
                    if let Ok(ui_claims) = resp.json::<Claims>().await {
                        merge_claims(&mut merged_claims, ui_claims)?;
                    }
                }
                Ok(resp) => {
                    warn!(status = %resp.status(), "OIDC userinfo endpoint returned non-success status");
                }
                Err(err) => {
                    warn!(error = %err, "OIDC userinfo request failed; continuing with ID token claims");
                }
            }
        }

        if merged_claims.sub.trim().is_empty() {
            bail!("OIDC provider did not return a valid `sub` claim");
        }

        sync_oidc_user(db, app_config, &merged_claims).await
    }

    pub async fn end_session_url(&self) -> Option<String> {
        if !self.config.enabled {
            return None;
        }
        self.discover().await.ok()?.end_session_endpoint
    }

    pub async fn health_check(&self) -> HealthStatus {
        if !self.config.enabled {
            return HealthStatus::disabled("Disabled (local auth mode)");
        }
        match self.discover().await {
            Ok(doc) => {
                if let Some(sock) = self.endpoint.unix_socket_path() {
                    HealthStatus::healthy(format!(
                        "Connected ({} — {} via unix:{})",
                        self.config.display_name,
                        doc.issuer,
                        sock.display()
                    ))
                } else {
                    HealthStatus::healthy(format!(
                        "Connected ({} — {})",
                        self.config.display_name, doc.issuer
                    ))
                }
            }
            Err(err) => HealthStatus::unhealthy(err.to_string()),
        }
    }
}

fn validate_id_token_claims(
    claims: &Claims,
    expected_issuer: &str,
    expected_client_id: &str,
    expected_nonce: &str,
) -> anyhow::Result<()> {
    if let Some(ref iss) = claims.iss
        && iss.trim_end_matches('/') != expected_issuer.trim_end_matches('/')
    {
        bail!("OIDC ID token issuer mismatch: expected {expected_issuer}, got {iss}");
    }
    if let Some(ref aud) = claims.aud
        && !aud.contains(expected_client_id)
    {
        bail!("OIDC ID token audience does not include client_id");
    }
    if let Some(exp) = claims.exp
        && Utc::now().timestamp() > exp + 60
    {
        bail!("OIDC ID token has expired");
    }
    if let Some(ref nonce) = claims.nonce
        && nonce != expected_nonce
    {
        bail!("OIDC ID token nonce mismatch");
    }
    Ok(())
}

fn merge_claims(base: &mut Claims, extra: Claims) -> anyhow::Result<()> {
    if !base.sub.is_empty() && !extra.sub.is_empty() && base.sub != extra.sub {
        bail!("OIDC UserInfo subject does not match ID token subject");
    }
    if base.sub.is_empty() {
        base.sub = extra.sub;
    }
    if extra.email.is_some() {
        base.email = extra.email;
    }
    if extra.preferred_username.is_some() {
        base.preferred_username = extra.preferred_username;
    }
    if extra.name.is_some() {
        base.name = extra.name;
    }
    for group in extra.groups {
        if !base.groups.iter().any(|g| g.eq_ignore_ascii_case(&group)) {
            base.groups.push(group);
        }
    }
    Ok(())
}

async fn sync_oidc_user(
    db: &SqlitePool,
    app_config: &Config,
    claims: &Claims,
) -> anyhow::Result<User> {
    let oidc_cfg = &app_config.auth.oidc;
    let sub = claims.sub.trim();

    let email = claims
        .email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{sub}@oidc.local"));

    let desired_username = claims
        .preferred_username
        .as_deref()
        .or(claims.name.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| email.split('@').next().unwrap_or(sub).to_string());

    let (role, auto_movies, auto_tv) = resolve_permissions(app_config, &email, &claims.groups);

    // 1. Lookup by linked OIDC `sub`
    if let Some(existing) = users::find_by_oidc_subject(db, sub).await? {
        sync_permissions_if_configured(db, oidc_cfg, &existing, role, auto_movies, auto_tv).await?;
        return Ok(users::find_by_id(db, existing.id)
            .await?
            .unwrap_or(existing));
    }

    // 2. Fallback: match existing user by email and link `oidc_subject`
    if let Some(existing) = users::find_by_email(db, &email).await? {
        users::link_oidc_subject(db, existing.id, sub).await?;
        sync_permissions_if_configured(db, oidc_cfg, &existing, role, auto_movies, auto_tv).await?;
        info!(user = %existing.username, "Linked existing user to OIDC subject");
        return Ok(users::find_by_id(db, existing.id)
            .await?
            .unwrap_or(existing));
    }

    // 3. Provision a new user if auto_create_users is enabled
    if !oidc_cfg.auto_create_users {
        bail!(
            "Account provisioning via OIDC is disabled; ask an administrator to create your account first"
        );
    }

    let existing_count = users::count_users(db).await?;
    let (final_role, final_movies, final_tv) = if existing_count == 0
        && oidc_cfg.admin_groups.is_empty()
        && app_config.auth.admin_emails.is_empty()
    {
        // Bootstrap first user as admin if no group/email rules were configured
        ("admin", true, true)
    } else {
        (role, auto_movies, auto_tv)
    };

    // Disambiguate username if another user already took it
    let username = unique_username(db, &desired_username, sub).await?;
    let user = users::create_oidc_user(
        db,
        sub,
        &email,
        &username,
        final_role,
        final_movies,
        final_tv,
    )
    .await?;

    info!(user = %user.username, role = %user.role, groups = ?claims.groups, "Provisioned new OIDC user");
    Ok(user)
}

async fn sync_permissions_if_configured(
    db: &SqlitePool,
    oidc_cfg: &OidcConfig,
    existing: &User,
    role: &'static str,
    auto_movies: bool,
    auto_tv: bool,
) -> anyhow::Result<()> {
    let has_group_rules = !oidc_cfg.admin_groups.is_empty()
        || !oidc_cfg.auto_approve_movie_groups.is_empty()
        || !oidc_cfg.auto_approve_tv_groups.is_empty();

    if has_group_rules || role == "admin" {
        let next_role = if has_group_rules {
            role
        } else {
            existing.role.as_str()
        };
        let next_movies = if !oidc_cfg.auto_approve_movie_groups.is_empty() || next_role == "admin"
        {
            auto_movies || next_role == "admin"
        } else {
            existing.auto_approve_movies
        };
        let next_tv = if !oidc_cfg.auto_approve_tv_groups.is_empty() || next_role == "admin" {
            auto_tv || next_role == "admin"
        } else {
            existing.auto_approve_tv
        };

        users::update_permissions(db, existing.id, next_role, next_movies, next_tv).await?;
    }
    Ok(())
}

pub fn resolve_permissions(
    app_config: &Config,
    email: &str,
    groups: &[String],
) -> (&'static str, bool, bool) {
    let oidc = &app_config.auth.oidc;
    let is_admin =
        app_config.is_admin_email(email) || any_group_matches(groups, &oidc.admin_groups);
    let auto_movies = is_admin || any_group_matches(groups, &oidc.auto_approve_movie_groups);
    let auto_tv = is_admin || any_group_matches(groups, &oidc.auto_approve_tv_groups);
    let role = if is_admin { "admin" } else { "user" };
    (role, auto_movies, auto_tv)
}

fn any_group_matches(user_groups: &[String], target_groups: &[String]) -> bool {
    user_groups.iter().any(|ug| {
        let ug = ug.trim();
        target_groups
            .iter()
            .any(|tg| ug.eq_ignore_ascii_case(tg.trim()))
    })
}

async fn unique_username(db: &SqlitePool, preferred: &str, sub: &str) -> anyhow::Result<String> {
    let base: String = preferred
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.')
        .take(28)
        .collect();
    let candidate = if base.len() >= 2 {
        base
    } else {
        format!("user_{}", &sub[..sub.len().min(8)])
    };

    if users::find_by_login(db, &candidate).await?.is_none() {
        return Ok(candidate);
    }

    let suffix: String = sub
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(6)
        .collect();
    Ok(format!("{candidate}_{suffix}"))
}

fn decode_jwt_payload(token: &str) -> anyhow::Result<Claims> {
    let mut parts = token.split('.');
    let _header = parts.next().context("malformed JWT: missing header")?;
    let payload_b64 = parts.next().context("malformed JWT: missing payload")?;
    let payload_bytes = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .context("failed to base64url-decode JWT payload")?;
    let claims: Claims =
        serde_json::from_slice(&payload_bytes).context("failed to deserialize JWT claims")?;
    Ok(claims)
}

fn random_url_token(len_bytes: usize) -> anyhow::Result<String> {
    let mut buf = vec![0u8; len_bytes];
    getrandom::fill(&mut buf).map_err(|e| anyhow::anyhow!("CSPRNG failed: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

pub fn pkce_s256_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}
