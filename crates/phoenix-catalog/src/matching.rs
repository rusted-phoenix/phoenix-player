//! Shared normalized title representation and pairwise feature matching.
//!
//! Used by both `phoenix-catalog` ("More Like This") and `phoenix-recommend`
//! (personal Home picks) so genre lift, role deduplication, franchise stems,
//! theme specificity, and format guards stay consistent across every surface.

use crate::similar::{TitleProfile, franchise_stem, genre_weight, same_franchise, shared_genres};
use crate::themes::is_strong_subject;
use std::cmp::Ordering;
use std::collections::HashMap;

/// 64-bit FNV-1a hash of a normalized lowercase key for fast sorted-merge checks.
#[inline]
pub(crate) fn fnv64(s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Normalizes a feature string (genre, person, country) for comparison.
#[inline]
pub fn normalize_key(s: &str) -> String {
    s.trim().to_lowercase()
}

/// The people a title is "by": its directors, or for shows (where Cinemeta
/// leaves `directors` empty and lists creators under `writers`) its writers.
pub fn title_makers(p: &TitleProfile) -> &[String] {
    if p.directors.is_empty() {
        &p.writers
    } else {
        &p.directors
    }
}

/// Pre-normalized, sorted, deduplicated metadata for one title.
/// Normalized once per title so repeated pairwise comparisons avoid heap
/// allocations and string re-lowercasing.
#[derive(Debug, Clone)]
pub struct NormalizedTitle {
    /// Sorted unique lowercase genres.
    pub genres: Vec<String>,
    genre_hashes: Vec<(u64, f32)>,
    /// Total genre lift mass (`sum(genre_weight(g))`).
    pub genre_mass: f32,
    /// Sorted unique lowercase directors/creators.
    pub makers: Vec<String>,
    maker_hashes: Vec<u64>,
    /// Sorted unique lowercase writers excluding people already in [`Self::makers`].
    pub writers: Vec<String>,
    writer_hashes: Vec<u64>,
    /// Sorted unique lowercase cast.
    pub cast: Vec<String>,
    cast_hashes: Vec<u64>,
    /// Sorted unique lowercase countries.
    pub countries: Vec<String>,
    country_hashes: Vec<u64>,
    /// Normalized franchise stem of the title.
    pub stem: String,
    /// Sorted unique theme keys (concepts + niche ids).
    pub themes: Vec<String>,
    theme_hashes: Vec<(u64, f32)>,
    /// Added theme weights and how much shared ones prove, once they count by
    /// rarity ([`Self::weigh_themes`]).
    theme_mass: Option<(f32, ThemeEvidence)>,
    /// Whether the title is animated.
    pub is_animation: bool,
    /// Whether the title is a documentary.
    pub is_documentary: bool,
}

impl NormalizedTitle {
    /// Normalizes `p` once into sorted, deduplicated keys and precomputed hashes.
    pub fn from_profile(p: &TitleProfile) -> Self {
        fn unique(mut items: Vec<String>) -> Vec<String> {
            items.retain(|s| !s.is_empty());
            items.sort_unstable();
            items.dedup();
            items
        }
        fn hashes(items: &[String]) -> Vec<u64> {
            let mut h: Vec<u64> = items.iter().map(|s| fnv64(s)).collect();
            h.sort_unstable();
            h.dedup();
            h
        }
        let norm_set = |items: &[String]| unique(items.iter().map(|s| normalize_key(s)).collect());
        let genres = norm_set(&p.genres);
        let mut genre_hashes: Vec<(u64, f32)> =
            genres.iter().map(|g| (fnv64(g), genre_weight(g))).collect();
        genre_hashes.sort_unstable_by_key(|(h, _)| *h);
        let makers = norm_set(title_makers(p));
        let mut writers = norm_set(&p.writers);
        writers.retain(|w| makers.binary_search(w).is_err());
        let cast = norm_set(&p.cast);
        let countries = norm_set(&p.countries);
        let themes = unique(p.themes.iter().map(|t| t.trim().to_owned()).collect());
        let mut theme_hashes: Vec<(u64, f32)> = themes
            .iter()
            .map(|t| (fnv64(t), if is_strong_subject(t) { 1.0 } else { 0.5 }))
            .collect();
        theme_hashes.sort_unstable_by_key(|(h, _)| *h);
        Self {
            is_animation: genres.iter().any(|g| g == "animation"),
            is_documentary: genres.iter().any(|g| g == "documentary"),
            genre_mass: genre_hashes.iter().map(|(_, w)| *w).sum(),
            genre_hashes,
            genres,
            maker_hashes: hashes(&makers),
            makers,
            writer_hashes: hashes(&writers),
            writers,
            cast_hashes: hashes(&cast),
            cast,
            country_hashes: hashes(&countries),
            countries,
            stem: franchise_stem(&p.title),
            theme_hashes,
            theme_mass: None,
            themes,
        }
    }

    /// Lets themes count by how telling they are, so sharing a rare subject
    /// says more than sharing a common one.
    #[must_use]
    pub fn weigh_themes(mut self, weights: &ThemeWeights) -> Self {
        self.theme_hashes = self
            .themes
            .iter()
            .map(|t| (fnv64(t), weights.get(t).unwrap_or(UNKNOWN_THEME)))
            .filter(|(_, w)| *w > 0.0)
            .collect();
        self.theme_hashes.sort_unstable_by_key(|(h, _)| *h);
        let mass = self.theme_hashes.iter().map(|(_, w)| *w).sum();
        self.theme_mass = Some((mass, weights.evidence));
        self
    }

    /// True if `self` and `other` share at least one director/creator.
    #[inline]
    pub fn shares_maker(&self, other: &Self) -> bool {
        has_shared_u64(&self.maker_hashes, &other.maker_hashes)
    }

    /// Calls `f` with each shared director/creator hash (zero allocation).
    #[inline]
    pub fn for_each_shared_maker(&self, other: &Self, f: impl FnMut(u64)) {
        for_each_shared_u64(&self.maker_hashes, &other.maker_hashes, f);
    }

    /// Calls `f` with each shared non-maker writer hash (zero allocation).
    #[inline]
    pub fn for_each_shared_writer(&self, other: &Self, f: impl FnMut(u64)) {
        for_each_shared_u64(&self.writer_hashes, &other.writer_hashes, f);
    }

    /// Calls `f` with each shared cast hash (zero allocation).
    #[inline]
    pub fn for_each_shared_cast(&self, other: &Self, f: impl FnMut(u64)) {
        for_each_shared_u64(&self.cast_hashes, &other.cast_hashes, f);
    }

    /// Calls `f` with `(hash, weight)` for each shared theme key (zero allocation).
    #[inline]
    pub fn for_each_shared_theme(&self, other: &Self, mut f: impl FnMut(u64, f32)) {
        let (a, b) = (&self.theme_hashes, &other.theme_hashes);
        if a.is_empty() || b.is_empty() {
            return;
        }
        let (mut i, mut j) = (0, 0);
        while i < a.len() && j < b.len() {
            match a[i].0.cmp(&b[j].0) {
                Ordering::Less => i += 1,
                Ordering::Greater => j += 1,
                Ordering::Equal => {
                    f(a[i].0, a[i].1);
                    i += 1;
                    j += 1;
                }
            }
        }
    }
}

#[inline]
fn for_each_shared_u64(a: &[u64], b: &[u64], mut f: impl FnMut(u64)) {
    if a.is_empty() || b.is_empty() {
        return;
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                f(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
}

/// How much themes in common prove. It depends on how many a source lists for a
/// title.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeEvidence {
    /// Added to what both titles' themes weigh: one theme in common proves
    /// little when there are hardly any to compare.
    doubt: f32,
    /// How much more one says than a keyword.
    emphasis: f32,
}

impl ThemeEvidence {
    /// TMDB's keywords, about fifteen a title.
    pub(crate) const KEYWORDS: Self = Self {
        doubt: 2.0,
        emphasis: 1.0,
    };
    /// Wikidata's genres and subjects, about four a title, chosen by hand.
    pub(crate) const FACTS: Self = Self {
        doubt: 1.0,
        emphasis: 1.5,
    };

    /// How alike two titles' themes are as a whole, 0 to 1: what the `shared`
    /// ones weigh against all of `a` and all of `b`.
    pub(crate) fn fit(self, shared: f32, a: f32, b: f32) -> f32 {
        let all = ((a + self.doubt) * (b + self.doubt)).sqrt();
        (self.emphasis * shared / all).min(1.0)
    }
}

/// Weight of a theme nobody has counted.
const UNKNOWN_THEME: f32 = 0.8;

/// How telling themes are, 0 to 1 by theme key: a rare subject says more about
/// a taste than a common one. Empty when nothing is known about any.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeWeights {
    by_key: HashMap<String, f32>,
    evidence: ThemeEvidence,
}

impl ThemeWeights {
    pub(crate) fn new(by_key: HashMap<String, f32>, evidence: ThemeEvidence) -> Self {
        Self { by_key, evidence }
    }

    /// The weight of one theme, if it was asked for.
    pub fn get(&self, key: &str) -> Option<f32> {
        self.by_key.get(key).copied()
    }

    /// Whether nothing is known, so that themes can't count by rarity.
    pub fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }

    /// Whether the themes are Wikidata's. It lists few, so a single one in
    /// common makes two titles look very alike.
    pub fn are_facts(&self) -> bool {
        self.evidence == ThemeEvidence::FACTS
    }
}

