use chrono::{DateTime, Utc};
use sqlx::{FromRow, SqlitePool};

#[derive(Debug, Clone, FromRow)]
pub struct User {
    pub id: i64,
    pub email: String,
    pub username: String,
    pub password_hash: String,
    pub role: String,
    pub auto_approve_movies: bool,
    pub auto_approve_tv: bool,
    pub oidc_subject: Option<String>,
    pub ui_locale: Option<String>,
    pub calendar_token: Option<String>,
    pub created_at: String,
}

impl User {
    pub fn is_admin(&self) -> bool {
        self.role == "admin"
    }

    pub fn can_auto_approve_movies(&self) -> bool {
        self.is_admin() || self.auto_approve_movies
    }

    pub fn can_auto_approve_tv(&self) -> bool {
        self.is_admin() || self.auto_approve_tv
    }

    pub fn is_oidc_linked(&self) -> bool {
        self.oidc_subject.is_some()
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct OidcStateRecord {
    pub state: String,
    pub nonce: String,
    pub code_verifier: String,
    pub expires_at: String,
}

pub async fn count_users(pool: &SqlitePool) -> anyhow::Result<i64> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await?;
    Ok(count)
}

pub async fn list_users(pool: &SqlitePool) -> anyhow::Result<Vec<User>> {
    let users = sqlx::query_as::<_, User>(
        "SELECT id, email, username, password_hash, role, auto_approve_movies, auto_approve_tv, oidc_subject, ui_locale, calendar_token, created_at
         FROM users
         ORDER BY id ASC",
    )
    .fetch_all(pool)
    .await?;
    Ok(users)
}

pub async fn find_by_id(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<User>> {
    let user = sqlx::query_as::<_, User>(
        "SELECT id, email, username, password_hash, role, auto_approve_movies, auto_approve_tv, oidc_subject, ui_locale, calendar_token, created_at
         FROM users
         WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(user)
}

pub async fn find_by_login(pool: &SqlitePool, identifier: &str) -> anyhow::Result<Option<User>> {
    let user = sqlx::query_as::<_, User>(
        "SELECT id, email, username, password_hash, role, auto_approve_movies, auto_approve_tv, oidc_subject, ui_locale, calendar_token, created_at
         FROM users
         WHERE email = ? OR username = ?",
    )
    .bind(identifier)
    .bind(identifier)
    .fetch_optional(pool)
    .await?;
    Ok(user)
}

pub async fn find_by_email(pool: &SqlitePool, email: &str) -> anyhow::Result<Option<User>> {
    let user = sqlx::query_as::<_, User>(
        "SELECT id, email, username, password_hash, role, auto_approve_movies, auto_approve_tv, oidc_subject, ui_locale, calendar_token, created_at
         FROM users
         WHERE email = ?",
    )
    .bind(email.trim())
    .fetch_optional(pool)
    .await?;
    Ok(user)
}

pub async fn find_by_oidc_subject(pool: &SqlitePool, sub: &str) -> anyhow::Result<Option<User>> {
    let user = sqlx::query_as::<_, User>(
        "SELECT id, email, username, password_hash, role, auto_approve_movies, auto_approve_tv, oidc_subject, ui_locale, calendar_token, created_at
         FROM users
         WHERE oidc_subject = ?",
    )
    .bind(sub)
    .fetch_optional(pool)
    .await?;
    Ok(user)
}

pub async fn create_user(
    pool: &SqlitePool,
    email: &str,
    username: &str,
    password_hash: &str,
    role: &str,
    auto_approve_movies: bool,
    auto_approve_tv: bool,
) -> anyhow::Result<User> {
    let user = sqlx::query_as::<_, User>(
        "INSERT INTO users (email, username, password_hash, role, auto_approve_movies, auto_approve_tv)
         VALUES (?, ?, ?, ?, ?, ?)
         RETURNING id, email, username, password_hash, role, auto_approve_movies, auto_approve_tv, oidc_subject, ui_locale, calendar_token, created_at",
    )
    .bind(email.trim())
    .bind(username.trim())
    .bind(password_hash)
    .bind(role)
    .bind(auto_approve_movies)
    .bind(auto_approve_tv)
    .fetch_one(pool)
    .await?;
    Ok(user)
}

#[allow(clippy::too_many_arguments)]
pub async fn create_oidc_user(
    pool: &SqlitePool,
    oidc_subject: &str,
    email: &str,
    username: &str,
    role: &str,
    auto_approve_movies: bool,
    auto_approve_tv: bool,
) -> anyhow::Result<User> {
    // "!oidc" is intentionally not a valid PHC Argon2 hash so password login always fails.
    let user = sqlx::query_as::<_, User>(
        "INSERT INTO users (email, username, password_hash, role, auto_approve_movies, auto_approve_tv, oidc_subject)
         VALUES (?, ?, '!oidc', ?, ?, ?, ?)
         RETURNING id, email, username, password_hash, role, auto_approve_movies, auto_approve_tv, oidc_subject, ui_locale, calendar_token, created_at",
    )
    .bind(email.trim())
    .bind(username.trim())
    .bind(role)
    .bind(auto_approve_movies)
    .bind(auto_approve_tv)
    .bind(oidc_subject)
    .fetch_one(pool)
    .await?;
    Ok(user)
}

pub async fn link_oidc_subject(
    pool: &SqlitePool,
    user_id: i64,
    oidc_subject: &str,
) -> anyhow::Result<()> {
    sqlx::query("UPDATE users SET oidc_subject = ? WHERE id = ?")
        .bind(oidc_subject)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn update_permissions(
    pool: &SqlitePool,
    user_id: i64,
    role: &str,
    auto_approve_movies: bool,
    auto_approve_tv: bool,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE users
         SET role = ?, auto_approve_movies = ?, auto_approve_tv = ?
         WHERE id = ?",
    )
    .bind(role)
    .bind(auto_approve_movies)
    .bind(auto_approve_tv)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_ui_locale(
    pool: &SqlitePool,
    user_id: i64,
    ui_locale: Option<&str>,
) -> anyhow::Result<()> {
    sqlx::query("UPDATE users SET ui_locale = ? WHERE id = ?")
        .bind(ui_locale)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

fn generate_calendar_token() -> anyhow::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|e| anyhow::anyhow!("failed to generate calendar feed token: {e}"))?;
    Ok(hex::encode(bytes))
}

pub async fn ensure_calendar_token(pool: &SqlitePool, user_id: i64) -> anyhow::Result<String> {
    let existing: Option<Option<String>> =
        sqlx::query_scalar("SELECT calendar_token FROM users WHERE id = ?")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    if let Some(Some(token)) = existing
        && !token.trim().is_empty()
    {
        return Ok(token);
    }
    rotate_calendar_token(pool, user_id).await
}

pub async fn rotate_calendar_token(pool: &SqlitePool, user_id: i64) -> anyhow::Result<String> {
    let token = generate_calendar_token()?;
    sqlx::query("UPDATE users SET calendar_token = ? WHERE id = ?")
        .bind(&token)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(token)
}

pub async fn find_by_calendar_token(
    pool: &SqlitePool,
    token: &str,
) -> anyhow::Result<Option<User>> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let user = sqlx::query_as::<_, User>(
        "SELECT id, email, username, password_hash, role, auto_approve_movies, auto_approve_tv, oidc_subject, ui_locale, calendar_token, created_at
         FROM users
         WHERE calendar_token = ?",
    )
    .bind(trimmed)
    .fetch_optional(pool)
    .await?;
    Ok(user)
}

pub async fn delete_user(pool: &SqlitePool, user_id: i64) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn create_session(
    pool: &SqlitePool,
    token_hash_hex: &str,
    user_id: i64,
    expires_at: DateTime<Utc>,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT OR REPLACE INTO sessions (token_hash, user_id, expires_at)
         VALUES (?, ?, ?)",
    )
    .bind(token_hash_hex)
    .bind(user_id)
    .bind(expires_at.to_rfc3339())
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn find_user_by_session(
    pool: &SqlitePool,
    token_hash_hex: &str,
) -> anyhow::Result<Option<User>> {
    let now = Utc::now().to_rfc3339();
    let user = sqlx::query_as::<_, User>(
        "SELECT u.id, u.email, u.username, u.password_hash, u.role,
                u.auto_approve_movies, u.auto_approve_tv, u.oidc_subject, u.ui_locale, u.calendar_token, u.created_at
         FROM sessions s
         JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = ? AND s.expires_at > ?",
    )
    .bind(token_hash_hex)
    .bind(now)
    .fetch_optional(pool)
    .await?;
    Ok(user)
}

pub async fn delete_session(pool: &SqlitePool, token_hash_hex: &str) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
        .bind(token_hash_hex)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn purge_expired_sessions(pool: &SqlitePool) -> anyhow::Result<u64> {
    let now = Utc::now().to_rfc3339();
    let result = sqlx::query("DELETE FROM sessions WHERE expires_at <= ?")
        .bind(now)
        .execute(pool)
        .await?;
    Ok(result.rows_affected())
}

pub async fn purge_expired_oidc_states(pool: &SqlitePool) -> anyhow::Result<u64> {
    let now = Utc::now().to_rfc3339();
    let result = sqlx::query("DELETE FROM oidc_states WHERE expires_at <= ?")
        .bind(now)
        .execute(pool)
        .await?;
    Ok(result.rows_affected())
}

pub async fn save_oidc_state(
    pool: &SqlitePool,
    state: &str,
    nonce: &str,
    code_verifier: &str,
    expires_at: DateTime<Utc>,
) -> anyhow::Result<()> {
    // Clean up stale states opportunistically
    let now = Utc::now().to_rfc3339();
    let _ = sqlx::query("DELETE FROM oidc_states WHERE expires_at <= ?")
        .bind(&now)
        .execute(pool)
        .await;

    sqlx::query(
        "INSERT INTO oidc_states (state, nonce, code_verifier, expires_at)
         VALUES (?, ?, ?, ?)",
    )
    .bind(state)
    .bind(nonce)
    .bind(code_verifier)
    .bind(expires_at.to_rfc3339())
    .execute(pool)
    .await?;
    Ok(())
}

/// Atomically consumes a single-use OIDC state record if it exists and has not expired.
pub async fn take_oidc_state(
    pool: &SqlitePool,
    state: &str,
) -> anyhow::Result<Option<OidcStateRecord>> {
    let now = Utc::now().to_rfc3339();
    let record = sqlx::query_as::<_, OidcStateRecord>(
        "DELETE FROM oidc_states
         WHERE state = ? AND expires_at > ?
         RETURNING state, nonce, code_verifier, expires_at",
    )
    .bind(state)
    .bind(now)
    .fetch_optional(pool)
    .await?;
    Ok(record)
}
