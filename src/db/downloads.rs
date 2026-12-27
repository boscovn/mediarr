use sqlx::{FromRow, SqlitePool};

#[derive(Debug, Clone, FromRow)]
pub struct Download {
    pub id: i64,
    pub media_type: String,
    pub movie_id: Option<i64>,
    pub tv_show_id: Option<i64>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub request_id: Option<i64>,
    pub title: String,
    pub indexer_name: String,
    pub info_hash: Option<String>,
    pub tag: String,
    pub download_url: String,
    pub size_bytes: i64,
    pub qbittorrent_state: String,
    pub progress: f64,
    pub download_speed: i64,
    pub eta_seconds: i64,
    pub content_path: Option<String>,
    pub quality_label: Option<String>,
    pub quality_score: Option<i32>,
    pub status: String,
    pub error_message: Option<String>,
    pub stalled_since: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct DownloadView {
    pub id: i64,
    pub media_type: String,
    pub movie_id: Option<i64>,
    pub tv_show_id: Option<i64>,
    pub tmdb_id: Option<i64>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub request_id: Option<i64>,
    pub title: String,
    pub indexer_name: String,
    pub info_hash: Option<String>,
    pub tag: String,
    pub download_url: String,
    pub size_bytes: i64,
    pub qbittorrent_state: String,
    pub progress: f64,
    pub download_speed: i64,
    pub eta_seconds: i64,
    pub content_path: Option<String>,
    pub quality_label: Option<String>,
    pub quality_score: Option<i32>,
    pub status: String,
    pub error_message: Option<String>,
    pub stalled_since: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct NewDownload {
    pub media_type: String,
    pub movie_id: Option<i64>,
    pub tv_show_id: Option<i64>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub request_id: Option<i64>,
    pub title: String,
    pub indexer_name: String,
    pub info_hash: Option<String>,
    pub download_url: String,
    pub size_bytes: i64,
}

pub async fn create_download(pool: &SqlitePool, input: &NewDownload) -> anyhow::Result<Download> {
    create_download_with_quality(pool, input, None, None).await
}

pub async fn create_download_with_quality(
    pool: &SqlitePool,
    input: &NewDownload,
    quality_label: Option<&str>,
    quality_score: Option<i32>,
) -> anyhow::Result<Download> {
    // Insert with a unique placeholder tag, then finalize tag as `mediarr-{id}`
    let placeholder_tag = format!(
        "mediarr-tmp-{}",
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    );
    let inserted = sqlx::query_as::<_, Download>(
        "INSERT INTO downloads (media_type, movie_id, tv_show_id, season_number, episode_number, request_id,
                                title, indexer_name, info_hash, tag, download_url, size_bytes, quality_label, quality_score)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         RETURNING id, media_type, movie_id, tv_show_id, season_number, episode_number, request_id,
                   title, indexer_name, info_hash, tag, download_url, size_bytes, qbittorrent_state,
                   progress, download_speed, eta_seconds, content_path, quality_label, quality_score,
                   status, error_message, stalled_since, created_at, updated_at",
    )
    .bind(&input.media_type)
    .bind(input.movie_id)
    .bind(input.tv_show_id)
    .bind(input.season_number)
    .bind(input.episode_number)
    .bind(input.request_id)
    .bind(&input.title)
    .bind(&input.indexer_name)
    .bind(&input.info_hash)
    .bind(&placeholder_tag)
    .bind(&input.download_url)
    .bind(input.size_bytes)
    .bind(quality_label)
    .bind(quality_score)
    .fetch_one(pool)
    .await?;

    let final_tag = format!("mediarr-{}", inserted.id);
    let updated = sqlx::query_as::<_, Download>(
        "UPDATE downloads SET tag = ? WHERE id = ?
         RETURNING id, media_type, movie_id, tv_show_id, season_number, episode_number, request_id,
                   title, indexer_name, info_hash, tag, download_url, size_bytes, qbittorrent_state,
                   progress, download_speed, eta_seconds, content_path, quality_label, quality_score,
                   status, error_message, stalled_since, created_at, updated_at",
    )
    .bind(&final_tag)
    .bind(inserted.id)
    .fetch_one(pool)
    .await?;

    Ok(updated)
}

pub async fn find_by_id(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<Download>> {
    let dl = sqlx::query_as::<_, Download>(
        "SELECT id, media_type, movie_id, tv_show_id, season_number, episode_number, request_id,
                title, indexer_name, info_hash, tag, download_url, size_bytes, qbittorrent_state,
                progress, download_speed, eta_seconds, content_path, quality_label, quality_score,
                status, error_message, stalled_since, created_at, updated_at
         FROM downloads WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(dl)
}

pub async fn list_active(pool: &SqlitePool) -> anyhow::Result<Vec<Download>> {
    let rows = sqlx::query_as::<_, Download>(
        "SELECT id, media_type, movie_id, tv_show_id, season_number, episode_number, request_id,
                title, indexer_name, info_hash, tag, download_url, size_bytes, qbittorrent_state,
                progress, download_speed, eta_seconds, content_path, quality_label, quality_score,
                status, error_message, stalled_since, created_at, updated_at
         FROM downloads
         WHERE status IN ('queued', 'downloading', 'completed', 'importing')
         ORDER BY created_at DESC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn list_all(pool: &SqlitePool, limit: i64) -> anyhow::Result<Vec<Download>> {
    let rows = sqlx::query_as::<_, Download>(
        "SELECT id, media_type, movie_id, tv_show_id, season_number, episode_number, request_id,
                title, indexer_name, info_hash, tag, download_url, size_bytes, qbittorrent_state,
                progress, download_speed, eta_seconds, content_path, quality_label, quality_score,
                status, error_message, stalled_since, created_at, updated_at
         FROM downloads
         ORDER BY created_at DESC, id DESC
         LIMIT ?",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn list_all_with_tmdb(
    pool: &SqlitePool,
    limit: i64,
) -> anyhow::Result<Vec<DownloadView>> {
    let rows = sqlx::query_as::<_, DownloadView>(
        "SELECT d.id, d.media_type, d.movie_id, d.tv_show_id,
                COALESCE(m.tmdb_id, t.tmdb_id, r.tmdb_id) AS tmdb_id,
                d.season_number, d.episode_number, d.request_id,
                d.title, d.indexer_name, d.info_hash, d.tag, d.download_url, d.size_bytes,
                d.qbittorrent_state, d.progress, d.download_speed, d.eta_seconds,
                d.content_path, d.quality_label, d.quality_score, d.status, d.error_message,
                d.stalled_since, d.created_at, d.updated_at
         FROM downloads d
         LEFT JOIN movies m ON m.id = d.movie_id
         LEFT JOIN tv_shows t ON t.id = d.tv_show_id
         LEFT JOIN media_requests r ON r.id = d.request_id
         ORDER BY d.created_at DESC, d.id DESC
         LIMIT ?",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn update_progress(
    pool: &SqlitePool,
    download_id: i64,
    info_hash: Option<&str>,
    qbittorrent_state: &str,
    progress: f64,
    content_path: Option<&str>,
    status: &str,
) -> anyhow::Result<()> {
    update_progress_full(
        pool,
        download_id,
        info_hash,
        qbittorrent_state,
        progress,
        0,
        -1,
        content_path,
        status,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn update_progress_full(
    pool: &SqlitePool,
    download_id: i64,
    info_hash: Option<&str>,
    qbittorrent_state: &str,
    progress: f64,
    download_speed: i64,
    eta_seconds: i64,
    content_path: Option<&str>,
    status: &str,
) -> anyhow::Result<()> {
    update_progress_with_stall(
        pool,
        download_id,
        info_hash,
        qbittorrent_state,
        progress,
        download_speed,
        eta_seconds,
        content_path,
        status,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn update_progress_with_stall(
    pool: &SqlitePool,
    download_id: i64,
    info_hash: Option<&str>,
    qbittorrent_state: &str,
    progress: f64,
    download_speed: i64,
    eta_seconds: i64,
    content_path: Option<&str>,
    status: &str,
    stalled_since: Option<&str>,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE downloads
         SET info_hash = COALESCE(?, info_hash),
             qbittorrent_state = ?,
             progress = ?,
             download_speed = ?,
             eta_seconds = ?,
             content_path = COALESCE(?, content_path),
             status = ?,
             stalled_since = ?,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?",
    )
    .bind(info_hash)
    .bind(qbittorrent_state)
    .bind(progress)
    .bind(download_speed)
    .bind(eta_seconds)
    .bind(content_path)
    .bind(status)
    .bind(stalled_since)
    .bind(download_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_status(
    pool: &SqlitePool,
    download_id: i64,
    status: &str,
    error_message: Option<&str>,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE downloads
         SET status = ?,
             error_message = ?,
             stalled_since = CASE WHEN ? IN ('imported', 'failed', 'completed') THEN NULL ELSE stalled_since END,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?",
    )
    .bind(status)
    .bind(error_message)
    .bind(status)
    .bind(download_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_download(pool: &SqlitePool, download_id: i64) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM downloads WHERE id = ?")
        .bind(download_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn count_active_or_imported_for_movie(
    pool: &SqlitePool,
    movie_id: i64,
) -> anyhow::Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM downloads
         WHERE movie_id = ? AND status IN ('queued', 'downloading', 'completed', 'importing', 'imported')",
    )
    .bind(movie_id)
    .fetch_one(pool)
    .await?;
    Ok(count)
}

pub async fn list_active_for_tv_show(
    pool: &SqlitePool,
    tv_show_id: i64,
) -> anyhow::Result<Vec<Download>> {
    let rows = sqlx::query_as::<_, Download>(
        "SELECT id, media_type, movie_id, tv_show_id, season_number, episode_number, request_id,
                title, indexer_name, info_hash, tag, download_url, size_bytes, qbittorrent_state,
                progress, download_speed, eta_seconds, content_path, quality_label, quality_score,
                status, error_message, stalled_since, created_at, updated_at
         FROM downloads
         WHERE tv_show_id = ? AND status IN ('queued', 'downloading', 'completed', 'importing')
         ORDER BY created_at DESC",
    )
    .bind(tv_show_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn count_active_or_imported_for_tv_show(
    pool: &SqlitePool,
    tv_show_id: i64,
) -> anyhow::Result<i64> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM downloads
         WHERE tv_show_id = ? AND status IN ('queued', 'downloading', 'completed', 'importing', 'imported')",
    )
    .bind(tv_show_id)
    .fetch_one(pool)
    .await?;
    Ok(count)
}
