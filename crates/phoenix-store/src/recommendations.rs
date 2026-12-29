//! The user's recommendation preferences: how much each kind of evidence
//! counts, per target kind, and per-title Pin / Ignore choices.
//!
//! Stored as one block of the state file. The block is read leniently: a
//! malformed block loads as defaults (and is kept as it was until the user
//! applies new preferences), and a block written by a newer app version is
//! kept untouched and refuses writes. Neither ever affects the rest of the
//! state file. Every successful apply bumps [`RecommendationPreferences::revision`].

use crate::MediaKind;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

/// Schema version this app reads and writes.
pub const RECOMMENDATION_SCHEMA: u32 = 1;
/// Active pins allowed per target kind.
pub const MAX_PINS_PER_KIND: usize = 8;
/// Pin and Ignore choices kept in total.
pub const MAX_ACTIONS: usize = 2_000;

/// How much one signal counts: 0 Off, 1 Less, 2 Standard, 3 More, 4 Most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Level(u8);

impl Level {
    /// Highest step.
    pub const MAX: u8 = 4;
    /// The signal is left out.
    pub const OFF: Self = Self(0);
    /// Today's behaviour.
    pub const STANDARD: Self = Self(2);

    /// A level, or `None` outside 0–4.
    pub fn new(step: u8) -> Option<Self> {
        (step <= Self::MAX).then_some(Self(step))
    }

    /// The step (0–4).
    pub fn step(self) -> u8 {
        self.0
    }

    /// Multiplier on the signal's standard weight: 0, 0.5, 1, 1.5, 2.
    pub fn factor(self) -> f32 {
        f32::from(self.0) * 0.5
    }
}

impl Default for Level {
    fn default() -> Self {
        Self::STANDARD
    }
}

impl TryFrom<u8> for Level {
    type Error = String;
    fn try_from(v: u8) -> Result<Self, Self::Error> {
        Self::new(v).ok_or_else(|| format!("level {v} out of range"))
    }
}

impl From<Level> for u8 {
    fn from(l: Level) -> Self {
        l.0
    }
}

/// A two-sided preference around today's behaviour, −2 … +2 (0 = standard).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(try_from = "i8", into = "i8")]
pub struct Shift(i8);

impl Shift {
    /// Largest step either way.
    pub const MAX: i8 = 2;

    /// A shift, or `None` outside −2…+2.
    pub fn new(step: i8) -> Option<Self> {
        (-Self::MAX..=Self::MAX)
            .contains(&step)
            .then_some(Self(step))
    }

    /// The step (−2…+2).
    pub fn step(self) -> i8 {
        self.0
    }
}

impl TryFrom<i8> for Shift {
    type Error = String;
    fn try_from(v: i8) -> Result<Self, Self::Error> {
        Self::new(v).ok_or_else(|| format!("shift {v} out of range"))
    }
}

impl From<Shift> for i8 {
    fn from(s: Shift) -> Self {
        s.0
    }
}

/// How much each kind of evidence counts for one target kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Weights {
    /// Subjects (heists, vampires, space…).
    pub themes: Level,
    /// Genres.
    pub genres: Level,
    /// Directors and creators.
    pub makers: Level,
    /// Actors.
    pub cast: Level,
    /// Release era.
    pub era: Level,
    /// Rating.
    pub rating: Level,
    /// Lesser-known (−) ↔ popular (+).
    pub familiarity: Shift,
    /// Long-term taste (−) ↔ recent watching (+).
    pub recency: Shift,
}

impl Weights {
    /// Whether at least one signal that can make a title personally
    /// relevant is on (era, rating, familiarity and recency only order).
    pub fn has_content_signal(&self) -> bool {
        [self.themes, self.genres, self.makers, self.cast]
            .iter()
            .any(|l| *l != Level::OFF)
    }
}

/// How much the other kind's history shapes each target.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CrossKind {
    /// Series history → movie picks.
    pub into_movies: Level,
    /// Movie history → series picks.
    pub into_shows: Level,
}

