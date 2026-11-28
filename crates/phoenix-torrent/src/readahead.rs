//! Bitrate-sized read-ahead on top of librqbit's fixed per-stream window.
//!
//! librqbit 8.1 prioritises the next 32 MiB after each open `FileStream`'s position
//! (`PER_STREAM_BUF_DEFAULT`, not configurable). That is about 4 s of a 4K remux and,
//! with 16 MiB pieces, only two pieces, so few peers work on what plays next. Pieces
//! outside every stream window are fetched in file order from the first missing piece,
//! which after a seek or a resume is data behind the playhead.
//!
//! [`ReadAheadStream`] wraps the stream the player reads and keeps extra "shadow"
//! streams open on the same file, positioned one window after another ahead of the
//! reader. They never read; they only widen the prioritised range to roughly the next
//! 15-45 s of video (by bitrate), without patching librqbit.

use std::collections::HashMap;
use std::io::SeekFrom;
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncSeek, ReadBuf};

const MIB: u64 = 1024 * 1024;

/// librqbit's fixed priority window after each open stream position.
pub(crate) const LIBRQBIT_WINDOW: u64 = 32 * MIB;

/// Seconds of video to keep requested ahead when the swarm keeps up with the bitrate.
const AHEAD_SECS_HEALTHY: f64 = 45.0;
/// Seconds of video to keep requested ahead when bandwidth is tight (focus on what plays next).
const AHEAD_SECS_TIGHT: f64 = 15.0;
/// Download speed / bitrate ratio from which the wide window is used.
const HEALTHY_SPEED_RATIO: f64 = 1.25;
/// Keep at least this many pieces requested ahead (big-piece torrents).
const MIN_PIECES_AHEAD: u64 = 4;
/// Upper bound for the requested range (memory and disk churn stay bounded).
const MAX_AHEAD_BYTES: u64 = 1024 * MIB;
/// Upper bound for shadow streams per reader.
const MAX_SHADOWS: usize = 32;
/// Runtime assumed until the player reports the real duration.
pub(crate) const FALLBACK_DURATION_SECS: f64 = 90.0 * 60.0;
/// A reader becomes "the playback connection" after this many bytes (skips index probes).
const ACTIVATE_AFTER_BYTES: u64 = 4 * MIB;
/// Shadows are moved after the reader advanced this far.
const REPOSITION_STEP: u64 = 2 * MIB;
/// How often the shadow count is re-planned (it reads torrent stats).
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

/// Bytes to keep requested ahead of the reader.
///
/// `download_bps` is the torrent's current speed: when it keeps up with the bitrate
/// the window covers [`AHEAD_SECS_HEALTHY`] of video, otherwise [`AHEAD_SECS_TIGHT`],
/// so a slow swarm isn't spread over data that plays a minute from now.
pub(crate) fn target_ahead_bytes(bitrate_bps: f64, download_bps: f64, piece_len: u64) -> u64 {
    let secs = if bitrate_bps > 0.0 && download_bps >= bitrate_bps * HEALTHY_SPEED_RATIO {
        AHEAD_SECS_HEALTHY
    } else {
        AHEAD_SECS_TIGHT
    };
    let by_bitrate = (bitrate_bps.max(0.0) * secs) as u64;
    let by_pieces = piece_len.saturating_mul(MIN_PIECES_AHEAD);
    by_bitrate.max(by_pieces).min(MAX_AHEAD_BYTES)
}

/// Seconds of the next episode fetched ahead of time.
const PREFETCH_SECS: f64 = 45.0;
/// Lower bound for a next-episode prefetch.
const PREFETCH_MIN: u64 = 32 * MIB;
/// Upper bound for a next-episode prefetch.
const PREFETCH_MAX: u64 = 256 * MIB;

