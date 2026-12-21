use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context, bail};
use regex::Regex;
use sqlx::SqlitePool;
use tracing::{debug, info, warn};

use crate::config::{ImportMode, MediaConfig};
use crate::db::downloads::{self, Download};
use crate::db::media::{UpsertEpisode, UpsertMovie, UpsertSeason, UpsertTvShow};
use crate::db::{media, requests};
use crate::integrations::tmdb::{MediaSummary, TmdbClient};
use crate::services::scorer;

const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "avi", "m4v", "mov", "ts", "m2ts", "webm", "iso",
];
const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "ass", "ssa", "vtt", "sub"];
const MIN_VIDEO_BYTES: u64 = 10 * 1024 * 1024; // 10 MiB in production (overridable in helpers)

static RE_SE_EP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[\s._\-\[\(])S(\d{1,2})E(\d{1,3})(?:$|[\s._\-\]\)])").unwrap()
});
static RE_ALT_SE_EP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[\s._\-\[\(])(\d{1,2})x(\d{1,3})(?:$|[\s._\-\]\)])").unwrap()
});
static RE_TMDB_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)[\[\{]\s*tmdb(?:id)?\s*[-=:]\s*(\d+)\s*[\]\}]").unwrap());
static RE_BRACKET_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\[\{][^\]\}]*[\]\}]").unwrap());
static RE_TRAILING_YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*\(((?:19|20)\d{2})\)\s*$").unwrap());
static RE_SEASON_DIR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:season[\s._\-]*|s)(\d{1,3})$").unwrap());
static RE_EP_ONLY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[\s._\-\[\(])(?:ep(?:isode)?|cap[ií]tulo)\.?\s*(\d{1,3})(?:$|[\s._\-\]\)])",
    )
    .unwrap()
});
static RE_ABS_EP_DASH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\s[-–—]\s*0*(\d{1,4})(?:v\d)?(?:\s|\[|\(|\.|_|$)").unwrap());
static RE_ABS_EP_BRACKET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)[\[\(]0*(\d{1,4})(?:v\d)?[\]\)]").unwrap());

#[derive(Debug, Clone, Default)]
pub struct ImportSummary {
    pub files_imported: usize,
    pub destination_paths: Vec<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct LibraryScanSummary {
    pub movies_matched: usize,
    pub episodes_matched: usize,
}

#[derive(Debug, Clone, Default)]
pub struct RemoveMediaSummary {
    pub title: String,
    pub files_deleted: usize,
    pub dirs_removed: usize,
}

/// Maps a remote qBittorrent path into a local filesystem path if path mapping is configured.
pub fn map_download_path(config: &MediaConfig, raw_path: &str) -> PathBuf {
    let path = PathBuf::from(raw_path);
    if let (Some(remote), Some(local)) = (
        config.remote_download_prefix.as_ref(),
        config.local_download_prefix.as_ref(),
    ) && let Ok(stripped) = path.strip_prefix(remote)
    {
        return local.join(stripped);
    }
    path
}

pub fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            _ => c,
        })
        .collect();
    cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches('.')
        .to_string()
}

pub fn parse_season_episode(filename: &str) -> Option<(i32, i32)> {
    if let Some(caps) = RE_SE_EP.captures(filename) {
        let s = caps[1].parse::<i32>().ok()?;
        let e = caps[2].parse::<i32>().ok()?;
        return Some((s, e));
    }
    if let Some(caps) = RE_ALT_SE_EP.captures(filename) {
        let s = caps[1].parse::<i32>().ok()?;
        let e = caps[2].parse::<i32>().ok()?;
        return Some((s, e));
    }
    None
}

fn is_likely_non_episode_number(n: i32) -> bool {
    matches!(n, 0 | 264 | 265 | 480 | 576 | 720 | 1080 | 2160) || (1900..=2099).contains(&n)
}

/// Extracts an anime-style absolute episode number (e.g. `Show - 045 [1080p].mkv`,
/// `[SubGroup] Show - 12v2.mkv`, `Show Episode 34.mkv`) when no `SxxExx` tag is present.
pub fn parse_absolute_episode_number(filename: &str) -> Option<i32> {
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);

    if let Some(caps) = RE_EP_ONLY.captures(stem)
        && let Ok(n) = caps[1].parse::<i32>()
        && !is_likely_non_episode_number(n)
    {
        return Some(n);
    }
    if let Some(caps) = RE_ABS_EP_DASH.captures(stem)
        && let Ok(n) = caps[1].parse::<i32>()
        && !is_likely_non_episode_number(n)
    {
        return Some(n);
    }
    for caps in RE_ABS_EP_BRACKET.captures_iter(stem) {
        if let Ok(n) = caps[1].parse::<i32>()
            && !is_likely_non_episode_number(n)
        {
            return Some(n);
        }
    }
    None
}

/// Maps a 1-based absolute episode number onto `(season_number, episode_number)` across
/// regular seasons (`season_number >= 1`) ordered in SQLite.
pub fn resolve_absolute_episode(episodes: &[media::Episode], abs_num: i32) -> Option<(i32, i32)> {
    if abs_num <= 0 {
        return None;
    }
    let mut regular: Vec<&media::Episode> =
        episodes.iter().filter(|e| e.season_number >= 1).collect();
    regular.sort_by_key(|e| (e.season_number, e.episode_number));
    regular
        .get((abs_num - 1) as usize)
        .map(|e| (e.season_number, e.episode_number))
}

