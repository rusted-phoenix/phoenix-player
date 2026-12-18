//! Torrent streaming, custom magnet/`.torrent` inspection, and download controls.

use super::app::{run, state};
use super::types::{
    KillSwitchStatusItem, ManagedTorrentItem, NetInterfaceItem, StorageSpaceItem, StreamInfo,
    StreamProgress, TorrentFileItem, TorrentListingItem,
};
use anyhow::{Context, Result};
use phoenix_core::FileHint;
use phoenix_torrent::{StreamState, TorrentEngine, TorrentInput};

fn state_str(s: StreamState) -> String {
    match s {
        StreamState::Initializing => "initializing",
        StreamState::Live => "live",
        StreamState::Paused => "paused",
        StreamState::Error => "error",
    }
    .into()
}

/// Maximum `.torrent` file size accepted from local disk (prevents OOM on non-torrent files).
const MAX_TORRENT_FILE_BYTES: u64 = 16 * 1024 * 1024;

fn load_input(magnet_or_path: &str) -> Result<TorrentInput> {
    let trimmed = magnet_or_path.trim().trim_matches('"');
    if trimmed.is_empty() {
        anyhow::bail!("empty torrent or magnet input");
    }
    if trimmed.starts_with("magnet:")
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
    {
        return Ok(TorrentInput::Magnet(trimmed.to_owned()));
    }
    let path = std::path::Path::new(trimmed);
    let meta = std::fs::metadata(path).with_context(|| {
        format!(
            "not a valid magnet/URL or readable file: {}",
            path.display()
        )
    })?;
    if !meta.is_file() {
        anyhow::bail!("torrent path is not a regular file: {}", path.display());
    }
    if meta.len() > MAX_TORRENT_FILE_BYTES {
        anyhow::bail!(
            "torrent file exceeds {} MiB limit",
            MAX_TORRENT_FILE_BYTES / (1024 * 1024)
        );
    }
    let bytes =
        std::fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
    Ok(TorrentInput::TorrentBytes(bytes))
}

/// Resolves all files inside a magnet link, HTTP `.torrent` URL, or local `.torrent`
/// file path without starting download (for the multi-file picker).
pub async fn list_torrent_files(magnet_or_path: String) -> Result<TorrentListingItem> {
    let engine = state()?.engine.clone();
    run(async move {
        let input = load_input(&magnet_or_path)?;
        let listed = engine.list_files(&input).await?;
        Ok(TorrentListingItem {
            name: listed.name,
            files: listed
                .files
                .into_iter()
                .map(TorrentFileItem::from)
                .collect(),
        })
    })
    .await
}

/// Starts streaming `magnet` (or local `.torrent` file path). Resolves when the local
/// HTTP URL is ready to play.
///
/// `file_index` overrides automatic file picking (from the multi-file picker);
/// `file_hint` and `season`/`episode` guide automatic selection otherwise.
///
/// Fails with "not enough space: needed N bytes, available M bytes" when the
/// file won't fit on the drive. `free_space` first deletes earlier streams of
/// this session to make room (only when nothing plays from them and downloaded
/// files aren't kept).
pub async fn start_stream(
    magnet: String,
    file_hint: Option<String>,
    season: Option<u32>,
    episode: Option<u32>,
    file_index: Option<u32>,
    free_space: bool,
) -> Result<StreamInfo> {
    let engine = state()?.engine.clone();
    run(async move {
        let input = load_input(&magnet)?;
        let hint = FileHint {
            path: file_hint,
            season_episode: season.zip(episode),
        };
        let h = engine
            .start_stream_input(&input, &hint, file_index.map(|i| i as usize), free_space)
            .await?;
        Ok(StreamInfo {
            id: h.id,
            url: h.url,
            file_name: h.file.path,
            file_size: i64::try_from(h.file.size).unwrap_or(i64::MAX),
            torrent_name: h.torrent_name,
        })
    })
    .await
}

/// Adds `magnet` (or a local `.torrent` path) to Downloads for background download
/// without opening the player. Returns the queued torrent or file name.
pub async fn queue_download(
    magnet: String,
    file_hint: Option<String>,
    season: Option<u32>,
    episode: Option<u32>,
    file_index: Option<u32>,
) -> Result<String> {
    let engine = state()?.engine.clone();
    run(async move {
        let input = load_input(&magnet)?;
        let hint = FileHint {
            path: file_hint,
            season_episode: season.zip(episode),
        };
        let name = engine
            .queue_download_input(&input, &hint, file_index.map(|i| i as usize))
            .await?;
        Ok(name)
    })
    .await
}

/// Progress of a running stream (cheap; poll about once a second).
#[flutter_rust_bridge::frb(sync)]
pub fn stream_progress(id: String) -> Result<StreamProgress> {
    let s = state()?.engine.stats(&id)?;
    Ok(StreamProgress {
        state: state_str(s.state),
        downloaded: i64::try_from(s.file_downloaded).unwrap_or(i64::MAX),
        size: i64::try_from(s.file_size).unwrap_or(i64::MAX),
        download_bps: s.download_bps,
        upload_bps: s.upload_bps,
        peers_live: s.peers_live,
        peers_seen: s.peers_seen,
        error: s.error,
    })
}

/// Which parts of a stream's file are downloaded, for the seek bar: the file cut into
/// `slices` equal parts (at most 1024), each 0 (nothing) to 255 (all). `None` while the
/// torrent is still opening. Cheap enough to poll once a second.
#[flutter_rust_bridge::frb(sync)]
pub fn stream_pieces(id: String, slices: u32) -> Result<Option<Vec<u8>>> {
    let slices = usize::try_from(slices.min(1024)).unwrap_or(1024);
    Ok(state()?.engine.file_pieces(&id, slices)?)
}

