//! Engine-independent streaming and torrent-management API.

use crate::netguard::KillSwitchStatus;
use async_trait::async_trait;
use phoenix_core::{FileEntry, FileHint};
use serde::{Deserialize, Serialize};

/// Errors from a torrent engine.
#[derive(Debug, thiserror::Error)]
pub enum TorrentError {
    /// The magnet/URL couldn't be parsed or added.
    #[error("couldn't add torrent: {0}")]
    Add(String),
    /// No peer sent the torrent's metadata in time.
    #[error("timed out waiting for torrent metadata (no peers?)")]
    MetadataTimeout,
    /// The torrent contains no playable video file.
    #[error("torrent has no video file")]
    NoVideoFile,
    /// The pack has videos but no match for the requested episode.
    #[error("episode_file_required")]
    EpisodeFileRequired,
    /// The VPN kill switch is holding torrents paused (its interface is down).
    #[error("VPN interface \"{0}\" is down: torrents stay paused until it is back")]
    KillSwitch(String),
    /// The chosen file doesn't fit in the free space of the download folder
    /// (after keeping [`STORAGE_RESERVE_BYTES`] free). The message format is
    /// parsed by the app: keep it stable.
    #[error("not enough space: needed {needed} bytes, available {available} bytes")]
    NotEnoughSpace {
        /// Bytes the file still needs on disk.
        needed: u64,
        /// Bytes that can be used (free space minus the reserve).
        available: u64,
    },
    /// Unknown stream or torrent id.
    #[error("unknown stream {0}")]
    UnknownStream(String),
    /// Anything else from the engine.
    #[error("torrent engine: {0}")]
    Engine(String),
}

impl From<anyhow::Error> for TorrentError {
    fn from(e: anyhow::Error) -> Self {
        TorrentError::Engine(format!("{e:#}"))
    }
}

/// Space always left free on the download drive: a full disk breaks the
/// device (Android TV boxes have 8 GB with a few GB free), not just the stream.
pub const STORAGE_RESERVE_BYTES: u64 = 300 * 1024 * 1024;

/// Whether `needed` more bytes fit in `free` bytes while keeping `reserve` free.
pub fn fits_in_free_space(needed: u64, free: u64, reserve: u64) -> bool {
    needed
        .checked_add(reserve)
        .is_some_and(|total| total <= free)
}

/// Room on the drive that holds the downloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageSpace {
    /// Free bytes on that drive, minus what running streams and downloads
    /// still have to download (`None` when the system can't tell).
    pub free_bytes: Option<u64>,
    /// Bytes held by streams of this session that may be deleted to make room
    /// (not background downloads).
    pub reclaimable_bytes: u64,
    /// Bytes always kept free ([`STORAGE_RESERVE_BYTES`]).
    pub reserve_bytes: u64,
}

/// Source material for adding or inspecting a torrent.
#[derive(Debug, Clone)]
pub enum TorrentInput {
    /// A `magnet:?` URI or HTTP(S) `.torrent` URL.
    Magnet(String),
    /// Raw bytes of a `.torrent` metainfo file.
    TorrentBytes(Vec<u8>),
}

/// Metadata preview of a torrent before starting download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TorrentListing {
    /// Display name from torrent metadata, if present.
    pub name: Option<String>,
    /// All files contained in the torrent.
    pub files: Vec<FileEntry>,
}

/// A file being streamed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamHandle {
    /// Engine-specific id, pass it back to [`TorrentEngine::stats`] / `stop`.
    pub id: String,
    /// Torrent info hash (hex), stable across restarts.
    pub info_hash: String,
    /// Torrent name.
    pub torrent_name: Option<String>,
    /// The chosen file.
    pub file: FileEntry,
    /// Every file in the torrent (for a manual file picker).
    pub files: Vec<FileEntry>,
    /// Local URL for the player, e.g. `http://127.0.0.1:53411/stream/0/3`.
    pub url: String,
}

/// Coarse torrent state for the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamState {
    /// Checking existing data / starting.
    Initializing,
    /// Downloading or seeding.
    Live,
    /// Paused.
    Paused,
    /// Failed; see [`StreamStats::error`].
    Error,
}

/// Progress of a stream, polled by the UI (about once a second).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamStats {
    /// Engine state.
    pub state: StreamState,
    /// Bytes of the streamed file we have.
    pub file_downloaded: u64,
    /// Size of the streamed file.
    pub file_size: u64,
    /// Download speed, bytes/s.
    pub download_bps: f64,
    /// Upload speed, bytes/s.
    pub upload_bps: f64,
    /// Connected peers.
    pub peers_live: u32,
    /// Peers known (connected or not).
    pub peers_seen: u32,
    /// Error text when `state == Error`.
    pub error: Option<String>,
}