#[derive(Debug, Clone)]
pub struct ManualImportCandidate {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub size_bytes: u64,
    pub guessed_season: Option<i32>,
    pub guessed_episode: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct ManualImportMapping {
    pub rel_path: String,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
}

pub fn list_download_video_candidates(
    config: &MediaConfig,
    download: &Download,
    episodes: &[media::Episode],
) -> anyhow::Result<Vec<ManualImportCandidate>> {
    let Some(raw_content_path) = download.content_path.as_deref() else {
        bail!(
            "Download {} has no content_path reported by qBittorrent",
            download.id
        );
    };
    let source_path = map_download_path(config, raw_content_path);
    if !source_path.exists() {
        bail!(
            "Download source path does not exist locally: {}",
            source_path.display()
        );
    }

    let videos = collect_video_files(&source_path, 0)?;
    let fallback_se = match (download.season_number, download.episode_number) {
        (Some(s), Some(e)) => Some((s, e)),
        _ => None,
    };

    let mut out = Vec::with_capacity(videos.len());
    for video in videos {
        let rel = if source_path.is_file() {
            video
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_string()
        } else {
            video
                .strip_prefix(&source_path)
                .unwrap_or(&video)
                .to_string_lossy()
                .to_string()
        };
        let fname = video
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let guessed = if download.media_type == "tv" {
            parse_season_episode(fname)
                .or_else(|| {
                    parse_absolute_episode_number(fname)
                        .and_then(|abs| resolve_absolute_episode(episodes, abs))
                })
                .or(fallback_se)
        } else {
            None
        };
        let size_bytes = fs::metadata(&video).map(|m| m.len()).unwrap_or(0);
        out.push(ManualImportCandidate {
            rel_path: rel,
            abs_path: video,
            size_bytes,
            guessed_season: guessed.map(|(s, _)| s),
            guessed_episode: guessed.map(|(_, e)| e),
        });
    }
    out.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(out)
}

fn resolve_confined_source_file(source_path: &Path, rel_path: &str) -> anyhow::Result<PathBuf> {
    let source_canon = fs::canonicalize(source_path)
        .with_context(|| format!("failed to canonicalize {}", source_path.display()))?;
    let candidate = if source_path.is_file() {
        source_path.to_path_buf()
    } else {
        source_path.join(rel_path)
    };
    let cand_canon = fs::canonicalize(&candidate)
        .with_context(|| format!("mapped file not found: {}", candidate.display()))?;
    if source_canon.is_file() {
        if cand_canon != source_canon {
            bail!("mapped file does not match download source file");
        }
    } else if !cand_canon.starts_with(&source_canon) {
        bail!("mapped file escapes download directory");
    }
    Ok(cand_canon)
}

fn remove_superseded_library_file(library_root: &Path, old_path: Option<&str>, new_dest: &Path) {
    let Some(old_str) = old_path else {
        return;
    };
    let old = PathBuf::from(old_str);
    if old == new_dest || !old.exists() {
        return;
    }
    if let (Ok(root_canon), Ok(old_canon)) =
        (fs::canonicalize(library_root), fs::canonicalize(&old))
        && old_canon.starts_with(&root_canon)
        && let Err(err) = fs::remove_file(&old_canon)
    {
        warn!(path = %old_canon.display(), error = %err, "Failed to remove superseded library file on upgrade");
    }
}

pub async fn import_download_manual(
    pool: &SqlitePool,
    config: &MediaConfig,
    download: &Download,
    mappings: &[ManualImportMapping],
) -> anyhow::Result<ImportSummary> {
    if mappings.is_empty() {
        bail!("Select at least one video file to import");
    }
    let Some(raw_content_path) = download.content_path.as_deref() else {
        bail!(
            "Download {} has no content_path reported by qBittorrent",
            download.id
        );
    };
    let source_path = map_download_path(config, raw_content_path);
    if !source_path.exists() {
        bail!(
            "Download source path does not exist locally: {}",
            source_path.display()
        );
    }

    downloads::update_status(pool, download.id, "importing", None).await?;
    let quality_label = download
        .quality_label
        .clone()
        .or_else(|| scorer::parse_quality_label(&download.title));

    let res: anyhow::Result<ImportSummary> = if download.media_type == "movie" {
        let movie_id = download
            .movie_id
            .context("movie download is missing movie_id")?;
        let movie = media::find_movie_by_id(pool, movie_id)
            .await?
            .context("movie record not found in database")?;
        let first = &mappings[0];
        let src = resolve_confined_source_file(&source_path, &first.rel_path)?;
        let folder_name = match movie.year {
            Some(y) => format!("{} ({y})", sanitize_filename(&movie.title)),
            None => sanitize_filename(&movie.title),
        };
        let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("mkv");
        let dest_dir = config.movie_directory.join(&folder_name);
        let dest_file = dest_dir.join(format!("{folder_name}.{ext}"));
        place_file(&src, &dest_file, config.import_mode)?;
        import_companion_subtitles(&src, &dest_dir, &folder_name, config.import_mode);
        remove_superseded_library_file(
            &config.movie_directory,
            movie.file_path.as_deref(),
            &dest_file,
        );

        let dest_str = dest_file.to_string_lossy().to_string();
        let file_quality = quality_label.or_else(|| {
            src.file_name()
                .and_then(|n| n.to_str())
                .and_then(scorer::parse_quality_label)
        });
        media::update_movie_status(pool, movie.id, "available", Some(&dest_str)).await?;
        media::update_movie_quality(
            pool,
            movie.id,
            file_quality.as_deref(),
            download.quality_score,
        )
        .await?;
        requests::sync_movie_requests_status(pool, movie.id, "available").await?;

        Ok(ImportSummary {
            files_imported: 1,
            destination_paths: vec![dest_file],
        })
    } else {
        let tv_show_id = download
            .tv_show_id
            .context("TV download is missing tv_show_id")?;
        let show = media::find_tv_show_by_id(pool, tv_show_id)
            .await?
            .context("TV show record not found in database")?;
        let episodes = media::list_episodes(pool, show.id).await?;
        let show_folder = match show.year {
            Some(y) => format!("{} ({y})", sanitize_filename(&show.title)),
            None => sanitize_filename(&show.title),
        };
        let clean_show_title = sanitize_filename(&show.title);
        let mut summary = ImportSummary::default();

        for m in mappings {
            let (Some(season_num), Some(ep_num)) = (m.season_number, m.episode_number) else {
                continue;
            };
            let src = resolve_confined_source_file(&source_path, &m.rel_path)?;
            let existing_ep = episodes
                .iter()
                .find(|e| e.season_number == season_num && e.episode_number == ep_num);
            let ep_title = existing_ep
                .map(|e| sanitize_filename(&e.title))
                .filter(|t| !t.is_empty());
            let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("mkv");
            let season_dir = config
                .tv_directory
                .join(&show_folder)
                .join(format!("Season {:02}", season_num));
            let stem = match ep_title {
                Some(t) => format!("{clean_show_title} - S{season_num:02}E{ep_num:02} - {t}"),
                None => format!("{clean_show_title} - S{season_num:02}E{ep_num:02}"),
            };
            let dest_file = season_dir.join(format!("{stem}.{ext}"));
            place_file(&src, &dest_file, config.import_mode)?;
            import_companion_subtitles(&src, &season_dir, &stem, config.import_mode);
            if let Some(ep_row) = existing_ep {
                remove_superseded_library_file(
                    &config.tv_directory,
                    ep_row.file_path.as_deref(),
                    &dest_file,
                );
            }
            let dest_str = dest_file.to_string_lossy().to_string();
            let file_quality = quality_label.clone().or_else(|| {
                src.file_name()
                    .and_then(|n| n.to_str())
                    .and_then(scorer::parse_quality_label)
            });
            media::mark_episode_available_with_quality(
                pool,
                show.id,
                season_num,
                ep_num,
                &dest_str,
                file_quality.as_deref(),
                download.quality_score,
            )
            .await?;
            summary.files_imported += 1;
            summary.destination_paths.push(dest_file);
        }

        if summary.files_imported == 0 {
            bail!("No valid season/episode mappings were provided");
        }
        media::recompute_tv_show_statuses(pool, show.id).await?;
        requests::sync_tv_requests_status(pool, show.id).await?;
        Ok(summary)
    };

    match res {
        Ok(summary) => {
            downloads::update_status(pool, download.id, "imported", None).await?;
            Ok(summary)
        }
        Err(err) => {
            let _ =
                downloads::update_status(pool, download.id, "failed", Some(&err.to_string())).await;
            Err(err)
        }
    }
}

pub async fn import_download(
    pool: &SqlitePool,
    config: &MediaConfig,
    download: &Download,
) -> anyhow::Result<ImportSummary> {
    import_download_with_min_bytes(pool, config, download, MIN_VIDEO_BYTES).await
}

pub async fn import_download_with_min_bytes(
    pool: &SqlitePool,
    config: &MediaConfig,
    download: &Download,
    min_video_bytes: u64,
) -> anyhow::Result<ImportSummary> {
    let Some(raw_content_path) = download.content_path.as_deref() else {
        bail!(
            "Download {} has no content_path reported by qBittorrent",
            download.id
        );
    };
    let source_path = map_download_path(config, raw_content_path);
    if !source_path.exists() {
        bail!(
            "Download source path does not exist locally: {}",
            source_path.display()
        );
    }

    downloads::update_status(pool, download.id, "importing", None).await?;

    let result = if download.media_type == "movie" {
        import_movie(pool, config, download, &source_path, min_video_bytes).await
    } else {
        import_tv(pool, config, download, &source_path, min_video_bytes).await
    };

    match result {
        Ok(summary) => {
            downloads::update_status(pool, download.id, "imported", None).await?;
            Ok(summary)
        }
        Err(err) => {
            let _ =
                downloads::update_status(pool, download.id, "failed", Some(&err.to_string())).await;
            Err(err)
        }
    }
}

async fn import_movie(
    pool: &SqlitePool,
    config: &MediaConfig,
    download: &Download,
    source_path: &Path,
    min_video_bytes: u64,
) -> anyhow::Result<ImportSummary> {
    let movie_id = download
        .movie_id
        .context("movie download is missing movie_id")?;
    let movie = media::find_movie_by_id(pool, movie_id)
        .await?
        .context("movie record not found in database")?;

    let videos = collect_video_files(source_path, min_video_bytes)?;
    // Choose the largest video file as the main feature
    let main_video = videos
        .into_iter()
        .max_by_key(|p| fs::metadata(p).map(|m| m.len()).unwrap_or(0))
        .context("no valid video file found in completed movie download")?;

    let folder_name = match movie.year {
        Some(y) => format!("{} ({y})", sanitize_filename(&movie.title)),
        None => sanitize_filename(&movie.title),
    };
    let ext = main_video
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mkv");
    let dest_dir = config.movie_directory.join(&folder_name);
    let dest_file = dest_dir.join(format!("{folder_name}.{ext}"));

    place_file(&main_video, &dest_file, config.import_mode)?;
    import_companion_subtitles(&main_video, &dest_dir, &folder_name, config.import_mode);
    remove_superseded_library_file(
        &config.movie_directory,
        movie.file_path.as_deref(),
        &dest_file,
    );

    let dest_str = dest_file.to_string_lossy().to_string();
    let quality_label = download
        .quality_label
        .clone()
        .or_else(|| scorer::parse_quality_label(&download.title))
        .or_else(|| {
            main_video
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(scorer::parse_quality_label)
        });
    media::update_movie_status(pool, movie.id, "available", Some(&dest_str)).await?;
    media::update_movie_quality(
        pool,
        movie.id,
        quality_label.as_deref(),
        download.quality_score,
    )
    .await?;
    requests::sync_movie_requests_status(pool, movie.id, "available").await?;

    info!(movie = %movie.title, dest = %dest_file.display(), "Imported movie");
    Ok(ImportSummary {
        files_imported: 1,
        destination_paths: vec![dest_file],
    })
}

async fn import_tv(
    pool: &SqlitePool,
    config: &MediaConfig,
    download: &Download,
    source_path: &Path,
    min_video_bytes: u64,
) -> anyhow::Result<ImportSummary> {
    let tv_show_id = download
        .tv_show_id
        .context("TV download is missing tv_show_id")?;
    let show = media::find_tv_show_by_id(pool, tv_show_id)
        .await?
        .context("TV show record not found in database")?;

    let videos = collect_video_files(source_path, min_video_bytes)?;
    if videos.is_empty() {
        bail!("no valid video files found in completed TV download");
    }

    let episodes = media::list_episodes(pool, show.id).await?;
    let show_folder = match show.year {
        Some(y) => format!("{} ({y})", sanitize_filename(&show.title)),
        None => sanitize_filename(&show.title),
    };
    let clean_show_title = sanitize_filename(&show.title);

    let mut summary = ImportSummary::default();

    for video in videos {
        let fname = video
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();

        let fallback_se = match (download.season_number, download.episode_number) {
            (Some(s), Some(e)) => Some((s, e)),
            _ => None,
        };
        let parsed = parse_season_episode(fname)
            .or_else(|| {
                parse_absolute_episode_number(fname)
                    .and_then(|abs| resolve_absolute_episode(&episodes, abs))
            })
            .or(fallback_se);

        let Some((season_num, ep_num)) = parsed else {
            warn!(file = %video.display(), "skipping TV video file without recognizable SxxExx or absolute episode pattern");
            continue;
        };

        let existing_ep = episodes
            .iter()
            .find(|e| e.season_number == season_num && e.episode_number == ep_num);
        let ep_title = existing_ep
            .map(|e| sanitize_filename(&e.title))
            .filter(|t| !t.is_empty());

        let ext = video.extension().and_then(|e| e.to_str()).unwrap_or("mkv");
        let season_dir = config
            .tv_directory
            .join(&show_folder)
            .join(format!("Season {:02}", season_num));

        let stem = match ep_title {
            Some(t) => format!("{clean_show_title} - S{season_num:02}E{ep_num:02} - {t}"),
            None => format!("{clean_show_title} - S{season_num:02}E{ep_num:02}"),
        };
        let dest_file = season_dir.join(format!("{stem}.{ext}"));

        place_file(&video, &dest_file, config.import_mode)?;
        import_companion_subtitles(&video, &season_dir, &stem, config.import_mode);
        if let Some(ep_row) = existing_ep {
            remove_superseded_library_file(
                &config.tv_directory,
                ep_row.file_path.as_deref(),
                &dest_file,
            );
        }

        let dest_str = dest_file.to_string_lossy().to_string();
        let quality_label = download
            .quality_label
            .clone()
            .or_else(|| scorer::parse_quality_label(&download.title))
            .or_else(|| scorer::parse_quality_label(fname));
        media::mark_episode_available_with_quality(
            pool,
            show.id,
            season_num,
            ep_num,
            &dest_str,
            quality_label.as_deref(),
            download.quality_score,
        )
        .await?;

        summary.files_imported += 1;
        summary.destination_paths.push(dest_file);
    }

    if summary.files_imported == 0 {
        bail!("No video files matched any episode pattern in TV download");
    }

    if let Some(season_num) = download.season_number {
        let other_active = downloads::list_active_for_tv_show(pool, show.id).await?;
        let mut other_season_pack_active = false;
        let mut covered_eps: BTreeSet<(i32, i32)> = BTreeSet::new();
        for other in other_active {
            if other.id == download.id || other.season_number != Some(season_num) {
                continue;
            }
            if let Some(ep_num) = other.episode_number {
                covered_eps.insert((season_num, ep_num));
            } else {
                other_season_pack_active = true;
            }
        }
        media::reconcile_downloading_episodes_after_import(
            pool,
            show.id,
            season_num,
            download.episode_number,
            &covered_eps,
            other_season_pack_active,
        )
        .await?;
    }

    media::recompute_tv_show_statuses(pool, show.id).await?;
    requests::sync_tv_requests_status(pool, show.id).await?;

    info!(show = %show.title, count = summary.files_imported, "Imported TV episode(s)");
    Ok(summary)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMediaName {
    pub title: String,
    pub year: Option<i32>,
    pub tmdb_id: Option<i64>,
}

/// Extracts a clean title, optional release year, and optional `[tmdbid-123]` / `{tmdb-123}` tag
/// from a library folder name or file stem.
pub fn parse_media_folder_name(raw: &str) -> ParsedMediaName {
    let tmdb_id = RE_TMDB_TAG
        .captures(raw)
        .and_then(|c| c[1].parse::<i64>().ok());

    let without_tags = RE_BRACKET_TAG.replace_all(raw, " ");
    let trimmed = without_tags.trim();

    let (title_part, year) = if let Some(caps) = RE_TRAILING_YEAR.captures(trimmed) {
        let year = caps[1].parse::<i32>().ok();
        let stripped = RE_TRAILING_YEAR.replace(trimmed, "");
        (stripped.into_owned(), year)
    } else {
        (trimmed.to_string(), None)
    };

    let title = title_part
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c: char| matches!(c, '-' | '_' | '.'))
        .trim()
        .to_string();

    ParsedMediaName {
        title,
        year,
        tmdb_id,
    }
}

fn normalize_title(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = true;
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim_end().to_string()
}

fn years_compatible(a: Option<i32>, b: Option<i32>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => (x - y).abs() <= 1,
        _ => true,
    }
}

