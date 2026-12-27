use std::collections::{HashMap, HashSet};

use tracing::debug;

use crate::db::{media, requests};
use crate::integrations::tmdb::{MediaKind, MediaSummary, TmdbClient};
use crate::state::AppState;

pub const MAX_SEEDS_PER_KIND: usize = 8;
const RECENT_SEED_SLOTS: usize = 5;
pub const DEFAULT_RECOMMENDATION_LIMIT: usize = 18;

#[derive(Debug, Clone)]
pub struct RecommendationSeed {
    pub tmdb_id: i64,
    pub title: String,
    pub weight: f64,
}

#[derive(Debug, Clone)]
pub struct RecommendedItem {
    pub summary: MediaSummary,
    pub matched_seeds: Vec<String>,
    pub score: f64,
}

#[derive(Debug, Clone, Default)]
pub struct CollectionRecommendations {
    pub movies: Vec<RecommendedItem>,
    pub tv: Vec<RecommendedItem>,
    pub movie_seed_count: usize,
    pub tv_seed_count: usize,
    pub movie_library_count: usize,
    pub tv_library_count: usize,
    pub error: Option<String>,
}

impl CollectionRecommendations {
    pub fn is_empty_library(&self) -> bool {
        self.movie_library_count == 0 && self.tv_library_count == 0
    }
}

fn seed_tier_and_weight(is_available: bool, is_user_requested: bool) -> (u8, f64) {
    match (is_available, is_user_requested) {
        (true, true) => (3, 1.35),
        (true, false) => (2, 1.20),
        (false, true) => (1, 1.15),
        (false, false) => (0, 1.00),
    }
}

/// Picks up to `max_seeds` items from a priority-ordered list, keeping the top
/// recent/high-priority items while also sampling evenly across older entries so
/// recommendations reflect the breadth of the collection rather than only the newest additions.
pub fn select_diverse_seeds(
    ranked: Vec<RecommendationSeed>,
    max_seeds: usize,
) -> Vec<RecommendationSeed> {
    if max_seeds == 0 || ranked.len() <= max_seeds {
        return ranked;
    }

    let head_count = RECENT_SEED_SLOTS.min(max_seeds);
    let mut selected = Vec::with_capacity(max_seeds);
    let mut iter = ranked.into_iter();
    for _ in 0..head_count {
        if let Some(item) = iter.next() {
            selected.push(item);
        }
    }

    let tail: Vec<RecommendationSeed> = iter.collect();
    let remaining = max_seeds.saturating_sub(selected.len());
    if remaining == 0 || tail.is_empty() {
        return selected;
    }

    let tail_len = tail.len();
    for slot in 0..remaining {
        let idx = if remaining == 1 {
            tail_len / 2
        } else {
            (slot * (tail_len - 1)) / (remaining - 1)
        };
        if let Some(seed) = tail.get(idx) {
            selected.push(seed.clone());
        }
    }

    selected
}

/// Computes normalized shares (0.0..=1.0) of original languages across a library collection.
pub fn compute_language_shares<'a>(
    languages: impl Iterator<Item = Option<&'a str>>,
) -> HashMap<String, f64> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut total: usize = 0;

    for raw in languages.flatten() {
        let norm = raw.trim().to_ascii_lowercase();
        if norm.is_empty() {
            continue;
        }
        *counts.entry(norm).or_insert(0) += 1;
        total += 1;
    }

    if total == 0 {
        return HashMap::new();
    }

    let denom = total as f64;
    counts
        .into_iter()
        .map(|(lang, count)| (lang, count as f64 / denom))
        .collect()
}

struct CandidateAccumulator {
    summary: MediaSummary,
    base_score: f64,
    seed_hits: Vec<(f64, String)>,
    seen_seeds: HashSet<i64>,
}

