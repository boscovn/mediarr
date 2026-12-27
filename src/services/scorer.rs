use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use crate::config::{IndexersConfig, ScoringRule};
use crate::db::blocklist::BlocklistSet;
use crate::integrations::prowlarr::ProwlarrRelease;
use crate::services::languages::{
    DetectedAudio, LanguagePreference, detect_release_audio, score_release_language,
};

static RE_SE_EP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bS(\d{1,2})E(\d{1,3})\b").unwrap());
static RE_ALT_SE_EP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(\d{1,2})x(\d{1,3})\b").unwrap());
static RE_SEASON_RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:S(\d{1,2})\s*[-–—~]\s*S?(\d{1,2})|Seasons?\s*(\d{1,2})\s*(?:[-–—~]|to|&|\+)\s*(\d{1,2}))\b",
    )
    .unwrap()
});
static RE_COMPLETE_SERIES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bComplete\s+Series\b").unwrap());
static RE_SEASON_ONLY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:S(\d{1,2})(?:\b|[^E\d])|Season\s*(\d{1,2})\b)").unwrap()
});

#[derive(Debug, Clone, Default, Serialize)]
pub struct ParsedReleaseMeta {
    pub resolution: Option<String>,
    pub codec: Option<String>,
    pub source: Option<String>,
    pub season: Option<i32>,
    pub season_end: Option<i32>,
    pub episode: Option<i32>,
    pub is_season_pack: bool,
    pub is_multi_season: bool,
    pub audio: DetectedAudio,
}

impl ParsedReleaseMeta {
    pub fn quality_label(&self) -> Option<String> {
        let mut parts: Vec<&str> = Vec::new();
        if let Some(ref res) = self.resolution {
            parts.push(res.as_str());
        }
        if let Some(ref src) = self.source {
            parts.push(src.as_str());
        }
        if let Some(ref codec) = self.codec {
            parts.push(codec.as_str());
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(" · "))
        }
    }
}

pub fn parse_quality_label(title: &str) -> Option<String> {
    parse_release_title(title).quality_label()
}

#[derive(Debug, Clone, Default)]
pub struct ReleaseScoringContext<'a> {
    pub accepted_titles: Vec<&'a str>,
    pub original_language: Option<&'a str>,
    pub language_preference: Option<&'a LanguagePreference>,
    pub blocklist: Option<&'a BlocklistSet>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScoredRelease {
    pub release: ProwlarrRelease,
    pub meta: ParsedReleaseMeta,
    pub score: i32,
    pub matched_rules: Vec<String>,
    pub rejected: bool,
    pub blocklisted: bool,
}

