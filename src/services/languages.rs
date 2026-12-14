use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::config::LanguageConfig;

/// Special preference token representing the media item's TMDB `original_language`.
pub const ORIGINAL_LANGUAGE_TOKEN: &str = "original";

/// Ordered catalog of selectable audio/dub language options for the admin override UI.
pub const SELECTABLE_LANGUAGES: &[&str] = &[
    "original",
    "es-ES",
    "es-419",
    "es",
    "en",
    "ja",
    "ko",
    "fr",
    "fr-CA",
    "de",
    "it",
    "pt-BR",
    "pt",
    "ca",
    "ru",
    "zh",
    "hi",
    "pl",
    "nl",
    "sv",
    "no",
    "da",
    "tr",
    "ar",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguagePreference {
    pub preferred: Vec<String>,
    pub prefer_dual_audio: bool,
    pub strict: bool,
}

impl Default for LanguagePreference {
    fn default() -> Self {
        Self {
            preferred: vec![
                ORIGINAL_LANGUAGE_TOKEN.to_string(),
                "es-ES".to_string(),
                "en".to_string(),
            ],
            prefer_dual_audio: true,
            strict: false,
        }
    }
}

impl LanguagePreference {
    pub fn from_config(cfg: &LanguageConfig) -> Self {
        let mut preferred = normalize_language_list(&cfg.preferred);
        if preferred.is_empty() {
            preferred.push(ORIGINAL_LANGUAGE_TOKEN.to_string());
        }
        Self {
            preferred,
            prefer_dual_audio: cfg.prefer_dual_audio,
            strict: cfg.strict,
        }
    }

    pub fn includes_original(&self) -> bool {
        self.preferred.iter().any(|p| p == ORIGINAL_LANGUAGE_TOKEN)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaLanguageOverride {
    pub preferred: Option<Vec<String>>,
    pub prefer_dual_audio: Option<bool>,
    pub strict: Option<bool>,
}

impl MediaLanguageOverride {
    pub fn is_empty(&self) -> bool {
        self.preferred.is_none() && self.prefer_dual_audio.is_none() && self.strict.is_none()
    }

    pub fn from_db_columns(
        preferred_json: Option<&str>,
        prefer_dual_audio: Option<bool>,
        strict_languages: Option<bool>,
    ) -> Self {
        let preferred = preferred_json
            .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
            .map(|list| normalize_language_list(&list))
            .filter(|list| !list.is_empty());
        Self {
            preferred,
            prefer_dual_audio,
            strict: strict_languages,
        }
    }

    pub fn resolve(&self, global: &LanguageConfig) -> LanguagePreference {
        let base = LanguagePreference::from_config(global);
        LanguagePreference {
            preferred: self
                .preferred
                .as_ref()
                .map(|list| normalize_language_list(list))
                .filter(|list| !list.is_empty())
                .unwrap_or(base.preferred),
            prefer_dual_audio: self.prefer_dual_audio.unwrap_or(base.prefer_dual_audio),
            strict: self.strict.unwrap_or(base.strict),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DetectedAudio {
    pub languages: Vec<String>,
    pub is_dual: bool,
    pub is_multi: bool,
    pub is_dubbed: bool,
    pub is_vose: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LanguageScoreOutcome {
    pub score_delta: i32,
    pub reasons: Vec<String>,
    pub matched_language: Option<String>,
    pub rejected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MatchQuality {
    Exact,
    Broad,
}

static RE_YEAR_OR_EP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[\s._\-\(\[])((?:19|20)\d{2}|S\d{1,2}(?:E\d{1,3})?|\d{1,2}x\d{1,3})(?:$|[\s._\-\)\]])")
        .unwrap()
});

static RE_SUB_TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?iu)\b(vose|sub(?:s)?[\s.\-]?(?:esp|spa|es|eng|en|lat|castellano|español|espanol)|(?:esp|spa|eng|español|espanol)[\s.\-]?sub(?:s)?|subtitulado(?:s)?|subesp|engsub)\b",
    )
    .unwrap()
});

static RE_WEBDL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bweb[\s._\-]?dl\b").unwrap());

static RE_DUAL_PAIR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?iu)(?:^|[\s._\-\[\(])(esp|spa|cast|castellano|lat|latino|eng|ing|es|en|fr|de|it|jpn|jap|kor)[\+\/](esp|spa|cast|castellano|lat|latino|eng|ing|es|en|fr|de|it|jpn|jap|kor)(?:$|[\s._\-\]\)])",
    )
    .unwrap()
});

