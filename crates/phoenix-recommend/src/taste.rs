//! The user's taste profile, learned only from their own activity in the app.
//!
//! Every title the user actually watched, started watching, or favorited becomes
//! an *engagement weight* (how much they liked it, decayed by how long ago), and
//! that weight is spread over the title's features: genres, genre pairs,
//! directors/creators, cast, writers, countries, release era, IMDb rating and
//! format (animation, documentary).
//!
//! | Signal | Weight |
//! |---|---|
//! | Favorite | +3.0 |
//! | Marked watched / finished (≥ 90 %) | +2.0 |
//! | Show episodes watched (binge = strong) | +1.0 + 0.6·ln(1+n), max 3.5 |
//! | In progress (10 %–90 %) at fraction f | +0.6 + 1.4·f |
//! | Brief sample (< 10 %, recent) | 0.0 (too early to tell) |
//! | Abandoned (< 10 %, untouched 14+ days, nothing else) | −0.8 |
//! | Details page opened only | 0.0 (browsing is not watching or liking) |
//!
//! Themes (`TitleProfile::themes`: "vampire", "heist", niche Wikidata genres)
//! become a preference too: the share of positive engagement on titles with
//! that theme (curated concepts × 1.0, niche ids × 0.6), kept when it is at
//! least 8 % and either two liked titles share it or it is 20 % on its own.
//!
//! Watch signals (marked watched, episodes watched, playback progress) take
//! their max rather than stacking, so a title with both a watched checkmark and
//! leftover progress is never double-counted. Recency multiplies by
//! `0.35 + 0.65 · 0.5^(age_days / 120)`. Titles of the other kind (movies when
//! recommending series and vice versa) count `× 0.4`. A 14-day trend adds up to 20% of the final weight.

use phoenix_catalog::TitleProfile;
use phoenix_core::ContentKind;
use std::collections::{HashMap, HashSet};

const DAY: f32 = 86_400.0;
/// Age assumed for legacy activity without a timestamp.
const UNKNOWN_AGE_DAYS: f32 = 90.0;
/// Minimum playback fraction before an in-progress title counts as positive taste.
const MIN_POSITIVE_PROGRESS: f32 = 0.10;
/// Minimum playback fraction before a title can honestly say "Because you watched …".
const MIN_WATCHED_ANCHOR_PROGRESS: f32 = 0.20;
/// Smallest share of positive engagement that makes a theme a preference.
const MIN_THEME_SHARE: f32 = 0.08;
/// Share at which a theme counts even from a single liked title.
const SOLO_THEME_SHARE: f32 = 0.20;

/// What the user did with one title in the app.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Signals {
    /// In Favorites / bookmarks.
    pub favorite: bool,
    /// Marked watched (movie, or a whole show).
    pub watched: bool,
    /// Episodes marked watched (shows).
    pub episodes_watched: u32,
    /// Best playback fraction (0–1) of any saved progress for the title.
    pub progress: Option<f32>,
    /// Unix seconds of the latest activity on the title; `0` = unknown (e.g.
    /// legacy watched-episode keys without a date), treated as ~90 days old.
    pub last_activity: i64,
    /// Known to be seen but not to shape taste: excluded from candidates
    /// (`seen`) with zero weight in the taste profile. The app sets it for
    /// nothing today; kept for callers that want to hide a title only.
    pub seen_only: bool,
}

/// How the user engaged with a liked title (controls truthful reason wording).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LikeOrigin {
    /// Actually watched (marked watched, episodes watched, or ≥ 20 % playback).
    Watched,
    /// Favorited without having watched it yet.
    Favorited,
}

impl Signals {
    /// Whether the user has actually watched or meaningfully started watching
    /// this title (eligible for "Because you watched …").
    pub fn is_watched_signal(&self) -> bool {
        !self.seen_only
            && (self.watched
                || self.episodes_watched > 0
                || self
                    .progress
                    .is_some_and(|f| f.is_finite() && f >= MIN_WATCHED_ANCHOR_PROGRESS))
    }

    /// Truthful reason origin if this title should anchor item-to-item reasons.
    pub fn like_origin(&self) -> Option<LikeOrigin> {
        if self.seen_only {
            return None;
        }
        if self.is_watched_signal() {
            Some(LikeOrigin::Watched)
        } else if self.favorite {
            Some(LikeOrigin::Favorited)
        } else {
            None
        }
    }

    /// Whether this title should be excluded from recommendations as already
    /// watched, in progress, or favorited. Opening a details page does *not*
    /// mark a title as seen.
    pub fn is_seen(&self) -> bool {
        self.seen_only
            || self.watched
            || self.episodes_watched > 0
            || self.favorite
            || self.progress.is_some_and(|f| f.is_finite() && f > 0.0)
    }
}

