//! Torrent streaming for Phoenix Player.
//!
//! The app only sees the [`TorrentEngine`] trait: give it a magnet or `.torrent`
//! bytes and a [`FileHint`](phoenix_core::FileHint), get back a local
//! `http://127.0.0.1` URL the player (libmpv) can open and seek in — plus LAN
//! URL rewriting and WebVTT subtitle hosting for DLNA/Chromecast casting.
//!
//! [`RqbitEngine`] implements it on top of `librqbit`. To swap engines
//! (e.g. libtorrent), implement the trait; nothing else changes.

mod engine;
mod index_hint;
mod netguard;
mod persist;
mod pieces;
mod priority;
mod range;
mod readahead;
mod rqbit;
mod server;
mod share;
mod warm;

pub use engine::{
    ManagedTorrentSummary, STORAGE_RESERVE_BYTES, StorageSpace, StreamHandle, StreamState,
    StreamStats, TorrentEngine, TorrentError, TorrentInput, TorrentListing, fits_in_free_space,
};
pub use netguard::{KillSwitchStatus, NetInterface, list_network_interfaces};
pub use persist::SESSION_DIR_NAME;
pub use priority::{PRIORITY_HOLD, YIELD_DOWNLOAD_BPS, YIELD_UPLOAD_BPS};
pub use range::{ByteRange, parse_range};
pub use rqbit::{EngineConfig, RqbitEngine, local_lan_ipv4, rewrite_url_for_lan};
pub use warm::{WARM_AT_BYTES, WARM_EDGE_BYTES, warm_ranges};