/// A per-title choice for recommendations (Normal = no entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HistoryAction {
    /// Give this title bounded priority as taste evidence.
    Pin,
    /// Leave this title out of taste (it stays watched and excluded).
    Ignore,
}

fn default_hide_anime() -> bool {
    true
}

/// The saved recommendation preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecommendationPreferences {
    /// Bumped by every successful apply (0 = never applied).
    pub revision: u64,
    /// Weights both kinds follow unless overridden.
    pub shared: Weights,
    /// Movie-only weights (`None` = follow shared).
    pub movies: Option<Weights>,
    /// Series-only weights (`None` = follow shared).
    pub shows: Option<Weights>,
    /// Other-kind influence, per target.
    pub cross_kind: CrossKind,
    /// Pin / Ignore by IMDb id.
    pub actions: BTreeMap<String, HistoryAction>,
    /// Hide likely anime series from series browsing and recommendations.
    #[serde(default = "default_hide_anime")]
    pub hide_anime: bool,
}

impl Default for RecommendationPreferences {
    fn default() -> Self {
        Self {
            revision: 0,
            shared: Weights::default(),
            movies: None,
            shows: None,
            cross_kind: CrossKind::default(),
            actions: BTreeMap::new(),
            hide_anime: default_hide_anime(),
        }
    }
}

impl RecommendationPreferences {
    /// The weights that apply to `kind`.
    pub fn weights_for(&self, kind: MediaKind) -> &Weights {
        match kind {
            MediaKind::Movie => self.movies.as_ref(),
            MediaKind::Show => self.shows.as_ref(),
        }
        .unwrap_or(&self.shared)
    }

    /// Checks a draft. `kind_of` tells the kind of a library title (`None`
    /// when the library doesn't know it; such pins count only towards the total).
    pub fn validate(
        &self,
        kind_of: impl Fn(&str) -> Option<MediaKind>,
    ) -> Result<(), PreferenceError> {
        for kind in [MediaKind::Movie, MediaKind::Show] {
            if !self.weights_for(kind).has_content_signal() {
                return Err(PreferenceError::NoContentSignal(kind));
            }
        }
        if self.actions.len() > MAX_ACTIONS {
            return Err(PreferenceError::TooManyActions);
        }
        let (mut movies, mut shows, mut pins) = (0usize, 0usize, 0usize);
        for (id, action) in &self.actions {
            if !is_imdb_id(id) {
                return Err(PreferenceError::BadId(id.clone()));
            }
            if *action == HistoryAction::Pin {
                pins += 1;
                match kind_of(id) {
                    Some(MediaKind::Movie) => movies += 1,
                    Some(MediaKind::Show) => shows += 1,
                    None => {}
                }
            }
        }
        if movies > MAX_PINS_PER_KIND {
            return Err(PreferenceError::TooManyPins(MediaKind::Movie));
        }
        if shows > MAX_PINS_PER_KIND || pins > 2 * MAX_PINS_PER_KIND {
            return Err(PreferenceError::TooManyPins(if shows > MAX_PINS_PER_KIND {
                MediaKind::Show
            } else {
                MediaKind::Movie
            }));
        }
        Ok(())
    }
}

fn is_imdb_id(id: &str) -> bool {
    id.len() >= 3
        && id.len() <= 12
        && id.starts_with("tt")
        && id[2..].bytes().all(|b| b.is_ascii_digit())
}

/// Why a draft was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PreferenceError {
    /// Themes, genres, makers and cast are all Off for this kind.
    #[error("no content signal left on for {0:?}")]
    NoContentSignal(MediaKind),
    /// More pins than allowed for this kind.
    #[error("too many pins for {0:?}")]
    TooManyPins(MediaKind),
    /// More Pin / Ignore choices than allowed.
    #[error("too many recommendation choices")]
    TooManyActions,
    /// Not an IMDb id.
    #[error("not a title id: {0}")]
    BadId(String),
    /// Saved by a newer app version; this one must not overwrite it.
    #[error("recommendation settings from a newer version")]
    NewerSchema,
    /// Someone applied other preferences first.
    #[error("recommendation settings changed (revision {current})")]
    Conflict {
        /// The revision now saved.
        current: u64,
    },
}