/// One title from the user's history.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    /// IMDb id.
    pub imdb_id: String,
    /// Movie or show.
    pub kind: ContentKind,
    /// Display title (used for "Because you watched / liked …").
    pub title: String,
    /// What the user did with it.
    pub signals: Signals,
}

/// How much the user liked a title, recency-weighted (negative = disliked).
pub fn engagement(s: &Signals, now_unix: i64) -> f32 {
    if s.seen_only {
        return 0.0;
    }
    // Unknown date: neutral age, neither "this week" nor "decades ago".
    #[allow(clippy::cast_precision_loss)] // timestamps / counts: precision irrelevant
    let age_days = if s.last_activity <= 0 {
        UNKNOWN_AGE_DAYS
    } else {
        (now_unix.saturating_sub(s.last_activity).max(0) as f32) / DAY
    };
    let mut w = 0.0_f32;
    if s.favorite {
        w += 3.0;
    }
    // Watch signals take their max so marked-watched + leftover progress never
    // double-counts the same watch.
    let mut watch_w = 0.0_f32;
    if s.watched {
        watch_w = watch_w.max(2.0);
    }
    if s.episodes_watched > 0 {
        #[allow(clippy::cast_precision_loss)]
        let eps = s.episodes_watched as f32;
        watch_w = watch_w.max((1.0 + 0.6 * eps.ln_1p()).min(3.5));
    }
    if let Some(f) = s.progress.filter(|f| f.is_finite()) {
        let f = f.clamp(0.0, 1.0);
        let nothing_else = !s.favorite && !s.watched && s.episodes_watched == 0;
        if f >= 0.9 {
            watch_w = watch_w.max(2.0);
        } else if f < MIN_POSITIVE_PROGRESS {
            if age_days >= 14.0 && nothing_else {
                w -= 0.8;
            }
        } else {
            watch_w = watch_w.max(0.6 + 1.4 * f);
        }
    }
    w += watch_w;
    w * (0.35 + 0.65 * 0.5_f32.powf(age_days / 120.0))
}

/// Blend a two-week trend with long-term engagement. Keep cross-kind evidence
/// useful for cold starts but weaker than comparable same-kind activity.
pub(crate) fn target_weight(e: &HistoryEntry, target: ContentKind, now: i64) -> f32 {
    let s = &e.signals;
    #[allow(clippy::cast_precision_loss)]
    let days = if s.last_activity > 0 {
        now.saturating_sub(s.last_activity).max(0) as f32 / DAY
    } else {
        UNKNOWN_AGE_DAYS
    };
    let recent = 0.5_f32.powf(days / 14.0);
    let kind = if e.kind == target { 1.0 } else { 0.4 };
    engagement(s, now) * kind * (0.8 + 0.2 * recent)
}

/// Rough share of catalog titles in each genre: liking Drama says less than
/// liking War, because half of everything is a drama.
fn genre_prior(g: &str) -> f32 {
    match g {
        "drama" => 0.45,
        "comedy" => 0.30,
        "action" | "thriller" => 0.22,
        "romance" | "adventure" | "crime" => 0.14,
        "horror" => 0.12,
        "mystery" | "sci-fi" => 0.09,
        "fantasy" => 0.08,
        "family" => 0.07,
        "animation" => 0.06,
        "biography" | "documentary" => 0.05,
        "history" | "music" | "musical" => 0.04,
        "war" | "sport" | "reality-tv" | "talk-show" | "game-show" | "news" => 0.03,
        "western" => 0.02,
        _ => 0.06,
    }
}

pub(crate) fn key(s: &str) -> String {
    s.trim().to_lowercase()
}

/// A title the user watched or favorited, kept for item-to-item matching and reasons.
#[derive(Debug, Clone, PartialEq)]
pub struct LikedTitle {
    /// The liked title's metadata.
    pub profile: TitleProfile,
    /// Display title.
    pub title: String,
    /// Kind-adjusted engagement weight (> 0).
    pub weight: f32,
    /// Whether the user actually watched it or only favorited it.
    pub origin: LikeOrigin,
}

/// A cluster of related titles. The strongest title represents its genre and
/// subject mix for assignment; all members contribute to the profile.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Interest {
    pub(crate) genres: HashMap<String, f32>,
    pub(crate) themes: HashMap<String, f32>,
    pub(crate) weight: f32,
}

const MAX_INTERESTS: usize = 4;

