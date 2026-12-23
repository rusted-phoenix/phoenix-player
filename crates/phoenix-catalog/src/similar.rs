//! Content-based "More Like This" ranking for movies and shows.
//!
//! There is no keyless collaborative ("people who watched X also watched Y")
//! source, so recommendations are built from metadata the catalog already has.
//! The orchestration in `cinemeta.rs` gathers a candidate pool from several
//! independent sources (every genre of the seed, the director/creator's and lead
//! actors' filmographies, same-franchise titles, and the best-known titles that
//! share the seed's themes, see `themes.rs`); this module scores and orders that
//! pool. It is pure (no I/O) so the algorithm is unit-tested.
//!
//! With TMDB, where the rarity of every keyword is known, a candidate is scored
//! by what the evidence says together ([`Evidence::score`]):
//!
//! - **Likeness**: shared keywords by rarity, plus what the two stories have in
//!   common in words. The same director adds a little, the same film series a
//!   lot. It counts most, and more is not better above a point.
//! - **Genres**: sharing Drama alone says little, sharing three genres a lot.
//! - **Fame** mostly multiplies the likeness: a well-known title that is alike
//!   goes first, a well-known one that isn't gains almost nothing.
//! - Rating, language, years, cast, writer and audience rating break ties; a
//!   format mismatch (animated, documentary, family) costs points.
//!
//! With Cinemeta the score of a candidate is a sum (higher is better):
//!
//! | Signal | Weight |
//! |---|---|
//! | Weighted genre overlap (rare genres such as War or Western count more than Drama) | 0–4.0 |
//! | Shared themes ("vampire film", "time travel"; strongest full, each next half) | 4.2 per unit, plus up to 1.6 for plot overlap |
//! | Same director (movies) / creator (shows; Cinemeta lists them as writers) | +2.4 |
//! | Shared writer | +1.0 |
//! | Shared top-billed cast (per actor, max 3) | +0.9 each |
//! | Same franchise (title stem, e.g. "The Dark Knight" → "The Dark Knight Rises") | +1.6 |
//! | Release-year proximity (Gaussian, σ ≈ 12 years) | 0–1.0 |
//! | IMDb rating (5.5 → 0, 8.5+ → full); unrated 0 (unknown), below 5 −2.5 and more (knock-offs) | −5.0–1.4 |
//! | Catalog popularity (log-normalised within the pool) | 0–0.8 |
//! | Shared production country | +0.3 |
//! | Found by more than one source | +0.35 per extra source |
//!
//! Titles the user has already watched (`exclude`) never appear. Then two
//! guards: a format mismatch (animated ↔ live action, documentary ↔ fiction)
//! multiplies the score down hard, and a candidate with no genre in common
//! *and* no person, franchise or theme link is dropped. Finally a greedy
//! re-rank lowers titles from a director/franchise already picked, so a single
//! filmography or franchise can't fill the whole rail.

use crate::matching::{NormalizedTitle, match_titles};
use crate::themes::{self, SeedTheme};
use std::collections::HashSet;

/// Bit flag: candidate came from a genre catalog of the seed.
pub(crate) const FROM_GENRE: u8 = 1;
/// Bit flag: candidate came from a director/creator/actor search.
pub(crate) const FROM_PERSON: u8 = 1 << 1;
/// Bit flag: candidate came from a franchise/title search.
pub(crate) const FROM_TITLE: u8 = 1 << 2;
/// Bit flag: candidate came from a Wikidata theme search.
pub(crate) const FROM_THEME: u8 = 1 << 3;
/// Bit flag: candidate came from TMDB's `/recommendations` endpoint (candidate
/// retrieval only; excluded from the content multi-source bonus so candidate
/// discovery is measured independently from any scoring bonus).
pub(crate) const FROM_TMDB_RECS: u8 = 1 << 4;
/// Bit flag: candidate is in the seed's TMDB collection (with [`FROM_TITLE`]).
pub(crate) const FROM_COLLECTION: u8 = 1 << 5;

/// Score per unit of shared theme (one shared concept = 1 unit).
const THEME_WEIGHT: f32 = 4.2;

/// The metadata the ranking looks at, for the seed and every candidate.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TitleProfile {
    /// IMDb id ("tt…").
    pub imdb_id: String,
    /// Display title.
    pub title: String,
    /// Compact description terms shared across ranking passes.
    pub plot: crate::plot::Plot,
    /// Release / first-air year.
    pub year: Option<u16>,
    /// Genre names (any casing; compared case-insensitively).
    pub genres: Vec<String>,
    /// IMDb rating on a 0–10 scale.
    pub rating: Option<f32>,
    /// Catalog popularity score (unbounded, larger = more popular).
    pub popularity: Option<f64>,
    /// Directors.
    pub directors: Vec<String>,
    /// Writers (shows: creators usually live here).
    pub writers: Vec<String>,
    /// Top-billed cast.
    pub cast: Vec<String>,
    /// Production countries.
    pub countries: Vec<String>,
    /// What the title is about: curated theme keys (`"vampire"`, `"heist"`) and
    /// niche Wikidata genre/subject ids, sorted. From the plot blurb when the
    /// profile is built, plus Wikidata facets this device already knows
    /// ([`crate::CatalogClient::attach_known_themes`]); never fetched for it.
    pub themes: Vec<String>,
}

/// What is known about a candidate and the seed before and after looking it
/// up, and about a pick and a title the viewer likes; [`Evidence::score`] is
/// the same for all.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Evidence {
    /// Shared genres against all of both, 0 to 1 ([`shared_genres`]).
    pub genres: f32,
    /// How much says the two are about the same, 0 to [`MAX_LIKENESS`]
    /// ([`likeness`]).
    pub likeness: f32,
    /// How well known the candidate is, 0 to 1 ([`fame`]).
    pub fame: f32,
    /// How well it is rated, −1 to 1 ([`quality`]).
    pub quality: f32,
    /// Made in the same language.
    pub same_language: bool,
    /// Years of the seed and the candidate.
    pub years: (Option<u16>, Option<u16>),
    /// Only one of them is animated.
    pub animation_mismatch: bool,
    /// Only one of them is a documentary.
    pub documentary_mismatch: bool,
    /// Only one of them is for families.
    pub family_mismatch: bool,
}

/// Known well enough, about 1,300 votes: a blockbuster isn't more alike.
const ENOUGH_FAME: f32 = 0.6;

/// Likeness counts up to here: more evidence for the same doesn't help.
const MAX_LIKENESS: f32 = 1.2;