fn pick_tmdb_candidate<'a>(
    parsed: &ParsedMediaName,
    results: &'a [MediaSummary],
) -> Option<&'a MediaSummary> {
    let norm_query = normalize_title(&parsed.title);
    if norm_query.is_empty() {
        return None;
    }
    let query_tokens: BTreeSet<&str> = norm_query.split_whitespace().collect();

    let mut best: Option<(i32, usize, &'a MediaSummary)> = None;
    for (idx, cand) in results.iter().enumerate() {
        let norm_cand = normalize_title(&cand.title);
        if norm_cand.is_empty() {
            continue;
        }

        let mut score: i32 = 0;

        if norm_cand == norm_query {
            score += 120;
        } else if norm_cand.starts_with(&norm_query) || norm_query.starts_with(&norm_cand) {
            score += 65;
        } else {
            let cand_tokens: BTreeSet<&str> = norm_cand.split_whitespace().collect();
            let shared = query_tokens.intersection(&cand_tokens).count();
            let total = query_tokens.union(&cand_tokens).count().max(1);
            let overlap = ((shared * 50) / total) as i32;
            if shared > 0 {
                score += overlap;
            }
        }

        if let (Some(q_year), Some(c_year)) = (parsed.year, cand.year) {
            let diff = (q_year - c_year).abs();
            if diff == 0 {
                score += 100;
            } else if diff == 1 {
                score += 50;
            } else if norm_cand != norm_query {
                score -= 100;
            } else {
                score -= 30;
            }
        }

        if score < 30 {
            continue;
        }

        match best {
            Some((best_score, _, _)) if score <= best_score => {}
            _ => best = Some((score, idx, cand)),
        }
    }

    best.map(|(_, _, cand)| cand)
}