/// Group before trimming the anchor list so a smaller interest can survive
/// twenty stronger titles in a different genre.
fn group_interests(liked: &mut Vec<LikedTitle>) -> Vec<Interest> {
    let mut groups: Vec<Vec<LikedTitle>> = Vec::new();
    for l in liked.drain(..) {
        let best = groups
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let anchor = &g[0].profile;
                let overlap = phoenix_catalog::genre_similarity(&anchor.genres, &l.profile.genres);
                let subject = anchor
                    .themes
                    .iter()
                    .any(|t| phoenix_catalog::is_concept_key(t) && l.profile.themes.contains(t));
                (i, overlap + if subject { 0.55 } else { 0.0 })
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, score)) = best
            && (score >= 0.35 || groups.len() == MAX_INTERESTS)
        {
            groups[i].push(l);
        } else {
            groups.push(vec![l]);
        }
    }
    let mut interests = Vec::new();
    for g in &mut groups {
        let mut interest = Interest::default();
        for l in g.iter() {
            interest.weight += l.weight;
            for genre in l
                .profile
                .genres
                .iter()
                .map(|s| key(s))
                .collect::<HashSet<_>>()
            {
                *interest.genres.entry(genre).or_default() += l.weight;
            }
            for t in &l.profile.themes {
                *interest.themes.entry(t.clone()).or_default() += l.weight;
            }
        }
        interests.push(interest);
        g.reverse();
    }
    while liked.len() < phoenix_catalog::plot::MAX_ANCHORS {
        let before = liked.len();
        for g in &mut groups {
            if let Some(l) = g.pop() {
                liked.push(l);
            }
            if liked.len() == phoenix_catalog::plot::MAX_ANCHORS {
                break;
            }
        }
        if before == liked.len() {
            break;
        }
    }
    liked.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    interests
}

/// How much each kind of evidence counts when ranking: `1.0` is the
/// standard weight, `0.0` leaves the signal out (it then can't qualify a pick
/// either). `familiarity` and `recency` are shifts in `[-1, 1]`, `0.0` = standard.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SignalWeights {
    /// Subjects (themes).
    pub themes: f32,
    /// Genres, genre pairs and interest genre mixes.
    pub genres: f32,
    /// Directors, creators and writers.
    pub makers: f32,
    /// Actors.
    pub cast: f32,
    /// Release era fit.
    pub era: f32,
    /// Rating against the user's own bar (titles under 5 stay excluded).
    pub rating: f32,
    /// Lesser-known (−1) ↔ popular (+1).
    pub familiarity: f32,
    /// Long-term (−1) ↔ recent (+1) taste. Not applied yet.
    pub recency: f32,
}

impl Default for SignalWeights {
    fn default() -> Self {
        Self {
            themes: 1.0,
            genres: 1.0,
            makers: 1.0,
            cast: 1.0,
            era: 1.0,
            rating: 1.0,
            familiarity: 0.0,
            recency: 0.0,
        }
    }
}

/// What the user likes, for one target kind (movies or shows).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TasteProfile {
    /// Genre preference, lift-adjusted for how common the genre is; in `[-1, 1]`.
    pub genres: HashMap<String, f32>,
    /// Same-kind genre mix from the last two weeks, with limited influence.
    pub recent_genres: HashMap<String, f32>,
    /// Recent share of genre fit, at most one third.
    pub recent_share: f32,
    /// Genre-pair preference ("sci-fi|thriller"), in `[-1, 1]`.
    pub genre_pairs: HashMap<String, f32>,
    /// Director / creator affinity (summed engagement).
    pub makers: HashMap<String, f32>,
    /// Actor affinity.
    pub cast: HashMap<String, f32>,
    /// Writer affinity (excluding people already counted as makers).
    pub writers: HashMap<String, f32>,
    /// Theme preference: share of positive engagement on titles with the theme
    /// (0–1, see the module header).
    pub themes: HashMap<String, f32>,
    /// Production-country share of positive engagement (0–1).
    pub countries: HashMap<String, f32>,
    /// Weighted mean release year of liked titles.
    pub year_mean: Option<f32>,
    /// Weighted standard deviation of release years (≥ 6).
    pub year_std: f32,
    /// Weighted mean IMDb rating of liked titles (the user's quality bar).
    pub quality_bar: Option<f32>,
    /// Share of positive engagement on animated titles (0–1).
    pub animation_share: f32,
    /// Share of positive engagement on documentaries (0–1).
    pub documentary_share: f32,
    /// Watched/favorited titles, strongest first (at most 20).
    pub liked: Vec<LikedTitle>,
    /// Separate subject and genre distributions for up to four interests.
    pub interests: Vec<Interest>,
    /// Short-lived adjustments to individual items, never genre or creator signals.
    pub pick_adjustments: HashMap<String, f32>,
    /// UTC day used only for rotating discovery slots.
    pub day: i64,
    /// Every watched/in-progress/favorited title (never recommended back).
    pub seen: HashSet<String>,
    /// Display names for people keys (`"christopher nolan"` → `"Christopher Nolan"`).
    pub display_names: HashMap<String, String>,
    /// The user's signal weights for ranking (standard by default).
    pub weights: SignalWeights,
}

