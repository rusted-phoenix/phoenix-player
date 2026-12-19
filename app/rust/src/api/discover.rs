//! Home discovery rails: "New Releases", "Top Rated on IMDb", and the personal
//! picks learned on-device from this user's own activity (`phoenix-recommend`).

use super::app::{run, state};
use super::types::{MovieItem, ShowItem};
use anyhow::Result;
use phoenix_catalog::{TasteTitle, Title};
use phoenix_core::ContentKind;
use phoenix_recommend::{HistoryEntry, Reason, Signals};
use phoenix_store::{parse_episode_watched_key, AppStore, MediaKind, StoredMedia, WatchProgress};
use std::collections::{BTreeMap, HashMap};
use std::time::{SystemTime, UNIX_EPOCH};

/// How many titles each Home rail shows.
const RAIL_LIMIT: usize = 20;
/// How many personal picks (movies, series) Home shows: ten more than the other
/// rails. They come from the same candidates, so this costs no extra requests,
/// only ~0.5 ms more ranking.
const PICKS_LIMIT: usize = RAIL_LIMIT + 10;

/// A personal movie pick and why it was picked ("Because you watched Dune").
#[derive(Debug, Clone)]
pub struct RecommendedMovie {
    pub movie: MovieItem,
    /// English label (kept for logs / old callers); the UI translates [`Self::reason_kind`].
    pub reason: String,
    /// `because_you_watched`, `because_you_liked`, `from`, `starring` or `genres`.
    pub reason_kind: String,
    /// Title, person, or the genres (English names) behind the reason.
    pub reason_values: Vec<String>,
}

/// A personal series pick and why it was picked.
#[derive(Debug, Clone)]
pub struct RecommendedShow {
    pub show: ShowItem,
    /// English label (kept for logs / old callers); the UI translates [`Self::reason_kind`].
    pub reason: String,
    /// `because_you_watched`, `because_you_liked`, `from`, `starring` or `genres`.
    pub reason_kind: String,
    /// Title, person, or the genres (English names) behind the reason.
    pub reason_values: Vec<String>,
}

/// Stable id of a pick reason for the UI's translations.
fn reason_kind(r: &Reason) -> &'static str {
    match r {
        Reason::BecauseYouWatched(_) => "because_you_watched",
        Reason::BecauseYouLiked(_) => "because_you_liked",
        Reason::From(_) => "from",
        Reason::Starring(_) => "starring",
        Reason::BasedOn(_, _) => "based_on",
        Reason::Theme(_) => "theme",
        Reason::Blend(..) => "blend",
        Reason::Recent(_) => "recent",
        Reason::Gem(_) => "gem",
        Reason::Genres(_) => "genres",
    }
}

/// The names a pick reason refers to.
fn reason_values(r: Reason) -> Vec<String> {
    match r {
        Reason::BecauseYouWatched(v)
        | Reason::BecauseYouLiked(v)
        | Reason::From(v)
        | Reason::Starring(v) => vec![v],
        Reason::BasedOn(a, b) | Reason::Blend(a, b) => vec![a, b],
        Reason::Recent(g) | Reason::Gem(g) => vec![g],
        Reason::Theme(key) => vec![key],
        Reason::Genres(g) => g,
    }
}

/// A "Complete the collection" card: a part of a film series not watched yet.
#[derive(Debug, Clone)]
pub struct CollectionMovie {
    pub movie: MovieItem,
    /// The collection's name ("Dune").
    pub collection: String,
}

/// A "From <studio>" (movies) or "On <network>" (series) Home row.
#[derive(Debug, Clone)]
pub struct StudioRow {
    /// Studio or network name, as TMDB has it.
    pub name: String,
    /// A TV network (series) rather than a film studio (movies).
    pub network: bool,
    /// `studio` for `list_movies` / `list_shows`: all its titles ("See all").
    pub key: String,
    pub movies: Vec<MovieItem>,
    pub shows: Vec<ShowItem>,
}

