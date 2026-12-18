//! Warming a backup stream: fetch and read the parts of a file a player needs first,
//! so a stalled stream can be swapped for one that is known to play (ADR 0052).
//!
//! Reading through librqbit `FileStream`s does two things at once: an open stream makes
//! the torrent fetch the 32 MiB after its position first (see `readahead.rs`), and a
//! finished read proves the bytes are on disk.

use std::io::SeekFrom;
use std::ops::Range;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeek, AsyncSeekExt};
use tokio::task::JoinSet;

const MIB: u64 = 1024 * 1024;

/// Bytes read at each end of the file: headers, and indexes kept at the end
/// (MKV cues, an MP4 `moov` written last).
pub const WARM_EDGE_BYTES: u64 = 4 * MIB;

/// Bytes read where playback continues.
pub const WARM_AT_BYTES: u64 = 8 * MIB;

/// Byte ranges a player reads first when it opens a `file_len`-byte file and seeks
/// to `position_fraction` (0..=1) of it: the start, the end, and the stretch from
/// the position on. Overlapping ranges are merged; all lie inside the file.
pub fn warm_ranges(file_len: u64, position_fraction: f64) -> Vec<Range<u64>> {
    if file_len == 0 {
        return Vec::new();
    }
    let fraction = if position_fraction.is_finite() {
        position_fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    // Rounded down; a fraction of a big file fits in u64 well before precision matters.
    let at = ((file_len as f64) * fraction) as u64;
    let at = at.min(file_len.saturating_sub(1));
    let mut ranges = vec![
        0..WARM_EDGE_BYTES.min(file_len),
        file_len.saturating_sub(WARM_EDGE_BYTES)..file_len,
        at..at.saturating_add(WARM_AT_BYTES).min(file_len),
    ];
    ranges.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<u64>> = Vec::with_capacity(ranges.len());
    for r in ranges {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

/// Reads every range in `ranges` through its own stream from `open`, all at once.
///
/// `true` once all of them were read in full within `timeout`; `false` when time ran
/// out, a stream couldn't be opened or a read failed (the torrent was stopped, the
/// file is shorter than a range). Streams are dropped before returning.
pub(crate) async fn read_ranges<S, F, Fut>(
    open: F,
    ranges: &[Range<u64>],
    timeout: Duration,
) -> bool
where
    S: AsyncRead + AsyncSeek + Unpin + Send + 'static,
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<S>>,
{
    let work = async {
        let mut reads = JoinSet::new();
        for r in ranges.iter().filter(|r| r.end > r.start) {
            let Ok(mut stream) = open().await else {
                return false;
            };
            let (start, len) = (r.start, r.end - r.start);
            reads.spawn(async move {
                stream.seek(SeekFrom::Start(start)).await?;
                let copied =
                    tokio::io::copy(&mut (&mut stream).take(len), &mut tokio::io::sink()).await?;
                Ok::<bool, std::io::Error>(copied == len)
            });
        }
        while let Some(done) = reads.join_next().await {
            if !matches!(done, Ok(Ok(true))) {
                return false;
            }
        }
        true
    };
    // Dropping the JoinSet on timeout aborts the reads and closes their streams.
    tokio::time::timeout(timeout, work).await.unwrap_or(false)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::single_range_in_vec_init)]

    use super::*;
    use std::io::Cursor;
    use std::pin::Pin;
    use std::task::{Context, Poll};

    #[test]
    fn a_big_file_warms_both_ends_and_the_playback_position() {
        let len = 1000 * MIB;
        assert_eq!(
            warm_ranges(len, 0.5),
            vec![0..4 * MIB, 500 * MIB..508 * MIB, 996 * MIB..1000 * MIB,]
        );
    }

    #[test]
    fn ranges_that_touch_are_merged_and_stay_inside_the_file() {
        let len = 1000 * MIB;
        // At the start: the position's range overlaps the head.
        assert_eq!(
            warm_ranges(len, 0.0),
            vec![0..8 * MIB, 996 * MIB..1000 * MIB]
        );
        // Near the end: the position's range runs into the tail and stops at the end.
        assert_eq!(
            warm_ranges(len, 0.995),
            vec![0..4 * MIB, 995 * MIB..1000 * MIB]
        );
        // A small file is read once, whole.
        assert_eq!(warm_ranges(3 * MIB, 0.5), vec![0..3 * MIB]);
    }

    #[test]
    fn odd_positions_fall_back_to_the_start() {
        let len = 100 * MIB;
        assert_eq!(warm_ranges(len, f64::NAN), warm_ranges(len, 0.0));
        assert_eq!(warm_ranges(len, -1.0), warm_ranges(len, 0.0));
        assert_eq!(warm_ranges(len, 7.0), warm_ranges(len, 1.0));
        assert!(warm_ranges(0, 0.5).is_empty());
    }

    /// A file of `len` zero bytes whose reads at or past `stuck_at` never finish
    /// (pieces nobody can supply).
    struct Partial {
        inner: Cursor<Vec<u8>>,
        stuck_at: u64,
    }

    impl AsyncRead for Partial {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            let pos = self.inner.position();
            if pos >= self.stuck_at {
                return Poll::Pending;
            }
            // Never hand out bytes from the missing part.
            let len = self.inner.get_ref().len() as u64;
            let end = len.min(self.stuck_at);
            let n = usize::try_from(end.saturating_sub(pos))
                .unwrap()
                .min(buf.remaining());
            let from = usize::try_from(pos).unwrap();
            buf.put_slice(&self.inner.get_ref()[from..from + n]);
            self.inner.set_position(pos + n as u64);
            Poll::Ready(Ok(()))
        }
    }

    impl AsyncSeek for Partial {
        fn start_seek(mut self: Pin<&mut Self>, pos: SeekFrom) -> std::io::Result<()> {
            Pin::new(&mut self.inner).start_seek(pos)
        }
        fn poll_complete(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
        ) -> Poll<std::io::Result<u64>> {
            Pin::new(&mut self.inner).poll_complete(cx)
        }
    }

    fn opener(
        len: usize,
        stuck_at: u64,
    ) -> impl Fn() -> std::future::Ready<anyhow::Result<Partial>> {
        move || {
            std::future::ready(Ok(Partial {
                inner: Cursor::new(vec![0; len]),
                stuck_at,
            }))
        }
    }

    #[tokio::test]
    async fn ready_only_when_every_range_arrives() {
        let wait = Duration::from_millis(200);
        let ranges = [0..100, 900..1000];
        assert!(read_ranges(opener(1000, u64::MAX), &ranges, wait).await);
        // The end never arrives: not ready, and it gives up at the timeout.
        assert!(!read_ranges(opener(1000, 950), &ranges, wait).await);
        // A range past the end of the file can't be read in full.
        assert!(!read_ranges(opener(1000, u64::MAX), &[900..1100], wait).await);
    }

    #[tokio::test]
    async fn a_stream_that_cannot_open_is_not_ready() {
        let fail = || std::future::ready(Err::<Partial, _>(anyhow::anyhow!("stopped")));
        assert!(!read_ranges(fail, &[0..10], Duration::from_millis(200)).await);
    }
}
