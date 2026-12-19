use std::time::{Duration, SystemTime};

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use chrono::{DateTime, Utc};
use topcoat::context::{Cx, context, memoize};
use topcoat::cookie::{Cookie, Cookies, SameSite, cookies};
use topcoat::router::error::RouterErrorExt;
use topcoat::router::href;
use topcoat::session::{self, Token, TokenHash, TokenStore, TokenStoreFuture};

use crate::db::users::{self, User};
use crate::state::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AuthValidationError {
    #[error("Please enter a valid email address")]
    InvalidEmail,
    #[error("Username must be between 2 and 32 characters")]
    InvalidUsernameLength,
    #[error("Password must be at least 8 characters long")]
    PasswordTooShort,
    #[error("Local registration is disabled in config.toml")]
    LocalRegistrationDisabled,
    #[error("Public registration is disabled in config.toml")]
    PublicRegistrationDisabled,
    #[error("Email or username is already registered")]
    AlreadyRegistered,
}

/// Cookie-based session token store honoring `config.auth.secure_cookies`
/// so local/LAN HTTP setups work without requiring HTTPS.
pub struct MediarrCookieTokenStore {
    secure: bool,
}

impl MediarrCookieTokenStore {
    pub fn new(secure: bool) -> Self {
        Self { secure }
    }

    fn cookie_name(&self) -> &'static str {
        if self.secure {
            "__Host-mediarr_session"
        } else {
            "mediarr_session"
        }
    }
}

impl TokenStore for MediarrCookieTokenStore {
    fn read<'a>(&'a self, cx: &'a Cx) -> TokenStoreFuture<'a, Option<Token>> {
        let name = self.cookie_name();
        Box::pin(async move {
            let Some(cookie) = cookies(cx).get(name) else {
                return Ok(None);
            };
            Ok(Token::decode(cookie.value()).ok())
        })
    }

    fn write<'a>(
        &'a self,
        cx: &'a Cx,
        token: Token,
        max_age: Duration,
    ) -> TokenStoreFuture<'a, ()> {
        let name = self.cookie_name();
        let secure = self.secure;
        Box::pin(async move {
            let secs = max_age.as_secs().min(i64::MAX as u64) as i64;
            let cookie = Cookie::build((name, token.encode()))
                .path("/")
                .http_only(true)
                .same_site(SameSite::Lax)
                .secure(secure)
                .max_age(topcoat::cookie::time::Duration::seconds(secs))
                .build();
            cookies(cx).add(cookie);
            Ok(())
        })
    }

    fn delete<'a>(&'a self, cx: &'a Cx) -> TokenStoreFuture<'a, ()> {
        let name = self.cookie_name();
        let secure = self.secure;
        Box::pin(async move {
            let cookie = Cookie::build((name, ""))
                .path("/")
                .http_only(true)
                .same_site(SameSite::Lax)
                .secure(secure)
                .build();
            cookies(cx).remove(cookie);
            Ok(())
        })
    }
}

pub fn token_hash_hex(hash: &TokenHash) -> String {
    hex::encode(&hash[..])
}

pub fn hash_password(password: &str) -> anyhow::Result<String> {
    if password.len() < 8 {
        return Err(AuthValidationError::PasswordTooShort.into());
    }
    let hash = Argon2::default()
        .hash_password(password.as_bytes())
        .map_err(|e| anyhow::anyhow!("failed to hash password: {e}"))?;
    Ok(hash.to_string())
}

pub fn verify_password(password: &str, stored_hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(stored_hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub async fn register_user(
    state: &AppState,
    email: &str,
    username: &str,
    password: &str,
    force_admin_create: bool,
) -> anyhow::Result<User> {
    let email = email.trim();
    let username = username.trim();

    if email.is_empty() || !email.contains('@') {
        return Err(AuthValidationError::InvalidEmail.into());
    }
    if username.len() < 2 || username.len() > 32 {
        return Err(AuthValidationError::InvalidUsernameLength.into());
    }

    let existing_count = users::count_users(&state.db).await?;
    if !force_admin_create {
        if !state.config.auth.local_enabled {
            return Err(AuthValidationError::LocalRegistrationDisabled.into());
        }
        if existing_count > 0 && !state.config.auth.registration_enabled {
            return Err(AuthValidationError::PublicRegistrationDisabled.into());
        }
    }

    let is_admin = existing_count == 0 || state.config.is_admin_email(email);
    let role = if is_admin { "admin" } else { "user" };
    let password_hash = hash_password(password)?;

    users::create_user(
        &state.db,
        email,
        username,
        &password_hash,
        role,
        is_admin,
        is_admin,
    )
    .await
    .map_err(|err| {
        tracing::warn!(error = %err, "user creation failed");
        anyhow::Error::new(AuthValidationError::AlreadyRegistered)
    })
}

pub async fn authenticate(
    state: &AppState,
    identifier: &str,
    password: &str,
) -> anyhow::Result<Option<User>> {
    if !state.config.auth.local_enabled {
        return Ok(None);
    }
    let Some(user) = users::find_by_login(&state.db, identifier.trim()).await? else {
        return Ok(None);
    };
    if user.password_hash == "!oidc" {
        return Ok(None);
    }
    if verify_password(password, &user.password_hash) {
        Ok(Some(user))
    } else {
        Ok(None)
    }
}

pub async fn start_user_session(cx: &Cx, user: &User) -> topcoat::Result<()> {
    let state: &AppState = context(cx);
    let sess = session::start(cx).await?;
    let hash_hex = token_hash_hex(&sess.token_hash);
    let expires_at = system_time_to_utc(sess.expires_at);
    users::create_session(&state.db, &hash_hex, user.id, expires_at)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    Ok(())
}

pub async fn stop_user_session(cx: &Cx) -> topcoat::Result<()> {
    let state: &AppState = context(cx);
    if let Some(hash) = session::stop(cx).await? {
        let hash_hex = token_hash_hex(&hash);
        let _ = users::delete_session(&state.db, &hash_hex).await;
    }
    Ok(())
}

#[memoize(as_ref)]
pub async fn current_user(cx: &Cx) -> topcoat::Result<Option<User>> {
    let Some(hash) = session::token_hash(cx).await? else {
        return Ok(None);
    };
    let state: &AppState = context(cx);
    let hash_hex = token_hash_hex(&hash);
    let user = users::find_user_by_session(&state.db, &hash_hex)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    Ok(user)
}

pub async fn require_user(cx: &Cx) -> topcoat::Result<User> {
    let user = current_user(cx)
        .await?
        .as_ref()
        .cloned()
        .ok_or_redirect(href!(crate::app::login::page).resolve(cx))?;
    Ok(user)
}

pub async fn require_admin(cx: &Cx) -> topcoat::Result<User> {
    let user = require_user(cx).await?;
    if !user.is_admin() {
        return Err(topcoat::router::error::forbidden().into());
    }
    Ok(user)
}

pub async fn require_tv_manager(cx: &Cx) -> topcoat::Result<User> {
    let user = require_user(cx).await?;
    if !user.can_auto_approve_tv() {
        return Err(topcoat::router::error::forbidden().into());
    }
    Ok(user)
}

fn system_time_to_utc(st: SystemTime) -> DateTime<Utc> {
    DateTime::<Utc>::from(st)
}
