//! How much video a stream wants around the position it is read at.
//!
//! The patched librqbit fetches blocks in play order from each open stream.
//! What counts as "soon" depends on the bitrate: 32 MiB are a minute of an episode and
//! four seconds of a 4K remux. [`demand`] turns seconds into bytes, [`PlaybackStream`]
//! passes them on again once the player has told how long the video is.

use librqbit::{Demand, FileStream};
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, ReadBuf};
use tokio::task::JoinSet;

const MIB: u64 = 1024 * 1024;

/// Seconds of video to have before anything elsewhere is fetched.
const WINDOW_SECS: f64 = 45.0;
/// Seconds of video whose late blocks are asked from a second peer.
const URGENT_SECS: f64 = 10.0;
/// Seconds of video fetched before the point playback was moved to, for a short jump back.
const BEHIND_SECS: f64 = 20.0;
/// Fetched from the end of the file early on when playback begins: MKV cues and tags, the
/// index of an MP4 that was written last. mpv reads an MKV's cues at the first seek only.
pub(crate) const TAIL_BYTES: u64 = 2 * MIB;
/// Keep at least this many pieces in the window (big-piece torrents).
const MIN_PIECES_AHEAD: u64 = 4;
/// Upper bound for the window.
const MAX_WINDOW_BYTES: u64 = 1024 * MIB;
/// Runtime assumed until the player reports the real duration.
const FALLBACK_DURATION_SECS: f64 = 90.0 * 60.0;
/// How often a stream looks for a newly reported duration.
const REPLAN_EVERY: Duration = Duration::from_secs(2);

/// Video durations (seconds) reported by the player, by `(torrent_id, file_index)`.
pub(crate) type DurationMap = Arc<RwLock<HashMap<(usize, usize), f64>>>;

/// Average bitrate in bytes/s of a `file_len`-byte file lasting `duration_secs`.
pub(crate) fn bitrate_bps(file_len: u64, duration_secs: Option<f64>) -> f64 {
    let secs = duration_secs
        .filter(|d| d.is_finite() && *d >= 1.0)
        .unwrap_or(FALLBACK_DURATION_SECS);
    file_len as f64 / secs
}

/// What a player of this file wants around its position.
pub(crate) fn demand(file_len: u64, duration_secs: Option<f64>, piece_len: u64) -> Demand {
    let bitrate = bitrate_bps(file_len, duration_secs);
    let bytes = |secs: f64| (bitrate * secs) as u64;
    let window = bytes(WINDOW_SECS)
        .max(piece_len.saturating_mul(MIN_PIECES_AHEAD))
        .min(MAX_WINDOW_BYTES);
    Demand {
        window,
        // The piece being played and the next one, however big they are.
        urgent: bytes(URGENT_SECS).max(piece_len).min(window),
        behind: bytes(BEHIND_SECS).min(window),
        tail: TAIL_BYTES,
    }
}

/// The torrent file and its size, for [`PlaybackStream`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlayedFile {
    /// `(torrent_id, file_index)`.
    pub key: (usize, usize),
    pub len: u64,
    pub piece_len: u64,
}

impl PlayedFile {
    fn duration(&self, durations: &DurationMap) -> Option<f64> {
        durations.read().ok()?.get(&self.key).copied()
    }

    /// [`demand`] with the duration known so far.
    pub(crate) fn demand(&self, durations: &DurationMap) -> Demand {
        demand(self.len, self.duration(durations), self.piece_len)
    }
}

/// The stream a player reads.
pub(crate) struct PlaybackStream {
    inner: FileStream,
    file: PlayedFile,
    durations: DurationMap,
    demand: Demand,
    planned: Instant,
    /// Work for this reader that ends with it.
    _helpers: JoinSet<()>,
}

impl PlaybackStream {
    pub(crate) fn new(
        inner: FileStream,
        file: PlayedFile,
        durations: DurationMap,
        demand: Demand,
        helpers: JoinSet<()>,
    ) -> Self {
        Self {
            _helpers: helpers,
            inner,
            file,
            durations,
            demand,
            planned: Instant::now(),
        }
    }
}

impl AsyncRead for PlaybackStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        if this.planned.elapsed() >= REPLAN_EVERY {
            this.planned = Instant::now();
            let demand = this.file.demand(&this.durations);
            if demand != this.demand {
                this.demand = demand;
                this.inner.set_demand(demand);
            }
        }
        Pin::new(&mut this.inner).poll_read(cx, buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitrate_uses_reported_duration_or_fallback() {
        let len = 60 * 1024 * MIB; // 60 GiB remux
        let two_hours = bitrate_bps(len, Some(7200.0));
        assert!((two_hours - len as f64 / 7200.0).abs() < 1.0);
        let fallback = bitrate_bps(len, None);
        assert!((fallback - len as f64 / FALLBACK_DURATION_SECS).abs() < 1.0);
        // Nonsense durations fall back too.
        assert_eq!(bitrate_bps(len, Some(0.0)), fallback);
        assert_eq!(bitrate_bps(len, Some(f64::NAN)), fallback);
    }

    #[test]
    fn a_remux_wants_seconds_not_megabytes() {
        // 60 GiB over 2 h: about 8.5 MiB/s.
        let len = 60 * 1024 * MIB;
        let d = demand(len, Some(7200.0), 16 * MIB);
        let bitrate = bitrate_bps(len, Some(7200.0));
        assert_eq!(d.window, (bitrate * WINDOW_SECS) as u64);
        assert_eq!(d.urgent, (bitrate * URGENT_SECS) as u64);
        assert_eq!(d.behind, (bitrate * BEHIND_SECS) as u64);
    }

    #[test]
    fn big_pieces_of_a_small_file_still_get_a_few() {
        // 1.2 GiB 45-min episode: about 0.45 MiB/s, so 45 s are less than two pieces.
        let d = demand(1229 * MIB, Some(2700.0), 16 * MIB);
        assert_eq!(d.window, 64 * MIB);
        assert_eq!(d.urgent, 16 * MIB);
    }

    #[test]
    fn the_window_is_capped() {
        let d = demand(u64::MAX / 4, Some(60.0), 16 * MIB);
        assert_eq!(d.window, MAX_WINDOW_BYTES);
        assert!(d.urgent <= d.window && d.behind <= d.window);
    }
}