/// Reports the playing video's duration so read-ahead is sized by its bitrate.
#[flutter_rust_bridge::frb(sync)]
pub fn set_stream_duration(id: String, duration_secs: f64) -> Result<()> {
    state()?.engine.set_stream_duration(&id, duration_secs);
    Ok(())
}

/// Network interfaces the VPN kill switch can watch.
#[flutter_rust_bridge::frb(sync)]
pub fn list_network_interfaces() -> Vec<NetInterfaceItem> {
    phoenix_torrent::list_network_interfaces()
        .into_iter()
        .map(|i| NetInterfaceItem {
            name: i.name,
            addresses: i.addresses,
            is_up: i.is_up,
        })
        .collect()
}

/// Current VPN kill switch state (cheap; the player polls it each second).
#[flutter_rust_bridge::frb(sync)]
pub fn kill_switch_status() -> Result<KillSwitchStatusItem> {
    let s = state()?.engine.kill_switch_status();
    Ok(KillSwitchStatusItem {
        watched_interface: s.interface,
        tripped: s.tripped,
    })
}

/// Free and reclaimable room on the drive of the torrent cache (cheap).
#[flutter_rust_bridge::frb(sync)]
pub fn storage_space() -> Result<StorageSpaceItem> {
    let s = state()?.engine.storage_space();
    let to_i64 = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
    Ok(StorageSpaceItem {
        free_bytes: s.free_bytes.map_or(-1, to_i64),
        reclaimable_bytes: to_i64(s.reclaimable_bytes),
        reserve_bytes: to_i64(s.reserve_bytes),
    })
}

/// Fetches and reads what a player needs first from stream `id`: the start and end of
/// its file and the stretch at `position_fraction` (0..=1) of it. `true` once all of it
/// arrived within `timeout_secs`, `false` otherwise. A backup source is switched to
/// only when this succeeds (ADR 0052).
pub async fn warm_stream(id: String, position_fraction: f64, timeout_secs: u32) -> Result<bool> {
    let engine = state()?.engine.clone();
    run(async move {
        let size = engine.stats(&id)?.file_size;
        let ranges = phoenix_torrent::warm_ranges(size, position_fraction);
        let timeout = std::time::Duration::from_secs(u64::from(timeout_secs));
        Ok(engine.warm_stream(&id, &ranges, timeout).await?)
    })
    .await
}

/// Keeps the streams `stream_ids` and the torrents of `magnets` (one still being added)
/// at full speed for the next few seconds and slows every other running torrent down
/// (ADR 0053). Call it once a second while the player buffers. `false` when nothing was
/// held (nothing to keep, or an id or magnet it couldn't read).
#[flutter_rust_bridge::frb(sync)]
pub fn hold_stream_priority(stream_ids: Vec<String>, magnets: Vec<String>) -> Result<bool> {
    Ok(state()?.engine.hold_priority(&stream_ids, &magnets)?)
}

/// Gives every torrent slowed down by [`hold_stream_priority`] its speed back now.
#[flutter_rust_bridge::frb(sync)]
pub fn release_stream_priority() -> Result<()> {
    state()?.engine.release_priority();
    Ok(())
}

/// Marks stream `id`'s torrent as a backup source not yet switched to (`backup` true),
/// or clears the mark. A marked torrent is deleted at the next start (ADR 0052).
pub fn mark_backup(id: String, backup: bool) -> Result<()> {
    Ok(state()?.engine.mark_backup(&id, backup)?)
}

/// Stops a stream. `delete_files` removes its downloaded data.
pub async fn stop_stream(id: String, delete_files: bool) -> Result<()> {
    let engine = state()?.engine.clone();
    run(async move { Ok(engine.stop_stream(&id, delete_files).await?) }).await
}

/// Lists every active or paused torrent managed by the engine (Downloads view).
///
/// Async: it checks the files of every torrent on disk, which must not block
/// the UI thread (Downloads polls it every 1.5 s).
pub async fn list_active_torrents() -> Result<Vec<ManagedTorrentItem>> {
    let engine = state()?.engine.clone();
    let list =
        run(async move { Ok(tokio::task::spawn_blocking(move || engine.list_managed()).await?) })
            .await?;
    Ok(list
        .into_iter()
        .map(|t| ManagedTorrentItem {
            torrent_id: u32::try_from(t.torrent_id).unwrap_or(u32::MAX),
            info_hash: t.info_hash,
            name: t.name,
            state: state_str(t.state),
            downloaded_bytes: i64::try_from(t.downloaded_bytes).unwrap_or(i64::MAX),
            total_bytes: i64::try_from(t.total_bytes).unwrap_or(i64::MAX),
            download_bps: t.download_bps,
            upload_bps: t.upload_bps,
            peers_live: t.peers_live,
            peers_seen: t.peers_seen,
            error: t.error,
            files: t.files.into_iter().map(TorrentFileItem::from).collect(),
        })
        .collect())
}

/// Pauses an active torrent in Downloads.
pub async fn pause_torrent(torrent_id: u32) -> Result<()> {
    let engine = state()?.engine.clone();
    run(async move { Ok(engine.pause_torrent(torrent_id as usize).await?) }).await
}

/// Resumes a paused torrent in Downloads.
pub async fn resume_torrent(torrent_id: u32) -> Result<()> {
    let engine = state()?.engine.clone();
    run(async move { Ok(engine.resume_torrent(torrent_id as usize).await?) }).await
}

/// Removes a torrent from Downloads, optionally deleting its files on disk.
pub async fn remove_torrent(torrent_id: u32, delete_files: bool) -> Result<()> {
    let engine = state()?.engine.clone();
    run(async move {
        Ok(engine
            .delete_torrent(torrent_id as usize, delete_files)
            .await?)
    })
    .await
}