fn parse_tv_episode_from_path(video: &Path, show_dir: &Path) -> Option<(i32, i32)> {
    let fname = video
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if let Some(se) = parse_season_episode(fname) {
        return Some(se);
    }

    let mut folder_season: Option<i32> = None;
    let mut cur = video.parent();
    while let Some(dir) = cur {
        if dir == show_dir {
            break;
        }
        if let Some(name) = dir.file_name().and_then(|n| n.to_str())
            && let Some(caps) = RE_SEASON_DIR.captures(name.trim())
            && let Ok(s) = caps[1].parse::<i32>()
        {
            folder_season = Some(s);
            break;
        }
        cur = dir.parent();
    }

    if let Some(caps) = RE_EP_ONLY.captures(fname)
        && let Ok(ep) = caps[1].parse::<i32>()
    {
        return Some((folder_season.unwrap_or(1), ep));
    }

    None
}

fn is_hidden_entry(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with('.'))
}

/// Scans configured Movie & TV directories to reconcile already-owned files with tracked DB records.
pub async fn scan_libraries(
    pool: &SqlitePool,
    config: &MediaConfig,
) -> anyhow::Result<LibraryScanSummary> {
    scan_libraries_with_tmdb(pool, config, None).await
}

/// Scans configured Movie & TV directories, reconciling tracked DB records and discovering
/// untracked media on disk (using TMDB when configured to populate metadata).
pub async fn scan_libraries_with_tmdb(
    pool: &SqlitePool,
    config: &MediaConfig,
    tmdb: Option<&TmdbClient>,
) -> anyhow::Result<LibraryScanSummary> {
    let mut summary = LibraryScanSummary::default();
    let tmdb_active = tmdb.filter(|client| client.is_configured());

    // Scan movies
    if config.movie_directory.exists() {
        let mut existing_movies = media::list_movies(pool, None).await?;
        let mut entries: Vec<PathBuf> = fs::read_dir(&config.movie_directory)
            .with_context(|| {
                format!(
                    "failed to read movie directory {}",
                    config.movie_directory.display()
                )
            })?
            .flatten()
            .map(|e| e.path())
            .filter(|p| !is_hidden_entry(p))
            .collect();
        entries.sort();

        for entry_path in entries {
            let main_video = if entry_path.is_dir() {
                let Ok(videos) = collect_video_files(&entry_path, 0) else {
                    continue;
                };
                videos
                    .into_iter()
                    .max_by_key(|p| fs::metadata(p).map(|m| m.len()).unwrap_or(0))
            } else if entry_path.is_file() && is_valid_video(&entry_path, 0) {
                Some(entry_path.clone())
            } else {
                None
            };

            let Some(main_video) = main_video else {
                continue;
            };

            let raw_name = if entry_path.is_dir() {
                entry_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
            } else {
                entry_path
                    .file_stem()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
            };
            let parsed = parse_media_folder_name(raw_name);
            if parsed.title.is_empty() && parsed.tmdb_id.is_none() {
                continue;
            }

            let norm_folder = normalize_title(&parsed.title);
            let existing_idx = if let Some(tid) = parsed.tmdb_id {
                existing_movies.iter().position(|m| m.tmdb_id == tid)
            } else {
                existing_movies.iter().position(|m| {
                    normalize_title(&m.title) == norm_folder
                        && years_compatible(parsed.year, m.year)
                })
            };

            let movie = if let Some(idx) = existing_idx {
                existing_movies[idx].clone()
            } else if let Some(client) = tmdb_active {
                let resolved_id = if let Some(tid) = parsed.tmdb_id {
                    Some(tid)
                } else {
                    let mut results = match client.search_movies(&parsed.title, parsed.year).await {
                        Ok(r) => r,
                        Err(err) => {
                            warn!(folder = %raw_name, error = %err, "TMDB movie search failed during library scan");
                            continue;
                        }
                    };
                    if results.is_empty() && parsed.year.is_some() {
                        results = client
                            .search_movies(&parsed.title, None)
                            .await
                            .unwrap_or_default();
                    }
                    pick_tmdb_candidate(&parsed, &results).map(|c| c.tmdb_id)
                };

                let Some(tmdb_id) = resolved_id else {
                    debug!(folder = %raw_name, "could not match movie folder on TMDB");
                    continue;
                };

                if let Some(existing) = existing_movies.iter().find(|m| m.tmdb_id == tmdb_id) {
                    existing.clone()
                } else {
                    let details = match client.movie_details(tmdb_id).await {
                        Ok(d) => d,
                        Err(err) => {
                            warn!(folder = %raw_name, tmdb_id, error = %err, "failed to fetch TMDB movie details during library scan");
                            continue;
                        }
                    };
                    let upserted = media::upsert_movie(
                        pool,
                        &UpsertMovie {
                            tmdb_id: details.id,
                            imdb_id: details.imdb_id(),
                            title: details.title.clone(),
                            original_title: details.original_title.clone(),
                            original_language: details.original_language.clone(),
                            overview: details.overview.clone(),
                            release_date: details.release_date.clone(),
                            year: details.year(),
                            poster_path: details.poster_path.clone(),
                            backdrop_path: details.backdrop_path.clone(),
                            runtime_minutes: details.runtime,
                        },
                    )
                    .await?;
                    existing_movies.push(upserted.clone());
                    upserted
                }
            } else {
                continue;
            };

            let path_str = main_video.to_string_lossy().to_string();
            let was_available = movie.status == "available";
            let scanned_quality = main_video
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(scorer::parse_quality_label)
                .or_else(|| scorer::parse_quality_label(raw_name));
            if !was_available || movie.file_path.as_deref() != Some(path_str.as_str()) {
                media::update_movie_status(pool, movie.id, "available", Some(&path_str)).await?;
                if movie.quality_label.is_none() && scanned_quality.is_some() {
                    let _ = media::update_movie_quality(
                        pool,
                        movie.id,
                        scanned_quality.as_deref(),
                        None,
                    )
                    .await;
                }
                requests::sync_movie_requests_status(pool, movie.id, "available").await?;
                if let Some(entry) = existing_movies.iter_mut().find(|m| m.id == movie.id) {
                    entry.status = "available".to_string();
                    entry.file_path = Some(path_str);
                }
                if !was_available {
                    summary.movies_matched += 1;
                }
            }
        }
    }

    // Scan TV shows
    if config.tv_directory.exists() {
        let mut existing_shows = media::list_tv_shows(pool, None).await?;
        let mut entries: Vec<PathBuf> = fs::read_dir(&config.tv_directory)
            .with_context(|| {
                format!(
                    "failed to read TV directory {}",
                    config.tv_directory.display()
                )
            })?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() && !is_hidden_entry(p))
            .collect();
        entries.sort();

        for show_dir in entries {
            let Ok(videos) = collect_video_files(&show_dir, 0) else {
                continue;
            };
            if videos.is_empty() {
                continue;
            }

            let mut discovered_eps: Vec<(i32, i32, PathBuf)> = Vec::new();
            let mut discovered_seasons: BTreeSet<i32> = BTreeSet::new();
            for video in videos {
                if let Some((s, e)) = parse_tv_episode_from_path(&video, &show_dir) {
                    discovered_seasons.insert(s);
                    discovered_eps.push((s, e, video));
                }
            }
            if discovered_eps.is_empty() {
                continue;
            }

            let raw_name = show_dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            let parsed = parse_media_folder_name(raw_name);
            if parsed.title.is_empty() && parsed.tmdb_id.is_none() {
                continue;
            }

            let norm_folder = normalize_title(&parsed.title);
            let existing_idx = if let Some(tid) = parsed.tmdb_id {
                existing_shows.iter().position(|s| s.tmdb_id == tid)
            } else {
                existing_shows.iter().position(|s| {
                    normalize_title(&s.title) == norm_folder
                        && years_compatible(parsed.year, s.year)
                })
            };

            let (show, newly_created) = if let Some(idx) = existing_idx {
                (existing_shows[idx].clone(), false)
            } else if let Some(client) = tmdb_active {
                let resolved_id = if let Some(tid) = parsed.tmdb_id {
                    Some(tid)
                } else {
                    let mut results = match client.search_tv(&parsed.title, parsed.year).await {
                        Ok(r) => r,
                        Err(err) => {
                            warn!(folder = %raw_name, error = %err, "TMDB TV search failed during library scan");
                            continue;
                        }
                    };
                    if results.is_empty() && parsed.year.is_some() {
                        results = client
                            .search_tv(&parsed.title, None)
                            .await
                            .unwrap_or_default();
                    }
                    pick_tmdb_candidate(&parsed, &results).map(|c| c.tmdb_id)
                };

                let Some(tmdb_id) = resolved_id else {
                    debug!(folder = %raw_name, "could not match TV folder on TMDB");
                    continue;
                };

                if let Some(existing) = existing_shows.iter().find(|s| s.tmdb_id == tmdb_id) {
                    (existing.clone(), false)
                } else {
                    let details = match client.tv_details(tmdb_id).await {
                        Ok(d) => d,
                        Err(err) => {
                            warn!(folder = %raw_name, tmdb_id, error = %err, "failed to fetch TMDB TV details during library scan");
                            continue;
                        }
                    };
                    let upserted = media::upsert_tv_show(
                        pool,
                        &UpsertTvShow {
                            tmdb_id: details.id,
                            imdb_id: details.imdb_id(),
                            title: details.name.clone(),
                            original_name: details.original_name.clone(),
                            original_language: details.original_language.clone(),
                            overview: details.overview.clone(),
                            first_air_date: details.first_air_date.clone(),
                            year: details.year(),
                            poster_path: details.poster_path.clone(),
                            backdrop_path: details.backdrop_path.clone(),
                            show_status: details.status.clone(),
                        },
                    )
                    .await?;
                    for season_summary in &details.seasons {
                        media::upsert_season(
                            pool,
                            &UpsertSeason {
                                tv_show_id: upserted.id,
                                season_number: season_summary.season_number,
                                name: season_summary.name.clone(),
                                overview: season_summary.overview.clone(),
                                poster_path: season_summary.poster_path.clone(),
                                air_date: season_summary.air_date.clone(),
                                episode_count: season_summary.episode_count,
                                monitored: false,
                            },
                        )
                        .await?;
                    }
                    existing_shows.push(upserted.clone());
                    (upserted, true)
                }
            } else {
                continue;
            };

            let mut season_ids: HashMap<i32, i64> = media::list_seasons(pool, show.id)
                .await?
                .into_iter()
                .map(|s| (s.season_number, s.id))
                .collect();
            let mut existing_ep_map: HashMap<(i32, i32), (String, Option<String>)> =
                media::list_episodes(pool, show.id)
                    .await?
                    .into_iter()
                    .map(|e| ((e.season_number, e.episode_number), (e.status, e.file_path)))
                    .collect();

            // Fetch TMDB episode metadata for any discovered season that has missing episode rows
            if let Some(client) = tmdb_active {
                for &season_num in &discovered_seasons {
                    let missing_in_season = discovered_eps.iter().any(|(s, e, _)| {
                        *s == season_num && !existing_ep_map.contains_key(&(*s, *e))
                    });
                    if !missing_in_season {
                        continue;
                    }
                    match client.season_details(show.tmdb_id, season_num).await {
                        Ok(sd) => {
                            let season_row = media::upsert_season(
                                pool,
                                &UpsertSeason {
                                    tv_show_id: show.id,
                                    season_number: sd.season_number,
                                    name: if sd.name.is_empty() {
                                        format!("Season {}", sd.season_number)
                                    } else {
                                        sd.name
                                    },
                                    overview: sd.overview,
                                    poster_path: sd.poster_path,
                                    air_date: sd.air_date,
                                    episode_count: sd.episodes.len() as i32,
                                    monitored: false,
                                },
                            )
                            .await?;
                            season_ids.insert(season_row.season_number, season_row.id);

                            for ep in sd.episodes {
                                let row = media::upsert_episode(
                                    pool,
                                    &UpsertEpisode {
                                        tv_show_id: show.id,
                                        season_id: season_row.id,
                                        season_number: ep.season_number,
                                        episode_number: ep.episode_number,
                                        title: ep.name,
                                        overview: ep.overview,
                                        air_date: ep.air_date,
                                        still_path: ep.still_path,
                                        monitored: false,
                                    },
                                )
                                .await?;
                                existing_ep_map
                                    .entry((row.season_number, row.episode_number))
                                    .or_insert((row.status, row.file_path));
                            }
                        }
                        Err(err) => {
                            warn!(
                                show = %show.title,
                                tmdb_id = show.tmdb_id,
                                season = season_num,
                                error = %err,
                                "failed to load season details from TMDB during library scan"
                            );
                        }
                    }
                }
            }

            let mut matched_any = false;
            for (s, e, video) in discovered_eps {
                let path_str = video.to_string_lossy().to_string();
                if let Some((status, existing_path)) = existing_ep_map.get(&(s, e))
                    && status == "available"
                    && existing_path.as_deref() == Some(path_str.as_str())
                {
                    continue;
                }

                // If the episode row still doesn't exist (e.g. TMDB lacked it), create a fallback row
                // when TMDB discovery is active or the season already exists.
                if !existing_ep_map.contains_key(&(s, e)) && tmdb_active.is_some() {
                    let season_id = if let Some(&sid) = season_ids.get(&s) {
                        sid
                    } else {
                        let srow = media::upsert_season(
                            pool,
                            &UpsertSeason {
                                tv_show_id: show.id,
                                season_number: s,
                                name: format!("Season {s}"),
                                overview: String::new(),
                                poster_path: None,
                                air_date: None,
                                episode_count: 0,
                                monitored: false,
                            },
                        )
                        .await?;
                        season_ids.insert(s, srow.id);
                        srow.id
                    };
                    let row = media::upsert_episode(
                        pool,
                        &UpsertEpisode {
                            tv_show_id: show.id,
                            season_id,
                            season_number: s,
                            episode_number: e,
                            title: format!("Episode {e}"),
                            overview: String::new(),
                            air_date: None,
                            still_path: None,
                            monitored: false,
                        },
                    )
                    .await?;
                    existing_ep_map.insert((s, e), (row.status, row.file_path));
                }

                let was_available = existing_ep_map
                    .get(&(s, e))
                    .is_some_and(|(st, _)| st == "available");

                if media::mark_episode_available(pool, show.id, s, e, &path_str).await? {
                    existing_ep_map.insert((s, e), ("available".to_string(), Some(path_str)));
                    if !was_available {
                        summary.episodes_matched += 1;
                    }
                    matched_any = true;
                }
            }

            if matched_any || newly_created {
                media::recompute_tv_show_statuses(pool, show.id).await?;
                requests::sync_tv_requests_status(pool, show.id).await?;
            }
        }
    }

    info!(
        movies_matched = summary.movies_matched,
        episodes_matched = summary.episodes_matched,
        "Library scan completed"
    );

    Ok(summary)
}

