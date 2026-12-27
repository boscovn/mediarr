use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use sqlx::{FromRow, QueryBuilder, Sqlite, SqlitePool};

use crate::db::media;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct EpisodeRef {
    pub season: i32,
    pub episode: i32,
}

impl EpisodeRef {
    pub fn code(&self) -> String {
        format!("S{:02}E{:02}", self.season, self.episode)
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct MediaRequest {
    pub id: i64,
    pub user_id: i64,
    pub media_type: String,
    pub tmdb_id: i64,
    pub movie_id: Option<i64>,
    pub tv_show_id: Option<i64>,
    pub requested_seasons: Option<String>,
    pub requested_episodes: Option<String>,
    pub status: String,
    pub note: Option<String>,
    pub reviewed_by: Option<i64>,
    pub reviewed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct MediaRequestView {
    pub id: i64,
    pub user_id: i64,
    pub requester_username: String,
    pub media_type: String,
    pub tmdb_id: i64,
    pub movie_id: Option<i64>,
    pub tv_show_id: Option<i64>,
    pub title: String,
    pub year: Option<i32>,
    pub poster_path: Option<String>,
    pub requested_seasons: Option<String>,
    pub requested_episodes: Option<String>,
    pub status: String,
    pub note: Option<String>,
    pub reviewer_username: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl MediaRequestView {
    pub fn parsed_seasons(&self) -> Vec<i32> {
        self.requested_seasons
            .as_deref()
            .and_then(|s| serde_json::from_str::<Vec<i32>>(s).ok())
            .unwrap_or_default()
    }

    pub fn parsed_episodes(&self) -> Vec<EpisodeRef> {
        self.requested_episodes
            .as_deref()
            .and_then(|s| serde_json::from_str::<Vec<EpisodeRef>>(s).ok())
            .unwrap_or_default()
    }
}

impl MediaRequest {
    pub fn parsed_seasons(&self) -> Vec<i32> {
        self.requested_seasons
            .as_deref()
            .and_then(|s| serde_json::from_str::<Vec<i32>>(s).ok())
            .unwrap_or_default()
    }

    pub fn parsed_episodes(&self) -> Vec<EpisodeRef> {
        self.requested_episodes
            .as_deref()
            .and_then(|s| serde_json::from_str::<Vec<EpisodeRef>>(s).ok())
            .unwrap_or_default()
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn create_request(
    pool: &SqlitePool,
    user_id: i64,
    media_type: &str,
    tmdb_id: i64,
    movie_id: Option<i64>,
    tv_show_id: Option<i64>,
    requested_seasons: Option<&[i32]>,
    status: &str,
    note: Option<&str>,
) -> anyhow::Result<MediaRequest> {
    create_request_with_episodes(
        pool,
        user_id,
        media_type,
        tmdb_id,
        movie_id,
        tv_show_id,
        requested_seasons,
        None,
        status,
        note,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn create_request_with_episodes(
    pool: &SqlitePool,
    user_id: i64,
    media_type: &str,
    tmdb_id: i64,
    movie_id: Option<i64>,
    tv_show_id: Option<i64>,
    requested_seasons: Option<&[i32]>,
    requested_episodes: Option<&[EpisodeRef]>,
    status: &str,
    note: Option<&str>,
) -> anyhow::Result<MediaRequest> {
    let seasons_json = requested_seasons
        .filter(|s| !s.is_empty())
        .map(serde_json::to_string)
        .transpose()?;
    let episodes_json = requested_episodes
        .filter(|e| !e.is_empty())
        .map(serde_json::to_string)
        .transpose()?;

    let req = sqlx::query_as::<_, MediaRequest>(
        "INSERT INTO media_requests (user_id, media_type, tmdb_id, movie_id, tv_show_id, requested_seasons, requested_episodes, status, note)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         RETURNING id, user_id, media_type, tmdb_id, movie_id, tv_show_id, requested_seasons, requested_episodes, status, note, reviewed_by, reviewed_at, created_at, updated_at",
    )
    .bind(user_id)
    .bind(media_type)
    .bind(tmdb_id)
    .bind(movie_id)
    .bind(tv_show_id)
    .bind(seasons_json)
    .bind(episodes_json)
    .bind(status)
    .bind(note)
    .fetch_one(pool)
    .await?;
    Ok(req)
}

pub async fn find_by_id(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<MediaRequest>> {
    let req = sqlx::query_as::<_, MediaRequest>(
        "SELECT id, user_id, media_type, tmdb_id, movie_id, tv_show_id, requested_seasons, requested_episodes, status, note, reviewed_by, reviewed_at, created_at, updated_at
         FROM media_requests
         WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(req)
}

pub async fn list_requests(
    pool: &SqlitePool,
    status_filter: Option<&str>,
    user_id_filter: Option<i64>,
) -> anyhow::Result<Vec<MediaRequestView>> {
    let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(
        "SELECT r.id, r.user_id, u.username AS requester_username, r.media_type, r.tmdb_id,
                r.movie_id, r.tv_show_id,
                COALESCE(m.title, t.title, 'Unknown') AS title,
                COALESCE(m.year, t.year) AS year,
                COALESCE(m.poster_path, t.poster_path) AS poster_path,
                r.requested_seasons, r.requested_episodes, r.status, r.note,
                rev.username AS reviewer_username,
                r.created_at, r.updated_at
         FROM media_requests r
         JOIN users u ON u.id = r.user_id
         LEFT JOIN users rev ON rev.id = r.reviewed_by
         LEFT JOIN movies m ON m.id = r.movie_id
         LEFT JOIN tv_shows t ON t.id = r.tv_show_id
         WHERE 1 = 1",
    );

    if let Some(status) = status_filter
        && !status.is_empty()
        && status != "all"
    {
        qb.push(" AND r.status = ");
        qb.push_bind(status);
    }

    if let Some(uid) = user_id_filter {
        qb.push(" AND r.user_id = ");
        qb.push_bind(uid);
    }

    qb.push(" ORDER BY r.created_at DESC, r.id DESC");

    let rows = qb
        .build_query_as::<MediaRequestView>()
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

pub async fn update_status(
    pool: &SqlitePool,
    request_id: i64,
    status: &str,
    reviewed_by: Option<i64>,
    note: Option<&str>,
) -> anyhow::Result<()> {
    if reviewed_by.is_some() {
        sqlx::query(
            "UPDATE media_requests
             SET status = ?,
                 reviewed_by = ?,
                 reviewed_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
                 note = COALESCE(?, note),
                 updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
             WHERE id = ?",
        )
        .bind(status)
        .bind(reviewed_by)
        .bind(note)
        .bind(request_id)
        .execute(pool)
        .await?;
    } else {
        sqlx::query(
            "UPDATE media_requests
             SET status = ?,
                 note = COALESCE(?, note),
                 updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
             WHERE id = ?",
        )
        .bind(status)
        .bind(note)
        .bind(request_id)
        .execute(pool)
        .await?;
    }
    Ok(())
}

pub async fn sync_movie_requests_status(
    pool: &SqlitePool,
    movie_id: i64,
    status: &str,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE media_requests
         SET status = ?, updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE movie_id = ? AND status NOT IN ('declined')",
    )
    .bind(status)
    .bind(movie_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Recomputes each non-pending/non-declined TV request's status against its exact
/// requested seasons and/or individual episodes.
pub async fn sync_tv_requests_status(pool: &SqlitePool, tv_show_id: i64) -> anyhow::Result<()> {
    let episodes = media::list_episodes(pool, tv_show_id).await?;
    let active_reqs = sqlx::query_as::<_, MediaRequest>(
        "SELECT id, user_id, media_type, tmdb_id, movie_id, tv_show_id, requested_seasons, requested_episodes, status, note, reviewed_by, reviewed_at, created_at, updated_at
         FROM media_requests
         WHERE tv_show_id = ? AND status NOT IN ('pending', 'declined')",
    )
    .bind(tv_show_id)
    .fetch_all(pool)
    .await?;

    for req in active_reqs {
        let req_seasons = req.parsed_seasons();
        let req_episodes = req.parsed_episodes();

        let target_eps: Vec<&media::Episode> = episodes
            .iter()
            .filter(|e| {
                req_seasons.contains(&e.season_number)
                    || req_episodes
                        .iter()
                        .any(|re| re.season == e.season_number && re.episode == e.episode_number)
            })
            .collect();

        if target_eps.is_empty() {
            continue;
        }

        let next_status = if target_eps.iter().all(|e| e.status == "available") {
            "available"
        } else if target_eps.iter().any(|e| e.status == "available") {
            "partially_available"
        } else if target_eps.iter().any(|e| e.status == "downloading") {
            "downloading"
        } else {
            continue;
        };

        if next_status != req.status {
            sqlx::query(
                "UPDATE media_requests
                 SET status = ?, updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
                 WHERE id = ?",
            )
            .bind(next_status)
            .bind(req.id)
            .execute(pool)
            .await?;
        }
    }

    Ok(())
}

pub async fn delete_request(pool: &SqlitePool, request_id: i64) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM media_requests WHERE id = ?")
        .bind(request_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn count_for_movie(pool: &SqlitePool, movie_id: i64) -> anyhow::Result<i64> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM media_requests WHERE movie_id = ?")
        .bind(movie_id)
        .fetch_one(pool)
        .await?;
    Ok(count)
}

pub async fn list_active_for_tv_show(
    pool: &SqlitePool,
    tv_show_id: i64,
) -> anyhow::Result<Vec<MediaRequest>> {
    let rows = sqlx::query_as::<_, MediaRequest>(
        "SELECT id, user_id, media_type, tmdb_id, movie_id, tv_show_id, requested_seasons, requested_episodes, status, note, reviewed_by, reviewed_at, created_at, updated_at
         FROM media_requests
         WHERE tv_show_id = ? AND status != 'declined'",
    )
    .bind(tv_show_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn list_approved_for_tv_show(
    pool: &SqlitePool,
    tv_show_id: i64,
) -> anyhow::Result<Vec<MediaRequest>> {
    let rows = sqlx::query_as::<_, MediaRequest>(
        "SELECT id, user_id, media_type, tmdb_id, movie_id, tv_show_id, requested_seasons, requested_episodes, status, note, reviewed_by, reviewed_at, created_at, updated_at
         FROM media_requests
         WHERE tv_show_id = ? AND status NOT IN ('pending', 'declined')
         ORDER BY created_at DESC, id DESC",
    )
    .bind(tv_show_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn list_pending_for_tv_show(
    pool: &SqlitePool,
    tv_show_id: i64,
) -> anyhow::Result<Vec<MediaRequest>> {
    let rows = sqlx::query_as::<_, MediaRequest>(
        "SELECT id, user_id, media_type, tmdb_id, movie_id, tv_show_id, requested_seasons, requested_episodes, status, note, reviewed_by, reviewed_at, created_at, updated_at
         FROM media_requests
         WHERE tv_show_id = ? AND status = 'pending'
         ORDER BY created_at DESC, id DESC",
    )
    .bind(tv_show_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn list_tv_show_ids_for_user(
    pool: &SqlitePool,
    user_id: i64,
) -> anyhow::Result<Vec<i64>> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT tv_show_id
         FROM media_requests
         WHERE user_id = ? AND tv_show_id IS NOT NULL",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    Ok(ids)
}

/// Returns `(movie_tmdb_ids, tv_tmdb_ids)` requested (non-declined) by the given user.
pub async fn list_requested_tmdb_ids_for_user(
    pool: &SqlitePool,
    user_id: i64,
) -> anyhow::Result<(HashSet<i64>, HashSet<i64>)> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT DISTINCT media_type, tmdb_id
         FROM media_requests
         WHERE user_id = ? AND status != 'declined'",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;

    let mut movies = HashSet::new();
    let mut tv = HashSet::new();
    for (media_type, tmdb_id) in rows {
        match media_type.as_str() {
            "movie" => {
                movies.insert(tmdb_id);
            }
            "tv" => {
                tv.insert(tmdb_id);
            }
            _ => {}
        }
    }
    Ok((movies, tv))
}

pub async fn count_for_tv_show(pool: &SqlitePool, tv_show_id: i64) -> anyhow::Result<i64> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM media_requests WHERE tv_show_id = ?")
        .bind(tv_show_id)
        .fetch_one(pool)
        .await?;
    Ok(count)
}

pub async fn count_pending(pool: &SqlitePool) -> anyhow::Result<i64> {
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM media_requests WHERE status = 'pending'")
            .fetch_one(pool)
            .await?;
    Ok(count)
}

pub async fn find_latest_for_media(
    pool: &SqlitePool,
    media_type: &str,
    tmdb_id: i64,
) -> anyhow::Result<Option<MediaRequest>> {
    let req = sqlx::query_as::<_, MediaRequest>(
        "SELECT id, user_id, media_type, tmdb_id, movie_id, tv_show_id, requested_seasons, requested_episodes, status, note, reviewed_by, reviewed_at, created_at, updated_at
         FROM media_requests
         WHERE media_type = ? AND tmdb_id = ?
         ORDER BY created_at DESC, id DESC
         LIMIT 1",
    )
    .bind(media_type)
    .bind(tmdb_id)
    .fetch_optional(pool)
    .await?;
    Ok(req)
}
