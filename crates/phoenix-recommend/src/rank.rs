//! Scores catalog candidates against a [`TasteProfile`] and orders them.
//!
//! | Signal | Weight |
//! |---|---|
//! | Genre fit (lift-adjusted preference of the candidate's genres) | 2.4 |
//! | Best individual interest (genres plus strongest subject) | 1.6 |
//! | Genre-pair fit (sub-genre, e.g. Sci-Fi + Thriller) | 1.5 |
//! | Nearest liked title (item-to-item: genres, maker, cast, writer, franchise, themes) | 3.0 |
//! | Theme fit (the user's favourite themes: vampires, heists, time travel…) | 2.0 |
//! | Repeated subject (how many favourites share it × how rare it is) | 2.0 |
//! | Favourite director/creator | 2.0 |
//! | Favourite actors | 1.2 |
//! | Favourite writers (non-makers) | 0.6 |
//! | Release era fit (Gaussian around the user's mean year) | 0.8 |
//! | Rating vs the user's own quality bar (unrated neutral; < 5 never recommended) | 1.0 |
//! | Popularity (log-normalised within the pool) | 0.6 |
//! | Country fit | 0.4 |
//!
//! Formats the user doesn't watch are damped (animation × 0.35 when < 10 % of
//! their engagement, documentaries × 0.25 when < 10 %). Titles already watched,
//! in progress, or favorited are never recommended. Finally an MMR-style pass
//! trades a little score for variety across sub-genres, directors and franchises.

use crate::taste::{LikeOrigin, LikedTitle, SignalWeights, TasteProfile, key};
use phoenix_catalog::plot::PlotIndex;
use phoenix_catalog::{
    Evidence, MAKER_LIKENESS, NormalizedTitle, PairMatch, SERIES_LIKENESS, TitleProfile, fame,
    genre_weight, has_caption, is_strong_subject, likeness, match_titles, same_franchise,
};
use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};

/// Why a title was recommended (shown under the poster).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Reason {
    /// Close to a title the user actually watched.
    BecauseYouWatched(String),
    /// Close to a title the user favorited (without watching yet).
    BecauseYouLiked(String),
    /// By a director/creator the user keeps watching.
    From(String),
    /// Stars an actor the user keeps watching.
    Starring(String),
    /// Two independently close matches in the user's library.
    BasedOn(String, String),
    /// A specific recurring subject, localized by the UI.
    Theme(String),
    /// Two distinct genres supported by separate interests.
    Blend(String, String),
    /// A high-rated, less popular match in a preferred genre.
    Gem(String),
    /// A genre seen repeatedly in the last two weeks.
    Recent(String),
    /// Matches the user's favourite genres (best first, at most 2). Empty
    /// when genres are turned off and no other clue has a caption.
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
            Self::BasedOn(a, b) => format!("Based on {a} and {b}"),
            Self::Theme(k) => k.clone(),
            Self::Blend(a, b) => format!("{a} + {b}"),
            Self::Gem(g) | Self::Recent(g) => g.clone(),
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

#[derive(Debug, Clone, Copy)]
struct ItemSim {
    total: f32,
    /// The part of `total` that needs no link: genres, faint themes and plot.
    loose: f32,
    genre: f32,
    has_link: bool,
    same_franchise: bool,
    pair: PairMatch,
    plot_link: bool,
}

/// Themes this alike link two titles, when themes count by rarity.
const LINKING_THEME_FIT: f32 = 0.15;

/// What shared themes add to a similarity; `part` of them (0 to 1) counts.
fn theme_term(pair: &PairMatch, part: f32) -> f32 {
    match pair.theme_fit {
        Some(fit) => 0.5 * (fit * part).sqrt(),
        None => {
            let shared = (pair.shared_themes * part).min(2.0);
            0.36 * shared.min(1.0) + 0.18 * (shared - 1.0).max(0.0)
        }
    }
}

/// Content similarity of two pre-normalized titles weighted consistently by
/// `SignalWeights`: genres, makers, cast, writers, franchise, themes, with
/// fixed structural format-mismatch guards.
fn item_similarity_norm(a: &NormalizedTitle, b: &NormalizedTitle, w: SignalWeights) -> ItemSim {
    let pair = match_titles(a, b);
    let genre = if w.genres > 0.0 {
        pair.genre_overlap
    } else {
        0.0
    };
    let mut s = w.genres * 0.52 * genre;
    if pair.shared_makers > 0 {
        s += w.makers * 0.28;
    }
    let shared_cast = pair.shared_cast.min(3);
    #[allow(clippy::cast_precision_loss)]
    {
        s += w.cast * 0.09 * shared_cast as f32;
    }
    if pair.shared_writers > 0 {
        s += w.makers * 0.10;
    }
    if pair.same_franchise {
        s += 0.25;
    }
    let theme = w.themes * theme_term(&pair, 1.0);
    s += theme;
    let theme_link = w.themes > 0.0
        && match pair.theme_fit {
            Some(fit) => fit >= LINKING_THEME_FIT,
            None => pair.shared_themes >= 1.0,
        };
    let maker_link = w.makers > 0.0 && (pair.shared_makers > 0 || pair.shared_writers > 0);
    // A lone shared actor with zero genre overlap is a cameo, not a substantive link.
    let cast_link = w.cast > 0.0 && (shared_cast >= 2 || (shared_cast == 1 && genre > 0.0));
    let format = pair.format_factor(0.30, 0.25);
    s *= format;
    let loose = w.genres * 0.52 * genre + if theme_link { 0.0 } else { theme };
    ItemSim {
        total: s,
        loose: loose * format,
        genre,
        has_link: maker_link || cast_link || pair.same_franchise || theme_link,
        same_franchise: pair.same_franchise,
        pair,
        plot_link: false,
    }
}

/// [`Evidence::score`] of a very good match, to bring it to the scale of
/// [`item_similarity_norm`].
const GOOD_EVIDENCE: f32 = 10.0;

impl ItemSim {
    /// Weighs the similarity of pick `p` and a liked title the way More Like
    /// This does. Without the rarity of subjects it stays as it is.
    fn weigh_evidence(
        &mut self,
        plot: f32,
        liked: &TitleProfile,
        p: &TitleProfile,
        w: SignalWeights,
    ) {
        let pair = self.pair;
        let Some(subjects) = pair.theme_fit else {
            return;
        };
        let mut alike = w.themes * likeness(subjects, 0.0) + likeness(0.0, plot);
        if pair.shared_makers > 0 {
            alike += w.makers * MAKER_LIKENESS;
        }
        if pair.same_franchise {
            alike += SERIES_LIKENESS;
        }
        #[allow(clippy::cast_precision_loss)] // at most 3
        let people = w.cast * 0.5 * pair.shared_cast.min(3) as f32
            + if pair.shared_writers > 0 {
                0.3 * w.makers
            } else {
                0.0
            };
        let with = |likeness: f32| {
            let evidence = Evidence {
                genres: w.genres * pair.genre_evidence,
                likeness,
                fame: fame(p.popularity.unwrap_or(0.0)),
                // Counts once for the pick, not for every liked title.
                quality: 0.0,
                same_language: pair.shared_countries > 0,
                years: if w.era > 0.0 {
                    (liked.year, p.year)
                } else {
                    (None, None)
                },
                animation_mismatch: pair.animation_mismatch,
                documentary_mismatch: pair.documentary_mismatch,
                family_mismatch: false,
            };
            ((evidence.score(0.8) + people) / GOOD_EVIDENCE).max(0.0)
        };
        self.total = with(alike);
        self.loose = with(0.0);
    }

    /// Whether a pick may name the liked title as its reason. `facts` tells
    /// whether the themes are Wikidata's.
    fn names_title(self, facts: bool) -> bool {
        let enough = match self.pair.theme_fit {
            Some(_) if facts => NAMED_BY_FACTS,
            Some(_) => NAMED_EVIDENCE,
            None => 0.45,
        };
        self.has_link && (self.same_franchise || self.total >= enough)
    }
}

/// Bounded single-anchor link strength in `[0, 0.74)` from raw anchor fit.
/// Saturates smoothly so a single strong match stays competitive (~0.70) while
/// independent multi-title corroboration can outrank a lone famous near match.
#[inline]
fn bounded_link(fit: f32) -> f32 {
    if fit <= 0.0 {
        0.0
    } else {
        0.74 * (fit / 0.64).tanh()
    }
}

/// Reusable zero-allocation scratch buffers for [`independent_support`].
#[derive(Default)]
struct SupportScratch<'a> {
    links: Vec<(f32, ItemSim, &'a LikedTitle, &'a NormalizedTitle)>,
    used_stems: Vec<&'a str>,
    used_makers: Vec<u64>,
    used_writers: Vec<u64>,
    used_cast: Vec<u64>,
    used_themes: Vec<u64>,
}

impl SupportScratch<'_> {
    fn clear_used(&mut self) {
        self.used_stems.clear();
        self.used_makers.clear();
        self.used_writers.clear();
        self.used_cast.clear();
        self.used_themes.clear();
    }
}

