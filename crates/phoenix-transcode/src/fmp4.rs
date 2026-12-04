//! Just enough of the ISO base media file format (fragmented MP4) to move a segment
//! in time: each ffmpeg run of a whole-film conversion starts its clock at 0, so a
//! segment's decode times (`tfdt`, and `sidx` if any) are shifted to the film's time.

use std::collections::HashMap;

/// One box: its type and where its payload (after the header) lies in the buffer.
struct Box_ {
    kind: [u8; 4],
    payload: usize,
    end: usize,
}

/// The boxes directly inside `buf[from..to]`; `None` if one runs past `to`.
fn boxes(buf: &[u8], from: usize, to: usize) -> Option<Vec<Box_>> {
    let mut out = Vec::new();
    let mut at = from;
    while at < to {
        let header = buf.get(at..at + 8)?;
        let size32 = u32::from_be_bytes(header[..4].try_into().ok()?);
        let kind: [u8; 4] = header[4..8].try_into().ok()?;
        let (size, header_len) = match size32 {
            0 => (to - at, 8),
            1 => {
                let large = buf.get(at + 8..at + 16)?;
                (
                    usize::try_from(u64::from_be_bytes(large.try_into().ok()?)).ok()?,
                    16,
                )
            }
            n => (usize::try_from(n).ok()?, 8),
        };
        let end = at.checked_add(size)?;
        if size < header_len || end > to {
            return None;
        }
        out.push(Box_ {
            kind,
            payload: at + header_len,
            end,
        });
        at = end;
    }
    Some(out)
}

fn read_u32(buf: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(buf.get(at..at + 4)?.try_into().ok()?))
}

fn read_u64(buf: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(buf.get(at..at + 8)?.try_into().ok()?))
}

fn child<'a>(list: &'a [Box_], kind: &[u8; 4]) -> Option<&'a Box_> {
    list.iter().find(|b| &b.kind == kind)
}

/// Timescale of each track (by track ID) of a complete init segment (`ftyp` +
/// `moov`); `None` while it is incomplete or not one.
pub(crate) fn timescales(init: &[u8]) -> Option<HashMap<u32, u32>> {
    let top = boxes(init, 0, init.len())?;
    let moov = child(&top, b"moov")?;
    let mut out = HashMap::new();
    for trak in boxes(init, moov.payload, moov.end)?
        .iter()
        .filter(|b| &b.kind == b"trak")
    {
        let inner = boxes(init, trak.payload, trak.end)?;
        let tkhd = child(&inner, b"tkhd")?;
        let id = match init.get(tkhd.payload)? {
            1 => read_u32(init, tkhd.payload + 20)?,
            _ => read_u32(init, tkhd.payload + 12)?,
        };
        let mdia = child(&inner, b"mdia")?;
        let mdhd = boxes(init, mdia.payload, mdia.end)?
            .into_iter()
            .find(|b| &b.kind == b"mdhd")?;
        let scale = match init.get(mdhd.payload)? {
            1 => read_u32(init, mdhd.payload + 20)?,
            _ => read_u32(init, mdhd.payload + 12)?,
        };
        out.insert(id, scale);
    }
    (!out.is_empty()).then_some(out)
}

/// Adds `by` to the decode time stored after a full box header at `at`: 64-bit when
/// `version` is 1, else 32-bit. `None` on overflow.
fn add_time(buf: &mut [u8], at: usize, version: u8, by: u64) -> Option<()> {
    if version == 1 {
        let t = read_u64(buf, at)?.checked_add(by)?;
        buf.get_mut(at..at + 8)?.copy_from_slice(&t.to_be_bytes());
    } else {
        let t = u64::from(read_u32(buf, at)?).checked_add(by)?;
        let t = u32::try_from(t).ok()?;
        buf.get_mut(at..at + 4)?.copy_from_slice(&t.to_be_bytes());
    }
    Some(())
}

