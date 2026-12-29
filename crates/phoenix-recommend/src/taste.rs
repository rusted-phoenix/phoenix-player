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

use phoenix_catalog::{ThemeWeights, TitleProfile};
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
    /// Used as fallback for any per-signal timestamp left `None`.
    pub last_activity: i64,
    /// When the title was favorited (`None` falls back to `last_activity`; `Some(0)` = unknown).
    pub favorite_at: Option<i64>,
    /// When the title was marked watched (`None` falls back to `last_activity`; `Some(0)` = unknown).
    pub watched_at: Option<i64>,
    /// Latest watched-episode date (`None` falls back to `last_activity`; `Some(0)` = unknown).
    pub episodes_at: Option<i64>,
    /// When playback progress was saved (`None` falls back to `last_activity`; `Some(0)` = unknown).
    pub progress_at: Option<i64>,
    /// Verified repeat completions beyond the first watch (`0` = single watch or unknown).
    pub replays: u32,
    /// Known to be seen but not to shape taste: excluded from candidates
    /// (`seen`) with zero weight in the taste profile.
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

    /// Latest known Unix timestamp among positive signals only (`0` = unknown).
    /// A brief `< 10 %` sample never refreshes an old favorite or completion.
    pub fn positive_activity_at(&self) -> i64 {
        if self.seen_only {
            return 0;
        }
        let mut best = 0_i64;
        if self.favorite {
            best = best.max(self.favorite_at.unwrap_or(self.last_activity));
        }
        if self.watched {
            best = best.max(self.watched_at.unwrap_or(self.last_activity));
        }
        if self.episodes_watched > 0 {
            best = best.max(self.episodes_at.unwrap_or(self.last_activity));
        }
        if self
            .progress
            .is_some_and(|f| f.is_finite() && f >= MIN_POSITIVE_PROGRESS)
        {
            best = best.max(self.progress_at.unwrap_or(self.last_activity));
        }
        best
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

#[allow(clippy::cast_precision_loss)] // timestamps / counts: precision irrelevant
fn age_days_of(ts: i64, now_unix: i64) -> f32 {
    if ts <= 0 {
        UNKNOWN_AGE_DAYS
    } else {
        (now_unix.saturating_sub(ts).max(0) as f32) / DAY
    }
}

/// Single parameterized recency decay curve (`recency_shift` in `[-1, 1]`).
/// At `0.0` this is identical to `0.35 + 0.65 · 0.5^(age / 120)`.
fn recency_decay(age_days: f32, recency_shift: f32) -> f32 {
    let r = recency_shift.clamp(-1.0, 1.0);
    if r == 0.0 {
        return 0.35 + 0.65 * 0.5_f32.powf(age_days / 120.0);
    }
    let (floor, half_life) = if r < 0.0 {
        (0.35 + 0.50 * (-r), 120.0 + 240.0 * (-r))
    } else {
        (0.35 - 0.25 * r, 120.0 - 80.0 * r)
    };
    floor + (1.0 - floor) * 0.5_f32.powf(age_days / half_life)
}

/// Small, capped diminishing boost for verified repeat watches, separate from
/// favorites and episode counts.
fn replay_boost(replays: u32) -> f32 {
    if replays == 0 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss)]
    (0.45 * (replays as f32).ln_1p()).min(1.0)
}

/// How much the user liked a title, recency-weighted (negative = disliked).
pub fn engagement(s: &Signals, now_unix: i64) -> f32 {
    engagement_with_recency(s, now_unix, 0.0)
}

/// Combined signal strength before decay. Only dated picks infer abandonment
/// from the age of an unfinished sample.
fn base_engagement(s: &Signals, old_sample: bool) -> f32 {
    if s.seen_only {
        return 0.0;
    }
    let mut w = 0.0_f32;
    if s.favorite {
        w += 3.0;
    }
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
            if old_sample && nothing_else {
                w -= 0.8;
            }
        } else {
            watch_w = watch_w.max(0.6 + 1.4 * f);
        }
    }
    if s.watched || s.episodes_watched > 0 {
        w += replay_boost(s.replays);
    }
    w += watch_w;
    w
}

/// [`engagement`] parameterized once by `recency_shift` (`-1` long-term … `+1` recent).
/// Per-signal dates keep a recent abandoned sample from refreshing an older
/// favorite or completion.
pub fn engagement_with_recency(s: &Signals, now_unix: i64, recency_shift: f32) -> f32 {
    if s.seen_only {
        return 0.0;
    }
    let has_per_signal_dates = s.favorite_at.is_some()
        || s.watched_at.is_some()
        || s.episodes_at.is_some()
        || s.progress_at.is_some();
    if !has_per_signal_dates {
        let age_days = age_days_of(s.last_activity, now_unix);
        return base_engagement(s, age_days >= 14.0) * recency_decay(age_days, recency_shift);
    }

    let ts = |opt: Option<i64>| opt.unwrap_or(s.last_activity);
    let mut total = 0.0_f32;
    if s.favorite {
        let d = recency_decay(age_days_of(ts(s.favorite_at), now_unix), recency_shift);
        total += 3.0 * d;
    }
    // Watch signals take their max decayed contribution so marked-watched +
    // leftover progress never double-counts, and an old watch keeps its own date.
    let mut watch_decayed = 0.0_f32;
    let mut watch_ts_for_replay = 0_i64;
    if s.watched {
        let t = ts(s.watched_at);
        let v = 2.0 * recency_decay(age_days_of(t, now_unix), recency_shift);
        if v >= watch_decayed {
            watch_decayed = v;
            watch_ts_for_replay = t;
        }
    }
    if s.episodes_watched > 0 {
        let t = ts(s.episodes_at);
        #[allow(clippy::cast_precision_loss)]
        let eps = s.episodes_watched as f32;
        let base = (1.0 + 0.6 * eps.ln_1p()).min(3.5);
        let v = base * recency_decay(age_days_of(t, now_unix), recency_shift);
        if v >= watch_decayed {
            watch_decayed = v;
            watch_ts_for_replay = t;
        }
    }
    if let Some(f) = s.progress.filter(|f| f.is_finite()) {
        let f = f.clamp(0.0, 1.0);
        let p_age = age_days_of(ts(s.progress_at), now_unix);
        let nothing_else = !s.favorite && !s.watched && s.episodes_watched == 0;
        if f >= 0.9 {
            let v = 2.0 * recency_decay(p_age, recency_shift);
            watch_decayed = watch_decayed.max(v);
        } else if f < MIN_POSITIVE_PROGRESS {
            if p_age >= 14.0 && nothing_else {
                total -= 0.8 * recency_decay(p_age, recency_shift);
            }
        } else {
            let v = (0.6 + 1.4 * f) * recency_decay(p_age, recency_shift);
            watch_decayed = watch_decayed.max(v);
        }
    }
    total += watch_decayed;
    if s.replays > 0 && (s.watched || s.episodes_watched > 0) {
        total += replay_boost(s.replays)
            * recency_decay(age_days_of(watch_ts_for_replay, now_unix), recency_shift);
    }
    total
}