/// Bytes of a file's start to fetch before it plays (about [`PREFETCH_SECS`] of video).
pub(crate) fn prefetch_bytes(file_len: u64, duration_secs: Option<f64>) -> u64 {
    let by_bitrate = (bitrate_bps(file_len, duration_secs) * PREFETCH_SECS) as u64;
    by_bitrate.clamp(PREFETCH_MIN, PREFETCH_MAX).min(file_len)
}

/// Number of shadow streams needed so `target` bytes are covered beyond the reader's
/// own [`LIBRQBIT_WINDOW`].
pub(crate) fn shadow_count(target: u64) -> usize {
    let extra = target.saturating_sub(LIBRQBIT_WINDOW);
    usize::try_from(extra.div_ceil(LIBRQBIT_WINDOW))
        .unwrap_or(MAX_SHADOWS)
        .min(MAX_SHADOWS)
}

/// Where shadow `k` (1-based) sits for a reader at `pos`, or `None` past the end
/// (then it is parked on the reader's own position, which adds no new pieces).
pub(crate) fn shadow_position(pos: u64, k: usize, file_len: u64) -> Option<u64> {
    let off = LIBRQBIT_WINDOW.saturating_mul(u64::try_from(k).ok()?);
    let p = pos.checked_add(off)?;
    (p < file_len).then_some(p)
}

/// Opens one more stream on the same file (a shadow).
pub(crate) type ShadowOpener<S> = Box<dyn Fn() -> anyhow::Result<S> + Send>;
/// Current torrent download speed in bytes/s.
pub(crate) type SpeedProbe = Box<dyn Fn() -> f64 + Send>;

/// The player's stream reader plus shadow streams widening librqbit's priority window.
///
/// Generic over the stream type because librqbit's `FileStream` isn't nameable
/// outside the crate (and so tests can use a fake).
pub(crate) struct ReadAheadStream<S> {
    main: S,
    shadows: Vec<(S, u64)>,
    open_shadow: ShadowOpener<S>,
    download_bps: SpeedProbe,
    key: (usize, usize),
    durations: DurationMap,
    file_len: u64,
    piece_len: u64,
    position: u64,
    read_total: u64,
    last_reposition: Option<u64>,
    last_plan: Option<Instant>,
}

impl<S: AsyncRead + AsyncSeek + Unpin> ReadAheadStream<S> {
    /// Wraps `main`, already seeked to `start`, for file `key.1` of torrent `key.0`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        main: S,
        start: u64,
        file_len: u64,
        piece_len: u64,
        key: (usize, usize),
        durations: DurationMap,
        open_shadow: ShadowOpener<S>,
        download_bps: SpeedProbe,
    ) -> Self {
        Self {
            main,
            shadows: Vec::new(),
            open_shadow,
            download_bps,
            key,
            durations,
            file_len,
            piece_len,
            position: start,
            read_total: 0,
            last_reposition: None,
            last_plan: None,
        }
    }

    /// Number of shadow streams currently open.
    #[cfg(test)]
    pub(crate) fn shadow_positions(&self) -> Vec<u64> {
        self.shadows.iter().map(|(_, p)| *p).collect()
    }

    fn replan(&mut self) {
        let duration = self
            .durations
            .read()
            .ok()
            .and_then(|m| m.get(&self.key).copied());
        let bitrate = bitrate_bps(self.file_len, duration);
        let target = target_ahead_bytes(bitrate, (self.download_bps)(), self.piece_len);
        let wanted = shadow_count(target);
        if wanted != self.shadows.len() {
            tracing::debug!(
                torrent = self.key.0,
                file = self.key.1,
                bitrate_kbps = bitrate / 1024.0,
                ahead_mib = target / MIB,
                shadows = wanted,
                "read-ahead window"
            );
        }
        while self.shadows.len() < wanted {
            match (self.open_shadow)() {
                // A new librqbit stream starts at 0; `reposition` moves it.
                Ok(s) => self.shadows.push((s, 0)),
                Err(e) => {
                    tracing::debug!(error = %e, "couldn't open read-ahead stream");
                    break;
                }
            }
        }
        self.shadows.truncate(wanted);
        self.last_reposition = None;
    }

    fn reposition(&mut self) {
        let pos = self.position;
        for (i, (s, at)) in self.shadows.iter_mut().enumerate() {
            let target = shadow_position(pos, i + 1, self.file_len).unwrap_or(pos);
            // Seeking a librqbit stream only moves its window; it is synchronous.
            if *at != target && Pin::new(s).start_seek(SeekFrom::Start(target)).is_ok() {
                *at = target;
            }
        }
        self.last_reposition = Some(pos);
    }

    fn after_read(&mut self, n: u64) {
        self.position = self.position.saturating_add(n);
        self.read_total = self.read_total.saturating_add(n);
        if self.read_total < ACTIVATE_AFTER_BYTES {
            return;
        }
        if self.last_plan.is_none_or(|t| t.elapsed() >= REPLAN_EVERY) {
            self.last_plan = Some(Instant::now());
            self.replan();
        }
        let pos = self.position;
        let moved = self
            .last_reposition
            .is_none_or(|last| pos.abs_diff(last) >= REPOSITION_STEP);
        if moved && !self.shadows.is_empty() {
            self.reposition();
        }
    }
}

