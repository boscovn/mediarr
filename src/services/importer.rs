use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context, bail};
use regex::Regex;
use sqlx::SqlitePool;
use tracing::{info, warn};

use crate::config::{ImportMode, MediaConfig};
use crate::db::downloads::{self, Download};
use crate::db::{media, requests};

const VIDEO_EXTENSIONS: &[&str] = &["mkv", "mp4", "avi", "m4v", "mov", "ts", "webm"];
const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "ass", "ssa", "vtt", "sub"];
const MIN_VIDEO_BYTES: u64 = 10 * 1024 * 1024; // 10 MiB in production (overridable in helpers)

static RE_SE_EP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[\s._\-\[\(])S(\d{1,2})E(\d{1,3})(?:$|[\s._\-\]\)])").unwrap()
});
static RE_ALT_SE_EP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[\s._\-\[\(])(\d{1,2})x(\d{1,3})(?:$|[\s._\-\]\)])").unwrap()
});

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

    let dest_str = dest_file.to_string_lossy().to_string();
    media::update_movie_status(pool, movie.id, "available", Some(&dest_str)).await?;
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
        let parsed = parse_season_episode(fname).or(fallback_se);

        let Some((season_num, ep_num)) = parsed else {
            warn!(file = %video.display(), "skipping TV video file without recognizable SxxExx pattern");
            continue;
        };

        let ep_title = episodes
            .iter()
            .find(|e| e.season_number == season_num && e.episode_number == ep_num)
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

        let dest_str = dest_file.to_string_lossy().to_string();
        media::mark_episode_available(pool, show.id, season_num, ep_num, &dest_str).await?;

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

/// Scans configured Movie & TV directories to reconcile already-owned files with tracked DB records.
pub async fn scan_libraries(
    pool: &SqlitePool,
    config: &MediaConfig,
) -> anyhow::Result<LibraryScanSummary> {
    let mut summary = LibraryScanSummary::default();

    // Scan movies
    if config.movie_directory.exists() {
        let movies = media::list_movies(pool, None).await?;
        for movie in movies {
            if movie.status == "available" {
                continue;
            }
            let expected_folder = match movie.year {
                Some(y) => format!("{} ({y})", sanitize_filename(&movie.title)),
                None => sanitize_filename(&movie.title),
            };
            let dir = config.movie_directory.join(&expected_folder);
            if dir.exists()
                && let Ok(videos) = collect_video_files(&dir, 0)
                && let Some(first) = videos.first()
            {
                let path_str = first.to_string_lossy().to_string();
                media::update_movie_status(pool, movie.id, "available", Some(&path_str)).await?;
                requests::sync_movie_requests_status(pool, movie.id, "available").await?;
                summary.movies_matched += 1;
            }
        }
    }

    // Scan TV shows
    if config.tv_directory.exists() {
        let shows = media::list_tv_shows(pool, None).await?;
        for show in shows {
            let expected_folder = match show.year {
                Some(y) => format!("{} ({y})", sanitize_filename(&show.title)),
                None => sanitize_filename(&show.title),
            };
            let show_dir = config.tv_directory.join(&expected_folder);
            if !show_dir.exists() {
                continue;
            }
            let Ok(videos) = collect_video_files(&show_dir, 0) else {
                continue;
            };
            let mut matched_any = false;
            for video in videos {
                let fname = video
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default();
                if let Some((s, e)) = parse_season_episode(fname) {
                    let path_str = video.to_string_lossy().to_string();
                    if media::mark_episode_available(pool, show.id, s, e, &path_str).await? {
                        summary.episodes_matched += 1;
                        matched_any = true;
                    }
                }
            }
            if matched_any {
                media::recompute_tv_show_statuses(pool, show.id).await?;
                requests::sync_tv_requests_status(pool, show.id).await?;
            }
        }
    }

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
            collect_video_files_rec(&entry.path(), min_bytes, out)?;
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