fn collect_video_files(root: &Path, min_bytes: u64) -> anyhow::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    collect_video_files_rec(root, min_bytes, &mut found)?;
    found.sort();
    Ok(found)
}

fn collect_video_files_rec(
    path: &Path,
    min_bytes: u64,
    out: &mut Vec<PathBuf>,
) -> anyhow::Result<()> {
    if path.is_file() {
        if is_valid_video(path, min_bytes) {
            out.push(path.to_path_buf());
        }
        return Ok(());
    }

    if path.is_dir() {
        for entry in fs::read_dir(path)
            .with_context(|| format!("failed to read directory {}", path.display()))?
        {
            let entry = entry?;
            let child = entry.path();
            if is_hidden_entry(&child) {
                continue;
            }
            collect_video_files_rec(&child, min_bytes, out)?;
        }
    }
    Ok(())
}

fn is_valid_video(path: &Path, min_bytes: u64) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    if !VIDEO_EXTENSIONS.iter().any(|v| v.eq_ignore_ascii_case(ext)) {
        return false;
    }
    let name_lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if name_lower.contains("sample") || name_lower.starts_with("._") {
        return false;
    }
    let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    size >= min_bytes
}

fn place_file(src: &Path, dest: &Path, mode: ImportMode) -> anyhow::Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create library directory {}", parent.display()))?;
    }
    if dest.exists() {
        fs::remove_file(dest)
            .with_context(|| format!("failed to replace existing file {}", dest.display()))?;
    }

    match mode {
        ImportMode::Hardlink => {
            if let Err(err) = fs::hard_link(src, dest) {
                warn!(
                    src = %src.display(),
                    dest = %dest.display(),
                    error = %err,
                    "hardlink failed, falling back to copy"
                );
                fs::copy(src, dest).with_context(|| {
                    format!("failed to copy {} -> {}", src.display(), dest.display())
                })?;
            }
        }
        ImportMode::Copy => {
            fs::copy(src, dest).with_context(|| {
                format!("failed to copy {} -> {}", src.display(), dest.display())
            })?;
        }
        ImportMode::Move => {
            if fs::rename(src, dest).is_err() {
                fs::copy(src, dest).with_context(|| {
                    format!("failed to copy {} -> {}", src.display(), dest.display())
                })?;
                fs::remove_file(src).with_context(|| {
                    format!("failed to remove source after move {}", src.display())
                })?;
            }
        }
    }
    Ok(())
}

