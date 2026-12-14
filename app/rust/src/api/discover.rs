//! Home discovery rails: "New Releases", "Top Rated on IMDb", and the personal
//! picks learned on-device from this user's own activity (`phoenix-recommend`).

use super::app::{run, state};
use super::types::{MovieItem, ShowItem};
use anyhow::Result;
use phoenix_catalog::Title;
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
        Reason::Genres(g) => g,
    }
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
/// excluded so casual browsing never shapes recommendations.
///
/// When `reset_at` is set, only signals recorded strictly after `reset_at`
/// feed the taste profile; pre-reset watched titles stay marked `seen_only` so
/// already-watched items are not recommended back.
fn merge_history(
    favorites: Vec<StoredMedia>,
    watched: Vec<StoredMedia>,
    episode_keys: Vec<String>,
    episode_dates: BTreeMap<String, i64>,
    progress: Vec<WatchProgress>,
    reset_at: Option<i64>,
) -> Vec<HistoryEntry> {
    let after_reset = |ts: i64| reset_at.is_none_or(|r| ts > r);
    let mut by_id: HashMap<String, HistoryEntry> = HashMap::new();
    let mut pre_reset_seen: HashMap<String, ContentKind> = HashMap::new();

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
        if after_reset(m.added_at) {
            let e = slot(&mut by_id, &m.imdb_id, kind_of(m.kind), &m.title);
            e.signals.favorite = true;
            e.signals.last_activity = e.signals.last_activity.max(m.added_at);
        }
    }
    for m in watched {
        let kind = kind_of(m.kind);
        if after_reset(m.added_at) {
            let e = slot(&mut by_id, &m.imdb_id, kind, &m.title);
            e.signals.watched = true;
            e.signals.last_activity = e.signals.last_activity.max(m.added_at);
        } else {
            pre_reset_seen.entry(m.imdb_id).or_insert(kind);
        }
    }
    for p in progress {
        let kind = kind_of(p.media.kind);
        #[allow(clippy::cast_possible_truncation)]
        let f = p.fraction() as f32;
        if after_reset(p.updated_at) {
            let e = slot(&mut by_id, &p.media.imdb_id, kind, &p.media.title);
            e.signals.progress = Some(e.signals.progress.map_or(f, |old| old.max(f)));
            e.signals.last_activity = e.signals.last_activity.max(p.updated_at);
        } else if f >= 0.10 {
            pre_reset_seen.entry(p.media.imdb_id).or_insert(kind);
        }
    }
    for key in episode_keys {
        if let Some((show_id, _, _)) = parse_episode_watched_key(&key) {
            let ep_ts = episode_dates.get(&key).copied();
            let active = match reset_at {
                None => true,
                Some(r) => ep_ts.is_some_and(|ts| ts > r),
            };
            if active {
                let e = slot(&mut by_id, &show_id, ContentKind::Show, "");
                e.kind = ContentKind::Show;
                e.signals.episodes_watched = e.signals.episodes_watched.saturating_add(1);
                if let Some(ts) = ep_ts {
                    e.signals.last_activity = e.signals.last_activity.max(ts);
                }
            } else {
                pre_reset_seen.entry(show_id).or_insert(ContentKind::Show);
            }
        }
    }
    for (id, kind) in pre_reset_seen {
        by_id.entry(id.clone()).or_insert_with(|| HistoryEntry {
            imdb_id: id,
            kind,
            title: String::new(),
            signals: Signals {
                seen_only: true,
                ..Signals::default()
            },
        });
    }
    by_id.into_values().collect()
}

fn history() -> Result<Vec<HistoryEntry>> {
    let store = state()?.store.clone();
    Ok(merge_history(
        store.list_favorites(),
        store.list_watched(),
        store.list_watched_episodes(None),
        store.list_watched_episode_dates(),
        store.list_all_progress(),
        store.recommendations_reset_at(),
    ))
}

/// Returns whether there is any post-reset positive activity (favorites,
/// watched titles/episodes, or >= 10 % playback progress) to personalize from.
#[flutter_rust_bridge::frb(sync)]
pub fn has_recommendation_history() -> Result<bool> {
    Ok(state()?.store.has_recommendation_history())
}

/// Resets the personal recommendation algorithm to zero and clears cached
/// recommendation profiles, without removing Favorites, Watched, or Continue Watching.
#[flutter_rust_bridge::frb(sync)]
pub fn reset_recommendations() -> Result<()> {
    let st = state()?;
    st.store.reset_recommendations()?;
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
/// and playback progress. Empty until there is positive post-reset history.
pub async fn recommended_movies() -> Result<Vec<RecommendedMovie>> {
    let st = state()?;
    let rec = st.recommender.clone();
    let history = history()?;
    run(async move {
        let picks = rec
            .for_you(ContentKind::Movie, &history, now_unix(), PICKS_LIMIT)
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
    run(async move {
        let picks = rec
            .for_you(ContentKind::Show, &history, now_unix(), PICKS_LIMIT)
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
            None,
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
    fn merge_history_respects_reset_cutoff_while_preserving_seen_only_watched() {
        let mut ep_dates = BTreeMap::new();
        ep_dates.insert("tt_old_show:S01E01".into(), 400);
        ep_dates.insert("tt_new_show:S01E01".into(), 1200);
        let merged = merge_history(
            vec![
                media("tt_old_fav", MediaKind::Movie, 300),
                media("tt_new_fav", MediaKind::Movie, 1100),
            ],
            vec![media("tt_old_watched", MediaKind::Movie, 500)],
            vec![
                "tt_old_show:S01E01".into(),
                "tt_legacy_show:S01E01".into(),
                "tt_new_show:S01E01".into(),
            ],
            ep_dates,
            vec![],
            Some(1000),
        );
        let by_id: HashMap<&str, &HistoryEntry> =
            merged.iter().map(|e| (e.imdb_id.as_str(), e)).collect();
        // Pre-reset favorite is ignored completely.
        assert!(!by_id.contains_key("tt_old_fav"));
        // Pre-reset watched items stay seen_only (0 engagement, still excluded from picks).
        assert!(by_id["tt_old_watched"].signals.seen_only);
        assert!(by_id["tt_old_show"].signals.seen_only);
        assert!(by_id["tt_legacy_show"].signals.seen_only);
        assert_eq!(engagement(&by_id["tt_old_watched"].signals, 1500), 0.0);
        // Post-reset items drive recommendations normally.
        assert!(by_id["tt_new_fav"].signals.favorite);
        assert!(!by_id["tt_new_fav"].signals.seen_only);
        assert_eq!(by_id["tt_new_show"].signals.episodes_watched, 1);
        assert_eq!(by_id["tt_new_show"].signals.last_activity, 1200);
        assert!(engagement(&by_id["tt_new_show"].signals, 1500) > 1.0);
    }
}