/// Computes multi-title independent support over candidate links in `scratch.links`:
/// collapses same-franchise anchors and already-covered features (e.g. three
/// films sharing only the same director or same theme), scores each supporting
/// anchor only on its marginal novel specific evidence, then computes
/// `support = 1 - product(1 - s_i)` over up to 3 independent supporting links
/// and `link = best + 0.45 * (1 - best) * support`.
/// Returns `(combined_link, support, runner_up)` where `runner_up` is the
/// strongest truly independent supporting anchor (for truthful `BasedOn`).
fn independent_support<'a>(
    cand_norm: &NormalizedTitle,
    w: SignalWeights,
    max_liked: f32,
    scratch: &mut SupportScratch<'a>,
) -> (f32, f32, Option<(f32, ItemSim, &'a LikedTitle)>) {
    if scratch.links.is_empty() {
        return (0.0, 0.0, None);
    }
    if scratch.links.len() == 1 {
        return (bounded_link(scratch.links[0].0), 0.0, None);
    }
    scratch.links.sort_unstable_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| a.2.profile.imdb_id.cmp(&b.2.profile.imdb_id))
    });
    let (best_fit, _, _, best_norm) = scratch.links[0];
    let best_s = bounded_link(best_fit);

    scratch.clear_used();
    let record = |l_norm: &'a NormalizedTitle,
                  stems: &mut Vec<&'a str>,
                  makers: &mut Vec<u64>,
                  writers: &mut Vec<u64>,
                  cast: &mut Vec<u64>,
                  themes: &mut Vec<u64>| {
        if !l_norm.stem.is_empty() {
            stems.push(&l_norm.stem);
        }
        if w.makers > 0.0 {
            cand_norm.for_each_shared_maker(l_norm, |h| makers.push(h));
            cand_norm.for_each_shared_writer(l_norm, |h| writers.push(h));
        }
        if w.cast > 0.0 {
            cand_norm.for_each_shared_cast(l_norm, |h| cast.push(h));
        }
        if w.themes > 0.0 {
            cand_norm.for_each_shared_theme(l_norm, |h, _| themes.push(h));
        }
    };
    record(
        best_norm,
        &mut scratch.used_stems,
        &mut scratch.used_makers,
        &mut scratch.used_writers,
        &mut scratch.used_cast,
        &mut scratch.used_themes,
    );

    let mut prod_miss = 1.0_f32;
    let mut accepted = 0usize;
    let mut runner_up: Option<(f32, ItemSim, &'a LikedTitle)> = None;
    let mut fallback_runner_up: Option<(f32, ItemSim, &'a LikedTitle)> = None;

    for &(fit, sim, liked, l_norm) in scratch.links.iter().skip(1) {
        if accepted >= 3 && (runner_up.is_some() || fallback_runner_up.is_some() || fit < 0.60) {
            break;
        }
        if !sim.has_link || fit <= 0.0 {
            continue;
        }
        // Collapse same-franchise anchors into the stronger one already counted.
        if !l_norm.stem.is_empty()
            && scratch
                .used_stems
                .iter()
                .any(|s| same_franchise(s, &l_norm.stem))
        {
            continue;
        }
        // A distinct non-franchise strong anchor can still explain a `BasedOn`
        // pairing when it isn't solely repeating the primary anchor's director.
        if fallback_runner_up.is_none() && fit >= 0.60 {
            let distinct_maker = if w.makers <= 0.0 || sim.pair.shared_makers == 0 {
                true
            } else {
                let mut found = false;
                cand_norm.for_each_shared_maker(l_norm, |h| {
                    if !scratch.used_makers.contains(&h) {
                        found = true;
                    }
                });
                found
            };
            if distinct_maker {
                fallback_runner_up = Some((fit, sim, liked));
            }
        }
        if accepted >= 3 {
            continue;
        }
        // Measure only the novel specific evidence not already covered by prior anchors.
        let mut novel_specific = 0.0_f32;
        if w.makers > 0.0 && sim.pair.shared_makers > 0 {
            let mut has_new = false;
            cand_norm.for_each_shared_maker(l_norm, |h| {
                if !scratch.used_makers.contains(&h) {
                    has_new = true;
                }
            });
            if has_new {
                novel_specific += w.makers * 0.28;
            }
        }
        if w.makers > 0.0 && sim.pair.shared_writers > 0 {
            let mut has_new = false;
            cand_norm.for_each_shared_writer(l_norm, |h| {
                if !scratch.used_writers.contains(&h) {
                    has_new = true;
                }
            });
            if has_new {
                novel_specific += w.makers * 0.10;
            }
        }
        if w.cast > 0.0 && sim.pair.shared_cast > 0 {
            let mut new_cast = 0usize;
            cand_norm.for_each_shared_cast(l_norm, |h| {
                if !scratch.used_cast.contains(&h) {
                    new_cast += 1;
                }
            });
            #[allow(clippy::cast_precision_loss)]
            {
                novel_specific += w.cast * 0.09 * new_cast.min(3) as f32;
            }
        }
        if w.themes > 0.0 && sim.pair.shared_themes > 0.0 {
            let mut new_theme_weight = 0.0_f32;
            let mut all_theme_weight = 0.0_f32;
            cand_norm.for_each_shared_theme(l_norm, |h, weight| {
                all_theme_weight += weight;
                if !scratch.used_themes.contains(&h) {
                    new_theme_weight += weight;
                }
            });
            if new_theme_weight > 0.0 && sim.pair.theme_fit.is_some() {
                novel_specific +=
                    w.themes * theme_term(&sim.pair, new_theme_weight / all_theme_weight);
            }
            let new_theme_weight = new_theme_weight.min(2.0);
            if new_theme_weight > 0.0 && sim.pair.theme_fit.is_none() {
                novel_specific += w.themes
                    * (0.36 * new_theme_weight.min(1.0) + 0.18 * (new_theme_weight - 1.0).max(0.0));
            }
        }
        if sim.plot_link {
            novel_specific += 0.20;
        }
        if novel_specific <= 0.0 {
            continue;
        }
        // Discount weak marginal links (e.g. a lone shared actor) so they cannot
        // impersonate a full independent title match via shared broad genres.
        let novelty_gate = (novel_specific / 0.25).min(1.0);
        let marginal_raw =
            (w.genres * 0.52 * sim.genre + novel_specific) * sim.pair.format_factor(0.30, 0.25);
        let marginal_fit = marginal_raw * (liked.weight / max_liked).sqrt() * novelty_gate;
        let s_i = bounded_link(marginal_fit);
        if s_i <= 0.0 {
            continue;
        }
        prod_miss *= 1.0 - s_i;
        if runner_up.is_none() && novelty_gate >= 0.70 {
            runner_up = Some((fit, sim, liked));
        }
        accepted += 1;
        record(
            l_norm,
            &mut scratch.used_stems,
            &mut scratch.used_makers,
            &mut scratch.used_writers,
            &mut scratch.used_cast,
            &mut scratch.used_themes,
        );
    }

    let support = if accepted > 0 { 1.0 - prod_miss } else { 0.0 };
    let link = best_s + 0.45 * (1.0 - best_s) * support;
    (link, support, runner_up.or(fallback_runner_up))
}

fn title_reason(liked: &LikedTitle) -> Reason {
    match liked.origin {
        LikeOrigin::Watched => Reason::BecauseYouWatched(liked.title.clone()),
        LikeOrigin::Favorited => Reason::BecauseYouLiked(liked.title.clone()),
    }
}

fn best_in<'a>(keys: &'a [String], map: &HashMap<String, f32>) -> Option<(&'a str, f32)> {
    keys.iter()
        .filter_map(|k| {
            let w = map.get(k).copied().unwrap_or(0.0);
            (w > 0.0).then_some((k.as_str(), w))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(a.0)))
}

/// Match a coherent combination rather than simply adding favorite genres
/// from unrelated interests. Normalize within each interest to protect niches.
/// Applies `w.genres` and `w.themes` independently so disabling either signal
/// removes its contribution completely.
fn best_interest(
    taste: &TasteProfile,
    norm: &NormalizedTitle,
    w: SignalWeights,
) -> (Option<usize>, f32) {
    if w.genres <= 0.0 && w.themes <= 0.0 {
        return (None, 0.0);
    }
    taste
        .interests
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let genre = if w.genres > 0.0 && !norm.genres.is_empty() {
                #[allow(clippy::cast_precision_loss)]
                let raw = norm
                    .genres
                    .iter()
                    .filter_map(|k| g.genres.get(k))
                    .sum::<f32>()
                    / norm.genres.len() as f32;
                w.genres * raw
            } else {
                0.0
            };
            let theme = if w.themes > 0.0 {
                let raw = norm
                    .themes
                    .iter()
                    .filter_map(|k| g.themes.get(k))
                    .copied()
                    .fold(0.0, f32::max);
                w.themes * 0.65 * raw
            } else {
                0.0
            };
            // A lone weak cross-kind observation is not an established niche.
            let confidence = (g.weight / 1.5).min(1.0) * g.established;
            (Some(i), confidence * (genre + theme) / g.weight.max(1e-3))
        })
        .filter(|(_, v)| *v > 0.0)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((None, 0.0))
}

/// Similarity to a liked title from which a pick is there for a reason, and
/// not only of the same genres. For the scale of [`ItemSim::weigh_evidence`]:
/// without the rarity of subjects every pick counts as linked.
const REAL_LINK: f32 = 0.6;

/// Evidence ([`ItemSim::weigh_evidence`]) from which a pick names the liked
/// title. Checked against what audiences watch together: below it, fewer than
/// half of the named titles have anything to do with the pick.
const NAMED_EVIDENCE: f32 = 0.65;
/// The same when themes are Wikidata's few facts ([`phoenix_catalog::ThemeWeights::are_facts`]).
const NAMED_BY_FACTS: f32 = 0.8;

struct RankedCandidate<P, T> {
    interest: Option<usize>,
    discovery: bool,
    special: Option<Reason>,
    sequel: bool,
    theme_reason: Option<String>,
    /// Alike enough to a liked title ([`REAL_LINK`]) to be shown for the sake
    /// of a smaller interest or for a change.
    linked: bool,
    score: f32,
    reason: Reason,
    profile: P,
    item: T,
    norm: NormalizedTitle,
    max_sim: f32,
    same_maker: u32,
    same_franchise: u32,
}

/// Sparse per-feature inverted index over positive anchors beyond the 20
/// lexical-plot anchors (`taste.extra_anchors`). Borrows normalized keys
/// directly from `norms` (zero String clones) and evaluates exact item-to-item
/// similarity only against anchors that share a specific link (maker, cast,
/// writer, theme, franchise) or a rare genre with the candidate.
struct ExtraAnchorIndex<'a> {
    anchors: &'a [LikedTitle],
    norms: &'a [NormalizedTitle],
    by_maker: HashMap<&'a str, Vec<usize>>,
    by_cast: HashMap<&'a str, Vec<usize>>,
    by_writer: HashMap<&'a str, Vec<usize>>,
    by_theme: HashMap<&'a str, Vec<usize>>,
    by_stem_prefix: HashMap<&'a str, Vec<usize>>,
    by_rare_genre: HashMap<&'a str, Vec<usize>>,
}

/// Cap per-genre posting lists in the extra index; makers, cast, writers,
/// themes and franchise stems are naturally sparse and stay uncapped.
const MAX_EXTRA_GENRE_POSTINGS: usize = 6;
/// Cap per-theme posting lists to the strongest anchors so a ubiquitous theme
/// in a 5,000-title library never degrades into a full scan.
const MAX_EXTRA_THEME_POSTINGS: usize = 12;

fn stem_bucket(stem: &str) -> Option<&str> {
    if stem.len() < 4 {
        return None;
    }
    Some(stem.split_whitespace().next().unwrap_or(stem))
}

impl<'a> ExtraAnchorIndex<'a> {
    /// Indexes only the signals `w` leaves on, so a shared actor or director
    /// can't bring an anchor into play while that signal is off.
    fn build(anchors: &'a [LikedTitle], norms: &'a [NormalizedTitle], w: SignalWeights) -> Self {
        fn on(weight: f32, keys: &[String]) -> &[String] {
            if weight > 0.0 { keys } else { &[] }
        }
        let mut by_maker: HashMap<&'a str, Vec<usize>> = HashMap::new();
        let mut by_cast: HashMap<&'a str, Vec<usize>> = HashMap::new();
        let mut by_writer: HashMap<&'a str, Vec<usize>> = HashMap::new();
        let mut by_theme: HashMap<&'a str, Vec<usize>> = HashMap::new();
        let mut by_stem_prefix: HashMap<&'a str, Vec<usize>> = HashMap::new();
        let mut by_rare_genre: HashMap<&'a str, Vec<usize>> = HashMap::new();
        for (idx, n) in norms.iter().enumerate() {
            for k in on(w.makers, &n.makers) {
                by_maker.entry(k.as_str()).or_default().push(idx);
            }
            for k in on(w.cast, &n.cast) {
                by_cast.entry(k.as_str()).or_default().push(idx);
            }
            for k in on(w.makers, &n.writers) {
                by_writer.entry(k.as_str()).or_default().push(idx);
            }
            for k in on(w.themes, &n.themes) {
                let list = by_theme.entry(k.as_str()).or_default();
                if list.len() < MAX_EXTRA_THEME_POSTINGS {
                    list.push(idx);
                }
            }
            if let Some(bucket) = stem_bucket(&n.stem) {
                by_stem_prefix.entry(bucket).or_default().push(idx);
            }
            for g in on(w.genres, &n.genres) {
                if genre_weight(g) >= 1.15 {
                    let list = by_rare_genre.entry(g.as_str()).or_default();
                    if list.len() < MAX_EXTRA_GENRE_POSTINGS {
                        list.push(idx);
                    }
                }
            }
        }
        Self {
            anchors,
            norms,
            by_maker,
            by_cast,
            by_writer,
            by_theme,
            by_stem_prefix,
            by_rare_genre,
        }
    }

    fn collect_hits(
        &self,
        norm: &NormalizedTitle,
        seen_mark: &mut [u32],
        epoch: u32,
        hits: &mut Vec<usize>,
    ) {
        hits.clear();
        if self.anchors.is_empty() {
            return;
        }
        let mut push_list = |list: Option<&Vec<usize>>| {
            if let Some(indices) = list {
                for &idx in indices {
                    if seen_mark[idx] != epoch {
                        seen_mark[idx] = epoch;
                        hits.push(idx);
                    }
                }
            }
        };
        for k in &norm.makers {
            push_list(self.by_maker.get(k.as_str()));
        }
        for k in &norm.cast {
            push_list(self.by_cast.get(k.as_str()));
        }
        for k in &norm.writers {
            push_list(self.by_writer.get(k.as_str()));
        }
        for k in &norm.themes {
            push_list(self.by_theme.get(k.as_str()));
        }
        if let Some(bucket) = stem_bucket(&norm.stem) {
            push_list(self.by_stem_prefix.get(bucket));
        }
        for g in &norm.genres {
            if genre_weight(g) >= 1.15 {
                push_list(self.by_rare_genre.get(g.as_str()));
            }
        }
    }
}

/// `p` ready to compare, its themes counted as `taste` counts them.
fn normalized(taste: &TasteProfile, p: &TitleProfile) -> NormalizedTitle {
    let n = NormalizedTitle::from_profile(p);
    if taste.theme_weights.is_empty() {
        n
    } else {
        n.weigh_themes(&taste.theme_weights)
    }
}

/// Share of the favourites with one subject from which it counts fully.
const REPEATED_SHARE: f32 = 0.4;

/// Subjects at least two favourites share, 0 to 1: how many share it and how
/// rare it is. Four courtroom films say more than their genre. In a large
/// library also the subjects that stand out in all of it. None when the rarity
/// of subjects isn't known.
fn repeated_subjects(taste: &TasteProfile) -> HashMap<&str, f32> {
    if taste.theme_weights.is_empty() {
        return HashMap::new();
    }
    let mut titles: HashMap<&str, u16> = HashMap::new();
    for l in &taste.liked {
        for t in l.profile.themes.iter().collect::<HashSet<_>>() {
            *titles.entry(t).or_default() += 1;
        }
    }
    #[allow(clippy::cast_precision_loss)]
    let all = taste.liked.len() as f32;
    let mut subjects: HashMap<&str, f32> = titles
        .into_iter()
        .filter(|(_, n)| *n >= 2)
        .filter_map(|(t, n)| {
            let share = (f32::from(n) / all / REPEATED_SHARE).min(1.0);
            Some((t, taste.theme_weights.get(t)? * share))
        })
        .collect();
    for (t, weight) in taste.standing_themes() {
        let w = subjects.entry(t).or_default();
        *w = w.max(weight);
    }
    subjects
}

