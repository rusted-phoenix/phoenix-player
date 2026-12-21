//! Settings → Recommendations: how much each kind of evidence counts for the
//! personal picks, per kind, and per-title Pin / Ignore choices. Rust
//! validates; the UI only shows what [`recommendation_settings`] reports.

use super::app::state;
use anyhow::Result;
use phoenix_core::ContentKind;
use phoenix_recommend::{RecommendSettings, SignalWeights};
use phoenix_store::{
    AppStore, CrossKind, HistoryAction, Level, PreferenceError, RecommendationPreferences, Shift,
    StoreError, Weights, MAX_PINS_PER_KIND, RECOMMENDATION_SCHEMA,
};

/// Weights of one scope. Levels are 0 Off … 4 Most (2 = standard), shifts
/// −2 … +2 (0 = standard).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecWeights {
    pub themes: u8,
    pub genres: u8,
    pub makers: u8,
    pub cast: u8,
    pub era: u8,
    pub rating: u8,
    /// Lesser-known (−) ↔ popular (+).
    pub familiarity: i8,
    /// Long-term (−) ↔ recent (+).
    pub recency: i8,
}

/// The whole preference set, as saved or as a draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecPreferences {
    /// Revision this was read at (drafts keep the revision they started from).
    pub revision: i64,
    pub shared: RecWeights,
    /// Movie-only weights; `None` follows `shared`.
    pub movies: Option<RecWeights>,
    /// Series-only weights; `None` follows `shared`.
    pub shows: Option<RecWeights>,
    /// How much series history shapes movie picks (level).
    pub into_movies: u8,
    /// How much movie history shapes series picks (level).
    pub into_shows: u8,
    /// Pinned IMDb ids, sorted.
    pub pinned: Vec<String>,
    /// Ignored IMDb ids, sorted.
    pub ignored: Vec<String>,
}

/// What Settings needs to draw the editor.
#[derive(Debug, Clone)]
pub struct RecSettingsInfo {
    pub schema: u32,
    pub saved: RecPreferences,
    pub defaults: RecPreferences,
    pub max_level: u8,
    pub max_shift: i8,
    pub max_pins_per_kind: u32,
    /// False when the saved settings come from a newer app version (read-only).
    pub writable: bool,
}

/// Result of [`apply_recommendation_preferences`].
#[derive(Debug, Clone)]
pub struct RecApplyOutcome {
    /// `saved`, `conflict`, `invalid` or `newer`.
    pub status: String,
    /// For `invalid`: `no_content_signal_movies`, `no_content_signal_shows`,
    /// `too_many_pins_movies`, `too_many_pins_shows`, `too_many_choices`,
    /// `bad_id` or `bad_step`.
    pub code: Option<String>,
    /// What is saved now (the new snapshot, or the current one after a refusal).
    pub current: RecPreferences,
}

fn weights_out(w: &Weights) -> RecWeights {
    RecWeights {
        themes: w.themes.step(),
        genres: w.genres.step(),
        makers: w.makers.step(),
        cast: w.cast.step(),
        era: w.era.step(),
        rating: w.rating.step(),
        familiarity: w.familiarity.step(),
        recency: w.recency.step(),
    }
}

fn weights_in(w: &RecWeights) -> Option<Weights> {
    Some(Weights {
        themes: Level::new(w.themes)?,
        genres: Level::new(w.genres)?,
        makers: Level::new(w.makers)?,
        cast: Level::new(w.cast)?,
        era: Level::new(w.era)?,
        rating: Level::new(w.rating)?,
        familiarity: Shift::new(w.familiarity)?,
        recency: Shift::new(w.recency)?,
    })
}