/// Blend a two-week trend with long-term engagement, parameterized by
/// `recency_shift` (`[-1, 1]`) and `cross_kind` (`0` = Off, `1` = Standard, `2` = Most).
pub(crate) fn target_weight_with(
    e: &HistoryEntry,
    target: ContentKind,
    now: i64,
    recency_shift: f32,
    cross_kind: f32,
) -> f32 {
    let s = &e.signals;
    let kind = if e.kind == target {
        1.0
    } else {
        0.4 * cross_kind.clamp(0.0, 2.0)
    };
    if kind == 0.0 {
        return 0.0;
    }
    let pos_ts = s.positive_activity_at();
    let ts = if pos_ts > 0 { pos_ts } else { s.last_activity };
    let days = age_days_of(ts, now);
    let r = recency_shift.clamp(-1.0, 1.0);
    let trend_amp = if r < 0.0 {
        0.2 * (1.0 + r)
    } else {
        0.2 + 0.3 * r
    };
    let recent = 0.5_f32.powf(days / 14.0);
    let trend = (1.0 - trend_amp) + trend_amp * recent;
    engagement_with_recency(s, now, r) * kind * trend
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
    /// Movie or show.
    pub kind: ContentKind,
    /// The liked title's metadata.
    pub profile: TitleProfile,
    /// Display title.
    pub title: String,
    /// Kind-adjusted engagement weight (> 0).
    pub weight: f32,
    /// Whether the user actually watched it or only favorited it.
    pub origin: LikeOrigin,
    /// The interest it belongs to (index in [`TasteProfile::interests`]).
    pub(crate) interest: usize,
}

/// A cluster of related titles. The strongest title represents its genre and
/// subject mix for assignment; all members contribute to the profile.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Interest {
    pub(crate) genres: HashMap<String, f32>,
    pub(crate) themes: HashMap<String, f32>,
    pub(crate) makers: HashMap<String, f32>,
    pub(crate) weight: f32,
    /// How sure we are that this is a real interest, `0..=1`: its share of the
    /// history (full at [`ESTABLISHED_SHARE`]) or, if higher, the part of the
    /// group that shares one director or creator. A few unrelated titles stay
    /// low, two films by one director don't.
    pub(crate) established: f32,
}

const MAX_INTERESTS: usize = 6;
/// Recurring themes needed before one can be compared with the usual one.
const MIN_THEME_BACKGROUND: usize = 20;
/// Titles beyond the plot anchors kept for item-to-item matching.
const MAX_EXTRA_ANCHORS: usize = 100;
/// Titles from which a theme recurs in a large library, and how many of the
/// recurring ones are counted.
const RECURRING_TITLES: u32 = 3;
const MAX_COUNTED: usize = 150;
/// Share of the history from which an interest counts fully.
const ESTABLISHED_SHARE: f32 = 0.20;
/// Bounded engagement multiplier for a user-pinned eligible positive title.
const PIN_WEIGHT_BOOST: f32 = 1.35;

/// Group before trimming the plot-anchor list so a smaller interest can survive
/// twenty stronger titles in a different genre. Returns `(interests, extra_anchors)`
/// so titles beyond `plot::MAX_ANCHORS` remain available to the sparse anchor index.
fn group_interests(
    liked: &mut Vec<LikedTitle>,
    signals: SignalWeights,
) -> (Vec<Interest>, Vec<LikedTitle>) {
    let mut groups: Vec<Vec<LikedTitle>> = Vec::new();
    for l in liked.drain(..) {
        let best = groups
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let anchor = &g[0].profile;
                let overlap = if signals.genres > 0.0 {
                    phoenix_catalog::genre_similarity(&anchor.genres, &l.profile.genres)
                } else {
                    0.0
                };
                let subject = signals.themes > 0.0
                    && anchor.themes.iter().any(|t| {
                        phoenix_catalog::is_strong_subject(t) && l.profile.themes.contains(t)
                    });
                (i, overlap + if subject { 0.55 } else { 0.0 })
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, score)) = best
            && (score >= 0.35 || groups.len() == MAX_INTERESTS)
        {
            groups[i].push(LikedTitle { interest: i, ..l });
        } else {
            let interest = groups.len();
            groups.push(vec![LikedTitle { interest, ..l }]);
        }
    }
    let mut interests = Vec::new();
    for g in &mut groups {
        let mut interest = Interest::default();
        let mut maker_titles: HashMap<String, u32> = HashMap::new();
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
            let makers = if l.profile.directors.is_empty() {
                &l.profile.writers
            } else {
                &l.profile.directors
            };
            for mk in makers
                .iter()
                .take(4)
                .map(|m| key(m))
                .collect::<HashSet<_>>()
            {
                if !mk.is_empty() {
                    *maker_titles.entry(mk.clone()).or_default() += 1;
                    *interest.makers.entry(mk).or_default() += l.weight;
                }
            }
        }
        if signals.makers > 0.0 {
            let tied = interest
                .makers
                .iter()
                .filter(|(mk, _)| maker_titles.get(*mk).is_some_and(|n| *n >= 2))
                .map(|(_, weight)| *weight)
                .fold(0.0, f32::max);
            interest.established = tied / interest.weight.max(1e-3);
        }
        interests.push(interest);
        g.reverse();
    }
    let total: f32 = interests.iter().map(|i| i.weight).sum();
    for i in &mut interests {
        let share = i.weight / total.max(1e-3);
        i.established = i.established.max(share / ESTABLISHED_SHARE).min(1.0);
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
    liked.sort_by(|a, b| {
        b.weight
            .total_cmp(&a.weight)
            .then_with(|| a.profile.imdb_id.cmp(&b.profile.imdb_id))
    });
    let mut extra: Vec<LikedTitle> = groups.into_iter().flatten().collect();
    extra.sort_by(|a, b| {
        b.weight
            .total_cmp(&a.weight)
            .then_with(|| a.profile.imdb_id.cmp(&b.profile.imdb_id))
    });
    (interests, extra)
}

