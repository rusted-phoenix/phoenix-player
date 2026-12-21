//! Settings → Recommendations: how much each kind of evidence counts for the
//! personal picks, per kind, and per-title Pin / Ignore choices. Rust
//! validates; the UI only shows what [`recommendation_settings`] reports.

use super::app::state;
use super::types::{MovieItem, ShowItem};
use anyhow::Result;
use phoenix_catalog::Title;
use phoenix_core::ContentKind;
use phoenix_recommend::{PreviewSnapshot, RecommendSettings, SignalWeights};
use phoenix_store::{
    AppStore, CrossKind, HistoryAction, Level, PreferenceError, RecommendationPreferences, Shift,
    StoreError, Weights, MAX_PINS_PER_KIND, RECOMMENDATION_SCHEMA,
};
use std::sync::Arc;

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
    let media_kind = match kind {
        ContentKind::Movie => phoenix_store::MediaKind::Movie,
        ContentKind::Show => phoenix_store::MediaKind::Show,
    };
    let w = prefs.weights_for(media_kind);
    let cross_kind = match media_kind {
        phoenix_store::MediaKind::Movie => prefs.cross_kind.into_movies.factor(),
        phoenix_store::MediaKind::Show => prefs.cross_kind.into_shows.factor(),
    };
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
        cross_kind,
        pinned: prefs
            .actions
            .iter()
            .filter(|(_, a)| **a == HistoryAction::Pin)
            .map(|(id, _)| id.clone())
            .collect(),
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

/// Picks a preview ranks, as Home does.
const PREVIEW_LIMIT: usize = 30;

/// One preview card.
#[derive(Debug, Clone)]
pub struct RecPreviewPick {
    pub movie: Option<MovieItem>,
    pub show: Option<ShowItem>,
    /// Same ids as Home's reasons (`because_you_watched`, `genres`, …).
    pub reason_kind: String,
    pub reason_values: Vec<String>,
}

/// A preview ranking.
#[derive(Debug, Clone)]
pub struct RecPreview {
    /// Handle to pass to [`preview_recommendations`] and [`end_recommendation_preview`].
    pub handle: i64,
    /// Echo of the caller's request number (latest wins).
    pub request: i64,
    /// `ok`, `expired` (begin a new preview), `invalid` (see `code`) or
    /// `no_history` (nothing to learn from).
    pub status: String,
    /// For `invalid`: the same codes as [`RecApplyOutcome::code`].
    pub code: Option<String>,
    /// Picks in Home's order (up to 30; the editor shows the first six).
    pub picks: Vec<RecPreviewPick>,
    /// History titles the draft learns from, and how many had metadata here.
    pub history_selected: u32,
    pub history_profiled: u32,
    /// Full history coverage breakdown for honest partial-cache reporting.
    pub history_considered: u32,
    pub history_eligible: u32,
    pub history_unavailable: u32,
    pub history_pending: u32,
    /// Candidates the frozen pool holds.
    pub candidates: u32,
}

/// One local history item for Settings → Recommendations → History choices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecHistoryItem {
    pub imdb_id: String,
    /// Display title from the local library, or empty when stale / episode-only without title.
    pub title: String,
    /// True for series, false for movies (or unknown stale ids when `known_kind` is false).
    pub is_show: bool,
    /// False when the id is only present as a stale pin/ignore no longer in the library.
    pub known_kind: bool,
    /// Strongest local origin: `favorite`, `watched`, `episodes`, `in_progress`, or `stale`.
    pub origin: String,
    /// Most recent known activity timestamp (Unix seconds), if any.
    pub activity_at: Option<i64>,
    /// Current recommendation choice: `normal`, `pin`, or `ignore`.
    pub action: String,
    /// True when the title is hidden via "Not interested" (separate from Pin/Ignore).
    pub hidden: bool,
    /// True when the title exists in the local library (false for stale pin/ignore ids).
    pub available_locally: bool,
}