pub(crate) fn prefs_out(p: &RecommendationPreferences) -> RecPreferences {
    let ids = |want: HistoryAction| {
        p.actions
            .iter()
            .filter(|(_, a)| **a == want)
            .map(|(id, _)| id.clone())
            .collect()
    };
    RecPreferences {
        revision: i64::try_from(p.revision).unwrap_or(i64::MAX),
        shared: weights_out(&p.shared),
        movies: p.movies.as_ref().map(weights_out),
        shows: p.shows.as_ref().map(weights_out),
        into_movies: p.cross_kind.into_movies.step(),
        into_shows: p.cross_kind.into_shows.step(),
        pinned: ids(HistoryAction::Pin),
        ignored: ids(HistoryAction::Ignore),
    }
}

/// A draft in store terms, or `None` when a step is out of range. An id both
/// pinned and ignored is ignored.
fn prefs_in(d: &RecPreferences) -> Option<RecommendationPreferences> {
    let mut actions = std::collections::BTreeMap::new();
    for id in &d.pinned {
        actions.insert(id.trim().to_owned(), HistoryAction::Pin);
    }
    for id in &d.ignored {
        actions.insert(id.trim().to_owned(), HistoryAction::Ignore);
    }
    Some(RecommendationPreferences {
        revision: u64::try_from(d.revision).unwrap_or(0),
        shared: weights_in(&d.shared)?,
        movies: match &d.movies {
            Some(w) => Some(weights_in(w)?),
            None => None,
        },
        shows: match &d.shows {
            Some(w) => Some(weights_in(w)?),
            None => None,
        },
        cross_kind: CrossKind {
            into_movies: Level::new(d.into_movies)?,
            into_shows: Level::new(d.into_shows)?,
        },
        actions,
    })
}

/// The engine settings for picks of `kind` under `prefs`.
pub(crate) fn engine_settings(
    prefs: &RecommendationPreferences,
    kind: ContentKind,
) -> RecommendSettings {
    let w = prefs.weights_for(match kind {
        ContentKind::Movie => phoenix_store::MediaKind::Movie,
        ContentKind::Show => phoenix_store::MediaKind::Show,
    });
    RecommendSettings {
        weights: SignalWeights {
            themes: w.themes.factor(),
            genres: w.genres.factor(),
            makers: w.makers.factor(),
            cast: w.cast.factor(),
            era: w.era.factor(),
            rating: w.rating.factor(),
            familiarity: f32::from(w.familiarity.step()) / f32::from(Shift::MAX),
            recency: f32::from(w.recency.step()) / f32::from(Shift::MAX),
        },
        ignored: prefs
            .actions
            .iter()
            .filter(|(_, a)| **a == HistoryAction::Ignore)
            .map(|(id, _)| id.clone())
            .collect(),
    }
}

/// Saved preferences, defaults and limits for the editor.
#[flutter_rust_bridge::frb(sync)]
pub fn recommendation_settings() -> Result<RecSettingsInfo> {
    let store = &state()?.store;
    let saved = store.recommendation_preferences();
    let writable = store.recommendation_preferences_writable();
    Ok(RecSettingsInfo {
        schema: RECOMMENDATION_SCHEMA,
        saved: prefs_out(&saved),
        defaults: prefs_out(&RecommendationPreferences::default()),
        max_level: Level::MAX,
        max_shift: Shift::MAX,
        max_pins_per_kind: u32::try_from(MAX_PINS_PER_KIND).unwrap_or(u32::MAX),
        writable,
    })
}

fn invalid_code(e: &PreferenceError) -> &'static str {
    use phoenix_store::MediaKind::{Movie, Show};
    match e {
        PreferenceError::NoContentSignal(Movie) => "no_content_signal_movies",
        PreferenceError::NoContentSignal(Show) => "no_content_signal_shows",
        PreferenceError::TooManyPins(Movie) => "too_many_pins_movies",
        PreferenceError::TooManyPins(Show) => "too_many_pins_shows",
        PreferenceError::TooManyActions => "too_many_choices",
        PreferenceError::BadId(_) => "bad_id",
        PreferenceError::NewerSchema | PreferenceError::Conflict { .. } => "bad_step",
    }
}