impl TasteProfile {
    /// Learns a profile for recommending `target` titles from `history`
    /// (each entry paired with its catalog metadata).
    pub fn learn(
        history: &[(HistoryEntry, TitleProfile)],
        target: ContentKind,
        now_unix: i64,
    ) -> Self {
        let mut t = Self {
            day: now_unix.div_euclid(86_400),
            year_std: 15.0,
            ..Self::default()
        };
        let mut genre_mass: HashMap<String, f32> = HashMap::new();
        let mut pair_mass: HashMap<String, f32> = HashMap::new();
        let mut country_mass: HashMap<String, f32> = HashMap::new();
        let mut theme_mass: HashMap<String, (f32, u32)> = HashMap::new();
        let mut positive_total = 0.0_f32;
        let mut recent_mass = 0.0_f32;
        let mut anim = 0.0_f32;
        let mut docs = 0.0_f32;
        // Shift release years around 2000 in f64 to avoid catastrophic cancellation
        // when computing variance from sum-of-squares.
        let (mut year_w, mut year_sum, mut year_sq) = (0.0_f64, 0.0_f64, 0.0_f64);
        let (mut rating_w, mut rating_sum) = (0.0_f32, 0.0_f32);

        // When this kind has real history, even a very large library of the
        // other kind gets at most one third of the combined positive mass.
        let weights: Vec<_> = history
            .iter()
            .map(|(e, _)| target_weight(e, target, now_unix))
            .collect();
        let mut own = 0.0;
        let mut other = 0.0;
        for ((entry, _), &weight) in history.iter().zip(&weights) {
            if entry.kind == target {
                own += weight.max(0.0);
            } else {
                other += weight.max(0.0);
            }
        }
        let transfer = if own > 0.0 && other > 0.0 {
            (0.5 * own / other).min(1.0)
        } else {
            1.0
        };
        for ((entry, profile), weight) in history.iter().zip(weights) {
            if entry.signals.is_seen() {
                t.seen.insert(entry.imdb_id.clone());
            }
            let w = if entry.kind == target {
                weight
            } else {
                weight * transfer
            };
            if !w.is_finite() || w.abs() < 1e-3 {
                continue;
            }
            // Deduplicate genres per title so duplicate tags from custom catalogs
            // neither double-count a genre nor create self-pairs ("action|action").
            let mut genres: Vec<String> = profile
                .genres
                .iter()
                .map(|g| key(g))
                .filter(|g| !g.is_empty())
                .collect();
            genres.sort();
            genres.dedup();
            if !genres.is_empty() {
                #[allow(clippy::cast_precision_loss)]
                let per = w / genres.len() as f32;
                let age = now_unix.saturating_sub(entry.signals.last_activity).max(0);
                let trend = if w > 0.0
                    && entry.kind == target
                    && entry.signals.last_activity > 0
                    && age < 14 * 86400
                {
                    #[allow(clippy::cast_precision_loss)]
                    let strength = 1.0 - age as f32 / (14.0 * DAY);
                    recent_mass += strength;
                    strength
                } else {
                    0.0
                };
                for g in &genres {
                    if trend > 0.0 {
                        *t.recent_genres.entry(g.clone()).or_default() += per * trend;
                    }
                    *genre_mass.entry(g.clone()).or_default() += per;
                }
                let pair_count = genres.len().saturating_mul(genres.len().saturating_sub(1)) / 2;
                if pair_count > 0 {
                    #[allow(clippy::cast_precision_loss)]
                    let per_pair = w / pair_count as f32;
                    for (i, a) in genres.iter().enumerate() {
                        for b in &genres[i + 1..] {
                            *pair_mass.entry(format!("{a}|{b}")).or_default() += per_pair;
                        }
                    }
                }
            }
            let makers = if profile.directors.is_empty() {
                &profile.writers
            } else {
                &profile.directors
            };
            let mut maker_keys: HashSet<String> = HashSet::new();
            for n in makers.iter().take(4) {
                let k = key(n);
                if k.is_empty() {
                    continue;
                }
                maker_keys.insert(k.clone());
                *t.makers.entry(k.clone()).or_default() += w;
                t.display_names
                    .entry(k)
                    .or_insert_with(|| n.trim().to_owned());
            }
            for n in profile.cast.iter().take(4) {
                let k = key(n);
                if k.is_empty() {
                    continue;
                }
                *t.cast.entry(k.clone()).or_default() += w * 0.7;
                t.display_names
                    .entry(k)
                    .or_insert_with(|| n.trim().to_owned());
            }
            // Skip writers already credited as director/creator on this title so
            // show creators and writer-directors aren't counted twice.
            for n in profile.writers.iter().take(4) {
                let k = key(n);
                if k.is_empty() || maker_keys.contains(&k) {
                    continue;
                }
                *t.writers.entry(k.clone()).or_default() += w * 0.5;
                t.display_names
                    .entry(k)
                    .or_insert_with(|| n.trim().to_owned());
            }

            if w > 0.0 {
                positive_total += w;
                for c in &profile.countries {
                    let ck = key(c);
                    if !ck.is_empty() {
                        *country_mass.entry(ck).or_default() += w;
                    }
                }
                let mut theme_seen: HashSet<&str> = HashSet::new();
                for th in &profile.themes {
                    if !th.is_empty() && theme_seen.insert(th.as_str()) {
                        let m = theme_mass.entry(th.clone()).or_default();
                        m.0 += w;
                        m.1 += 1;
                    }
                }
                if genres.iter().any(|g| g == "animation") {
                    anim += w;
                }
                if genres.iter().any(|g| g == "documentary") {
                    docs += w;
                }
                if let Some(y) = profile.year.filter(|y| (1880..=2100).contains(y)) {
                    let dy = f64::from(y) - 2000.0;
                    let wf = f64::from(w);
                    year_w += wf;
                    year_sum += wf * dy;
                    year_sq += wf * dy * dy;
                }
                if let Some(r) = profile
                    .rating
                    .filter(|r| r.is_finite() && (0.0..=10.0).contains(r))
                {
                    rating_w += w;
                    rating_sum += w * r;
                }
                if let Some(origin) = entry.signals.like_origin() {
                    let title = if entry.title.trim().is_empty() {
                        profile.title.clone()
                    } else {
                        entry.title.clone()
                    };
                    t.liked.push(LikedTitle {
                        profile: profile.clone(),
                        title,
                        weight: w,
                        origin,
                    });
                }
            }
        }

        // Genre preference = share of engagement, lifted by how rare the genre is.
        let mass_total: f32 = genre_mass.values().map(|v| v.max(0.0)).sum();
        if mass_total > 0.0 {
            for (g, m) in genre_mass {
                let lifted = (m / mass_total) / genre_prior(&g).sqrt();
                t.genres.insert(g, lifted);
            }
            normalize_clamped(&mut t.genres);
        }
        if recent_mass > 0.0 {
            normalize_clamped(&mut t.recent_genres);
            // At full confidence, two parts established taste to one part recent.
            // A single detour gets at most 1/9 of the genre vote.
            t.recent_share = recent_mass.min(3.0) / 9.0;
        }
        if pair_mass.values().any(|v| *v > 0.0) {
            t.genre_pairs = pair_mass;
            normalize_clamped(&mut t.genre_pairs);
        }

        if positive_total > 0.0 {
            for (c, m) in country_mass {
                t.countries.insert(c, m / positive_total);
            }
            for (th, (m, n)) in theme_mass {
                let factor = if phoenix_catalog::is_concept_key(&th) {
                    1.0
                } else {
                    0.6
                };
                let share = m / positive_total;
                if share >= MIN_THEME_SHARE && (n >= 2 || share >= SOLO_THEME_SHARE) {
                    t.themes.insert(th, share * factor);
                }
            }
            t.animation_share = anim / positive_total;
            t.documentary_share = docs / positive_total;
        }
        if year_w > 0.0 {
            let mean_dy = year_sum / year_w;
            let var = (year_sq / year_w - mean_dy * mean_dy).max(0.0);
            #[allow(clippy::cast_possible_truncation)]
            {
                t.year_mean = Some((mean_dy + 2000.0) as f32);
                t.year_std = (var.sqrt() as f32).max(6.0);
            }
        }
        if rating_w > 0.0 {
            t.quality_bar = Some(rating_sum / rating_w);
        }
        t.liked.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        t.interests = group_interests(&mut t.liked);
        t
    }

