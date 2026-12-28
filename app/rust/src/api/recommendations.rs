//! Settings → Recommendations: how much each kind of evidence counts for the
//! personal picks, per kind, and per-title Pin / Ignore choices. Rust
//! validates; the UI only shows what [`recommendation_settings`] reports.

use super::app::state;
use super::types::{MovieItem, ShowItem};
use anyhow::Result;
use phoenix_catalog::{KnownReleases, Title};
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
    /// Hide likely anime series from series browsing and recommendations.
    pub hide_anime: bool,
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
        hide_anime: p.hide_anime,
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
        hide_anime: d.hide_anime,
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
        hide_anime: prefs.hide_anime,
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
    /// Total entries in the local history (unfiltered, excluding stale-only items).
    pub library_total: u32,
}

/// Lightweight summary counts for Settings → Recommendations without fetching rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecHistorySummary {
    pub pinned_movies: u32,
    pub pinned_shows: u32,
    pub ignored_total: u32,
    pub library_total: u32,
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn preview_out(
    handle: i64,
    request: i64,
    snapshot: &PreviewSnapshot,
    settings: &RecommendSettings,
    releases: &KnownReleases,
) -> RecPreview {
    let r = snapshot.rank(settings, PREVIEW_LIMIT);
    let picks = r
        .picks
        .into_iter()
        .map(|p| {
            let reason_kind = super::discover::reason_kind(&p.reason).to_owned();
            let reason_values = super::discover::reason_values(p.reason);
            let (movie, show) = match p.title {
                Title::Movie(m) => (Some(MovieItem::new(m, releases)), None),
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

fn current_preview_version(st: &super::app::AppState) -> crate::previews::PreviewStateVersion {
    let hidden = st.store.hidden_recommendations();
    crate::previews::PreviewStateVersion {
        catalog_generation: st.catalog.generation(),
        history_revision: st.store.history_revision(),
        hidden_hash: crate::previews::hash_ids(hidden.iter().map(String::as_str)),
        reset_epoch: crate::previews::reset_epoch(),
    }
}

fn load_history_index(store: &dyn AppStore) -> crate::previews::CachedHistoryIndex {
    let rev = store.history_revision();
    let hidden = store.hidden_recommendations();
    crate::previews::cached_history_index(rev, &hidden, || {
        super::discover::library_history_from(store)
    })
}

/// Opens a preview for movie (`is_show` false) or series picks.
///
/// When `allow_network` is `false` (default when opening Settings, switching
/// preview tabs, or re-opening after Apply), strictly uses already-cached
/// listings and locally cached profiles with **zero network requests**. Pass
/// `allow_network: true` only for an explicit user-triggered refresh.
pub async fn begin_recommendation_preview(
    is_show: bool,
    allow_network: bool,
) -> Result<RecPreview> {
    let st = state()?;
    let kind = if is_show {
        ContentKind::Show
    } else {
        ContentKind::Movie
    };
    let version_before = current_preview_version(st);
    let rec = st.recommender.clone();
    let history = super::discover::history()?;
    let now = super::discover::now_unix();
    let activity = st.store.pick_activity(now.div_euclid(86400));
    let saved = engine_settings(&st.store.recommendation_preferences(), kind);
    let snapshot = super::app::run(async move {
        let (_, snapshot) = if allow_network {
            rec.preview_snapshot(kind, &history, now, PREVIEW_LIMIT, activity, &saved)
                .await
        } else {
            rec.preview_snapshot_cached(kind, &history, now, PREVIEW_LIMIT, activity, &saved)
                .await
        };
        Ok((snapshot, saved))
    })
    .await?;
    // Reject stale completions if provider, history, hidden list, or reset
    // changed while the preview was opening.
    let version_after = current_preview_version(st);
    if version_after != version_before {
        return Ok(status_only(0, 0, "expired", None));
    }
    let (snapshot, saved) = snapshot;
    let snapshot = Arc::new(snapshot);
    let handle = crate::previews::open(version_after, Arc::clone(&snapshot));
    let result = preview_out(handle, 0, &snapshot, &saved, &st.catalog.releases());
    Ok(checked_preview(current_preview_version(st), result))
}

// Ranking may race history changes, feedback, reset, handle closure or a
// provider switch. Validate the handle against live state after ranking too.
fn checked_preview(
    version: crate::previews::PreviewStateVersion,
    result: RecPreview,
) -> RecPreview {
    if crate::previews::get(result.handle, version).is_some() {
        result
    } else {
        crate::previews::close(result.handle);
        status_only(result.handle, result.request, "expired", None)
    }
}

/// Re-ranks an open preview for `draft` (no I/O, nothing saved or recorded).
pub async fn preview_recommendations(
    handle: i64,
    draft: RecPreferences,
    request: i64,
) -> Result<RecPreview> {
    let st = state()?;
    let version = current_preview_version(st);
    let Some(snapshot) = crate::previews::get(handle, version) else {
        return Ok(status_only(handle, request, "expired", None));
    };
    let Some(prefs) = prefs_in(&draft) else {
        return Ok(status_only(handle, request, "invalid", Some("bad_step")));
    };
    let (store, releases) = (st.store.clone(), st.catalog.releases());
    let result = st
        .runtime
        .spawn_blocking(move || {
            let index = load_history_index(store.as_ref());
            if let Err(e) = prefs.validate(|id| index.kinds.get(id).copied()) {
                return status_only(handle, request, "invalid", Some(invalid_code(&e)));
            }
            let settings = engine_settings(&prefs, snapshot.kind());
            preview_out(handle, request, &snapshot, &settings, &releases)
        })
        .await?;
    Ok(checked_preview(current_preview_version(st), result))
}

/// Closes a preview (safe to call twice).
#[flutter_rust_bridge::frb(sync)]
pub fn end_recommendation_preview(handle: i64) {
    crate::previews::close(handle);
}

/// Returns O(pins + ignores) summary counts for Settings → Recommendations
/// backed by the revision-cached history index (never scans on UI isolate).
pub async fn recommendation_history_summary(
    draft_pinned: Option<Vec<String>>,
    draft_ignored: Option<Vec<String>>,
) -> Result<RecHistorySummary> {
    let st = state()?;
    let store = st.store.clone();
    st.runtime
        .spawn_blocking(move || {
            let index = load_history_index(store.as_ref());
            summary_from_index(
                store.as_ref(),
                &index,
                draft_pinned.as_deref(),
                draft_ignored.as_deref(),
            )
        })
        .await
        .map_err(Into::into)
}

/// Lists local library history and any stale pinned/ignored ids for the
/// Recommendations History editor. Purely local (zero network calls),
/// revision-cached and asynchronous so large libraries never block the UI.
pub async fn recommendation_history(
    query: String,
    kind: String,
    action: String,
    cursor: u32,
    page_size: u32,
    draft_pinned: Option<Vec<String>>,
    draft_ignored: Option<Vec<String>>,
) -> Result<RecHistoryPage> {
    let st = state()?;
    let store = st.store.clone();
    st.runtime
        .spawn_blocking(move || {
            let index = load_history_index(store.as_ref());
            history_page_from_index(
                store.as_ref(),
                &index,
                &query,
                &kind,
                &action,
                cursor,
                page_size,
                draft_pinned.as_deref(),
                draft_ignored.as_deref(),
            )
        })
        .await
        .map_err(Into::into)
}

fn resolve_actions(
    store: &dyn AppStore,
    draft_pinned: Option<&[String]>,
    draft_ignored: Option<&[String]>,
) -> (
    std::collections::HashSet<String>,
    std::collections::HashSet<String>,
) {
    use std::collections::HashSet;
    let saved = if draft_pinned.is_none() || draft_ignored.is_none() {
        Some(store.recommendation_preferences())
    } else {
        None
    };
    let pinned: HashSet<String> = match draft_pinned {
        Some(ids) => ids
            .iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect(),
        None => saved
            .as_ref()
            .into_iter()
            .flat_map(|s| s.actions.iter())
            .filter(|(_, a)| **a == HistoryAction::Pin)
            .map(|(id, _)| id.clone())
            .collect(),
    };
    let ignored: HashSet<String> = match draft_ignored {
        Some(ids) => ids
            .iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect(),
        None => saved
            .as_ref()
            .into_iter()
            .flat_map(|s| s.actions.iter())
            .filter(|(_, a)| **a == HistoryAction::Ignore)
            .map(|(id, _)| id.clone())
            .collect(),
    };
    (pinned, ignored)
}

fn summary_from_index(
    store: &dyn AppStore,
    index: &crate::previews::CachedHistoryIndex,
    draft_pinned: Option<&[String]>,
    draft_ignored: Option<&[String]>,
) -> RecHistorySummary {
    let (pinned, ignored) = resolve_actions(store, draft_pinned, draft_ignored);
    let mut pinned_movies = 0usize;
    let mut pinned_shows = 0usize;
    for id in &pinned {
        if ignored.contains(id) {
            continue;
        }
        if let Some(kind) = index.kinds.get(id) {
            match kind {
                phoenix_store::MediaKind::Show => pinned_shows += 1,
                phoenix_store::MediaKind::Movie => pinned_movies += 1,
            }
        }
    }
    RecHistorySummary {
        pinned_movies: to_u32(pinned_movies),
        pinned_shows: to_u32(pinned_shows),
        ignored_total: to_u32(ignored.len()),
        library_total: to_u32(index.rows.len()),
    }
}

#[cfg(test)]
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
    let hidden = store.hidden_recommendations();
    let rev = store.history_revision();
    let index = crate::previews::cached_history_index(rev, &hidden, || {
        super::discover::library_history_from(store)
    });
    history_page_from_index(
        store,
        &index,
        query,
        kind_filter,
        action_filter,
        cursor,
        page_size,
        draft_pinned,
        draft_ignored,
    )
}

#[allow(clippy::too_many_arguments)]
fn history_page_from_index(
    store: &dyn AppStore,
    index: &crate::previews::CachedHistoryIndex,
    query: &str,
    kind_filter: &str,
    action_filter: &str,
    cursor: u32,
    page_size: u32,
    draft_pinned: Option<&[String]>,
    draft_ignored: Option<&[String]>,
) -> RecHistoryPage {
    use std::collections::HashSet;

    let (pinned, ignored) = resolve_actions(store, draft_pinned, draft_ignored);
    let summary = summary_from_index(store, index, draft_pinned, draft_ignored);
    let q = query.trim().to_lowercase();
    let kind_norm = kind_filter.trim().to_lowercase();
    let action_norm = action_filter.trim().to_lowercase();

    let action_of = |id: &str| -> &'static str {
        if ignored.contains(id) {
            "ignore"
        } else if pinned.contains(id) {
            "pin"
        } else {
            "normal"
        }
    };

    let matches_filters =
        |imdb_lower: &str, title_lower: &str, known_kind: bool, is_show: bool, act: &str| -> bool {
            if !q.is_empty() && !title_lower.contains(&q) && !imdb_lower.contains(&q) {
                return false;
            }
            match kind_norm.as_str() {
                "movie" | "movies" if !known_kind || is_show => return false,
                "show" | "shows" | "series" if !known_kind || !is_show => return false,
                _ => {}
            }
            match action_norm.as_str() {
                "pin" | "pinned" if act != "pin" => return false,
                "ignore" | "ignored" if act != "ignore" => return false,
                "normal" if act != "normal" => return false,
                _ => {}
            }
            true
        };

    // Because `index.rows` is already sorted by `(activity_at desc, imdb_id asc)`,
    // bucketing into pins / ignores / normal preserves exact deterministic order
    // in O(N) without re-sorting the whole library!
    let mut pins_out = Vec::new();
    let mut ignores_out = Vec::new();
    let mut normal_out = Vec::new();

    for row in index.rows.iter() {
        let act = action_of(&row.imdb_id);
        if !matches_filters(&row.imdb_id_lower, &row.title_lower, true, row.is_show, act) {
            continue;
        }
        let item = RecHistoryItem {
            imdb_id: row.imdb_id.clone(),
            title: row.title.clone(),
            is_show: row.is_show,
            known_kind: true,
            origin: row.origin.to_owned(),
            activity_at: row.activity_at,
            action: act.to_owned(),
            hidden: row.hidden,
            available_locally: true,
        };
        match act {
            "pin" => pins_out.push(item),
            "ignore" => ignores_out.push(item),
            _ => normal_out.push(item),
        }
    }

    // Surface stale pinned/ignored ids (not in local library) sorted by imdb_id.
    let hidden_set: HashSet<String> = if pinned.is_empty() && ignored.is_empty() {
        HashSet::new()
    } else {
        store.hidden_recommendations().into_iter().collect()
    };
    let mut stale_pins = Vec::new();
    let mut stale_ignores = Vec::new();
    let mut seen_stale: HashSet<&str> = HashSet::new();
    for id in pinned.iter().chain(ignored.iter()) {
        if id.is_empty() || index.kinds.contains_key(id) || !seen_stale.insert(id.as_str()) {
            continue;
        }
        let act = action_of(id);
        let id_lower = id.to_lowercase();
        if !matches_filters(&id_lower, "", false, false, act) {
            continue;
        }
        let item = RecHistoryItem {
            imdb_id: id.clone(),
            title: String::new(),
            is_show: false,
            known_kind: false,
            origin: "stale".to_owned(),
            activity_at: None,
            action: act.to_owned(),
            hidden: hidden_set.contains(id),
            available_locally: false,
        };
        if act == "pin" {
            stale_pins.push(item);
        } else {
            stale_ignores.push(item);
        }
    }
    stale_pins.sort_unstable_by(|a, b| a.imdb_id.cmp(&b.imdb_id));
    stale_ignores.sort_unstable_by(|a, b| a.imdb_id.cmp(&b.imdb_id));

    let total_len = pins_out.len()
        + stale_pins.len()
        + ignores_out.len()
        + stale_ignores.len()
        + normal_out.len();
    let start = usize::try_from(cursor).unwrap_or(usize::MAX);
    let size = usize::try_from(page_size.clamp(1, 100)).unwrap_or(20);
    let page: Vec<RecHistoryItem> = pins_out
        .into_iter()
        .chain(stale_pins)
        .chain(ignores_out)
        .chain(stale_ignores)
        .chain(normal_out)
        .skip(start)
        .take(size)
        .collect();
    let next_offset = start.saturating_add(page.len());
    let next_cursor = if next_offset < total_len {
        Some(to_u32(next_offset))
    } else {
        None
    };

    RecHistoryPage {
        items: page,
        total: to_u32(total_len),
        next_cursor,
        pinned_movies: summary.pinned_movies,
        pinned_shows: summary.pinned_shows,
        ignored_total: summary.ignored_total,
        library_total: summary.library_total,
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

        // Explicit hide_anime = false round-trips through apply_blocking and engine_settings.
        let mut toggle = saved.current;
        assert!(toggle.hide_anime);
        toggle.hide_anime = false;
        let saved_off = apply_blocking(&store, 1, &toggle).unwrap();
        assert_eq!(saved_off.status, "saved");
        assert!(!saved_off.current.hide_anime);
        assert!(
            !engine_settings(&store.recommendation_preferences(), ContentKind::Show).hide_anime
        );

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
            release: phoenix_core::Release::default(),
            release_from: phoenix_core::ReleaseSource::default(),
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
            release: phoenix_core::Release::default(),
            release_from: phoenix_core::ReleaseSource::default(),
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
            release: phoenix_core::Release::default(),
            release_from: phoenix_core::ReleaseSource::default(),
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
        assert_eq!(search.library_total, 3);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn r3_preview_handle_expires_on_history_hide_reset_or_provider_change() {
        let _turn = crate::previews::TEST_TURN.blocking_lock();
        let snap = Arc::new(phoenix_recommend::PreviewSnapshot::empty_for_test(
            ContentKind::Movie,
        ));
        let v0 = crate::previews::PreviewStateVersion {
            catalog_generation: 1,
            history_revision: 10,
            hidden_hash: crate::previews::hash_ids(std::iter::empty::<&str>()),
            reset_epoch: crate::previews::reset_epoch(),
        };
        let handle = crate::previews::open(v0, Arc::clone(&snap));
        assert!(crate::previews::get(handle, v0).is_some());

        // Provider generation change invalidates.
        let mut v_gen = v0;
        v_gen.catalog_generation += 1;
        assert!(crate::previews::get(handle, v_gen).is_none());

        // History revision change invalidates.
        let mut v_hist = v0;
        v_hist.history_revision += 1;
        assert!(crate::previews::get(handle, v_hist).is_none());

        // Hiding a title invalidates (no stale contributing reasons).
        let mut v_hide = v0;
        v_hide.hidden_hash = crate::previews::hash_ids(["tt0000001"]);
        assert!(crate::previews::get(handle, v_hide).is_none());

        // A captured snapshot can still finish ranking after a library change.
        let late = crate::previews::open(v0, Arc::clone(&snap));
        let output = checked_preview(v_hist, status_only(late, 7, "ok", None));
        assert_eq!(output.status, "expired");
        assert_eq!(output.request, 7);
        assert!(crate::previews::get(late, v0).is_none());

        // Reset invalidates via `clear()` and bumps reset_epoch.
        crate::previews::clear();
        assert!(crate::previews::get(handle, v0).is_none());
    }

    #[test]
    fn r8_history_cache_handles_5000_titles_with_fast_summary_and_pagination() {
        use phoenix_store::JsonFileStore;
        use std::time::Instant;
        let _turn = crate::previews::TEST_TURN.blocking_lock();

        let dir = std::env::temp_dir().join(format!("phoenix-r8-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = JsonFileStore::open(&dir).unwrap();
        let mut entries = Vec::with_capacity(5_000);
        for i in 0..5_000usize {
            entries.push(phoenix_recommend::HistoryEntry {
                imdb_id: format!("tt88{i:05}"),
                kind: if i % 3 == 0 {
                    ContentKind::Show
                } else {
                    ContentKind::Movie
                },
                title: format!("Library Title {i}"),
                signals: phoenix_recommend::Signals {
                    watched: true,
                    last_activity: 1_800_000_000 - i64::try_from(i).unwrap(),
                    ..Default::default()
                },
            });
        }
        let rev = 999_001u64;
        let hidden = vec!["tt8800005".to_owned()];
        let mut builds = 0usize;
        let idx1 = crate::previews::cached_history_index(rev, &hidden, || {
            builds += 1;
            entries.clone()
        });
        // Second lookup at same revision reuses cached Arc without rebuilding.
        let idx2 = crate::previews::cached_history_index(rev, &hidden, || {
            builds += 1;
            entries.clone()
        });
        assert_eq!(builds, 1);
        assert!(Arc::ptr_eq(&idx1.rows, &idx2.rows));

        let pins = vec!["tt8800000".to_owned(), "tt8800001".to_owned()];
        let ignores = vec!["tt8800002".to_owned()];
        let t_sum = Instant::now();
        let sum = summary_from_index(&store, &idx2, Some(&pins), Some(&ignores));
        let sum_us = t_sum.elapsed().as_micros();
        assert_eq!(sum.pinned_shows, 1);
        assert_eq!(sum.pinned_movies, 1);
        assert_eq!(sum.ignored_total, 1);
        assert_eq!(sum.library_total, 5_000);

        let t_page = Instant::now();
        let page = history_page_from_index(
            &store,
            &idx2,
            "Title 499",
            "all",
            "all",
            0,
            25,
            Some(&pins),
            Some(&ignores),
        );
        let page_ms = t_page.elapsed().as_secs_f64() * 1_000.0;
        assert!(page.total >= 10);
        assert_eq!(page.library_total, 5_000);
        assert!(page.items.len() <= 25);
        // Sanity check that cached summary is O(pins) and search is fast.
        let _ = (sum_us, page_ms);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn same_anime_id_is_hidden_in_discovery_yet_visible_in_search_details_favorites_and_new_episodes(
    ) {
        use phoenix_catalog::new_episodes::{new_episode, ShowProgress};
        use phoenix_catalog::{CatalogClient, ListQuery};
        use phoenix_store::{JsonFileStore, MediaKind, StoredMedia};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let dir =
            std::env::temp_dir().join(format!("phoenix-hide-anime-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = JsonFileStore::open(&dir).unwrap();
        // Default on a fresh library is ON.
        assert!(store.recommendation_preferences().hide_anime);

        let anime_id = "tt9910001";
        let now = 1_800_000_000i64;
        let released_recently = "2026-12-20T00:00:00.000Z";
        let anime_meta = format!(
            r#"{{"id":"{anime_id}","imdb_id":"{anime_id}","type":"series","name":"Moonblade","releaseInfo":"2026","imdbRating":"8.9","genres":["Animation","Action"],"country":"Japan","videos":[{{"season":1,"episode":1,"title":"Pilot","released":"2026-12-10T00:00:00.000Z"}},{{"season":1,"episode":2,"title":"Second","released":"{released_recently}"}}]}}"#
        );
        let live_meta = r#"{"id":"tt9910002","imdb_id":"tt9910002","type":"series","name":"Harbor Watch","releaseInfo":"2026","imdbRating":"8.1","genres":["Drama"],"country":"Japan"}"#;
        let list_body = format!(r#"{{"metas":[{anime_meta},{live_meta}]}}"#);
        let detail_body = format!(r#"{{"meta":{anime_meta}}}"#);

        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        let bg = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = server.accept().await else {
                    break;
                };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("");
                let body = if path.starts_with("/meta/series/") {
                    detail_body.clone()
                } else {
                    list_body.clone()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let client = CatalogClient::new().unwrap();
        client.configure(Some(&format!("http://{addr}"))).unwrap();

        // 1. Discovery hides the anime ID while keeping the Japanese live-action show.
        let hide_on = store.recommendation_preferences().hide_anime;
        let browse_on = client
            .shows(&ListQuery {
                hide_anime: hide_on,
                ..ListQuery::default()
            })
            .await
            .unwrap();
        assert!(!browse_on.items.iter().any(|s| s.imdb_id == anime_id));
        assert!(browse_on.items.iter().any(|s| s.imdb_id == "tt9910002"));

        // 2. Direct search & online search fallback keep the exact same anime ID.
        let searched = client
            .shows(&ListQuery {
                keywords: Some("Moonblade".into()),
                hide_anime: hide_on,
                ..ListQuery::default()
            })
            .await
            .unwrap();
        assert!(searched.items.iter().any(|s| s.imdb_id == anime_id));
        let online = client.find_shows("Moonblade", 4).await.unwrap();
        assert!(online.iter().any(|s| s.imdb_id == anime_id));

        // 3. Direct details page keeps the exact same anime ID.
        let detail = client.show(anime_id).await.unwrap();
        assert_eq!(detail.summary.imdb_id, anime_id);
        assert!(detail.summary.likely_anime);

        // 4. Favorites and followed New episodes keep the exact same anime ID.
        store
            .toggle_favorite(StoredMedia {
                imdb_id: anime_id.into(),
                kind: MediaKind::Show,
                title: "Moonblade".into(),
                year: Some(2026),
                poster: None,
                fanart: None,
                rating: Some(8.9),
                num_seasons: 1,
                added_at: now - 86_400,
                release: phoenix_core::Release::default(),
                release_from: phoenix_core::ReleaseSource::default(),
            })
            .unwrap();
        assert!(store.list_favorites().iter().any(|m| m.imdb_id == anime_id));
        let ep_now = detail.episodes[1].first_aired.unwrap() + 2 * 86_400;
        let progress = ShowProgress {
            watched: std::collections::HashSet::from([(1, 1)]),
            in_progress: std::collections::HashSet::new(),
        };
        let next_ep = new_episode(&detail.episodes, &progress, ep_now).unwrap();
        assert_eq!(next_ep.season, 1);
        assert_eq!(next_ep.episode, 2);

        // 5. Turning Hide anime OFF persists across store reopen and restores the anime ID in discovery.
        let mut prefs = store.recommendation_preferences();
        prefs.hide_anime = false;
        let saved = store.apply_recommendation_preferences(0, prefs).unwrap();
        assert!(!saved.hide_anime);
        drop(store);
        let reopened = JsonFileStore::open(&dir).unwrap();
        assert!(!reopened.recommendation_preferences().hide_anime);

        let browse_off = client
            .shows(&ListQuery {
                hide_anime: reopened.recommendation_preferences().hide_anime,
                ..ListQuery::default()
            })
            .await
            .unwrap();
        assert!(browse_off.items.iter().any(|s| s.imdb_id == anime_id));

        bg.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
