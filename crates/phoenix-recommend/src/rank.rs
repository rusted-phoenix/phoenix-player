//! Scores catalog candidates against a [`TasteProfile`] and orders them.
//!
//! | Signal | Weight |
//! |---|---|
//! | Genre fit (lift-adjusted preference of the candidate's genres) | 3.0 |
//! | Genre-pair fit (sub-genre, e.g. Sci-Fi + Thriller) | 1.5 |
//! | Nearest liked title (item-to-item: genres, maker, cast, writer, franchise, themes) | 3.0 |
//! | Theme fit (the user's favourite themes: vampires, heists, time travel…) | 2.0 |
//! | Favourite director/creator | 2.0 |
//! | Favourite actors | 1.2 |
//! | Favourite writers (non-makers) | 0.6 |
//! | Release era fit (Gaussian around the user's mean year) | 0.8 |
//! | IMDb rating vs the user's own quality bar (unrated −0.8; < 5 never recommended) | 1.0 |
//! | Popularity (log-normalised within the pool) | 0.6 |
//! | Country fit | 0.4 |
//!
//! Formats the user doesn't watch are damped (animation × 0.35 when < 10 % of
//! their engagement, documentaries × 0.25 when < 10 %). Titles already watched,
//! in progress, or favorited are never recommended. Finally an MMR-style pass
//! trades a little score for variety across sub-genres, directors and franchises.

use crate::taste::{LikeOrigin, LikedTitle, TasteProfile, key};
use phoenix_catalog::{
    TitleProfile, franchise_stem, genre_similarity_sets, is_concept_key, same_franchise,
};
use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};

/// Why a title was recommended (shown under the poster).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// Close to a title the user actually watched.
    BecauseYouWatched(String),
    /// Close to a title the user favorited (without watching yet).
    BecauseYouLiked(String),
    /// By a director/creator the user keeps watching.
    From(String),
    /// Stars an actor the user keeps watching.
    Starring(String),
    /// Matches the user's favourite genres (best first, at most 2).
    Genres(Vec<String>),
}

impl Reason {
    /// Short label for the UI ("Because you watched Dune").
    pub fn label(&self) -> String {
        match self {
            Self::BecauseYouWatched(t) => format!("Because you watched {t}"),
            Self::BecauseYouLiked(t) => format!("Because you liked {t}"),
            Self::From(p) => format!("From {p}"),
            Self::Starring(p) => format!("With {p}"),
            Self::Genres(g) => g.join(" · "),
        }
    }
}

/// A scored candidate.
#[derive(Debug, Clone)]
pub struct Scored<T> {
    /// Total score (higher = better fit).
    pub score: f32,
    /// Explanation.
    pub reason: Reason,
    /// The candidate's metadata.
    pub profile: TitleProfile,
    /// Payload.
    pub item: T,
}

fn saturate(x: f32, scale: f32) -> f32 {
    if x <= 0.0 {
        0.0
    } else {
        1.0 - (-x / scale).exp()
    }
}

fn valid_rating(r: Option<f32>) -> Option<f32> {
    r.filter(|v| v.is_finite() && (0.0..=10.0).contains(v))
}

fn valid_year(y: Option<u16>) -> Option<u16> {
    y.filter(|v| (1880..=2100).contains(v))
}

fn makers(p: &TitleProfile) -> &[String] {
    if p.directors.is_empty() {
        &p.writers
    } else {
        &p.directors
    }
}

/// Pre-lowercased sets for a title so item-to-item similarity and MMR run
/// without rebuilding `HashSet<String>`s on every pairwise comparison.
struct NormalizedProfile {
    genres: HashSet<String>,
    makers: HashSet<String>,
    writers: HashSet<String>,
    cast: HashSet<String>,
    stem: String,
    themes: HashSet<String>,
    is_animation: bool,
    is_documentary: bool,
}