    /// Apply only to independently qualified picks. Counts are distinct days
    /// from the last fortnight. A single glance or open is neutral.
    pub fn apply_pick_activity(&mut self, activity: Vec<(String, u32, u32)>) {
        self.pick_adjustments.clear();
        for (id, shown, opened) in activity {
            let adjustment = match opened {
                0 => -0.25 * f32::from(shown.saturating_sub(1).min(5) as u8),
                1 => 0.0,
                _ => 0.35,
            };
            if adjustment != 0.0 {
                self.pick_adjustments.insert(id, adjustment);
            }
        }
    }

    /// Adds extra IMDb ids (e.g. watched history beyond the hydration cap, or
    /// seen-only items) to the `seen` set so they are never recommended.
    pub fn add_seen(&mut self, ids: impl IntoIterator<Item = String>) {
        self.seen.extend(ids);
    }

    /// Whether there is anything positive to personalize from.
    pub fn is_empty(&self) -> bool {
        self.liked.is_empty() && !self.genres.values().any(|w| *w > 0.0)
    }

    /// Strongest people of a role with at least `min` affinity, best first.
    pub fn top_people(map: &HashMap<String, f32>, n: usize, min: f32) -> Vec<String> {
        let mut v: Vec<(&String, &f32)> = map.iter().filter(|(_, w)| **w >= min).collect();
        v.sort_by(|a, b| b.1.total_cmp(a.1).then_with(|| a.0.cmp(b.0)));
        v.into_iter().take(n).map(|(k, _)| k.clone()).collect()
    }