/// One page of local history entries for the History choices editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecHistoryPage {
    pub items: Vec<RecHistoryItem>,
    pub total: u32,
    pub next_cursor: Option<u32>,
    pub pinned_movies: u32,
    pub pinned_shows: u32,
    pub ignored_total: u32,
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn preview_out(
    handle: i64,
    request: i64,
    snapshot: &PreviewSnapshot,
    settings: &RecommendSettings,
) -> RecPreview {
    let r = snapshot.rank(settings, PREVIEW_LIMIT);
    let picks = r
        .picks
        .into_iter()
        .map(|p| {
            let reason_kind = super::discover::reason_kind(&p.reason).to_owned();
            let reason_values = super::discover::reason_values(p.reason);
            let (movie, show) = match p.title {
                Title::Movie(m) => (Some(m.into()), None),
                Title::Show(s) => (None, Some(s.into())),
            };
            RecPreviewPick {
                movie,
                show,
                reason_kind,
                reason_values,
            }
        })
        .collect::<Vec<_>>();
    RecPreview {
        handle,
        request,
        status: if picks.is_empty() && r.profiled == 0 {
            "no_history".into()
        } else {
            "ok".into()
        },
        code: None,
        picks,
        history_selected: to_u32(r.selected),
        history_profiled: to_u32(r.profiled),
        history_considered: to_u32(r.coverage.considered),
        history_eligible: to_u32(r.coverage.eligible),
        history_unavailable: to_u32(r.coverage.unavailable),
        history_pending: to_u32(r.coverage.pending),
        candidates: to_u32(r.candidates),
    }
}

fn status_only(handle: i64, request: i64, status: &str, code: Option<&str>) -> RecPreview {
    RecPreview {
        handle,
        request,
        status: status.into(),
        code: code.map(Into::into),
        picks: Vec::new(),
        history_selected: 0,
        history_profiled: 0,
        history_considered: 0,
        history_eligible: 0,
        history_unavailable: 0,
        history_pending: 0,
        candidates: 0,
    }
}

/// Opens a preview for movie (`is_show` false) or series picks: works Home's
/// picks out once with the saved preferences (an ordinary refresh; cached
/// data is reused) and freezes what they were ranked from. The returned
/// picks are Home's.
pub async fn begin_recommendation_preview(is_show: bool) -> Result<RecPreview> {
    let st = state()?;
    let kind = if is_show {
        ContentKind::Show
    } else {
        ContentKind::Movie
    };
    let rec = st.recommender.clone();
    let history = super::discover::history()?;
    let now = super::discover::now_unix();
    let activity = st.store.pick_activity(now.div_euclid(86400));
    let saved = engine_settings(&st.store.recommendation_preferences(), kind);
    let generation = st.catalog.generation();
    let snapshot = super::app::run(async move {
        let (_, snapshot) = rec
            .preview_snapshot(kind, &history, now, PREVIEW_LIMIT, activity, &saved)
            .await;
        Ok((snapshot, saved))
    })
    .await?;
    let (snapshot, saved) = snapshot;
    let snapshot = Arc::new(snapshot);
    let handle = crate::previews::open(generation, Arc::clone(&snapshot));
    Ok(preview_out(handle, 0, &snapshot, &saved))
}

/// Re-ranks an open preview for `draft` (no I/O, nothing saved or recorded).
pub async fn preview_recommendations(
    handle: i64,
    draft: RecPreferences,
    request: i64,
) -> Result<RecPreview> {
    let st = state()?;
    let Some(snapshot) = crate::previews::get(handle, st.catalog.generation()) else {
        return Ok(status_only(handle, request, "expired", None));
    };
    let Some(prefs) = prefs_in(&draft) else {
        return Ok(status_only(handle, request, "invalid", Some("bad_step")));
    };
    // Validate against actual library kinds so pin limits per kind surface in preview too.
    let library_kinds: std::collections::HashMap<String, phoenix_store::MediaKind> =
        super::discover::library_history_from(st.store.as_ref())
            .into_iter()
            .map(|e| {
                let mk = match e.kind {
                    ContentKind::Movie => phoenix_store::MediaKind::Movie,
                    ContentKind::Show => phoenix_store::MediaKind::Show,
                };
                (e.imdb_id, mk)
            })
            .collect();
    if let Err(e) = prefs.validate(|id| library_kinds.get(id).copied()) {
        return Ok(status_only(
            handle,
            request,
            "invalid",
            Some(invalid_code(&e)),
        ));
    }
    let settings = engine_settings(&prefs, snapshot.kind());
    st.runtime
        .spawn_blocking(move || preview_out(handle, request, &snapshot, &settings))
        .await
        .map_err(Into::into)
}

/// Closes a preview (safe to call twice).
#[flutter_rust_bridge::frb(sync)]
pub fn end_recommendation_preview(handle: i64) {
    crate::previews::close(handle);
}

/// Lists local library history and any stale pinned/ignored ids for the
/// Recommendations History editor. Purely local (zero network calls), stable
/// order with IMDb-id tie-break, supports live draft `pinned`/`ignored`.
#[flutter_rust_bridge::frb(sync)]
pub fn recommendation_history(
    query: String,
    kind: String,
    action: String,
    cursor: u32,
    page_size: u32,
    draft_pinned: Option<Vec<String>>,
    draft_ignored: Option<Vec<String>>,
) -> Result<RecHistoryPage> {
    let store = &state()?.store;
    Ok(history_page_from(
        store.as_ref(),
        &query,
        &kind,
        &action,
        cursor,
        page_size,
        draft_pinned.as_deref(),
        draft_ignored.as_deref(),
    ))
}

