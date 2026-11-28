//! The user's taste profile, learned only from their own activity in the app.
//!
//! Every title the user touched becomes an *engagement weight* (how much they
//! liked it, decayed by how long ago), and that weight is spread over the
//! title's features: genres, genre pairs, directors/creators, cast, writers,
//! countries, release era, IMDb rating and format (animation, documentary).
//!
//! | Signal | Weight |
//! |---|---|
//! | Favorite | +3.0 |
//! | Marked watched / finished (≥ 90 %) | +2.0 |
//! | Show episodes watched (binge = strong) | +1.0 + 0.6·ln(1+n), max 3.5 |
//! | In progress at fraction f | +0.8 + 1.2·f |
//! | Abandoned (< 15 %, untouched 14+ days, nothing else) | −0.8 |
//! | Details page opened n times | +0.3·n, max 0.9 |
//!
//! Recency: × (0.35 + 0.65 · 0.5^(age_days / 120)), so old favourites still
//! count but this month's binge counts most. Titles of the other kind (movies
//! when recommending series and vice versa) count × 0.6.

use phoenix_catalog::TitleProfile;
use phoenix_core::ContentKind;
use std::collections::{HashMap, HashSet};

const DAY: f32 = 86_400.0;
/// Age assumed for activity without a timestamp.
const UNKNOWN_AGE_DAYS: f32 = 90.0;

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
    /// Times the details page was opened.
    pub views: u32,
    /// Unix seconds of the latest activity on the title; `0` = unknown (e.g.
    /// episodes marked watched carry no date), treated as ~90 days old.
    pub last_activity: i64,
}

/// One title from the user's history.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    /// IMDb id.
    pub imdb_id: String,
    /// Movie or show.
    pub kind: ContentKind,
    /// Display title (used for "Because you watched …").
    pub title: String,
    /// What the user did with it.
    pub signals: Signals,
}