/// Summary of one managed torrent in the active session (Downloads view).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ManagedTorrentSummary {
    /// Engine torrent numeric ID.
    pub torrent_id: usize,
    /// Hex info hash.
    pub info_hash: String,
    /// Display name.
    pub name: String,
    /// Current state.
    pub state: StreamState,
    /// Total bytes downloaded across selected files.
    pub downloaded_bytes: u64,
    /// Total bytes of selected files.
    pub total_bytes: u64,
    /// Current download rate, bytes/s.
    pub download_bps: f64,
    /// Current upload rate, bytes/s.
    pub upload_bps: f64,
    /// Connected peers.
    pub peers_live: u32,
    /// Known peers.
    pub peers_seen: u32,
    /// Error message if `state == Error`.
    pub error: Option<String>,
    /// Files inside this torrent.
    pub files: Vec<FileEntry>,
}

/// A torrent engine that can stream files over local HTTP.
#[async_trait]
pub trait TorrentEngine: Send + Sync {
    /// Resolves metadata for `input` without starting a download so the user
    /// can inspect and choose a file in multi-file torrents.
    async fn list_files(&self, input: &TorrentInput) -> Result<TorrentListing, TorrentError>;

    /// Adds `input` (magnet or `.torrent` bytes), waits for metadata, picks
    /// the file using `file_index` or `hint`, and starts streaming it.
    ///
    /// Fails with [`TorrentError::NotEnoughSpace`] when the file won't fit on
    /// the drive. With `free_space`, earlier streams of this session (not
    /// background downloads) are deleted first, oldest first, to make room;
    /// pass it only when nothing else is playing from them.
    async fn start_stream_input(
        &self,
        input: &TorrentInput,
        hint: &FileHint,
        file_index: Option<usize>,
        free_space: bool,
    ) -> Result<StreamHandle, TorrentError>;

    /// Adds `magnet` (or reuses it if already added), waits for metadata,
    /// picks the file using `hint` and starts streaming it.
    ///
    /// `file_index` overrides the automatic choice (manual file picker).
    async fn start_stream(
        &self,
        magnet: &str,
        hint: &FileHint,
        file_index: Option<usize>,
    ) -> Result<StreamHandle, TorrentError> {
        self.start_stream_input(
            &TorrentInput::Magnet(magnet.to_owned()),
            hint,
            file_index,
            false,
        )
        .await
    }

    /// Adds `input` to Downloads for background download without opening a stream.
    ///
    /// Uses `file_index` when provided, otherwise picks the video file via `hint`.
    /// Returns the display name of the queued torrent or file.
    async fn queue_download_input(
        &self,
        input: &TorrentInput,
        hint: &FileHint,
        file_index: Option<usize>,
    ) -> Result<String, TorrentError> {
        let h = self
            .start_stream_input(input, hint, file_index, false)
            .await?;
        Ok(h.torrent_name.unwrap_or(h.file.path))
    }

    /// Free and reclaimable room on the download drive.
    fn storage_space(&self) -> StorageSpace;

    /// Current progress of a stream.
    fn stats(&self, id: &str) -> Result<StreamStats, TorrentError>;

    /// Which parts of the stream's file are downloaded, for the seek bar: the file cut
    /// into `slices` equal parts, each from 0 (nothing) to 255 (all of it). `None` while
    /// the torrent has no piece map yet (still opening or checking files).
    fn file_pieces(&self, id: &str, slices: usize) -> Result<Option<Vec<u8>>, TorrentError>;

    /// Where the stream's file is written on disk (it may not be complete: check
    /// [`Self::file_pieces`] before reading a part). `None` while the torrent is opening.
    fn file_path(&self, id: &str) -> Result<Option<std::path::PathBuf>, TorrentError>;

    /// Fetches and reads the byte `ranges` of stream `id`'s file (see
    /// [`warm_ranges`](crate::warm_ranges)), all at once. `Ok(true)` when every range
    /// was read within `timeout`; `Ok(false)` when time ran out or a read failed.
    /// Used to check that a backup source can play before switching to it (ADR 0052).
    async fn warm_stream(
        &self,
        id: &str,
        ranges: &[std::ops::Range<u64>],
        timeout: std::time::Duration,
    ) -> Result<bool, TorrentError>;

    /// Marks stream `id`'s torrent as a backup source the player hasn't taken yet
    /// (`backup` true) or clears the mark. A marked torrent is deleted with its files
    /// when the next run starts, even when the user keeps downloaded files, so a backup
    /// left open when the app closes doesn't stay behind (ADR 0052). Stopping a stream
    /// clears its mark.
    fn mark_backup(&self, id: &str, backup: bool) -> Result<(), TorrentError>;