fn import_companion_subtitles(video: &Path, dest_dir: &Path, dest_stem: &str, mode: ImportMode) {
    let Some(parent) = video.parent() else {
        return;
    };
    let Some(video_stem) = video.file_stem().and_then(|s| s.to_str()) else {
        return;
    };
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };

    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Some(ext) = p.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !SUBTITLE_EXTENSIONS
            .iter()
            .any(|s| s.eq_ignore_ascii_case(ext))
        {
            continue;
        }
        let Some(sub_stem) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !sub_stem.starts_with(video_stem) {
            continue;
        }
        let suffix = &sub_stem[video_stem.len()..];
        let dest = dest_dir.join(format!("{dest_stem}{suffix}.{ext}"));
        if let Err(err) = place_file(&p, &dest, mode) {
            warn!(src = %p.display(), error = %err, "failed to import companion subtitle");
        }
    }
}

/// Removes a movie from Mediarr's database (and its associated requests via cascade).
/// When `delete_files` is true, also deletes the tracked movie file, companion subtitles,
/// and any now-empty parent directories strictly inside `config.movie_directory`.
pub async fn remove_movie_from_library(
    pool: &SqlitePool,
    config: &MediaConfig,
    tmdb_id: i64,
    delete_files: bool,
) -> anyhow::Result<RemoveMediaSummary> {
    let Some(movie) = media::find_movie_by_tmdb(pool, tmdb_id).await? else {
        bail!("Movie not found in library");
    };

    let mut summary = RemoveMediaSummary {
        title: movie.title.clone(),
        files_deleted: 0,
        dirs_removed: 0,
    };

    if delete_files && let Some(ref raw_path) = movie.file_path {
        let (deleted, parent_dir) = delete_library_media_file(&config.movie_directory, raw_path)?;
        summary.files_deleted += deleted;
        if let Some(dir) = parent_dir
            && let Ok(canon_root) = fs::canonicalize(&config.movie_directory)
        {
            summary.dirs_removed += prune_empty_dirs_within(&dir, &canon_root);
        }
    }

    media::delete_movie(pool, movie.id).await?;
    info!(
        movie_id = movie.id,
        tmdb_id,
        title = %movie.title,
        delete_files,
        files_deleted = summary.files_deleted,
        dirs_removed = summary.dirs_removed,
        "Removed movie from library"
    );
    Ok(summary)
}