/// The user's history as the TMDB Home rows read it (ADR 0055).
fn taste_titles(history: &[HistoryEntry], now: i64) -> Vec<TasteTitle> {
    history
        .iter()
        .map(|e| TasteTitle {
            imdb_id: e.imdb_id.clone(),
            kind: e.kind,
            finished: !e.signals.seen_only
                && (e.signals.watched || e.signals.progress.is_some_and(|f| f >= 0.9)),
            weight: phoenix_recommend::engagement(&e.signals, now).max(0.0),
            last_activity: e.signals.last_activity,
        })
        .collect()
}

/// Home "Complete the collection" (TMDB mode; empty in Legacy mode).
pub async fn collection_movies() -> Result<Vec<CollectionMovie>> {
    let catalog = state()?.catalog.clone();
    let now = now_unix();
    let taste = taste_titles(&history()?, now);
    run(async move {
        let row = catalog
            .collection_row(&taste, &Default::default(), now, RAIL_LIMIT)
            .await;
        Ok(row
            .into_iter()
            .map(|c| CollectionMovie {
                movie: c.movie.into(),
                collection: c.collection,
            })
            .collect())
    })
    .await
}

/// Home "From <studio>" / "On <network>" rows (TMDB mode; empty in Legacy mode).
pub async fn studio_rows() -> Result<Vec<StudioRow>> {
    let catalog = state()?.catalog.clone();
    let taste = taste_titles(&history()?, now_unix());
    run(async move {
        let rows = catalog
            .studio_rows(&taste, &Default::default(), RAIL_LIMIT)
            .await;
        Ok(rows
            .into_iter()
            .map(|r| {
                let mut movies = Vec::new();
                let mut shows = Vec::new();
                for t in r.titles {
                    match t {
                        Title::Movie(m) => movies.push(m.into()),
                        Title::Show(s) => shows.push(s.into()),
                    }
                }
                StudioRow {
                    name: r.name,
                    network: r.network,
                    key: r.key,
                    movies,
                    shows,
                }
            })
            .collect())
    })
    .await
}

/// Home "Hidden gems" (TMDB mode; empty in Legacy mode).
pub async fn hidden_gem_movies() -> Result<Vec<MovieItem>> {
    let catalog = state()?.catalog.clone();
    let now = now_unix();
    let taste = taste_titles(&history()?, now);
    run(async move {
        let movies = catalog
            .hidden_gems(&taste, &Default::default(), now, RAIL_LIMIT)
            .await;
        Ok(movies.into_iter().map(MovieItem::from).collect())
    })
    .await
}

/// "Because you watched X" rail (movies or shows, depending on X).
#[derive(Debug, Clone)]
pub struct BecauseYouWatchedRail {
    pub anchor_title: String,
    pub anchor_imdb_id: String,
    pub movies: Vec<MovieItem>,
    pub shows: Vec<ShowItem>,
}

pub(crate) fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn kind_of(k: MediaKind) -> ContentKind {
    match k {
        MediaKind::Movie => ContentKind::Movie,
        MediaKind::Show => ContentKind::Show,
    }
}

/// Merges everything the store knows about the user's real watch/favorite
/// activity into one entry per title. Details-page views are intentionally
/// excluded so casual browsing never shapes recommendations. Everything counts,
/// however it got into the library (toggled here or synced from an account).
fn merge_history(
    favorites: Vec<StoredMedia>,
    watched: Vec<StoredMedia>,
    episode_keys: Vec<String>,
    episode_dates: BTreeMap<String, i64>,
    progress: Vec<WatchProgress>,
) -> Vec<HistoryEntry> {
    let mut by_id: HashMap<String, HistoryEntry> = HashMap::new();

    fn slot<'a>(
        map: &'a mut HashMap<String, HistoryEntry>,
        id: &str,
        kind: ContentKind,
        title: &str,
    ) -> &'a mut HistoryEntry {
        let e = map.entry(id.to_owned()).or_insert_with(|| HistoryEntry {
            imdb_id: id.to_owned(),
            kind,
            title: String::new(),
            signals: Signals::default(),
        });
        if e.title.is_empty() && !title.trim().is_empty() {
            e.title = title.trim().to_owned();
        }
        e
    }

    for m in favorites {
        let e = slot(&mut by_id, &m.imdb_id, kind_of(m.kind), &m.title);
        e.signals.favorite = true;
        e.signals.last_activity = e.signals.last_activity.max(m.added_at);
    }
    for m in watched {
        let e = slot(&mut by_id, &m.imdb_id, kind_of(m.kind), &m.title);
        e.signals.watched = true;
        e.signals.last_activity = e.signals.last_activity.max(m.added_at);
    }
    for p in progress {
        #[allow(clippy::cast_possible_truncation)]
        let f = p.fraction() as f32;
        let e = slot(
            &mut by_id,
            &p.media.imdb_id,
            kind_of(p.media.kind),
            &p.media.title,
        );
        e.signals.progress = Some(e.signals.progress.map_or(f, |old| old.max(f)));
        e.signals.last_activity = e.signals.last_activity.max(p.updated_at);
    }
    for key in episode_keys {
        if let Some((show_id, _, _)) = parse_episode_watched_key(&key) {
            let e = slot(&mut by_id, &show_id, ContentKind::Show, "");
            e.kind = ContentKind::Show;
            e.signals.episodes_watched = e.signals.episodes_watched.saturating_add(1);
            if let Some(&ts) = episode_dates.get(&key) {
                e.signals.last_activity = e.signals.last_activity.max(ts);
            }
        }
    }
    by_id.into_values().collect()
}