/// Saves `draft` if nobody saved other preferences since `expected_revision`.
/// Never fails for a refused draft: the outcome says why and what is saved.
pub async fn apply_recommendation_preferences(
    expected_revision: i64,
    draft: RecPreferences,
) -> Result<RecApplyOutcome> {
    let st = state()?;
    let store = st.store.clone();
    st.runtime
        .spawn_blocking(move || apply_blocking(store.as_ref(), expected_revision, &draft))
        .await?
}

fn apply_blocking(
    store: &impl AppStore,
    expected_revision: i64,
    draft: &RecPreferences,
) -> Result<RecApplyOutcome> {
    let outcome =
        |status: &str, code: Option<&str>, current: &RecommendationPreferences| RecApplyOutcome {
            status: status.into(),
            code: code.map(Into::into),
            current: prefs_out(current),
        };
    let Some(prefs) = prefs_in(draft) else {
        return Ok(outcome(
            "invalid",
            Some("bad_step"),
            &store.recommendation_preferences(),
        ));
    };
    let expected = u64::try_from(expected_revision).unwrap_or(u64::MAX);
    match store.apply_recommendation_preferences(expected, prefs) {
        Ok(saved) => Ok(outcome("saved", None, &saved)),
        Err(StoreError::Preferences(PreferenceError::Conflict { .. })) => Ok(outcome(
            "conflict",
            None,
            &store.recommendation_preferences(),
        )),
        Err(StoreError::Preferences(PreferenceError::NewerSchema)) => {
            Ok(outcome("newer", None, &store.recommendation_preferences()))
        }
        Err(StoreError::Preferences(e)) => Ok(outcome(
            "invalid",
            Some(invalid_code(&e)),
            &store.recommendation_preferences(),
        )),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use phoenix_store::JsonFileStore;

    fn temp_store(name: &str) -> (JsonFileStore, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("phoenix-rec-bridge-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (JsonFileStore::open(dir.join("state.json")).unwrap(), dir)
    }

    #[test]
    fn defaults_map_to_the_standard_engine_settings() {
        let prefs = RecommendationPreferences::default();
        for kind in [ContentKind::Movie, ContentKind::Show] {
            assert_eq!(engine_settings(&prefs, kind), RecommendSettings::default());
        }
    }

    #[test]
    fn a_draft_round_trips_and_conflicts_and_invalid_drafts_write_nothing() {
        let (store, dir) = temp_store("apply");
        let mut draft = prefs_out(&store.recommendation_preferences());
        draft.shows = Some(RecWeights {
            cast: 0,
            familiarity: -2,
            ..draft.shared
        });
        draft.ignored = vec!["tt0000002".into()];
        let saved = apply_blocking(&store, 0, &draft).unwrap();
        assert_eq!(saved.status, "saved");
        assert_eq!(saved.current.revision, 1);
        assert_eq!(saved.current.shows.unwrap().familiarity, -2);
        let shows = engine_settings(&store.recommendation_preferences(), ContentKind::Show);
        assert_eq!(shows.weights.cast, 0.0);
        assert_eq!(shows.weights.familiarity, -1.0);
        assert!(shows.ignored.contains("tt0000002"));

        let stale = apply_blocking(&store, 0, &draft).unwrap();
        assert_eq!(stale.status, "conflict");
        assert_eq!(stale.current.revision, 1);

        let mut bad = saved.current.clone();
        bad.shared.genres = 9;
        let r = apply_blocking(&store, 1, &bad).unwrap();
        assert_eq!(
            (r.status.as_str(), r.code.as_deref()),
            ("invalid", Some("bad_step"))
        );

        let mut off = saved.current.clone();
        off.movies = Some(RecWeights {
            themes: 0,
            genres: 0,
            makers: 0,
            cast: 0,
            ..off.shared
        });
        let r = apply_blocking(&store, 1, &off).unwrap();
        assert_eq!(r.code.as_deref(), Some("no_content_signal_movies"));
        assert_eq!(store.recommendation_preferences().revision, 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