/// How far the rules for large libraries apply: not at all up to 40 liked
/// titles, fully from 100. In a small library every title says something; in a
/// large one, one-off watches and everyday keywords turn up by the dozen.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn large_library(liked: usize) -> f32 {
    ((liked as f32 - 40.0) / 60.0).clamp(0.0, 1.0)
}

/// The themes that recur in a large library, given the ones of each title: the
/// most frequent first, as many as are worth counting. None in a small library.
pub(crate) fn recurring_themes<'a>(library: impl Iterator<Item = &'a [String]>) -> Vec<&'a str> {
    let mut all = 0;
    let mut titles: HashMap<&str, u32> = HashMap::new();
    for themes in library {
        all += 1;
        for t in themes.iter().collect::<HashSet<_>>() {
            *titles.entry(t).or_default() += 1;
        }
    }
    if large_library(all) <= 0.0 {
        return Vec::new();
    }
    let most = most_recurring(titles.into_iter());
    most.into_iter().map(|(t, _)| t).collect()
}

/// The themes most titles have, as many as are counted.
fn most_recurring<'a>(titles: impl Iterator<Item = (&'a str, u32)>) -> Vec<(&'a str, u32)> {
    let mut v: Vec<(&str, u32)> = titles.filter(|(_, n)| *n >= RECURRING_TITLES).collect();
    v.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    v.truncate(MAX_COUNTED);
    v
}