pub(crate) fn history() -> Result<Vec<HistoryEntry>> {
    let store = state()?.store.clone();
    let mut entries = merge_history(
        store.list_favorites(),
        store.list_watched(),
        store.list_watched_episodes(None),
        store.list_watched_episode_dates(),
        store.list_all_progress(),
    );
    apply_hidden(&mut entries, store.hidden_recommendations());
    Ok(entries)
}

// Suppress positive signals without editing the library or asking the catalog
// for metadata on hidden titles. An ID alone is enough for the global seen set.
fn apply_hidden(entries: &mut Vec<HistoryEntry>, ids: Vec<String>) {
    if ids.is_empty() {
        return;
    }
    let mut hidden: std::collections::HashSet<_> = ids.into_iter().collect();
    for e in entries.iter_mut() {
        if hidden.remove(&e.imdb_id) {
            e.signals.seen_only = true;
        }
    }
    entries.extend(hidden.into_iter().map(|imdb_id| HistoryEntry {
        imdb_id,
        kind: ContentKind::Movie,
        title: String::new(),
        signals: Signals {
            seen_only: true,
            ..Default::default()
        },
    }));
}

/// Local recommendation exclusions, including titles outside the library.
#[flutter_rust_bridge::frb(sync)]
pub fn hidden_recommendations() -> Result<Vec<String>> {
    Ok(state()?.store.hidden_recommendations())
}

/// Updates local recommendation feedback without changing watch history.
pub async fn set_recommendation_hidden(imdb_id: String, hidden: bool) -> Result<()> {
    let store = state()?.store.clone();
    state()?
        .runtime
        .spawn_blocking(move || store.set_recommendation_hidden(&imdb_id, hidden))
        .await??;
    Ok(())
}

/// Returns whether there is any positive activity (favorites, watched
/// titles/episodes, or >= 10 % playback progress) to personalize from.
#[flutter_rust_bridge::frb(sync)]
pub fn has_recommendation_history() -> Result<bool> {
    Ok(state()?.store.has_recommendation_history())
}

/// Batch of personal cards genuinely visible or explicitly opened on Home.
pub async fn record_pick_activity(shown: Vec<String>, opened: Vec<String>) -> Result<()> {
    let st = state()?;
    let store = st.store.clone();
    let day = now_unix().div_euclid(86400);
    st.runtime
        .spawn_blocking(move || store.record_picks(day, &shown, &opened))
        .await??;
    Ok(())
}

/// Forces the personal picks to be worked out again from scratch: drops the
/// recommender's cached title profiles and lists. Nothing in the library is
/// changed or ignored.
pub async fn reset_recommendations() -> Result<()> {
    let st = state()?;
    let store = st.store.clone();
    st.runtime
        .spawn_blocking(move || store.clear_pick_activity())
        .await??;
    st.recommender.clear_cache();
    Ok(())
}

fn movies_only(titles: Vec<Title>) -> Vec<MovieItem> {
    titles
        .into_iter()
        .filter_map(|t| match t {
            Title::Movie(m) => Some(m.into()),
            Title::Show(_) => None,
        })
        .collect()
}