/// Normalizes a user/config language identifier into a canonical code.
pub fn normalize_language_code(raw: &str) -> Option<String> {
    let cleaned = raw.trim().replace('_', "-");
    if cleaned.is_empty() {
        return None;
    }
    let lower = cleaned.to_ascii_lowercase();
    let canonical = match lower.as_str() {
        "original" | "orig" | "vo" | "vose" => return Some(ORIGINAL_LANGUAGE_TOKEN.to_string()),
        "es-es" | "castellano" | "esp-es" | "spa-es" => "es-ES",
        "es-419" | "es-la" | "es-mx" | "es-ar" | "es-co" | "es-cl" | "latino" | "lat" => "es-419",
        "es" | "esp" | "spa" | "spanish" | "espanol" | "español" => "es",
        "en" | "en-us" | "en-gb" | "eng" | "english" | "ingles" | "inglés" => "en",
        "fr" | "fr-fr" | "fre" | "fra" | "french" | "truefrench" | "vff" | "vfi" | "francais"
        | "français" => "fr",
        "fr-ca" | "vfq" => "fr-CA",
        "de" | "de-de" | "ger" | "deu" | "german" | "deutsch" => "de",
        "it" | "it-it" | "ita" | "italian" | "italiano" => "it",
        "ja" | "jp" | "jpn" | "jap" | "japanese" => "ja",
        "ko" | "kr" | "kor" | "korean" => "ko",
        "pt-br" | "ptbr" | "por-br" | "dublado" => "pt-BR",
        "pt" | "pt-pt" | "por" | "portuguese" | "portugues" | "português" => "pt",
        "ca" | "cat" | "catalan" | "catala" | "català" => "ca",
        "ru" | "rus" | "russian" => "ru",
        "zh" | "zh-cn" | "zh-tw" | "zh-hk" | "chi" | "zho" | "chinese" | "mandarin"
        | "cantonese" => "zh",
        "hi" | "hin" | "hindi" => "hi",
        "pl" | "pol" | "polish" => "pl",
        "nl" | "nld" | "dut" | "dutch" => "nl",
        "sv" | "swe" | "swedish" => "sv",
        "no" | "nb" | "nn" | "nor" | "norwegian" => "no",
        "da" | "dan" | "danish" => "da",
        "tr" | "tur" | "turkish" => "tr",
        "ar" | "ara" | "arabic" => "ar",
        _ => {
            if let Some((lang, region)) = lower.split_once('-') {
                if lang.len() == 2
                    && lang.chars().all(|c| c.is_ascii_alphabetic())
                    && (region.len() == 2 || region.len() == 3)
                    && region.chars().all(|c| c.is_ascii_alphanumeric())
                {
                    return Some(format!("{lang}-{}", region.to_ascii_uppercase()));
                }
            } else if lower.len() == 2 && lower.chars().all(|c| c.is_ascii_alphabetic()) {
                return Some(lower);
            }
            return None;
        }
    };
    Some(canonical.to_string())
}

pub fn normalize_language_list(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in raw {
        if let Some(norm) = normalize_language_code(item)
            && !out.contains(&norm)
        {
            out.push(norm);
        }
    }
    out
}

/// Returns the ISO 639-1 base language component (e.g. `"es-ES"` -> `"es"`).
pub fn base_language(code: &str) -> &str {
    code.split('-').next().unwrap_or(code)
}

/// Short uppercase badge code for compact UI chips (e.g. `ES-ES`, `LAT`, `EN`, `JA`).
pub fn short_badge_code(code: &str) -> String {
    match code {
        "original" => "ORIG".to_string(),
        "es-ES" => "ES-ES".to_string(),
        "es-419" => "LAT".to_string(),
        other => other.to_ascii_uppercase(),
    }
}

