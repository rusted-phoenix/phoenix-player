//! Home discovery rails: "New Releases", "Top Rated on IMDb", and the personal
//! picks learned on-device from this user's own activity (`phoenix-recommend`).

use super::app::{run, state};
use super::types::{MovieItem, ShowItem};
use anyhow::Result;
use phoenix_catalog::Title;
use phoenix_core::ContentKind;
use phoenix_recommend::{HistoryEntry, Reason, Signals};
use phoenix_store::{
    parse_episode_watched_key, AppStore, MediaKind, StoredMedia, TitleView, WatchProgress,
};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// How many titles each Home rail shows.
const RAIL_LIMIT: usize = 20;

/// A personal movie pick and why it was picked ("Because you watched Dune").
#[derive(Debug, Clone)]
pub struct RecommendedMovie {
    pub movie: MovieItem,
    /// English label (kept for logs / old callers); the UI translates [`Self::reason_kind`].
    pub reason: String,
    /// `because_you_watched`, `from`, `starring` or `genres`.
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
    /// `because_you_watched`, `from`, `starring` or `genres`.
    pub reason_kind: String,
    /// Title, person, or the genres (English names) behind the reason.
    pub reason_values: Vec<String>,
}

/// Stable id of a pick reason for the UI's translations.
fn reason_kind(r: &Reason) -> &'static str {
    match r {
        Reason::BecauseYouWatched(_) => "because_you_watched",
        Reason::From(_) => "from",
        Reason::Starring(_) => "starring",
        Reason::Genres(_) => "genres",
    }
}

/// The names a pick reason refers to.
fn reason_values(r: Reason) -> Vec<String> {
    match r {
        Reason::BecauseYouWatched(v) | Reason::From(v) | Reason::Starring(v) => vec![v],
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

fn now_unix() -> i64 {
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

/// Merges everything the store knows about the user into one entry per title.
fn merge_history(
    favorites: Vec<StoredMedia>,
    watched: Vec<StoredMedia>,
    episode_keys: Vec<String>,
    progress: Vec<WatchProgress>,
    views: Vec<TitleView>,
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
        let e = slot(
            &mut by_id,
            &p.media.imdb_id,
            kind_of(p.media.kind),
            &p.media.title,
        );
        #[allow(clippy::cast_possible_truncation)]
        let f = p.fraction() as f32;
        e.signals.progress = Some(e.signals.progress.map_or(f, |old| old.max(f)));
        e.signals.last_activity = e.signals.last_activity.max(p.updated_at);
    }
    for v in views {
        let e = slot(
            &mut by_id,
            &v.media.imdb_id,
            kind_of(v.media.kind),
            &v.media.title,
        );
        e.signals.views = e.signals.views.saturating_add(v.count);
        e.signals.last_activity = e.signals.last_activity.max(v.last_at);
    }
    for key in episode_keys {
        if let Some((show_id, _, _)) = parse_episode_watched_key(&key) {
            let e = slot(&mut by_id, &show_id, ContentKind::Show, "");
            e.kind = ContentKind::Show;
            e.signals.episodes_watched = e.signals.episodes_watched.saturating_add(1);
        }
    }
    by_id.into_values().collect()
}

fn history() -> Result<Vec<HistoryEntry>> {
    let store = state()?.store.clone();
    Ok(merge_history(
        store.list_favorites(),
        store.list_watched(),
        store.list_watched_episodes(None),
        store.list_all_progress(),
        store.list_title_views(),
    ))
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
/// playback progress and details views. Empty until there is some history.
pub async fn recommended_movies() -> Result<Vec<RecommendedMovie>> {
    let st = state()?;
    let rec = st.recommender.clone();
    let history = history()?;
    run(async move {
        let picks = rec
            .for_you(ContentKind::Movie, &history, now_unix(), RAIL_LIMIT)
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
            .for_you(ContentKind::Show, &history, now_unix(), RAIL_LIMIT)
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
    fn merge_history_combines_every_signal_per_title() {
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
        let views = vec![TitleView {
            media: media("tt3", MediaKind::Movie, 0),
            count: 3,
            last_at: 700,
        }];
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
            vec![progress],
            views,
        );
        merged.sort_by(|a, b| a.imdb_id.cmp(&b.imdb_id));
        let ids: Vec<&str> = merged.iter().map(|e| e.imdb_id.as_str()).collect();
        assert_eq!(ids, ["tt1", "tt2", "tt3", "tt9"]);
        let movie = &merged[0];
        assert!(movie.signals.favorite && movie.signals.watched);
        assert_eq!(movie.signals.last_activity, 500);
        assert!((movie.signals.progress.unwrap_or(0.0) - 0.3).abs() < 1e-6);
        assert_eq!(merged[1].signals.episodes_watched, 2);
        assert_eq!(merged[2].signals.views, 3);
        // Episodes-only show with no snapshot: kind known, title filled later from the catalog.
        assert_eq!(merged[3].kind, ContentKind::Show);
        assert!(merged[3].title.is_empty());
    }
}