/// Weights of TMDB keywords.
impl From<HashMap<String, f32>> for ThemeWeights {
    fn from(by_key: HashMap<String, f32>) -> Self {
        Self::new(by_key, ThemeEvidence::KEYWORDS)
    }
}

impl Default for ThemeWeights {
    fn default() -> Self {
        HashMap::new().into()
    }
}

/// Pure pairwise feature comparison between two [`NormalizedTitle`]s.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PairMatch {
    /// Weighted Jaccard genre overlap in `0.0..=1.0`.
    pub genre_overlap: f32,
    /// The same, but sharing a single broad genre says little however much of
    /// the two it is, `0.0..1.0`.
    pub genre_evidence: f32,
    /// Number of shared directors/creators.
    pub shared_makers: usize,
    /// Number of shared writers (excluding people already counted as makers).
    pub shared_writers: usize,
    /// Number of shared cast members.
    pub shared_cast: usize,
    /// Weighted sum of shared theme keys (concept 1.0, niche id 0.5), capped at 2.0.
    pub shared_themes: f32,
    /// How alike the themes are as a whole, 0 to 1, when both titles count
    /// them by rarity ([`NormalizedTitle::weigh_themes`]).
    pub theme_fit: Option<f32>,
    /// Number of shared production countries.
    pub shared_countries: usize,
    /// True when franchise stems match and at least one genre overlaps.
    pub same_franchise: bool,
    /// True when one title is animated and the other is live action.
    pub animation_mismatch: bool,
    /// True when one title is a documentary and the other is fiction.
    pub documentary_mismatch: bool,
}