/// How much the user liked a title, recency-weighted (negative = disliked).
pub fn engagement(s: &Signals, now_unix: i64) -> f32 {
    // Unknown date: neutral age, neither "this week" nor "decades ago".
    #[allow(clippy::cast_precision_loss)] // timestamps / counts: precision irrelevant
    let age_days = if s.last_activity <= 0 {
        UNKNOWN_AGE_DAYS
    } else {
        ((now_unix - s.last_activity).max(0) as f32) / DAY
    };
    let mut w = 0.0;
    if s.favorite {
        w += 3.0;
    }
    if s.watched {
        w += 2.0;
    }
    if s.episodes_watched > 0 {
        #[allow(clippy::cast_precision_loss)]
        let eps = s.episodes_watched as f32;
        w += (1.0 + 0.6 * eps.ln_1p()).min(3.5);
    }
    if let Some(f) = s.progress {
        let f = f.clamp(0.0, 1.0);
        let nothing_else = !s.favorite && !s.watched && s.episodes_watched == 0;
        if f >= 0.9 {
            if !s.watched {
                w += 2.0;
            }
        } else if f < 0.15 && age_days > 14.0 && nothing_else {
            w -= 0.8;
        } else {
            w += 0.8 + 1.2 * f;
        }
    }
    #[allow(clippy::cast_precision_loss)]
    {
        w += (0.3 * s.views as f32).min(0.9);
    }
    w * (0.35 + 0.65 * 0.5_f32.powf(age_days / 120.0))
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

/// A title the user liked, kept for item-to-item ("Because you watched") matching.
#[derive(Debug, Clone, PartialEq)]
pub struct LikedTitle {
    /// The liked title's metadata.
    pub profile: TitleProfile,
    /// Display title.
    pub title: String,
    /// Kind-adjusted engagement weight (> 0).
    pub weight: f32,
}

/// What the user likes, for one target kind (movies or shows).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TasteProfile {
    /// Genre preference, lift-adjusted for how common the genre is; max ≈ 1, may be negative.
    pub genres: HashMap<String, f32>,
    /// Genre-pair preference ("sci-fi|thriller"), max ≈ 1.
    pub genre_pairs: HashMap<String, f32>,
    /// Director / creator affinity (summed engagement).
    pub makers: HashMap<String, f32>,
    /// Actor affinity.
    pub cast: HashMap<String, f32>,
    /// Writer affinity.
    pub writers: HashMap<String, f32>,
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
    /// Liked titles, strongest first (at most 20).
    pub liked: Vec<LikedTitle>,
    /// Every title in the history (never recommended back).
    pub seen: HashSet<String>,
    /// Display names for people keys (`"christopher nolan"` → `"Christopher Nolan"`).
    pub display_names: HashMap<String, String>,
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
            year_std: 15.0,
            ..Self::default()
        };
        let mut genre_mass: HashMap<String, f32> = HashMap::new();
        let mut pair_mass: HashMap<String, f32> = HashMap::new();
        let mut country_mass: HashMap<String, f32> = HashMap::new();
        let mut positive_total = 0.0_f32;
        let mut anim = 0.0_f32;
        let mut docs = 0.0_f32;
        let (mut year_w, mut year_sum, mut year_sq) = (0.0_f32, 0.0_f32, 0.0_f32);
        let (mut rating_w, mut rating_sum) = (0.0_f32, 0.0_f32);

        for (entry, profile) in history {
            t.seen.insert(entry.imdb_id.clone());
            let kind_factor = if entry.kind == target { 1.0 } else { 0.6 };
            let w = engagement(&entry.signals, now_unix) * kind_factor;
            if w.abs() < 1e-3 {
                continue;
            }
            let genres: Vec<String> = profile.genres.iter().map(|g| key(g)).collect();
            if !genres.is_empty() {
                #[allow(clippy::cast_precision_loss)]
                let per = w / genres.len() as f32;
                for g in &genres {
                    *genre_mass.entry(g.clone()).or_default() += per;
                }
                let mut sorted = genres.clone();
                sorted.sort();
                let pairs: Vec<String> = sorted
                    .iter()
                    .enumerate()
                    .flat_map(|(i, a)| sorted[i + 1..].iter().map(move |b| format!("{a}|{b}")))
                    .collect();
                if !pairs.is_empty() {
                    #[allow(clippy::cast_precision_loss)]
                    let per_pair = w / pairs.len() as f32;
                    for p in pairs {
                        *pair_mass.entry(p).or_default() += per_pair;
                    }
                }
            }
            let makers = if profile.directors.is_empty() {
                &profile.writers
            } else {
                &profile.directors
            };
            for (names, map, scale) in [
                (makers, &mut t.makers, 1.0),
                (&profile.cast, &mut t.cast, 0.7),
                (&profile.writers, &mut t.writers, 0.5),
            ] {
                for n in names.iter().take(4) {
                    let k = key(n);
                    if k.is_empty() {
                        continue;
                    }
                    *map.entry(k.clone()).or_default() += w * scale;
                    t.display_names
                        .entry(k)
                        .or_insert_with(|| n.trim().to_owned());
                }
            }

            if w > 0.0 {
                positive_total += w;
                for c in &profile.countries {
                    *country_mass.entry(key(c)).or_default() += w;
                }
                if genres.iter().any(|g| g == "animation") {
                    anim += w;
                }
                if genres.iter().any(|g| g == "documentary") {
                    docs += w;
                }
                if let Some(y) = profile.year {
                    let y = f32::from(y);
                    year_w += w;
                    year_sum += w * y;
                    year_sq += w * y * y;
                }
                if let Some(r) = profile.rating {
                    rating_w += w;
                    rating_sum += w * r;
                }
                let title = if entry.title.trim().is_empty() {
                    profile.title.clone()
                } else {
                    entry.title.clone()
                };
                t.liked.push(LikedTitle {
                    profile: profile.clone(),
                    title,
                    weight: w,
                });
            }
        }

        // Genre preference = share of engagement, lifted by how rare the genre is.
        let mass_total: f32 = genre_mass.values().map(|v| v.max(0.0)).sum();
        if mass_total > 0.0 {
            for (g, m) in genre_mass {
                let lifted = (m / mass_total) / genre_prior(&g).sqrt();
                t.genres.insert(g, lifted);
            }
            normalize_max(&mut t.genres);
        }
        t.genre_pairs = pair_mass;
        normalize_max(&mut t.genre_pairs);

        if positive_total > 0.0 {
            for (c, m) in country_mass {
                t.countries.insert(c, m / positive_total);
            }
            t.animation_share = anim / positive_total;
            t.documentary_share = docs / positive_total;
        }
        if year_w > 0.0 {
            let mean = year_sum / year_w;
            let var = (year_sq / year_w - mean * mean).max(0.0);
            t.year_mean = Some(mean);
            t.year_std = var.sqrt().max(6.0);
        }
        if rating_w > 0.0 {
            t.quality_bar = Some(rating_sum / rating_w);
        }
        t.liked.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        t.liked.truncate(20);
        t
    }

    /// Whether there is anything to personalize from.
    pub fn is_empty(&self) -> bool {
        self.liked.is_empty()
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

    /// Display name for a people key.
    pub fn display(&self, key: &str) -> String {
        self.display_names
            .get(key)
            .cloned()
            .unwrap_or_else(|| key.to_owned())
    }
}