pub fn parse_release_title(title: &str) -> ParsedReleaseMeta {
    let lower = title.to_ascii_lowercase();

    let resolution = if contains_token(&lower, "2160p")
        || contains_token(&lower, "4k")
        || contains_token(&lower, "uhd")
    {
        Some("2160p".to_string())
    } else if contains_token(&lower, "1080p") {
        Some("1080p".to_string())
    } else if contains_token(&lower, "720p") {
        Some("720p".to_string())
    } else if contains_token(&lower, "480p") {
        Some("480p".to_string())
    } else {
        None
    };

    let codec = if contains_any_token(&lower, &["x265", "h265", "h.265", "h 265", "h-265", "hevc"])
    {
        Some("HEVC".to_string())
    } else if contains_any_token(&lower, &["av1"]) {
        Some("AV1".to_string())
    } else if contains_any_token(&lower, &["x264", "h264", "h.264", "h 264", "h-264", "avc"]) {
        Some("H264".to_string())
    } else {
        None
    };

    let source = if contains_token(&lower, "remux") {
        Some("Remux".to_string())
    } else if contains_any_token(&lower, &["bluray", "blu-ray", "bdrip", "brrip"]) {
        Some("BluRay".to_string())
    } else if contains_any_token(&lower, &["web-dl", "webdl"]) {
        Some("WEB-DL".to_string())
    } else if contains_token(&lower, "webrip") {
        Some("WEBRip".to_string())
    } else if contains_any_token(&lower, &["hdtv"]) {
        Some("HDTV".to_string())
    } else if contains_any_token(&lower, &["cam", "camrip", "hdcam", "telesync", "hdts"]) {
        Some("CAM/TS".to_string())
    } else {
        None
    };

    let (season, season_end, episode, is_season_pack, is_multi_season) =
        if let Some(caps) = RE_SE_EP.captures(title) {
            let s = caps[1].parse::<i32>().ok();
            let e = caps[2].parse::<i32>().ok();
            (s, None, e, false, false)
        } else if let Some(caps) = RE_ALT_SE_EP.captures(title) {
            let s = caps[1].parse::<i32>().ok();
            let e = caps[2].parse::<i32>().ok();
            (s, None, e, false, false)
        } else if let Some(caps) = RE_SEASON_RANGE.captures(title) {
            let start = caps
                .get(1)
                .or_else(|| caps.get(3))
                .and_then(|m| m.as_str().parse::<i32>().ok());
            let end = caps
                .get(2)
                .or_else(|| caps.get(4))
                .and_then(|m| m.as_str().parse::<i32>().ok());
            match (start, end) {
                (Some(a), Some(b)) if b > a => (Some(a), Some(b), None, true, true),
                (Some(a), _) => (Some(a), None, None, true, false),
                _ => (None, None, None, false, false),
            }
        } else if RE_COMPLETE_SERIES.is_match(title) {
            let seasons: BTreeSet<i32> = RE_SEASON_ONLY
                .captures_iter(title)
                .filter_map(|c| {
                    c.get(1)
                        .or_else(|| c.get(2))
                        .and_then(|m| m.as_str().parse::<i32>().ok())
                })
                .collect();
            let start = seasons.iter().next().copied();
            let end = seasons
                .iter()
                .next_back()
                .copied()
                .filter(|e| Some(*e) != start);
            (start, end, None, true, true)
        } else {
            let seasons: BTreeSet<i32> = RE_SEASON_ONLY
                .captures_iter(title)
                .filter_map(|c| {
                    c.get(1)
                        .or_else(|| c.get(2))
                        .and_then(|m| m.as_str().parse::<i32>().ok())
                })
                .collect();
            if seasons.len() >= 2 {
                let start = seasons.iter().next().copied();
                let end = seasons.iter().next_back().copied();
                (start, end, None, true, true)
            } else if let Some(&only) = seasons.iter().next() {
                (Some(only), None, None, true, false)
            } else {
                (None, None, None, false, false)
            }
        };

    let audio = detect_release_audio(title, &[]);

    ParsedReleaseMeta {
        resolution,
        codec,
        source,
        season,
        season_end,
        episode,
        is_season_pack,
        is_multi_season,
        audio,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseTarget {
    Movie,
    TvSeason(i32),
    TvEpisode { season: i32, episode: i32 },
}

pub fn score_releases(
    releases: Vec<ProwlarrRelease>,
    config: &IndexersConfig,
    prefer_season_pack: Option<i32>,
) -> Vec<ScoredRelease> {
    let target = prefer_season_pack
        .map(ReleaseTarget::TvSeason)
        .unwrap_or(ReleaseTarget::Movie);
    score_releases_for_target(releases, config, target)
}

pub fn score_releases_for_target(
    releases: Vec<ProwlarrRelease>,
    config: &IndexersConfig,
    target: ReleaseTarget,
) -> Vec<ScoredRelease> {
    score_releases_for_target_with_title(releases, config, target, None)
}

pub fn score_releases_for_target_with_title(
    releases: Vec<ProwlarrRelease>,
    config: &IndexersConfig,
    target: ReleaseTarget,
    expected_title: Option<&str>,
) -> Vec<ScoredRelease> {
    let ctx = ReleaseScoringContext {
        accepted_titles: expected_title.into_iter().collect(),
        original_language: None,
        language_preference: None,
        blocklist: None,
    };
    score_releases_with_context(releases, config, target, &ctx)
}

pub fn score_releases_with_context(
    releases: Vec<ProwlarrRelease>,
    config: &IndexersConfig,
    target: ReleaseTarget,
    ctx: &ReleaseScoringContext<'_>,
) -> Vec<ScoredRelease> {
    let mut scored: Vec<ScoredRelease> = releases
        .into_iter()
        .map(|rel| score_one(rel, config, target, ctx))
        .collect();

    scored.sort_by(|a, b| {
        a.rejected
            .cmp(&b.rejected)
            .then_with(|| b.score.cmp(&a.score))
            .then_with(|| b.release.seeder_count().cmp(&a.release.seeder_count()))
    });

    scored
}

pub fn pick_best_release(scored: &[ScoredRelease]) -> Option<&ScoredRelease> {
    scored.iter().find(|r| !r.rejected)
}

fn score_one(
    release: ProwlarrRelease,
    config: &IndexersConfig,
    target: ReleaseTarget,
    ctx: &ReleaseScoringContext<'_>,
) -> ScoredRelease {
    let mut meta = parse_release_title(&release.title);
    meta.audio = detect_release_audio(&release.title, &ctx.accepted_titles);
    let lower_title = release.title.to_ascii_lowercase();

    let mut score: i32 = 0;
    let mut matched_rules = Vec::new();
    let mut language_rejected = false;
    let mut size_rejected = false;

    let non_empty_titles: Vec<&str> = ctx
        .accepted_titles
        .iter()
        .copied()
        .filter(|t| !t.trim().is_empty())
        .collect();
    if !non_empty_titles.is_empty()
        && !non_empty_titles
            .iter()
            .any(|expected| title_matches_release(expected, &release.title, target))
    {
        score -= 10000;
        matched_rules.push("-10000 wrong-title".to_string());
    }

    // Audio / dub language scoring (taking TMDB original_language into account)
    if let Some(lang_pref) = ctx.language_preference {
        let lang_outcome = score_release_language(&meta.audio, ctx.original_language, lang_pref);
        score += lang_outcome.score_delta;
        matched_rules.extend(lang_outcome.reasons);
        language_rejected = lang_outcome.rejected;
    }

    // Preferred resolution bonus (earlier entries in preferred_resolutions rank higher)
    if let Some(ref res) = meta.resolution
        && let Some(pos) = config
            .prowlarr
            .preferred_resolutions
            .iter()
            .position(|r| r.eq_ignore_ascii_case(res))
    {
        let bonus = (3 - pos.min(3)) as i32 * 40;
        if bonus > 0 {
            score += bonus;
            matched_rules.push(format!("+{bonus} res:{res}"));
        }
    }

    // Config-driven MediaManager-style scoring rules
    for rule in &config.scoring_rules {
        if rule_matches(&lower_title, rule) {
            score += rule.score;
            let sign = if rule.score >= 0 { "+" } else { "" };
            matched_rules.push(format!("{sign}{} {}", rule.score, rule.name));
        }
    }

    // Indexer flag bonuses/penalties (e.g. freeleech, halfleech, internal, doubleupload)
    if !config.indexer_flag_scores.is_empty() && !release.indexer_flags.is_empty() {
        let mut applied_flags: BTreeSet<String> = BTreeSet::new();
        for raw_flag in &release.indexer_flags {
            let norm_flag = normalize_indexer_flag(raw_flag);
            if norm_flag.is_empty() {
                continue;
            }
            for (cfg_key, &delta) in &config.indexer_flag_scores {
                let norm_key = normalize_indexer_flag(cfg_key);
                if !norm_key.is_empty() && norm_key == norm_flag && applied_flags.insert(norm_key) {
                    score += delta;
                    let sign = if delta >= 0 { "+" } else { "" };
                    matched_rules.push(format!("{sign}{delta} flag:{cfg_key}"));
                }
            }
        }
    }

    // Release size guardrails (when indexer reports a positive byte size)
    if release.size > 0 {
        const BYTES_PER_MIB: i64 = 1024 * 1024;
        if let Some(min_mb) = config.prowlarr.min_size_mb
            && min_mb > 0
        {
            let min_bytes = (min_mb as i64).saturating_mul(BYTES_PER_MIB);
            if release.size < min_bytes {
                score -= 10_000;
                size_rejected = true;
                matched_rules.push(format!("-10000 below-min-size({min_mb}MiB)"));
            }
        }
        let max_mb_opt = if matches!(target, ReleaseTarget::TvSeason(_)) && meta.is_season_pack {
            config.prowlarr.max_season_size_mb
        } else {
            config.prowlarr.max_size_mb
        };
        if let Some(max_mb) = max_mb_opt
            && max_mb > 0
        {
            let max_bytes = (max_mb as i64).saturating_mul(BYTES_PER_MIB);
            if release.size > max_bytes {
                score -= 10_000;
                size_rejected = true;
                matched_rules.push(format!("-10000 above-max-size({max_mb}MiB)"));
            }
        }
    }

    // Target-specific matching for whole seasons vs individual episodes
    match target {
        ReleaseTarget::Movie => {}
        ReleaseTarget::TvSeason(target_season) => {
            if meta.is_multi_season {
                let covers_target = match (meta.season, meta.season_end) {
                    (Some(start), Some(end)) => target_season >= start && target_season <= end,
                    (Some(start), None) => target_season == start,
                    _ => true,
                };
                if covers_target {
                    score -= 400;
                    matched_rules.push("-400 multi-season-pack".to_string());
                } else {
                    score -= 10000;
                    matched_rules.push("-10000 wrong-season".to_string());
                }
            } else if meta.is_season_pack && meta.season == Some(target_season) {
                score += 200;
                matched_rules.push("+200 season-pack".to_string());
            } else if meta.season.is_some() && meta.season != Some(target_season) {
                score -= 10000;
                matched_rules.push("-10000 wrong-season".to_string());
            } else if meta.episode.is_some() {
                score -= 100;
            }
        }
        ReleaseTarget::TvEpisode {
            season: target_season,
            episode: target_episode,
        } => {
            if meta.is_multi_season {
                score -= 400;
                matched_rules.push("-400 multi-season-pack".to_string());
            } else if meta.season == Some(target_season) && meta.episode == Some(target_episode) {
                score += 250;
                matched_rules.push("+250 exact-episode".to_string());
            } else if meta.is_season_pack && meta.season == Some(target_season) {
                score -= 300;
                matched_rules.push("-300 season-pack".to_string());
            } else if (meta.season.is_some() && meta.season != Some(target_season))
                || (meta.episode.is_some() && meta.episode != Some(target_episode))
            {
                score -= 10000;
                matched_rules.push("-10000 wrong-episode".to_string());
            }
        }
    }

    let blocklisted = ctx
        .blocklist
        .is_some_and(|bl| bl.matches(release.info_hash.as_deref(), &release.title));
    if blocklisted {
        score -= 50_000;
        matched_rules.push("-50000 blocklisted".to_string());
    }

    // Herd-instinct seeder bonus (log2-scaled so healthy swarms win ties)
    let seeders = release.seeder_count();
    if seeders > 0 {
        let seeder_bonus = (((seeders as f64) + 1.0).log2() * 15.0).round() as i32;
        score += seeder_bonus.min(120);
    }

    let rejected = blocklisted
        || seeders < config.prowlarr.min_seeders
        || score <= -5000
        || language_rejected
        || size_rejected;

    ScoredRelease {
        release,
        meta,
        score,
        matched_rules,
        rejected,
        blocklisted,
    }
}

fn title_matches_release(expected_title: &str, release_title: &str, target: ReleaseTarget) -> bool {
    let trimmed = expected_title.trim();
    if trimmed.is_empty() {
        return true;
    }
    // Skip strict ASCII word checks for non-ASCII / localized titles (e.g. CJK or accented titles)
    if trimmed
        .chars()
        .any(|c| c.is_alphabetic() && !c.is_ascii_alphabetic())
    {
        return true;
    }

    let release_scope = match target {
        ReleaseTarget::Movie => release_title,
        ReleaseTarget::TvSeason(_) | ReleaseTarget::TvEpisode { .. } => {
            let cut = [
                RE_SE_EP.find(release_title).map(|m| m.start()),
                RE_ALT_SE_EP.find(release_title).map(|m| m.start()),
                RE_SEASON_RANGE.find(release_title).map(|m| m.start()),
                RE_SEASON_ONLY.find(release_title).map(|m| m.start()),
                RE_COMPLETE_SERIES.find(release_title).map(|m| m.start()),
            ]
            .into_iter()
            .flatten()
            .min();
            match cut {
                Some(idx) if idx > 0 => &release_title[..idx],
                _ => release_title,
            }
        }
    };

    let scope_words = tokenize_ascii_words(release_scope);
    if scope_words.is_empty() {
        return true;
    }
    let scope_joined = scope_words.concat();

    if expected_part_matches(trimmed, &scope_words, &scope_joined) {
        return true;
    }
    if let Some((before_colon, after_colon)) = trimmed.split_once(':') {
        let before_ok = !significant_title_words(before_colon).is_empty()
            && expected_part_matches(before_colon, &scope_words, &scope_joined);
        let after_ok = !significant_title_words(after_colon).is_empty()
            && expected_part_matches(after_colon, &scope_words, &scope_joined);
        if before_ok || after_ok {
            return true;
        }
    }
    false
}

fn expected_part_matches(part: &str, scope_words: &[String], scope_joined: &str) -> bool {
    let expected_words = significant_title_words(part);
    if expected_words.is_empty() {
        return true;
    }
    expected_words.iter().all(|w| {
        scope_words.iter().any(|sw| sw == w) || (w.len() >= 4 && scope_joined.contains(w.as_str()))
    })
}

fn tokenize_ascii_words(s: &str) -> Vec<String> {
    let cleaned: String = s
        .chars()
        .filter(|&c| c != '\'' && c != '\u{2019}')
        .collect();
    cleaned
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

fn significant_title_words(s: &str) -> Vec<String> {
    const STOP_WORDS: &[&str] = &["the", "and", "of", "in", "on", "at", "to", "for", "an"];
    let all = tokenize_ascii_words(s);
    let filtered: Vec<String> = all
        .iter()
        .filter(|w| w.len() >= 2 && !STOP_WORDS.contains(&w.as_str()))
        .cloned()
        .collect();
    if filtered.is_empty() { all } else { filtered }
}

fn normalize_indexer_flag(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    // Prowlarr/Torznab often prefixes global flags with `G_` (e.g. `G_Freeleech`, `G_Halfleech`).
    if let Some(rest) = cleaned.strip_prefix('g')
        && matches!(
            rest,
            "freeleech"
                | "halfleech"
                | "doubleupload"
                | "internal"
                | "scene"
                | "freeleech75"
                | "freeleech25"
        )
    {
        return rest.to_string();
    }
    cleaned
}

fn rule_matches(lower_title: &str, rule: &ScoringRule) -> bool {
    let any_hit = rule
        .keywords
        .iter()
        .any(|kw| contains_token(lower_title, &kw.to_ascii_lowercase()));
    if rule.negate { !any_hit } else { any_hit }
}

fn contains_any_token(haystack_lower: &str, tokens: &[&str]) -> bool {
    tokens.iter().any(|t| contains_token(haystack_lower, t))
}

fn contains_token(haystack_lower: &str, token_lower: &str) -> bool {
    if token_lower.is_empty() {
        return false;
    }
    let bytes = haystack_lower.as_bytes();
    let tbytes = token_lower.as_bytes();
    let mut start = 0;
    while let Some(pos) = haystack_lower[start..].find(token_lower) {
        let abs = start + pos;
        let before_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let after_idx = abs + tbytes.len();
        let after_ok = after_idx >= bytes.len() || !bytes[after_idx].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

pub fn format_bytes(bytes: i64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes.max(0) as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_speed(bytes_per_sec: i64) -> String {
    format!("{}/s", format_bytes(bytes_per_sec.max(0)))
}

pub fn format_eta(seconds: i64) -> Option<String> {
    if !(0..8_640_000).contains(&seconds) {
        return None;
    }
    if seconds < 60 {
        Some(format!("{seconds}s"))
    } else if seconds < 3600 {
        let m = seconds / 60;
        let s = seconds % 60;
        Some(format!("{m}m {s:02}s"))
    } else {
        let h = seconds / 3600;
        let m = (seconds % 3600) / 60;
        Some(format!("{h}h {m:02}m"))
    }
}
