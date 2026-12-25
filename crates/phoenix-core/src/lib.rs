//! Domain types and pure logic shared by every Phoenix crate.
//!
//! This crate does no I/O and has no async code, so it is trivially testable
//! and compiles for every platform. Network clients (`phoenix-catalog`) and
//! the torrent engine (`phoenix-torrent`) convert their wire formats into
//! these types.

pub mod address;
pub mod files;
pub mod model;
pub mod quality;
pub mod release;
pub mod subtitle;

pub use address::assume_https;
pub use files::{FileEntry, FileHint, VIDEO_EXTENSIONS, is_video_file, pick_video_file};
pub use model::{
    ContentKind, Episode, HEALTHY_SEEDS, Images, Movie, Show, ShowSummary, TorrentSource,
    best_source,
};
pub use quality::Quality;
pub use release::{Day, Release, ReleaseSource};