/// Aggregates TMDB recommendation lists from multiple library seeds into a single
/// taste-ranked discovery list, excluding any title already present in `owned_ids`.
pub fn rank_recommendations(
    seeds: &[RecommendationSeed],
    seed_candidates: &[(i64, Vec<MediaSummary>)],
    owned_ids: &HashSet<i64>,
    language_shares: &HashMap<String, f64>,
    limit: usize,
) -> Vec<RecommendedItem> {
    if limit == 0 || seeds.is_empty() || seed_candidates.is_empty() {
        return Vec::new();
    }

    let seed_map: HashMap<i64, &RecommendationSeed> =
        seeds.iter().map(|s| (s.tmdb_id, s)).collect();

    // Infer dominant genre clusters from genres recurring across distinct library seeds.
    let mut genre_seed_sets: HashMap<i64, HashSet<i64>> = HashMap::new();
    let mut active_seeds: usize = 0;
    for (seed_id, candidates) in seed_candidates {
        if !candidates.is_empty() {
            active_seeds += 1;
        }
        for item in candidates {
            if owned_ids.contains(&item.tmdb_id) {
                continue;
            }
            for &gid in &item.genre_ids {
                genre_seed_sets.entry(gid).or_default().insert(*seed_id);
            }
        }
    }

    let active_denom = active_seeds.max(1) as f64;
    let genre_affinity: HashMap<i64, f64> = genre_seed_sets
        .into_iter()
        .filter(|(_, seed_set)| seed_set.len() >= 2)
        .map(|(gid, seed_set)| (gid, seed_set.len() as f64 / active_denom))
        .collect();

    let mut acc: HashMap<i64, CandidateAccumulator> = HashMap::new();

    for (seed_id, candidates) in seed_candidates {
        let Some(seed) = seed_map.get(seed_id) else {
            continue;
        };

        for (pos, item) in candidates.iter().enumerate() {
            if owned_ids.contains(&item.tmdb_id) {
                continue;
            }
            let pos_weight = (20usize.saturating_sub(pos.min(19))) as f64 * 0.9;
            let contribution = seed.weight * (24.0 + pos_weight);

            let entry = acc
                .entry(item.tmdb_id)
                .or_insert_with(|| CandidateAccumulator {
                    summary: item.clone(),
                    base_score: 0.0,
                    seed_hits: Vec::new(),
                    seen_seeds: HashSet::new(),
                });

            if entry.seen_seeds.insert(*seed_id) {
                entry.base_score += contribution;
                entry.seed_hits.push((contribution, seed.title.clone()));
            }
            // Prefer keeping richer metadata if an earlier seed omitted poster/backdrop/genres.
            if entry.summary.poster_path.is_none() && item.poster_path.is_some() {
                entry.summary.poster_path = item.poster_path.clone();
            }
            if entry.summary.backdrop_path.is_none() && item.backdrop_path.is_some() {
                entry.summary.backdrop_path = item.backdrop_path.clone();
            }
            if entry.summary.genre_ids.is_empty() && !item.genre_ids.is_empty() {
                entry.summary.genre_ids = item.genre_ids.clone();
            }
        }
    }

    let mut ranked: Vec<RecommendedItem> = acc
        .into_values()
        .map(|mut cand| {
            cand.seed_hits
                .sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            let matched_seeds: Vec<String> =
                cand.seed_hits.into_iter().map(|(_, title)| title).collect();

            let consensus_bonus = if matched_seeds.len() > 1 {
                (matched_seeds.len() - 1) as f64 * 22.0
            } else {
                0.0
            };

            let vote = cand.summary.vote_average;
            let rating_bonus = if vote >= 5.5 {
                (vote - 5.0) * 3.5
            } else if vote > 0.0 {
                -(5.5 - vote) * 4.0
            } else {
                0.0
            };

            let lang_bonus = cand
                .summary
                .original_language
                .as_deref()
                .map(|l| l.trim().to_ascii_lowercase())
                .and_then(|l| language_shares.get(&l).copied())
                .map_or(0.0, |share| share * 10.0);

            let genre_bonus = if !cand.summary.genre_ids.is_empty() && !genre_affinity.is_empty() {
                let sum: f64 = cand
                    .summary
                    .genre_ids
                    .iter()
                    .filter_map(|gid| genre_affinity.get(gid).copied())
                    .sum();
                let avg = sum / cand.summary.genre_ids.len() as f64;
                (avg * 14.0).min(12.0)
            } else {
                0.0
            };

            let total_score =
                cand.base_score + consensus_bonus + rating_bonus + lang_bonus + genre_bonus;

            RecommendedItem {
                summary: cand.summary,
                matched_seeds,
                score: total_score,
            }
        })
        .collect();

    ranked.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| b.matched_seeds.len().cmp(&a.matched_seeds.len()))
            .then_with(|| b.summary.vote_average.total_cmp(&a.summary.vote_average))
            .then_with(|| a.summary.tmdb_id.cmp(&b.summary.tmdb_id))
    });
    ranked.truncate(limit);
    ranked
}

async fn fetch_seed_recommendations(
    tmdb: TmdbClient,
    kind: MediaKind,
    tmdb_id: i64,
) -> (i64, anyhow::Result<Vec<MediaSummary>>) {
    let primary = match kind {
        MediaKind::Movie => tmdb.movie_recommendations(tmdb_id).await,
        MediaKind::Tv => tmdb.tv_recommendations(tmdb_id).await,
    };

    match primary {
        Ok(items) if !items.is_empty() => (tmdb_id, Ok(items)),
        Ok(_) => {
            let fallback = match kind {
                MediaKind::Movie => tmdb.movie_similar(tmdb_id).await,
                MediaKind::Tv => tmdb.tv_similar(tmdb_id).await,
            };
            (tmdb_id, fallback)
        }
        Err(err) => (tmdb_id, Err(err)),
    }
}

