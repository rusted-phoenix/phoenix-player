//! Just enough of the ISO base media file format (fragmented MP4) to move a segment
//! in time: each ffmpeg run of a whole-film conversion starts each track's clock at 0,
//! so a segment's decode times (`tfdt`, and `sidx` if any) are moved to the film's.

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

/// One track of an init segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Track {
    /// Ticks per second.
    pub(crate) scale: u32,
    /// A video track (handler `vide`).
    pub(crate) video: bool,
}

/// The tracks (by track ID) of a complete init segment (`ftyp` + `moov`); `None`
/// while it is incomplete or not one.
pub(crate) fn tracks(init: &[u8]) -> Option<HashMap<u32, Track>> {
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
        let parts = boxes(init, mdia.payload, mdia.end)?;
        let mdhd = child(&parts, b"mdhd")?;
        let scale = match init.get(mdhd.payload)? {
            1 => read_u32(init, mdhd.payload + 20)?,
            _ => read_u32(init, mdhd.payload + 12)?,
        };
        // version/flags, pre_defined, handler_type.
        let video = child(&parts, b"hdlr")
            .and_then(|h| init.get(h.payload + 8..h.payload + 12))
            .is_some_and(|t| t == b"vide");
        out.insert(id, Track { scale, video });
    }
    (!out.is_empty()).then_some(out)
}

/// Adds `by` to the decode time stored after a full box header at `at`: 64-bit when
/// `version` is 1, else 32-bit. `None` when it would go below 0 or not fit.
fn add_time(buf: &mut [u8], at: usize, version: u8, by: i64) -> Option<()> {
    if version == 1 {
        let t = read_u64(buf, at)?.checked_add_signed(by)?;
        buf.get_mut(at..at + 8)?.copy_from_slice(&t.to_be_bytes());
    } else {
        let t = u64::from(read_u32(buf, at)?).checked_add_signed(by)?;
        let t = u32::try_from(t).ok()?;
        buf.get_mut(at..at + 4)?.copy_from_slice(&t.to_be_bytes());
    }
    Some(())
}

fn read_time(buf: &[u8], at: usize, version: u8) -> Option<i64> {
    let t = if version == 1 {
        read_u64(buf, at)?
    } else {
        u64::from(read_u32(buf, at)?)
    };
    i64::try_from(t).ok()
}

/// Composition offset of the first sample of a `trun` (0 when it has none).
fn first_composition_offset(buf: &[u8], trun_payload: usize) -> Option<i64> {
    let flags = read_u32(buf, trun_payload)? & 0x00FF_FFFF;
    if flags & 0x800 == 0 || read_u32(buf, trun_payload + 4)? == 0 {
        return Some(0);
    }
    let optional = [0x1, 0x4, 0x100, 0x200, 0x400];
    let skip = optional.iter().filter(|&&f| flags & f != 0).count();
    let raw = read_u32(buf, trun_payload + 8 + 4 * skip)?;
    Some(if *buf.get(trun_payload)? == 1 {
        i64::from(i32::from_be_bytes(raw.to_be_bytes()))
    } else {
        i64::from(raw)
    })
}