/// "New Releases": popular movies released in the last ~5 months, freshest hits first.
pub async fn new_release_movies() -> Result<Vec<MovieItem>> {
    let catalog = state()?.catalog.clone();
    run(async move {
        let titles = catalog
            .new_releases(ContentKind::Movie, now_unix(), RAIL_LIMIT)
            .await;
        Ok(movies_only(titles))
    })
    .await
}

/// "Top Rated on IMDb": well-voted classics ordered by their real IMDb rating.
pub async fn top_rated_movies() -> Result<Vec<MovieItem>> {
    let catalog = state()?.catalog.clone();
    run(async move {
        let movies = catalog.top_rated_movies(now_unix(), 30).await;
        Ok(movies.into_iter().map(MovieItem::from).collect())
    })
    .await
}

/// Personal movie picks learned from this user's favorites, watched titles,
/// and playback progress. Empty until there is positive history.
pub async fn recommended_movies() -> Result<Vec<RecommendedMovie>> {
    let st = state()?;
    let rec = st.recommender.clone();
    let history = history()?;
    let now = now_unix();
    let activity = st.store.pick_activity(now.div_euclid(86400));
    run(async move {
        let picks = rec
            .for_you_with_activity(ContentKind::Movie, &history, now, PICKS_LIMIT, activity)
            .await;
        Ok(picks
            .into_iter()
            .filter_map(|p| match p.title {
                Title::Movie(m) => Some(RecommendedMovie {
                    movie: m.into(),
                    reason: p.reason.label(),
                    reason_kind: reason_kind(&p.reason).into(),
                    reason_values: reason_values(p.reason),
                }),
                Title::Show(_) => None,
            })
            .collect())
    })
    .await
}

/// Personal series picks (same learned taste; movies count a little too).
pub async fn recommended_shows() -> Result<Vec<RecommendedShow>> {
    let st = state()?;
    let rec = st.recommender.clone();
    let history = history()?;
    let now = now_unix();
    let activity = st.store.pick_activity(now.div_euclid(86400));
    run(async move {
        let picks = rec
            .for_you_with_activity(ContentKind::Show, &history, now, PICKS_LIMIT, activity)
            .await;
        Ok(picks
            .into_iter()
            .filter_map(|p| match p.title {
                Title::Show(s) => Some(RecommendedShow {
                    show: s.into(),
                    reason: p.reason.label(),
                    reason_kind: reason_kind(&p.reason).into(),
                    reason_values: reason_values(p.reason),
                }),
                Title::Movie(_) => None,
            })
            .collect())
    })
    .await
}