/// Human-readable language label in the requested UI locale (`"es"` or `"en"`).
pub fn language_display_name(code: &str, ui_locale: &str) -> String {
    let es = ui_locale.starts_with("es");
    let label = match code {
        "original" => {
            if es {
                "Idioma original"
            } else {
                "Original language"
            }
        }
        "es-ES" => {
            if es {
                "Español (Castellano)"
            } else {
                "Spanish (Castellano)"
            }
        }
        "es-419" => {
            if es {
                "Español (Latino)"
            } else {
                "Spanish (Latino)"
            }
        }
        "es" => {
            if es {
                "Español (Cualquiera)"
            } else {
                "Spanish (Any)"
            }
        }
        "en" => {
            if es {
                "Inglés"
            } else {
                "English"
            }
        }
        "ja" => {
            if es {
                "Japonés"
            } else {
                "Japanese"
            }
        }
        "ko" => {
            if es {
                "Coreano"
            } else {
                "Korean"
            }
        }
        "fr" => {
            if es {
                "Francés"
            } else {
                "French"
            }
        }
        "fr-CA" => {
            if es {
                "Francés (Canadá)"
            } else {
                "French (Canada)"
            }
        }
        "de" => {
            if es {
                "Alemán"
            } else {
                "German"
            }
        }
        "it" => {
            if es {
                "Italiano"
            } else {
                "Italian"
            }
        }
        "pt-BR" => {
            if es {
                "Portugués (Brasil)"
            } else {
                "Portuguese (Brazil)"
            }
        }
        "pt" => {
            if es {
                "Portugués"
            } else {
                "Portuguese"
            }
        }
        "ca" => {
            if es {
                "Catalán"
            } else {
                "Catalan"
            }
        }
        "ru" => {
            if es {
                "Ruso"
            } else {
                "Russian"
            }
        }
        "zh" => {
            if es {
                "Chino"
            } else {
                "Chinese"
            }
        }
        "hi" => "Hindi",
        "pl" => {
            if es {
                "Polaco"
            } else {
                "Polish"
            }
        }
        "nl" => {
            if es {
                "Neerlandés"
            } else {
                "Dutch"
            }
        }
        "sv" => {
            if es {
                "Sueco"
            } else {
                "Swedish"
            }
        }
        "no" => {
            if es {
                "Noruego"
            } else {
                "Norwegian"
            }
        }
        "da" => {
            if es {
                "Danés"
            } else {
                "Danish"
            }
        }
        "tr" => {
            if es {
                "Turco"
            } else {
                "Turkish"
            }
        }
        "ar" => {
            if es {
                "Árabe"
            } else {
                "Arabic"
            }
        }
        other => return other.to_ascii_uppercase(),
    };
    label.to_string()
}

/// Formats an ordered preference list for display, annotating `"original"` with the known TMDB original language.
pub fn format_preference_summary(
    pref: &LanguagePreference,
    original_language: Option<&str>,
    ui_locale: &str,
) -> String {
    let norm_orig = original_language.and_then(normalize_language_code);
    pref.preferred
        .iter()
        .map(|code| {
            if code == ORIGINAL_LANGUAGE_TOKEN {
                match norm_orig.as_deref() {
                    Some(orig) => format!(
                        "{} ({})",
                        language_display_name(ORIGINAL_LANGUAGE_TOKEN, ui_locale),
                        language_display_name(orig, ui_locale)
                    ),
                    None => language_display_name(ORIGINAL_LANGUAGE_TOKEN, ui_locale),
                }
            } else {
                language_display_name(code, ui_locale)
            }
        })
        .collect::<Vec<_>>()
        .join(" → ")
}