impl PairMatch {
    /// Format-mismatch multiplier (`1.0` when formats agree).
    #[inline]
    pub fn format_factor(&self, anim_factor: f32, doc_factor: f32) -> f32 {
        let mut f = 1.0;
        if self.animation_mismatch {
            f *= anim_factor;
        }
        if self.documentary_mismatch {
            f *= doc_factor;
        }
        f
    }
}

fn shared_count_u64(a: &[u64], b: &[u64]) -> usize {
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let (mut i, mut j, mut n) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                n += 1;
                i += 1;
                j += 1;
            }
        }
    }
    n
}

fn has_shared_u64(a: &[u64], b: &[u64]) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => return true,
        }
    }
    false
}

fn shared_weighted_u64(a: &[(u64, f32)], b: &[(u64, f32)]) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let (mut i, mut j, mut sum) = (0, 0, 0.0_f32);
    while i < a.len() && j < b.len() {
        match a[i].0.cmp(&b[j].0) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                sum += a[i].1;
                i += 1;
                j += 1;
            }
        }
    }
    sum
}

/// Computes the exact feature overlap between two [`NormalizedTitle`]s.
pub fn match_titles(a: &NormalizedTitle, b: &NormalizedTitle) -> PairMatch {
    let overlap = shared_weighted_u64(&a.genre_hashes, &b.genre_hashes);
    let all_genres = a.genre_mass + b.genre_mass - overlap;
    let genre_overlap = if overlap > 0.0 {
        overlap / all_genres
    } else {
        0.0
    };
    let shared_makers = shared_count_u64(&a.maker_hashes, &b.maker_hashes);
    let shared_writers = shared_count_u64(&a.writer_hashes, &b.writer_hashes);
    let shared_cast = shared_count_u64(&a.cast_hashes, &b.cast_hashes);
    let shared_themes = shared_weighted_u64(&a.theme_hashes, &b.theme_hashes);
    let theme_fit = a.theme_mass.zip(b.theme_mass);
    let theme_fit = theme_fit.map(|((ma, by), (mb, _))| by.fit(shared_themes, ma, mb));
    let shared_countries = shared_count_u64(&a.country_hashes, &b.country_hashes);
    let franchise = genre_overlap > 0.0 && same_franchise(&a.stem, &b.stem);
    PairMatch {
        genre_overlap,
        genre_evidence: shared_genres(overlap, all_genres),
        shared_makers,
        shared_writers,
        shared_cast,
        shared_themes: shared_themes.min(2.0),
        theme_fit,
        shared_countries,
        same_franchise: franchise,
        animation_mismatch: a.is_animation != b.is_animation,
        documentary_mismatch: a.is_documentary != b.is_documentary,
    }
}

