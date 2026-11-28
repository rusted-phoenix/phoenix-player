//! Local persistent storage (settings, favorites, watched, resume progress)
//! and torrent cache inspection/cleanup exposed to Flutter.

use super::accounts::{push_episodes_in_background, push_toggle_in_background, TraktList};
use super::app::{apply_sources_settings, compute_rate_limits, run, state};
use super::types::{CacheStatsItem, StoredMediaItem, StoredSettingsItem, WatchProgressItem};
use anyhow::Result;
use phoenix_store::{dir_size_bytes, remove_dir_contents, AppStore, StoredSettings};
use phoenix_torrent::TorrentEngine;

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
    st.store.save_settings(stored.clone())?;
    st.engine.set_rate_limits(down_bps, up_bps);
    st.engine
        .set_kill_switch(stored.kill_switch_interface.clone());
    apply_sources_settings(st, &stored);
    Ok(())
}

/// Returns all favorited movies & shows, newest first.
#[flutter_rust_bridge::frb(sync)]
pub fn list_favorites() -> Result<Vec<StoredMediaItem>> {
    Ok(state()?
        .store
        .list_favorites()
        .into_iter()
        .map(Into::into)
        .collect())
}

/// Toggles a favorite entry; returns `true` if now favorited.
#[flutter_rust_bridge::frb(sync)]
pub fn toggle_favorite(item: StoredMediaItem) -> Result<bool> {
    let media: phoenix_store::StoredMedia = item.into();
    let added = state()?.store.toggle_favorite(media.clone())?;
    push_toggle_in_background(media, TraktList::Watchlist, added);
    Ok(added)
}

/// Records that the user opened a title's details page: a weak, local interest
/// signal for the personal "For You" picks (never leaves the device).
#[flutter_rust_bridge::frb(sync)]
pub fn record_title_view(item: StoredMediaItem) -> Result<()> {
    state()?.store.record_title_view(item.into())?;
    Ok(())
}

/// Returns all watched movies & shows, newest first.
#[flutter_rust_bridge::frb(sync)]
pub fn list_watched() -> Result<Vec<StoredMediaItem>> {
    Ok(state()?
        .store
        .list_watched()
        .into_iter()
        .map(Into::into)
        .collect())
}

/// Toggles a watched entry; returns `true` if now watched.
#[flutter_rust_bridge::frb(sync)]
pub fn toggle_watched(item: StoredMediaItem) -> Result<bool> {
    let media: phoenix_store::StoredMedia = item.into();
    let added = state()?.store.toggle_watched(media.clone())?;
    push_toggle_in_background(media, TraktList::History, added);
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
    let watched = state()?
        .store
        .toggle_episode_watched(&show_imdb_id, season, episode)?;
    push_episodes_in_background(show_imdb_id, vec![(season, episode)], watched);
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
    let pairs: Vec<(u32, u32)> = episodes.into_iter().map(|e| (season, e)).collect();
    state()?
        .store
        .set_episodes_watched(&show_imdb_id, &pairs, watched)?;
    push_episodes_in_background(show_imdb_id, pairs, watched);
    Ok(())
}

/// Returns in-progress movies & episodes for "Continue Watching".
#[flutter_rust_bridge::frb(sync)]
pub fn list_continue_watching() -> Result<Vec<WatchProgressItem>> {
    Ok(state()?
        .store
        .list_continue_watching()
        .into_iter()
        .map(Into::into)
        .collect())
}

/// Returns saved playback progress for `key` (`imdb_id` or `imdb_id:SxxEyy`).
#[flutter_rust_bridge::frb(sync)]
pub fn get_watch_progress(key: String) -> Result<Option<WatchProgressItem>> {
    Ok(state()?.store.get_progress(&key).map(Into::into))
}

/// Saves playback progress (auto-marks watched and clears at >= 90%).
#[flutter_rust_bridge::frb(sync)]
pub fn save_watch_progress(progress: WatchProgressItem) -> Result<()> {
    Ok(state()?.store.save_progress(progress.into())?)
}

/// Clears a saved resume entry.
#[flutter_rust_bridge::frb(sync)]
pub fn clear_watch_progress(key: String) -> Result<()> {
    Ok(state()?.store.clear_progress(&key)?)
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
        tokio::task::spawn_blocking(move || remove_dir_contents(&dir)).await??;
        let after = tokio::task::spawn_blocking(move || dir_size_bytes(&dir_after)).await?;
        let freed = before.saturating_sub(after);
        Ok(i64::try_from(freed).unwrap_or(i64::MAX))
    })
    .await
}