/// Detects audio languages and dub/multi/VOSE flags from a torrent release title.
/// Pass the media's known titles (`&[title, original_title]`) so language words inside a
/// film's own name (e.g. *The French Dispatch*, *The Italian Job*) are never misclassified as dubs.
pub fn detect_release_audio(release_title: &str, media_titles: &[&str]) -> DetectedAudio {
    let scan_slice = strip_media_title_prefix(release_title, media_titles);
    let normalized_scan = scan_slice.replace('_', " ");

    let mut audio = DetectedAudio::default();

    // 1. Detect and strip subtitle-only markers (VOSE, SUB.ESP, ENG.SUB) so subtitle languages
    //    are not misclassified as audio dubs.
    if RE_SUB_TAG.is_match(&normalized_scan) {
        audio.is_vose = true;
    }
    let without_subs = RE_SUB_TAG.replace_all(&normalized_scan, " ");
    // Strip WEB-DL so "DL" is never mistaken for Dual Language.
    let cleaned = RE_WEBDL.replace_all(&without_subs, " ");
    let lower = cleaned.to_lowercase();

    // 2. Detect explicit dual pairs like ESP+ENG, Cast+Ing, ES+EN, LAT/ENG.
    for caps in RE_DUAL_PAIR.captures_iter(&lower) {
        audio.is_dual = true;
        if let Some(a) = caps.get(1).and_then(|m| map_pair_token(m.as_str())) {
            push_unique(&mut audio.languages, a);
        }
        if let Some(b) = caps.get(2).and_then(|m| map_pair_token(m.as_str())) {
            push_unique(&mut audio.languages, b);
        }
    }

    // 3. Detect multi / dual / dubbed markers.
    if has_any_token(&lower, &["multi", "multi-audio", "multiaudio", "multi-lang"]) {
        audio.is_multi = true;
    }
    if has_any_token(
        &lower,
        &[
            "dual",
            "dual-audio",
            "dualaudio",
            "dual audio",
            "dual-lang",
            "bilingual",
        ],
    ) {
        audio.is_dual = true;
    }
    if has_any_token(&lower, &["dub", "dubbed", "doblado", "dublado", "fandub"]) {
        audio.is_dubbed = true;
    }

    // 4. Detect Spanish regional variants first (Castellano vs Latino), then generic Spanish.
    let has_castellano = has_any_token(
        &lower,
        &[
            "castellano",
            "es-es",
            "esp-es",
            "spa-es",
            "spanish-spain",
            "spanish.spain",
        ],
    );
    let has_latino = has_any_token(
        &lower,
        &[
            "latino",
            "es-la",
            "es-mx",
            "es-419",
            "es-ar",
            "lat",
            "esp-lat",
            "spa-lat",
            "audio-latino",
            "audio.latino",
        ],
    );
    let has_generic_es = has_any_token(&lower, &["spanish", "español", "espanol", "esp", "spa"]);

    if has_castellano {
        push_unique(&mut audio.languages, "es-ES");
    }
    if has_latino {
        push_unique(&mut audio.languages, "es-419");
    }
    if has_generic_es && !has_castellano && !has_latino {
        push_unique(&mut audio.languages, "es");
    }

    // 5. Other explicit audio languages (avoiding ambiguous 2-letter English/Spanish words).
    if has_any_token(&lower, &["english", "ingles", "inglés", "eng"]) {
        push_unique(&mut audio.languages, "en");
    }
    if has_any_token(&lower, &["vfq", "fr-ca", "quebec"]) {
        push_unique(&mut audio.languages, "fr-CA");
    }
    if has_any_token(
        &lower,
        &[
            "truefrench",
            "french",
            "français",
            "francais",
            "vff",
            "vfi",
            "fre",
            "fra",
        ],
    ) {
        push_unique(&mut audio.languages, "fr");
    }
    if has_any_token(&lower, &["german", "deutsch", "ger", "deu"]) {
        push_unique(&mut audio.languages, "de");
    }
    if has_any_token(&lower, &["italian", "italiano", "ita"]) {
        push_unique(&mut audio.languages, "it");
    }
    if has_any_token(&lower, &["japanese", "jpn", "jap"]) {
        push_unique(&mut audio.languages, "ja");
    }
    if has_any_token(&lower, &["korean", "kor"]) {
        push_unique(&mut audio.languages, "ko");
    }
    if has_any_token(&lower, &["pt-br", "ptbr", "dublado", "brazilian"]) {
        push_unique(&mut audio.languages, "pt-BR");
    } else if has_any_token(&lower, &["portuguese", "portugues", "português", "pt-pt"]) {
        push_unique(&mut audio.languages, "pt");
    }
    if has_any_token(&lower, &["catalan", "catala", "català", "valenciano"]) {
        push_unique(&mut audio.languages, "ca");
    }
    if has_any_token(&lower, &["russian", "rus"]) {
        push_unique(&mut audio.languages, "ru");
    }
    if has_any_token(&lower, &["chinese", "mandarin", "cantonese", "chi", "zho"]) {
        push_unique(&mut audio.languages, "zh");
    }
    if has_any_token(&lower, &["hindi", "hin"]) {
        push_unique(&mut audio.languages, "hi");
    }
    if has_any_token(&lower, &["polish", "pol", "lektor"]) {
        push_unique(&mut audio.languages, "pl");
    }
    if has_any_token(&lower, &["dutch", "nld", "vlaams", "flemish"]) {
        push_unique(&mut audio.languages, "nl");
    }
    if has_any_token(&lower, &["swedish", "swe"]) {
        push_unique(&mut audio.languages, "sv");
    }
    if has_any_token(&lower, &["norwegian", "nor"]) {
        push_unique(&mut audio.languages, "no");
    }
    if has_any_token(&lower, &["danish", "dan"]) {
        push_unique(&mut audio.languages, "da");
    }
    if has_any_token(&lower, &["turkish", "tur"]) {
        push_unique(&mut audio.languages, "tr");
    }
    if has_any_token(&lower, &["arabic", "ara"]) {
        push_unique(&mut audio.languages, "ar");
    }

    if audio.languages.len() >= 2 {
        audio.is_dual = true;
    }

    audio
}

