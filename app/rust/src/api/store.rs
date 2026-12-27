//! Local persistent storage (settings, favorites, watched, resume progress)
//! and torrent cache inspection/cleanup exposed to Flutter.

use super::accounts::{push_episodes_in_background, push_toggle_in_background, Telling, TraktList};
use super::app::{apply_sources_settings, compute_rate_limits, run, sharing_on, state};
use super::discover::now_unix;
use super::types::{CacheStatsItem, StoredMediaItem, StoredSettingsItem, WatchProgressItem};
use anyhow::Result;
use phoenix_catalog::{CatalogClient, KnownReleases};
use phoenix_store::{
    dir_size_bytes, episode_watched_key, next_unsettled_releases, remove_dir_contents_except,
    AppStore, MediaKind, ReleaseNews, SeriesTrack, StoredMedia, StoredSettings, WatchProgress,
};
use phoenix_torrent::TorrentEngine;

/// A remembered choice. Only embedded tracks have a one-based number.
#[derive(Clone, Debug)]
pub struct SeriesTrackItem {
    pub language: Option<String>,
    pub title: Option<String>,
    pub number: Option<u32>,
}

impl From<SeriesTrack> for SeriesTrackItem {
    fn from(value: SeriesTrack) -> Self {
        match value {
            SeriesTrack::Language(tag) => Self {
                language: Some(tag),
                title: None,
                number: None,
            },
            SeriesTrack::Embedded {
                language,
                title,
                number,
            } => Self {
                language,
                title,
                number: Some(number),
            },
        }
    }
}

impl SeriesTrackItem {
    fn into_choice(self) -> Option<SeriesTrack> {
        match self.number {
            Some(number) if number > 0 => Some(SeriesTrack::Embedded {
                language: self.language,
                title: self.title,
                number,
            }),
            _ => self.language.map(SeriesTrack::Language),
        }
    }
}

/// Returns audio and subtitle overrides in that order for one series.
#[flutter_rust_bridge::frb(sync)]
pub fn series_tracks(id: String) -> Result<(Option<SeriesTrackItem>, Option<SeriesTrackItem>)> {
    let tracks = state()?.store.series_tracks(&id);
    Ok((
        tracks.audio.map(Into::into),
        tracks.subtitles.map(Into::into),
    ))
}

/// Merge explicit player choices without changing the global language settings.
#[flutter_rust_bridge::frb(sync)]
pub fn remember_tracks(
    id: String,
    audio: Option<SeriesTrackItem>,
    subtitles: Option<SeriesTrackItem>,
) -> Result<()> {
    let audio = audio.and_then(SeriesTrackItem::into_choice);
    let subtitles = subtitles.and_then(SeriesTrackItem::into_choice);
    state()?
        .store
        .remember_tracks(&id, phoenix_store::SeriesTracks { audio, subtitles })?;
    Ok(())
}

/// Returns persisted settings.
#[flutter_rust_bridge::frb(sync)]
pub fn get_settings() -> Result<StoredSettingsItem> {
    Ok(state()?.store.load_settings().into())
}

/// Persists updated settings to disk and applies live rate limits & source/addon
/// configuration immediately.
#[flutter_rust_bridge::frb(sync)]
pub fn save_settings(settings: StoredSettingsItem) -> Result<()> {
    let st = state()?;
    let stored: StoredSettings = settings.into();
    let (down_bps, up_bps) = compute_rate_limits(&stored);
    let previous = st.store.load_settings();
    st.store.save_settings(stored.clone())?;
    st.engine.set_rate_limits(down_bps, up_bps);
    st.engine
        .set_kill_switch(stored.kill_switch_interface.clone());
    // Starting or pausing finished torrents is async; nothing happens if unchanged.
    let engine = std::sync::Arc::clone(&st.engine);
    let share = sharing_on(&stored);
    st.runtime
        .spawn(async move { engine.set_sharing(share).await });
    apply_sources_settings(st, &previous, &stored);
    Ok(())
}