#[allow(clippy::too_many_arguments)]
fn history_page_from(
    store: &impl AppStore,
    query: &str,
    kind_filter: &str,
    action_filter: &str,
    cursor: u32,
    page_size: u32,
    draft_pinned: Option<&[String]>,
    draft_ignored: Option<&[String]>,
) -> RecHistoryPage {
    use std::collections::{HashMap, HashSet};

    let saved = store.recommendation_preferences();
    let pinned: HashSet<String> = match draft_pinned {
        Some(ids) => ids.iter().map(|s| s.trim().to_owned()).collect(),
        None => saved
            .actions
            .iter()
            .filter(|(_, a)| **a == HistoryAction::Pin)
            .map(|(id, _)| id.clone())
            .collect(),
    };
    let ignored: HashSet<String> = match draft_ignored {
        Some(ids) => ids.iter().map(|s| s.trim().to_owned()).collect(),
        None => saved
            .actions
            .iter()
            .filter(|(_, a)| **a == HistoryAction::Ignore)
            .map(|(id, _)| id.clone())
            .collect(),
    };
    let hidden: HashSet<String> = store.hidden_recommendations().into_iter().collect();

    let action_of = |id: &str| -> &'static str {
        if ignored.contains(id) {
            "ignore"
        } else if pinned.contains(id) {
            "pin"
        } else {
            "normal"
        }
    };

    let entries = super::discover::library_history_from(store);
    let mut by_id: HashMap<String, RecHistoryItem> = HashMap::with_capacity(entries.len() + 16);
    let mut pinned_movies = 0usize;
    let mut pinned_shows = 0usize;

    for e in entries {
        let act = action_of(&e.imdb_id);
        let is_show = e.kind == ContentKind::Show;
        if act == "pin" {
            if is_show {
                pinned_shows += 1;
            } else {
                pinned_movies += 1;
            }
        }
        let origin = if e.signals.favorite {
            "favorite"
        } else if e.signals.watched {
            "watched"
        } else if e.signals.episodes_watched > 0 {
            "episodes"
        } else {
            "in_progress"
        };
        let activity_at = if e.signals.last_activity > 0 {
            Some(e.signals.last_activity)
        } else {
            None
        };
        let is_hidden = hidden.contains(&e.imdb_id);
        by_id.insert(
            e.imdb_id.clone(),
            RecHistoryItem {
                imdb_id: e.imdb_id,
                title: e.title,
                is_show,
                known_kind: true,
                origin: origin.to_owned(),
                activity_at,
                action: act.to_owned(),
                hidden: is_hidden,
                available_locally: true,
            },
        );
    }

    // Surface stale pinned/ignored ids so users can inspect and clear them even
    // after removing a title from their library.
    for id in pinned.iter().chain(ignored.iter()) {
        if id.is_empty() || by_id.contains_key(id) {
            continue;
        }
        let act = action_of(id);
        let is_hidden = hidden.contains(id);
        by_id.insert(
            id.clone(),
            RecHistoryItem {
                imdb_id: id.clone(),
                title: String::new(),
                is_show: false,
                known_kind: false,
                origin: "stale".to_owned(),
                activity_at: None,
                action: act.to_owned(),
                hidden: is_hidden,
                available_locally: false,
            },
        );
    }

    let q = query.trim().to_lowercase();
    let kind_norm = kind_filter.trim().to_lowercase();
    let action_norm = action_filter.trim().to_lowercase();

    let mut items: Vec<RecHistoryItem> = by_id
        .into_values()
        .filter(|item| {
            if !q.is_empty()
                && !item.title.to_lowercase().contains(&q)
                && !item.imdb_id.to_lowercase().contains(&q)
            {
                return false;
            }
            match kind_norm.as_str() {
                "movie" | "movies" if !item.known_kind || item.is_show => return false,
                "show" | "shows" | "series" if !item.known_kind || !item.is_show => return false,
                _ => {}
            }
            match action_norm.as_str() {
                "pin" | "pinned" if item.action != "pin" => return false,
                "ignore" | "ignored" if item.action != "ignore" => return false,
                "normal" if item.action != "normal" => return false,
                _ => {}
            }
            true
        })
        .collect();

    let action_rank = |a: &str| match a {
        "pin" => 0u8,
        "ignore" => 1u8,
        _ => 2u8,
    };
    items.sort_unstable_by(|a, b| {
        action_rank(&a.action)
            .cmp(&action_rank(&b.action))
            .then_with(|| match (b.activity_at, a.activity_at) {
                (Some(tb), Some(ta)) => tb.cmp(&ta),
                (Some(_), None) => std::cmp::Ordering::Greater,
                (None, Some(_)) => std::cmp::Ordering::Less,
                (None, None) => std::cmp::Ordering::Equal,
            })
            .then_with(|| a.imdb_id.cmp(&b.imdb_id))
    });

    let total = to_u32(items.len());
    let start = usize::try_from(cursor).unwrap_or(usize::MAX);
    let size = usize::try_from(page_size.clamp(1, 100)).unwrap_or(20);
    let page: Vec<RecHistoryItem> = items.into_iter().skip(start).take(size).collect();
    let next_offset = start.saturating_add(page.len());
    let next_cursor = if next_offset < usize::try_from(total).unwrap_or(usize::MAX) {
        Some(to_u32(next_offset))
    } else {
        None
    };

    RecHistoryPage {
        items: page,
        total,
        next_cursor,
        pinned_movies: to_u32(pinned_movies),
        pinned_shows: to_u32(pinned_shows),
        ignored_total: to_u32(ignored.len()),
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

    #[test]
    fn history_page_searches_filters_surfaces_stale_pins_and_paginates_deterministically() {
        let (store, dir) = temp_store("history");
        let movie_a = phoenix_store::StoredMedia {
            imdb_id: "tt0000010".into(),
            kind: phoenix_store::MediaKind::Movie,
            title: "Starlight".into(),
            year: Some(2020),
            poster: None,
            fanart: None,
            rating: Some(8.0),
            num_seasons: 0,
            added_at: 2_000,
        };
        let movie_b = phoenix_store::StoredMedia {
            imdb_id: "tt0000011".into(),
            kind: phoenix_store::MediaKind::Movie,
            title: "Nightfall".into(),
            year: Some(2021),
            poster: None,
            fanart: None,
            rating: Some(7.5),
            num_seasons: 0,
            added_at: 3_000,
        };
        let show_a = phoenix_store::StoredMedia {
            imdb_id: "tt0000020".into(),
            kind: phoenix_store::MediaKind::Show,
            title: "Star City".into(),
            year: Some(2022),
            poster: None,
            fanart: None,
            rating: Some(8.2),
            num_seasons: 0,
            added_at: 4_000,
        };
        store.toggle_favorite(movie_a).unwrap();
        store.toggle_watched(movie_b).unwrap();
        store.toggle_favorite(show_a).unwrap();
        store.set_recommendation_hidden("tt0000011", true).unwrap();

        let draft_pinned = vec!["tt0000010".into(), "tt9999999".into()];
        let draft_ignored = vec!["tt0000020".into()];

        let all = history_page_from(
            &store,
            "",
            "all",
            "all",
            0,
            2,
            Some(&draft_pinned),
            Some(&draft_ignored),
        );
        assert_eq!(all.total, 4);
        assert_eq!(all.pinned_movies, 1);
        assert_eq!(all.pinned_shows, 0);
        assert_eq!(all.ignored_total, 1);
        assert_eq!(all.items.len(), 2);
        assert_eq!(all.next_cursor, Some(2));
        // Pinned items come first (local with activity_at before stale without date).
        assert_eq!(all.items[0].imdb_id, "tt0000010");
        assert_eq!(all.items[0].action, "pin");
        assert!(all.items[0].available_locally);
        assert_eq!(all.items[1].imdb_id, "tt9999999");
        assert_eq!(all.items[1].action, "pin");
        assert_eq!(all.items[1].origin, "stale");
        assert!(!all.items[1].available_locally);

        let page2 = history_page_from(
            &store,
            "",
            "all",
            "all",
            2,
            2,
            Some(&draft_pinned),
            Some(&draft_ignored),
        );
        assert_eq!(page2.items.len(), 2);
        assert_eq!(page2.next_cursor, None);
        assert_eq!(page2.items[0].imdb_id, "tt0000020");
        assert_eq!(page2.items[0].action, "ignore");
        assert_eq!(page2.items[1].imdb_id, "tt0000011");
        assert!(page2.items[1].hidden);

        let search = history_page_from(
            &store,
            "star",
            "show",
            "ignore",
            0,
            20,
            Some(&draft_pinned),
            Some(&draft_ignored),
        );
        assert_eq!(search.total, 1);
        assert_eq!(search.items[0].imdb_id, "tt0000020");
        let _ = std::fs::remove_dir_all(dir);
    }
}