/// Scores a release's detected audio languages against the effective preference and TMDB original language.
pub fn score_release_language(
    detected: &DetectedAudio,
    original_language: Option<&str>,
    pref: &LanguagePreference,
) -> LanguageScoreOutcome {
    if pref.preferred.is_empty() {
        return LanguageScoreOutcome::default();
    }

    let norm_orig = original_language.and_then(normalize_language_code);
    let orig_rank = pref
        .preferred
        .iter()
        .position(|p| p == ORIGINAL_LANGUAGE_TOKEN);

    let mut outcome = LanguageScoreOutcome::default();

    // Case 1: Release explicitly lists one or more audio languages.
    if !detected.languages.is_empty() {
        let mut best_match: Option<(usize, MatchQuality, String)> = None;

        for (rank, target) in pref.preferred.iter().enumerate() {
            for det in &detected.languages {
                if let Some(quality) = match_detected_to_target(det, target, norm_orig.as_deref()) {
                    let is_better = match &best_match {
                        None => true,
                        Some((best_rank, best_q, _)) => {
                            rank < *best_rank
                                || (rank == *best_rank
                                    && quality == MatchQuality::Exact
                                    && *best_q == MatchQuality::Broad)
                        }
                    };
                    if is_better {
                        best_match = Some((rank, quality, det.clone()));
                    }
                }
            }
        }

        if let Some((rank, quality, matched_code)) = best_match {
            let mut bonus = rank_bonus(rank);
            if quality == MatchQuality::Broad {
                bonus -= 30;
            }
            outcome.score_delta += bonus;
            outcome.matched_language = Some(matched_code.clone());
            outcome
                .reasons
                .push(format!("+{bonus} lang:{matched_code}"));

            if pref.prefer_dual_audio
                && (detected.is_dual || detected.is_multi || detected.languages.len() >= 2)
            {
                let dual_bonus = 120;
                outcome.score_delta += dual_bonus;
                outcome
                    .reasons
                    .push(format!("+{dual_bonus} dual/multi-audio"));
            }
            return outcome;
        }

        // Release has explicit language tags, NONE of which match any preferred language.
        // If it's tagged MULTI (e.g. `MULTi.FRENCH` or `MULTi.TRUEFRENCH` — common on French trackers
        // where MULTI includes English/original + French):
        if detected.is_multi && orig_rank.is_some() {
            let rank = orig_rank.unwrap_or(0);
            let bonus = (rank_bonus(rank) - 60).max(60);
            outcome.score_delta += bonus;
            outcome.matched_language = norm_orig.clone().or_else(|| Some("original".to_string()));
            outcome.reasons.push(format!("+{bonus} multi-audio"));
            if pref.prefer_dual_audio {
                outcome.score_delta += 60;
                outcome.reasons.push("+60 prefer-multi".to_string());
            }
            return outcome;
        }

        // Explicitly wrong dub (e.g. FRENCH, GERMAN, RUS, or Latino when only Castellano/Original wanted)
        let wrong = detected.languages.join(",");
        outcome.score_delta -= 10000;
        outcome.rejected = true;
        outcome
            .reasons
            .push(format!("-10000 wrong-language({wrong})"));
        return outcome;
    }

    // Case 2: Release has NO explicit audio language tags (unmarked scene/P2P release, VOSE, or bare MULTI/DUAL).
    if detected.is_vose {
        if let Some(rank) = orig_rank {
            let bonus = rank_bonus(rank);
            outcome.score_delta += bonus;
            outcome.matched_language = norm_orig.or_else(|| Some("original".to_string()));
            outcome.reasons.push(format!("+{bonus} vose-original"));
            return outcome;
        }
        if pref.strict {
            outcome.score_delta -= 10000;
            outcome.rejected = true;
            outcome
                .reasons
                .push("-10000 missing-preferred-language".to_string());
        }
        return outcome;
    }

    if detected.is_multi || detected.is_dual {
        if let Some(rank) = orig_rank {
            let bonus = rank_bonus(rank);
            outcome.score_delta += bonus;
            outcome.matched_language = norm_orig.or_else(|| Some("original".to_string()));
            outcome.reasons.push(format!("+{bonus} multi/dual-original"));
            if pref.prefer_dual_audio {
                outcome.score_delta += 100;
                outcome.reasons.push("+100 dual/multi-audio".to_string());
            }
            return outcome;
        }
        if pref.prefer_dual_audio && !pref.strict {
            outcome.score_delta += 80;
            outcome.reasons.push("+80 dual/multi-audio".to_string());
            return outcome;
        }
        if pref.strict {
            outcome.score_delta -= 10000;
            outcome.rejected = true;
            outcome
                .reasons
                .push("-10000 missing-preferred-language".to_string());
        }
        return outcome;
    }

    // Plain unmarked release (e.g. `Dune.Part.Two.2024.1080p.BluRay.x265-GROUP`):
    // In torrent naming, unmarked releases carry the original audio track (unless tagged DUBBED).
    if detected.is_dubbed {
        if pref.strict {
            outcome.score_delta -= 10000;
            outcome.rejected = true;
            outcome.reasons.push("-10000 unspecified-dub".to_string());
        } else {
            outcome.score_delta -= 200;
            outcome.reasons.push("-200 unspecified-dub".to_string());
        }
        return outcome;
    }

    if let Some(rank) = orig_rank {
        let bonus = rank_bonus(rank);
        outcome.score_delta += bonus;
        let orig_label = norm_orig
            .as_deref()
            .unwrap_or(ORIGINAL_LANGUAGE_TOKEN)
            .to_string();
        outcome.matched_language = Some(orig_label.clone());
        outcome
            .reasons
            .push(format!("+{bonus} lang:original({orig_label})"));
    } else if pref.strict {
        outcome.score_delta -= 10000;
        outcome.rejected = true;
        outcome
            .reasons
            .push("-10000 missing-preferred-language".to_string());
    }
    // Non-strict mode when "original" is not in preferred: allow unmarked release with 0 bonus
    // as a graceful fallback when no explicit dub release exists.

    outcome
}