fn stored_items(media: Vec<StoredMedia>, releases: &KnownReleases) -> Vec<StoredMediaItem> {
    let media = media.into_iter();
    media.map(|m| StoredMediaItem::new(m, releases)).collect()
}

/// A movie is saved with all that is known by now about when it comes out, not
/// only with what the list said it was added from.
pub(crate) fn settle(media: &mut StoredMedia, releases: &KnownReleases) {
    if media.kind == MediaKind::Movie {
        let verdict = releases.verdict(&media.imdb_id, media.release, media.year);
        (media.release, media.year) = (verdict.release, verdict.year);
        media.release_from = verdict.from;
    }
}

/// Returns all favorited movies & shows, newest first.
#[flutter_rust_bridge::frb(sync)]
pub fn list_favorites() -> Result<Vec<StoredMediaItem>> {
    let st = state()?;
    let favorites = st.store.list_favorites();
    Ok(stored_items(favorites, &st.catalog.releases()))
}

/// Toggles a favorite entry; returns `true` if now favorited.
#[flutter_rust_bridge::frb(sync)]
pub fn toggle_favorite(item: StoredMediaItem) -> Result<bool> {
    let st = state()?;
    let mut media: StoredMedia = item.into();
    settle(&mut media, &st.catalog.releases());
    let telling = Telling::of_title(&media.imdb_id, TraktList::Watchlist);
    let added = st.store.toggle_favorite(media.clone())?;
    push_toggle_in_background(telling, media, TraktList::Watchlist, added);
    Ok(added)
}

/// Returns all watched movies & shows, newest first.
#[flutter_rust_bridge::frb(sync)]
pub fn list_watched() -> Result<Vec<StoredMediaItem>> {
    let st = state()?;
    let watched = st.store.list_watched();
    Ok(stored_items(watched, &st.catalog.releases()))
}

/// Toggles a watched entry; returns `true` if now watched.
#[flutter_rust_bridge::frb(sync)]
pub fn toggle_watched(item: StoredMediaItem) -> Result<bool> {
    let st = state()?;
    let mut media: StoredMedia = item.into();
    settle(&mut media, &st.catalog.releases());
    let telling = Telling::of_title(&media.imdb_id, TraktList::History);
    let added = st.store.toggle_watched(media.clone())?;
    push_toggle_in_background(telling, media, TraktList::History, added);
    Ok(added)
}

/// Returns sorted watched-episode keys (`"tt12345:S01E02"`), optionally filtered
/// to a single show IMDb id.
#[flutter_rust_bridge::frb(sync)]
pub fn list_watched_episodes(show_imdb_id: Option<String>) -> Result<Vec<String>> {
    Ok(state()?
        .store
        .list_watched_episodes(show_imdb_id.as_deref()))
}

/// Toggles watched status for a single episode; returns `true` if now watched.
#[flutter_rust_bridge::frb(sync)]
pub fn toggle_episode_watched(show_imdb_id: String, season: u32, episode: u32) -> Result<bool> {
    let store = &state()?.store;
    let episodes = vec![(season, episode)];
    let telling = Telling::of_episodes(&show_imdb_id, &episodes);
    let watched = store.toggle_episode_watched(&show_imdb_id, season, episode)?;
    push_episodes_in_background(telling, show_imdb_id, episodes, watched);
    Ok(watched)
}

/// Marks or unmarks all listed episodes in a season as watched.
#[flutter_rust_bridge::frb(sync)]
pub fn set_season_watched(
    show_imdb_id: String,
    season: u32,
    episodes: Vec<u32>,
    watched: bool,
) -> Result<()> {
    let store = &state()?.store;
    let pairs: Vec<(u32, u32)> = episodes.into_iter().map(|e| (season, e)).collect();
    // Each add on Trakt is another play: send only episodes not watched here yet
    // (those already watched were sent when they were marked, or by a sync).
    let already: std::collections::HashSet<String> = store
        .list_watched_episodes(Some(&show_imdb_id))
        .into_iter()
        .collect();
    let to_send: Vec<(u32, u32)> = if watched {
        pairs
            .iter()
            .copied()
            .filter(|&(s, e)| !already.contains(&episode_watched_key(&show_imdb_id, s, e)))
            .collect()
    } else {
        pairs.clone()
    };
    let telling = Telling::of_episodes(&show_imdb_id, &to_send);
    store.set_episodes_watched(&show_imdb_id, &pairs, watched)?;
    push_episodes_in_background(telling, show_imdb_id, to_send, watched);
    Ok(())
}

