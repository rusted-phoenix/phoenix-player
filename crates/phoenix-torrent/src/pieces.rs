//! Which parts of one file are downloaded, for the player's seek bar.
//!
//! The torrent's piece bitfield is folded into a fixed number of equal slices of the
//! file; each slice says how much of its bytes are verified on disk (0 to 255).

/// Byte layout of the torrent around one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileLayout {
    /// Size of every piece but the last.
    pub piece_len: u64,
    /// Size of the whole torrent.
    pub total_len: u64,
    /// Where the file starts in the torrent.
    pub file_offset: u64,
    /// Size of the file.
    pub file_len: u64,
}

/// Splits the file into `slices` equal parts and returns, per part, how much of it the
/// pieces marked in `have` cover: 0 (none) to 255 (all).
///
/// `have(i)` says whether piece `i` is downloaded and verified. A file shorter than
/// `slices` bytes still gets `slices` values; each empty slice reads the piece under it.
pub(crate) fn coverage_slices(
    layout: FileLayout,
    slices: usize,
    have: impl Fn(u64) -> bool,
) -> Vec<u8> {
    let FileLayout {
        piece_len,
        total_len,
        file_offset,
        file_len,
    } = layout;
    if slices == 0 {
        return Vec::new();
    }
    if piece_len == 0 || file_len == 0 {
        return vec![0; slices];
    }
    let n = slices as u128;
    let bound = |i: u128| file_offset + (u128::from(file_len) * i / n) as u64;
    (0..n)
        .map(|i| {
            let (start, end) = (bound(i), bound(i + 1));
            if end <= start {
                return if have(start / piece_len) { 255 } else { 0 };
            }
            let mut covered = 0u64;
            for piece in start / piece_len..=(end - 1) / piece_len {
                if !have(piece) {
                    continue;
                }
                let p_start = piece * piece_len;
                let p_end = (p_start + piece_len).min(total_len);
                covered += end.min(p_end).saturating_sub(start.max(p_start));
            }
            // covered <= end - start, so the value fits in a u8.
            (u128::from(covered) * 255 / u128::from(end - start)) as u8
        })
        .collect()
}

/// Bit `i` of an MSB-first bitfield (BitTorrent's order).
pub(crate) fn bit_msb0(bytes: &[u8], i: u64) -> bool {
    usize::try_from(i / 8)
        .ok()
        .and_then(|byte| bytes.get(byte))
        .is_some_and(|b| b & (0x80 >> (i % 8)) != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(piece_len: u64, total_len: u64, file_offset: u64, file_len: u64) -> FileLayout {
        FileLayout {
            piece_len,
            total_len,
            file_offset,
            file_len,
        }
    }

    #[test]
    fn whole_pieces_map_to_their_slices() {
        // 8 pieces of 100 bytes, one file, 4 slices of two pieces each.
        let have = [true, true, false, false, true, false, false, true];
        let out = coverage_slices(layout(100, 800, 0, 800), 4, |p| have[p as usize]);
        assert_eq!(out, vec![255, 0, 127, 127]);
    }

    #[test]
    fn an_island_after_a_seek_shows_where_it_is() {
        // Start of the file and a run in the middle, nothing else.
        let out = coverage_slices(layout(10, 1000, 0, 1000), 10, |p| {
            p < 5 || (50..70).contains(&p)
        });
        assert_eq!(out, vec![127, 0, 0, 0, 0, 255, 255, 0, 0, 0]);
    }

    #[test]
    fn only_the_files_own_bytes_count() {
        // The file sits from byte 150 to 450 in pieces of 100; piece 1 (100..200) is the
        // only one there, so the first slice (150..250) is half covered.
        let out = coverage_slices(layout(100, 1000, 150, 300), 3, |p| p == 1);
        assert_eq!(out, vec![127, 0, 0]);
        // The neighbours' pieces outside the file don't leak in.
        let out = coverage_slices(layout(100, 1000, 150, 300), 3, |p| p == 0 || p >= 5);
        assert_eq!(out, vec![0, 0, 0]);
    }

    #[test]
    fn the_short_last_piece_counts_only_its_bytes() {
        // 250 bytes in pieces of 100: the last piece is 50 bytes long.
        let out = coverage_slices(layout(100, 250, 0, 250), 5, |p| p == 2);
        assert_eq!(out, vec![0, 0, 0, 0, 255]);
    }

    #[test]
    fn a_file_smaller_than_the_slice_count_reads_the_piece_under_each_slice() {
        let out = coverage_slices(layout(4, 8, 0, 8), 16, |p| p == 1);
        assert_eq!(out.len(), 16);
        assert!(out[..8].iter().all(|&v| v == 0));
        assert!(out[8..].iter().all(|&v| v == 255));
    }

    #[test]
    fn degenerate_layouts_give_empty_slices() {
        assert!(coverage_slices(layout(100, 800, 0, 800), 0, |_| true).is_empty());
        assert_eq!(
            coverage_slices(layout(0, 800, 0, 800), 3, |_| true),
            vec![0; 3]
        );
        assert_eq!(
            coverage_slices(layout(100, 0, 0, 0), 3, |_| true),
            vec![0; 3]
        );
    }

    #[test]
    fn large_files_do_not_overflow() {
        // 60 GiB in 16 MiB pieces, all present.
        let len = 60u64 << 30;
        let out = coverage_slices(layout(16 << 20, len, 0, len), 240, |_| true);
        assert!(out.iter().all(|&v| v == 255));
    }

    #[test]
    fn bits_read_most_significant_first() {
        let bytes = [0b1000_0001, 0b0100_0000];
        let set: Vec<u64> = (0..16).filter(|&i| bit_msb0(&bytes, i)).collect();
        assert_eq!(set, vec![0, 7, 9]);
        assert!(!bit_msb0(&bytes, 99));
    }
}
