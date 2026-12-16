use std::time::Duration;

use anyhow::Context;
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::config::TmdbConfig;
use crate::integrations::HealthStatus;

#[derive(Debug, thiserror::Error)]
pub enum TmdbError {
    #[error("TMDB API key is not configured in config.toml ([metadata.tmdb].api_key)")]
    NotConfigured,
    #[error("Title not found on TMDB (HTTP 404)")]
    NotFound,
    #[error(
        "TMDB API authentication failed (HTTP {0}); check [metadata.tmdb].api_key in config.toml"
    )]
    Unauthorized(StatusCode),
    #[error("TMDB API returned HTTP {0}")]
    HttpStatus(StatusCode),
    #[error("TMDB request timed out")]
    Timeout,
    #[error("Could not connect to TMDB API")]
    Connect,
    #[error("TMDB request failed")]
    Request,
    #[error("Failed to parse TMDB API response")]
    Decode,
}

pub fn is_not_found_error(err: &anyhow::Error) -> bool {
    err.chain()
        .any(|cause| matches!(cause.downcast_ref::<TmdbError>(), Some(TmdbError::NotFound)))
}

fn map_reqwest_error(err: &reqwest::Error) -> TmdbError {
    if err.is_timeout() {
        TmdbError::Timeout
    } else if err.is_connect() {
        TmdbError::Connect
    } else {
        TmdbError::Request
    }
}

