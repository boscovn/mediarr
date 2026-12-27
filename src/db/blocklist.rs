use std::collections::HashSet;

use sqlx::{FromRow, SqlitePool};

#[derive(Debug, Clone, FromRow)]
pub struct BlocklistedRelease {
    pub id: i64,
    pub media_type: String,
    pub movie_id: Option<i64>,
    pub tv_show_id: Option<i64>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub info_hash: Option<String>,
    pub normalized_title: String,
    pub release_title: String,
    pub indexer_name: String,
    pub reason: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct NewBlocklistEntry {
    pub media_type: String,
    pub movie_id: Option<i64>,
    pub tv_show_id: Option<i64>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub info_hash: Option<String>,
    pub release_title: String,
    pub indexer_name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default)]
pub struct BlocklistSet {
    pub hashes: HashSet<String>,
    pub titles: HashSet<String>,
}

impl BlocklistSet {
    pub fn is_empty(&self) -> bool {
        self.hashes.is_empty() && self.titles.is_empty()
    }

    pub fn matches(&self, info_hash: Option<&str>, title: &str) -> bool {
        if let Some(hash) = info_hash.and_then(normalize_hash)
            && self.hashes.contains(&hash)
        {
            return true;
        }
        let norm = normalize_release_title(title);
        !norm.is_empty() && self.titles.contains(&norm)
    }

    pub fn from_entries(entries: &[BlocklistedRelease]) -> Self {
        let mut set = Self::default();
        for entry in entries {
            if let Some(hash) = entry.info_hash.as_deref().and_then(normalize_hash) {
                set.hashes.insert(hash);
            }
            if !entry.normalized_title.is_empty() {
                set.titles.insert(entry.normalized_title.clone());
            }
        }
        set
    }
}

