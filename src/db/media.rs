use std::collections::{BTreeSet, HashMap};

use sqlx::{FromRow, QueryBuilder, Sqlite, SqlitePool};

use crate::services::languages::MediaLanguageOverride;

#[derive(Debug, Clone, FromRow)]
pub struct Movie {
    pub id: i64,
    pub tmdb_id: i64,
    pub imdb_id: Option<String>,
    pub title: String,
    pub original_title: Option<String>,
    pub original_language: Option<String>,
    pub preferred_languages: Option<String>,
    pub prefer_dual_audio: Option<bool>,
    pub strict_languages: Option<bool>,
    pub quality_profile: Option<String>,
    pub quality_label: Option<String>,
    pub quality_score: Option<i32>,
    pub monitored: bool,
    pub overview: String,
    pub release_date: Option<String>,
    pub year: Option<i32>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub runtime_minutes: Option<i32>,
    pub status: String,
    pub file_path: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl Movie {
    pub fn language_override(&self) -> MediaLanguageOverride {
        MediaLanguageOverride::from_db_columns(
            self.preferred_languages.as_deref(),
            self.prefer_dual_audio,
            self.strict_languages,
        )
    }
}

#[derive(Debug, Clone)]
pub struct UpsertMovie {
    pub tmdb_id: i64,
    pub imdb_id: Option<String>,
    pub title: String,
    pub original_title: Option<String>,
    pub original_language: Option<String>,
    pub overview: String,
    pub release_date: Option<String>,
    pub year: Option<i32>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub runtime_minutes: Option<i32>,
}

#[derive(Debug, Clone, FromRow)]
pub struct TvShow {
    pub id: i64,
    pub tmdb_id: i64,
    pub imdb_id: Option<String>,
    pub title: String,
    pub original_name: Option<String>,
    pub original_language: Option<String>,
    pub preferred_languages: Option<String>,
    pub prefer_dual_audio: Option<bool>,
    pub strict_languages: Option<bool>,
    pub quality_profile: Option<String>,
    pub overview: String,
    pub first_air_date: Option<String>,
    pub year: Option<i32>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub show_status: Option<String>,
    pub monitored: bool,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

impl TvShow {
    pub fn language_override(&self) -> MediaLanguageOverride {
        MediaLanguageOverride::from_db_columns(
            self.preferred_languages.as_deref(),
            self.prefer_dual_audio,
            self.strict_languages,
        )
    }
}

#[derive(Debug, Clone)]
pub struct UpsertTvShow {
    pub tmdb_id: i64,
    pub imdb_id: Option<String>,
    pub title: String,
    pub original_name: Option<String>,
    pub original_language: Option<String>,
    pub overview: String,
    pub first_air_date: Option<String>,
    pub year: Option<i32>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub show_status: Option<String>,
}

#[derive(Debug, Clone, FromRow)]
pub struct Season {
    pub id: i64,
    pub tv_show_id: i64,
    pub season_number: i32,
    pub name: String,
    pub overview: String,
    pub poster_path: Option<String>,
    pub air_date: Option<String>,
    pub episode_count: i32,
    pub monitored: bool,
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct UpsertSeason {
    pub tv_show_id: i64,
    pub season_number: i32,
    pub name: String,
    pub overview: String,
    pub poster_path: Option<String>,
    pub air_date: Option<String>,
    pub episode_count: i32,
    pub monitored: bool,
}

#[derive(Debug, Clone, FromRow)]
pub struct Episode {
    pub id: i64,
    pub tv_show_id: i64,
    pub season_id: i64,
    pub season_number: i32,
    pub episode_number: i32,
    pub title: String,
    pub overview: String,
    pub air_date: Option<String>,
    pub still_path: Option<String>,
    pub monitored: bool,
    pub status: String,
    pub file_path: Option<String>,
    pub quality_label: Option<String>,
    pub quality_score: Option<i32>,
}

#[derive(Debug, Clone, FromRow)]
pub struct CalendarEpisodeItem {
    pub tv_show_id: i64,
    pub tmdb_id: i64,
    pub show_title: String,
    pub poster_path: Option<String>,
    pub season_number: i32,
    pub episode_number: i32,
    pub episode_title: String,
    pub air_date: String,
    pub status: String,
    pub monitored: bool,
}

#[derive(Debug, Clone)]
pub struct UpsertEpisode {
    pub tv_show_id: i64,
    pub season_id: i64,
    pub season_number: i32,
    pub episode_number: i32,
    pub title: String,
    pub overview: String,
    pub air_date: Option<String>,
    pub still_path: Option<String>,
    pub monitored: bool,
}

pub async fn upsert_movie(pool: &SqlitePool, input: &UpsertMovie) -> anyhow::Result<Movie> {
    let movie = sqlx::query_as::<_, Movie>(
        "INSERT INTO movies (tmdb_id, imdb_id, title, original_title, original_language, overview, release_date, year, poster_path, backdrop_path, runtime_minutes)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(tmdb_id) DO UPDATE SET
            imdb_id = COALESCE(excluded.imdb_id, movies.imdb_id),
            title = excluded.title,
            original_title = COALESCE(excluded.original_title, movies.original_title),
            original_language = COALESCE(excluded.original_language, movies.original_language),
            overview = excluded.overview,
            release_date = COALESCE(excluded.release_date, movies.release_date),
            year = COALESCE(excluded.year, movies.year),
            poster_path = COALESCE(excluded.poster_path, movies.poster_path),
            backdrop_path = COALESCE(excluded.backdrop_path, movies.backdrop_path),
            runtime_minutes = COALESCE(excluded.runtime_minutes, movies.runtime_minutes),
            updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         RETURNING id, tmdb_id, imdb_id, title, original_title, original_language,
                   preferred_languages, prefer_dual_audio, strict_languages,
                   quality_profile, quality_label, quality_score, monitored,
                   overview, release_date, year, poster_path, backdrop_path,
                   runtime_minutes, status, file_path, created_at, updated_at",
    )
    .bind(input.tmdb_id)
    .bind(&input.imdb_id)
    .bind(&input.title)
    .bind(&input.original_title)
    .bind(&input.original_language)
    .bind(&input.overview)
    .bind(&input.release_date)
    .bind(input.year)
    .bind(&input.poster_path)
    .bind(&input.backdrop_path)
    .bind(input.runtime_minutes)
    .fetch_one(pool)
    .await?;
    Ok(movie)
}

pub async fn find_movie_by_id(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<Movie>> {
    let movie = sqlx::query_as::<_, Movie>(
        "SELECT id, tmdb_id, imdb_id, title, original_title, original_language,
                preferred_languages, prefer_dual_audio, strict_languages,
                quality_profile, quality_label, quality_score, monitored,
                overview, release_date, year, poster_path, backdrop_path,
                runtime_minutes, status, file_path, created_at, updated_at
         FROM movies WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(movie)
}

pub async fn find_movie_by_tmdb(pool: &SqlitePool, tmdb_id: i64) -> anyhow::Result<Option<Movie>> {
    let movie = sqlx::query_as::<_, Movie>(
        "SELECT id, tmdb_id, imdb_id, title, original_title, original_language,
                preferred_languages, prefer_dual_audio, strict_languages,
                quality_profile, quality_label, quality_score, monitored,
                overview, release_date, year, poster_path, backdrop_path,
                runtime_minutes, status, file_path, created_at, updated_at
         FROM movies WHERE tmdb_id = ?",
    )
    .bind(tmdb_id)
    .fetch_optional(pool)
    .await?;
    Ok(movie)
}

pub async fn list_movies(
    pool: &SqlitePool,
    status_filter: Option<&str>,
) -> anyhow::Result<Vec<Movie>> {
    let movies = if let Some(status) = status_filter {
        sqlx::query_as::<_, Movie>(
            "SELECT id, tmdb_id, imdb_id, title, original_title, original_language,
                    preferred_languages, prefer_dual_audio, strict_languages,
                    quality_profile, quality_label, quality_score, monitored,
                    overview, release_date, year, poster_path, backdrop_path,
                    runtime_minutes, status, file_path, created_at, updated_at
             FROM movies WHERE status = ? ORDER BY updated_at DESC",
        )
        .bind(status)
        .fetch_all(pool)
        .await?
    } else {
        sqlx::query_as::<_, Movie>(
            "SELECT id, tmdb_id, imdb_id, title, original_title, original_language,
                    preferred_languages, prefer_dual_audio, strict_languages,
                    quality_profile, quality_label, quality_score, monitored,
                    overview, release_date, year, poster_path, backdrop_path,
                    runtime_minutes, status, file_path, created_at, updated_at
             FROM movies ORDER BY updated_at DESC",
        )
        .fetch_all(pool)
        .await?
    };
    Ok(movies)
}

pub async fn list_monitored_movies(pool: &SqlitePool) -> anyhow::Result<Vec<Movie>> {
    let movies = sqlx::query_as::<_, Movie>(
        "SELECT id, tmdb_id, imdb_id, title, original_title, original_language,
                preferred_languages, prefer_dual_audio, strict_languages,
                quality_profile, quality_label, quality_score, monitored,
                overview, release_date, year, poster_path, backdrop_path,
                runtime_minutes, status, file_path, created_at, updated_at
         FROM movies
         WHERE monitored = 1
         ORDER BY release_date ASC, updated_at DESC",
    )
    .fetch_all(pool)
    .await?;
    Ok(movies)
}

pub async fn set_movie_monitored(
    pool: &SqlitePool,
    movie_id: i64,
    monitored: bool,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE movies
         SET monitored = ?,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?",
    )
    .bind(monitored)
    .bind(movie_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_movie_quality_profile(
    pool: &SqlitePool,
    movie_id: i64,
    profile: Option<&str>,
) -> anyhow::Result<()> {
    let cleaned = profile.map(str::trim).filter(|s| !s.is_empty());
    sqlx::query(
        "UPDATE movies
         SET quality_profile = ?,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?",
    )
    .bind(cleaned)
    .bind(movie_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_movie_quality(
    pool: &SqlitePool,
    movie_id: i64,
    quality_label: Option<&str>,
    quality_score: Option<i32>,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE movies
         SET quality_label = COALESCE(?, quality_label),
             quality_score = COALESCE(?, quality_score),
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?",
    )
    .bind(quality_label)
    .bind(quality_score)
    .bind(movie_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_movie_language_override(
    pool: &SqlitePool,
    movie_id: i64,
    override_cfg: &MediaLanguageOverride,
) -> anyhow::Result<()> {
    let preferred_json = override_cfg
        .preferred
        .as_ref()
        .filter(|list| !list.is_empty())
        .map(serde_json::to_string)
        .transpose()?;
    sqlx::query(
        "UPDATE movies
         SET preferred_languages = ?,
             prefer_dual_audio = ?,
             strict_languages = ?,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?",
    )
    .bind(preferred_json)
    .bind(override_cfg.prefer_dual_audio)
    .bind(override_cfg.strict)
    .bind(movie_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_movie_status(
    pool: &SqlitePool,
    movie_id: i64,
    status: &str,
    file_path: Option<&str>,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE movies
         SET status = ?,
             file_path = COALESCE(?, file_path),
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?",
    )
    .bind(status)
    .bind(file_path)
    .bind(movie_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_movie(pool: &SqlitePool, movie_id: i64) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM movies WHERE id = ?")
        .bind(movie_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn delete_tv_show(pool: &SqlitePool, tv_show_id: i64) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM episodes WHERE tv_show_id = ?")
        .bind(tv_show_id)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM seasons WHERE tv_show_id = ?")
        .bind(tv_show_id)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM tv_shows WHERE id = ?")
        .bind(tv_show_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn upsert_tv_show(pool: &SqlitePool, input: &UpsertTvShow) -> anyhow::Result<TvShow> {
    let show = sqlx::query_as::<_, TvShow>(
        "INSERT INTO tv_shows (tmdb_id, imdb_id, title, original_name, original_language, overview, first_air_date, year, poster_path, backdrop_path, show_status)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(tmdb_id) DO UPDATE SET
            imdb_id = COALESCE(excluded.imdb_id, tv_shows.imdb_id),
            title = excluded.title,
            original_name = COALESCE(excluded.original_name, tv_shows.original_name),
            original_language = COALESCE(excluded.original_language, tv_shows.original_language),
            overview = excluded.overview,
            first_air_date = COALESCE(excluded.first_air_date, tv_shows.first_air_date),
            year = COALESCE(excluded.year, tv_shows.year),
            poster_path = COALESCE(excluded.poster_path, tv_shows.poster_path),
            backdrop_path = COALESCE(excluded.backdrop_path, tv_shows.backdrop_path),
            show_status = COALESCE(excluded.show_status, tv_shows.show_status),
            updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         RETURNING id, tmdb_id, imdb_id, title, original_name, original_language,
                   preferred_languages, prefer_dual_audio, strict_languages,
                   quality_profile, overview, first_air_date, year, poster_path, backdrop_path,
                   show_status, monitored, status, created_at, updated_at",
    )
    .bind(input.tmdb_id)
    .bind(&input.imdb_id)
    .bind(&input.title)
    .bind(&input.original_name)
    .bind(&input.original_language)
    .bind(&input.overview)
    .bind(&input.first_air_date)
    .bind(input.year)
    .bind(&input.poster_path)
    .bind(&input.backdrop_path)
    .bind(&input.show_status)
    .fetch_one(pool)
    .await?;
    Ok(show)
}

pub async fn find_tv_show_by_id(pool: &SqlitePool, id: i64) -> anyhow::Result<Option<TvShow>> {
    let show = sqlx::query_as::<_, TvShow>(
        "SELECT id, tmdb_id, imdb_id, title, original_name, original_language,
                preferred_languages, prefer_dual_audio, strict_languages,
                quality_profile, overview, first_air_date, year, poster_path, backdrop_path,
                show_status, monitored, status, created_at, updated_at
         FROM tv_shows WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(show)
}

pub async fn find_tv_show_by_tmdb(
    pool: &SqlitePool,
    tmdb_id: i64,
) -> anyhow::Result<Option<TvShow>> {
    let show = sqlx::query_as::<_, TvShow>(
        "SELECT id, tmdb_id, imdb_id, title, original_name, original_language,
                preferred_languages, prefer_dual_audio, strict_languages,
                quality_profile, overview, first_air_date, year, poster_path, backdrop_path,
                show_status, monitored, status, created_at, updated_at
         FROM tv_shows WHERE tmdb_id = ?",
    )
    .bind(tmdb_id)
    .fetch_optional(pool)
    .await?;
    Ok(show)
}

pub async fn list_tv_shows(
    pool: &SqlitePool,
    status_filter: Option<&str>,
) -> anyhow::Result<Vec<TvShow>> {
    let shows = if let Some(status) = status_filter {
        sqlx::query_as::<_, TvShow>(
            "SELECT id, tmdb_id, imdb_id, title, original_name, original_language,
                    preferred_languages, prefer_dual_audio, strict_languages,
                    quality_profile, overview, first_air_date, year, poster_path, backdrop_path,
                    show_status, monitored, status, created_at, updated_at
             FROM tv_shows WHERE status = ? ORDER BY updated_at DESC",
        )
        .bind(status)
        .fetch_all(pool)
        .await?
    } else {
        sqlx::query_as::<_, TvShow>(
            "SELECT id, tmdb_id, imdb_id, title, original_name, original_language,
                    preferred_languages, prefer_dual_audio, strict_languages,
                    quality_profile, overview, first_air_date, year, poster_path, backdrop_path,
                    show_status, monitored, status, created_at, updated_at
             FROM tv_shows ORDER BY updated_at DESC",
        )
        .fetch_all(pool)
        .await?
    };
    Ok(shows)
}

pub async fn update_tv_show_quality_profile(
    pool: &SqlitePool,
    tv_show_id: i64,
    profile: Option<&str>,
) -> anyhow::Result<()> {
    let cleaned = profile.map(str::trim).filter(|s| !s.is_empty());
    sqlx::query(
        "UPDATE tv_shows
         SET quality_profile = ?,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?",
    )
    .bind(cleaned)
    .bind(tv_show_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_tv_show_language_override(
    pool: &SqlitePool,
    tv_show_id: i64,
    override_cfg: &MediaLanguageOverride,
) -> anyhow::Result<()> {
    let preferred_json = override_cfg
        .preferred
        .as_ref()
        .filter(|list| !list.is_empty())
        .map(serde_json::to_string)
        .transpose()?;
    sqlx::query(
        "UPDATE tv_shows
         SET preferred_languages = ?,
             prefer_dual_audio = ?,
             strict_languages = ?,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?",
    )
    .bind(preferred_json)
    .bind(override_cfg.prefer_dual_audio)
    .bind(override_cfg.strict)
    .bind(tv_show_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn upsert_season(pool: &SqlitePool, input: &UpsertSeason) -> anyhow::Result<Season> {
    let initial_status = if input.monitored {
        "wanted"
    } else {
        "unmonitored"
    };
    let season = sqlx::query_as::<_, Season>(
        "INSERT INTO seasons (tv_show_id, season_number, name, overview, poster_path, air_date, episode_count, monitored, status)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(tv_show_id, season_number) DO UPDATE SET
            name = excluded.name,
            overview = excluded.overview,
            poster_path = COALESCE(excluded.poster_path, seasons.poster_path),
            air_date = COALESCE(excluded.air_date, seasons.air_date),
            episode_count = excluded.episode_count,
            monitored = MAX(seasons.monitored, excluded.monitored),
            status = CASE
                WHEN seasons.status = 'unmonitored' AND excluded.monitored = 1 THEN 'wanted'
                ELSE seasons.status
            END
         RETURNING id, tv_show_id, season_number, name, overview, poster_path, air_date, episode_count, monitored, status",
    )
    .bind(input.tv_show_id)
    .bind(input.season_number)
    .bind(&input.name)
    .bind(&input.overview)
    .bind(&input.poster_path)
    .bind(&input.air_date)
    .bind(input.episode_count)
    .bind(input.monitored)
    .bind(initial_status)
    .fetch_one(pool)
    .await?;
    Ok(season)
}

pub async fn list_seasons(pool: &SqlitePool, tv_show_id: i64) -> anyhow::Result<Vec<Season>> {
    let seasons = sqlx::query_as::<_, Season>(
        "SELECT id, tv_show_id, season_number, name, overview, poster_path, air_date, episode_count, monitored, status
         FROM seasons
         WHERE tv_show_id = ?
         ORDER BY season_number ASC",
    )
    .bind(tv_show_id)
    .fetch_all(pool)
    .await?;
    Ok(seasons)
}

pub async fn upsert_episode(pool: &SqlitePool, input: &UpsertEpisode) -> anyhow::Result<Episode> {
    let initial_status = if input.monitored {
        "wanted"
    } else {
        "unmonitored"
    };
    let ep = sqlx::query_as::<_, Episode>(
        "INSERT INTO episodes (tv_show_id, season_id, season_number, episode_number, title, overview, air_date, still_path, monitored, status)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(tv_show_id, season_number, episode_number) DO UPDATE SET
            title = excluded.title,
            overview = excluded.overview,
            air_date = COALESCE(excluded.air_date, episodes.air_date),
            still_path = COALESCE(excluded.still_path, episodes.still_path),
            monitored = MAX(episodes.monitored, excluded.monitored),
            status = CASE
                WHEN episodes.status = 'unmonitored' AND excluded.monitored = 1 THEN 'wanted'
                ELSE episodes.status
            END
         RETURNING id, tv_show_id, season_id, season_number, episode_number, title, overview, air_date, still_path, monitored, status, file_path, quality_label, quality_score",
    )
    .bind(input.tv_show_id)
    .bind(input.season_id)
    .bind(input.season_number)
    .bind(input.episode_number)
    .bind(&input.title)
    .bind(&input.overview)
    .bind(&input.air_date)
    .bind(&input.still_path)
    .bind(input.monitored)
    .bind(initial_status)
    .fetch_one(pool)
    .await?;
    Ok(ep)
}

pub async fn list_episodes(pool: &SqlitePool, tv_show_id: i64) -> anyhow::Result<Vec<Episode>> {
    let episodes = sqlx::query_as::<_, Episode>(
        "SELECT id, tv_show_id, season_id, season_number, episode_number, title, overview, air_date, still_path, monitored, status, file_path, quality_label, quality_score
         FROM episodes
         WHERE tv_show_id = ?
         ORDER BY season_number ASC, episode_number ASC",
    )
    .bind(tv_show_id)
    .fetch_all(pool)
    .await?;
    Ok(episodes)
}

pub async fn mark_episode_available(
    pool: &SqlitePool,
    tv_show_id: i64,
    season_number: i32,
    episode_number: i32,
    file_path: &str,
) -> anyhow::Result<bool> {
    mark_episode_available_with_quality(
        pool,
        tv_show_id,
        season_number,
        episode_number,
        file_path,
        None,
        None,
    )
    .await
}

pub async fn mark_episode_available_with_quality(
    pool: &SqlitePool,
    tv_show_id: i64,
    season_number: i32,
    episode_number: i32,
    file_path: &str,
    quality_label: Option<&str>,
    quality_score: Option<i32>,
) -> anyhow::Result<bool> {
    let result = sqlx::query(
        "UPDATE episodes
         SET status = 'available',
             file_path = ?,
             monitored = 1,
             quality_label = COALESCE(?, quality_label),
             quality_score = COALESCE(?, quality_score)
         WHERE tv_show_id = ? AND season_number = ? AND episode_number = ?",
    )
    .bind(file_path)
    .bind(quality_label)
    .bind(quality_score)
    .bind(tv_show_id)
    .bind(season_number)
    .bind(episode_number)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn list_calendar_episodes(
    pool: &SqlitePool,
    from_date: &str,
    to_date: &str,
) -> anyhow::Result<Vec<CalendarEpisodeItem>> {
    let rows = sqlx::query_as::<_, CalendarEpisodeItem>(
        "SELECT e.tv_show_id, t.tmdb_id, t.title AS show_title, t.poster_path,
                e.season_number, e.episode_number, e.title AS episode_title,
                e.air_date, e.status, e.monitored
         FROM episodes e
         INNER JOIN tv_shows t ON t.id = e.tv_show_id
         WHERE e.air_date IS NOT NULL
           AND e.air_date >= ?
           AND e.air_date <= ?
           AND (e.monitored = 1 OR t.monitored = 1 OR e.status IN ('available', 'downloading', 'wanted'))
         ORDER BY e.air_date ASC, t.title ASC, e.season_number ASC, e.episode_number ASC",
    )
    .bind(from_date)
    .bind(to_date)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn list_calendar_movies(
    pool: &SqlitePool,
    from_date: &str,
    to_date: &str,
) -> anyhow::Result<Vec<Movie>> {
    let rows = sqlx::query_as::<_, Movie>(
        "SELECT id, tmdb_id, imdb_id, title, original_title, original_language,
                preferred_languages, prefer_dual_audio, strict_languages,
                quality_profile, quality_label, quality_score, monitored,
                overview, release_date, year, poster_path, backdrop_path,
                runtime_minutes, status, file_path, created_at, updated_at
         FROM movies
         WHERE release_date IS NOT NULL
           AND release_date >= ?
           AND release_date <= ?
         ORDER BY release_date ASC, title ASC",
    )
    .bind(from_date)
    .bind(to_date)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn mark_season_episodes_downloading(
    pool: &SqlitePool,
    tv_show_id: i64,
    season_number: i32,
    episode_number: Option<i32>,
) -> anyhow::Result<()> {
    if let Some(ep_num) = episode_number {
        sqlx::query(
            "UPDATE episodes SET status = 'downloading'
             WHERE tv_show_id = ? AND season_number = ? AND episode_number = ? AND status != 'available'",
        )
        .bind(tv_show_id)
        .bind(season_number)
        .bind(ep_num)
        .execute(pool)
        .await?;
    } else {
        sqlx::query(
            "UPDATE episodes SET status = 'downloading'
             WHERE tv_show_id = ? AND season_number = ? AND status != 'available'",
        )
        .bind(tv_show_id)
        .bind(season_number)
        .execute(pool)
        .await?;
    }
    recompute_tv_show_statuses(pool, tv_show_id).await
}

pub async fn revert_season_episodes_downloading(
    pool: &SqlitePool,
    tv_show_id: i64,
    season_number: i32,
    episode_number: Option<i32>,
) -> anyhow::Result<()> {
    if let Some(ep_num) = episode_number {
        sqlx::query(
            "UPDATE episodes SET status = 'wanted'
             WHERE tv_show_id = ? AND season_number = ? AND episode_number = ? AND status = 'downloading'",
        )
        .bind(tv_show_id)
        .bind(season_number)
        .bind(ep_num)
        .execute(pool)
        .await?;
    } else {
        sqlx::query(
            "UPDATE episodes SET status = 'wanted'
             WHERE tv_show_id = ? AND season_number = ? AND status = 'downloading'",
        )
        .bind(tv_show_id)
        .bind(season_number)
        .execute(pool)
        .await?;
    }
    recompute_tv_show_statuses(pool, tv_show_id).await
}

/// Reconciles season and episode monitoring flags after a TV request is declined or canceled.
/// Unmonitors seasons and reverts `wanted`/`requested` episodes to `unmonitored` when no active
/// request, active download, or already-available file covers them.
pub async fn sync_tv_monitoring(
    pool: &SqlitePool,
    tv_show_id: i64,
    monitored_seasons: &BTreeSet<i32>,
    monitored_episodes: &BTreeSet<(i32, i32)>,
) -> anyhow::Result<()> {
    let seasons = list_seasons(pool, tv_show_id).await?;
    for season in &seasons {
        let keep_season = monitored_seasons.contains(&season.season_number);
        if season.monitored != keep_season {
            sqlx::query("UPDATE seasons SET monitored = ? WHERE id = ?")
                .bind(keep_season)
                .bind(season.id)
                .execute(pool)
                .await?;
        }
    }

    let episodes = list_episodes(pool, tv_show_id).await?;
    for ep in &episodes {
        let keep_ep = monitored_seasons.contains(&ep.season_number)
            || monitored_episodes.contains(&(ep.season_number, ep.episode_number))
            || ep.status == "available"
            || ep.status == "downloading"
            || ep.file_path.is_some();
        if !keep_ep && (ep.monitored || ep.status == "wanted" || ep.status == "requested") {
            sqlx::query("UPDATE episodes SET monitored = 0, status = 'unmonitored' WHERE id = ?")
                .bind(ep.id)
                .execute(pool)
                .await?;
        }
    }

    recompute_tv_show_statuses(pool, tv_show_id).await
}

pub async fn set_tv_show_monitored(
    pool: &SqlitePool,
    tv_show_id: i64,
    monitored: bool,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE tv_shows
         SET monitored = ?, updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?",
    )
    .bind(monitored)
    .bind(tv_show_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn set_season_monitored(
    pool: &SqlitePool,
    tv_show_id: i64,
    season_number: i32,
    monitored: bool,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE seasons
         SET monitored = ?
         WHERE tv_show_id = ? AND season_number = ?",
    )
    .bind(monitored)
    .bind(tv_show_id)
    .bind(season_number)
    .execute(pool)
    .await?;

    if monitored {
        sqlx::query(
            "UPDATE episodes
             SET monitored = 1,
                 status = CASE WHEN status = 'unmonitored' THEN 'wanted' ELSE status END
             WHERE tv_show_id = ? AND season_number = ?",
        )
        .bind(tv_show_id)
        .bind(season_number)
        .execute(pool)
        .await?;
    } else {
        sqlx::query(
            "UPDATE episodes
             SET monitored = 0, status = 'unmonitored'
             WHERE tv_show_id = ? AND season_number = ?
               AND status NOT IN ('available', 'downloading')
               AND file_path IS NULL",
        )
        .bind(tv_show_id)
        .bind(season_number)
        .execute(pool)
        .await?;
    }

    recompute_tv_show_statuses(pool, tv_show_id).await
}

pub async fn set_episode_monitored(
    pool: &SqlitePool,
    tv_show_id: i64,
    season_number: i32,
    episode_number: i32,
    monitored: bool,
) -> anyhow::Result<()> {
    if monitored {
        sqlx::query(
            "UPDATE episodes
             SET monitored = 1,
                 status = CASE WHEN status = 'unmonitored' THEN 'wanted' ELSE status END
             WHERE tv_show_id = ? AND season_number = ? AND episode_number = ?",
        )
        .bind(tv_show_id)
        .bind(season_number)
        .bind(episode_number)
        .execute(pool)
        .await?;
    } else {
        sqlx::query(
            "UPDATE episodes
             SET monitored = 0, status = 'unmonitored'
             WHERE tv_show_id = ? AND season_number = ? AND episode_number = ?
               AND status NOT IN ('available', 'downloading')
               AND file_path IS NULL",
        )
        .bind(tv_show_id)
        .bind(season_number)
        .bind(episode_number)
        .execute(pool)
        .await?;
    }

    recompute_tv_show_statuses(pool, tv_show_id).await
}

/// Applies explicit season & episode monitoring sets for a TV show while preserving
/// already-available and currently-downloading episodes.
pub async fn apply_tv_monitoring(
    pool: &SqlitePool,
    tv_show_id: i64,
    show_monitored: bool,
    monitored_seasons: &BTreeSet<i32>,
    monitored_episodes: &BTreeSet<(i32, i32)>,
) -> anyhow::Result<()> {
    set_tv_show_monitored(pool, tv_show_id, show_monitored).await?;

    let seasons = list_seasons(pool, tv_show_id).await?;
    for season in &seasons {
        let should_monitor = monitored_seasons.contains(&season.season_number);
        if season.monitored != should_monitor {
            sqlx::query("UPDATE seasons SET monitored = ? WHERE id = ?")
                .bind(should_monitor)
                .bind(season.id)
                .execute(pool)
                .await?;
        }
    }

    let episodes = list_episodes(pool, tv_show_id).await?;
    for ep in &episodes {
        if ep.status == "available" || ep.status == "downloading" || ep.file_path.is_some() {
            continue;
        }
        let should_monitor = monitored_seasons.contains(&ep.season_number)
            || monitored_episodes.contains(&(ep.season_number, ep.episode_number));
        if should_monitor {
            if !ep.monitored || ep.status == "unmonitored" {
                sqlx::query("UPDATE episodes SET monitored = 1, status = 'wanted' WHERE id = ?")
                    .bind(ep.id)
                    .execute(pool)
                    .await?;
            }
        } else if ep.monitored || ep.status == "wanted" {
            sqlx::query("UPDATE episodes SET monitored = 0, status = 'unmonitored' WHERE id = ?")
                .bind(ep.id)
                .execute(pool)
                .await?;
        }
    }

    recompute_tv_show_statuses(pool, tv_show_id).await
}

/// Reverts any episodes still stuck in `downloading` for a completed TV download (for example,
/// when a season pack omits a bonus/late episode) unless another active download covers them.
pub async fn reconcile_downloading_episodes_after_import(
    pool: &SqlitePool,
    tv_show_id: i64,
    season_number: i32,
    episode_number: Option<i32>,
    covered_by_other_downloads: &BTreeSet<(i32, i32)>,
    other_season_pack_active: bool,
) -> anyhow::Result<()> {
    if other_season_pack_active {
        return Ok(());
    }

    let episodes = list_episodes(pool, tv_show_id).await?;
    for ep in episodes {
        if ep.season_number != season_number || ep.status != "downloading" {
            continue;
        }
        if let Some(target_ep) = episode_number
            && ep.episode_number != target_ep
        {
            continue;
        }
        if covered_by_other_downloads.contains(&(ep.season_number, ep.episode_number)) {
            continue;
        }
        let fallback_status = if ep.monitored {
            "wanted"
        } else {
            "unmonitored"
        };
        sqlx::query("UPDATE episodes SET status = ? WHERE id = ? AND status = 'downloading'")
            .bind(fallback_status)
            .bind(ep.id)
            .execute(pool)
            .await?;
    }

    Ok(())
}

/// Recomputes each season's status and the parent TV show's aggregate status from episode rows.
pub async fn recompute_tv_show_statuses(pool: &SqlitePool, tv_show_id: i64) -> anyhow::Result<()> {
    let seasons = list_seasons(pool, tv_show_id).await?;
    let episodes = list_episodes(pool, tv_show_id).await?;

    let mut total_monitored_seasons = 0;
    let mut available_monitored_seasons = 0;
    let mut any_available = false;
    let mut any_downloading = false;

    for season in &seasons {
        let season_eps: Vec<&Episode> = episodes
            .iter()
            .filter(|e| e.season_number == season.season_number)
            .collect();
        let monitored_eps: Vec<&Episode> = season_eps
            .iter()
            .copied()
            .filter(|e| e.monitored || e.status == "available" || e.status == "downloading")
            .collect();

        let new_season_status = if !season.monitored && monitored_eps.is_empty() {
            "unmonitored"
        } else if !season_eps.is_empty() && season_eps.iter().all(|e| e.status == "available") {
            "available"
        } else if season_eps.iter().any(|e| e.status == "available") {
            "partial"
        } else if season_eps.iter().any(|e| e.status == "downloading") {
            "downloading"
        } else {
            "wanted"
        };

        if season.monitored || !monitored_eps.is_empty() {
            total_monitored_seasons += 1;
            let all_wanted_available = !monitored_eps.is_empty()
                && monitored_eps.iter().all(|e| e.status == "available")
                && new_season_status == "available";
            if all_wanted_available {
                available_monitored_seasons += 1;
            }
        }
        if new_season_status == "available" || new_season_status == "partial" {
            any_available = true;
        }
        if new_season_status == "downloading" {
            any_downloading = true;
        }

        sqlx::query("UPDATE seasons SET status = ? WHERE id = ?")
            .bind(new_season_status)
            .bind(season.id)
            .execute(pool)
            .await?;
    }

    let show_status =
        if total_monitored_seasons > 0 && available_monitored_seasons == total_monitored_seasons {
            "available"
        } else if any_available {
            "partial"
        } else if any_downloading {
            "downloading"
        } else {
            "requested"
        };

    sqlx::query(
        "UPDATE tv_shows
         SET status = ?, updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?",
    )
    .bind(show_status)
    .bind(tv_show_id)
    .execute(pool)
    .await?;

    Ok(())
}

/// Bulk lookup of local movie statuses keyed by `tmdb_id` (for Discover card badges).
pub async fn movie_statuses_by_tmdb(
    pool: &SqlitePool,
    tmdb_ids: &[i64],
) -> anyhow::Result<HashMap<i64, String>> {
    if tmdb_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut qb: QueryBuilder<Sqlite> =
        QueryBuilder::new("SELECT tmdb_id, status FROM movies WHERE tmdb_id IN (");
    let mut separated = qb.separated(", ");
    for id in tmdb_ids {
        separated.push_bind(*id);
    }
    separated.push_unseparated(")");

    let rows: Vec<(i64, String)> = qb.build_query_as().fetch_all(pool).await?;
    Ok(rows.into_iter().collect())
}

/// Bulk lookup of local TV show statuses keyed by `tmdb_id` (for Discover card badges).
pub async fn tv_statuses_by_tmdb(
    pool: &SqlitePool,
    tmdb_ids: &[i64],
) -> anyhow::Result<HashMap<i64, String>> {
    if tmdb_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut qb: QueryBuilder<Sqlite> =
        QueryBuilder::new("SELECT tmdb_id, status FROM tv_shows WHERE tmdb_id IN (");
    let mut separated = qb.separated(", ");
    for id in tmdb_ids {
        separated.push_bind(*id);
    }
    separated.push_unseparated(")");

    let rows: Vec<(i64, String)> = qb.build_query_as().fetch_all(pool).await?;
    Ok(rows.into_iter().collect())
}