    /// Positively preferred genres, best first.
    pub fn top_genres(&self, n: usize) -> Vec<String> {
        let mut v: Vec<(&String, &f32)> = self.genres.iter().filter(|(_, w)| **w > 0.0).collect();
        v.sort_by(|a, b| b.1.total_cmp(a.1).then_with(|| a.0.cmp(b.0)));
        v.into_iter().take(n).map(|(k, _)| k.clone()).collect()
    }

    /// Prefer one distinctive genre per established interest, then fill from
    /// the global favorites within the existing page budget.
    pub(crate) fn discovery_genres(&self, n: usize) -> Vec<String> {
        let mut result = self.top_genres(n.min(2));
        for group in &self.interests {
            if result.len() >= n {
                break;
            }
            if let Some((key, _)) = group
                .genres
                .iter()
                .filter(|(k, _)| self.genres.get(*k).is_some_and(|w| *w > 0.0))
                .max_by(|(a, wa), (b, wb)| {
                    (**wa / genre_prior(a).sqrt())
                        .total_cmp(&(**wb / genre_prior(b).sqrt()))
                        .then_with(|| b.cmp(a))
                })
                && !result.contains(key)
            {
                result.push(key.clone());
            }
        }
        for key in self.top_genres(n) {
            if result.len() >= n {
                break;
            }
            if !result.contains(&key) {
                result.push(key);
            }
        }
        result
    }

    /// The `n` strongest themes (curated concept keys or Wikidata ids).
    pub fn top_themes(&self, n: usize) -> Vec<String> {
        let mut v: Vec<(&String, &f32)> = self.themes.iter().filter(|(_, w)| **w > 0.0).collect();
        v.sort_by(|a, b| b.1.total_cmp(a.1).then_with(|| a.0.cmp(b.0)));
        v.into_iter().take(n).map(|(k, _)| k.clone()).collect()
    }

    /// Display name for a people key.
    pub fn display(&self, key: &str) -> String {
        self.display_names
            .get(key)
            .cloned()
            .unwrap_or_else(|| key.to_owned())
    }
}