/// After a show was marked watched as a whole: marks each of its aired episodes
/// watched too (specials and episodes not out yet stay as they are). Local only:
/// the show's own Trakt push already covers its episodes there. Also fills in
/// shows marked watched before episodes followed the show. Returns `true` when
/// episodes were added (reload the library then).
pub async fn fill_watched_show_episodes(show_imdb_id: String) -> Result<bool> {
    let st = state()?;
    let (catalog, store) = (st.catalog.clone(), st.store.clone());
    run(async move {
        let show = catalog.show(&show_imdb_id).await?;
        let aired = show.aired_episodes(now_unix());
        Ok(store.fill_watched_show_episodes(&show_imdb_id, &aired)? > 0)
    })
    .await
}

/// After episodes of a show changed (marked, un-marked, played to the end):
/// marks the show watched once every aired episode is, and takes the mark away
/// (episodes kept) when one isn't any more. Local only: Trakt has no separate
/// mark for a show, its episodes are what it goes by. Returns `true` when the
/// show's mark changed (reload the library then).
pub async fn sync_show_watched(show_imdb_id: String) -> Result<bool> {
    let st = state()?;
    let (catalog, store) = (st.catalog.clone(), st.store.clone());
    run(async move {
        let show = catalog.show(&show_imdb_id).await?;
        let aired = show.aired_episodes(now_unix());
        let s = show.summary;
        let media = StoredMedia {
            imdb_id: s.imdb_id,
            kind: MediaKind::Show,
            title: s.title,
            year: s.year,
            num_seasons: s.num_seasons,
            rating: s.rating,
            poster: s.images.poster,
            fanart: s.images.fanart,
            added_at: 0,
            release: phoenix_core::Release::default(),
            release_from: phoenix_core::ReleaseSource::default(),
        };
        Ok(store.sync_show_watched(media, &aired)?.is_some())
    })
    .await
}

/// Most saved movies [`refresh_saved_releases`] looks up in one run.
const RELEASE_LOOKUPS: usize = 40;

/// Tells `catalog` when the movies in the library come out as far as is known
/// from earlier runs, so everything goes by the same days as the saved posters
/// from the start. Returns the library.
pub(crate) fn note_saved_releases(
    store: &impl AppStore,
    catalog: &CatalogClient,
) -> Vec<StoredMedia> {
    let playing = store.list_continue_watching().into_iter();
    let mut saved = store.list_favorites();
    saved.extend(store.list_watched());
    saved.extend(playing.map(|p| p.media));
    for m in saved.iter().filter(|m| m.kind == MediaKind::Movie) {
        catalog.note_saved(&m.imdb_id, (m.release, m.year), m.release_from);
    }
    saved
}

/// Asks the catalog again when saved movies come out that aren't out yet, or
/// that were saved without a date and could be new. Everything else is settled,
/// so this is a few lookups at most, and usually none leave the device (details
/// are kept for days). With more of them than one run asks for, the next
/// one goes on from there. Returns `true` when something changed
/// (reload the library then).
pub async fn refresh_saved_releases() -> Result<bool> {
    let st = state()?;
    let (catalog, store) = (st.catalog.clone(), st.store.clone());
    run(async move {
        let today = catalog.clock().today();
        let saved = note_saved_releases(store.as_ref(), &catalog);
        let after = store.last_release_check();
        let ids = next_unsettled_releases(saved, after.as_deref(), RELEASE_LOOKUPS, today);
        let last = ids.last().cloned();
        let mut lookups = tokio::task::JoinSet::new();
        for id in ids {
            let catalog = catalog.clone();
            lookups.spawn(async move {
                let movie = catalog.movie(&id).await.ok()?;
                let releases = catalog.releases();
                let verdict = releases.verdict(&id, movie.release, movie.year);
                Some(ReleaseNews {
                    imdb_id: id,
                    year: verdict.year,
                    release: verdict.release,
                    from: verdict.from,
                })
            });
        }
        let mut news = Vec::new();
        while let Some(found) = lookups.join_next().await {
            news.extend(found.ok().flatten());
        }
        // Also without an answer: titles the catalog doesn't know must not keep
        // the others waiting.
        if let Some(last) = last {
            store.set_last_release_check(&last)?;
        }
        Ok(store.set_releases(&news)? > 0)
    })
    .await
}

