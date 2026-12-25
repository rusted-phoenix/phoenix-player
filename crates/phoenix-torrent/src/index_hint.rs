//! Fetches the index of a long MP4 alongside its beginning.
//!
//! A player reads the start of the file, finds there that the index (`moov`) comes after the
//! media, and only then asks for it. The end of every file is fetched early anyway, but the
//! index of a long film is several times larger than that. The first block to arrive tells
//! where it starts long before its piece is complete, so both can come at once. That block
//! isn't verified yet and anyone in the swarm may have made it up: it only decides what is
//! fetched early, the player never gets to see it.

use crate::readahead::TAIL_BYTES;
use crate::warm::warm_demand;
use librqbit::ManagedTorrent;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

/// Read from the start of the file: one block, which holds the first headers.
const HEAD_BYTES: u64 = 16 * 1024;
/// Most to fetch for an index: that of a four-hour film has about 10 MiB.
const MAX_INDEX_BYTES: u64 = 16 * 1024 * 1024;
/// How often to look whether the first block is here.
const LOOK_EVERY: Duration = Duration::from_millis(20);
/// After this the player has long found out by itself.
const GIVE_UP_AFTER: Duration = Duration::from_secs(30);

/// Where the index is if the file starting with `head` is an MP4 that has a long one at the
/// end. A short one comes early enough with the end of the file.
fn index_range(head: &[u8], file_len: u64) -> Option<Range<u64>> {
    if head.get(4..8) != Some(b"ftyp") {
        return None;
    }
    let start = mp4_moov(head)?;
    let long = start.saturating_add(TAIL_BYTES) < file_len;
    (start >= HEAD_BYTES && long)
        .then(|| start..start.saturating_add(MAX_INDEX_BYTES).min(file_len))
}

/// The first byte after an MP4's media data when its index doesn't come before that.
fn mp4_moov(head: &[u8]) -> Option<u64> {
    let mut at = 0u64;
    loop {
        let b = head.get(usize::try_from(at).ok()?..)?;
        let size = u64::from(u32::from_be_bytes(b.get(..4)?.try_into().ok()?));
        let size = match size {
            // To the end of the file: nothing comes after.
            0 => return None,
            1 => u64::from_be_bytes(b.get(8..16)?.try_into().ok()?),
            n => n,
        };
        if size < 8 {
            return None;
        }
        let end = at.checked_add(size)?;
        match b.get(4..8)? {
            b"moov" => return None,
            b"mdat" => return Some(end),
            _ => at = end,
        }
    }
}

/// Waits for the first block of the file, then fetches the index it points to. Ends early
/// when dropped: the player asks for the index itself once it knows.
pub(crate) async fn fetch_index(handle: Arc<ManagedTorrent>, file: usize, file_len: u64) {
    let work = async {
        let mut head = vec![0u8; usize::try_from(HEAD_BYTES.min(file_len)).unwrap_or(0)];
        while !handle.peek_unverified(file, 0, &mut head).ok()? {
            tokio::time::sleep(LOOK_EVERY).await;
        }
        let range = index_range(&head, file_len)?;
        let demand = warm_demand(&range);
        let mut index = handle.stream_from(file, range.start, demand).await.ok()?;
        let len = range.end - range.start;
        let read = tokio::io::AsyncReadExt::take(&mut index, len);
        tokio::io::copy(&mut { read }, &mut tokio::io::sink())
            .await
            .ok()
    };
    let _ = tokio::time::timeout(GIVE_UP_AFTER, work).await;
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn mp4_box(kind: &[u8; 4], size: u32, content: &[u8]) -> Vec<u8> {
        [&size.to_be_bytes(), &kind[..], content].concat()
    }

    fn ftyp() -> Vec<u8> {
        mp4_box(b"ftyp", 16, b"isom\0\0\x02\0")
    }

    #[test]
    fn a_long_index_after_the_media_is_found() {
        let media = 1_500_000_000u32;
        let head = [
            ftyp(),
            mp4_box(b"free", 8, b""),
            mp4_box(b"mdat", media, &[7; 99]),
        ]
        .concat();
        let at = 24 + u64::from(media);
        let len = at + 7_000_000;
        assert_eq!(index_range(&head, len), Some(at..len));
        // A short one is fetched anyway.
        assert_eq!(index_range(&head, at + TAIL_BYTES), None);
        assert_eq!(index_range(&head, at), None);
        // Not without end when the header lies.
        assert_eq!(index_range(&head, 9 * GIB), Some(at..at + MAX_INDEX_BYTES));
    }

    #[test]
    fn media_over_4_gib_has_a_long_size() {
        let mut head = [ftyp(), mp4_box(b"mdat", 1, &(6 * GIB).to_be_bytes())].concat();
        head.extend([0; 40]);
        let (at, len) = (6 * GIB + 16, 6 * GIB + 8_000_000);
        assert_eq!(index_range(&head, len), Some(at..len));
    }

    #[test]
    fn nothing_is_fetched_without_an_index_at_the_end() {
        let moov = mp4_box(b"moov", 900_000, &[0; 50]);
        let head = [ftyp(), moov, mp4_box(b"mdat", 9, b"x")].concat();
        assert_eq!(index_range(&head, GIB), None);
        // Media to the end of the file, and a size that makes no sense.
        for size in [0, 3] {
            let head = [ftyp(), mp4_box(b"mdat", size, &[0; 50])].concat();
            assert_eq!(index_range(&head, GIB), None);
        }
        // Not an MP4, or cut off.
        assert_eq!(
            index_range(&[0x1A, 0x45, 0xDF, 0xA3, 0, 0, 0, 9, 9], GIB),
            None
        );
        assert_eq!(index_range(&ftyp(), GIB), None);
        assert_eq!(index_range(&[], GIB), None);
    }

    /// Whatever a stranger sends, it is only a guess: no panic, nothing outside the file.
    #[test]
    fn nonsense_is_harmless() {
        let good = [
            ftyp(),
            mp4_box(b"free", 8, b""),
            mp4_box(b"mdat", 1, &GIB.to_be_bytes()),
        ]
        .concat();
        let mut seed = 7u64;
        for round in 0..20_000 {
            let mut head = good.clone();
            for _ in 0..=round % 5 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let at = (seed >> 33) as usize % head.len();
                head[at] = (seed >> 24) as u8;
            }
            head.truncate(head.len() - (seed >> 40) as usize % head.len());
            if let Some(r) = index_range(&head, 2 * GIB) {
                assert!(r.start < r.end && r.end <= 2 * GIB, "{r:?}");
            }
        }
    }
}