/// Divides by the largest positive value and clamps negative entries to `[-1, 1]`
/// so one abandoned rare genre can't swamp positive preferences.
fn normalize_clamped(map: &mut HashMap<String, f32>) {
    let max = map.values().copied().fold(0.0_f32, f32::max);
    if max > 0.0 {
        for v in map.values_mut() {
            *v = (*v / max).clamp(-1.0, 1.0);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const NOW: i64 = 1_795_737_600;
    const D: i64 = 86_400;

    pub(crate) fn prof(id: &str, genres: &[&str]) -> TitleProfile {
        TitleProfile {
            imdb_id: id.into(),
            title: id.into(),
            year: Some(2015),
            genres: genres.iter().map(|s| (*s).to_owned()).collect(),
            rating: Some(7.5),
            ..TitleProfile::default()
        }
    }

    fn entry(id: &str, kind: ContentKind, signals: Signals) -> HistoryEntry {
        HistoryEntry {
            imdb_id: id.into(),
            kind,
            title: id.into(),
            signals,
        }
    }

    fn sig(favorite: bool, watched: bool, days_ago: i64) -> Signals {
        Signals {
            favorite,
            watched,
            last_activity: NOW - days_ago * D,
            ..Signals::default()
        }
    }

    #[test]
    fn engagement_ranks_favorites_and_binges_above_single_watch() {
        let fav_watched = engagement(&sig(true, true, 1), NOW);
        let watched = engagement(&sig(false, true, 1), NOW);
        let binge = engagement(
            &Signals {
                episodes_watched: 40,
                last_activity: NOW - D,
                ..Signals::default()
            },
            NOW,
        );
        let one_ep = engagement(
            &Signals {
                episodes_watched: 1,
                last_activity: NOW - D,
                ..Signals::default()
            },
            NOW,
        );
        let mid_progress = engagement(
            &Signals {
                progress: Some(0.5),
                last_activity: NOW - D,
                ..Signals::default()
            },
            NOW,
        );
        assert!(
            fav_watched > binge && binge > watched && watched > one_ep && one_ep > mid_progress
        );
    }

    #[test]
    fn brief_playback_sample_is_neutral_until_abandoned_and_watched_never_double_counts() {
        let brief = Signals {
            progress: Some(0.02),
            last_activity: NOW - D,
            ..Signals::default()
        };
        assert_eq!(engagement(&brief, NOW), 0.0);
        assert_eq!(brief.like_origin(), None);

        let abandoned = Signals {
            progress: Some(0.05),
            last_activity: NOW - 30 * D,
            ..Signals::default()
        };
        assert!(engagement(&abandoned, NOW) < 0.0);

        let watched_only = engagement(&sig(false, true, 1), NOW);
        let watched_with_progress = engagement(
            &Signals {
                watched: true,
                progress: Some(0.5),
                last_activity: NOW - D,
                ..Signals::default()
            },
            NOW,
        );
        assert!((watched_only - watched_with_progress).abs() < 1e-5);
    }

    #[test]
    fn engagement_decays_with_age_but_never_vanishes() {
        let fresh = engagement(&sig(false, true, 0), NOW);
        let year_old = engagement(&sig(false, true, 365), NOW);
        assert!(fresh > year_old);
        assert!(year_old > fresh * 0.35);
    }

    #[test]
    fn undated_episode_binges_are_not_treated_as_ancient() {
        let undated = Signals {
            episodes_watched: 20,
            ..Signals::default()
        };
        let three_months = Signals {
            episodes_watched: 20,
            last_activity: NOW - 90 * D,
            ..Signals::default()
        };
        let a = engagement(&undated, NOW);
        let b = engagement(&three_months, NOW);
        assert!((a - b).abs() < 1e-3, "{a} vs {b}");
        assert!(a > engagement(&sig(true, false, 3), NOW) * 0.6);
    }

    #[test]
    fn seen_only_entries_exclude_from_recommendations_without_shaping_taste() {
        let pre_reset = Signals {
            seen_only: true,
            watched: true,
            last_activity: NOW - D,
            ..Signals::default()
        };
        assert_eq!(engagement(&pre_reset, NOW), 0.0);
        assert!(pre_reset.is_seen());
        let history = vec![(
            entry("old", ContentKind::Movie, pre_reset),
            prof("old", &["Fantasy"]),
        )];
        let t = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        assert!(t.is_empty());
        assert!(t.seen.contains("old"));
    }

    #[test]
    fn rare_genres_outweigh_ubiquitous_ones_and_pairs_are_learned() {
        let history = vec![
            (
                entry("a", ContentKind::Movie, sig(false, true, 1)),
                prof("a", &["Drama", "War"]),
            ),
            (
                entry("b", ContentKind::Movie, sig(false, true, 1)),
                prof("b", &["Drama", "War", "History"]),
            ),
        ];
        let t = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        assert!(t.genres["war"] > t.genres["drama"]);
        assert!((t.genre_pairs["drama|war"] - 1.0).abs() < 1e-6);
        assert_eq!(t.top_genres(1), ["war"]);
        assert_eq!(t.seen.len(), 2);
    }

    #[test]
    fn people_eras_quality_origins_and_no_creator_double_count() {
        let mut a = prof("a", &["Sci-Fi", "Thriller"]);
        a.directors = vec!["Denis Villeneuve".into()];
        a.writers = vec!["Denis Villeneuve".into(), "Eric Heisserer".into()];
        a.cast = vec!["Amy Adams".into()];
        a.year = Some(2016);
        a.rating = Some(7.9);
        let mut b = prof("b", &["Sci-Fi", "Drama"]);
        b.directors = vec!["Denis Villeneuve".into()];
        b.year = Some(2021);
        b.rating = Some(8.0);
        let history = vec![
            (entry("a", ContentKind::Movie, sig(true, false, 3)), a),
            (entry("b", ContentKind::Movie, sig(false, true, 3)), b),
        ];
        let t = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        assert_eq!(
            TasteProfile::top_people(&t.makers, 1, 0.5),
            ["denis villeneuve"]
        );
        // Writer-director is not duplicated in `writers`; co-writer is kept.
        assert!(!t.writers.contains_key("denis villeneuve"));
        assert!(t.writers.contains_key("eric heisserer"));
        assert_eq!(t.display("denis villeneuve"), "Denis Villeneuve");
        assert!((2016.0..=2021.0).contains(&t.year_mean.unwrap()));
        assert!(t.quality_bar.unwrap() > 7.8);
        assert_eq!(t.liked[0].profile.imdb_id, "a");
        assert_eq!(t.liked[0].origin, LikeOrigin::Favorited);
        assert_eq!(t.liked[1].profile.imdb_id, "b");
        assert_eq!(t.liked[1].origin, LikeOrigin::Watched);
    }

    #[test]
    fn other_kind_counts_less_than_target_kind() {
        let history = vec![
            (
                entry("movie", ContentKind::Movie, sig(false, true, 1)),
                prof("movie", &["Western"]),
            ),
            (
                entry("show", ContentKind::Show, sig(false, true, 1)),
                prof("show", &["War"]),
            ),
        ];
        let for_shows = TasteProfile::learn(&history, ContentKind::Show, NOW);
        assert!(for_shows.genres["war"] > for_shows.genres["western"] * 0.9);
        let for_movies = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        assert!(for_movies.genres["western"] > for_movies.genres["war"]);
    }

    #[test]
    fn malformed_ratings_years_progress_and_duplicate_genres_cannot_poison_profile() {
        let nan_prog = Signals {
            progress: Some(f32::NAN),
            last_activity: NOW - D,
            ..Signals::default()
        };
        assert_eq!(engagement(&nan_prog, NOW), 0.0);
        assert!(!nan_prog.is_seen());
        assert_eq!(nan_prog.like_origin(), None);

        let mut weird = prof("weird", &["Action", "action", "Drama", "  "]);
        weird.rating = Some(f32::NAN);
        weird.year = Some(0);
        let mut normal = prof("normal", &["Action", "Drama"]);
        normal.rating = Some(8.2);
        normal.year = Some(2024);
        let history = vec![
            (
                entry("weird", ContentKind::Movie, sig(false, true, 1)),
                weird,
            ),
            (
                entry("normal", ContentKind::Movie, sig(false, true, 1)),
                normal,
            ),
        ];
        let t = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        assert!(!t.genre_pairs.contains_key("action|action"));
        assert!(t.quality_bar.is_some_and(|r| (r - 8.2).abs() < 1e-4));
        assert!(t.year_mean.is_some_and(|y| (y - 2024.0).abs() < 1e-4));
        assert!((t.year_std - 6.0).abs() < 1e-4);
    }

    #[test]
    fn themes_shared_by_liked_titles_become_a_preference() {
        let watched = Signals {
            watched: true,
            last_activity: NOW - D,
            ..Signals::default()
        };
        let themed = |id: &str, themes: &[&str]| {
            let mut p = prof(id, &["Horror"]);
            p.themes = themes.iter().map(|s| (*s).to_owned()).collect();
            (entry(id, ContentKind::Movie, watched.clone()), p)
        };
        let history = vec![
            themed("a", &["vampire", "Q21401869"]),
            themed("b", &["vampire", "Q21401869"]),
            themed("c", &["heist"]),
            themed("d", &[]),
            themed("e", &[]),
            themed("f", &[]),
        ];
        let t = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        let vampire = t.themes["vampire"];
        assert!(
            (vampire - 2.0 / 6.0).abs() < 1e-3,
            "share of liked titles: {vampire}"
        );
        // A niche Wikidata id counts for less than a curated concept.
        assert!(t.themes["Q21401869"] < vampire);
        // One heist film in six is not a taste yet.
        assert!(!t.themes.contains_key("heist"));
        assert_eq!(t.top_themes(1), ["vampire"]);
    }

    #[test]
    fn a_binge_library_cannot_drown_out_movies_but_still_helps_cold_starts() {
        let mut history: Vec<_> = (0..32)
            .map(|i| {
                let id = format!("s{i}");
                (
                    entry(&id, ContentKind::Show, sig(true, true, 1)),
                    prof(&id, &["War"]),
                )
            })
            .collect();
        let cold = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        assert!(!cold.is_empty());
        history.push((
            entry("m", ContentKind::Movie, sig(false, true, 7)),
            prof("m", &["Horror"]),
        ));
        let taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        assert_eq!(taste.liked[0].title, "m");
        assert_eq!(taste.interests.len(), 2);
        assert!(taste.discovery_genres(4).contains(&"horror".into()));
    }

    #[test]
    fn recent_mix_needs_repeated_same_kind_activity_and_expires() {
        let mut history = vec![
            (
                entry("a", ContentKind::Movie, sig(false, true, 0)),
                prof("a", &["Crime"]),
            ),
            (
                entry("b", ContentKind::Show, sig(false, true, 0)),
                prof("b", &["Music"]),
            ),
            (
                entry("c", ContentKind::Movie, sig(false, true, 80)),
                prof("c", &["Drama"]),
            ),
        ];
        let one = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        assert!(one.recent_share > 0.0 && one.recent_share < 0.12);
        assert_eq!(one.recent_genres.len(), 1);
        for id in ["d", "e"] {
            history.push((
                entry(id, ContentKind::Movie, sig(false, true, 0)),
                prof(id, &["Crime"]),
            ));
        }
        let repeated = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        assert!((repeated.recent_share - 1.0 / 3.0).abs() < 0.001);
        let expired = TasteProfile::learn(&history, ContentKind::Movie, NOW + 15 * D);
        assert_eq!(expired.recent_share, 0.0);
        assert!(expired.genres.contains_key("crime"));
    }

    #[test]
    fn another_interest_survives_twenty_stronger_anchors() {
        let mut history: Vec<_> = (0..28)
            .map(|i| {
                let id = format!("m{i}");
                (
                    entry(&id, ContentKind::Movie, sig(true, true, 1)),
                    prof(&id, &["War"]),
                )
            })
            .collect();
        history.push((
            entry("m", ContentKind::Movie, sig(false, true, 90)),
            prof("m", &["Horror"]),
        ));
        let taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        assert_eq!(taste.liked.len(), 20);
        assert!(taste.liked.iter().any(|e| e.title == "m"));
    }
}