/// The stored block, as found in the state file.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Block {
    /// A block this version understands (or none: defaults).
    Known(RecommendationPreferences),
    /// A block from a newer schema: kept as it is, read-only.
    Newer(serde_json::Value),
    /// A block that doesn't parse: defaults apply, kept until replaced.
    Unreadable(serde_json::Value),
}

impl Default for Block {
    fn default() -> Self {
        Self::Known(RecommendationPreferences::default())
    }
}

impl Block {
    /// The preferences ranking should use.
    pub(crate) fn effective(&self) -> RecommendationPreferences {
        match self {
            Self::Known(p) => p.clone(),
            Self::Newer(_) | Self::Unreadable(_) => RecommendationPreferences::default(),
        }
    }

    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Serialize)]
struct V1Out<'a> {
    schema: u32,
    #[serde(flatten)]
    prefs: &'a RecommendationPreferences,
}

impl Serialize for Block {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Known(prefs) => V1Out {
                schema: RECOMMENDATION_SCHEMA,
                prefs,
            }
            .serialize(s),
            Self::Newer(v) | Self::Unreadable(v) => v.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for Block {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // Never fail: a bad block must not make the whole state unreadable.
        let value = serde_json::Value::deserialize(d)?;
        let schema = value
            .get("schema")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(u64::from(RECOMMENDATION_SCHEMA));
        if schema > u64::from(RECOMMENDATION_SCHEMA) {
            return Ok(Self::Newer(value));
        }
        let mut body = value.clone();
        if let Some(map) = body.as_object_mut() {
            map.remove("schema");
        }
        Ok(
            match serde_json::from_value::<RecommendationPreferences>(body) {
                Ok(p) if value.is_object() => Self::Known(p),
                _ => Self::Unreadable(value),
            },
        )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Block {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn steps_outside_their_range_are_refused() {
        assert!(Level::new(4).is_some() && Level::new(5).is_none());
        assert!(Shift::new(-2).is_some() && Shift::new(3).is_none());
        assert_eq!(Level::default().factor(), 1.0);
        assert_eq!(Level::OFF.factor(), 0.0);
    }

    #[test]
    fn a_v1_block_round_trips_with_its_schema() {
        let mut p = RecommendationPreferences {
            revision: 3,
            ..Default::default()
        };
        p.shows = Some(Weights {
            cast: Level::OFF,
            recency: Shift::new(2).unwrap(),
            ..Weights::default()
        });
        p.actions.insert("tt0000001".into(), HistoryAction::Pin);
        let json = serde_json::to_string(&Block::Known(p.clone())).unwrap();
        assert!(json.contains("\"schema\":1"), "{json}");
        assert!(json.contains("\"tt0000001\":\"pin\""), "{json}");
        assert_eq!(parse(&json), Block::Known(p));
    }

    #[test]
    fn unknown_fields_are_ignored_and_missing_ones_default() {
        let b = parse(r#"{"schema":1,"revision":2,"shared":{"genres":4,"future":9},"extra":true}"#);
        let Block::Known(p) = b else { panic!("{b:?}") };
        assert_eq!(p.revision, 2);
        assert_eq!(p.shared.genres.step(), 4);
        assert_eq!(p.shared.cast, Level::STANDARD);
        assert!(
            p.hide_anime,
            "upgraded libraries default hide_anime to true"
        );
    }

    #[test]
    fn hide_anime_defaults_true_and_preserves_explicit_false() {
        assert!(RecommendationPreferences::default().hide_anime);
        assert!(Block::default().is_default());

        let off = RecommendationPreferences {
            hide_anime: false,
            ..Default::default()
        };
        let block = Block::Known(off.clone());
        assert!(!block.is_default(), "explicit false must persist to disk");
        let json = serde_json::to_string(&block).unwrap();
        assert!(json.contains("\"hide_anime\":false"), "{json}");
        assert_eq!(parse(&json), block);
        assert!(!parse(&json).effective().hide_anime);

        // Missing field in an upgraded v1 block defaults to true.
        let upgraded = parse(r#"{"schema":1,"revision":5,"shared":{"themes":3}}"#);
        assert!(upgraded.effective().hide_anime);
    }

    #[test]
    fn out_of_range_or_malformed_blocks_load_as_defaults_and_are_kept() {
        for json in [
            r#"{"schema":1,"shared":{"genres":9}}"#,
            r#"{"schema":1,"actions":{"tt1":"star"}}"#,
            r#""not an object""#,
            r#"[1,2]"#,
        ] {
            let b = parse(json);
            assert!(matches!(b, Block::Unreadable(_)), "{json}: {b:?}");
            assert_eq!(b.effective(), RecommendationPreferences::default());
            let again: serde_json::Value =
                serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
            assert_eq!(
                again,
                serde_json::from_str::<serde_json::Value>(json).unwrap()
            );
        }
    }

    #[test]
    fn a_newer_schema_is_kept_untouched() {
        let json = r#"{"schema":2,"revision":7,"brand_new":{"x":1}}"#;
        let b = parse(json);
        assert!(matches!(b, Block::Newer(_)));
        assert_eq!(b.effective(), RecommendationPreferences::default());
        let out: serde_json::Value = serde_json::to_value(&b).unwrap();
        assert_eq!(
            out,
            serde_json::from_str::<serde_json::Value>(json).unwrap()
        );
    }

    fn movie_kind(id: &str) -> Option<MediaKind> {
        id.starts_with("tt1").then_some(MediaKind::Movie)
    }

    #[test]
    fn validation_rules() {
        let ok = RecommendationPreferences::default();
        assert_eq!(ok.validate(movie_kind), Ok(()));

        let mut all_off = ok.clone();
        all_off.shows = Some(Weights {
            themes: Level::OFF,
            genres: Level::OFF,
            makers: Level::OFF,
            cast: Level::OFF,
            ..Weights::default()
        });
        assert_eq!(
            all_off.validate(movie_kind),
            Err(PreferenceError::NoContentSignal(MediaKind::Show))
        );
        // Era and rating alone are not enough; one content signal is.
        all_off.shows.as_mut().unwrap().cast = Level::new(1).unwrap();
        assert_eq!(all_off.validate(movie_kind), Ok(()));

        let mut pins = ok.clone();
        for i in 0..=MAX_PINS_PER_KIND {
            pins.actions
                .insert(format!("tt1{i:06}"), HistoryAction::Pin);
        }
        assert_eq!(
            pins.validate(movie_kind),
            Err(PreferenceError::TooManyPins(MediaKind::Movie))
        );
        pins.actions
            .insert("tt1000000".into(), HistoryAction::Ignore);
        assert_eq!(pins.validate(movie_kind), Ok(()), "ignores don't count");

        let mut bad = ok.clone();
        bad.actions
            .insert("nm0000001".into(), HistoryAction::Ignore);
        assert!(matches!(
            bad.validate(movie_kind),
            Err(PreferenceError::BadId(_))
        ));

        let mut many = ok;
        for i in 0..=MAX_ACTIONS {
            many.actions
                .insert(format!("tt9{i:06}"), HistoryAction::Ignore);
        }
        assert_eq!(
            many.validate(movie_kind),
            Err(PreferenceError::TooManyActions)
        );
    }

    #[test]
    fn a_target_override_survives_shared_changes() {
        let mut p = RecommendationPreferences {
            shows: Some(Weights {
                cast: Level::OFF,
                ..Weights::default()
            }),
            ..Default::default()
        };
        p.shared.cast = Level::new(4).unwrap();
        assert_eq!(p.weights_for(MediaKind::Movie).cast.step(), 4);
        assert_eq!(p.weights_for(MediaKind::Show).cast, Level::OFF);
        p.shows = None;
        assert_eq!(p.weights_for(MediaKind::Show).cast.step(), 4, "relinked");
    }
}