fn rank_bonus(rank: usize) -> i32 {
    (350 - (rank.min(5) as i32) * 60).max(50)
}

fn match_detected_to_target(
    detected: &str,
    target: &str,
    original_language: Option<&str>,
) -> Option<MatchQuality> {
    if target == ORIGINAL_LANGUAGE_TOKEN {
        let orig = original_language?;
        if detected.eq_ignore_ascii_case(orig) || base_language(detected) == base_language(orig) {
            return Some(MatchQuality::Exact);
        }
        return None;
    }

    if detected.eq_ignore_ascii_case(target) {
        return Some(MatchQuality::Exact);
    }

    // Generic base target (e.g. "es", "pt", "fr") accepts regional variants equally.
    if !target.contains('-') && base_language(detected).eq_ignore_ascii_case(target) {
        return Some(MatchQuality::Exact);
    }

    // Regional target (e.g. "es-ES" or "es-419") accepts generic base tag ("es") as Broad match,
    // while keeping explicit conflicting regions ("es-419" vs "es-ES") distinct!
    if target.contains('-') && !detected.contains('-') && base_language(target).eq_ignore_ascii_case(detected) {
        return Some(MatchQuality::Broad);
    }

    None
}

fn map_pair_token(token: &str) -> Option<&'static str> {
    match token {
        "cast" | "castellano" => Some("es-ES"),
        "lat" | "latino" => Some("es-419"),
        "esp" | "spa" | "es" => Some("es"),
        "eng" | "ing" | "en" => Some("en"),
        "fr" => Some("fr"),
        "de" => Some("de"),
        "it" => Some("it"),
        "jpn" | "jap" => Some("ja"),
        "kor" => Some("ko"),
        _ => None,
    }
}