/// Returns the sorted keys present in both sorted slices `a` and `b`.
pub fn shared_keys<'a>(a: &'a [String], b: &'a [String]) -> Vec<&'a str> {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    short
        .iter()
        .filter(|k| long.binary_search(k).is_ok())
        .map(String::as_str)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(title: &str, genres: &[&str]) -> TitleProfile {
        TitleProfile {
            imdb_id: title.into(),
            title: title.into(),
            genres: genres.iter().map(|s| (*s).to_owned()).collect(),
            ..TitleProfile::default()
        }
    }

    #[test]
    fn normalizes_accented_and_non_latin_names_and_deduplicates_writer_directors() {
        let mut a = profile("Amélie", &["Comedy", "Romance", "comedy"]);
        a.directors = vec!["Jean-Pierre Jeunet".into(), "봉준호".into()];
        a.writers = vec!["Jean-Pierre Jeunet".into(), "Guillaume Laurant".into()];
        a.cast = vec!["Audrey Tautou".into()];
        a.themes = vec!["fairy-tale".into(), "Q12345".into()];

        let mut b = profile("Delicatessen", &["Comedy", "Sci-Fi"]);
        b.directors = vec!["  jean-pierre jeunet ".into()];
        b.writers = vec!["Jean-Pierre Jeunet".into(), "Guillaume Laurant".into()];
        b.cast = vec!["AUDREY TAUTOU".into()];
        b.themes = vec!["fairy-tale".into(), "Q12345".into()];

        let na = NormalizedTitle::from_profile(&a);
        let nb = NormalizedTitle::from_profile(&b);
        // Writer-director is not duplicated in writers; co-writer is retained.
        assert!(!na.writers.contains(&"jean-pierre jeunet".to_owned()));
        assert!(na.writers.contains(&"guillaume laurant".to_owned()));
        assert!(na.makers.contains(&"봉준호".to_owned()));

        let m = match_titles(&na, &nb);
        assert_eq!(m.shared_makers, 1);
        assert_eq!(m.shared_writers, 1);
        assert_eq!(m.shared_cast, 1);
        assert!((m.shared_themes - 1.5).abs() < 1e-6);
        assert!(m.genre_overlap > 0.0 && m.genre_overlap < 1.0);
        assert!(!m.same_franchise);
        assert!(!m.animation_mismatch && !m.documentary_mismatch);
    }

    #[test]
    fn franchise_requires_shared_genre_and_format_guards_detect_mismatches() {
        let a = NormalizedTitle::from_profile(&profile("Dune", &["Sci-Fi", "Adventure"]));
        let b = NormalizedTitle::from_profile(&profile("Dune: Part Two", &["Sci-Fi", "Drama"]));
        let doc = NormalizedTitle::from_profile(&profile("Dune: Making Of", &["Documentary"]));
        let anim = NormalizedTitle::from_profile(&profile("Dune", &["Animation", "Sci-Fi"]));

        assert!(match_titles(&a, &b).same_franchise);
        let doc_m = match_titles(&a, &doc);
        assert!(!doc_m.same_franchise);
        assert!(doc_m.documentary_mismatch);
        assert!((doc_m.format_factor(0.3, 0.2) - 0.2).abs() < 1e-6);

        let anim_m = match_titles(&a, &anim);
        assert!(anim_m.animation_mismatch);
        assert!((anim_m.format_factor(0.3, 0.2) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn a_rare_shared_theme_says_more_than_a_common_one() {
        let themed = |id: &str, themes: &[&str]| {
            let mut p = profile(id, &["Drama"]);
            p.themes = themes.iter().map(|t| (*t).to_owned()).collect();
            NormalizedTitle::from_profile(&p)
        };
        let weights: ThemeWeights =
            HashMap::from([("kw:1".to_owned(), 1.0), ("kw:2".to_owned(), 0.2)]).into();
        let seed = themed("A", &["kw:1", "kw:2"]).weigh_themes(&weights);
        let rare = themed("B", &["kw:1"]).weigh_themes(&weights);
        let common = themed("C", &["kw:2"]).weigh_themes(&weights);
        let fit = |o: &NormalizedTitle| match_titles(&seed, o).theme_fit.unwrap_or_default();
        assert!(fit(&rare) > 1.5 * fit(&common));
        // Even the same two subjects prove little; many in common prove a lot.
        assert!(fit(&seed) > fit(&rare) && fit(&seed) < 0.5);
        let many: Vec<String> = (10..30).map(|i| format!("kw:{i}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let every: HashMap<String, f32> = many.iter().map(|t| ((*t).to_owned(), 1.0)).collect();
        let long = themed("D", &many).weigh_themes(&every.into());
        assert!(match_titles(&long, &long).theme_fit.unwrap_or_default() > 0.9);
        // Wikidata lists few, so one of them already says a lot.
        let facts = ThemeWeights::new(weights.by_key.clone(), ThemeEvidence::FACTS);
        let [one, same] = ["A", "B"].map(|id| themed(id, &["kw:1"]).weigh_themes(&facts));
        let by_fact = match_titles(&one, &same).theme_fit.unwrap_or_default();
        assert!(by_fact > 0.7 && by_fact > 1.8 * fit(&rare));
        // Unweighed titles count themes by kind.
        let plain = themed("A", &["kw:1", "kw:2"]);
        assert_eq!(match_titles(&plain, &plain).theme_fit, None);
    }
}