/// Returns in-progress movies & episodes for "Continue Watching".
#[flutter_rust_bridge::frb(sync)]
pub fn list_continue_watching() -> Result<Vec<WatchProgressItem>> {
    let st = state()?;
    let releases = st.catalog.releases();
    let playing = st.store.list_continue_watching().into_iter();
    Ok(playing
        .map(|p| WatchProgressItem::new(p, &releases))
        .collect())
}

/// Saves playback progress (auto-marks watched and clears at >= 90%).
pub fn save_watch_progress(progress: WatchProgressItem) -> Result<()> {
    let st = state()?;
    let mut progress: WatchProgress = progress.into();
    settle(&mut progress.media, &st.catalog.releases());
    Ok(st.store.save_progress(progress)?)
}

/// Clears a saved resume entry.
pub fn clear_watch_progress(key: String) -> Result<()> {
    Ok(state()?.store.clear_progress(&key)?)
}

/// Records one credible playback completion for `scope_key` (movie IMDb id or
/// `tt...:S01E02` episode key) under an idempotent `session_key`.
/// Returns `true` when the completion counter advanced.
pub fn record_playback_completion(
    scope_key: String,
    session_key: String,
    watched_secs: u64,
    duration_secs: u64,
) -> Result<bool> {
    Ok(state()?.store.record_playback_completion(
        &scope_key,
        &session_key,
        watched_secs,
        duration_secs,
    )?)
}

/// Monotonic revision bumped whenever watch history, dates, play counts, or
/// recommendation exclusions change (not bumped on ordinary progress ticks).
#[flutter_rust_bridge::frb(sync)]
pub fn history_revision() -> Result<i64> {
    Ok(i64::try_from(state()?.store.history_revision()).unwrap_or(i64::MAX))
}

/// Returns the torrent cache directory path and current disk usage in bytes.
pub async fn get_cache_stats() -> Result<CacheStatsItem> {
    let dir = state()?.torrent_cache_dir.clone();
    run(async move {
        let size = tokio::task::spawn_blocking({
            let dir = dir.clone();
            move || dir_size_bytes(&dir)
        })
        .await?;
        Ok(CacheStatsItem {
            path: dir.to_string_lossy().into_owned(),
            size_bytes: i64::try_from(size).unwrap_or(i64::MAX),
        })
    })
    .await
}

/// Removes every active/paused torrent from the engine session (closing file handles)
/// and deletes all downloaded files in the torrent cache directory, returning freed bytes.
pub async fn clear_torrent_cache() -> Result<i64> {
    let st = state()?;
    let engine = st.engine.clone();
    let dir = st.torrent_cache_dir.clone();
    run(async move {
        let before = tokio::task::spawn_blocking({
            let dir = dir.clone();
            move || dir_size_bytes(&dir)
        })
        .await?;
        engine.clear_all_torrents(true).await?;
        let dir_after = dir.clone();
        // The engine's saved session (now empty) stays: librqbit keeps writing to it.
        tokio::task::spawn_blocking(move || {
            remove_dir_contents_except(&dir, &[phoenix_torrent::SESSION_DIR_NAME])
        })
        .await??;
        let after = tokio::task::spawn_blocking(move || dir_size_bytes(&dir_after)).await?;
        let freed = before.saturating_sub(after);
        Ok(i64::try_from(freed).unwrap_or(i64::MAX))
    })
    .await
}