#[derive(Debug, Clone)]
pub struct TmdbClient {
    http: Client,
    config: TmdbConfig,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaKind {
    Movie,
    Tv,
}

impl MediaKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Tv => "tv",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MediaSummary {
    pub tmdb_id: i64,
    pub kind: MediaKind,
    pub title: String,
    pub overview: String,
    pub year: Option<i32>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub vote_average: f64,
    pub original_language: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ExternalIds {
    pub imdb_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Genre {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MovieDetails {
    pub id: i64,
    pub title: String,
    pub original_title: Option<String>,
    #[serde(default)]
    pub original_language: Option<String>,
    #[serde(default)]
    pub overview: String,
    pub release_date: Option<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub runtime: Option<i32>,
    #[serde(default)]
    pub vote_average: f64,
    pub tagline: Option<String>,
    pub status: Option<String>,
    #[serde(default)]
    pub genres: Vec<Genre>,
    pub external_ids: Option<ExternalIds>,
}

impl MovieDetails {
    pub fn year(&self) -> Option<i32> {
        parse_year(self.release_date.as_deref())
    }

    pub fn imdb_id(&self) -> Option<String> {
        self.external_ids
            .as_ref()
            .and_then(|e| e.imdb_id.clone())
            .filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TvSeasonSummary {
    pub season_number: i32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub overview: String,
    pub poster_path: Option<String>,
    pub air_date: Option<String>,
    #[serde(default)]
    pub episode_count: i32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TvDetails {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub original_name: Option<String>,
    #[serde(default)]
    pub original_language: Option<String>,
    #[serde(default)]
    pub overview: String,
    pub first_air_date: Option<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    #[serde(default)]
    pub vote_average: f64,
    pub tagline: Option<String>,
    pub status: Option<String>,
    #[serde(default)]
    pub number_of_seasons: i32,
    #[serde(default)]
    pub number_of_episodes: i32,
    #[serde(default)]
    pub genres: Vec<Genre>,
    #[serde(default)]
    pub seasons: Vec<TvSeasonSummary>,
    pub external_ids: Option<ExternalIds>,
}

impl TvDetails {
    pub fn year(&self) -> Option<i32> {
        parse_year(self.first_air_date.as_deref())
    }

    pub fn imdb_id(&self) -> Option<String> {
        self.external_ids
            .as_ref()
            .and_then(|e| e.imdb_id.clone())
            .filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TvEpisodeDetail {
    pub episode_number: i32,
    pub season_number: i32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub overview: String,
    pub air_date: Option<String>,
    pub still_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TvSeasonDetails {
    pub season_number: i32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub overview: String,
    pub poster_path: Option<String>,
    pub air_date: Option<String>,
    #[serde(default)]
    pub episodes: Vec<TvEpisodeDetail>,
}

#[derive(Debug, Deserialize)]
struct PagedResponse<T> {
    #[serde(default)]
    results: Vec<T>,
}

#[derive(Debug, Default, Deserialize)]
struct RawMultiItem {
    id: i64,
    media_type: Option<String>,
    title: Option<String>,
    name: Option<String>,
    #[serde(default)]
    overview: String,
    release_date: Option<String>,
    first_air_date: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    #[serde(default)]
    vote_average: f64,
    #[serde(default)]
    original_language: Option<String>,
}

impl TmdbClient {
    pub fn new(config: TmdbConfig) -> anyhow::Result<Self> {
        let http = Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent("mediarr/0.1")
            .build()
            .context("failed to build TMDB HTTP client")?;
        Ok(Self { http, config })
    }

    pub fn is_configured(&self) -> bool {
        !self.config.api_key.trim().is_empty()
    }

    pub fn poster_url(&self, path: Option<&str>, size: &str) -> Option<String> {
        let p = path?;
        if p.is_empty() {
            return None;
        }
        if p.starts_with("http://") || p.starts_with("https://") {
            return Some(p.to_string());
        }
        let base = self.config.image_base_url.trim_end_matches('/');
        Some(format!("{base}/{size}{p}"))
    }

    pub fn backdrop_url(&self, path: Option<&str>) -> Option<String> {
        self.poster_url(path, "w1280")
    }

    fn build_get(
        &self,
        endpoint: &str,
        extra_params: &[(&str, String)],
    ) -> anyhow::Result<reqwest::RequestBuilder> {
        if !self.is_configured() {
            return Err(TmdbError::NotConfigured.into());
        }
        let base = self.config.base_url.trim_end_matches('/');
        let url = format!("{base}{endpoint}");
        let mut req = self.http.get(url);

        let key = self.config.api_key.trim();
        let mut params: Vec<(&str, String)> = vec![("language", self.config.language.clone())];
        // TMDB v4 Read Access Tokens are JWTs (typically > 60 chars and contain '.'); v3 keys are 32-char hex.
        if key.contains('.') || key.len() > 60 {
            req = req.bearer_auth(key);
        } else {
            params.push(("api_key", key.to_string()));
        }
        params.extend_from_slice(extra_params);
        Ok(req.query(&params))
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        extra_params: &[(&str, String)],
    ) -> anyhow::Result<T> {
        let resp = self
            .build_get(endpoint, extra_params)?
            .send()
            .await
            .map_err(|err| {
                let mapped = map_reqwest_error(&err);
                tracing::warn!(
                    endpoint,
                    error = %err.without_url(),
                    "TMDB HTTP request failed"
                );
                anyhow::Error::new(mapped)
            })?;

        let status = resp.status();
        if status == StatusCode::NOT_FOUND {
            return Err(TmdbError::NotFound.into());
        }
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(TmdbError::Unauthorized(status).into());
        }
        if !status.is_success() {
            return Err(TmdbError::HttpStatus(status).into());
        }

        resp.json::<T>().await.map_err(|err| {
            tracing::warn!(
                endpoint,
                error = %err.without_url(),
                "TMDB JSON decode failed"
            );
            anyhow::Error::new(TmdbError::Decode)
        })
    }

    pub async fn trending_movies(&self) -> anyhow::Result<Vec<MediaSummary>> {
        let resp: PagedResponse<RawMultiItem> = self.get_json("/trending/movie/week", &[]).await?;
        Ok(resp
            .results
            .into_iter()
            .map(|item| map_item(item, Some(MediaKind::Movie)))
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default())
    }

    pub async fn trending_tv(&self) -> anyhow::Result<Vec<MediaSummary>> {
        let resp: PagedResponse<RawMultiItem> = self.get_json("/trending/tv/week", &[]).await?;
        Ok(resp
            .results
            .into_iter()
            .map(|item| map_item(item, Some(MediaKind::Tv)))
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default())
    }

    pub async fn popular_movies(&self) -> anyhow::Result<Vec<MediaSummary>> {
        let resp: PagedResponse<RawMultiItem> = self.get_json("/movie/popular", &[]).await?;
        Ok(resp
            .results
            .into_iter()
            .filter_map(|item| map_item(item, Some(MediaKind::Movie)))
            .collect())
    }

    pub async fn popular_tv(&self) -> anyhow::Result<Vec<MediaSummary>> {
        let resp: PagedResponse<RawMultiItem> = self.get_json("/tv/popular", &[]).await?;
        Ok(resp
            .results
            .into_iter()
            .filter_map(|item| map_item(item, Some(MediaKind::Tv)))
            .collect())
    }

    pub async fn search_multi(&self, query: &str) -> anyhow::Result<Vec<MediaSummary>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let resp: PagedResponse<RawMultiItem> = self
            .get_json(
                "/search/multi",
                &[
                    ("query", trimmed.to_string()),
                    ("include_adult", "false".to_string()),
                ],
            )
            .await?;

        Ok(resp
            .results
            .into_iter()
            .filter_map(|item| map_item(item, None))
            .collect())
    }

    pub async fn search_movies(
        &self,
        query: &str,
        year: Option<i32>,
    ) -> anyhow::Result<Vec<MediaSummary>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let mut params = vec![
            ("query", trimmed.to_string()),
            ("include_adult", "false".to_string()),
        ];
        if let Some(y) = year {
            params.push(("year", y.to_string()));
        }
        let resp: PagedResponse<RawMultiItem> = self.get_json("/search/movie", &params).await?;

        Ok(resp
            .results
            .into_iter()
            .filter_map(|item| map_item(item, Some(MediaKind::Movie)))
            .collect())
    }

    pub async fn search_tv(
        &self,
        query: &str,
        year: Option<i32>,
    ) -> anyhow::Result<Vec<MediaSummary>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let mut params = vec![
            ("query", trimmed.to_string()),
            ("include_adult", "false".to_string()),
        ];
        if let Some(y) = year {
            params.push(("first_air_date_year", y.to_string()));
        }
        let resp: PagedResponse<RawMultiItem> = self.get_json("/search/tv", &params).await?;

        Ok(resp
            .results
            .into_iter()
            .filter_map(|item| map_item(item, Some(MediaKind::Tv)))
            .collect())
    }

    pub async fn movie_details(&self, tmdb_id: i64) -> anyhow::Result<MovieDetails> {
        self.get_json(
            &format!("/movie/{tmdb_id}"),
            &[("append_to_response", "external_ids".to_string())],
        )
        .await
    }

    pub async fn tv_details(&self, tmdb_id: i64) -> anyhow::Result<TvDetails> {
        self.get_json(
            &format!("/tv/{tmdb_id}"),
            &[("append_to_response", "external_ids".to_string())],
        )
        .await
    }

    pub async fn season_details(
        &self,
        tmdb_id: i64,
        season_number: i32,
    ) -> anyhow::Result<TvSeasonDetails> {
        self.get_json(&format!("/tv/{tmdb_id}/season/{season_number}"), &[])
            .await
    }

    pub async fn health_check(&self) -> HealthStatus {
        if !self.is_configured() {
            return HealthStatus::unhealthy("API key not configured in config.toml");
        }
        match self.build_get("/configuration", &[]) {
            Ok(req) => match req.send().await {
                Ok(resp) if resp.status().is_success() => {
                    HealthStatus::healthy("Connected to TMDB API")
                }
                Ok(resp) => HealthStatus::unhealthy(format!("HTTP {}", resp.status())),
                Err(err) => {
                    let mapped = map_reqwest_error(&err);
                    tracing::warn!(error = %err.without_url(), "TMDB health check failed");
                    HealthStatus::unhealthy(mapped.to_string())
                }
            },
            Err(err) => HealthStatus::unhealthy(err.to_string()),
        }
    }
}

fn map_item(item: RawMultiItem, forced_kind: Option<MediaKind>) -> Option<MediaSummary> {
    let kind = match forced_kind {
        Some(k) => k,
        None => match item.media_type.as_deref() {
            Some("movie") => MediaKind::Movie,
            Some("tv") => MediaKind::Tv,
            _ => return None,
        },
    };

    let title = match kind {
        MediaKind::Movie => item.title.or(item.name)?,
        MediaKind::Tv => item.name.or(item.title)?,
    };
    let date_str = match kind {
        MediaKind::Movie => item.release_date.as_deref(),
        MediaKind::Tv => item.first_air_date.as_deref(),
    };

    Some(MediaSummary {
        tmdb_id: item.id,
        kind,
        title,
        overview: item.overview,
        year: parse_year(date_str),
        poster_path: item.poster_path,
        backdrop_path: item.backdrop_path,
        vote_average: item.vote_average,
        original_language: item.original_language,
    })
}

pub fn parse_year(date: Option<&str>) -> Option<i32> {
    let d = date?;
    d.get(0..4)?.parse::<i32>().ok()
}