/// How much says that two titles are about the same: the shared subjects by
/// rarity (`subjects`) and what their stories have in common (`plot`), both 0
/// (nothing) to 1 (the same).
pub fn likeness(subjects: f32, plot: f32) -> f32 {
    0.8 * subjects.clamp(0.0, 1.0).sqrt() + 2.0 * plot
}

/// Shared genre weight added to both titles' genres, so sharing Drama alone
/// is little evidence and sharing three genres a lot, though both can be all
/// the genres the two have.
const GENRE_DOUBT: f32 = 1.0;

/// How alike two titles are by genre: the added weight of the `shared` genres
/// against `all` genres of both.
pub fn shared_genres(shared: f32, all: f32) -> f32 {
    if shared > 0.0 {
        shared / (all + GENRE_DOUBT)
    } else {
        0.0
    }
}

/// How well known a title with `votes` votes is, 0 to 1.
#[allow(clippy::cast_possible_truncation)] // a small logarithm
pub fn fame(votes: f64) -> f32 {
    if votes.is_finite() && votes > 0.0 {
        (((1.0 + votes).ln() / 12.0) as f32).min(1.0)
    } else {
        0.0
    }
}

/// How well a title is rated, −1 (4 and worse) to 1 (8 and better). A little
/// below average when hardly anyone rated it.
pub(crate) fn quality(rating: Option<f32>, votes: f64) -> f32 {
    match rating.filter(|r| (0.0..=10.0).contains(r)) {
        Some(r) if votes > 10.0 => ((r - 6.0) / 2.0).clamp(-1.0, 1.0),
        _ => -0.2,
    }
}

impl Evidence {
    /// How well the candidate goes with the seed, about 0 to 14.
    ///
    /// Being known counts mostly together with likeness: among films about the
    /// same the known one is the better pick, but fame alone is no reason, and
    /// more than [`ENOUGH_FAME`] is none either. `familiarity` (0.3 to 1.2,
    /// usually 0.8) is the viewer's setting, which moves that point.
    pub fn score(&self, familiarity: f32) -> f32 {
        let fame = self.fame.min(ENOUGH_FAME * familiarity / 0.8);
        let mut s = 4.0 * self.genres
            + self.likeness.min(MAX_LIKENESS) * (1.8 + 6.5 * fame)
            + 0.4 * fame
            + 0.6 * self.quality;
        for (applies, weight) in [
            (self.same_language, 1.0),
            (self.documentary_mismatch, -2.2),
            (self.animation_mismatch, -0.5),
            (self.family_mismatch, -0.3),
        ] {
            if applies {
                s += weight;
            }
        }
        s + match self.years {
            (Some(seed), Some(own)) => {
                let (seed, own) = (f32::from(seed), f32::from(own));
                let decades = (own - seed) / 12.0;
                // Someone opening a classic hardly means a recent film.
                let classic = seed < CLASSIC_BEFORE;
                let later = ((own - seed - 15.0) / 30.0).clamp(0.0, 1.0);
                0.4 * (-(decades * decades)).exp() - if classic { 0.8 * later } else { 0.0 }
            }
            _ => 0.12,
        }
    }
}

/// Films from before are classics, whose viewers look for others of the time.
const CLASSIC_BEFORE: f32 = 1981.0;

/// How a candidate compares with the seed on facts only TMDB has.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TmdbFit {
    /// Shared genres ([`shared_genres`]) by TMDB's own list.
    pub genres: f32,
    /// Shared keywords by rarity, 0 (none) to 1 (the same set).
    pub keywords: f32,
    /// Made in the same language.
    pub same_language: bool,
    /// Part of the same film collection.
    pub same_collection: bool,
    /// Rated for the same audience, if both ratings are known.
    pub same_certification: Option<bool>,
}

/// Score of a candidate found with TMDB. Weights are checked against lists of
/// good answers written by hand and what TMDB's audience watches together.
fn tmdb_score(
    fit: TmdbFit,
    pair: &crate::matching::PairMatch,
    plot: f32,
    seed: &TitleProfile,
    p: &TitleProfile,
    familiarity: f32,
) -> f32 {
    let votes = p.popularity.unwrap_or(0.0);
    let mut likeness = likeness(fit.keywords, plot);
    if pair.shared_makers > 0 {
        likeness += MAKER_LIKENESS;
    }
    if fit.same_collection {
        likeness += SERIES_LIKENESS;
    }
    let mut s = Evidence {
        genres: fit.genres,
        likeness,
        fame: fame(votes),
        quality: quality(p.rating, votes),
        same_language: fit.same_language,
        years: (seed.year, p.year),
        animation_mismatch: pair.animation_mismatch,
        documentary_mismatch: pair.documentary_mismatch,
        family_mismatch: is_family(seed) != is_family(p),
    }
    .score(familiarity);
    #[allow(clippy::cast_precision_loss)] // at most 3
    {
        s += 0.5 * pair.shared_cast.min(3) as f32;
    }
    if pair.shared_writers > 0 {
        s += 0.3;
    }
    s + match fit.same_certification {
        Some(true) => 0.45,
        Some(false) => 0.0,
        None => 0.18,
    }
}

/// What the same director or creator adds to the likeness.
pub const MAKER_LIKENESS: f32 = 0.2;

/// What being part of the same film series adds to the likeness.
pub const SERIES_LIKENESS: f32 = 1.0;

fn is_family(p: &TitleProfile) -> bool {
    p.genres.iter().any(|g| g.eq_ignore_ascii_case("family"))
}

/// A candidate title with the sources that found it and the payload to return.
#[derive(Debug, Clone)]
pub(crate) struct Candidate<T> {
    /// Metadata used for scoring.
    pub profile: TitleProfile,
    /// `FROM_*` bit set.
    pub sources: u8,
    /// Theme keys (`themes::candidate_keys`).
    pub themes: HashSet<String>,
    /// What TMDB knows about it and the seed; `None` with Cinemeta.
    pub tmdb: Option<TmdbFit>,
    /// What the caller gets back (a `Movie`, a `ShowSummary`, …).
    pub item: T,
}

/// Relative weight of a genre in the overlap score: broad genres that half
/// the catalog shares say little, niche ones say a lot.
pub fn genre_weight(genre: &str) -> f32 {
    match genre {
        "drama" => 0.55,
        "action" | "comedy" | "thriller" => 0.8,
        "adventure" => 0.9,
        "crime" | "romance" => 1.0,
        "mystery" => 1.1,
        "sci-fi" | "science fiction" | "fantasy" | "family" | "reality-tv" | "talk-show" => 1.2,
        "horror" | "biography" | "music" | "musical" => 1.3,
        "history" | "game-show" | "news" => 1.4,
        "war" | "sport" | "animation" => 1.5,
        "western" | "documentary" => 1.6,
        _ => 1.0,
    }
}