/// Scores one candidate; `None` if it must not be recommended.
#[allow(clippy::too_many_arguments)]
fn score_one<'a, P: Borrow<TitleProfile>, T>(
    taste: &'a TasteProfile,
    repeated: &HashMap<&str, f32>,
    liked_norms: &'a [NormalizedTitle],
    extra: &ExtraAnchorIndex<'a>,
    seen_mark: &mut [u32],
    epoch: u32,
    hit_buf: &mut Vec<usize>,
    support_scratch: &mut SupportScratch<'a>,
    plots: &PlotIndex,
    profile: P,
    item: T,
    log_max_pop: f64,
    log_median_pop: f64,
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

    let norm = normalized(taste, p);
    if norm.genres.is_empty() {
        return None;
    }

    #[allow(clippy::cast_precision_loss)]
    let genre_fit = norm
        .genres
        .iter()
        .map(|g| {
            let established = taste.genres.get(g).copied().unwrap_or_default();
            let recent = taste.recent_genres.get(g).copied().unwrap_or_default();
            established * (1.0 - taste.recent_share) + recent * taste.recent_share
        })
        .sum::<f32>()
        / (norm.genres.len() as f32).sqrt();
    let genre_fit = taste.weights.genres * genre_fit.clamp(-1.0, 1.5);

    let sorted = &norm.genres;
    let mut best_pair_1 = f32::NEG_INFINITY;
    let mut best_pair_2 = f32::NEG_INFINITY;
    let mut pair_hits = 0usize;
    let mut pair_buf = String::new();
    for (i, a) in sorted.iter().enumerate() {
        for b in &sorted[i + 1..] {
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
    let pair_fit = taste.weights.genres
        * match pair_hits {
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
        .map(|k| {
            let telling = if taste.theme_weights.is_empty() {
                1.0
            } else {
                taste.theme_weights.get(k).unwrap_or(0.8)
            };
            telling * taste.themes.get(k).copied().unwrap_or(0.0)
        })
        .sum();
    let w = taste.weights;
    let theme_fit = w.themes * saturate(theme_sum, 0.35);
    // Keep the strongest subject for the ordinary score. When themes
    // are emphasized, a second distinct recurring subject also matters.
    let (strongest, second) = norm
        .themes
        .iter()
        .filter_map(|k| repeated.get(k.as_str()).copied())
        .fold((0.0_f32, 0.0_f32), |(first, next), value| {
            if value > first {
                (value, first)
            } else {
                (first, next.max(value))
            }
        });
    let repeated_fit = w.themes * strongest;
    let maker_fit = w.makers * saturate(maker_sum, 2.0);
    let cast_fit = w.cast * saturate(cast_sum, 2.0);
    let writer_fit = w.makers * saturate(writer_sum, 2.0);

    let max_liked = taste
        .liked
        .first()
        .into_iter()
        .chain(taste.extra_anchors.first())
        .map(|l| l.weight)
        .fold(0.0_f32, f32::max)
        .max(1e-3);
    let plot_scores = plots.scores(&p.plot);
    let mut nearest: Option<(f32, ItemSim, &LikedTitle)> = None;
    let mut loose_fit = 0.0_f32;
    support_scratch.links.clear();
    let better = |fit: f32, l: &LikedTitle, cur: &(f32, ItemSim, &LikedTitle)| -> bool {
        fit.total_cmp(&cur.0)
            .then_with(|| cur.2.profile.imdb_id.cmp(&l.profile.imdb_id))
            .is_gt()
    };
    for ((l, l_norm), plot) in taste.liked.iter().zip(liked_norms).zip(plot_scores) {
        let mut sim = item_similarity_norm(l_norm, &norm, w);
        if norm.is_animation == l_norm.is_animation && norm.is_documentary == l_norm.is_documentary
        {
            sim.total += 0.32 * plot;
            if plot >= 0.45 {
                sim.has_link = true;
                sim.plot_link = true;
            } else {
                sim.loose += 0.32 * plot;
            }
        }
        sim.weigh_evidence(plot, &l.profile, p, w);
        let fit = sim.total * (l.weight / max_liked).sqrt();
        loose_fit = loose_fit.max(sim.loose * (l.weight / max_liked).sqrt());
        if nearest.is_none_or(|n| better(fit, l, &n)) {
            nearest = Some((fit, sim, l));
        }
        if sim.has_link && fit > 0.0 {
            support_scratch.links.push((fit, sim, l, l_norm));
        }
    }
    if !extra.anchors.is_empty() {
        extra.collect_hits(&norm, seen_mark, epoch, hit_buf);
        for &idx in hit_buf.iter() {
            let l = &extra.anchors[idx];
            let l_norm = &extra.norms[idx];
            let mut sim = item_similarity_norm(l_norm, &norm, w);
            sim.weigh_evidence(0.0, &l.profile, p, w);
            let fit = sim.total * (l.weight / max_liked).sqrt();
            loose_fit = loose_fit.max(sim.loose * (l.weight / max_liked).sqrt());
            if nearest.is_none_or(|n| better(fit, l, &n)) {
                nearest = Some((fit, sim, l));
            }
            if sim.has_link && fit > 0.0 {
                support_scratch.links.push((fit, sim, l, l_norm));
            }
        }
    }
    let neighbor_fit = nearest.as_ref().map_or(0.0, |n| n.0);
    let linked =
        taste.theme_weights.is_empty() || support_scratch.links.iter().any(|l| l.0 >= REAL_LINK);
    let has_specific_link = !support_scratch.links.is_empty();
    let (multi_link, _support, runner_up) =
        independent_support(&norm, w, max_liked, support_scratch);
    // The best evidence there is when the rarity of subjects is known.
    let link_weight = if taste.theme_weights.is_empty() {
        4.5
    } else {
        10.0
    };
    let neighbor_term = if has_specific_link {
        // Unified bounded multi-title link for all specifically-linked candidates.
        // A weak link never counts less than the closest title without one.
        (link_weight * multi_link).max(3.0 * loose_fit)
    } else {
        3.0 * neighbor_fit
    };

    let era_fit = p.era_fit(taste.year_mean.map(|mean| (mean, taste.year_std)));
    let quality = p.rating_fit(taste.quality_bar);
    let log_pop = p
        .popularity
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(f64::ln_1p);
    #[allow(clippy::cast_possible_truncation)]
    let pop_fit = log_pop
        .filter(|_| log_max_pop > 0.0)
        .map_or(0.0, |v| (v / log_max_pop).clamp(0.0, 1.0) as f32);
    let country_fit = p
        .countries
        .iter()
        .map(|c| taste.countries.get(&key(c)).copied().unwrap_or(0.0))
        .fold(0.0_f32, f32::max);

    let (interest, interest_fit) = best_interest(taste, &norm, w);
    // Era, popularity and rating may order matches, never create a personal link.
    if genre_fit <= 0.0
        && pair_fit <= 0.0
        && interest_fit <= 0.0
        && maker_fit <= 0.0
        && cast_fit <= 0.0
        && writer_fit <= 0.0
        && theme_fit <= 0.0
        && !nearest.is_some_and(|(_, sim, _)| sim.has_link)
    {
        return None;
    }
    let mut score = 2.4 * genre_fit
        + 1.6 * interest_fit
        + 1.5 * pair_fit
        + neighbor_term
        + 2.0 * theme_fit
        + 2.0 * repeated_fit
        + 2.0 * maker_fit
        + 1.2 * cast_fit
        + 0.6 * writer_fit
        + 0.8 * w.era * era_fit.unwrap_or_default()
        + 1.0 * w.rating * quality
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

    // Fixed points alone barely move strong matches, especially when genres
    // and themes are both at Most. Scale qualified matches before exposure
    // and variety penalties. Standard and lower levels keep the base score.
    // Use each signal's unweighted affinity once. In a large library almost
    // every title shares some subject, so prefer the recurring ones.
    let emphasis = |weight: f32, weighted_fit: f32| {
        (weight - 1.0).max(0.0) * (weighted_fit / weight.max(1.0)).clamp(0.0, 1.0)
    };
    let subject = if taste.theme_weights.is_empty() {
        theme_fit
    } else {
        (w.themes * (2.0 * strongest + second) / 3.0).max(0.35 * theme_fit)
    };
    score *= 1.0
        + 0.30
            * (emphasis(w.cast, cast_fit)
                + emphasis(w.makers, maker_fit.max(0.5 * writer_fit))
                + emphasis(w.themes, subject));
    if w.era > 1.0
        && let Some(era_fit) = era_fit
    {
        // At Most a close match gains up to 16%, a distant one loses up to
        // 64%. Use the viewer's own spread in both directions.
        // More applies a quarter of that adjustment.
        score *= 1.0 + (w.era - 1.0).powi(2) * 0.8 * (era_fit - 0.8);
    }
    if w.rating > 1.0 {
        score *= 1.0 + (w.rating - 1.0) * 0.25 * quality;
    }
    if w.familiarity != 0.0
        && let Some(log_pop) = log_pop
    {
        // Compare with the typical measured title in this pool. Unknown
        // popularity and a pool of equal measurements are neutral. A tenfold
        // difference earns the full adjustment in either direction.
        #[allow(clippy::cast_possible_truncation)]
        let relative =
            ((log_pop - log_median_pop) / std::f64::consts::LN_10).clamp(-1.0, 1.0) as f32;
        score *= 1.0 + w.familiarity * 0.4 * relative;
    }

    score += taste
        .pick_adjustments
        .get(&p.imdb_id)
        .copied()
        .unwrap_or_default();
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
    let strong_title_match = |sim: ItemSim| sim.names_title(taste.theme_weights.are_facts());
    let person_or_genre_reason = || {
        if w.makers > 0.0
            && let Some((k, _)) = best_in(&norm.makers, &taste.makers).filter(|_| maker_fit >= 0.40)
        {
            Reason::From(taste.display(k))
        } else if w.cast > 0.0
            && let Some((k, _)) = best_in(&norm.cast, &taste.cast).filter(|_| cast_fit >= 0.40)
        {
            Reason::Starring(taste.display(k))
        } else if w.genres > 0.0 {
            genre_reason()
        } else {
            // Genres are off, so they can't be the reason: name the clue that
            // did count, however small, or say nothing.
            let person = |weight: f32, keys, map| {
                (weight > 0.0)
                    .then(|| best_in(keys, map))
                    .flatten()
                    .map(|(k, _)| taste.display(k))
            };
            person(w.makers, &norm.makers, &taste.makers)
                .map(Reason::From)
                .or_else(|| person(w.cast, &norm.cast, &taste.cast).map(Reason::Starring))
                .or_else(|| {
                    nearest
                        .filter(|(_, sim, _)| strong_title_match(*sim))
                        .map(|(_, _, liked)| title_reason(liked))
                })
                .unwrap_or_else(|| Reason::Genres(Vec::new()))
        }
    };

    // Pick the most truthful and informative explanation:
    // 1. Repeat favorite director/creator wins for non-franchise picks so a
    //    maker you follow across multiple films says "From <director>".
    // 2. Direct close match to an actually watched or favorited title. Never
    //    for shared genres alone: "Because you watched" a drama says nothing.
    // 3. A subject the user keeps coming back to.
    // 4. Favorite director/creator or actor.
    // 5. Top matching genres (honest fallback for broader taste fits).
    let is_same_franchise = nearest.is_some_and(|(_, sim, _)| sim.same_franchise);

    let captioned: Vec<String> = norm
        .themes
        .iter()
        .filter(|k| has_caption(k))
        .cloned()
        .collect();
    let theme_reason = best_in(&captioned, &taste.themes)
        .filter(|_| w.themes > 0.0)
        .map(|(key, _)| key.to_owned());
    let mut reason = if !is_same_franchise
        && w.makers > 0.0
        && maker_sum >= 2.2
        && maker_fit >= 0.55
        && let Some((k, _)) = best_in(&norm.makers, &taste.makers)
    {
        Reason::From(taste.display(k))
    } else if !is_same_franchise
        && let Some((_, sim, a)) = nearest
        && let Some((fit, other, b)) = runner_up
        && a.title != b.title
        && sim.has_link
        && other.has_link
        && fit >= 0.60
        && strong_title_match(sim)
        && strong_title_match(other)
    {
        Reason::BasedOn(a.title.clone(), b.title.clone())
    } else if let Some((_, sim, liked)) = nearest
        && strong_title_match(sim)
        && (sim.same_franchise || neighbor_term >= 2.0 * maker_fit)
    {
        title_reason(liked)
    } else if let Some(k) = &theme_reason {
        Reason::Theme(k.clone())
    } else {
        person_or_genre_reason()
    };
    let discovery_rating_ok = w.rating <= 0.0 || rating.is_some_and(|r| r >= 6.5);
    let discovery = !is_same_franchise
        && factor >= 1.0
        && discovery_rating_ok
        && ((neighbor_fit >= 0.16 && nearest.is_some_and(|(_, _, liked)| liked.weight >= 0.75))
            || interest_fit >= 0.35
            || theme_fit >= 0.25)
        && ((w.genres > 0.0
            && norm
                .genres
                .iter()
                .any(|k| taste.genres.get(k).copied().unwrap_or_default() < 0.15))
            || (w.themes > 0.0
                && norm
                    .themes
                    .iter()
                    .any(|k| is_strong_subject(k) && !taste.themes.contains_key(k)))
            // Don't promote a mismatch for novelty when the viewer explicitly
            // asked for more picks from their usual era.
            || (w.era > 0.0 && w.era <= 1.0 && p.valid_year().is_some() && era_fit.unwrap_or_default() < 0.2));
    let mut special = None;
    let special_rating_ok = w.rating <= 0.0 || rating.is_some_and(|r| r >= 7.0);
    if !is_same_franchise && w.genres > 0.0 && factor >= 1.0 && special_rating_ok {
        // Require two different genres, each strongly associated with a
        // different cluster. A broad genre repeated across groups isn't two clues.
        let mut first: Option<(usize, &String)> = None;
        for g in &p.genres {
            let k = key(g);
            if taste.genres.get(&k).copied().unwrap_or_default() < 0.15 {
                continue;
            }
            if let Some((idx, _)) = taste
                .interests
                .iter()
                .enumerate()
                .filter_map(|(i, group)| {
                    let share = group.genres.get(&k)? / group.weight.max(1e-3);
                    (share >= 0.5).then_some((i, share))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1))
            {
                if let Some((prev, label)) = first {
                    if idx != prev && pair_hits == 0 {
                        special = Some(Reason::Blend(label.clone(), g.clone()));
                        break;
                    }
                } else {
                    first = Some((idx, g));
                }
            }
        }
        if special.is_none()
            && w.rating > 0.0
            && rating.is_some_and(|r| r >= 7.6)
            && pop_fit > 0.0
            && pop_fit <= 0.55
            && let Some((_, g)) = first
        {
            special = Some(Reason::Gem(g.clone()));
        }
    }
    if taste.recent_share >= 0.2
        && w.genres > 0.0
        && let Reason::Genres(gs) = &reason
        && let Some(g) = gs
            .iter()
            .find(|g| taste.recent_genres.get(&key(g)).is_some_and(|w| *w >= 0.6))
    {
        reason = Reason::Recent(g.clone());
    }
    Some(RankedCandidate {
        special,
        discovery,
        interest,
        sequel: is_same_franchise,
        theme_reason,
        linked,
        score,
        reason,
        profile,
        item,
        norm,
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
    if limit == 0 || taste.is_empty() {
        return Vec::new();
    }
    let plots = PlotIndex::new(
        taste.liked.iter().map(|l| &l.profile.plot),
        candidates.iter().map(|(p, _)| &p.borrow().plot),
    );
    let mut popularity: Vec<_> = candidates
        .iter()
        .filter_map(|(p, _)| p.borrow().popularity)
        .filter(|p| p.is_finite() && *p > 0.0)
        .map(f64::ln_1p)
        .collect();
    popularity.sort_unstable_by(f64::total_cmp);
    let log_max_pop = popularity.last().copied().unwrap_or_default();
    let n = popularity.len();
    let log_median_pop = if n == 0 {
        0.0
    } else {
        f64::midpoint(popularity[(n - 1) / 2], popularity[n / 2])
    };
    let liked_norms: Vec<NormalizedTitle> = taste
        .liked
        .iter()
        .map(|l| normalized(taste, &l.profile))
        .collect();
    let extra_norms: Vec<NormalizedTitle> = taste
        .extra_anchors
        .iter()
        .map(|l| normalized(taste, &l.profile))
        .collect();
    let extra = ExtraAnchorIndex::build(&taste.extra_anchors, &extra_norms, taste.weights);
    let mut seen_mark = vec![0u32; extra.anchors.len()];
    let mut hit_buf: Vec<usize> = Vec::new();
    let mut support_scratch = SupportScratch::default();
    let mut epoch = 0u32;

    let repeated = repeated_subjects(taste);
    let mut seen_ids: HashSet<String> = HashSet::with_capacity(candidates.len());
    let mut pool: Vec<RankedCandidate<P, T>> = candidates
        .into_iter()
        .filter(|(p, _)| seen_ids.insert(p.borrow().imdb_id.clone()))
        .filter_map(|(p, item)| {
            epoch = epoch.wrapping_add(1);
            if epoch == 0 {
                seen_mark.fill(0);
                epoch = 1;
            }
            score_one(
                taste,
                &repeated,
                &liked_norms,
                &extra,
                &mut seen_mark,
                epoch,
                &mut hit_buf,
                &mut support_scratch,
                &plots,
                p,
                item,
                log_max_pop,
                log_median_pop,
            )
        })
        .collect();
    pool.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.profile.borrow().imdb_id.cmp(&b.profile.borrow().imdb_id))
    });
    // Preserve a few strong representatives per niche and enough qualified
    // alternatives for rotation even when the aggregate leaders look alike.
    let mut kept = vec![0; taste.interests.len()];
    let mut explore = 0;
    let mut special_counts = [0; 2];
    let mut pos = 0;
    pool.retain(|c| {
        pos += 1;
        let niche = c.interest.is_some_and(|i| {
            kept[i] += 1;
            kept[i] <= 4
        });
        if c.discovery {
            explore += 1;
        }
        let special = c.special.as_ref().is_some_and(|r| {
            let count = &mut special_counts[usize::from(matches!(r, Reason::Gem(_)))];
            *count += 1;
            *count <= 3
        });
        pos <= limit.saturating_mul(4) || niche || special || (c.discovery && explore <= 12)
    });

    // Rotate a bounded window *outside* the ordinary cutoff. Mark before
    // swap_remove changes indices. Sparse catalogs retain the ordinary order.
    let slots = limit.min(pool.len()) * 3 / 20;
    let mut window = Vec::new();
    for (i, c) in pool.iter_mut().enumerate() {
        if c.discovery && i >= limit && window.len() < slots * 6 {
            window.push(i);
        }
        c.discovery = false;
    }
    if !window.is_empty() {
        let start = (taste.day.unsigned_abs() as usize % window.len())
            * slots.min(window.len().div_ceil(2));
        for offset in 0..slots.min(window.len()) {
            pool[window[(start + offset) % window.len()]].discovery = true;
        }
    }

    // Incremental MMR (`O(limit * N)` instead of `O(limit^2 * N)`): each newly picked
    // item updates `max_sim`, `same_maker` and `same_franchise` on remaining items.
    let mut counts = vec![0u32; taste.interests.len()];
    let mut last = None;
    let mut captions = HashMap::new();
    let mut shown = [false; 2];
    let mut picked: Vec<(f32, Reason, P, T)> = Vec::with_capacity(limit.min(pool.len()));
    while picked.len() < limit && !pool.is_empty() {
        // Slots 7, 14, 20, 27, ... approach 15%.
        let n = picked.len();
        let rotate = (n + 1) * 3 / 20 > n * 3 / 20;
        let mut discovery = None;
        let mut featured = None;
        let mut underrepresented = None;
        let mut least = u32::MAX;
        let mut best = (0, f32::MIN);
        for (i, c) in pool.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let val = c.score
                - 1.4 * c.max_sim
                - 0.8 * c.same_maker as f32
                - 0.9 * c.same_franchise as f32
                - if n < 8 && c.same_maker >= 2 && !c.sequel {
                    20.0
                } else {
                    0.0
                }
                - if counts.len() > 1 {
                    c.interest.map_or(0.0, |i| {
                        // Preserve the consecutive-card cost even when the
                        // cumulative cost has saturated for both interests.
                        (0.75 * counts[i] as f32).min(2.4).min(c.score * 0.375)
                            + if last == Some(i) {
                                1.0_f32.min(c.score * 0.15)
                            } else {
                                0.0
                            }
                    })
                } else {
                    0.0
                };
            if ((n == 8 && !shown[0] && matches!(c.special, Some(Reason::Blend(..))))
                || (n == 15 && !shown[1] && matches!(c.special, Some(Reason::Gem(_)))))
                && featured.is_none_or(|(_, score)| val > score)
            {
                featured = Some((i, val));
            }
            // Give a smaller interest a turn if it has a competitive match.
            if !rotate
                && c.linked
                && (n + 1) % 4 == 0
                && counts.len() > 1
                && let Some(group) = c.interest
                && last != Some(group)
                && taste.interests[group].weight >= 0.75
                && taste.interests[group].established >= 0.5
                && counts[group] <= least
                && (counts[group] < least || underrepresented.is_none_or(|(_, score)| val > score))
            {
                least = counts[group];
                underrepresented = Some((i, val));
            }
            if rotate && c.linked && c.discovery && discovery.is_none_or(|(_, score)| val > score) {
                discovery = Some((i, val));
            }
            if val > best.1 {
                best = (i, val);
            }
        }
        if let Some(alt) = underrepresented
            && alt.1 >= best.1 * 0.55
            && alt.1 > 1.0
        {
            best = alt;
        }
        if let Some(alt) = discovery
            && alt.1 >= best.1 * 0.65
            && alt.1 > 1.0
        {
            best = alt;
        }
        if let Some(alt) = featured
            && alt.1 >= best.1 * 0.75
            && alt.1 > 1.0
        {
            best = alt;
        }
        let mut chosen = pool.swap_remove(best.0);
        if let Some(why) = chosen.special.take() {
            let idx = usize::from(matches!(why, Reason::Gem(_)));
            if !shown[idx] && matches!(chosen.reason, Reason::Genres(_) | Reason::Recent(_)) {
                chosen.reason = why;
            }
            shown[idx] = true;
        }
        last = chosen.interest;
        if let Some(i) = last {
            counts[i] += 1;
        }
        if let Some(key) = chosen.theme_reason.take() {
            let times = captions.entry(chosen.reason.clone()).or_insert(0);
            if *times >= 2 && !chosen.sequel {
                chosen.reason = Reason::Theme(key);
            }
            *times += 1;
        }
        if picked.len() + 1 < limit {
            let div_weights = SignalWeights {
                genres: if taste.weights.genres > 0.0 { 1.0 } else { 0.0 },
                themes: if taste.weights.themes > 0.0 { 1.0 } else { 0.0 },
                makers: if taste.weights.makers > 0.0 { 1.0 } else { 0.0 },
                cast: if taste.weights.cast > 0.0 { 1.0 } else { 0.0 },
                ..SignalWeights::default()
            };
            for c in &mut pool {
                let sim = item_similarity_norm(&chosen.norm, &c.norm, div_weights).total;
                if sim > c.max_sim {
                    c.max_sim = sim;
                }
                if taste.weights.makers > 0.0 && chosen.norm.shares_maker(&c.norm) {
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
    fn a_rare_shared_subject_beats_a_common_one() {
        let subject = |id: &str, themes: &[&str]| {
            let mut p = prof(id, &["Drama"], 7.5);
            p.themes = themes.iter().map(|t| (*t).to_owned()).collect();
            p
        };
        let liked = subject("liked", &["kw:1", "kw:2"]);
        let mut taste = TasteProfile::learn(
            &[(watched("liked", "Liked"), liked)],
            ContentKind::Movie,
            NOW,
        );
        // "common" is better known, so only the subject can put "rare" first.
        let mut common = subject("common", &["kw:2"]);
        common.popularity = Some(4.0);
        let pool = vec![(common, ()), (subject("rare", &["kw:1"]), ())];
        assert_eq!(ids(&rank(&taste, pool.clone(), 2))[0], "common");
        taste.theme_weights =
            HashMap::from([("kw:1".to_owned(), 1.0), ("kw:2".to_owned(), 0.15)]).into();
        assert_eq!(ids(&rank(&taste, pool, 2))[0], "rare");
    }

    #[test]
    fn a_subject_several_favourites_share_beats_a_famous_title_of_the_genre() {
        let title = |id: &str, genres: &[&str], subject: &str, rating| {
            let mut p = prof(id, genres, rating);
            p.themes = vec![subject.to_owned()];
            p
        };
        // Three courtroom films in different genres and three thrillers.
        let mut history = Vec::new();
        for (i, genre) in ["Comedy", "Romance", "History"].iter().enumerate() {
            let id = format!("court{i}");
            history.push((
                watched(&id, &id),
                title(&id, &["Drama", genre], "kw:court", 7.5),
            ));
        }
        for i in 0..3 {
            let (id, subject) = (format!("crime{i}"), format!("kw:{i}"));
            history.push((
                watched(&id, &id),
                title(&id, &["Crime", "Thriller"], &subject, 7.5),
            ));
        }
        let mut taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        taste.theme_weights = HashMap::from([("kw:court".to_owned(), 0.8)]).into();
        let mut famous = title("famous", &["Crime", "Thriller"], "kw:other", 8.9);
        famous.popularity = Some(30_000.0);
        let court = title("new", &["Drama", "Comedy"], "kw:court", 6.8);
        assert_eq!(
            ids(&rank(&taste, vec![(famous, ()), (court, ())], 2))[0],
            "new"
        );
    }

    #[test]
    fn one_more_thing_in_common_never_lowers_a_score() {
        // The closest favourite shares three genres; another shares one, and
        // has the actor, director and theme the candidate may have as well.
        let close = prof("close", &["Drama", "Romance", "War"], 7.5);
        let mut other = prof("other", &["Drama", "Comedy", "Music"], 7.5);
        other.cast = vec!["Sam Star".into()];
        other.directors = vec!["Ada Vale".into()];
        other.themes = vec!["heist".into()];
        let history = [
            (favorited("close", "Close"), close),
            (watched("other", "Other"), other.clone()),
        ];
        let plain = prof("new", &["Drama", "Romance", "War"], 7.5);
        let mut actor = plain.clone();
        actor.cast = other.cast;
        let mut director = plain.clone();
        director.directors = other.directors;
        let mut theme = plain.clone();
        theme.themes = other.themes;
        for genres in [1.0, 2.0] {
            let mut taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
            taste.weights.genres = genres;
            let score = |p: &TitleProfile| rank(&taste, vec![(p.clone(), ())], 1)[0].score;
            for more in [&actor, &director, &theme] {
                let (less, more) = (score(&plain), score(more));
                assert!(more > less, "genres {genres}: {less} -> {more}");
            }
        }
    }

    #[test]
    fn a_subject_that_stands_out_in_a_large_library_counts_but_not_what_everybody_watches() {
        let title = |id: &str, genres: &[&str], subjects: &[&str]| {
            let mut p = prof(id, genres, 7.5);
            p.themes = subjects.iter().map(|s| (*s).to_owned()).collect();
            p
        };
        // 160 titles: 40 with superheroes, everyday subjects, and twelve old
        // heist films, none of them among the strongest favourites.
        let genres = [["Action", "Crime"], ["Comedy", "Drama"]];
        let mut history = Vec::new();
        for i in 0..160_u16 {
            let id = format!("t{i}");
            let everyday = format!("kw:{}", i % 9);
            let mut subjects = vec![everyday.as_str()];
            if i % 4 == 0 {
                subjects.push("superhero");
            }
            if i >= 148 {
                subjects.push("kw:heist");
            }
            let mut entry = watched(&id, &id);
            entry.signals.last_activity = NOW - i64::from(i) * 5 * 86_400;
            history.push((entry, title(&id, &genres[usize::from(i % 2)], &subjects)));
        }
        let mut taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        taste.theme_weights =
            HashMap::from([("kw:heist".to_owned(), 0.8), ("superhero".to_owned(), 0.5)]).into();
        let plain = taste.clone();
        assert!(plain.standing_themes().is_empty(), "nothing counted yet");
        // Superheroes are in 40 titles, but in as many of anybody's.
        taste.theme_fame = (0..9).map(|i| (format!("kw:{i}"), 18.0)).collect();
        taste.theme_fame.insert("superhero".into(), 40.0);
        taste.theme_fame.insert("kw:heist".into(), 3.0);
        let standing: Vec<&str> = taste
            .standing_themes()
            .iter()
            .map(|(k, _)| k.as_str())
            .collect();
        assert_eq!(standing, ["kw:heist"]);

        let mut famous = title("famous", &["Action", "Crime"], &["kw:other"]);
        famous.popularity = Some(30_000.0);
        famous.rating = Some(8.3);
        let heist = title("heist", &["Action", "Crime"], &["kw:heist"]);
        let pool = vec![(famous, ()), (heist, ())];
        assert_eq!(ids(&rank(&plain, pool.clone(), 2))[0], "famous");
        assert_eq!(ids(&rank(&taste, pool, 2))[0], "heist");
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
        let mut lotr = prof("lotr", &["Adventure", "Drama", "Fantasy"], 8.9);
        lotr.themes = vec!["epic-fantasy".into()];
        let taste = TasteProfile::learn(
            &[(favorited("lotr", "The Lord of the Rings"), lotr)],
            ContentKind::Movie,
            NOW,
        );
        let mut hobbit = prof("hobbit", &["Adventure", "Drama", "Fantasy"], 7.8);
        hobbit.themes = vec!["epic-fantasy".into()];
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
        let mut arrival = prof("arrival", &["Drama", "Mystery", "Sci-Fi"], 7.9);
        arrival.themes = vec!["aliens".into()];
        let mut contact = prof("contact", &["Drama", "Mystery", "Sci-Fi"], 7.5);
        contact.themes = vec!["aliens".into()];
        let taste = TasteProfile::learn(
            &[(watched("arrival", "Arrival"), arrival)],
            ContentKind::Movie,
            NOW,
        );
        let ranked = rank(&taste, vec![(contact, ())], 10);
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
    fn a_title_is_never_named_for_shared_genres_alone() {
        let taste = TasteProfile::learn(
            &[(
                watched("seen", "Some Drama"),
                prof("seen", &["Crime", "Drama"], 8.4),
            )],
            ContentKind::Movie,
            NOW,
        );
        let same = prof("same", &["Crime", "Drama"], 8.0);
        let mut close = same.clone();
        close.imdb_id = "close".into();
        close.themes = vec!["heist".into()];
        let picks = rank(&taste, vec![(same, ())], 5);
        assert!(matches!(picks[0].reason, Reason::Genres(_)));
        // With a real link it is.
        let mut seen = prof("seen", &["Crime", "Drama"], 8.4);
        seen.themes = vec!["heist".into()];
        let taste = TasteProfile::learn(
            &[(watched("seen", "Some Drama"), seen)],
            ContentKind::Movie,
            NOW,
        );
        let picks = rank(&taste, vec![(close, ())], 5);
        assert_eq!(
            picks[0].reason,
            Reason::BecauseYouWatched("Some Drama".into())
        );
    }

    #[test]
    fn a_turn_for_a_smaller_interest_needs_more_than_its_genre() {
        // Sixteen crime films about heists and four war films about samurai.
        let title = |id: String, war: bool, themes: &[String]| {
            let genres: &[&str] = if war { &["War", "History"] } else { &["Crime"] };
            let mut p = prof(&id, genres, 7.5);
            p.themes = themes.to_vec();
            p
        };
        let subject = |war: bool| -> Vec<String> {
            let name = if war { "samurai" } else { "heist" };
            (0..5)
                .map(|i| format!("kw:{i}{}", name.len()))
                .chain([name.to_owned()])
                .collect()
        };
        let history: Vec<_> = (0..20)
            .map(|i| {
                let id = format!("seen{i}");
                (
                    watched(&id, &id),
                    title(id.clone(), i >= 16, &subject(i >= 16)),
                )
            })
            .collect();
        let mut taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        taste.theme_weights = [subject(true), subject(false)]
            .concat()
            .into_iter()
            .chain((0..20).map(|i| format!("kw:other{i}")))
            .map(|k| (k, 1.0))
            .collect::<HashMap<_, _>>()
            .into();
        assert!(taste.interests.len() > 1);
        let war_picks = |real: bool| {
            let mut pool = Vec::new();
            for i in 0..20 {
                pool.push((title(format!("crime{i}"), false, &subject(false)), ()));
                let other = vec![format!("kw:other{i}")];
                let themes = if real { subject(true) } else { other };
                // Famous and well rated, which must not be enough.
                let mut war = title(format!("war{i}"), true, &themes);
                war.rating = Some(8.6);
                war.popularity = Some(20_000.0);
                pool.push((war, ()));
            }
            ids(&rank(&taste, pool, 12))
                .iter()
                .filter(|id| id.starts_with("war"))
                .count()
        };
        assert!(war_picks(true) >= 2);
        assert_eq!(war_picks(false), 0);
    }

    #[test]
    fn a_private_subject_is_never_the_caption() {
        let themed = |id: &str, theme: &str| {
            let mut p = prof(id, &["Drama"], 7.5);
            p.themes = vec![theme.into()];
            p
        };
        for (theme, named) in [("addiction", false), ("vampire", true)] {
            let history: Vec<_> = (0..6)
                .map(|i| {
                    let id = format!("seen{i}");
                    (watched(&id, &id), themed(&id, theme))
                })
                .collect();
            let taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
            let pool = (0..8)
                .map(|i| (themed(&format!("new{i}"), theme), ()))
                .collect();
            let picks = rank(&taste, pool, 8);
            assert_eq!(
                picks
                    .iter()
                    .any(|p| p.reason == Reason::Theme(theme.into())),
                named,
                "{theme}"
            );
        }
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

    #[test]
    fn paired_and_subject_reasons_use_real_evidence() {
        let taste = vampire_fan();
        let mut p = prof("pair", &["Drama", "Fantasy", "Horror", "Action"], 8.0);
        p.themes = vec!["vampire".into()];
        let mut q = prof("other", &["Western"], 7.8);
        q.themes = vec!["vampire".into()];
        let picks = rank(&taste, vec![(p, ()), (q, ())], 2);
        assert!(matches!(&picks[0].reason,Reason::BasedOn(a,b) if a!=b));
        assert_eq!(picks[1].reason, Reason::Theme("vampire".into()));
    }

    #[test]
    fn fatigue_only_reorders_matches_and_repeated_opens_restore_them() {
        let mut t = sci_fi_fan();
        let pool = || {
            vec![
                (prof("a", &["Sci-Fi"], 7.8), ()),
                (prof("b", &["Sci-Fi"], 7.8), ()),
                (prof("c", &["Romance"], 9.0), ()),
            ]
        };
        t.apply_pick_activity(vec![("a".into(), 1, 0), ("c".into(), 5, 5)]);
        assert_eq!(ids(&rank(&t, pool(), 30)), ["a", "b"]);
        t.apply_pick_activity(vec![("a".into(), 4, 0)]);
        assert_eq!(ids(&rank(&t, pool(), 30)), ["b", "a"]);
        t.apply_pick_activity(vec![("a".into(), 5, 2)]);
        assert_eq!(ids(&rank(&t, pool(), 30)), ["a", "b"]);
    }

    /// Twenty crime thrillers plus two war films, ranked against more of both.
    /// Returns how many war films reach the first twelve picks.
    fn war_picks_with(war_directors: [&str; 2]) -> usize {
        let mut history = Vec::new();
        for i in 0..20 {
            let id = format!("crime{i}");
            let mut p = prof(&id, &["Crime", "Thriller"], 7.5);
            p.directors = vec![format!("Crime Director {i}")];
            history.push((watched(&id, &id), p));
        }
        for (i, director) in war_directors.into_iter().enumerate() {
            let id = format!("war{i}");
            let mut p = prof(&id, &["War", "History"], 7.5);
            p.directors = vec![director.into()];
            history.push((watched(&id, &id), p));
        }
        let taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        let mut pool = Vec::new();
        for i in 0..20 {
            pool.push((
                prof(&format!("new-crime{i}"), &["Crime", "Thriller"], 7.5),
                (),
            ));
            pool.push((prof(&format!("new-war{i}"), &["War", "History"], 7.5), ()));
        }
        ids(&rank(&taste, pool, 12))
            .iter()
            .filter(|id| id.starts_with("new-war"))
            .count()
    }

    #[test]
    fn a_few_stray_titles_do_not_claim_turns_from_the_main_taste() {
        assert_eq!(war_picks_with(["Some Director", "Other Director"]), 0);
    }

    #[test]
    fn a_small_interest_tied_by_one_director_keeps_its_turns() {
        assert!(war_picks_with(["Same Director", "Same Director"]) >= 2);
    }

    #[test]
    fn crossover_and_gem_reasons_require_two_interests_and_known_popularity() {
        let history = [
            (watched("a", "A"), prof("a", &["Crime"], 7.0)),
            (watched("b", "B"), prof("b", &["Sci-Fi"], 7.0)),
        ];
        let taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        let mut popular = prof("hit", &["Crime"], 8.2);
        popular.popularity = Some(1000.0);
        let gem = prof("gem", &["Crime"], 8.2);
        let mut unknown = prof("unknown", &["Crime"], 8.4);
        unknown.popularity = None;
        let blend = prof("both", &["Crime", "Sci-Fi"], 7.5);
        let picks = rank(
            &taste,
            vec![(popular, ()), (gem, ()), (unknown, ()), (blend, ())],
            30,
        );
        assert_eq!(picks.len(), 4);
        assert!(
            picks
                .iter()
                .any(|p| p.reason == Reason::Blend("Crime".into(), "Sci-Fi".into()))
        );
        assert!(
            picks
                .iter()
                .any(|p| p.profile.imdb_id == "gem" && matches!(p.reason, Reason::Gem(_)))
        );
        assert!(
            !picks
                .iter()
                .any(|p| p.profile.imdb_id == "unknown" && matches!(p.reason, Reason::Gem(_)))
        );
    }

    #[test]
    fn diversity_never_displaces_personal_matches_with_generic_popularity() {
        let history: Vec<_> = (0..40)
            .map(|i| {
                let id = format!("watch{i}");
                (
                    watched(&id, &id),
                    prof(&id, &[if i < 20 { "Horror" } else { "Crime" }], 7.5),
                )
            })
            .collect();
        let taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        let pool = (0..90)
            .map(|i| {
                let genres: &[&str] = match i / 30 {
                    0 => &["Horror", "Mystery"],
                    1 => &["Crime", "Thriller"],
                    _ => &["Romance"],
                };
                (prof(&format!("film{i}"), genres, 7.5), i)
            })
            .collect();
        let picks = rank(&taste, pool, 30);
        assert_eq!(picks.len(), 30);
        assert_eq!(picks.iter().filter(|p| p.item >= 60).count(), 0);
        assert!((13..=17).contains(&picks.iter().filter(|p| p.item < 30).count()));
    }

    #[test]
    fn one_old_cross_kind_watch_does_not_claim_reserved_slots() {
        let mut history: Vec<_> = (0..39)
            .map(|i| {
                let id = format!("watch{i}");
                (watched(&id, &id), prof(&id, &["Horror"], 7.5))
            })
            .collect();
        let mut old = watched("old", "Old");
        old.kind = ContentKind::Show;
        old.signals.last_activity = NOW - 3650 * 86400;
        history.push((old, prof("old", &["Romance"], 7.5)));
        let t = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        let pool = (0..55)
            .map(|i| {
                (
                    if i < 40 {
                        prof(&format!("film{i}"), &["Horror"], 7.5)
                    } else {
                        prof(&format!("film{i}"), &["Romance"], 9.0)
                    },
                    i,
                )
            })
            .collect();
        let picks = rank(&t, pool, 30);
        assert!(picks.iter().take(12).all(|p| p.item < 40));
    }

    #[test]
    fn most_makes_a_familiar_person_or_subject_count_even_in_a_strong_pool() {
        let mut taste = sci_fi_fan();
        taste.weights.genres = 2.0;
        taste.makers.insert("maker".into(), 3.0);
        taste.cast.insert("actor".into(), 3.0);
        taste.themes.insert("heist".into(), 1.0);
        let plain = prof("plain", &["Action", "Adventure", "Sci-Fi"], 8.0);
        for signal in ["maker", "actor", "heist"] {
            let mut matched = plain.clone();
            matched.imdb_id = "matched".into();
            let mut tuned = taste.clone();
            match signal {
                "maker" => {
                    matched.directors.push(signal.into());
                    tuned.weights.makers = 2.0;
                }
                "actor" => {
                    matched.cast.push(signal.into());
                    tuned.weights.cast = 2.0;
                }
                _ => {
                    matched.themes.push(signal.into());
                    tuned.weights.themes = 2.0;
                }
            }
            let score =
                |t: &TasteProfile, p: &TitleProfile| rank(t, vec![(p.clone(), ())], 1)[0].score;
            assert_eq!(score(&taste, &plain), score(&tuned, &plain));
            assert!(
                score(&tuned, &matched) > 1.2 * score(&taste, &matched),
                "{signal}"
            );
        }
    }

    #[test]
    fn era_most_can_outweigh_a_shared_director_in_either_direction() {
        for (usual, distant) in [(2018, 1986), (1986, 2018)] {
            let mut seed = prof("seed", &["Crime", "Drama"], 7.5);
            seed.year = Some(usual);
            seed.directors.push("Director".into());
            seed.cast.push("Actor".into());
            let mut taste =
                TasteProfile::learn(&[(watched("seed", "Seed"), seed)], ContentKind::Movie, NOW);
            taste.weights.genres = 2.0;
            let mut close = prof("close", &["Crime", "Drama"], 7.5);
            close.year = Some(usual);
            let mut far = prof("far", &["Crime", "Drama"], 7.5);
            far.year = Some(distant);
            far.directors.push("Director".into());
            far.cast.push("Actor".into());
            let pool = vec![(close, ()), (far, ())];
            assert_eq!(ids(&rank(&taste, pool.clone(), 2)), ["far", "close"]);
            taste.weights.era = 2.0;
            // A preference, so the other film remains available in a small pool.
            assert_eq!(ids(&rank(&taste, pool, 2)), ["close", "far"]);
        }
    }

    #[test]
    fn more_era_does_not_reserve_a_discovery_slot_for_a_distant_year() {
        let mut taste = sci_fi_fan();
        taste.weights.genres = 2.0;
        let pool: Vec<_> = (0..12)
            .map(|i| {
                let mut p = prof(&format!("film{i}"), &["Adventure", "Sci-Fi"], 8.0);
                if i >= 10 {
                    p.year = Some(1986);
                }
                (p, i)
            })
            .collect();
        assert!(rank(&taste, pool.clone(), 10)[6].item >= 10);
        taste.weights.era = 1.5;
        assert!(rank(&taste, pool, 10).iter().all(|p| p.item < 10));
    }

    #[test]
    fn familiarity_does_not_favor_an_unknown_over_equally_popular_matches() {
        let mut taste = sci_fi_fan();
        let mut known = prof("known", &["Adventure", "Sci-Fi"], 7.5);
        known.popularity = Some(5000.0);
        let mut unknown = prof("unknown", &["Adventure", "Sci-Fi"], 7.5);
        unknown.popularity = None;
        let pool = vec![(known, ()), (unknown, ())];
        let standard = rank(&taste, pool.clone(), 2);
        assert_eq!(ids(&standard), ["known", "unknown"]);
        for shift in [-1.0, 1.0] {
            taste.weights.familiarity = shift;
            let tuned = rank(&taste, pool.clone(), 2);
            assert_eq!(ids(&tuned), ids(&standard));
            assert_eq!(tuned[0].score, standard[0].score);
        }
    }

    #[test]
    fn most_themes_rewards_a_second_recurring_subject() {
        let mut taste = sci_fi_fan();
        for liked in &mut taste.liked {
            liked.profile.themes = vec!["kw:1".into(), "kw:2".into()];
        }
        taste.theme_weights = HashMap::from([("kw:1".into(), 1.0), ("kw:2".into(), 1.0)]).into();
        let boost = |themes: &[&str]| {
            let mut p = prof("candidate", &["Adventure", "Sci-Fi"], 7.5);
            p.themes = themes.iter().map(|s| (*s).to_owned()).collect();
            let mut tuned = taste.clone();
            tuned.weights.themes = 2.0;
            let score = |t: &TasteProfile| rank(t, vec![(p.clone(), ())], 1)[0].score;
            score(&tuned) / score(&taste)
        };
        assert!(boost(&["kw:1", "kw:2"]) > boost(&["kw:1"]) + 0.05);
    }

    #[test]
    fn stronger_ordering_preferences_change_the_leader_of_a_strong_pool() {
        let mut taste = sci_fi_fan();
        taste.weights.genres = 2.0;
        let mut favorite = prof("familiar", &["Adventure", "Sci-Fi"], 7.0);
        favorite.directors.push("Denis Villeneuve".into());
        let mut alternative = prof("alternative", &["Adventure", "Sci-Fi"], 8.5);
        let leader = |taste: &TasteProfile, a: &TitleProfile, b: &TitleProfile| {
            rank(taste, vec![(a.clone(), true), (b.clone(), false)], 1)[0].item
        };
        assert!(leader(&taste, &favorite, &alternative));
        taste.weights.rating = 2.0;
        assert!(!leader(&taste, &favorite, &alternative));

        taste.weights.rating = 1.0;
        alternative.rating = favorite.rating;
        for shift in [-1.0, 1.0] {
            favorite.popularity = Some(if shift < 0.0 { 100_000.0 } else { 10.0 });
            alternative.popularity = Some(if shift < 0.0 { 10.0 } else { 100_000.0 });
            taste.weights.familiarity = 0.0;
            assert!(leader(&taste, &favorite, &alternative));
            taste.weights.familiarity = shift;
            assert!(!leader(&taste, &favorite, &alternative));
        }
    }

    #[test]
    fn rotation_brings_in_new_titles_over_ten_days() {
        let mut taste = TasteProfile::learn(
            &[(watched("seed", "Seed"), prof("seed", &["Horror"], 7.5))],
            ContentKind::Movie,
            NOW,
        );
        let pool: Vec<_> = (0..100_u16)
            .map(|i| {
                let mut p = prof(&format!("film{i}"), &["Horror"], 8.8 - f32::from(i) * 0.015);
                p.themes.push("heist".into());
                (p, i)
            })
            .collect();
        let mut previous = HashSet::new();
        let mut unique = HashSet::new();
        for day in 0..10 {
            taste.day = day;
            let picks = rank(&taste, pool.clone(), 30);
            let today: HashSet<_> = picks.iter().map(|p| p.item).collect();
            assert_eq!(today.len(), 30);
            assert!(today.difference(&previous).count() >= 2);
            unique.extend(today.iter().copied());
            previous = today;
        }
        assert!(unique.len() >= 42);
    }

    #[test]
    fn rotating_slots_keep_the_head_stable_and_skip_unrelated_titles() {
        let mut taste = sci_fi_fan();
        let candidates: Vec<_> = (0..36)
            .map(|i| {
                let mut p = prof(&format!("film{i}"), &["Drama", "Mystery", "Sci-Fi"], 7.8);
                if i >= 6 {
                    p.themes.push("heist".into());
                }
                (p, ())
            })
            .collect();
        let first = rank(&taste, candidates.clone(), 20);
        let same = rank(&taste, candidates.clone(), 20);
        assert_eq!(ids(&first), ids(&same));
        taste.day += 1;
        let next = rank(&taste, candidates, 20);
        assert_eq!(ids(&first)[..6], ids(&next)[..6]);
        assert_ne!(ids(&first)[6], ids(&next)[6]);
        for i in [6, 13, 19] {
            assert!(!first[i].profile.themes.is_empty());
        }
    }

    #[test]
    fn matching_plot_breaks_a_tie_for_personal_picks() {
        let mut taste = sci_fi_fan();
        for l in &mut taste.liked {
            l.profile.plot = phoenix_catalog::plot::Plot::new("lost astronauts rescue colony");
        }
        let mut close = prof("z", &["Drama", "Mystery", "Sci-Fi"], 7.8);
        close.plot = taste.liked[0].profile.plot.clone();
        let far = prof("a", &["Drama", "Mystery", "Sci-Fi"], 7.8);
        assert_eq!(
            ids(&rank(&taste, vec![(far, ()), (close, ())], 2)),
            ["z", "a"]
        );
    }

    #[test]
    fn extra_anchor_index_finds_41st_anchor_and_scales_to_5000_titles() {
        // 5,000-title library: 4,999 Comedy films + 1 older Western at index #4,999
        // sharing a unique director and subject with the target candidate.
        let mut history: Vec<(HistoryEntry, TitleProfile)> = (0..4_999usize)
            .map(|i| {
                let id = format!("tt7{i:06}");
                let mut p = prof(&id, &["Comedy"], 7.2);
                p.directors = vec![format!("Comic {}", i % 40)];
                (watched(&id, &id), p)
            })
            .collect();
        let mut decisive = prof("tt8880001", &["Western"], 8.1);
        decisive.directors = vec!["Rare Auteur".into()];
        decisive.themes = vec!["frontier".into()];
        history.push((
            HistoryEntry {
                imdb_id: decisive.imdb_id.clone(),
                kind: ContentKind::Movie,
                title: "Dust Creek".into(),
                signals: Signals {
                    watched: true,
                    last_activity: NOW - 400 * 86_400,
                    ..Signals::default()
                },
            },
            decisive,
        ));
        let taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        // Twenty plot anchors and the hundred strongest others are compared one by one.
        assert_eq!(taste.liked.len(), phoenix_catalog::plot::MAX_ANCHORS);
        assert_eq!(taste.extra_anchors.len(), 100);

        let mut target = prof("tt8880002", &["Western"], 8.0);
        target.directors = vec!["Rare Auteur".into()];
        target.themes = vec!["frontier".into()];
        let mut candidates = vec![(target, ())];
        // Include a seen title from #4,998 and 100 plain comedies.
        candidates.push((prof("tt7004998", &["Comedy"], 8.5), ()));
        for i in 0..100usize {
            let mut c = prof(&format!("tt99{i:05}"), &["Comedy"], 7.0);
            c.directors = vec!["Stranger".into()];
            candidates.push((c, ()));
        }
        let picks = rank(&taste, candidates, 30);
        assert!(
            !picks.iter().any(|s| s.profile.imdb_id == "tt7004998"),
            "seen title from deep history must never leak"
        );
        assert!(
            picks.iter().any(|s| s.profile.imdb_id == "tt8880002"),
            "decisive 5000th anchor must surface its matching candidate"
        );
    }

    #[test]
    fn adding_unrelated_anchor_cannot_manufacture_independent_support() {
        let mut a = prof("tt1", &["Drama"], 7.8);
        a.directors = vec!["Pia One".into()];
        let mut unrelated = prof("tt2", &["Comedy"], 7.5);
        unrelated.directors = vec!["Other Dir".into()];
        unrelated.themes = vec!["cooking".into()];
        let mut cand = prof("tt9", &["Drama"], 7.8);
        cand.directors = vec!["Pia One".into()];

        let w = SignalWeights::default();
        let cand_norm = NormalizedTitle::from_profile(&cand);
        let a_norm = NormalizedTitle::from_profile(&a);
        let u_norm = NormalizedTitle::from_profile(&unrelated);
        let la = LikedTitle {
            kind: ContentKind::Movie,
            title: a.title.clone(),
            weight: 1.0,
            origin: LikeOrigin::Watched,
            interest: 0,
            profile: a.clone(),
        };
        let lu = LikedTitle {
            kind: ContentKind::Movie,
            title: unrelated.title.clone(),
            weight: 1.0,
            origin: LikeOrigin::Watched,
            interest: 0,
            profile: unrelated.clone(),
        };
        let sim_a = item_similarity_norm(&a_norm, &cand_norm, w);
        let sim_u = item_similarity_norm(&u_norm, &cand_norm, w);
        assert!(!sim_u.has_link);
        let mut s1 = SupportScratch {
            links: vec![(sim_a.total, sim_a, &la, &a_norm)],
            ..SupportScratch::default()
        };
        let (link1, sup1, ru1) = independent_support(&cand_norm, w, 1.0, &mut s1);
        let mut s2 = SupportScratch {
            links: vec![
                (sim_a.total, sim_a, &la, &a_norm),
                (sim_u.total, sim_u, &lu, &u_norm),
            ],
            ..SupportScratch::default()
        };
        let (link2, sup2, ru2) = independent_support(&cand_norm, w, 1.0, &mut s2);
        assert_eq!(sup1, 0.0);
        assert_eq!(sup2, 0.0);
        assert!((link1 - link2).abs() < 1e-6);
        assert!(ru1.is_none() && ru2.is_none());
    }

    #[test]
    fn repeated_same_director_across_three_films_does_not_stack_support() {
        let make = |id: &str, title: &str| {
            let mut p = prof(id, &["Drama"], 7.5);
            p.title = title.into();
            p.directors = vec!["Auteur Same".into()];
            p
        };
        let anchors = [
            make("tt1", "Autumn Glass"),
            make("tt2", "Winter Loom"),
            make("tt3", "Spring Bridge"),
        ];
        let norms: Vec<NormalizedTitle> =
            anchors.iter().map(NormalizedTitle::from_profile).collect();
        let liked: Vec<LikedTitle> = anchors
            .iter()
            .map(|p| LikedTitle {
                kind: ContentKind::Movie,
                title: p.title.clone(),
                weight: 1.0,
                origin: LikeOrigin::Watched,
                interest: 0,
                profile: p.clone(),
            })
            .collect();
        let cand = make("tt9", "Summer Clock");
        let cand_norm = NormalizedTitle::from_profile(&cand);
        let w = SignalWeights::default();
        let mut scratch = SupportScratch {
            links: liked
                .iter()
                .zip(&norms)
                .map(|(l, n)| {
                    let sim = item_similarity_norm(n, &cand_norm, w);
                    (sim.total, sim, l, n)
                })
                .collect(),
            ..SupportScratch::default()
        };
        let (_link, support, runner_up) = independent_support(&cand_norm, w, 1.0, &mut scratch);
        assert_eq!(
            support, 0.0,
            "three films linked solely by the same director must not add independent support"
        );
        assert!(runner_up.is_none());
    }

    #[test]
    fn disabled_signals_never_appear_in_reasons() {
        let mut h1 = prof("tt1", &["Drama"], 8.0);
        h1.directors = vec!["Nora Maker".into()];
        h1.cast = vec!["Sam Star".into()];
        h1.themes = vec!["heist".into()];
        let mut h2 = prof("tt2", &["Drama"], 8.0);
        h2.directors = vec!["Nora Maker".into()];
        h2.cast = vec!["Sam Star".into()];
        h2.themes = vec!["heist".into()];
        let history = vec![(watched("tt1", "One"), h1), (watched("tt2", "Two"), h2)];

        let mut cand = prof("tt9", &["Drama"], 8.0);
        cand.directors = vec!["Nora Maker".into()];
        cand.cast = vec!["Sam Star".into()];
        cand.themes = vec!["heist".into()];

        let mut taste_no_makers = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        taste_no_makers.weights = SignalWeights {
            makers: 0.0,
            ..SignalWeights::default()
        };
        let picks = rank(&taste_no_makers, vec![(cand.clone(), ())], 5);
        assert!(!matches!(picks[0].reason, Reason::From(_)));

        let mut taste_no_themes = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        taste_no_themes.weights = SignalWeights {
            themes: 0.0,
            makers: 0.0,
            cast: 0.0,
            ..SignalWeights::default()
        };
        let picks = rank(&taste_no_themes, vec![(cand, ())], 5);
        assert!(
            !matches!(
                picks[0].reason,
                Reason::From(_) | Reason::Starring(_) | Reason::Theme(_)
            ),
            "disabled makers/cast/themes must never be cited: {:?}",
            picks[0].reason
        );
    }

    #[test]
    fn r2_disabled_signals_produce_exact_score_reason_and_order_equality() {
        let mut anchor = prof("tt1", &["Drama", "Sci-Fi"], 7.8);
        anchor.title = "Orchard".into();
        anchor.year = Some(2020);
        anchor.directors = vec!["Dir Alpha".into()];
        anchor.cast = vec!["Actor One".into(), "Actor Two".into()];
        anchor.themes = vec!["vampire".into()];
        let history = vec![(watched("tt1", "Orchard"), anchor)];

        let run_pair = |weights: SignalWeights, a: TitleProfile, b: TitleProfile| {
            let mut taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
            taste.weights = weights;
            let sa = rank(&taste, vec![(a.clone(), ())], 10);
            let sb = rank(&taste, vec![(b.clone(), ())], 10);
            let both_ab = rank(&taste, vec![(a.clone(), ()), (b.clone(), ())], 10);
            let both_ba = rank(&taste, vec![(b, ()), (a, ())], 10);
            (sa, sb, both_ab, both_ba)
        };

        let base = |id: &str| {
            let mut p = prof(id, &["Drama"], 7.4);
            p.title = "Island".into();
            p.year = Some(2020);
            p.directors = vec!["Dir Other".into()];
            p.cast = vec!["Actor Other".into()];
            p.themes = vec!["heist".into()];
            p.popularity = Some(5_000.0);
            p
        };

        // 1) Themes Off (exact R2 reproduction: vampire vs heist must match bit-for-bit).
        let mut t_match = base("tt2");
        t_match.themes = vec!["vampire".into()];
        let t_other = base("tt3");
        let off = SignalWeights {
            themes: 0.0,
            ..SignalWeights::default()
        };
        let (sa, sb, _, _) = run_pair(off, t_match.clone(), t_other.clone());
        assert_eq!(sa.len(), 1);
        assert_eq!(sb.len(), 1);
        assert_eq!(sa[0].score, sb[0].score, "themes Off leaked into score");
        assert_eq!(sa[0].reason, sb[0].reason, "themes Off leaked into reason");
        // Verify min < default < max progression when enabled.
        let mut prev = f32::NEG_INFINITY;
        for w in [0.5_f32, 1.0, 2.0] {
            let (m, o, _, _) = run_pair(
                SignalWeights {
                    themes: w,
                    ..SignalWeights::default()
                },
                t_match.clone(),
                t_other.clone(),
            );
            let delta = m[0].score - o[0].score;
            assert!(
                delta > prev && delta > 0.0,
                "themes weight {w}: delta {delta} <= {prev}"
            );
            prev = delta;
        }

        // 2) Genres Off: two maker-matched candidates differing only in genres score identically.
        let mut g_match = base("tt2");
        g_match.directors = vec!["Dir Alpha".into()];
        g_match.genres = vec!["Drama".into(), "Sci-Fi".into()];
        let mut g_other = base("tt3");
        g_other.directors = vec!["Dir Alpha".into()];
        g_other.genres = vec!["Western".into()];
        let (sa, sb, _, _) = run_pair(
            SignalWeights {
                genres: 0.0,
                ..SignalWeights::default()
            },
            g_match.clone(),
            g_other.clone(),
        );
        assert_eq!(sa[0].score, sb[0].score, "genres Off leaked into score");
        assert_eq!(sa[0].reason, sb[0].reason, "genres Off leaked into reason");
        let mut prev = f32::NEG_INFINITY;
        for w in [0.5_f32, 1.0, 2.0] {
            let (m, o, _, _) = run_pair(
                SignalWeights {
                    genres: w,
                    ..SignalWeights::default()
                },
                g_match.clone(),
                g_other.clone(),
            );
            let delta = m[0].score - o[0].score;
            assert!(
                delta > prev && delta > 0.0,
                "genres weight {w}: delta {delta} <= {prev}"
            );
            prev = delta;
        }

        // 3) Makers Off: differing only in director must score and order identically.
        let mut m_match = base("tt2");
        m_match.directors = vec!["Dir Alpha".into()];
        let m_other = base("tt3");
        let (sa, sb, _, _) = run_pair(
            SignalWeights {
                makers: 0.0,
                ..SignalWeights::default()
            },
            m_match.clone(),
            m_other.clone(),
        );
        assert_eq!(sa[0].score, sb[0].score, "makers Off leaked into score");
        assert_eq!(sa[0].reason, sb[0].reason, "makers Off leaked into reason");
        let mut prev = f32::NEG_INFINITY;
        for w in [0.5_f32, 1.0, 2.0] {
            let (m, o, _, _) = run_pair(
                SignalWeights {
                    makers: w,
                    ..SignalWeights::default()
                },
                m_match.clone(),
                m_other.clone(),
            );
            let delta = m[0].score - o[0].score;
            assert!(
                delta > prev && delta > 0.0,
                "makers weight {w}: delta {delta} <= {prev}"
            );
            prev = delta;
        }

        // 4) Cast Off: differing only in cast must score and explain identically.
        let mut c_match = base("tt2");
        c_match.cast = vec!["Actor One".into(), "Actor Two".into()];
        let c_other = base("tt3");
        let (sa, sb, _, _) = run_pair(
            SignalWeights {
                cast: 0.0,
                ..SignalWeights::default()
            },
            c_match.clone(),
            c_other.clone(),
        );
        assert_eq!(sa[0].score, sb[0].score, "cast Off leaked into score");
        assert_eq!(sa[0].reason, sb[0].reason, "cast Off leaked into reason");
        let mut prev = f32::NEG_INFINITY;
        for w in [0.5_f32, 1.0, 2.0] {
            let (m, o, _, _) = run_pair(
                SignalWeights {
                    cast: w,
                    ..SignalWeights::default()
                },
                c_match.clone(),
                c_other.clone(),
            );
            let delta = m[0].score - o[0].score;
            assert!(
                delta > prev && delta > 0.0,
                "cast weight {w}: delta {delta} <= {prev}"
            );
            prev = delta;
        }

        // 5) Era Off: 2020 vs 1960 must score and explain identically.
        let mut e_near = base("tt2");
        e_near.year = Some(2020);
        let mut e_far = base("tt3");
        e_far.year = Some(1960);
        let (sa, sb, _, _) = run_pair(
            SignalWeights {
                era: 0.0,
                ..SignalWeights::default()
            },
            e_near.clone(),
            e_far.clone(),
        );
        assert_eq!(sa[0].score, sb[0].score, "era Off leaked into score");
        assert_eq!(sa[0].reason, sb[0].reason, "era Off leaked into reason");
        let mut prev = f32::NEG_INFINITY;
        for w in [0.5_f32, 1.0, 2.0] {
            let (m, o, _, _) = run_pair(
                SignalWeights {
                    era: w,
                    ..SignalWeights::default()
                },
                e_near.clone(),
                e_far.clone(),
            );
            let delta = m[0].score - o[0].score;
            assert!(
                delta > prev && delta > 0.0,
                "era weight {w}: delta {delta} <= {prev}"
            );
            prev = delta;
        }

        // 6) Rating Off: 6.0 vs 8.4 (both >= 5.0 structural floor) must score
        //    and explain identically (no Gem promotion leak), while < 5.0 is still dropped.
        let mut r_hi = base("tt2");
        r_hi.rating = Some(8.4);
        let mut r_mid = base("tt3");
        r_mid.rating = Some(6.0);
        let mut r_bad = base("tt4");
        r_bad.rating = Some(4.2);
        let rating_off = SignalWeights {
            rating: 0.0,
            ..SignalWeights::default()
        };
        let (sa, sb, _, _) = run_pair(rating_off, r_hi.clone(), r_mid.clone());
        assert_eq!(sa[0].score, sb[0].score, "rating Off leaked into score");
        assert_eq!(sa[0].reason, sb[0].reason, "rating Off leaked into reason");
        let mut taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        taste.weights = rating_off;
        assert!(
            rank(&taste, vec![(r_bad, ())], 10).is_empty(),
            "structural < 5.0 floor must still drop poor titles with rating Off"
        );
        let mut prev = f32::NEG_INFINITY;
        for w in [0.5_f32, 1.0, 2.0] {
            let (m, o, _, _) = run_pair(
                SignalWeights {
                    rating: w,
                    ..SignalWeights::default()
                },
                r_hi.clone(),
                r_mid.clone(),
            );
            let delta = m[0].score - o[0].score;
            assert!(
                delta > prev && delta > 0.0,
                "rating weight {w}: delta {delta} <= {prev}"
            );
            prev = delta;
        }
    }

    #[test]
    fn signal_off_ignores_matches_beyond_the_twenty_strongest_titles() {
        // Twenty-four favorites fill the strongest anchors; the one watched
        // title that shares a person or theme sits in the extra index.
        let mut history: Vec<_> = (0..24)
            .map(|i| {
                let id = format!("tt1{i:02}");
                let mut p = prof(&id, &["Crime", "Mystery"], 7.4);
                p.title = format!("Night Case {i}");
                (favorited(&id, &p.title), p)
            })
            .collect();
        let mut far = prof("tt200", &["Crime", "Drama", "Mystery"], 7.4);
        far.title = "Harbor Lights".into();
        far.directors = vec!["Dir Alpha".into()];
        far.writers = vec!["Writer Alpha".into()];
        far.cast = vec!["Actor One".into(), "Actor Two".into()];
        far.themes = vec!["heist".into()];
        history.push((watched("tt200", "Harbor Lights"), far.clone()));

        let run = |weights: SignalWeights, p: &TitleProfile| {
            let mut taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
            assert!(
                taste
                    .extra_anchors
                    .iter()
                    .any(|l| l.profile.imdb_id == "tt200"),
                "fixture: Harbor Lights must be an extra anchor"
            );
            taste.weights = weights;
            rank(&taste, vec![(p.clone(), ())], 10)
        };
        let mut plain = prof("tt300", &["Crime", "Drama", "Mystery"], 7.8);
        plain.title = "Island".into();
        plain.directors = vec!["Dir Other".into()];
        plain.popularity = Some(5_000.0);
        let on = SignalWeights::default();
        let with = |edit: &dyn Fn(&mut TitleProfile)| {
            let mut p = plain.clone();
            edit(&mut p);
            p
        };
        let cases = [
            (
                "directors",
                SignalWeights { makers: 0.0, ..on },
                with(&|p| p.directors.clone_from(&far.directors)),
            ),
            (
                "writers",
                SignalWeights { makers: 0.0, ..on },
                with(&|p| p.writers.clone_from(&far.writers)),
            ),
            (
                "cast",
                SignalWeights { cast: 0.0, ..on },
                with(&|p| p.cast.clone_from(&far.cast)),
            ),
            (
                "themes",
                SignalWeights { themes: 0.0, ..on },
                with(&|p| p.themes.clone_from(&far.themes)),
            ),
        ];
        for (name, off, matching) in cases {
            assert_ne!(
                run(on, &matching)[0].score,
                run(on, &plain)[0].score,
                "{name}: the match must count while the signal is on"
            );
            let (a, b) = (run(off, &matching), run(off, &plain));
            assert_eq!(a[0].score, b[0].score, "{name} Off leaked into score");
            assert_eq!(a[0].reason, b[0].reason, "{name} Off leaked into reason");
        }
    }

    #[test]
    fn genres_off_never_explains_a_pick_with_genres() {
        let mut seed = prof("tt1", &["Action", "Adventure", "Fantasy"], 8.0);
        seed.cast = vec!["Actor One".into()];
        // One actor seen once, long ago, is too weak for a person caption.
        let mut long_ago = watched("tt1", "Seed");
        long_ago.signals.last_activity = NOW - 5 * 365 * 86_400;
        let mut taste = TasteProfile::learn(&[(long_ago, seed)], ContentKind::Movie, NOW);
        let mut pick = prof("tt2", &["Action", "Adventure", "Drama"], 8.6);
        pick.cast = vec!["Actor One".into(), "Actor Two".into()];
        pick.popularity = Some(9_000.0);

        let on = rank(&taste, vec![(pick.clone(), ())], 10);
        assert!(
            matches!(&on[0].reason, Reason::Genres(g) if !g.is_empty()),
            "got {:?}",
            on[0].reason
        );

        taste.weights.genres = 0.0;
        let off = rank(&taste, vec![(pick, ())], 10);
        assert_eq!(off[0].reason, Reason::Starring("Actor One".into()));
    }

    #[test]
    fn genres_off_leaves_the_caption_empty_without_another_clue() {
        // Linked only by a raw keyword, which has no name to show.
        let keyword = || vec!["Q7001".to_owned()];
        let mut seed = prof("tt1", &["Action", "Fantasy"], 8.0);
        seed.themes = keyword();
        let mut taste =
            TasteProfile::learn(&[(watched("tt1", "Seed"), seed)], ContentKind::Movie, NOW);
        taste.weights.genres = 0.0;
        let mut pick = prof("tt2", &["Drama"], 8.6);
        pick.themes = keyword();
        pick.popularity = Some(9_000.0);
        let off = rank(&taste, vec![(pick, ())], 10);
        assert_eq!(off[0].reason, Reason::Genres(Vec::new()));
        assert_eq!(off[0].reason.label(), "");
    }

    #[test]
    fn genres_off_names_a_title_only_for_enough_evidence() {
        // Counted subjects without a name of their own. The pick shares some of
        // them with the watched title, and its story if they are really alike.
        let title = |id: &str, genre: &str, subjects: usize, plot: &str| {
            let mut p = prof(id, &[genre], 8.0);
            p.themes = (0..subjects).map(|i| format!("kw:{i}")).collect();
            p.plot = phoenix_catalog::plot::Plot::new(plot);
            p.countries = vec!["Norway".into()];
            p.popularity = Some(9_000.0);
            p
        };
        let story = "A lighthouse keeper repairs clocks for smuggled violins";
        let caption = |subjects: usize, plot: &str, genres: f32| {
            let seed = title("tt1", "Fantasy", 40, story);
            let mut taste =
                TasteProfile::learn(&[(watched("tt1", "Seed"), seed)], ContentKind::Movie, NOW);
            taste.weights.genres = genres;
            let weights = (0..40).map(|i| (format!("kw:{i}"), 1.0));
            taste.theme_weights = weights.collect::<HashMap<_, _>>().into();
            let pick = title("tt2", "Drama", subjects, plot);
            let mut picks = rank(&taste, vec![(pick, ())], 10);
            picks.remove(0).reason
        };
        let named = Reason::BecauseYouWatched("Seed".into());
        assert_eq!(caption(40, story, 1.0), named);
        assert_eq!(caption(40, story, 0.0), named);
        // A weak link is none with genres on, and says nothing without them.
        assert_eq!(caption(4, "", 1.0), Reason::Genres(vec!["Drama".into()]));
        assert_eq!(caption(4, "", 0.0), Reason::Genres(Vec::new()));
    }

    #[test]
    fn how_much_evidence_names_a_title_depends_on_what_is_known_about_subjects() {
        let sim = |total: f32, counted: bool| ItemSim {
            total,
            loose: 0.0,
            genre: 0.0,
            has_link: true,
            same_franchise: false,
            pair: PairMatch {
                theme_fit: counted.then_some(0.5),
                ..PairMatch::default()
            },
            plot_link: false,
        };
        for (counted, facts, enough) in [
            (true, false, NAMED_EVIDENCE),
            (true, true, NAMED_BY_FACTS),
            (false, false, 0.45),
        ] {
            assert!(sim(enough, counted).names_title(facts), "{enough}");
            assert!(!sim(enough - 0.01, counted).names_title(facts), "{enough}");
            let unlinked = ItemSim {
                has_link: false,
                ..sim(1.0, counted)
            };
            assert!(!unlinked.names_title(facts));
            // A sequel is reason enough.
            let sequel = ItemSim {
                same_franchise: true,
                ..sim(0.1, counted)
            };
            assert!(sequel.names_title(facts));
        }
    }

    #[test]
    fn r7_unknown_rating_is_neutral_below_good_and_above_known_poor() {
        let anchor = prof("tt1", &["Drama", "Sci-Fi"], 7.6);
        let taste =
            TasteProfile::learn(&[(watched("tt1", "Seed"), anchor)], ContentKind::Movie, NOW);
        let good = prof("tt2", &["Drama", "Sci-Fi"], 7.8);
        let mut unrated = prof("tt3", &["Drama", "Sci-Fi"], 7.0);
        unrated.rating = None;
        let mediocre = prof("tt4", &["Drama", "Sci-Fi"], 5.3);
        let bad = prof("tt5", &["Drama", "Sci-Fi"], 4.5);

        let picks = rank(
            &taste,
            vec![(bad, ()), (mediocre, ()), (unrated, ()), (good, ())],
            10,
        );
        let ids: Vec<&str> = picks.iter().map(|s| s.profile.imdb_id.as_str()).collect();
        assert_eq!(
            ids,
            ["tt2", "tt3", "tt4"],
            "good rated > unknown > mediocre; < 5.0 dropped"
        );
    }

    #[test]
    #[ignore = "offline ranking benchmark, run in release mode"]
    #[allow(clippy::print_stdout)]
    fn offline_ranking_cost() {
        let profile = |i: usize| {
            let mut p = prof(&format!("tt{i}"), &["Adventure", "Drama", "Sci-Fi"], 7.8);
            p.plot = phoenix_catalog::plot::Plot::new(&format!(
                "A stranded crew crosses the galaxy looking for a lost civilization on planet {i} before returning to Earth"
            ));
            p.directors = vec![format!("Director {}", i % 17)];
            p.cast = (0..4).map(|a| format!("Actor {}", (i + a) % 61)).collect();
            p.themes = vec!["space".into(), format!("Q{i}")];
            p
        };
        let history: Vec<_> = (0..40)
            .map(|i| {
                let p = profile(i);
                (watched(&p.imdb_id, &p.title), p)
            })
            .collect();
        let mut timings = Vec::new();
        let start = std::time::Instant::now();
        let pool: Vec<_> = (40..440).map(profile).collect();
        let setup = start.elapsed();
        for _ in 0..31 {
            let start = std::time::Instant::now();
            let taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
            let picks = rank_borrowed(&taste, pool.iter().map(|p| (p, ())).collect(), 30);
            timings.push(start.elapsed());
            assert_eq!(picks.len(), 30);
        }
        let first = timings.remove(0);
        timings.sort_unstable();
        println!(
            "Top Picks (40 history, 400 candidates, 30 picks) profile setup {setup:?}, first {first:?}, median {:?}, p95 {:?}",
            timings[15], timings[28]
        );
    }
}