pub fn normalize_hash(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

pub fn normalize_release_title(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub async fn add_entry(
    pool: &SqlitePool,
    entry: &NewBlocklistEntry,
) -> anyhow::Result<BlocklistedRelease> {
    let norm_hash = entry.info_hash.as_deref().and_then(normalize_hash);
    let norm_title = normalize_release_title(&entry.release_title);

    let row = sqlx::query_as::<_, BlocklistedRelease>(
        "INSERT INTO blocklisted_releases
            (media_type, movie_id, tv_show_id, season_number, episode_number,
             info_hash, normalized_title, release_title, indexer_name, reason)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         RETURNING id, media_type, movie_id, tv_show_id, season_number, episode_number,
                   info_hash, normalized_title, release_title, indexer_name, reason, created_at",
    )
    .bind(&entry.media_type)
    .bind(entry.movie_id)
    .bind(entry.tv_show_id)
    .bind(entry.season_number)
    .bind(entry.episode_number)
    .bind(&norm_hash)
    .bind(&norm_title)
    .bind(&entry.release_title)
    .bind(&entry.indexer_name)
    .bind(&entry.reason)
    .fetch_one(pool)
    .await?;

    Ok(row)
}

pub async fn list_for_movie(
    pool: &SqlitePool,
    movie_id: i64,
) -> anyhow::Result<Vec<BlocklistedRelease>> {
    let rows = sqlx::query_as::<_, BlocklistedRelease>(
        "SELECT id, media_type, movie_id, tv_show_id, season_number, episode_number,
                info_hash, normalized_title, release_title, indexer_name, reason, created_at
         FROM blocklisted_releases
         WHERE movie_id = ?
         ORDER BY created_at DESC, id DESC",
    )
    .bind(movie_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn list_for_tv(
    pool: &SqlitePool,
    tv_show_id: i64,
    season_number: Option<i32>,
    episode_number: Option<i32>,
) -> anyhow::Result<Vec<BlocklistedRelease>> {
    let rows = match (season_number, episode_number) {
        (Some(s), Some(e)) => {
            sqlx::query_as::<_, BlocklistedRelease>(
                "SELECT id, media_type, movie_id, tv_show_id, season_number, episode_number,
                        info_hash, normalized_title, release_title, indexer_name, reason, created_at
                 FROM blocklisted_releases
                 WHERE tv_show_id = ?
                   AND (season_number IS NULL OR season_number = ?)
                   AND (episode_number IS NULL OR episode_number = ?)
                 ORDER BY created_at DESC, id DESC",
            )
            .bind(tv_show_id)
            .bind(s)
            .bind(e)
            .fetch_all(pool)
            .await?
        }
        (Some(s), None) => {
            sqlx::query_as::<_, BlocklistedRelease>(
                "SELECT id, media_type, movie_id, tv_show_id, season_number, episode_number,
                        info_hash, normalized_title, release_title, indexer_name, reason, created_at
                 FROM blocklisted_releases
                 WHERE tv_show_id = ?
                   AND (season_number IS NULL OR season_number = ?)
                 ORDER BY created_at DESC, id DESC",
            )
            .bind(tv_show_id)
            .bind(s)
            .fetch_all(pool)
            .await?
        }
        _ => {
            sqlx::query_as::<_, BlocklistedRelease>(
                "SELECT id, media_type, movie_id, tv_show_id, season_number, episode_number,
                        info_hash, normalized_title, release_title, indexer_name, reason, created_at
                 FROM blocklisted_releases
                 WHERE tv_show_id = ?
                 ORDER BY created_at DESC, id DESC",
            )
            .bind(tv_show_id)
            .fetch_all(pool)
            .await?
        }
    };
    Ok(rows)
}

pub async fn list_all(pool: &SqlitePool, limit: i64) -> anyhow::Result<Vec<BlocklistedRelease>> {
    let rows = sqlx::query_as::<_, BlocklistedRelease>(
        "SELECT id, media_type, movie_id, tv_show_id, season_number, episode_number,
                info_hash, normalized_title, release_title, indexer_name, reason, created_at
         FROM blocklisted_releases
         ORDER BY created_at DESC, id DESC
         LIMIT ?",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn delete_by_id(pool: &SqlitePool, id: i64) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM blocklisted_releases WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn blocklist_set_for_movie(
    pool: &SqlitePool,
    movie_id: i64,
) -> anyhow::Result<BlocklistSet> {
    let entries = list_for_movie(pool, movie_id).await?;
    Ok(BlocklistSet::from_entries(&entries))
}

pub async fn blocklist_set_for_tv(
    pool: &SqlitePool,
    tv_show_id: i64,
    season_number: Option<i32>,
    episode_number: Option<i32>,
) -> anyhow::Result<BlocklistSet> {
    let entries = list_for_tv(pool, tv_show_id, season_number, episode_number).await?;
    Ok(BlocklistSet::from_entries(&entries))
}

pub async fn count_auto_blocklisted_for_movie(
    pool: &SqlitePool,
    movie_id: i64,
) -> anyhow::Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM blocklisted_releases
         WHERE movie_id = ? AND reason LIKE 'Auto-blocklisted:%'",
    )
    .bind(movie_id)
    .fetch_one(pool)
    .await?;
    Ok(count)
}

pub async fn count_auto_blocklisted_for_tv(
    pool: &SqlitePool,
    tv_show_id: i64,
    season_number: Option<i32>,
    episode_number: Option<i32>,
) -> anyhow::Result<i64> {
    let count: i64 = match (season_number, episode_number) {
        (Some(s), Some(e)) => {
            sqlx::query_scalar(
                "SELECT COUNT(*) FROM blocklisted_releases
                 WHERE tv_show_id = ? AND season_number = ? AND episode_number = ?
                   AND reason LIKE 'Auto-blocklisted:%'",
            )
            .bind(tv_show_id)
            .bind(s)
            .bind(e)
            .fetch_one(pool)
            .await?
        }
        (Some(s), None) => {
            sqlx::query_scalar(
                "SELECT COUNT(*) FROM blocklisted_releases
                 WHERE tv_show_id = ? AND season_number = ? AND episode_number IS NULL
                   AND reason LIKE 'Auto-blocklisted:%'",
            )
            .bind(tv_show_id)
            .bind(s)
            .fetch_one(pool)
            .await?
        }
        _ => {
            sqlx::query_scalar(
                "SELECT COUNT(*) FROM blocklisted_releases
                 WHERE tv_show_id = ? AND reason LIKE 'Auto-blocklisted:%'",
            )
            .bind(tv_show_id)
            .fetch_one(pool)
            .await?
        }
    };
    Ok(count)
}