async fn fetch_kind_candidates(
    tmdb: &TmdbClient,
    kind: MediaKind,
    seeds: &[RecommendationSeed],
) -> (Vec<(i64, Vec<MediaSummary>)>, Option<String>, usize) {
    let mut handles = Vec::with_capacity(seeds.len());
    for seed in seeds {
        let client = tmdb.clone();
        let seed_kind = kind.clone();
        let seed_id = seed.tmdb_id;
        handles.push(tokio::spawn(async move {
            fetch_seed_recommendations(client, seed_kind, seed_id).await
        }));
    }

    let mut results = Vec::new();
    let mut first_error = None;
    let mut successes = 0usize;

    for handle in handles {
        match handle.await {
            Ok((seed_id, Ok(items))) => {
                successes += 1;
                results.push((seed_id, items));
            }
            Ok((seed_id, Err(err))) => {
                debug!(
                    seed_id,
                    kind = kind.as_str(),
                    error = %err,
                    "Skipping failed TMDB recommendation seed"
                );
                if first_error.is_none() {
                    first_error = Some(err.to_string());
                }
            }
            Err(join_err) => {
                if first_error.is_none() {
                    first_error = Some(join_err.to_string());
                }
            }
        }
    }

    (results, first_error, successes)
}

/// Infers personalized movie and TV discovery recommendations from the local
/// library collection and the signed-in user's request history.
pub async fn infer_collection_recommendations(
    state: &AppState,
    user_id: i64,
    limit: usize,
) -> CollectionRecommendations {
    let (movies_res, shows_res, user_reqs_res) = tokio::join!(
        media::list_movies(&state.db, None),
        media::list_tv_shows(&state.db, None),
        requests::list_requested_tmdb_ids_for_user(&state.db, user_id),
    );

    let local_movies = movies_res.unwrap_or_default();
    let local_shows = shows_res.unwrap_or_default();
    let (user_movie_ids, user_tv_ids) = user_reqs_res.unwrap_or_default();

    let movie_library_count = local_movies.len();
    let tv_library_count = local_shows.len();

    if (movie_library_count == 0 && tv_library_count == 0) || !state.tmdb.is_configured() {
        return CollectionRecommendations {
            movie_library_count,
            tv_library_count,
            ..Default::default()
        };
    }

    let owned_movie_ids: HashSet<i64> = local_movies.iter().map(|m| m.tmdb_id).collect();
    let owned_tv_ids: HashSet<i64> = local_shows.iter().map(|t| t.tmdb_id).collect();

    let movie_lang_shares =
        compute_language_shares(local_movies.iter().map(|m| m.original_language.as_deref()));
    let tv_lang_shares =
        compute_language_shares(local_shows.iter().map(|t| t.original_language.as_deref()));

    let mut ranked_movie_seeds: Vec<(u8, RecommendationSeed)> = local_movies
        .iter()
        .map(|m| {
            let (tier, weight) =
                seed_tier_and_weight(m.status == "available", user_movie_ids.contains(&m.tmdb_id));
            (
                tier,
                RecommendationSeed {
                    tmdb_id: m.tmdb_id,
                    title: m.title.clone(),
                    weight,
                },
            )
        })
        .collect();
    // Stable sort preserves `updated_at DESC` ordering from SQLite within each tier.
    ranked_movie_seeds.sort_by_key(|a| std::cmp::Reverse(a.0));
    let movie_seeds = select_diverse_seeds(
        ranked_movie_seeds.into_iter().map(|(_, s)| s).collect(),
        MAX_SEEDS_PER_KIND,
    );

    let mut ranked_tv_seeds: Vec<(u8, RecommendationSeed)> = local_shows
        .iter()
        .map(|t| {
            let (tier, weight) = seed_tier_and_weight(
                matches!(t.status.as_str(), "available" | "partial"),
                user_tv_ids.contains(&t.tmdb_id),
            );
            (
                tier,
                RecommendationSeed {
                    tmdb_id: t.tmdb_id,
                    title: t.title.clone(),
                    weight,
                },
            )
        })
        .collect();
    ranked_tv_seeds.sort_by_key(|a| std::cmp::Reverse(a.0));
    let tv_seeds = select_diverse_seeds(
        ranked_tv_seeds.into_iter().map(|(_, s)| s).collect(),
        MAX_SEEDS_PER_KIND,
    );

    let ((movie_raw, movie_err, movie_ok), (tv_raw, tv_err, tv_ok)) = tokio::join!(
        fetch_kind_candidates(&state.tmdb, MediaKind::Movie, &movie_seeds),
        fetch_kind_candidates(&state.tmdb, MediaKind::Tv, &tv_seeds),
    );

    let total_attempted = movie_seeds.len() + tv_seeds.len();
    let total_ok = movie_ok + tv_ok;
    let error = if total_attempted > 0 && total_ok == 0 {
        movie_err.or(tv_err)
    } else {
        None
    };

    let movies = rank_recommendations(
        &movie_seeds,
        &movie_raw,
        &owned_movie_ids,
        &movie_lang_shares,
        limit,
    );
    let tv = rank_recommendations(&tv_seeds, &tv_raw, &owned_tv_ids, &tv_lang_shares, limit);

    CollectionRecommendations {
        movies,
        tv,
        movie_seed_count: movie_seeds.len(),
        tv_seed_count: tv_seeds.len(),
        movie_library_count,
        tv_library_count,
        error,
    }
}