    /// Keeps `streams` (stream ids) and the torrents of `magnets` (also ones still being
    /// added) at full speed for the next [`PRIORITY_HOLD`](crate::PRIORITY_HOLD) and
    /// slows every other running torrent down to
    /// [`YIELD_DOWNLOAD_BPS`](crate::YIELD_DOWNLOAD_BPS) /
    /// [`YIELD_UPLOAD_BPS`](crate::YIELD_UPLOAD_BPS) (ADR 0053). Call it again before the
    /// hold runs out to keep it. `Ok(false)` (and any hold ends) when there is nothing
    /// to keep or a stream id or magnet can't be read: never slow down what may be playing.
    fn hold_priority(&self, streams: &[String], magnets: &[String]) -> Result<bool, TorrentError>;

    /// Ends [`Self::hold_priority`] now: slowed-down torrents get their speed back.
    fn release_priority(&self);

    /// Stops a stream. `delete_files` also removes the downloaded data.
    async fn stop_stream(&self, id: &str, delete_files: bool) -> Result<(), TorrentError>;

    /// Lists all active/paused torrents currently managed by the engine.
    fn list_managed(&self) -> Vec<ManagedTorrentSummary>;

    /// Pauses a managed torrent by its numeric ID.
    async fn pause_torrent(&self, torrent_id: usize) -> Result<(), TorrentError>;

    /// Resumes a paused managed torrent by its numeric ID.
    async fn resume_torrent(&self, torrent_id: usize) -> Result<(), TorrentError>;

    /// Removes a managed torrent by its numeric ID.
    async fn delete_torrent(
        &self,
        torrent_id: usize,
        delete_files: bool,
    ) -> Result<(), TorrentError>;

    /// Removes every managed torrent from the engine session (closing all open
    /// file handles), optionally deleting their downloaded files on disk.
    async fn clear_all_torrents(&self, delete_files: bool) -> Result<(), TorrentError>;

    /// Updates global download and upload rate limits (bytes/s; `None` = unlimited).
    fn set_rate_limits(&self, download_bps: Option<u32>, upload_bps: Option<u32>);

    /// Registers a WebVTT subtitle string on the local HTTP server and returns
    /// its `http://127.0.0.1:PORT/subtitle/<token>.vtt` URL (for casting).
    fn register_subtitle(&self, vtt_content: String) -> String;

    /// Rewrites a `127.0.0.1` stream or subtitle URL to use the machine's LAN IPv4
    /// address so external Chromecast/DLNA devices can reach it.
    fn lan_url_for(&self, local_url: &str) -> Option<String>;

    /// Base URL of the local stream server (`http://127.0.0.1:PORT`).
    fn server_url(&self) -> &str;

    /// Tells the engine how long stream `id`'s video is, so read-ahead can be sized by
    /// bitrate (until then a 90-minute runtime is assumed).
    fn set_stream_duration(&self, id: &str, duration_secs: f64);

    /// Watches `interface` (`None` = off): while it is down every torrent is paused and
    /// new streams are refused; torrents paused this way resume when it is back.
    fn set_kill_switch(&self, interface: Option<String>);

    /// Current kill switch state.
    fn kill_switch_status(&self) -> KillSwitchStatus;

    /// Keeps sharing finished torrents (`on`) or uploads only while a torrent
    /// downloads or a player has it open (`off`). Turning it on starts every
    /// finished torrent again; turning it off pauses those nobody watches.
    /// Nothing happens when the value doesn't change.
    async fn set_sharing(&self, on: bool);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_space_check_keeps_the_reserve() {
        let gb = 1024 * 1024 * 1024;
        assert!(fits_in_free_space(2 * gb, 3 * gb, STORAGE_RESERVE_BYTES));
        // Fits only by eating into the reserve: refused.
        assert!(!fits_in_free_space(
            3 * gb - 100,
            3 * gb,
            STORAGE_RESERVE_BYTES
        ));
        assert!(fits_in_free_space(
            0,
            STORAGE_RESERVE_BYTES,
            STORAGE_RESERVE_BYTES
        ));
        assert!(!fits_in_free_space(u64::MAX, u64::MAX, 1));
    }

    #[test]
    fn not_enough_space_message_is_stable() {
        // The app parses this text (`parseNotEnoughSpace` in Dart).
        let e = TorrentError::NotEnoughSpace {
            needed: 4_000,
            available: 1_000,
        };
        assert_eq!(
            e.to_string(),
            "not enough space: needed 4000 bytes, available 1000 bytes"
        );
    }
}