/// Removes a TV show (plus its seasons, episodes, and requests) from Mediarr's database.
/// When `delete_files` is true, also deletes all tracked episode files, companion subtitles,
/// and any now-empty season/show directories strictly inside `config.tv_directory`.
pub async fn remove_tv_show_from_library(
    pool: &SqlitePool,
    config: &MediaConfig,
    tmdb_id: i64,
    delete_files: bool,
) -> anyhow::Result<RemoveMediaSummary> {
    let Some(show) = media::find_tv_show_by_tmdb(pool, tmdb_id).await? else {
        bail!("Series not found in library");
    };

    let mut summary = RemoveMediaSummary {
        title: show.title.clone(),
        files_deleted: 0,
        dirs_removed: 0,
    };

    if delete_files {
        let episodes = media::list_episodes(pool, show.id).await?;
        let mut candidate_dirs: BTreeSet<PathBuf> = BTreeSet::new();

        for ep in &episodes {
            if let Some(ref raw_path) = ep.file_path {
                let (deleted, parent_dir) =
                    delete_library_media_file(&config.tv_directory, raw_path)?;
                summary.files_deleted += deleted;
                if let Some(dir) = parent_dir {
                    candidate_dirs.insert(dir);
                }
            }
        }

        if let Ok(canon_root) = fs::canonicalize(&config.tv_directory) {
            // Sort deepest paths first so season directories are removed before show directories.
            let mut dirs: Vec<PathBuf> = candidate_dirs.into_iter().collect();
            dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
            for dir in dirs {
                summary.dirs_removed += prune_empty_dirs_within(&dir, &canon_root);
            }
        }
    }

    media::delete_tv_show(pool, show.id).await?;
    info!(
        tv_show_id = show.id,
        tmdb_id,
        title = %show.title,
        delete_files,
        files_deleted = summary.files_deleted,
        dirs_removed = summary.dirs_removed,
        "Removed TV show from library"
    );
    Ok(summary)
}

