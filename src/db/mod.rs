pub mod blocklist;
pub mod downloads;
pub mod media;
pub mod requests;
pub mod users;

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use anyhow::Context;
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

pub async fn connect(path: &Path) -> anyhow::Result<SqlitePool> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create database directory {}", parent.display()))?;
    }

    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));

    let pool = SqlitePoolOptions::new()
        .max_connections(10)
        .connect_with(options)
        .await
        .with_context(|| format!("failed to connect to sqlite database at {}", path.display()))?;

    migrate(&pool).await?;
    Ok(pool)
}

pub async fn connect_in_memory() -> anyhow::Result<SqlitePool> {
    let options = SqliteConnectOptions::from_str("sqlite::memory:")?
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));

    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await?;

    migrate(&pool).await?;
    Ok(pool)
}

pub async fn migrate(pool: &SqlitePool) -> anyhow::Result<()> {
    sqlx::migrate!("./migrations")
        .run(pool)
        .await
        .context("failed to run SQLite migrations")?;
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct DbStats {
    pub users: i64,
    pub movies: i64,
    pub movies_available: i64,
    pub tv_shows: i64,
    pub episodes_available: i64,
    pub pending_requests: i64,
    pub active_downloads: i64,
}

pub async fn stats(pool: &SqlitePool) -> anyhow::Result<DbStats> {
    let users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await?;
    let movies: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM movies")
        .fetch_one(pool)
        .await?;
    let movies_available: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM movies WHERE status = 'available'")
            .fetch_one(pool)
            .await?;
    let tv_shows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tv_shows")
        .fetch_one(pool)
        .await?;
    let episodes_available: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM episodes WHERE status = 'available'")
            .fetch_one(pool)
            .await?;
    let pending_requests: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM media_requests WHERE status = 'pending'")
            .fetch_one(pool)
            .await?;
    let active_downloads: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM downloads WHERE status IN ('queued', 'downloading', 'completed', 'importing')",
    )
    .fetch_one(pool)
    .await?;

    Ok(DbStats {
        users,
        movies,
        movies_available,
        tv_shows,
        episodes_available,
        pending_requests,
        active_downloads,
    })
}