impl NormalizedProfile {
    fn from_profile(p: &TitleProfile) -> Self {
        let norm_set = |items: &[String]| -> HashSet<String> {
            items
                .iter()
                .map(|s| key(s))
                .filter(|s| !s.is_empty())
                .collect()
        };
        let genres = norm_set(&p.genres);
        let maker_set = norm_set(makers(p));
        let writers = norm_set(&p.writers)
            .into_iter()
            .filter(|w| !maker_set.contains(w))
            .collect();
        let is_animation = genres.contains("animation");
        let is_documentary = genres.contains("documentary");
        Self {
            genres,
            makers: maker_set,
            writers,
            cast: norm_set(&p.cast),
            stem: franchise_stem(&p.title),
            themes: p.themes.iter().filter(|t| !t.is_empty()).cloned().collect(),
            is_animation,
            is_documentary,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ItemSim {
    total: f32,
    genre: f32,
    has_link: bool,
    same_franchise: bool,
}

/// Content similarity of two pre-normalized titles: genres, same maker,
/// shared cast/writer, franchise, with format-mismatch damping.
fn item_similarity_norm(a: &NormalizedProfile, b: &NormalizedProfile) -> ItemSim {
    let genre = genre_similarity_sets(&a.genres, &b.genres);
    let mut s = 0.52 * genre;
    let same_maker = !a.makers.is_disjoint(&b.makers);
    if same_maker {
        s += 0.28;
    }
    let shared_cast = a.cast.intersection(&b.cast).count().min(3);
    #[allow(clippy::cast_precision_loss)]
    {
        s += 0.09 * shared_cast as f32;
    }
    let shared_writer = !a.writers.is_disjoint(&b.writers);
    if shared_writer {
        s += 0.10;
    }
    let franchise = genre > 0.0 && same_franchise(&a.stem, &b.stem);
    if franchise {
        s += 0.25;
    }
    // Shared themes: a curated concept counts 1, a niche Wikidata id ½.
    let shared_theme: f32 = a
        .themes
        .intersection(&b.themes)
        .map(|t| if is_concept_key(t) { 1.0 } else { 0.5 })
        .sum::<f32>()
        .min(1.0);
    s += 0.30 * shared_theme;
    let theme_link = shared_theme >= 1.0;
    if a.is_animation != b.is_animation {
        s *= 0.30;
    }
    if a.is_documentary != b.is_documentary {
        s *= 0.25;
    }
    ItemSim {
        total: s,
        genre,
        has_link: same_maker || shared_cast > 0 || shared_writer || franchise || theme_link,
        same_franchise: franchise,
    }
}

fn title_reason(liked: &LikedTitle) -> Reason {
    match liked.origin {
        LikeOrigin::Watched => Reason::BecauseYouWatched(liked.title.clone()),
        LikeOrigin::Favorited => Reason::BecauseYouLiked(liked.title.clone()),
    }
}

fn best_in<'a>(keys: &'a HashSet<String>, map: &HashMap<String, f32>) -> Option<(&'a str, f32)> {
    keys.iter()
        .filter_map(|k| {
            let w = map.get(k).copied().unwrap_or(0.0);
            (w > 0.0).then_some((k.as_str(), w))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(a.0)))
}

struct RankedCandidate<P, T> {
    score: f32,
    reason: Reason,
    profile: P,
    item: T,
    norm: NormalizedProfile,
    /// When `reason` is a genre-only title match (no shared person/franchise),
    /// holds the fallback reason (`From` / `Starring` / `Genres`) so a single
    /// anchor can't repeat the same genre-only subtitle down the whole rail.
    genre_only_anchor: Option<(String, Reason)>,
    max_sim: f32,
    same_maker: u32,
    same_franchise: u32,
}

/// Scores one candidate; `None` if it must not be recommended.
fn score_one<P: Borrow<TitleProfile>, T>(
    taste: &TasteProfile,
    liked_norms: &[NormalizedProfile],
    profile: P,
    item: T,
    max_pop: f64,
    log_max_pop: f64,
) -> Option<RankedCandidate<P, T>> {
    let p = profile.borrow();
    if taste.seen.contains(&p.imdb_id) || p.genres.is_empty() {
        return None;
    }
    let rating = valid_rating(p.rating);
    // A personal pick is never a bad film, however well it fits.
    if rating.is_some_and(|r| r < 5.0) {
        return None;
    }

    let norm = NormalizedProfile::from_profile(p);
    if norm.genres.is_empty() {
        return None;
    }

    #[allow(clippy::cast_precision_loss)]
    let genre_fit = norm
        .genres
        .iter()
        .map(|g| taste.genres.get(g).copied().unwrap_or(0.0))
        .sum::<f32>()
        / (norm.genres.len() as f32).sqrt();
    let genre_fit = genre_fit.clamp(-1.0, 1.5);

    let mut sorted: Vec<&str> = norm.genres.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    let mut best_pair_1 = f32::NEG_INFINITY;
    let mut best_pair_2 = f32::NEG_INFINITY;
    let mut pair_hits = 0usize;
    let mut pair_buf = String::new();
    for (i, &a) in sorted.iter().enumerate() {
        for &b in &sorted[i + 1..] {
            pair_buf.clear();
            pair_buf.push_str(a);
            pair_buf.push('|');
            pair_buf.push_str(b);
            if let Some(&w) = taste.genre_pairs.get(&pair_buf) {
                pair_hits += 1;
                if w > best_pair_1 {
                    best_pair_2 = best_pair_1;
                    best_pair_1 = w;
                } else if w > best_pair_2 {
                    best_pair_2 = w;
                }
            }
        }
    }
    let pair_fit = match pair_hits {
        0 => 0.0,
        1 => best_pair_1,
        _ => (best_pair_1 + best_pair_2) * 0.5,
    };

    let maker_sum: f32 = norm
        .makers
        .iter()
        .map(|k| taste.makers.get(k).copied().unwrap_or(0.0))
        .sum();
    let cast_sum: f32 = norm
        .cast
        .iter()
        .map(|k| taste.cast.get(k).copied().unwrap_or(0.0))
        .sum();
    let writer_sum: f32 = norm
        .writers
        .iter()
        .map(|k| taste.writers.get(k).copied().unwrap_or(0.0))
        .sum();
    let theme_sum: f32 = norm
        .themes
        .iter()
        .map(|k| taste.themes.get(k).copied().unwrap_or(0.0))
        .sum();
    let theme_fit = saturate(theme_sum, 0.35);
    let maker_fit = saturate(maker_sum, 2.0);
    let cast_fit = saturate(cast_sum, 2.0);
    let writer_fit = saturate(writer_sum, 2.0);

    let max_liked = taste.liked.first().map_or(1.0, |l| l.weight.max(1e-3));
    let nearest = taste
        .liked
        .iter()
        .zip(liked_norms.iter())
        .map(|(l, l_norm)| {
            let sim = item_similarity_norm(l_norm, &norm);
            (sim.total * (l.weight / max_liked).sqrt(), sim, l)
        })
        .max_by(|a, b| a.0.total_cmp(&b.0));
    let neighbor_fit = nearest.as_ref().map_or(0.0, |n| n.0);

    let year = valid_year(p.year);
    let era_fit = match (taste.year_mean, year) {
        (Some(mean), Some(y)) => {
            let z = (f32::from(y) - mean) / (1.5 * taste.year_std);
            (-(z * z)).exp()
        }
        _ => 0.4,
    };
    let quality = match rating {
        None => -0.8,
        Some(r) => match taste.quality_bar {
            Some(bar) => ((r - (bar - 0.7)) / 1.5).clamp(-1.5, 1.0),
            None => ((r - 6.5) / 2.0).clamp(-1.0, 1.0),
        },
    };
    let pop_fit = match p.popularity {
        Some(pop) if pop.is_finite() && pop > 0.0 && max_pop > 0.0 => {
            #[allow(clippy::cast_possible_truncation)]
            let v = ((1.0 + pop).ln() / log_max_pop) as f32;
            v.clamp(0.0, 1.0)
        }
        _ => 0.0,
    };
    let country_fit = p
        .countries
        .iter()
        .map(|c| taste.countries.get(&key(c)).copied().unwrap_or(0.0))
        .fold(0.0_f32, f32::max);

    let mut score = 3.0 * genre_fit
        + 1.5 * pair_fit
        + 3.0 * neighbor_fit
        + 2.0 * theme_fit
        + 2.0 * maker_fit
        + 1.2 * cast_fit
        + 0.6 * writer_fit
        + 0.8 * era_fit
        + 1.0 * quality
        + 0.6 * pop_fit
        + 0.4 * country_fit;

    let mut factor = 1.0;
    if norm.is_animation && taste.animation_share < 0.1 {
        factor *= 0.35;
    }
    if norm.is_documentary && taste.documentary_share < 0.1 {
        factor *= 0.25;
    }
    if score > 0.0 {
        score *= factor;
    } else {
        score -= 1.0 - factor;
    }
    if !score.is_finite() || score <= 1.0 {
        return None;
    }

    let genre_reason = || {
        let mut seen_g: HashSet<String> = HashSet::new();
        let mut gs: Vec<(&str, f32)> = Vec::new();
        for g in &p.genres {
            let k = key(g);
            if k.is_empty() || !seen_g.insert(k.clone()) {
                continue;
            }
            let w = taste.genres.get(&k).copied().unwrap_or(0.0);
            if w > 0.0 {
                gs.push((g.trim(), w));
            }
        }
        gs.sort_by(|a, b| b.1.total_cmp(&a.1));
        let labels: Vec<String> = if gs.is_empty() {
            let mut dedup: HashSet<String> = HashSet::new();
            p.genres
                .iter()
                .filter(|g| {
                    let k = key(g);
                    !k.is_empty() && dedup.insert(k)
                })
                .take(2)
                .map(|g| g.trim().to_owned())
                .collect()
        } else {
            gs.into_iter().take(2).map(|(g, _)| g.to_owned()).collect()
        };
        Reason::Genres(labels)
    };
    let person_or_genre_reason = || {
        if let Some((k, _)) = best_in(&norm.makers, &taste.makers).filter(|_| maker_fit >= 0.40) {
            Reason::From(taste.display(k))
        } else if let Some((k, _)) = best_in(&norm.cast, &taste.cast).filter(|_| cast_fit >= 0.40) {
            Reason::Starring(taste.display(k))
        } else {
            genre_reason()
        }
    };

    // Pick the most truthful and informative explanation:
    // 1. Repeat favorite director/creator wins for non-franchise picks so a
    //    maker you follow across multiple films says "From <director>".
    // 2. Direct close match to an actually watched or favorited title (shared
    //    person/franchise with solid similarity, or tight >= 80 % genre match
    //    within a 30-year era window).
    // 3. Favorite director/creator or actor.
    // 4. Top matching genres (honest fallback for broader taste fits).
    let strong_title_match = |sim: ItemSim, liked: &LikedTitle| -> bool {
        if sim.has_link && sim.total >= 0.45 {
            return true;
        }
        let close_era = match (valid_year(liked.profile.year), year) {
            (Some(a), Some(b)) => a.abs_diff(b) <= 30,
            _ => true,
        };
        close_era && sim.genre >= 0.80 && sim.total >= 0.42
    };
    let is_same_franchise = nearest.is_some_and(|(_, sim, _)| sim.same_franchise);

    let mut genre_only_anchor: Option<(String, Reason)> = None;
    let reason = if !is_same_franchise
        && maker_sum >= 2.2
        && maker_fit >= 0.55
        && let Some((k, _)) = best_in(&norm.makers, &taste.makers)
    {
        Reason::From(taste.display(k))
    } else if let Some((_, sim, liked)) = nearest
        && strong_title_match(sim, liked)
        && (sim.same_franchise || 3.0 * neighbor_fit >= 2.0 * maker_fit)
    {
        if !sim.has_link {
            genre_only_anchor = Some((liked.profile.imdb_id.clone(), person_or_genre_reason()));
        }
        title_reason(liked)
    } else {
        person_or_genre_reason()
    };

    Some(RankedCandidate {
        score,
        reason,
        profile,
        item,
        norm,
        genre_only_anchor,
        max_sim: 0.0,
        same_maker: 0,
        same_franchise: 0,
    })
}

fn rank_internal<P: Borrow<TitleProfile>, T>(
    taste: &TasteProfile,
    candidates: Vec<(P, T)>,
    limit: usize,
) -> Vec<(f32, Reason, P, T)> {
    let max_pop = candidates
        .iter()
        .filter_map(|(p, _)| p.borrow().popularity)
        .filter(|p| p.is_finite() && *p > 0.0)
        .fold(0.0_f64, f64::max);
    let log_max_pop = (1.0 + max_pop).ln();
    let liked_norms: Vec<NormalizedProfile> = taste
        .liked
        .iter()
        .map(|l| NormalizedProfile::from_profile(&l.profile))
        .collect();

    let mut seen_ids: HashSet<String> = HashSet::with_capacity(candidates.len());
    let mut pool: Vec<RankedCandidate<P, T>> = candidates
        .into_iter()
        .filter(|(p, _)| seen_ids.insert(p.borrow().imdb_id.clone()))
        .filter_map(|(p, item)| score_one(taste, &liked_norms, p, item, max_pop, log_max_pop))
        .collect();
    pool.sort_by(|a, b| b.score.total_cmp(&a.score));
    pool.truncate(limit.saturating_mul(4).max(limit));

    // Incremental MMR (`O(limit * N)` instead of `O(limit^2 * N)`): each newly picked
    // item updates `max_sim`, `same_maker` and `same_franchise` on remaining items.
    // Genre-only "Because you watched / liked X" subtitles are capped at 3 per anchor
    // so a single title doesn't repeat down the whole rail.
    const MAX_GENRE_ONLY_PER_ANCHOR: usize = 3;
    let mut genre_only_counts: HashMap<String, usize> = HashMap::new();
    let mut picked: Vec<(f32, Reason, P, T)> = Vec::with_capacity(limit.min(pool.len()));
    while picked.len() < limit && !pool.is_empty() {
        let mut best = (0, f32::MIN);
        for (i, c) in pool.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let val = c.score
                - 1.4 * c.max_sim
                - 0.8 * c.same_maker as f32
                - 0.9 * c.same_franchise as f32;
            if val > best.1 {
                best = (i, val);
            }
        }
        let mut chosen = pool.swap_remove(best.0);
        if let Some((anchor_id, fallback)) = chosen.genre_only_anchor.take() {
            let count = genre_only_counts.entry(anchor_id).or_default();
            if *count >= MAX_GENRE_ONLY_PER_ANCHOR {
                chosen.reason = fallback;
            } else {
                *count += 1;
            }
        }
        if picked.len() + 1 < limit {
            for c in &mut pool {
                let sim = item_similarity_norm(&chosen.norm, &c.norm).total;
                if sim > c.max_sim {
                    c.max_sim = sim;
                }
                if !chosen.norm.makers.is_disjoint(&c.norm.makers) {
                    c.same_maker += 1;
                }
                if same_franchise(&chosen.norm.stem, &c.norm.stem) {
                    c.same_franchise += 1;
                }
            }
        }
        picked.push((chosen.score, chosen.reason, chosen.profile, chosen.item));
    }
    picked
}

/// Scores `candidates` for `taste`, drops seen/duplicate/weak ones, and
/// returns the best `limit` in a diversified order.
pub fn rank<T>(
    taste: &TasteProfile,
    candidates: Vec<(TitleProfile, T)>,
    limit: usize,
) -> Vec<Scored<T>> {
    rank_internal(taste, candidates, limit)
        .into_iter()
        .map(|(score, reason, profile, item)| Scored {
            score,
            reason,
            profile,
            item,
        })
        .collect()
}

/// Zero-clone ranking over borrowed candidate profiles (used by [`crate::Recommender`]
/// so only the `limit` winning items are cloned).
pub(crate) fn rank_borrowed<T>(
    taste: &TasteProfile,
    candidates: Vec<(&TitleProfile, T)>,
    limit: usize,
) -> Vec<(Reason, T)> {
    rank_internal(taste, candidates, limit)
        .into_iter()
        .map(|(_, reason, _, item)| (reason, item))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::taste::{HistoryEntry, Signals};
    use phoenix_core::ContentKind;

    const NOW: i64 = 1_795_737_600;

    fn prof(id: &str, genres: &[&str], rating: f32) -> TitleProfile {
        TitleProfile {
            imdb_id: id.into(),
            title: id.into(),
            year: Some(2018),
            genres: genres.iter().map(|s| (*s).to_owned()).collect(),
            rating: Some(rating),
            popularity: Some(2.0),
            ..TitleProfile::default()
        }
    }

    fn watched(id: &str, title: &str) -> HistoryEntry {
        HistoryEntry {
            imdb_id: id.into(),
            kind: ContentKind::Movie,
            title: title.into(),
            signals: Signals {
                watched: true,
                last_activity: NOW - 86_400,
                ..Signals::default()
            },
        }
    }

    fn favorited(id: &str, title: &str) -> HistoryEntry {
        HistoryEntry {
            imdb_id: id.into(),
            kind: ContentKind::Movie,
            title: title.into(),
            signals: Signals {
                favorite: true,
                last_activity: NOW - 86_400,
                ..Signals::default()
            },
        }
    }

    fn sci_fi_fan() -> TasteProfile {
        let mut arrival = prof("arrival", &["Drama", "Mystery", "Sci-Fi"], 7.9);
        arrival.directors = vec!["Denis Villeneuve".into()];
        let mut dune = prof("dune", &["Action", "Adventure", "Sci-Fi"], 8.0);
        dune.directors = vec!["Denis Villeneuve".into()];
        dune.cast = vec!["Zendaya".into()];
        let interstellar = prof("interstellar", &["Adventure", "Drama", "Sci-Fi"], 8.7);
        let history = vec![
            (watched("arrival", "Arrival"), arrival),
            (watched("dune", "Dune"), dune),
            (watched("interstellar", "Interstellar"), interstellar),
        ];
        TasteProfile::learn(&history, ContentKind::Movie, NOW)
    }

    fn ids<T>(v: &[Scored<T>]) -> Vec<&str> {
        v.iter().map(|s| s.profile.imdb_id.as_str()).collect()
    }

    #[test]
    fn taste_fit_beats_raw_rating_and_seen_titles_never_return() {
        let taste = sci_fi_fan();
        let ranked = rank(
            &taste,
            vec![
                (prof("romcom", &["Comedy", "Romance"], 8.9), ()),
                (
                    prof("blade-runner", &["Drama", "Mystery", "Sci-Fi"], 8.0),
                    (),
                ),
                (prof("dune", &["Action", "Adventure", "Sci-Fi"], 8.0), ()),
            ],
            10,
        );
        assert_eq!(ids(&ranked)[0], "blade-runner");
        assert!(!ids(&ranked).contains(&"dune"));
    }

    #[test]
    fn favourite_director_wins_over_repeated_title_reason() {
        let taste = sci_fi_fan();
        let mut sicario = prof("sicario", &["Action", "Crime", "Drama"], 7.6);
        sicario.directors = vec!["Denis Villeneuve".into()];
        let mut br2049 = prof("br2049", &["Drama", "Mystery", "Sci-Fi"], 8.0);
        br2049.directors = vec!["Denis Villeneuve".into()];
        let generic = prof("generic", &["Action", "Crime", "Drama"], 7.6);
        let ranked = rank(&taste, vec![(generic, ()), (sicario, ()), (br2049, ())], 10);
        assert_eq!(ranked[0].profile.imdb_id, "br2049");
        assert_eq!(ranked[0].reason, Reason::From("Denis Villeneuve".into()));
        let sic = ranked
            .iter()
            .find(|r| r.profile.imdb_id == "sicario")
            .unwrap();
        assert_eq!(sic.reason, Reason::From("Denis Villeneuve".into()));
    }

    #[test]
    fn sequel_still_says_because_you_watched_even_with_repeat_director() {
        let taste = sci_fi_fan();
        let mut dune2 = prof("dune2", &["Action", "Adventure", "Sci-Fi"], 8.4);
        dune2.title = "Dune: Part Two".into();
        dune2.directors = vec!["Denis Villeneuve".into()];
        let ranked = rank(&taste, vec![(dune2, ())], 10);
        assert_eq!(ranked[0].reason, Reason::BecauseYouWatched("Dune".into()));
    }

    #[test]
    fn favorited_unwatched_title_says_because_you_liked_not_watched() {
        let lotr = prof("lotr", &["Adventure", "Drama", "Fantasy"], 8.9);
        let taste = TasteProfile::learn(
            &[(favorited("lotr", "The Lord of the Rings"), lotr)],
            ContentKind::Movie,
            NOW,
        );
        let hobbit = prof("hobbit", &["Adventure", "Drama", "Fantasy"], 7.8);
        let ranked = rank(&taste, vec![(hobbit, ())], 10);
        assert_eq!(
            ranked[0].reason,
            Reason::BecauseYouLiked("The Lord of the Rings".into())
        );
        assert_eq!(
            ranked[0].reason.label(),
            "Because you liked The Lord of the Rings"
        );
    }

    #[test]
    fn loose_genre_overlap_falls_back_to_genres_not_because_you_watched() {
        let lotr = prof("lotr", &["Action", "Adventure", "Fantasy"], 8.9);
        let taste = TasteProfile::learn(
            &[(watched("lotr", "The Lord of the Rings"), lotr)],
            ContentKind::Movie,
            NOW,
        );
        // Shares Action + Adventure, misses Fantasy, has Drama instead, no shared people.
        let dog_thriller = prof("beast", &["Action", "Adventure", "Drama"], 7.1);
        let ranked = rank(&taste, vec![(dog_thriller, ())], 10);
        assert!(
            matches!(&ranked[0].reason, Reason::Genres(_)),
            "expected Genres fallback, got {:?}",
            ranked[0].reason
        );
    }

    #[test]
    fn close_match_is_explained_by_the_liked_title() {
        let taste = sci_fi_fan();
        let ranked = rank(
            &taste,
            vec![(prof("contact", &["Drama", "Mystery", "Sci-Fi"], 7.5), ())],
            10,
        );
        assert!(matches!(&ranked[0].reason, Reason::BecauseYouWatched(t) if t == "Arrival"));
        assert_eq!(ranked[0].reason.label(), "Because you watched Arrival");
    }

    #[test]
    fn unwatched_formats_and_bad_titles_sink_and_never_copy_live_action_reason() {
        let taste = sci_fi_fan();
        let ranked = rank(
            &taste,
            vec![
                (
                    prof("anim", &["Animation", "Drama", "Mystery", "Sci-Fi"], 8.2),
                    (),
                ),
                (prof("live", &["Adventure", "Sci-Fi"], 7.0), ()),
                (prof("dud", &["Adventure", "Drama", "Sci-Fi"], 3.9), ()),
            ],
            10,
        );
        let order = ids(&ranked);
        assert_eq!(order[0], "live");
        assert!(!order.contains(&"dud"), "got {order:?}");
        if let Some(anim) = ranked.iter().find(|r| r.profile.imdb_id == "anim") {
            assert!(
                !matches!(anim.reason, Reason::BecauseYouWatched(_)),
                "animated title shouldn't claim 'Because you watched' a live-action seed"
            );
        }
    }

    #[test]
    fn diversification_mixes_sub_genres_and_franchises() {
        let taste = sci_fi_fan();
        let mut cands = Vec::new();
        for i in 1..=4 {
            let mut p = prof(
                &format!("dune-{i}"),
                &["Action", "Adventure", "Sci-Fi"],
                8.2,
            );
            p.title = format!("Dune: Part {i}");
            cands.push((p, ()));
        }
        let mut other = prof("ex-machina", &["Drama", "Mystery", "Sci-Fi"], 7.9);
        other.title = "Ex Machina".into();
        cands.push((other, ()));
        let ranked = rank(&taste, cands, 3);
        assert!(
            ids(&ranked).contains(&"ex-machina"),
            "franchise penalty should let a non-franchise pick into top 3: {:?}",
            ids(&ranked)
        );
    }

    #[test]
    fn genre_only_title_reasons_are_capped_and_skip_distant_eras() {
        let mut mobland = prof("mobland", &["Crime", "Drama"], 8.4);
        mobland.year = Some(2025);
        let taste = TasteProfile::learn(
            &[(watched("mobland", "MobLand"), mobland)],
            ContentKind::Movie,
            NOW,
        );
        let mut cands = Vec::new();
        // Distant 1957 classic with identical genres shouldn't say "Because you watched MobLand".
        let mut old = prof("classic", &["Crime", "Drama"], 9.0);
        old.year = Some(1957);
        cands.push((old, ()));
        // Five contemporary Crime/Drama titles with no shared cast/maker: at most 3 get the title reason.
        for i in 0..5 {
            let mut p = prof(
                &format!("modern-{i}"),
                &["Crime", "Drama"],
                8.0 + i as f32 * 0.1,
            );
            p.year = Some(2020);
            cands.push((p, ()));
        }
        let ranked = rank(&taste, cands, 6);
        let old_pick = ranked
            .iter()
            .find(|r| r.profile.imdb_id == "classic")
            .unwrap();
        assert!(matches!(old_pick.reason, Reason::Genres(_)));
        let byw_count = ranked
            .iter()
            .filter(|r| matches!(r.reason, Reason::BecauseYouWatched(_)))
            .count();
        assert_eq!(
            byw_count,
            3,
            "got {:?}",
            ranked.iter().map(|r| &r.reason).collect::<Vec<_>>()
        );
    }

    #[test]
    fn malformed_candidate_ratings_and_duplicate_genres_are_handled_cleanly() {
        let taste = sci_fi_fan();
        let mut nan_cand = prof("nan-rate", &["Drama", "Mystery", "Sci-Fi"], f32::NAN);
        nan_cand.year = Some(0);
        let mut dup_genres = prof("dup", &["Sci-Fi", "sci-fi", "Mystery", "Drama"], 8.0);
        dup_genres.title = "Contact".into();
        let ranked = rank(&taste, vec![(nan_cand, ()), (dup_genres, ())], 10);
        assert!(ranked.iter().all(|r| r.score.is_finite()));
        assert_eq!(ranked[0].profile.imdb_id, "dup");
    }

    #[test]
    fn empty_history_has_nothing_to_personalize() {
        let taste = TasteProfile::learn(&[], ContentKind::Movie, NOW);
        assert!(taste.is_empty());
    }

    fn vampire_fan() -> TasteProfile {
        let vamp = |id: &str, genres: &[&str]| {
            let mut p = prof(id, genres, 7.5);
            p.themes = vec!["vampire".into()];
            p
        };
        let history = vec![
            (
                watched("sinners", "Sinners"),
                vamp("sinners", &["Action", "Drama", "Horror"]),
            ),
            (
                watched("nosferatu", "Nosferatu"),
                vamp("nosferatu", &["Fantasy", "Horror"]),
            ),
            (
                watched("blade", "Blade"),
                vamp("blade", &["Action", "Horror"]),
            ),
            (
                watched("up", "Up"),
                prof("up", &["Adventure", "Comedy"], 8.3),
            ),
        ];
        TasteProfile::learn(&history, ContentKind::Movie, NOW)
    }

    #[test]
    fn a_favourite_theme_lifts_titles_that_have_it() {
        let taste = vampire_fan();
        let plain = prof("plain", &["Horror", "Mystery"], 7.4);
        let mut themed = prof("themed", &["Horror", "Mystery"], 7.2);
        themed.themes = vec!["vampire".into()];
        let ranked = rank(&taste, vec![(plain, ()), (themed, ())], 2);
        assert_eq!(ids(&ranked), ["themed", "plain"]);
    }

    #[test]
    fn a_shared_theme_explains_the_pick_by_the_watched_title() {
        let taste = vampire_fan();
        // A vampire comedy shares no genre with most of the history but the theme.
        let mut wwdits = prof("wwdits", &["Comedy", "Horror"], 7.7);
        wwdits.themes = vec!["vampire".into()];
        let ranked = rank(&taste, vec![(wwdits, ())], 1);
        assert_eq!(ids(&ranked), ["wwdits"]);
        assert!(
            matches!(&ranked[0].reason, Reason::BecauseYouWatched(t) if ["Sinners", "Nosferatu", "Blade"].contains(&t.as_str())),
            "{:?}",
            ranked[0].reason
        );
    }
}