fn lower_set(items: &[String]) -> HashSet<String> {
    items
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Sums weights smallest first. Sets iterate in random order, and a float sum
/// in another order can differ in its last digits and flip an exact tie.
fn sum_in_order(weights: impl Iterator<Item = f32>) -> f32 {
    let mut weights: Vec<f32> = weights.collect();
    weights.sort_by(f32::total_cmp);
    weights.iter().sum()
}

/// Weighted Jaccard similarity over pre-lowercased genre sets (0.0–1.0).
pub fn genre_similarity_sets(a: &HashSet<String>, b: &HashSet<String>) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = sum_in_order(a.intersection(b).map(|g| genre_weight(g)));
    let union = sum_in_order(a.union(b).map(|g| genre_weight(g)));
    if union <= 0.0 { 0.0 } else { inter / union }
}

/// Weighted Jaccard similarity of two genre sets (0.0–1.0); rare genres
/// (War, Western, Animation…) weigh more than broad ones (Drama, Action).
pub fn genre_similarity(a: &[String], b: &[String]) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let a = lower_set(a);
    let b = lower_set(b);
    genre_similarity_sets(&a, &b)
}

/// Franchise stem of a title: lowercase, subtitle after `:` / ` - ` cut off,
/// leading article and trailing sequel markers ("2", "III", "Part 1") removed.
///
/// `"Batman: Knightfall - Part 1"` → `"batman"`, `"The Dark Knight Rises"` →
/// `"dark knight rises"`, `"Toy Story 3"` → `"toy story"`.
pub fn franchise_stem(title: &str) -> String {
    let lower = title.to_lowercase();
    let mut head = lower.as_str();
    for sep in [":", " - ", " – ", " — "] {
        if let Some(i) = head.find(sep)
            && i > 0
        {
            head = &head[..i];
        }
    }
    let cleaned: String = head
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let mut words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.len() > 1 && matches!(words[0], "the" | "a" | "an") {
        words.remove(0);
    }
    const ROMAN: &[&str] = &["ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x"];
    while words.len() > 1 {
        let Some(&last) = words.last() else { break };
        let is_marker = last.chars().all(|c| c.is_ascii_digit())
            || ROMAN.contains(&last)
            || matches!(last, "part" | "chapter" | "vol" | "volume" | "episode");
        if is_marker {
            words.pop();
        } else {
            break;
        }
    }
    words.join(" ")
}

/// Whether two franchise stems belong to the same series of films: equal, or
/// one is a whole-word prefix of the other ("dark knight" / "dark knight rises").
pub fn same_franchise(a: &str, b: &str) -> bool {
    if a.chars().count() < 4 || b.chars().count() < 4 {
        return false;
    }
    if a == b {
        return true;
    }
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    // A lone adjective or noun is too broad ("Interstellar" vs
    // "Interstellar Civil War"). Numbered sequels and subtitles still
    // match via equal stems above.
    short.contains(' ')
        && long
            .strip_prefix(short)
            .is_some_and(|rest| rest.starts_with(' '))
}

/// All seed people (directors, writers, cast), lowercased once before loops.
pub(crate) fn seed_people_lower(seed: &TitleProfile) -> Vec<String> {
    seed.directors
        .iter()
        .chain(&seed.writers)
        .chain(&seed.cast)
        .map(|n| n.trim().to_lowercase())
        .filter(|n| n.contains(' '))
        .collect()
}

/// True for titles *about* one of the seed's people (tributes, "making of",
/// talk-show clips) that people searches return: "Matt Damon: Reel Life".
pub(crate) fn is_about_people(people_lower: &[String], title: &str) -> bool {
    if people_lower.is_empty() {
        return false;
    }
    let t = title.to_lowercase();
    people_lower.iter().any(|p| t.contains(p.as_str()))
}

struct Scored<T> {
    score: f32,
    penalty: f32,
    // Bits for the seed's strongest concepts. Used to reward coverage
    // without scanning theme sets again in each diversity pass.
    subjects: u16,
    weak_rating: bool,
    sequel: bool,
    id: String,
    directors: HashSet<String>,
    stem: String,
    item: T,
}

/// Local preferences used only to break ties among already relevant matches.
/// Keys are normalized lowercase genres, subject keys and person names.
#[derive(Debug, Clone)]
pub struct SimilarPreferences {
    /// Preferred genres.
    pub genres: HashSet<String>,
    /// Frequently liked themes.
    pub themes: HashSet<String>,
    /// Favorite directors or creators.
    pub makers: HashSet<String>,
    /// Favorite actors.
    pub cast: HashSet<String>,
    /// Multiplier for preferred genres (0.0 = Off, 1.0 = Standard, 2.0 = Most).
    pub genre_weight: f32,
    /// Multiplier for preferred themes.
    pub theme_weight: f32,
    /// Multiplier for preferred directors/creators.
    pub maker_weight: f32,
    /// Multiplier for preferred cast.
    pub cast_weight: f32,
    /// Familiarity shift in `-1.0..=1.0` (lesser-known ↔ popular).
    pub familiarity_shift: f32,
}

impl Default for SimilarPreferences {
    fn default() -> Self {
        Self {
            genres: HashSet::new(),
            themes: HashSet::new(),
            makers: HashSet::new(),
            cast: HashSet::new(),
            genre_weight: 1.0,
            theme_weight: 1.0,
            maker_weight: 1.0,
            cast_weight: 1.0,
            familiarity_shift: 0.0,
        }
    }
}