fn delete_library_media_file(
    library_root: &Path,
    raw_file_path: &str,
) -> anyhow::Result<(usize, Option<PathBuf>)> {
    let trimmed = raw_file_path.trim();
    if trimmed.is_empty() {
        return Ok((0, None));
    }

    let Ok(canon_root) = fs::canonicalize(library_root) else {
        return Ok((0, None));
    };
    let target = PathBuf::from(trimmed);
    if !target.exists() {
        return Ok((0, None));
    }
    let Ok(canon_target) = fs::canonicalize(&target) else {
        return Ok((0, None));
    };

    if !canon_target.starts_with(&canon_root) || canon_target == canon_root {
        warn!(
            path = %canon_target.display(),
            root = %canon_root.display(),
            "Refusing to delete local file outside configured library directory"
        );
        return Ok((0, None));
    }

    let parent_dir = canon_target.parent().map(Path::to_path_buf);
    let video_stem = canon_target
        .file_stem()
        .and_then(|s| s.to_str())
        .map(ToOwned::to_owned);

    let mut deleted = 0usize;
    if canon_target.is_file() {
        fs::remove_file(&canon_target)
            .with_context(|| format!("failed to delete {}", canon_target.display()))?;
        deleted += 1;
    }

    if let (Some(parent), Some(stem)) = (parent_dir.as_deref(), video_stem.as_deref())
        && let Ok(entries) = fs::read_dir(parent)
    {
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let Some(ext) = p.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !SUBTITLE_EXTENSIONS
                .iter()
                .any(|s| s.eq_ignore_ascii_case(ext))
            {
                continue;
            }
            let Some(sub_stem) = p.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let matches_stem = sub_stem == stem
                || sub_stem.strip_prefix(stem).is_some_and(|rest| {
                    rest.starts_with('.')
                        || rest.starts_with('-')
                        || rest.starts_with('_')
                        || rest.starts_with(' ')
                });
            if matches_stem {
                if let Err(err) = fs::remove_file(&p) {
                    warn!(path = %p.display(), error = %err, "Failed to delete companion subtitle");
                } else {
                    deleted += 1;
                }
            }
        }
    }

    Ok((deleted, parent_dir))
}

fn prune_empty_dirs_within(start_dir: &Path, canon_root: &Path) -> usize {
    let mut removed = 0usize;
    let mut current = start_dir.to_path_buf();

    while current.starts_with(canon_root) && current != canon_root {
        match fs::remove_dir(&current) {
            Ok(()) => {
                removed += 1;
                match current.parent() {
                    Some(parent) => current = parent.to_path_buf(),
                    None => break,
                }
            }
            Err(_) => break,
        }
    }

    removed
}