fn strip_media_title_prefix<'a>(release_title: &'a str, media_titles: &[&str]) -> &'a str {
    // If there's a clear year or SxxExx marker after the title, scan from that marker onwards
    // so title words like "The French Dispatch" or "The Italian Job" aren't scanned as audio tags.
    if let Some(m) = RE_YEAR_OR_EP.find(release_title)
        && m.start() > 0
    {
        return &release_title[m.start()..];
    }

    // Otherwise, if the release starts with one of the media titles (ignoring punctuation/case),
    // skip that matching prefix length.
    let rel_lower = release_title.to_lowercase();
    for &t in media_titles {
        let trimmed = t.trim();
        if trimmed.is_empty() {
            continue;
        }
        let title_words: Vec<String> = trimmed
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect();
        if title_words.is_empty() {
            continue;
        }
        // Walk release_title matching each title word sequentially from the start.
        let mut cursor = 0usize;
        let mut matched_all = true;
        for word in &title_words {
            let rest = &rel_lower[cursor..];
            let skip = rest
                .find(|c: char| c.is_alphanumeric())
                .unwrap_or(rest.len());
            cursor += skip;
            if rel_lower[cursor..].starts_with(word.as_str()) {
                cursor += word.len();
            } else {
                matched_all = false;
                break;
            }
        }
        if matched_all && cursor <= release_title.len() && release_title.is_char_boundary(cursor) {
            return &release_title[cursor..];
        }
    }

    release_title
}

fn push_unique(list: &mut Vec<String>, code: &str) {
    if !list.iter().any(|existing| existing == code) {
        list.push(code.to_string());
    }
}

fn has_any_token(haystack_lower: &str, tokens: &[&str]) -> bool {
    tokens.iter().any(|t| has_token(haystack_lower, t))
}

fn has_token(haystack_lower: &str, token_lower: &str) -> bool {
    if token_lower.is_empty() {
        return false;
    }
    let mut start = 0usize;
    while let Some(pos) = haystack_lower[start..].find(token_lower) {
        let abs = start + pos;
        let before_ok = haystack_lower[..abs]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after_idx = abs + token_lower.len();
        let after_ok = haystack_lower[after_idx..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        let step = haystack_lower[abs..]
            .chars()
            .next()
            .map_or(1, char::len_utf8);
        start = abs + step;
    }
    false
}