/// Moves the media segment `seg` (`moof` + `mdat` pairs) `secs` seconds later, with the
/// track timescales of its init segment. `None` (buffer untouched or partly changed:
/// don't serve it) when it isn't such a segment or a time would overflow.
pub(crate) fn shift(seg: &mut [u8], timescales: &HashMap<u32, u32>, secs: u64) -> Option<()> {
    let top = boxes(seg, 0, seg.len())?;
    let mut moved = false;
    for b in &top {
        match &b.kind {
            b"moof" => {
                for traf in boxes(seg, b.payload, b.end)?
                    .iter()
                    .filter(|t| &t.kind == b"traf")
                {
                    let inner = boxes(seg, traf.payload, traf.end)?;
                    let tfhd = child(&inner, b"tfhd")?;
                    let id = read_u32(seg, tfhd.payload + 4)?;
                    let scale = u64::from(*timescales.get(&id)?);
                    let tfdt = child(&inner, b"tfdt")?;
                    let version = *seg.get(tfdt.payload)?;
                    add_time(seg, tfdt.payload + 4, version, secs.checked_mul(scale)?)?;
                    moved = true;
                }
            }
            b"sidx" => {
                // version/flags, reference_ID, timescale, earliest_presentation_time.
                let version = *seg.get(b.payload)?;
                let scale = u64::from(read_u32(seg, b.payload + 8)?);
                add_time(seg, b.payload + 12, version, secs.checked_mul(scale)?)?;
            }
            _ => {}
        }
    }
    moved.then_some(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn mk(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut b = u32::try_from(payload.len() + 8)
            .unwrap()
            .to_be_bytes()
            .to_vec();
        b.extend_from_slice(kind);
        b.extend_from_slice(payload);
        b
    }

    fn full(version: u8, rest: &[u8]) -> Vec<u8> {
        let mut p = vec![version, 0, 0, 0];
        p.extend_from_slice(rest);
        p
    }

    /// `trak` with a v0 `tkhd` (track `id`) and an `mdhd` (`scale`), v0 or v1.
    fn trak(id: u32, scale: u32, v1: bool) -> Vec<u8> {
        let mut tkhd = vec![0u8; 8];
        tkhd.extend_from_slice(&id.to_be_bytes());
        let mdhd = if v1 {
            let mut m = vec![0u8; 16];
            m.extend_from_slice(&scale.to_be_bytes());
            full(1, &m)
        } else {
            let mut m = vec![0u8; 8];
            m.extend_from_slice(&scale.to_be_bytes());
            full(0, &m)
        };
        let mdia = mk(b"mdia", &mk(b"mdhd", &mdhd));
        mk(b"trak", &[mk(b"tkhd", &full(0, &tkhd)), mdia].concat())
    }

    fn init() -> Vec<u8> {
        let moov = mk(
            b"moov",
            &[
                mk(b"mvhd", &[0; 100]),
                trak(1, 90_000, false),
                trak(2, 48_000, true),
            ]
            .concat(),
        );
        [mk(b"ftyp", b"iso5\0\0\0\x01"), moov].concat()
    }

    fn traf(id: u32, tfdt: Vec<u8>) -> Vec<u8> {
        let tfhd = full(0, &id.to_be_bytes());
        mk(
            b"traf",
            &[
                mk(b"tfhd", &tfhd),
                mk(b"tfdt", &tfdt),
                mk(b"trun", &[0; 12]),
            ]
            .concat(),
        )
    }

    fn segment(video_t: u64, audio_t: u32) -> Vec<u8> {
        let moof = mk(
            b"moof",
            &[
                mk(b"mfhd", &full(0, &1u32.to_be_bytes())),
                traf(1, full(1, &video_t.to_be_bytes())),
                traf(2, full(0, &audio_t.to_be_bytes())),
            ]
            .concat(),
        );
        [mk(b"styp", b"msdh\0\0\0\0"), moof, mk(b"mdat", &[7; 32])].concat()
    }

    fn tfdts(seg: &[u8]) -> Vec<u64> {
        let top = boxes(seg, 0, seg.len()).unwrap();
        let moof = child(&top, b"moof").unwrap();
        boxes(seg, moof.payload, moof.end)
            .unwrap()
            .iter()
            .filter(|b| &b.kind == b"traf")
            .map(|t| {
                let inner = boxes(seg, t.payload, t.end).unwrap();
                let d = child(&inner, b"tfdt").unwrap();
                if seg[d.payload] == 1 {
                    read_u64(seg, d.payload + 4).unwrap()
                } else {
                    u64::from(read_u32(seg, d.payload + 4).unwrap())
                }
            })
            .collect()
    }

    #[test]
    fn the_init_segment_gives_each_track_its_timescale() {
        let scales = timescales(&init()).unwrap();
        assert_eq!(scales.get(&1), Some(&90_000));
        assert_eq!(scales.get(&2), Some(&48_000));
        // Cut short (still being written): not used yet.
        let whole = init();
        assert!(timescales(&whole[..whole.len() - 3]).is_none());
        assert!(timescales(b"").is_none());
    }

    #[test]
    fn a_segment_moves_to_film_time_track_by_track() {
        let scales = timescales(&init()).unwrap();
        let mut seg = segment(4 * 90_000, 4 * 48_000);
        let before = seg.clone();
        shift(&mut seg, &scales, 1140).unwrap();
        assert_eq!(seg.len(), before.len());
        assert_eq!(tfdts(&seg), [1144 * 90_000, 1144 * 48_000]);
        // Only the times changed.
        let changed = seg.iter().zip(&before).filter(|(a, b)| a != b).count();
        assert!(changed <= 8, "{changed} bytes changed");
    }

    #[test]
    fn a_time_that_does_not_fit_or_a_strange_segment_is_refused() {
        let scales = timescales(&init()).unwrap();
        // 32-bit audio time at 48 kHz holds about 24 hours.
        let mut seg = segment(0, 0);
        assert!(shift(&mut seg, &scales, 100_000).is_none());
        let mut unknown_track = segment(0, 0);
        assert!(shift(&mut unknown_track, &HashMap::from([(1, 90_000)]), 4).is_none());
        let mut junk = vec![0, 0, 0, 3, b'x'];
        assert!(shift(&mut junk, &scales, 4).is_none());
        let mut no_moof = mk(b"mdat", &[1; 8]);
        assert!(shift(&mut no_moof, &scales, 4).is_none());
    }
}