/// Scores, filters and orders `candidates` for `seed` (with its `seed_themes`),
/// leaving out the IMDb ids in `exclude`, and returns at most `limit` items.
pub(crate) fn rank_similar<T>(
    seed: &TitleProfile,
    seed_themes: &[SeedTheme],
    candidates: Vec<Candidate<T>>,
    exclude: &HashSet<String>,
    limit: usize,
    preferences: &SimilarPreferences,
) -> Vec<T> {
    let seed_norm = NormalizedTitle::from_profile(seed);
    let seed_distinctive = seed_norm.has_distinctive_genre();
    let seed_people = seed_people_lower(seed);

    let plots =
        crate::plot::PlotIndex::new([&seed.plot], candidates.iter().map(|c| &c.profile.plot));
    let subjects: Vec<_> = seed_themes
        .iter()
        .filter(|t| t.weight >= themes::THEME_LINK_THRESHOLD)
        .take(u16::BITS as usize)
        .collect();
    let specific = !subjects.is_empty();
    let tmdb = candidates.iter().any(|c| c.tmdb.is_some());
    let max_pop = candidates
        .iter()
        .filter_map(|c| c.profile.popularity)
        .filter(|p| p.is_finite() && *p > 0.0)
        .fold(0.0_f64, f64::max);
    let log_max_pop = (1.0 + max_pop).ln();

    let fam = (0.8 + 0.35 * preferences.familiarity_shift.clamp(-1.0, 1.0)).clamp(0.3, 1.2);
    let mut seen = HashSet::with_capacity(candidates.len());
    let mut scored: Vec<Scored<T>> = Vec::with_capacity(candidates.len());
    for cand in candidates {
        let p = &cand.profile;
        if p.imdb_id == seed.imdb_id
            || exclude.contains(&p.imdb_id)
            || !seen.insert(p.imdb_id.clone())
        {
            continue;
        }
        if p.genres.is_empty() || is_about_people(&seed_people, &p.title) {
            continue;
        }

        let cand_norm = NormalizedTitle::from_profile(p);
        let pair = match_titles(&seed_norm, &cand_norm);
        let genre_sim = pair.genre_overlap;
        let shared_dir = pair.shared_makers > 0;
        let shared_writer = pair.shared_writers > 0;
        let shared_cast = pair.shared_cast.min(3);
        let franchise = pair.same_franchise;
        let theme = themes::theme_score(seed_themes, &cand.themes);
        let matched = subjects.iter().enumerate().fold(0u16, |mask, (i, t)| {
            if cand.themes.contains(&t.key) {
                mask | (1 << i)
            } else {
                mask
            }
        });
        let plot = plots.scores(&p.plot)[0];
        let linked = plot >= 0.5
            || shared_dir
            || shared_writer
            || shared_cast > 0
            || franchise
            || theme >= themes::THEME_LINK_THRESHOLD
            || cand.tmdb.is_some_and(|t| t.keywords >= 0.15);

        // Relevance gate: no common genre and nothing else in common → noise.
        if genre_sim < 0.15 && !linked {
            continue;
        }

        // A common crew alone is weak evidence when a distinctive subject is known.
        let mut s = 0.0;
        if shared_dir {
            s += 2.4;
        }
        if shared_writer {
            s += 1.0;
        }
        #[allow(clippy::cast_precision_loss)] // shared_cast <= 3
        {
            s += 0.9 * shared_cast as f32;
        }
        if specific && theme < themes::THEME_LINK_THRESHOLD && !franchise && plot < 0.35 {
            s *= 0.45;
        }
        // A single shared subject can be incidental when the genre that
        // distinguishes the seed (e.g. sci-fi or horror) is missing too.
        let partial = subjects.len() > 1
            && matched.count_ones() == 1
            && seed_distinctive
            && !seed_norm.shares_distinctive_genre(&cand_norm);
        s += 4.0 * genre_sim + THEME_WEIGHT * theme * if partial { 0.65 } else { 1.0 } + 1.6 * plot;
        if franchise {
            s += 1.6;
        }
        s += match (seed.year, p.year) {
            (Some(a), Some(b)) => {
                let dy = (f32::from(a) - f32::from(b)) / 12.0;
                (-(dy * dy)).exp()
            }
            _ => 0.3,
        };
        let rating = p
            .rating
            .filter(|r| r.is_finite() && (0.0..=10.0).contains(r));
        s += match rating {
            Some(r) => {
                let q = ((r - 5.5) / 3.0).clamp(0.0, 1.0) * 1.4;
                // Knock-offs and same-title mockbusters sit far below 5.
                if r < 5.0 {
                    q - 2.5 - (5.0 - r) * 0.5
                } else {
                    q
                }
            }
            None => 0.0,
        };
        if let Some(pop) = p.popularity
            && pop.is_finite()
            && pop > 0.0
            && max_pop > 0.0
        {
            #[allow(clippy::cast_possible_truncation)] // ratio in 0..=1
            let norm = ((1.0 + pop).ln() / log_max_pop) as f32;
            s += fam * norm.clamp(0.0, 1.0);
        }
        if pair.shared_countries > 0 {
            s += 0.3;
        }
        #[allow(clippy::cast_precision_loss)] // at most 4 content-source bits
        {
            let content_sources = cand.sources & !FROM_TMDB_RECS;
            s += 0.35 * content_sources.count_ones().saturating_sub(1) as f32;
        }
        if let Some(fit) = cand.tmdb {
            s = tmdb_score(fit, &pair, plot, seed, p, fam);
        }
        // Personalize strictly after the seed relevance gate, capped so a
        // favorite genre/person/theme can break ties among relevant matches
        // but never rescue an unrelated candidate past genuine seed matches.
        let mut personal = 0.0_f32;
        if preferences.genre_weight > 0.0
            && crate::matching::shared_keys(&seed_norm.genres, &cand_norm.genres)
                .into_iter()
                .any(|g| preferences.genres.contains(g))
        {
            personal += 0.65 * preferences.genre_weight.clamp(0.0, 2.0);
        }
        if preferences.theme_weight > 0.0
            && subjects
                .iter()
                .any(|t| cand.themes.contains(&t.key) && preferences.themes.contains(&t.key))
        {
            personal += 0.9 * preferences.theme_weight.clamp(0.0, 2.0);
        }
        if preferences.maker_weight > 0.0
            && cand_norm
                .makers
                .iter()
                .any(|d| preferences.makers.contains(d))
        {
            personal += 0.4 * preferences.maker_weight.clamp(0.0, 2.0);
        }
        if preferences.cast_weight > 0.0
            && cand_norm.cast.iter().any(|c| preferences.cast.contains(c))
        {
            personal += 0.3 * preferences.cast_weight.clamp(0.0, 2.0);
        }
        let seed_strength = if linked || genre_sim >= 0.35 {
            1.0
        } else {
            0.4
        };
        s += (personal * seed_strength).min(1.65);
        let factor = pair.format_factor(0.3, 0.2);
        // `tmdb_score` already counts another format against a title.
        if s > 0.0 && cand.tmdb.is_none() {
            s *= factor;
        }
        let directors: HashSet<String> = cand_norm.makers.into_iter().collect();

        scored.push(Scored {
            score: s,
            penalty: 0.0,
            directors,
            // Keywords already compare every subject at once.
            subjects: if cand.tmdb.is_some() { 0 } else { matched },
            weak_rating: rating.is_some_and(|r| r < 5.0),
            sequel: franchise && (shared_dir || shared_cast > 0 || shared_writer),
            id: p.imdb_id.clone(),
            stem: cand_norm.stem,
            item: cand.item,
        });
    }

    // Incremental greedy diversity re-rank (`O(limit * N)` instead of `O(limit^2 * N)`):
    // each newly picked title adds its director/franchise penalty directly to remaining items.
    let mut picked: Vec<T> = Vec::with_capacity(limit.min(scored.len()));
    let mut maker_counts = std::collections::HashMap::<String, usize>::new();
    let mut covered = 0u16;
    // With what TMDB knows, no more than two by one maker in the first eight
    // is variety enough; more would only push better matches down.
    let (by_maker, by_franchise) = if tmdb { (0.1, 0.3) } else { (0.6, 1.0) };
    while picked.len() < limit && !scored.is_empty() {
        let mut best_idx = 0;
        let mut best_val = f32::MIN;
        let mut best_tier = (true, true);
        for (i, c) in scored.iter().enumerate() {
            // Backfill small pools. A bad rating always loses to a viable alternative.
            let repeated = picked.len() < 8
                && !c.sequel
                && c.directors
                    .iter()
                    .any(|d| maker_counts.get(d).copied().unwrap_or(0) >= 2);
            let tier = (c.weak_rating, repeated);
            let coverage = if subjects.len() > 1
                && (1..8).contains(&picked.len())
                && c.subjects & !covered != 0
            {
                1.4
            } else {
                0.0
            };
            let val = c.score - c.penalty + coverage;
            if tier < best_tier
                || (tier == best_tier
                    && (val > best_val
                        || (val.total_cmp(&best_val).is_eq() && c.id < scored[best_idx].id)))
            {
                best_tier = tier;
                best_val = val;
                best_idx = i;
            }
        }
        let chosen = scored.swap_remove(best_idx);
        covered |= chosen.subjects;
        if picked.len() < 8 {
            for d in &chosen.directors {
                *maker_counts.entry(d.clone()).or_default() += 1;
            }
        }
        if picked.len() + 1 < limit {
            for c in &mut scored {
                if !chosen.directors.is_disjoint(&c.directors) {
                    c.penalty += by_maker;
                }
                if same_franchise(&chosen.stem, &c.stem) {
                    c.penalty += by_franchise;
                }
            }
        }
        picked.push(chosen.item);
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rank_similar<T>(
        seed: &TitleProfile,
        themes: &[SeedTheme],
        pool: Vec<Candidate<T>>,
        exclude: &HashSet<String>,
        limit: usize,
    ) -> Vec<T> {
        super::rank_similar(
            seed,
            themes,
            pool,
            exclude,
            limit,
            &SimilarPreferences::default(),
        )
    }

    fn evidence(genres: f32, likeness: f32, votes: f64) -> Evidence {
        Evidence {
            genres,
            likeness,
            fame: fame(votes),
            quality: 0.8,
            same_language: true,
            years: (Some(2007), Some(2007)),
            ..Evidence::default()
        }
    }

    #[test]
    fn sharing_drama_alone_says_little() {
        let drama = genre_weight("drama");
        let three = drama + genre_weight("war") + genre_weight("romance");
        // Both pairs have exactly the same genres.
        let (one, all) = (shared_genres(drama, drama), shared_genres(three, three));
        assert!(all > 2.0 * one, "{all} {one}");
        assert!(shared_genres(0.0, 0.0).abs() < f32::EPSILON);
    }

    #[test]
    fn fame_counts_only_for_a_title_that_is_alike() {
        let genres = shared_genres(0.55, 0.55);
        let famous = evidence(genres, 0.1, 11_000.0);
        let alike = evidence(genres, 0.4, 400.0);
        assert!(alike.score(0.8) > famous.score(0.8) + 0.5);
        // Among equally alike ones the known one wins, but a blockbuster is
        // no better than a film enough people know.
        let known = evidence(genres, 0.4, 2_000.0).score(0.8);
        assert!(known > alike.score(0.8));
        let blockbuster = evidence(genres, 0.4, 30_000.0);
        assert!((blockbuster.score(0.8) - known).abs() < 1e-4);
        // The viewer can ask for famous ones.
        assert!(blockbuster.score(1.15) > evidence(genres, 0.4, 2_000.0).score(1.15));
    }

    #[test]
    fn a_classic_is_closer_to_films_of_its_time() {
        let of = |years| Evidence {
            years,
            ..evidence(0.4, 0.4, 2_000.0)
        };
        let old = of((Some(1943), Some(1946))).score(0.8);
        let recent = of((Some(1943), Some(2024))).score(0.8);
        assert!(old > recent + 1.0, "{old} {recent}");
        // Forty years between two later films matter less.
        let later = of((Some(1985), Some(2024))).score(0.8);
        assert!(later > recent + 0.5, "{later} {recent}");
    }

    #[test]
    fn taste_selects_a_side_of_the_seed_without_bypassing_relevance() {
        let seed = profile("seed", "Original", &["Horror", "Crime"]);
        let pool = || {
            vec![
                cand(profile("a", "Night", &["Horror"]), 1),
                cand(profile("b", "City", &["Crime"]), 1),
                cand(profile("c", "Other", &["Music"]), 1),
            ]
        };
        for (genre, id) in [("horror", "a"), ("crime", "b")] {
            let prefs = SimilarPreferences {
                genres: HashSet::from([genre.into(), "music".into()]),
                ..Default::default()
            };
            let result = super::rank_similar(&seed, &[], pool(), &HashSet::new(), 3, &prefs);
            assert_eq!(result.len(), 2);
            assert_eq!(result[0], id);
        }
    }

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    fn profile(id: &str, title: &str, genres: &[&str]) -> TitleProfile {
        TitleProfile {
            imdb_id: id.into(),
            title: title.into(),
            year: Some(2020),
            genres: strs(genres),
            rating: Some(7.0),
            popularity: Some(1.0),
            ..TitleProfile::default()
        }
    }

    fn cand(p: TitleProfile, sources: u8) -> Candidate<String> {
        let item = p.imdb_id.clone();
        Candidate {
            profile: p,
            sources,
            themes: HashSet::new(),
            tmdb: None,
            item,
        }
    }

    fn odyssey() -> TitleProfile {
        TitleProfile {
            imdb_id: "tt0".into(),
            title: "The Odyssey".into(),
            year: Some(2026),
            genres: strs(&["Action", "Adventure", "Drama"]),
            rating: Some(8.4),
            popularity: Some(5.0),
            directors: strs(&["Christopher Nolan"]),
            writers: strs(&["Christopher Nolan"]),
            cast: strs(&["Matt Damon", "Tom Holland", "Anne Hathaway"]),
            countries: strs(&["United Kingdom", "United States"]),
            themes: Vec::new(),
            plot: Default::default(),
        }
    }

    #[test]
    fn genre_similarity_uses_all_genres_and_weights_rare_ones() {
        let seed = strs(&["Action", "Adventure", "Drama"]);
        let all_three = genre_similarity(&seed, &strs(&["Drama", "Adventure", "Action"]));
        let two = genre_similarity(&seed, &strs(&["Action", "Adventure"]));
        let one = genre_similarity(&seed, &strs(&["Action"]));
        assert!((all_three - 1.0).abs() < 1e-6);
        assert!(all_three > two && two > one && one > 0.0);
        // Sharing the niche genre beats sharing the broad one.
        let war_seed = strs(&["Drama", "War"]);
        assert!(
            genre_similarity(&war_seed, &strs(&["War", "Action"]))
                > genre_similarity(&war_seed, &strs(&["Drama", "Romance"]))
        );
        assert!(genre_similarity(&seed, &[]).abs() < f32::EPSILON);
    }

    #[test]
    fn genre_similarity_is_identical_on_every_call() {
        let a = strs(&["Drama", "War", "Comedy", "Western", "Sci-Fi", "Music"]);
        let b = strs(&["Western", "Drama", "Crime", "Music", "Horror", "Sci-Fi"]);
        let first = genre_similarity(&a, &b);
        for _ in 0..500 {
            assert_eq!(first.to_bits(), genre_similarity(&a, &b).to_bits());
        }
    }

    #[test]
    fn franchise_stem_strips_subtitles_articles_and_sequel_numbers() {
        assert_eq!(
            franchise_stem("Batman: Knightfall - Part 1: Knightfall"),
            "batman"
        );
        assert_eq!(franchise_stem("The Dark Knight Rises"), "dark knight rises");
        assert_eq!(franchise_stem("Toy Story 3"), "toy story");
        assert_eq!(franchise_stem("Rocky IV"), "rocky");
        assert_eq!(franchise_stem("Dune: Part Two"), "dune");
        assert!(same_franchise("dark knight", "dark knight rises"));
        assert!(!same_franchise("dark knight", "dark knights"));
        assert!(!same_franchise("it", "it"));
        assert!(!same_franchise("interstellar", "interstellar civil war"));
        assert!(same_franchise("dune", "dune"));
    }

    #[test]
    fn multi_genre_match_beats_single_primary_genre_match() {
        let seed = odyssey();
        let ranked = rank_similar(
            &seed,
            &[],
            vec![
                cand(
                    profile("action-only", "Generic Action", &["Action", "Crime"]),
                    FROM_GENRE,
                ),
                cand(
                    profile("full", "Epic Voyage", &["Action", "Adventure", "Drama"]),
                    FROM_GENRE,
                ),
            ],
            &HashSet::new(),
            10,
        );
        assert_eq!(ranked, ["full", "action-only"]);
    }

    #[test]
    fn same_director_and_cast_are_strong_signals() {
        let seed = odyssey();
        let mut nolan = profile("nolan", "Interstellar", &["Adventure", "Drama", "Sci-Fi"]);
        nolan.directors = strs(&["Christopher Nolan"]);
        nolan.year = Some(2014);
        let mut damon = profile("damon", "The Martian", &["Adventure", "Drama", "Sci-Fi"]);
        damon.cast = strs(&["Matt Damon", "Jessica Chastain"]);
        damon.year = Some(2015);
        let stranger = profile("plain", "Space Trip", &["Adventure", "Drama", "Sci-Fi"]);
        let ranked = rank_similar(
            &seed,
            &[],
            vec![
                cand(stranger, FROM_GENRE),
                cand(damon, FROM_PERSON),
                cand(nolan, FROM_PERSON),
            ],
            &HashSet::new(),
            10,
        );
        assert_eq!(ranked, ["nolan", "damon", "plain"]);
    }

    #[test]
    fn animated_titles_sink_below_live_action_for_a_live_action_seed() {
        // Regression: the old genre-only rail put an animated Batman next to
        // The Odyssey because both are "Action".
        let seed = odyssey();
        let mut animated = profile(
            "anim",
            "Batman: Knightfall - Part 1",
            &["Animation", "Action", "Adventure"],
        );
        animated.rating = Some(7.8);
        animated.popularity = Some(5.0);
        let mut live = profile("live", "Gladiator Road", &["Action", "Drama"]);
        live.rating = Some(6.6);
        let ranked = rank_similar(
            &seed,
            &[],
            vec![cand(animated, FROM_GENRE), cand(live, FROM_GENRE)],
            &HashSet::new(),
            10,
        );
        assert_eq!(ranked, ["live", "anim"]);
    }

    #[test]
    fn unrelated_and_person_named_titles_are_dropped() {
        let seed = odyssey();
        let ranked = rank_similar(
            &seed,
            &[],
            vec![
                cand(profile("rom", "Love Story", &["Romance"]), FROM_GENRE),
                cand(
                    profile("tribute", "Matt Damon: Reel Life", &["Documentary"]),
                    FROM_PERSON,
                ),
                cand(profile("thin", "No Metadata", &[]), FROM_PERSON),
                cand(odyssey(), FROM_TITLE),
            ],
            &HashSet::new(),
            10,
        );
        assert!(ranked.is_empty(), "got {ranked:?}");
    }

    #[test]
    fn show_creators_listed_as_writers_count_as_same_maker() {
        // Regression: Breaking Bad → Better Call Saul only got the small writer bonus.
        let mut seed = profile("bb", "Breaking Bad", &["Crime", "Drama", "Thriller"]);
        seed.writers = strs(&["Vince Gilligan"]);
        let mut saul = profile("saul", "Better Call Saul", &["Crime", "Drama"]);
        saul.writers = strs(&["Vince Gilligan", "Peter Gould"]);
        let mut wire = profile("wire", "The Wire", &["Crime", "Drama", "Thriller"]);
        wire.writers = strs(&["David Simon"]);
        wire.rating = Some(9.3);
        let ranked = rank_similar(
            &seed,
            &[],
            vec![cand(wire, FROM_GENRE), cand(saul, FROM_PERSON)],
            &HashSet::new(),
            10,
        );
        assert_eq!(ranked, ["saul", "wire"]);
    }

    #[test]
    fn same_title_knock_off_with_terrible_rating_sinks() {
        // Regression: a 1.8-rated "The Odyssey" ranked 6th for Nolan's The Odyssey.
        let seed = odyssey();
        let mut knock_off = odyssey();
        knock_off.imdb_id = "tt-knockoff".into();
        knock_off.directors.clear();
        knock_off.writers.clear();
        knock_off.cast.clear();
        knock_off.rating = Some(1.8);
        let ranked = rank_similar(
            &seed,
            &[],
            vec![
                cand(knock_off, FROM_TITLE | FROM_GENRE),
                cand(
                    profile("a", "Epic A", &["Action", "Adventure", "Drama"]),
                    FROM_GENRE,
                ),
                cand(profile("b", "Epic B", &["Action", "Adventure"]), FROM_GENRE),
            ],
            &HashSet::new(),
            10,
        );
        assert_eq!(ranked.last().map(String::as_str), Some("tt-knockoff"));
    }

    #[test]
    fn unrated_titles_rank_below_rated_ones() {
        let seed = odyssey();
        let mut unrated = profile("unrated", "Unknown Epic", &["Action", "Adventure", "Drama"]);
        unrated.rating = None;
        let rated = profile("rated", "Known Epic", &["Action", "Adventure", "Drama"]);
        let mut poor = profile("poor", "Poor Epic", &["Action", "Adventure", "Drama"]);
        poor.rating = Some(4.4);
        let ranked = rank_similar(
            &seed,
            &[],
            vec![
                cand(poor, FROM_GENRE),
                cand(unrated, FROM_GENRE),
                cand(rated, FROM_GENRE),
            ],
            &HashSet::new(),
            10,
        );
        assert_eq!(ranked, ["rated", "unrated", "poor"]);
    }

    #[test]
    fn diversity_rerank_keeps_one_franchise_from_filling_the_rail() {
        let mut seed = profile("seed", "Dark Knight", &["Action", "Crime", "Drama"]);
        seed.directors = strs(&["Christopher Nolan"]);
        let mut cands = Vec::new();
        for i in 0..6 {
            let mut p = profile(
                &format!("dk{i}"),
                &format!("Dark Knight {}", i + 2),
                &["Action", "Crime", "Drama"],
            );
            p.directors = strs(&["Christopher Nolan"]);
            cands.push(cand(p, FROM_TITLE | FROM_GENRE));
        }
        cands.push(cand(
            profile("other", "Heat Wave", &["Action", "Crime", "Drama"]),
            FROM_GENRE,
        ));
        let ranked = rank_similar(&seed, &[], cands, &HashSet::new(), 5);
        assert_eq!(ranked.len(), 5);
        // The franchise still leads (it *is* the best match)...
        assert!(ranked[0].starts_with("dk") && ranked[1].starts_with("dk"));
        assert!(ranked.contains(&"other".to_owned()), "got {ranked:?}");
    }
    fn vampire_seed() -> (TitleProfile, Vec<SeedTheme>) {
        let mut seed = profile("seed", "Twin Evil", &["Horror", "Drama"]);
        seed.year = Some(2025);
        let facets = vec![crate::themes::Facet {
            qid: "Q2137852".into(),
            label: Some("vampire film".into()),
            genre: true,
        }];
        let themes = crate::themes::seed_themes(&facets, &seed.title, Some("Brothers return."));
        (seed, themes)
    }

    fn themed(p: TitleProfile, sources: u8, keys: &[&str]) -> Candidate<String> {
        let mut c = cand(p, sources);
        c.themes = keys.iter().map(|k| (*k).to_owned()).collect();
        c
    }

    #[test]
    fn watched_titles_are_left_out_and_the_rail_stays_full() {
        let seed = odyssey();
        let cands: Vec<Candidate<String>> = (0..6)
            .map(|i| {
                let mut p = profile(
                    &format!("t{i}"),
                    &format!("Epic {i}"),
                    &["Action", "Adventure"],
                );
                p.rating = Some(8.5 - 0.2 * i as f32);
                cand(p, FROM_GENRE)
            })
            .collect();
        let watched: HashSet<String> = ["t0".to_owned(), "t2".to_owned()].into();
        let ranked = rank_similar(&seed, &[], cands, &watched, 4);
        assert_eq!(ranked, ["t1", "t3", "t4", "t5"]);
    }

    #[test]
    fn shared_theme_beats_a_better_rated_title_without_it() {
        let (seed, themes) = vampire_seed();
        let mut plain = profile("plain", "Generic Scare", &["Horror", "Drama"]);
        plain.rating = Some(7.8);
        let mut vamp = profile("vamp", "Night Hunger", &["Horror", "Fantasy"]);
        vamp.rating = Some(6.9);
        let ranked = rank_similar(
            &seed,
            &themes,
            vec![
                cand(plain, FROM_GENRE),
                themed(vamp, FROM_THEME, &["vampire"]),
            ],
            &HashSet::new(),
            10,
        );
        assert_eq!(ranked, ["vamp", "plain"]);
    }

    #[test]
    fn a_shared_theme_links_titles_without_a_common_genre() {
        // A vampire comedy belongs under a vampire horror film; a plain comedy doesn't.
        let (seed, themes) = vampire_seed();
        let ranked = rank_similar(
            &seed,
            &themes,
            vec![
                themed(
                    profile("vcom", "Fang Club", &["Comedy"]),
                    FROM_THEME,
                    &["vampire"],
                ),
                cand(profile("com", "Office Party", &["Comedy"]), FROM_GENRE),
            ],
            &HashSet::new(),
            10,
        );
        assert_eq!(ranked, ["vcom"]);
    }

    #[test]
    fn theme_candidates_still_respect_the_format_guard() {
        // An animated vampire romp sinks below a live-action vampire film.
        let (seed, themes) = vampire_seed();
        let mut anim = profile("anim", "Monster Hotel", &["Animation", "Comedy", "Fantasy"]);
        anim.rating = Some(7.1);
        anim.popularity = Some(9.0);
        let live = profile("live", "Night Hunger", &["Horror", "Thriller"]);
        let ranked = rank_similar(
            &seed,
            &themes,
            vec![
                themed(anim, FROM_THEME, &["vampire"]),
                themed(live, FROM_THEME, &["vampire"]),
            ],
            &HashSet::new(),
            10,
        );
        assert_eq!(ranked.first().map(String::as_str), Some("live"));
    }

    #[test]
    fn director_is_not_counted_again_as_writer_or_allowed_to_fill_the_head() {
        let seed = odyssey();
        let mut crew = profile("z", "Sintel", &["Action", "Adventure", "Drama"]);
        crew.directors = seed.directors.clone();
        crew.writers = seed.writers.clone();
        let mut equal = crew.clone();
        equal.imdb_id = "a".into();
        equal.writers.clear();
        let ids = rank_similar(
            &seed,
            &[],
            vec![cand(crew.clone(), FROM_PERSON), cand(equal, FROM_PERSON)],
            &HashSet::new(),
            2,
        );
        assert_eq!(ids, ["a", "z"]);
        let pool = (0..12)
            .map(|i| {
                let mut p = crew.clone();
                p.imdb_id = i.to_string();
                p.title = format!("Film{i}");
                if i >= 5 {
                    p.directors.clear();
                    p.writers.clear();
                }
                cand(p, FROM_PERSON)
            })
            .collect();
        let ids = rank_similar(&seed, &[], pool, &HashSet::new(), 8);
        assert_eq!(
            ids.iter()
                .filter(|id| id.parse::<usize>().is_ok_and(|n| n < 5))
                .count(),
            2
        );
    }

    #[test]
    fn combined_subjects_and_plot_beat_crew_and_poorly_rated_copies() {
        let mut seed = odyssey();
        seed.plot = crate::plot::Plot::new("crew crosses wormhole rescue colony");
        let themes = themes::seed_themes(&[], "", Some("Astronauts cross a wormhole"));
        let mut other = seed.clone();
        other.imdb_id = "other".into();
        other.title = "Other".into();
        other.plot = Default::default();
        let mut copy = seed.clone();
        copy.imdb_id = "copy".into();
        copy.rating = Some(3.0);
        let mut best = profile("best", "Crossing", &["Adventure"]);
        best.plot = seed.plot.clone();
        let keys = ["space", "space-exploration", "time-dilation"];
        let ids = rank_similar(
            &seed,
            &themes,
            vec![
                cand(other, FROM_PERSON),
                themed(copy, FROM_THEME, &keys),
                themed(best, FROM_THEME, &keys),
            ],
            &HashSet::new(),
            3,
        );
        assert_eq!(ids, ["best", "other", "copy"]);
    }

    #[test]
    fn first_pick_is_not_a_coverage_slot_for_an_incidental_subject() {
        let mut seed = profile("s", "Seed", &["Sci-Fi", "Adventure", "Thriller"]);
        seed.directors = strs(&["Studio One"]);
        let themes = themes::seed_themes(&[], "", Some("heist in a dream world"));
        let mut close = profile("near", "Crossing", &["Sci-Fi", "Adventure"]);
        close.directors = seed.directors.clone();
        close.rating = Some(8.5);
        let mut partial = profile("partial", "Stolen", &["Action", "Adventure", "Thriller"]);
        partial.rating = Some(6.5);
        let pool = vec![
            themed(partial, FROM_THEME, &["heist"]),
            cand(close, FROM_PERSON),
        ];
        assert_eq!(
            rank_similar(&seed, &themes, pool, &HashSet::new(), 2),
            ["near", "partial"]
        );
    }

    #[test]
    fn early_picks_cover_both_subjects_instead_of_only_the_most_popular() {
        let seed = profile("s", "Seed", &["Sci-Fi", "Thriller"]);
        let themes = themes::seed_themes(&[], "", Some("heist in a dream world"));
        let mut pool = Vec::new();
        for id in ["a", "b", "c"] {
            pool.push(themed(
                profile(id, id, &["Sci-Fi", "Thriller"]),
                FROM_GENRE,
                &["heist"],
            ));
        }
        let mut dream = profile("d", "d", &["Sci-Fi", "Thriller"]);
        dream.rating = Some(6.5);
        pool.push(themed(dream, FROM_GENRE, &["dreams"]));
        let ids = rank_similar(&seed, &themes, pool, &HashSet::new(), 2);
        assert_eq!(ids, ["a", "d"]);
    }

    #[test]
    fn personalization_breaks_ties_and_respects_disabled_weights() {
        let seed = profile("s", "Seed", &["Sci-Fi", "Thriller"]);
        let mut a = profile("a", "Alpha", &["Sci-Fi", "Thriller"]);
        a.directors = strs(&["Dir One"]);
        let mut b = profile("b", "Beta", &["Sci-Fi", "Thriller"]);
        b.directors = strs(&["Dir Two"]);

        let mut prefs = SimilarPreferences::default();
        prefs.makers.insert("dir two".into());
        let with_maker = super::rank_similar(
            &seed,
            &[],
            vec![cand(a.clone(), FROM_GENRE), cand(b.clone(), FROM_GENRE)],
            &HashSet::new(),
            2,
            &prefs,
        );
        assert_eq!(with_maker, ["b", "a"]);

        prefs.maker_weight = 0.0;
        let disabled = super::rank_similar(
            &seed,
            &[],
            vec![cand(a, FROM_GENRE), cand(b, FROM_GENRE)],
            &HashSet::new(),
            2,
            &prefs,
        );
        assert_eq!(disabled, ["a", "b"]);
    }

    #[test]
    fn capped_personalization_never_rescues_an_unrelated_favorite_past_seed_matches() {
        let mut seed = profile("s", "Starfall", &["Sci-Fi", "Adventure", "Drama"]);
        seed.directors = strs(&["Ava Lund"]);
        let themes = themes::seed_themes(&[], "", Some("alien signal in deep space"));

        let mut strong_match = profile("match", "Orbit of Silence", &["Sci-Fi", "Drama"]);
        strong_match.directors = strs(&["Ava Lund"]);
        strong_match.rating = Some(7.8);
        strong_match.popularity = Some(100.0);

        // Shares only broad Drama, completely unrelated to space, but hits every
        // personal favorite (genre, maker, cast, huge popularity) at max weight 2.0.
        let mut unrelated_fav = profile("fav", "City Romance", &["Romance", "Drama"]);
        unrelated_fav.directors = strs(&["Fav Maker"]);
        unrelated_fav.cast = strs(&["Fav Actor"]);
        unrelated_fav.rating = Some(8.2);
        unrelated_fav.popularity = Some(500_000.0);

        let mut max_prefs = SimilarPreferences {
            genre_weight: 2.0,
            theme_weight: 2.0,
            maker_weight: 2.0,
            cast_weight: 2.0,
            familiarity_shift: 1.0,
            ..SimilarPreferences::default()
        };
        max_prefs.genres.insert("drama".into());
        max_prefs.makers.insert("fav maker".into());
        max_prefs.cast.insert("fav actor".into());

        let ids = super::rank_similar(
            &seed,
            &themes,
            vec![
                cand(unrelated_fav, FROM_GENRE),
                themed(strong_match, FROM_THEME | FROM_PERSON, &["space"]),
            ],
            &HashSet::new(),
            2,
            &max_prefs,
        );
        assert_eq!(ids[0], "match");
    }
}