/// Moves the media segment `seg` (`moof` + `mdat` pairs) from the clock of the run that
/// wrote it to the film's. Video: the segment's first frame (a key frame) is shown at
/// `video_at` seconds. Other tracks (audio): the run's clock started at `other_at`.
///
/// Video is placed by its key frame because its decode times can be off: Matroska
/// stores none, and ffmpeg's guesses go wrong after a seek into an open GOP. Audio is
/// converted from the exact seek point, so its clock is right. `None` (the buffer may
/// be partly changed: don't serve it) when it isn't such a segment or a time would not
/// fit.
pub(crate) fn shift(
    seg: &mut [u8],
    tracks: &HashMap<u32, Track>,
    video_at: f64,
    other_at: f64,
) -> Option<()> {
    let top = boxes(seg, 0, seg.len())?;
    // (tfdt position, version, track) of every track fragment.
    let mut times = Vec::new();
    // Each video track's first frame: decode time + composition offset, in ticks.
    let mut first_shown: HashMap<u32, i64> = HashMap::new();
    for b in top.iter().filter(|b| &b.kind == b"moof") {
        for traf in boxes(seg, b.payload, b.end)?
            .iter()
            .filter(|t| &t.kind == b"traf")
        {
            let inner = boxes(seg, traf.payload, traf.end)?;
            let id = read_u32(seg, child(&inner, b"tfhd")?.payload + 4)?;
            let tfdt = child(&inner, b"tfdt")?;
            let version = *seg.get(tfdt.payload)?;
            times.push((tfdt.payload, version, id));
            if tracks.get(&id)?.video && !first_shown.contains_key(&id) {
                let cto = match child(&inner, b"trun") {
                    Some(trun) => first_composition_offset(seg, trun.payload)?,
                    None => 0,
                };
                let decoded = read_time(seg, tfdt.payload + 4, version)?;
                first_shown.insert(id, decoded + cto);
            }
        }
    }
    if times.is_empty() {
        return None;
    }
    let ticks = |secs: f64, scale: u32| (secs * f64::from(scale)).round() as i64;
    for (at, version, id) in times {
        let track = tracks.get(&id)?;
        let by = match first_shown.get(&id) {
            Some(shown) => ticks(video_at, track.scale) - shown,
            None => ticks(other_at, track.scale),
        };
        add_time(seg, at + 4, version, by)?;
    }
    for b in top.iter().filter(|b| &b.kind == b"sidx") {
        // version/flags, reference_ID, timescale, earliest_presentation_time.
        let version = *seg.get(b.payload)?;
        let scale = read_u32(seg, b.payload + 8)?;
        add_time(seg, b.payload + 12, version, ticks(other_at, scale))?;
    }
    Some(())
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

    /// `trak` with a v0 `tkhd` (track `id`), an `mdhd` (`scale`, v0 or v1) and a
    /// `hdlr` of `kind`.
    fn trak(id: u32, scale: u32, v1: bool, kind: &[u8; 4]) -> Vec<u8> {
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
        let hdlr = full(0, &[&[0; 4][..], kind, &[0; 13]].concat());
        let mdia = mk(b"mdia", &[mk(b"mdhd", &mdhd), mk(b"hdlr", &hdlr)].concat());
        mk(b"trak", &[mk(b"tkhd", &full(0, &tkhd)), mdia].concat())
    }

    fn init() -> Vec<u8> {
        let moov = mk(
            b"moov",
            &[
                mk(b"mvhd", &[0; 100]),
                trak(1, 90_000, false, b"vide"),
                trak(2, 48_000, true, b"soun"),
            ]
            .concat(),
        );
        [mk(b"ftyp", b"iso5\0\0\0\x01"), moov].concat()
    }

    /// A track fragment; `cto`: the first sample's composition offset, if any.
    fn traf(id: u32, tfdt: Vec<u8>, cto: Option<u32>) -> Vec<u8> {
        let tfhd = full(0, &id.to_be_bytes());
        let trun = match cto {
            // flags: data offset, sample duration, composition offsets; 2 samples.
            Some(c) => [
                vec![0, 0, 0x09, 0x01],
                2u32.to_be_bytes().to_vec(),
                vec![0, 0, 0, 0x60],
                vec![0, 0, 0x0E, 0x10],
                c.to_be_bytes().to_vec(),
                vec![0; 8],
            ]
            .concat(),
            None => vec![0; 12],
        };
        mk(
            b"traf",
            &[mk(b"tfhd", &tfhd), mk(b"tfdt", &tfdt), mk(b"trun", &trun)].concat(),
        )
    }

    fn moof(video_t: u64, audio_t: u32, cto: u32) -> Vec<u8> {
        mk(
            b"moof",
            &[
                mk(b"mfhd", &full(0, &1u32.to_be_bytes())),
                traf(1, full(1, &video_t.to_be_bytes()), Some(cto)),
                traf(2, full(0, &audio_t.to_be_bytes()), None),
            ]
            .concat(),
        )
    }

    fn segment(video_t: u64, audio_t: u32) -> Vec<u8> {
        [
            mk(b"styp", b"msdh\0\0\0\0"),
            moof(video_t, audio_t, 7_500),
            mk(b"mdat", &[7; 32]),
        ]
        .concat()
    }

    fn tfdts(seg: &[u8]) -> Vec<u64> {
        let top = boxes(seg, 0, seg.len()).unwrap();
        top.iter()
            .filter(|b| &b.kind == b"moof")
            .flat_map(|moof| boxes(seg, moof.payload, moof.end).unwrap())
            .filter(|b| &b.kind == b"traf")
            .map(|t| {
                let inner = boxes(seg, t.payload, t.end).unwrap();
                let d = child(&inner, b"tfdt").unwrap();
                read_time(seg, d.payload + 4, seg[d.payload]).unwrap() as u64
            })
            .collect()
    }

    #[test]
    fn the_init_segment_gives_each_track_its_timescale_and_kind() {
        let t = tracks(&init()).unwrap();
        assert_eq!(
            t.get(&1),
            Some(&Track {
                scale: 90_000,
                video: true
            })
        );
        assert_eq!(
            t.get(&2),
            Some(&Track {
                scale: 48_000,
                video: false
            })
        );
        // Cut short (still being written): not used yet.
        let whole = init();
        assert!(tracks(&whole[..whole.len() - 3]).is_none());
        assert!(tracks(b"").is_none());
    }

    #[test]
    fn a_segment_moves_to_film_time_track_by_track() {
        let t = tracks(&init()).unwrap();
        // Segment 1 of a run from 1140 s: its key frame is decoded 4 s into the run and
        // shown 7500 ticks later; it belongs at 1144 s. Audio runs from 1140 s.
        let mut seg = segment(4 * 90_000, 4 * 48_000);
        let before = seg.clone();
        shift(&mut seg, &t, 1144.0, 1140.0).unwrap();
        assert_eq!(seg.len(), before.len());
        assert_eq!(tfdts(&seg), [1144 * 90_000 - 7_500, 1144 * 48_000]);
        // Only the times changed.
        let changed = seg.iter().zip(&before).filter(|(a, b)| a != b).count();
        assert!(changed <= 8, "{changed} bytes changed");

        // Video decode times that ffmpeg guessed 0.09 s late: the key frame still lands
        // where the playlist says (a copied film's key frame, between whole seconds).
        let mut seg = segment(4 * 90_000 + 8_100, 4 * 48_000);
        shift(&mut seg, &t, 1143.805, 1139.805).unwrap();
        assert_eq!(tfdts(&seg), [102_942_450 - 7_500, 54_902_640]);
    }

    #[test]
    fn joined_files_keep_their_spacing() {
        let t = tracks(&init()).unwrap();
        // Two key frame files of one run joined into one segment.
        let mut seg = [
            moof(0, 0, 7_500),
            mk(b"mdat", &[1; 8]),
            moof(2 * 90_000, 2 * 48_000, 22_500),
            mk(b"mdat", &[1; 8]),
        ]
        .concat();
        shift(&mut seg, &t, 10.0, 10.0).unwrap();
        assert_eq!(
            tfdts(&seg),
            [900_000 - 7_500, 480_000, 1_080_000 - 7_500, 576_000]
        );
    }

    #[test]
    fn a_time_that_does_not_fit_or_a_strange_segment_is_refused() {
        let t = tracks(&init()).unwrap();
        // 32-bit audio time at 48 kHz holds about 24 hours.
        let mut seg = segment(0, 0);
        assert!(shift(&mut seg, &t, 100_000.0, 100_000.0).is_none());
        let mut unknown_track = segment(0, 0);
        let only_video = HashMap::from([(
            1,
            Track {
                scale: 90_000,
                video: true,
            },
        )]);
        assert!(shift(&mut unknown_track, &only_video, 4.0, 4.0).is_none());
        let mut junk = vec![0, 0, 0, 3, b'x'];
        assert!(shift(&mut junk, &t, 4.0, 4.0).is_none());
        let mut no_moof = mk(b"mdat", &[1; 8]);
        assert!(shift(&mut no_moof, &t, 4.0, 4.0).is_none());
    }
}
