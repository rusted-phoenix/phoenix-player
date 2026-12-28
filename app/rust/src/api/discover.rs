//! Home discovery rails: "New Releases", "Top Rated on IMDb", and the personal
//! picks learned on-device from this user's own activity (`phoenix-recommend`).

use super::app::{run, state};
use super::catalog::movie_items;
use super::types::{MovieItem, ShowItem};
use anyhow::{bail, Result};
use phoenix_catalog::new_episodes::{new_episode, NewEpisode, ShowProgress, FOLLOW_WINDOW_SECS};
#[cfg(test)]
use phoenix_catalog::TasteTitle;
use phoenix_catalog::{CatalogClient, KnownReleases, Title};
use phoenix_core::{ContentKind, ShowSummary};
use phoenix_recommend::{HistoryEntry, Reason, Signals};
use phoenix_store::{parse_episode_watched_key, AppStore, MediaKind, StoredMedia, WatchProgress};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// How many titles each Home rail shows.
const RAIL_LIMIT: usize = 20;
/// How many personal picks (movies, series) Home shows: ten more than the other
/// rails. They come from the same candidates, so this costs no extra requests,
/// only ~0.5 ms more ranking.
const PICKS_LIMIT: usize = RAIL_LIMIT + 10;

/// Works out a Home row. One that is empty because requests for it got no answer is an
/// error: Home then keeps what it shows and asks again soon.
async fn row<T>(catalog: &CatalogClient, load: impl Future<Output = Vec<T>>) -> Result<Vec<T>> {
    let unanswered = catalog.unanswered();
    let row = load.await;
    if row.is_empty() && catalog.unanswered() != unanswered {
        bail!("the metadata source does not answer");
    }
    Ok(row)
}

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
pub(crate) fn reason_kind(r: &Reason) -> &'static str {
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
pub(crate) fn reason_values(r: Reason) -> Vec<String> {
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

/// The user's history as the TMDB Home rows read it (ADR 0055).
#[cfg(test)]
fn taste_titles(history: &[HistoryEntry], now: i64) -> Vec<TasteTitle> {
    history
        .iter()
        .map(|e| TasteTitle {
            imdb_id: e.imdb_id.clone(),
            kind: e.kind,
            finished: !e.signals.seen_only
                && (e.signals.watched
                    || (e.kind == ContentKind::Movie
                        && e.signals.progress.is_some_and(|f| f >= 0.9))),
            weight: phoenix_recommend::engagement(&e.signals, now).max(0.0),
            last_activity: e.signals.positive_activity_at(),
        })
        .collect()
}

/// A Home "Hidden gems" movie card with an optional truthful personal reason.
/// Cold-start and general fallback gems leave `reason_kind` as `None`.
#[derive(Debug, Clone)]
pub struct HiddenGemItem {
    pub movie: MovieItem,
    /// English fallback label (empty when `reason_kind` is `None`).
    pub reason: String,
    /// Structured reason id (`because_you_watched`, `from`, `theme`, …), or
    /// `None` when the gem is a general non-personalized pick.
    pub reason_kind: Option<String>,
    /// Title, person, theme key, or genres behind the reason.
    pub reason_values: Vec<String>,
}

/// Home "Hidden gems" (TMDB mode; empty in Legacy mode): reuses the shared
/// recommender history/preferences snapshot, rotates deterministically over up
/// to 14 full pages, ranks with the shared scorer, carries truthful personal
/// reasons when evidence exists, and softly deprioritizes titles in Top Picks.
pub async fn hidden_gem_movies() -> Result<Vec<HiddenGemItem>> {
    let st = state()?;
    let (catalog, rec) = (st.catalog.clone(), st.recommender.clone());
    let history = history()?;
    let now = now_unix();
    let settings = super::recommendations::engine_settings(
        &st.store.recommendation_preferences(),
        ContentKind::Movie,
    );
    let soft_avoid = rec.cached_top_pick_ids(ContentKind::Movie);
    run(async move {
        let gems = rec.hidden_gems(&history, now, RAIL_LIMIT, &settings, &soft_avoid);
        let gems = row(&catalog, gems).await?;
        let releases = catalog.releases();
        Ok(gems
            .into_iter()
            .map(|g| match g.reason {
                Some(r) => HiddenGemItem {
                    movie: MovieItem::new(g.movie, &releases),
                    reason: r.label(),
                    reason_kind: Some(reason_kind(&r).to_owned()),
                    reason_values: reason_values(r),
                },
                None => HiddenGemItem {
                    movie: MovieItem::new(g.movie, &releases),
                    reason: String::new(),
                    reason_kind: None,
                    reason_values: Vec::new(),
                },
            })
            .collect())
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
    play_counts: BTreeMap<String, u16>,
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
        e.signals.favorite_at = Some(
            e.signals
                .favorite_at
                .map_or(m.added_at, |a| a.max(m.added_at)),
        );
    }
    for m in watched {
        let e = slot(&mut by_id, &m.imdb_id, kind_of(m.kind), &m.title);
        e.signals.watched = true;
        e.signals.watched_at = Some(
            e.signals
                .watched_at
                .map_or(m.added_at, |a| a.max(m.added_at)),
        );
        if m.kind == MediaKind::Movie {
            if let Some(&plays) = play_counts.get(&m.imdb_id) {
                e.signals.replays = e.signals.replays.max(u32::from(plays.saturating_sub(1)));
            }
        }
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
        let stronger = e.signals.progress.is_none_or(|old| f >= old);
        e.signals.progress = Some(e.signals.progress.map_or(f, |old| old.max(f)));
        if stronger || e.signals.progress_at.is_none() {
            e.signals.progress_at = Some(p.updated_at);
        }
    }
    for key in episode_keys {
        if let Some((show_id, _, _)) = parse_episode_watched_key(&key) {
            let e = slot(&mut by_id, &show_id, ContentKind::Show, "");
            e.kind = ContentKind::Show;
            e.signals.episodes_watched = e.signals.episodes_watched.saturating_add(1);
            let ep_ts = episode_dates.get(&key).copied().unwrap_or(0);
            e.signals.episodes_at = Some(e.signals.episodes_at.map_or(ep_ts, |a| a.max(ep_ts)));
            if let Some(&plays) = play_counts.get(&key) {
                e.signals.replays = e
                    .signals
                    .replays
                    .saturating_add(u32::from(plays.saturating_sub(1)));
            }
        }
    }
    for e in by_id.values_mut() {
        let pos = e.signals.positive_activity_at();
        e.signals.last_activity = if pos > 0 {
            pos
        } else if !e.signals.favorite && !e.signals.watched && e.signals.episodes_watched == 0 {
            e.signals.progress_at.unwrap_or(0)
        } else {
            0
        };
    }
    by_id.into_values().collect()
}

pub(crate) fn library_history_from(store: &(impl AppStore + ?Sized)) -> Vec<HistoryEntry> {
    merge_history(
        store.list_favorites(),
        store.list_watched(),
        store.list_watched_episodes(None),
        store.list_watched_episode_dates(),
        store.list_all_progress(),
        store.list_play_counts(),
    )
}

pub(crate) fn history() -> Result<Vec<HistoryEntry>> {
    let store = state()?.store.clone();
    let mut entries = library_history_from(store.as_ref());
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

/// Forgets which Top picks were seen or opened. The library, hidden titles,
/// preferences and everything looked up so far stay, so the picks are ranked
/// again without new lookups.
pub async fn forget_seen_picks() -> Result<()> {
    let st = state()?;
    let store = st.store.clone();
    st.runtime
        .spawn_blocking(move || store.clear_pick_activity())
        .await??;
    // Open previews were ranked with what is forgotten now.
    crate::previews::clear();
    Ok(())
}

/// Resolves once more of the user's library has been looked up than at
/// `known_revision` (0 at start) and returns the new value. Picks and previews
/// worked out again then learn from more titles.
pub async fn wait_library_learned(known_revision: u64) -> Result<u64> {
    let rec = state()?.recommender.clone();
    run(async move {
        while rec.library_revision() == known_revision {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
        Ok(rec.library_revision())
    })
    .await
}

/// How far a big first lookup of the user's library is, for the line next to
/// Top picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LibraryProgress {
    /// Titles the picks can learn from by now.
    pub known: u32,
    /// `known` plus the titles the metadata source doesn't have.
    pub checked: u32,
    /// Library titles that can shape the picks.
    pub total: u32,
}

/// Resolves once the progress differs from `seen` (`None` at start) and
/// returns it. `None` means there is nothing to show: no big lookup is running
/// or the source doesn't answer.
pub async fn wait_library_progress(
    seen: Option<LibraryProgress>,
) -> Result<Option<LibraryProgress>> {
    let rec = state()?.recommender.clone();
    let pause = std::time::Duration::from_millis(if seen.is_some() { 400 } else { 1_000 });
    run(async move {
        loop {
            let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
            let now = rec.library_progress().map(|p| LibraryProgress {
                known: count(p.known),
                checked: count(p.checked),
                total: count(p.total),
            });
            if now != seen {
                return Ok(now);
            }
            tokio::time::sleep(pause).await;
        }
    })
    .await
}

fn movies_only(titles: Vec<Title>, releases: &KnownReleases) -> Vec<MovieItem> {
    titles
        .into_iter()
        .filter_map(|t| match t {
            Title::Movie(m) => Some(MovieItem::new(m, releases)),
            Title::Show(_) => None,
        })
        .collect()
}

/// "New Releases": popular movies released in the last ~5 months, freshest hits first.
pub async fn new_release_movies() -> Result<Vec<MovieItem>> {
    let catalog = state()?.catalog.clone();
    run(async move {
        let titles = catalog.new_releases(ContentKind::Movie, now_unix(), RAIL_LIMIT);
        let titles = row(&catalog, titles).await?;
        Ok(movies_only(titles, &catalog.releases()))
    })
    .await
}

/// "Top Rated on IMDb": well-voted classics ordered by their real IMDb rating.
pub async fn top_rated_movies() -> Result<Vec<MovieItem>> {
    let catalog = state()?.catalog.clone();
    run(async move {
        let movies = row(&catalog, catalog.top_rated_movies(now_unix(), 30)).await?;
        Ok(movie_items(movies, &catalog.releases()))
    })
    .await
}

/// Personal movie picks learned from this user's favorites, watched titles,
/// and playback progress. Empty until there is positive history.
pub async fn recommended_movies() -> Result<Vec<RecommendedMovie>> {
    let st = state()?;
    let (catalog, rec) = (st.catalog.clone(), st.recommender.clone());
    let history = history()?;
    let now = now_unix();
    let activity = st.store.pick_activity(now.div_euclid(86400));
    let settings = super::recommendations::engine_settings(
        &st.store.recommendation_preferences(),
        ContentKind::Movie,
    );
    run(async move {
        let picks = rec.for_you_with_settings(
            ContentKind::Movie,
            &history,
            now,
            PICKS_LIMIT,
            activity,
            &settings,
        );
        let picks = row(&catalog, picks).await?;
        let releases = catalog.releases();
        Ok(picks
            .into_iter()
            .filter_map(|p| match p.title {
                Title::Movie(m) => Some(RecommendedMovie {
                    movie: MovieItem::new(m, &releases),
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
    let (catalog, rec) = (st.catalog.clone(), st.recommender.clone());
    let history = history()?;
    let now = now_unix();
    let activity = st.store.pick_activity(now.div_euclid(86400));
    let settings = super::recommendations::engine_settings(
        &st.store.recommendation_preferences(),
        ContentKind::Show,
    );
    run(async move {
        let picks = rec.for_you_with_settings(
            ContentKind::Show,
            &history,
            now,
            PICKS_LIMIT,
            activity,
            &settings,
        );
        Ok(row(&catalog, picks)
            .await?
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
    let (catalog, rec) = (st.catalog.clone(), st.recommender.clone());
    let history = history()?;
    let hide_anime = st.store.recommendation_preferences().hide_anime;
    run(async move {
        let Some(rail) = rec
            .because_you_watched_with_settings(&history, now_unix(), RAIL_LIMIT, hide_anime)
            .await
        else {
            return Ok(None);
        };
        let releases = catalog.releases();
        let mut movies = Vec::new();
        let mut shows = Vec::new();
        for t in rail.titles {
            match t {
                Title::Movie(m) => movies.push(MovieItem::new(m, &releases)),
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

/// How many followed shows "New episodes" fetches at once, across all runs.
const NEW_EPISODES_FETCHES: usize = 4;

/// The one limit every "New episodes" run shares, so overlapping runs (rapid
/// library changes during a cold load) never put more requests in flight.
fn new_episodes_permits() -> Arc<tokio::sync::Semaphore> {
    static PERMITS: std::sync::OnceLock<Arc<tokio::sync::Semaphore>> = std::sync::OnceLock::new();
    PERMITS
        .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(NEW_EPISODES_FETCHES)))
        .clone()
}

/// A card in the Home "New episodes" row: the next episode to watch of a
/// followed show, or the season premiere of a favorite not started yet.
#[derive(Debug, Clone)]
pub struct NewEpisodeItem {
    pub show: ShowItem,
    pub season: u32,
    pub episode: u32,
    pub episode_title: String,
    pub thumbnail: Option<String>,
    pub first_aired: Option<i64>,
    /// Out, unwatched episodes after this one.
    pub more_count: u32,
    /// A season premiere of a show not started yet.
    pub premiere: bool,
}

/// The Home "New episodes" row.
#[derive(Debug, Clone)]
pub struct NewEpisodes {
    pub items: Vec<NewEpisodeItem>,
    /// Whether every followed show answered. Otherwise the row may lack some,
    /// and Home asks again soon.
    pub complete: bool,
}

/// A show "New episodes" looks at, with what the user has done with it.
#[derive(Debug, Clone)]
struct Followed {
    imdb_id: String,
    /// Title and artwork saved in the library, when there are any.
    snapshot: Option<StoredMedia>,
    progress: ShowProgress,
}

/// Favorite shows, plus shows with an episode watched or played in the last
/// [`FOLLOW_WINDOW_SECS`], minus `hidden`; in IMDb id order.
fn followed_shows(
    favorites: &[StoredMedia],
    episode_dates: &BTreeMap<String, i64>,
    watched_episodes: &[String],
    progress: &[WatchProgress],
    hidden: &HashSet<String>,
    now: i64,
) -> Vec<Followed> {
    let since = now - FOLLOW_WINDOW_SECS;
    let mut snapshots: BTreeMap<String, Option<StoredMedia>> = BTreeMap::new();
    for f in favorites.iter().filter(|m| m.kind == MediaKind::Show) {
        snapshots.insert(f.imdb_id.clone(), Some(f.clone()));
    }
    for (key, &at) in episode_dates {
        if at < since {
            continue;
        }
        if let Some((id, _, _)) = parse_episode_watched_key(key) {
            snapshots.entry(id).or_insert(None);
        }
    }
    let mut newest_progress: Vec<&WatchProgress> = progress
        .iter()
        .filter(|p| p.media.kind == MediaKind::Show && p.season.is_some())
        .collect();
    newest_progress.sort_by_key(|p| std::cmp::Reverse(p.updated_at));
    for p in newest_progress.iter().filter(|p| p.updated_at >= since) {
        let snap = snapshots.entry(p.media.imdb_id.clone()).or_insert(None);
        if snap.is_none() {
            *snap = Some(p.media.clone());
        }
    }
    snapshots.retain(|id, _| !hidden.contains(id));

    let mut shows: BTreeMap<String, Followed> = snapshots
        .into_iter()
        .map(|(imdb_id, snapshot)| {
            let f = Followed {
                imdb_id: imdb_id.clone(),
                snapshot,
                progress: ShowProgress::default(),
            };
            (imdb_id, f)
        })
        .collect();
    for key in watched_episodes {
        let Some((id, s, e)) = parse_episode_watched_key(key) else {
            continue;
        };
        if let Some(f) = shows.get_mut(&id) {
            f.progress.watched.insert((s, e));
        }
    }
    for p in progress {
        let (Some(s), Some(e)) = (p.season, p.episode) else {
            continue;
        };
        if let Some(f) = shows.get_mut(&p.media.imdb_id) {
            f.progress.in_progress.insert((s, e));
        }
    }
    shows.into_values().collect()
}

/// The row's items: newest first, then by title; at most [`RAIL_LIMIT`].
/// Title and artwork come from the library when saved there (so they match
/// the rest of the app), else from the fetched catalog show.
fn card_items(cards: Vec<(Followed, ShowSummary, NewEpisode)>) -> Vec<NewEpisodeItem> {
    let mut items: Vec<(i64, NewEpisodeItem)> = cards
        .into_iter()
        .map(|(f, summary, card)| {
            let show = match f.snapshot {
                Some(m) => ShowItem {
                    imdb_id: m.imdb_id,
                    title: m.title,
                    year: m.year,
                    num_seasons: m.num_seasons,
                    rating: m.rating,
                    poster: m.poster,
                    fanart: m.fanart,
                    synopsis: summary.synopsis,
                },
                None => summary.into(),
            };
            let item = NewEpisodeItem {
                show,
                season: card.season,
                episode: card.episode,
                episode_title: card.title,
                thumbnail: card.thumbnail,
                first_aired: card.first_aired,
                more_count: card.more_count,
                premiere: card.premiere,
            };
            (card.came_out, item)
        })
        .collect();
    items.sort_by(|(a_at, a), (b_at, b)| {
        b_at.cmp(a_at).then_with(|| a.show.title.cmp(&b.show.title))
    });
    items.into_iter().take(RAIL_LIMIT).map(|(_, i)| i).collect()
}

/// Home "New episodes": followed shows with a newly aired episode to watch.
/// Fetches only each show's catalog episode list (cached), a few at a time;
/// a show that fails to load is left out and leaves the row incomplete.
pub async fn new_episodes() -> Result<NewEpisodes> {
    let st = state()?;
    let store = st.store.clone();
    let catalog = st.catalog.clone();
    let now = now_unix();
    let hidden: HashSet<String> = store.new_episodes_hidden().into_iter().collect();
    let followed = followed_shows(
        &store.list_favorites(),
        &store.list_watched_episode_dates(),
        &store.list_watched_episodes(None),
        &store.list_all_progress(),
        &hidden,
        now,
    );
    run(async move {
        let (cards, complete) = new_episode_cards(&catalog, followed, now).await;
        if cards.is_empty() && !complete {
            bail!("the metadata source does not answer");
        }
        Ok(NewEpisodes {
            items: card_items(cards),
            complete,
        })
    })
    .await
}

/// A card for each of these shows that has a new episode, and whether all of
/// them could be looked at.
async fn new_episode_cards(
    catalog: &Arc<CatalogClient>,
    followed: Vec<Followed>,
    now: i64,
) -> (Vec<(Followed, ShowSummary, NewEpisode)>, bool) {
    let permits = new_episodes_permits();
    let mut tasks = tokio::task::JoinSet::new();
    for f in followed {
        let catalog = catalog.clone();
        let permits = permits.clone();
        tasks.spawn(async move {
            let _permit = permits.acquire_owned().await;
            let show = match catalog.catalog_show(&f.imdb_id).await {
                Ok(show) => show,
                Err(e) => return (None, !e.is_no_answer() && !e.is_unreadable()),
            };
            let card = new_episode(&show.episodes, &f.progress, now);
            (card.map(|card| (f, show.summary, card)), true)
        });
    }
    let mut cards = Vec::new();
    let mut complete = true;
    while let Some(done) = tasks.join_next().await {
        if let Ok((card, answered)) = done {
            cards.extend(card);
            complete &= answered;
        }
    }
    (cards, complete)
}

/// Shows kept out of "New episodes" (local only, never synced).
#[flutter_rust_bridge::frb(sync)]
pub fn new_episodes_hidden() -> Result<Vec<String>> {
    Ok(state()?.store.new_episodes_hidden())
}

/// Keeps a show out of (or back in) "New episodes".
pub async fn set_new_episodes_hidden(imdb_id: String, hidden: bool) -> Result<()> {
    let store = state()?.store.clone();
    state()?
        .runtime
        .spawn_blocking(move || store.set_new_episodes_hidden(&imdb_id, hidden))
        .await??;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_recommend::engagement;

    /// A row that is empty because the network is gone isn't the same as one with nothing
    /// to show: Home keeps the first one and asks again.
    #[tokio::test]
    async fn a_row_that_got_no_answer_is_an_error_and_an_empty_one_is_not() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/3", server.local_addr().unwrap());
        let up = Arc::new(AtomicBool::new(false));
        let network = Arc::clone(&up);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = server.accept().await {
                let _ = socket.read(&mut [0u8; 4096]).await;
                if !network.load(Ordering::Relaxed) {
                    continue;
                }
                let page = r#"{"page":1,"total_pages":0,"total_results":0,"results":[]}"#;
                let size = page.len();
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {size}\r\nconnection: close\r\n\r\n"
                );
                let _ = socket.write_all(format!("{head}{page}").as_bytes()).await;
            }
        });
        let catalog = CatalogClient::with_tmdb_base("t", &base, None, false).unwrap();
        let releases = || catalog.new_releases(ContentKind::Movie, NE_NOW, RAIL_LIMIT);

        assert!(row(&catalog, releases()).await.is_err());
        up.store(true, Ordering::Relaxed);
        assert!(row(&catalog, releases()).await.unwrap().is_empty());
    }

    /// A series the source gave no answer for is missing in the row: Home has to know,
    /// to ask again. One the source doesn't have is not missing.
    #[tokio::test]
    async fn new_episodes_says_when_a_series_got_no_answer() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let up = Arc::new(AtomicBool::new(false));
        let all = Arc::clone(&up);
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = server.accept().await {
                let mut ask = [0u8; 4096];
                let n = socket.read(&mut ask).await.unwrap_or(0);
                let ask = String::from_utf8_lossy(&ask[..n]).into_owned();
                let id = |id: &str| ask.contains(id);
                let (status, body) = if id("tt0000003") {
                    ("404 Not Found", String::new())
                } else if id("tt0000002") && !all.load(Ordering::Relaxed) {
                    ("500 Internal Server Error", String::new())
                } else {
                    let id = if id("tt0000001") {
                        "tt0000001"
                    } else {
                        "tt0000002"
                    };
                    let episode = r#"{"season":1,"episode":1,"title":"One","released":"2027-01-10T00:00:00.000Z"}"#;
                    let show = format!(
                        r#"{{"meta":{{"id":"{id}","type":"series","name":"Show {id}","videos":[{episode}]}}}}"#
                    );
                    ("200 OK", show)
                };
                let size = body.len();
                let head = format!(
                    "HTTP/1.1 {status}\r\ncontent-length: {size}\r\nconnection: close\r\n\r\n"
                );
                let _ = socket.write_all(format!("{head}{body}").as_bytes()).await;
            }
        });
        let catalog = Arc::new(CatalogClient::with_options(Some(&base), None).unwrap());
        let shows = || {
            let ids = ["tt0000001", "tt0000002", "tt0000003"];
            let favorites = ids.map(|id| ne_media(id, MediaKind::Show));
            followed_shows(
                &favorites,
                &BTreeMap::new(),
                &[],
                &[],
                &HashSet::new(),
                NE_NOW,
            )
        };
        let ids = |cards: &[(Followed, ShowSummary, NewEpisode)]| {
            let mut ids: Vec<_> = cards.iter().map(|(f, ..)| f.imdb_id.clone()).collect();
            ids.sort();
            ids
        };

        let (cards, complete) = new_episode_cards(&catalog, shows(), NE_NOW).await;
        assert_eq!(ids(&cards), ["tt0000001"]);
        assert!(!complete);
        up.store(true, Ordering::Relaxed);
        let (cards, complete) = new_episode_cards(&catalog, shows(), NE_NOW).await;
        assert_eq!(ids(&cards), ["tt0000001", "tt0000002"]);
        assert!(complete);
    }

    const NE_NOW: i64 = 1_800_000_000;
    const NE_DAY: i64 = 86_400;

    fn ne_media(id: &str, kind: MediaKind) -> StoredMedia {
        StoredMedia {
            imdb_id: id.into(),
            kind,
            title: format!("Title {id}"),
            year: None,
            num_seasons: 1,
            rating: None,
            poster: Some(format!("https://img.example.test/{id}.jpg")),
            fanart: None,
            added_at: 0,
            release: phoenix_core::Release::default(),
            release_from: phoenix_core::ReleaseSource::default(),
        }
    }

    fn progress_at(id: &str, season: u32, episode: u32, days_ago: i64) -> WatchProgress {
        WatchProgress {
            key: format!("{id}:S{season:02}E{episode:02}#{}", "a".repeat(40)),
            media: ne_media(id, MediaKind::Show),
            season: Some(season),
            episode: Some(episode),
            info_hash: None,
            magnet: None,
            file_index: None,
            source_label: None,
            position_secs: 600,
            duration_secs: 2400,
            updated_at: NE_NOW - days_ago * NE_DAY,
        }
    }

    fn followed_fixture() -> Vec<Followed> {
        let favorites = [
            ne_media("tt0000001", MediaKind::Show),
            ne_media("tt0000005", MediaKind::Show),
            ne_media("tt0000009", MediaKind::Movie),
        ];
        let dates: BTreeMap<String, i64> = [
            ("tt0000002:S01E01", 400),
            ("tt0000002:S01E02", 89),
            ("tt0000003:S01E01", 91),
        ]
        .into_iter()
        .map(|(k, d)| (k.to_owned(), NE_NOW - d * NE_DAY))
        .collect();
        let watched: Vec<String> = dates.keys().cloned().collect();
        let progress = [progress_at("tt0000004", 2, 3, 10)];
        let hidden: HashSet<String> = ["tt0000005".to_owned()].into_iter().collect();
        followed_shows(&favorites, &dates, &watched, &progress, &hidden, NE_NOW)
    }

    #[test]
    fn new_episodes_runs_share_one_fetch_limit() {
        // Overlapping runs (rapid library changes) must not multiply the
        // requests in flight: one process-wide limit.
        assert!(Arc::ptr_eq(
            &new_episodes_permits(),
            &new_episodes_permits()
        ));
        assert_eq!(
            new_episodes_permits().available_permits(),
            NEW_EPISODES_FETCHES
        );
    }

    #[test]
    fn followed_shows_takes_favorites_recent_watching_and_skips_hidden() {
        let ids: Vec<String> = followed_fixture().into_iter().map(|f| f.imdb_id).collect();
        assert_eq!(ids, ["tt0000001", "tt0000002", "tt0000004"]);
        let d = followed_fixture()
            .into_iter()
            .find(|f| f.imdb_id == "tt0000004");
        assert_eq!(
            d.map(|f| f.progress.in_progress),
            Some([(2, 3)].into_iter().collect())
        );
    }

    #[test]
    fn followed_show_counts_old_watched_episodes_as_progress() {
        let b = followed_fixture()
            .into_iter()
            .find(|f| f.imdb_id == "tt0000002");
        assert_eq!(
            b.map(|f| f.progress.watched),
            Some([(1, 1), (1, 2)].into_iter().collect())
        );
    }

    #[test]
    fn followed_show_without_snapshot_has_none() {
        let all = followed_fixture();
        let snap = |id: &str| {
            all.iter()
                .find(|f| f.imdb_id == id)
                .map(|f| f.snapshot.clone())
        };
        assert_eq!(snap("tt0000002"), Some(None));
        assert_eq!(
            snap("tt0000004").flatten().map(|m| m.title),
            Some("Title tt0000004".to_owned())
        );
        assert_eq!(
            snap("tt0000001").flatten().map(|m| m.imdb_id),
            Some("tt0000001".to_owned())
        );
    }

    fn ne_card(came_out: i64) -> NewEpisode {
        NewEpisode {
            season: 2,
            episode: 5,
            title: "Episode".into(),
            thumbnail: None,
            first_aired: Some(came_out),
            came_out,
            more_count: 0,
            premiere: false,
        }
    }

    fn summary(id: &str, title: &str) -> ShowSummary {
        ShowSummary {
            imdb_id: id.into(),
            title: title.into(),
            year: None,
            num_seasons: 2,
            rating: None,
            synopsis: None,
            images: phoenix_core::Images {
                poster: Some("https://img.example.test/sintel.jpg".into()),
                fanart: None,
            },
            likely_anime: false,
        }
    }

    fn bare(id: &str) -> Followed {
        Followed {
            imdb_id: id.into(),
            snapshot: None,
            progress: ShowProgress::default(),
        }
    }

    #[test]
    fn card_without_snapshot_uses_the_catalog_show() {
        let items = card_items(vec![(
            bare("tt0000002"),
            summary("tt0000002", "Sintel Series"),
            ne_card(5),
        )]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].show.title, "Sintel Series");
        assert!(items[0].show.poster.is_some());
        assert_eq!((items[0].season, items[0].episode), (2, 5));
    }

    #[test]
    fn card_prefers_the_stored_snapshot() {
        let mut f = bare("tt0000001");
        f.snapshot = Some(ne_media("tt0000001", MediaKind::Show));
        let items = card_items(vec![(f, summary("tt0000001", "Other"), ne_card(5))]);
        assert_eq!(items[0].show.title, "Title tt0000001");
    }

    #[test]
    fn cards_newest_first_then_title() {
        let items = card_items(vec![
            (bare("tt1"), summary("tt1", "B"), ne_card(5)),
            (bare("tt2"), summary("tt2", "C"), ne_card(9)),
            (bare("tt3"), summary("tt3", "A"), ne_card(9)),
        ]);
        let titles: Vec<&str> = items.iter().map(|i| i.show.title.as_str()).collect();
        assert_eq!(titles, ["A", "C", "B"]);
        let many = card_items(
            (0..25)
                .map(|i| (bare("tt9"), summary("tt9", &format!("T{i}")), ne_card(i)))
                .collect(),
        );
        assert_eq!(many.len(), RAIL_LIMIT);
    }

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
            release: phoenix_core::Release::default(),
            release_from: phoenix_core::ReleaseSource::default(),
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
            BTreeMap::from([
                ("tt1".into(), 3),
                ("tt2:S01E01".into(), 2),
                ("tt999".into(), 5),
            ]),
        );
        merged.sort_by(|a, b| a.imdb_id.cmp(&b.imdb_id));
        let ids: Vec<&str> = merged.iter().map(|e| e.imdb_id.as_str()).collect();
        assert_eq!(ids, ["tt1", "tt2", "tt9"]);
        assert!(merged[0].signals.favorite && merged[0].signals.watched);
        assert_eq!(merged[0].signals.favorite_at, Some(100));
        assert_eq!(merged[0].signals.watched_at, Some(200));
        assert_eq!(merged[0].signals.progress_at, Some(500));
        assert_eq!(merged[0].signals.last_activity, 500);
        assert_eq!(merged[0].signals.replays, 2);
        assert!((merged[0].signals.progress.unwrap_or(0.0) - 0.3).abs() < 1e-6);
        assert_eq!(merged[1].signals.episodes_watched, 2);
        assert_eq!(merged[1].signals.replays, 1);
        assert_eq!(merged[2].kind, ContentKind::Show);
        assert_eq!(merged[2].signals.last_activity, 900);
    }

    #[test]
    fn merge_history_keeps_old_favorite_date_against_brief_sample_and_episode_never_finishes_show()
    {
        let now = 1_800_000_000;
        let old = now - 365 * 86_400;
        let sample = WatchProgress {
            key: "tt1#abc".into(),
            media: media("tt1", MediaKind::Movie, 0),
            season: None,
            episode: None,
            info_hash: None,
            magnet: None,
            file_index: None,
            source_label: None,
            position_secs: 5,
            duration_secs: 3600,
            updated_at: now,
        };
        let ep95 = WatchProgress {
            key: "tt2:S01E01#def".into(),
            media: media("tt2", MediaKind::Show, 0),
            season: Some(1),
            episode: Some(1),
            info_hash: None,
            magnet: None,
            file_index: None,
            source_label: None,
            position_secs: 95,
            duration_secs: 100,
            updated_at: now,
        };
        let merged = merge_history(
            vec![media("tt1", MediaKind::Movie, old)],
            vec![],
            vec![],
            BTreeMap::new(),
            vec![sample, ep95],
            BTreeMap::new(),
        );
        let by_id: HashMap<&str, &HistoryEntry> =
            merged.iter().map(|e| (e.imdb_id.as_str(), e)).collect();
        // Brief sample must not refresh the old favorite to today.
        assert_eq!(by_id["tt1"].signals.last_activity, old);
        assert_eq!(by_id["tt1"].signals.positive_activity_at(), old);
        // One 95%-complete episode is evidence for the show, never proof the whole show is finished.
        let taste = taste_titles(&merged, now);
        let show = taste.iter().find(|t| t.imdb_id == "tt2").unwrap();
        assert!(!show.finished);
        assert!(show.weight > 0.0);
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
            BTreeMap::new(),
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