/// Lowers the weight of anchors outside the user's interests and keeps the
/// strongest [`MAX_EXTRA_ANCHORS`]. Among hundreds of titles some stray one
/// resembles almost any candidate, so on its own it is weak evidence. Counts
/// as much as `genres` do, since those tell what is outside.
fn weigh_extra_anchors(
    extra: &mut Vec<LikedTitle>,
    interests: &[Interest],
    large: f32,
    genres: f32,
) {
    if large <= 0.0 {
        return;
    }
    let strength = large * genres.clamp(0.0, 1.0);
    for l in extra.iter_mut() {
        let genres: HashSet<String> = l.profile.genres.iter().map(|g| key(g)).collect();
        #[allow(clippy::cast_precision_loss)]
        let count = genres.len().max(1) as f32;
        let fit = interests
            .iter()
            .map(|i| {
                // Sorted: a float sum in random set order isn't repeatable.
                let mut shares: Vec<f32> = genres
                    .iter()
                    .filter_map(|g| i.genres.get(g).copied())
                    .collect();
                shares.sort_by(f32::total_cmp);
                shares.iter().sum::<f32>() / count / i.weight.max(1e-3) * i.established
            })
            .fold(0.0, f32::max);
        let trust = 0.3 + 0.7 * (1.5 * fit).min(1.0);
        // Ranking uses the square root of the weight.
        l.weight *= (1.0 - strength * (1.0 - trust)).powi(2);
    }
    extra.sort_by(|a, b| {
        b.weight
            .total_cmp(&a.weight)
            .then_with(|| a.profile.imdb_id.cmp(&b.profile.imdb_id))
    });
    extra.truncate(MAX_EXTRA_ANCHORS);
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
    /// Long-term (−1) ↔ recent (+1) taste.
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
    /// How telling each theme is, 0 to 1 (`CatalogClient::theme_weights`).
    /// Empty when the source can't say; every theme then counts by kind.
    pub theme_weights: ThemeWeights,
    /// How much people in general watch about a theme (`CatalogClient::theme_fame`).
    pub theme_fame: HashMap<String, f32>,
    /// Liked titles of this kind in the whole library.
    pub(crate) liked_titles: usize,
    /// How many of them have each theme.
    pub(crate) theme_titles: HashMap<String, u32>,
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
    /// Watched/favorited titles used for lexical plot matching (at most 20,
    /// round-robin across interests, strongest first).
    pub liked: Vec<LikedTitle>,
    /// All remaining positive watched/favorited titles beyond the 20 plot
    /// anchors, strongest first, indexed sparsely by feature during ranking.
    pub extra_anchors: Vec<LikedTitle>,
    /// Separate subject and genre distributions for up to six interests.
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

#[derive(Clone, Copy)]
pub(crate) enum HistoryWeighting {
    Personal { now: i64, cross_kind: f32 },
    Similar,
}

impl TasteProfile {
    /// Learns a profile for recommending `target` titles from `history`
    /// (each entry paired with its catalog metadata).
    pub fn learn(
        history: &[(HistoryEntry, TitleProfile)],
        target: ContentKind,
        now_unix: i64,
    ) -> Self {
        Self::learn_with(history, target, now_unix, 0.0, 1.0)
    }

    /// [`Self::learn`] parameterized by `recency_shift` (`[-1, 1]`) and
    /// `cross_kind` (`0` = Off, `1` = Standard, `2` = Most).
    pub fn learn_with(
        history: &[(HistoryEntry, TitleProfile)],
        target: ContentKind,
        now_unix: i64,
        recency_shift: f32,
        cross_kind: f32,
    ) -> Self {
        Self::learn_with_pins(
            history,
            target,
            now_unix,
            recency_shift,
            cross_kind,
            &HashSet::new(),
        )
    }

    /// [`Self::learn_with`] also giving eligible positive `pinned` titles a
    /// bounded boost.
    pub fn learn_with_pins(
        history: &[(HistoryEntry, TitleProfile)],
        target: ContentKind,
        now_unix: i64,
        recency_shift: f32,
        cross_kind: f32,
        pinned: &HashSet<String>,
    ) -> Self {
        Self::learn_weighted(
            history,
            target,
            HistoryWeighting::Personal {
                now: now_unix,
                cross_kind,
            },
            SignalWeights {
                recency: recency_shift,
                ..Default::default()
            },
            pinned,
        )
    }

    /// Apply signal availability before clustering, including anchor selection.
    pub(crate) fn learn_weighted(
        history: &[(HistoryEntry, TitleProfile)],
        target: ContentKind,
        weighting: HistoryWeighting,
        signals: SignalWeights,
        pinned: &HashSet<String>,
    ) -> Self {
        let (now_unix, cross_kind, recency_shift) = match weighting {
            HistoryWeighting::Personal { now, cross_kind } => (now, cross_kind, signals.recency),
            HistoryWeighting::Similar => (0, 0.0, 0.0),
        };
        let mut t = Self {
            weights: signals,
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

        let ck = cross_kind.clamp(0.0, 2.0);
        // When this kind has real history, even a very large library of the
        // other kind gets at most one third of the combined positive mass at
        // standard cross-kind weight (scaled proportionally by `ck`).
        let weights: Vec<_> = history
            .iter()
            .map(|(e, _)| {
                let w = match weighting {
                    HistoryWeighting::Personal { .. } => {
                        target_weight_with(e, target, now_unix, recency_shift, ck)
                    }
                    HistoryWeighting::Similar => base_engagement(&e.signals, false),
                };
                if w > 0.0 && pinned.contains(&e.imdb_id) {
                    w * PIN_WEIGHT_BOOST
                } else {
                    w
                }
            })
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
        let transfer = if ck <= 0.0 {
            0.0
        } else if own > 0.0 && other > 0.0 {
            (0.5 * ck * own / other).min(1.0)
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
                let pos_ts = entry.signals.positive_activity_at();
                let age = now_unix.saturating_sub(pos_ts).max(0);
                let trend = if matches!(weighting, HistoryWeighting::Personal { .. })
                    && w > 0.0
                    && entry.kind == target
                    && pos_ts > 0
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
                    if entry.kind == target {
                        t.liked_titles += 1;
                        for th in profile.themes.iter().collect::<HashSet<_>>() {
                            *t.theme_titles.entry(th.clone()).or_default() += 1;
                        }
                    }
                    let title = if entry.title.trim().is_empty() {
                        profile.title.clone()
                    } else {
                        entry.title.clone()
                    };
                    t.liked.push(LikedTitle {
                        kind: entry.kind,
                        profile: profile.clone(),
                        title,
                        weight: w,
                        origin,
                        interest: 0,
                    });
                }
            }
        }

        // Genre preference = share of engagement, lifted by how rare the genre is.
        // Sorted, because a float sum in random map order differs in its last
        // digits and could swap two nearly equal picks between runs.
        let mut masses: Vec<f32> = genre_mass.values().map(|v| v.max(0.0)).collect();
        masses.sort_by(f32::total_cmp);
        let mass_total: f32 = masses.iter().sum();
        if mass_total > 0.0 {
            for (g, m) in genre_mass {
                let lifted = (m / mass_total) / genre_prior(&g).sqrt();
                t.genres.insert(g, lifted);
            }
            normalize_clamped(&mut t.genres);
        }
        if recent_mass > 0.0 {
            normalize_clamped(&mut t.recent_genres);
            // At standard recency (0.0): two parts established taste to one part recent.
            // A single detour gets at most 1/9 of the genre vote.
            let base = recent_mass.min(3.0) / 9.0;
            let r = recency_shift.clamp(-1.0, 1.0);
            t.recent_share = if r < 0.0 {
                base * (1.0 + r)
            } else {
                (base * (1.0 + 0.5 * r)).min(0.5)
            };
        }
        if pair_mass.values().any(|v| *v > 0.0) {
            t.genre_pairs = pair_mass;
            normalize_clamped(&mut t.genre_pairs);
        }

        if positive_total > 0.0 {
            for (c, m) in country_mass {
                t.countries.insert(c, m / positive_total);
            }
            // A favourite theme stands out from the ones that recur in every
            // large library: compare it with the middle recurring theme.
            let large = large_library(t.liked.len());
            let mut recurring_masses: Vec<f32> = theme_mass
                .values()
                .filter(|(_, n)| *n >= 2)
                .map(|(m, _)| *m)
                .collect();
            recurring_masses.sort_by(f32::total_cmp);
            let usual = recurring_masses
                .get(recurring_masses.len() / 2)
                .map_or(1e-3, |m| m.max(1e-3));
            // With only a few themes the real share is telling enough; only
            // the lift for small shares below has to be earned.
            let many_themes = recurring_masses.len() >= MIN_THEME_BACKGROUND;
            for (th, (m, n)) in theme_mass {
                let factor = if phoenix_catalog::is_strong_subject(&th) {
                    1.0
                } else {
                    0.6
                };
                let share = m / positive_total;
                // Keep recurring themes even in large libraries where a genuine
                // multi-title niche (2+ titles, meaningful mass) naturally has a
                // small fraction of total watch history.
                let recurring = n >= 2 && (share >= MIN_THEME_SHARE || m >= 0.85);
                let solo = n == 1 && share >= SOLO_THEME_SHARE;
                if recurring || solo {
                    let effective = if n >= 2 {
                        // Only floor recurring themes that would otherwise be
                        // diluted near zero in large libraries; small/medium
                        // libraries keep their exact `share`.
                        let support = (m / (m + 10.0)).min(0.25);
                        let stands_out = ((m / usual - 1.0) / 3.0).clamp(0.0, 1.0);
                        let trust = 1.0 - large * (1.0 - stands_out);
                        let share = if many_themes { share * trust } else { share };
                        share.max(support * trust)
                    } else {
                        share
                    };
                    if effective > 0.0 {
                        t.themes.insert(th, effective * factor);
                    }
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
        t.liked.sort_by(|a, b| {
            b.weight
                .total_cmp(&a.weight)
                .then_with(|| a.profile.imdb_id.cmp(&b.profile.imdb_id))
        });
        let large = large_library(t.liked.len());
        let (interests, mut extra) = group_interests(&mut t.liked, signals);
        weigh_extra_anchors(&mut extra, &interests, large, signals.genres);
        t.interests = interests;
        t.extra_anchors = extra;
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

    /// Themes a large library has clearly more titles about than others of its
    /// size, and how much each says (0 to 1), strongest first. The middle
    /// recurring theme shows what is usual, so the superheroes in every big
    /// collection of hits don't count, fifteen heist films do.
    #[allow(clippy::cast_precision_loss)] // title counts
    pub(crate) fn standing_themes(&self) -> Vec<(&String, f32)> {
        // Others may be known by chance, from a page that was opened.
        let most = most_recurring(self.theme_titles.iter().map(|(k, n)| (k.as_str(), *n)));
        let counted: Vec<(&String, f32, f32)> = most
            .into_iter()
            .filter_map(|(k, n)| {
                let (key, fame) = self.theme_fame.get_key_value(k)?;
                Some((key, n as f32, *fame))
            })
            .collect();
        let mut ratios: Vec<f32> = counted.iter().map(|(_, n, fame)| n / fame).collect();
        ratios.sort_by(f32::total_cmp);
        let Some(usual) = ratios.get(ratios.len() / 2) else {
            return Vec::new();
        };
        let large = large_library(self.liked_titles);
        let mut v: Vec<(&String, f32)> = counted
            .iter()
            .filter_map(|(k, n, fame)| {
                let expected = usual * fame;
                // In standard deviations, so three titles by chance say little.
                let above = (n - expected) / (expected + 1.0).sqrt();
                let clear = ((above - 1.0) / 3.0).clamp(0.0, 1.0);
                let weight = clear * large * self.theme_weights.get(k)?;
                (weight > 0.0).then_some((*k, weight))
            })
            .collect();
        v.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        v
    }

    /// Adds extra IMDb ids (e.g. watched history beyond the hydration cap, or
    /// seen-only items) to the `seen` set so they are never recommended.
    pub fn add_seen(&mut self, ids: impl IntoIterator<Item = String>) {
        self.seen.extend(ids);
    }

    /// Whether there is anything positive to personalize from.
    pub fn is_empty(&self) -> bool {
        self.liked.is_empty()
            && self.extra_anchors.is_empty()
            && !self.genres.values().any(|w| *w > 0.0)
    }

    /// Strongest people of a role with at least `min` affinity, best first.
    pub fn top_people(map: &HashMap<String, f32>, n: usize, min: f32) -> Vec<String> {
        let mut v: Vec<(&String, &f32)> = map.iter().filter(|(_, w)| **w >= min).collect();
        v.sort_by(|a, b| b.1.total_cmp(a.1).then_with(|| a.0.cmp(b.0)));
        v.into_iter().take(n).map(|(k, _)| k.clone()).collect()
    }

    /// Selects up to `n` maker keys for candidate retrieval, giving a distinct
    /// secondary interest cluster a fair slot within the same request budget
    /// instead of spending every maker search on one dominant burst.
    pub(crate) fn discovery_makers(&self, n: usize, min: f32) -> Vec<String> {
        if n == 0 {
            return Vec::new();
        }
        let mut result = Self::top_people(&self.makers, 1, min);
        if self.interests.len() > 1 && result.len() < n {
            // Check clusters in descending weight order, skipping the cluster
            // already represented by `result[0]`.
            let mut order: Vec<usize> = (0..self.interests.len()).collect();
            order.sort_by(|&a, &b| {
                self.interests[b]
                    .weight
                    .total_cmp(&self.interests[a].weight)
            });
            let first_maker = result.first().cloned();
            let secondary_min = (min * 0.65).max(0.5);
            for idx in order {
                if result.len() >= n {
                    break;
                }
                let group = &self.interests[idx];
                if group.weight < 0.75 {
                    continue;
                }
                if first_maker
                    .as_ref()
                    .is_some_and(|m| group.makers.contains_key(m))
                {
                    continue;
                }
                if let Some((mk, _)) = group
                    .makers
                    .iter()
                    .filter(|(k, _)| {
                        !result.contains(k)
                            && self.makers.get(*k).is_some_and(|w| *w >= secondary_min)
                    })
                    .max_by(|(a, wa), (b, wb)| wa.total_cmp(wb).then_with(|| b.cmp(a)))
                {
                    result.push(mk.clone());
                }
            }
        }
        for mk in Self::top_people(&self.makers, n, min) {
            if result.len() >= n {
                break;
            }
            if !result.contains(&mk) {
                result.push(mk);
            }
        }
        result
    }

    /// Positively preferred genres, best first.
    pub fn top_genres(&self, n: usize) -> Vec<String> {
        let mut v: Vec<(&String, &f32)> = self.genres.iter().filter(|(_, w)| **w > 0.0).collect();
        v.sort_by(|a, b| b.1.total_cmp(a.1).then_with(|| a.0.cmp(b.0)));
        v.into_iter().take(n).map(|(k, _)| k.clone()).collect()
    }

    /// The liked titles in the order to search for more like them: strongest
    /// first, but every interest in turn, a large one more often. Otherwise
    /// the few that can be searched would all come from the largest.
    pub(crate) fn search_order(&self) -> Vec<&LikedTitle> {
        let mut turns = vec![0.0_f32; self.interests.len()];
        let mut order: Vec<(f32, &LikedTitle)> = self
            .liked
            .iter()
            .map(|l| {
                let Some(turn) = turns.get_mut(l.interest) else {
                    return (f32::MAX, l);
                };
                *turn += 1.0;
                let size = self.interests[l.interest].weight.max(1e-3);
                (*turn / size.sqrt(), l)
            })
            .collect();
        // Stable, so equal turns stay strongest first.
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        order.into_iter().map(|(_, l)| l).collect()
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
    /// Subjects beyond the counted ones are known only if something else, such
    /// as an opened page, looked them up. That must not change the picks.
    #[test]
    fn standing_themes_ignore_subjects_that_are_not_counted_for_the_library() {
        let mut taste = super::TasteProfile {
            liked_titles: 400,
            ..Default::default()
        };
        let mut weights = std::collections::HashMap::new();
        for i in 0..super::MAX_COUNTED {
            let key = format!("kw:{i:03}");
            let titles = if i < 3 { 30 } else { 5 };
            taste.theme_titles.insert(key.clone(), titles);
            taste.theme_fame.insert(key.clone(), 40.0);
            weights.insert(key, 1.0);
        }
        for i in 0..400 {
            let key = format!("kw:rare{i}");
            taste.theme_titles.insert(key.clone(), 3);
            weights.insert(key, 1.0);
        }
        taste.theme_weights = weights.into();
        let before: Vec<(String, f32)> = own(&taste);
        assert_eq!(before.len(), 3, "{before:?}");
        for i in 0..400 {
            taste.theme_fame.insert(format!("kw:rare{i}"), 1.0);
        }
        assert_eq!(own(&taste), before);
    }

    fn own(taste: &super::TasteProfile) -> Vec<(String, f32)> {
        let standing = taste.standing_themes().into_iter();
        standing.map(|(k, w)| (k.clone(), w)).collect()
    }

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
    fn every_interest_gets_a_turn_to_search_for_more() {
        // Thirty favourite crime films, watched more recently than three
        // favourite musicals.
        let history: Vec<_> = (0..33)
            .map(|i| {
                let (id, genre) = if i < 30 {
                    (format!("crime{i}"), "Crime")
                } else {
                    (format!("musical{i}"), "Music")
                };
                (
                    entry(&id, ContentKind::Movie, sig(true, true, 1 + i)),
                    prof(&id, &[genre]),
                )
            })
            .collect();
        let taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        let first = |n: usize| -> Vec<&str> {
            taste.search_order()[..n]
                .iter()
                .map(|l| l.profile.imdb_id.as_str())
                .collect()
        };
        let musicals = first(10)
            .iter()
            .filter(|id| id.starts_with("musical"))
            .count();
        assert!((2..=3).contains(&musicals), "{:?}", first(10));
        assert_eq!(first(1), ["crime0"], "the strongest still goes first");
        assert_eq!(taste.search_order().len(), taste.liked.len());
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

    /// 200 horror films by day, each with two of forty everyday keywords; one
    /// subject in 24 of them; and `strays` unrelated one-off westerns.
    fn large_library(strays: usize) -> Vec<(HistoryEntry, TitleProfile)> {
        (0..200 + strays)
            .map(|i| {
                let id = format!("tt{i:07}");
                let stray = i >= 200;
                let mut themes = vec![format!("kw:{}", i % 40), format!("kw:{}", (i * 7 + 3) % 40)];
                if !stray && i % 8 == 0 {
                    themes.push("vampire".into());
                }
                themes.sort();
                themes.dedup();
                let genres: &[&str] = if stray {
                    &["Western"]
                } else {
                    &["Horror", "Thriller"]
                };
                (
                    entry(
                        &id,
                        ContentKind::Movie,
                        sig(false, true, i64::try_from(i).unwrap() + 20),
                    ),
                    TitleProfile {
                        imdb_id: id.clone(),
                        title: id,
                        genres: genres.iter().map(|g| (*g).to_owned()).collect(),
                        themes,
                        ..Default::default()
                    },
                )
            })
            .collect()
    }

    #[test]
    fn everyday_keywords_in_a_large_library_are_not_favourite_themes() {
        let t = TasteProfile::learn(&large_library(0), ContentKind::Movie, NOW);
        let vampire = t.themes["vampire"];
        let everyday = (0..40)
            .filter_map(|i| t.themes.get(&format!("kw:{i}")))
            .copied()
            .fold(0.0, f32::max);
        assert!(vampire > 0.1, "a returning subject counts: {vampire}");
        assert!(
            everyday < vampire * 0.25,
            "keywords every title shares must not: {everyday} vs {vampire}"
        );
    }

    #[test]
    fn a_stray_title_in_a_large_library_is_a_weaker_match_than_a_typical_one() {
        let history = large_library(3);
        let t = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        let ratio = |id: &str| {
            let raw = history.iter().find(|(e, _)| e.imdb_id == id).unwrap();
            let raw = target_weight_with(&raw.0, ContentKind::Movie, NOW, 0.0, 1.0);
            t.extra_anchors
                .iter()
                .find(|l| l.profile.imdb_id == id)
                .map_or(0.0, |l| l.weight / raw)
        };
        assert!(t.extra_anchors.len() <= MAX_EXTRA_ANCHORS);
        // The strongest titles outside the main twenty stay as they are.
        assert!(ratio("tt0000040") > 0.95, "{}", ratio("tt0000040"));
        for id in ["tt0000200", "tt0000201", "tt0000202"] {
            assert!(ratio(id) < 0.3, "{id} {}", ratio(id));
        }
    }

    #[test]
    fn with_genres_off_the_genres_of_a_large_library_change_no_weight() {
        let mut plain = large_library(0);
        plain.truncate(100);
        // The same titles, but a few have another genre.
        let mut with_strays = plain.clone();
        for (_, p) in &mut with_strays[60..65] {
            p.genres = vec!["Western".into()];
        }
        let weights = |history: &[(HistoryEntry, TitleProfile)], genres: f32| {
            let signals = SignalWeights {
                genres,
                ..SignalWeights::default()
            };
            TasteProfile::learn_weighted(
                history,
                ContentKind::Movie,
                HistoryWeighting::Personal {
                    now: NOW,
                    cross_kind: 1.0,
                },
                signals,
                &HashSet::new(),
            )
            .extra_anchors
            .into_iter()
            .map(|l| (l.profile.imdb_id, l.weight))
            .collect::<Vec<_>>()
        };
        assert_eq!(weights(&with_strays, 0.0), weights(&plain, 0.0));
        assert_ne!(weights(&with_strays, 1.0), weights(&plain, 1.0));
    }

    #[test]
    fn learning_the_same_history_twice_gives_identical_genre_weights() {
        let genres = [
            "Drama", "Comedy", "Action", "Thriller", "Romance", "Crime", "Horror", "Mystery",
            "Sci-Fi", "Fantasy", "Family", "History", "War", "Sport", "Western",
        ];
        let history: Vec<_> = (0..90)
            .map(|i| {
                let id = format!("t{i}");
                let p = prof(
                    &id,
                    &[genres[i % 15], genres[(i * 7 + 3) % 15], genres[i * i % 15]],
                );
                let days = 3 + 11 * i64::try_from(i).unwrap();
                (
                    entry(&id, ContentKind::Movie, sig(i % 9 == 0, true, days)),
                    p,
                )
            })
            .collect();
        let first = TasteProfile::learn(&history, ContentKind::Movie, NOW).genres;
        for _ in 0..50 {
            let again = TasteProfile::learn(&history, ContentKind::Movie, NOW).genres;
            assert_eq!(first, again);
        }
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

    #[test]
    fn brief_sample_never_erases_completion_or_refreshes_old_favorite_date() {
        let old = NOW - 400 * D;
        let old_fav = Signals {
            favorite: true,
            favorite_at: Some(old),
            last_activity: old,
            ..Signals::default()
        };
        let old_fav_with_sample = Signals {
            favorite: true,
            favorite_at: Some(old),
            progress: Some(0.01),
            progress_at: Some(NOW),
            last_activity: old,
            ..Signals::default()
        };
        let a = engagement(&old_fav, NOW);
        let b = engagement(&old_fav_with_sample, NOW);
        assert!(
            (a - b).abs() < 1e-6,
            "sample refreshed favorite: {a} vs {b}"
        );
        assert_eq!(old_fav_with_sample.positive_activity_at(), old);

        let old_watched_with_sample = Signals {
            watched: true,
            watched_at: Some(old),
            progress: Some(0.01),
            progress_at: Some(NOW),
            last_activity: old,
            ..Signals::default()
        };
        assert!(
            (engagement(&old_watched_with_sample, NOW) - engagement(&sig(false, true, 400), NOW))
                .abs()
                < 1e-5
        );
        assert!(old_watched_with_sample.is_watched_signal());
        assert_eq!(
            old_watched_with_sample.like_origin(),
            Some(LikeOrigin::Watched)
        );

        // Recent sample on an old favorite must not inject it into recent_genres.
        let history = vec![(
            entry("old_fav", ContentKind::Movie, old_fav_with_sample),
            prof("old_fav", &["Horror"]),
        )];
        let taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        assert_eq!(taste.recent_share, 0.0);
        assert!(taste.recent_genres.is_empty());
    }

    #[test]
    fn future_timestamps_and_clock_rollback_stay_finite_and_valid() {
        let future = Signals {
            watched: true,
            watched_at: Some(NOW + 30 * D),
            last_activity: NOW + 30 * D,
            ..Signals::default()
        };
        let w = engagement(&future, NOW);
        assert!(w.is_finite() && w > 0.0);
        assert!((w - engagement(&sig(false, true, 0), NOW)).abs() < 1e-5);

        // A brief sample from the "future" (clock moved backward) must not count as abandoned.
        let future_sample = Signals {
            progress: Some(0.03),
            progress_at: Some(NOW + 20 * D),
            last_activity: NOW + 20 * D,
            ..Signals::default()
        };
        assert_eq!(engagement(&future_sample, NOW), 0.0);
    }

    #[test]
    fn progress_boundaries_match_policy() {
        let at = |f: f32, days: i64| Signals {
            progress: Some(f),
            progress_at: Some(NOW - days * D),
            last_activity: NOW - days * D,
            ..Signals::default()
        };
        assert_eq!(engagement(&at(0.0, 1), NOW), 0.0);
        assert!(!at(0.0, 1).is_seen());
        assert_eq!(engagement(&at(0.09, 1), NOW), 0.0);
        assert!(engagement(&at(0.09, 20), NOW) < 0.0);
        // 10-19% influences taste positively but cannot support "Because you watched".
        assert!(engagement(&at(0.10, 1), NOW) > 0.0);
        assert!(!at(0.10, 1).is_watched_signal());
        assert_eq!(at(0.19, 1).like_origin(), None);
        assert!(engagement(&at(0.19, 1), NOW) > 0.0);
        // 20%+ supports "Because you watched".
        assert!(at(0.20, 1).is_watched_signal());
        assert_eq!(at(0.20, 1).like_origin(), Some(LikeOrigin::Watched));
        assert!(engagement(&at(0.89, 1), NOW) < engagement(&at(0.90, 1), NOW));
        assert!(
            (engagement(&at(0.90, 1), NOW) - engagement(&sig(false, true, 1), NOW)).abs() < 1e-5
        );
    }

    #[test]
    fn replays_add_small_capped_diminishing_boost_separate_from_favorites() {
        let once = Signals {
            watched: true,
            last_activity: NOW - D,
            replays: 0,
            ..Signals::default()
        };
        let twice = Signals {
            replays: 1,
            ..once.clone()
        };
        let five = Signals {
            replays: 4,
            ..once.clone()
        };
        let fifty = Signals {
            replays: 49,
            ..once.clone()
        };
        let fav = sig(true, true, 1);

        let w1 = engagement(&once, NOW);
        let w2 = engagement(&twice, NOW);
        let w5 = engagement(&five, NOW);
        let w50 = engagement(&fifty, NOW);
        let wf = engagement(&fav, NOW);

        assert!(w2 > w1);
        assert!(w5 > w2);
        // Diminishing & capped well below a favorite boost.
        assert!(w5 - w2 < (w2 - w1) * 3.0);
        assert!(w50 < wf);
        // Unwatched title gets no replay boost.
        let unwatched = Signals {
            replays: 5,
            last_activity: NOW - D,
            ..Signals::default()
        };
        assert_eq!(engagement(&unwatched, NOW), 0.0);
    }

    #[test]
    fn recency_and_cross_kind_settings_shape_learning_without_unseeing() {
        let history = vec![
            (
                entry("old_movie", ContentKind::Movie, sig(false, true, 365)),
                prof("old_movie", &["Western"]),
            ),
            (
                entry("new_movie", ContentKind::Movie, sig(false, true, 1)),
                prof("new_movie", &["Horror"]),
            ),
            (
                entry("show", ContentKind::Show, sig(true, true, 1)),
                prof("show", &["War"]),
            ),
        ];
        let long_term = TasteProfile::learn_with(&history, ContentKind::Movie, NOW, -1.0, 1.0);
        let recent = TasteProfile::learn_with(&history, ContentKind::Movie, NOW, 1.0, 1.0);
        assert_eq!(long_term.recent_share, 0.0);
        assert!(recent.recent_share > 0.0);
        assert!(long_term.genres["western"] > recent.genres["western"]);

        // Check what each step does to the relative influence of a watch.
        // A different order alone would not establish the direction.
        let steps = [0.0, 0.5, 1.0, 1.5, 2.0];
        for target in [ContentKind::Movie, ContentKind::Show] {
            let mut entries = history.clone();
            entries[0].0.kind = target;
            entries[1].0.kind = target;
            entries[2].0.kind = if target == ContentKind::Movie {
                ContentKind::Show
            } else {
                ContentKind::Movie
            };
            let ratios = |recency, cross_kind| {
                let t = TasteProfile::learn_with(&entries, target, NOW, recency, cross_kind);
                let weight = |id: &str| {
                    t.liked
                        .iter()
                        .find(|l| l.profile.imdb_id == id)
                        .map_or(0.0, |l| l.weight)
                };
                let current = weight("new_movie");
                (current / weight("old_movie"), weight("show") / current)
            };
            let recent = steps.map(|v| ratios(v - 1.0, 1.0).0);
            let other = steps.map(|v| ratios(0.0, v).1);
            assert!(recent.windows(2).all(|p| p[0] < p[1]), "{recent:?}");
            assert!(other.windows(2).all(|p| p[0] < p[1]), "{other:?}");
        }

        // Cross-kind Off drops other-kind taste influence while keeping it seen.
        let no_cross = TasteProfile::learn_with(&history, ContentKind::Movie, NOW, 0.0, 0.0);
        assert!(!no_cross.genres.contains_key("war"));
        assert!(no_cross.seen.contains("show"));
    }

    #[test]
    fn r6_recurring_themes_survive_large_library_and_secondary_interest_gets_maker_slot() {
        let mut history = Vec::new();
        for i in 0..55 {
            let id = format!("fill{i}");
            let mut p = prof(&id, &["Drama", "Comedy"]);
            p.directors = vec![format!("Filler Dir {i}")];
            history.push((entry(&id, ContentKind::Movie, sig(false, true, 10 + i)), p));
        }
        for (i, id) in ["war1", "war2"].iter().enumerate() {
            let mut p = prof(id, &["War", "History"]);
            p.directors = vec!["Soren Holm".into()];
            p.themes = vec!["survival".into()];
            history.push((
                entry(
                    id,
                    ContentKind::Movie,
                    sig(false, true, 220 + i as i64 * 30),
                ),
                p,
            ));
        }
        let taste = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        assert!(
            taste.themes.get("survival").copied().unwrap_or(0.0) > 0.05,
            "recurring 2-title theme must survive a 57-title library: {:?}",
            taste.themes
        );

        // Secondary interest cluster gets a maker slot within the same n=2 budget.
        let mut burst = Vec::new();
        for (id, dir, days) in [
            ("b1", "Max Rourke", 2),
            ("b2", "Max Rourke", 4),
            ("b3", "Dana Vey", 6),
            ("b4", "Dana Vey", 8),
        ] {
            let mut p = prof(id, &["Action", "Adventure"]);
            p.directors = vec![dir.into()];
            burst.push((entry(id, ContentKind::Movie, sig(false, true, days)), p));
        }
        for (id, dir, days) in [("k1", "Park Ji-ho", 140), ("k2", "Park Ji-ho", 180)] {
            let mut p = prof(id, &["Crime", "Mystery"]);
            p.directors = vec![dir.into()];
            burst.push((entry(id, ContentKind::Movie, sig(false, true, days)), p));
        }
        let burst_taste = TasteProfile::learn(&burst, ContentKind::Movie, NOW);
        let makers = burst_taste.discovery_makers(2, 0.8);
        assert_eq!(makers.len(), 2);
        assert!(
            makers.contains(&"park ji-ho".to_owned()),
            "secondary interest maker should receive a retrieval slot: {makers:?}"
        );
    }
}