fn normalize_max(map: &mut HashMap<String, f32>) {
    let max = map.values().copied().fold(0.0_f32, f32::max);
    if max > 0.0 {
        for v in map.values_mut() {
            *v /= max;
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
    fn engagement_ranks_favorites_and_binges_above_casual_interest() {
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
        let viewed = engagement(
            &Signals {
                views: 2,
                last_activity: NOW - D,
                ..Signals::default()
            },
            NOW,
        );
        assert!(fav_watched > watched && binge > one_ep && one_ep > viewed && viewed > 0.0);
        assert!(
            binge > watched,
            "a 40-episode binge says more than one watched movie"
        );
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
        // Regression: watched-episode keys have no date; with last_activity = 0
        // a 20-episode Breaking Bad binge counted as if watched in 1970 and the
        // series rail was driven entirely by one favourite movie.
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
    fn abandoned_starts_are_a_negative_signal() {
        let abandoned = Signals {
            progress: Some(0.05),
            last_activity: NOW - 30 * D,
            ..Signals::default()
        };
        assert!(engagement(&abandoned, NOW) < 0.0);
        let just_started = Signals {
            progress: Some(0.05),
            last_activity: NOW - D,
            ..Signals::default()
        };
        assert!(engagement(&just_started, NOW) > 0.0);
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
    fn people_eras_quality_and_formats_are_learned() {
        let mut a = prof("a", &["Sci-Fi", "Thriller"]);
        a.directors = vec!["Denis Villeneuve".into()];
        a.cast = vec!["Amy Adams".into()];
        a.year = Some(2016);
        a.rating = Some(7.9);
        let mut b = prof("b", &["Sci-Fi", "Drama"]);
        b.directors = vec!["Denis Villeneuve".into()];
        b.year = Some(2021);
        b.rating = Some(8.0);
        let history = vec![
            (entry("a", ContentKind::Movie, sig(true, true, 3)), a),
            (entry("b", ContentKind::Movie, sig(false, true, 3)), b),
        ];
        let t = TasteProfile::learn(&history, ContentKind::Movie, NOW);
        assert_eq!(
            TasteProfile::top_people(&t.makers, 1, 0.5),
            ["denis villeneuve"]
        );
        assert_eq!(t.display("denis villeneuve"), "Denis Villeneuve");
        let mean = t.year_mean.unwrap();
        assert!((2016.0..=2021.0).contains(&mean));
        assert!(t.quality_bar.unwrap() > 7.8);
        assert!(t.animation_share.abs() < f32::EPSILON);
        assert_eq!(t.liked[0].profile.imdb_id, "a");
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
}