/// "Because you watched X": titles like the user's most engaging recent title.
pub async fn because_you_watched() -> Result<Option<BecauseYouWatchedRail>> {
    let st = state()?;
    let rec = st.recommender.clone();
    let history = history()?;
    run(async move {
        let Some(rail) = rec
            .because_you_watched(&history, now_unix(), RAIL_LIMIT)
            .await
        else {
            return Ok(None);
        };
        let mut movies = Vec::new();
        let mut shows = Vec::new();
        for t in rail.titles {
            match t {
                Title::Movie(m) => movies.push(m.into()),
                Title::Show(s) => shows.push(s.into()),
            }
        }
        Ok(Some(BecauseYouWatchedRail {
            anchor_title: rail.anchor_title,
            anchor_imdb_id: rail.anchor_imdb_id,
            movies,
            shows,
        }))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_recommend::engagement;

    #[test]
    fn home_rows_read_finished_and_hidden_titles() {
        let now = 1_800_000_000;
        let mut watched = HistoryEntry {
            imdb_id: "tt0000001".into(),
            kind: ContentKind::Movie,
            title: String::new(),
            signals: Signals {
                watched: true,
                last_activity: now - 86_400,
                ..Signals::default()
            },
        };
        let almost = HistoryEntry {
            imdb_id: "tt0000002".into(),
            signals: Signals {
                progress: Some(0.95),
                ..Signals::default()
            },
            ..watched.clone()
        };
        let started = HistoryEntry {
            imdb_id: "tt0000003".into(),
            signals: Signals {
                progress: Some(0.3),
                ..Signals::default()
            },
            ..watched.clone()
        };
        let t = taste_titles(&[watched.clone(), almost, started], now);
        assert_eq!(
            t.iter().map(|t| t.finished).collect::<Vec<_>>(),
            [true, true, false]
        );
        assert!(t[0].weight > 0.0);
        // "Not interested" never counts as taste or as finished.
        watched.signals.seen_only = true;
        let t = taste_titles(&[watched], now);
        assert!(!t[0].finished);
        assert!(t[0].weight.abs() < f32::EPSILON);
    }

    fn media(id: &str, kind: MediaKind, at: i64) -> StoredMedia {
        StoredMedia {
            imdb_id: id.into(),
            kind,
            title: format!("Title {id}"),
            year: None,
            num_seasons: 0,
            rating: None,
            poster: None,
            fanart: None,
            added_at: at,
        }
    }

    #[test]
    fn feedback_suppresses_existing_anchors_and_unseen_titles() {
        let mut entries = vec![HistoryEntry {
            imdb_id: "tt1".into(),
            kind: ContentKind::Show,
            title: "Show".into(),
            signals: Signals {
                watched: true,
                ..Default::default()
            },
        }];
        apply_hidden(&mut entries, vec!["tt1".into(), "tt2".into()]);
        assert_eq!(entries.len(), 2);
        assert!(entries
            .iter()
            .all(|e| e.signals.is_seen() && e.signals.like_origin().is_none()));
    }

    #[test]
    fn merge_history_combines_every_signal_and_episode_dates() {
        let progress = WatchProgress {
            key: "tt1#abc".into(),
            media: media("tt1", MediaKind::Movie, 0),
            season: None,
            episode: None,
            info_hash: None,
            magnet: None,
            file_index: None,
            source_label: None,
            position_secs: 30,
            duration_secs: 100,
            updated_at: 500,
        };
        let mut ep_dates = BTreeMap::new();
        ep_dates.insert("tt9:S02E05".into(), 900);
        let mut merged = merge_history(
            vec![media("tt1", MediaKind::Movie, 100)],
            vec![
                media("tt1", MediaKind::Movie, 200),
                media("tt2", MediaKind::Show, 300),
            ],
            vec![
                "tt2:S01E01".into(),
                "tt2:S01E02".into(),
                "tt9:S02E05".into(),
            ],
            ep_dates,
            vec![progress],
        );
        merged.sort_by(|a, b| a.imdb_id.cmp(&b.imdb_id));
        let ids: Vec<&str> = merged.iter().map(|e| e.imdb_id.as_str()).collect();
        assert_eq!(ids, ["tt1", "tt2", "tt9"]);
        assert!(merged[0].signals.favorite && merged[0].signals.watched);
        assert_eq!(merged[0].signals.last_activity, 500);
        assert!((merged[0].signals.progress.unwrap_or(0.0) - 0.3).abs() < 1e-6);
        assert_eq!(merged[1].signals.episodes_watched, 2);
        assert_eq!(merged[2].kind, ContentKind::Show);
        assert_eq!(merged[2].signals.last_activity, 900);
    }

    #[test]
    fn merge_history_counts_old_and_synced_history_in_full() {
        // A Trakt import a while ago: all of it shapes taste, none is "seen only".
        let mut ep_dates = BTreeMap::new();
        ep_dates.insert("tt_old_show:S01E01".into(), 400);
        let merged = merge_history(
            vec![media("tt_old_fav", MediaKind::Movie, 300)],
            vec![media("tt_old_watched", MediaKind::Movie, 500)],
            vec!["tt_old_show:S01E01".into(), "tt_legacy_show:S01E01".into()],
            ep_dates,
            vec![],
        );
        let by_id: HashMap<&str, &HistoryEntry> =
            merged.iter().map(|e| (e.imdb_id.as_str(), e)).collect();
        assert!(by_id["tt_old_fav"].signals.favorite);
        for id in [
            "tt_old_fav",
            "tt_old_watched",
            "tt_old_show",
            "tt_legacy_show",
        ] {
            assert!(!by_id[id].signals.seen_only, "{id}");
            assert!(engagement(&by_id[id].signals, 1500) > 0.5, "{id}");
        }
    }
}