impl<S: AsyncRead + AsyncSeek + Unpin> AsyncRead for ReadAheadStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let res = Pin::new(&mut this.main).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = &res {
            let n = buf.filled().len().saturating_sub(before);
            if n > 0 {
                this.after_read(n as u64);
            }
        }
        res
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
    fn remux_gets_a_wide_window_when_the_swarm_keeps_up() {
        // ~8.5 MiB/s 4K remux, swarm delivering 20 MiB/s, 16 MiB pieces.
        let bitrate = 8.5 * MIB as f64;
        let target = target_ahead_bytes(bitrate, 20.0 * MIB as f64, 16 * MIB);
        assert_eq!(target, (bitrate * AHEAD_SECS_HEALTHY) as u64);
        // ~382 MiB → reader window + 11 shadows.
        assert_eq!(shadow_count(target), 11);
    }

    #[test]
    fn slow_swarm_keeps_the_window_tight() {
        let bitrate = 8.5 * MIB as f64;
        let target = target_ahead_bytes(bitrate, 5.0 * MIB as f64, 16 * MIB);
        assert_eq!(target, (bitrate * AHEAD_SECS_TIGHT) as u64);
        assert!(shadow_count(target) < 4);
    }

    #[test]
    fn small_files_need_no_shadows_but_big_pieces_still_get_some() {
        // 1.2 GiB 45-min episode: ~0.45 MiB/s, 1 MiB pieces → 32 MiB window is plenty.
        let bitrate = bitrate_bps(1229 * MIB, Some(2700.0));
        assert_eq!(
            shadow_count(target_ahead_bytes(bitrate, 10.0 * MIB as f64, MIB)),
            0
        );
        // Same file with 16 MiB pieces: keep 4 pieces (64 MiB) requested → 1 shadow.
        assert_eq!(
            shadow_count(target_ahead_bytes(bitrate, 10.0 * MIB as f64, 16 * MIB)),
            1
        );
    }

    #[test]
    fn prefetch_covers_the_first_45_seconds_within_bounds() {
        // 2 GiB, 50 min episode: ~0.68 MiB/s -> ~31 MiB, raised to the 32 MiB floor.
        assert_eq!(prefetch_bytes(2048 * MIB, Some(3000.0)), 32 * MIB);
        // 12 GiB, 50 min 4K episode: ~4.1 MiB/s -> ~184 MiB.
        let got = prefetch_bytes(12 * 1024 * MIB, Some(3000.0));
        assert!(got > 150 * MIB && got < 200 * MIB, "{got}");
        // Capped, and never more than the file.
        assert_eq!(prefetch_bytes(80 * 1024 * MIB, Some(600.0)), 256 * MIB);
        assert_eq!(prefetch_bytes(10 * MIB, None), 10 * MIB);
    }

    #[test]
    fn window_is_capped() {
        let target = target_ahead_bytes(1e12, 1e13, 16 * MIB);
        assert_eq!(target, MAX_AHEAD_BYTES);
        assert!(shadow_count(target) <= MAX_SHADOWS);
        assert_eq!(shadow_count(u64::MAX), MAX_SHADOWS);
    }

    #[test]
    fn shadows_line_up_after_the_reader_and_park_at_eof() {
        let len = 200 * MIB;
        assert_eq!(shadow_position(10 * MIB, 1, len), Some(42 * MIB));
        assert_eq!(shadow_position(10 * MIB, 2, len), Some(74 * MIB));
        assert_eq!(shadow_position(180 * MIB, 1, len), None);
        assert_eq!(shadow_position(u64::MAX - 1, 1, len), None);
    }

    /// Endless zero stream that only tracks seeks (stands in for librqbit's `FileStream`).
    struct Zeros;

    impl AsyncRead for Zeros {
        fn poll_read(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            let n = buf.remaining();
            buf.put_slice(&vec![0u8; n]);
            Poll::Ready(Ok(()))
        }
    }

    impl AsyncSeek for Zeros {
        fn start_seek(self: Pin<&mut Self>, _pos: SeekFrom) -> std::io::Result<()> {
            Ok(())
        }
        fn poll_complete(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
        ) -> Poll<std::io::Result<u64>> {
            Poll::Ready(Ok(0))
        }
    }

    #[tokio::test]
    #[allow(clippy::expect_used)]
    async fn reader_opens_shadows_ahead_of_itself_once_playing() {
        use tokio::io::AsyncReadExt;
        let durations: DurationMap = Arc::default();
        let file_len = 40 * 1024 * MIB;
        // 40 GiB over 1 h ≈ 11.4 MiB/s; swarm at 30 MiB/s → healthy 45 s window.
        durations.write().expect("lock").insert((3, 1), 3600.0);
        let start = 100 * MIB;
        let mut r = ReadAheadStream::new(
            Zeros,
            start,
            file_len,
            4 * MIB,
            (3, 1),
            durations,
            Box::new(|| Ok(Zeros)),
            Box::new(|| 30.0 * MIB as f64),
        );
        let mut buf = vec![0u8; 256 * 1024];
        // An index probe (< 4 MiB) opens nothing.
        r.read_exact(&mut buf).await.expect("read");
        assert!(r.shadow_positions().is_empty());
        for _ in 0..16 {
            r.read_exact(&mut buf).await.expect("read");
        }
        let pos = start + 17 * 256 * 1024;
        let shadows = r.shadow_positions();
        let expected = shadow_count(target_ahead_bytes(
            bitrate_bps(file_len, Some(3600.0)),
            30.0 * MIB as f64,
            4 * MIB,
        ));
        assert!(expected >= 10, "expected a wide window, got {expected}");
        assert_eq!(shadows.len(), expected);
        // Shadows follow the reader in REPOSITION_STEP increments.
        for (i, p) in shadows.iter().enumerate() {
            let ideal = pos + LIBRQBIT_WINDOW * (i as u64 + 1);
            assert!(
                ideal.abs_diff(*p) < REPOSITION_STEP,
                "shadow {i} at {p}, ideal {ideal}"
            );
        }
        // After the reader moves on by more than a step, they move too.
        for _ in 0..12 {
            r.read_exact(&mut buf).await.expect("read");
        }
        let pos = pos + 12 * 256 * 1024;
        let first = r.shadow_positions()[0];
        assert!((pos + LIBRQBIT_WINDOW).abs_diff(first) < REPOSITION_STEP);
    }
}
