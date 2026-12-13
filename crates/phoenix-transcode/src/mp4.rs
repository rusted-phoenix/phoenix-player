//! Key frame times of an MP4 file from its own sample tables (`moov`), read with a few
//! small range requests: no need to read (or download) the whole film. With them a
//! copied MP4 is cast as one whole-film playlist, like a Matroska file with `Cues`, so
//! the TV shows and seeks the film's own time.

use crate::mkv::{READ_WAIT, Source};

/// Largest `moov` read (sample tables of a long film with many tracks are a few MB).
const MAX_MOOV_BYTES: u64 = 64 * 1024 * 1024;
/// Top-level boxes walked before giving up looking for `moov`.
const MAX_TOP_BOXES: usize = 64;

/// One box: type and payload range within the buffer it was found in.
type BoxRange = ([u8; 4], usize, usize);

/// The boxes in `buf[from..to]`; stops at one that is cut off.
fn boxes(buf: &[u8], from: usize, to: usize) -> Vec<BoxRange> {
    let mut out = Vec::new();
    let mut at = from;
    while at + 8 <= to {
        let size = u64::from(be32(buf, at).unwrap_or(0));
        let kind: [u8; 4] = buf[at + 4..at + 8].try_into().unwrap_or_default();
        let (header, size) = match size {
            0 => (8, (to - at) as u64),
            1 => match be64(buf, at + 8) {
                Some(large) => (16, large),
                None => break,
            },
            n => (8, n),
        };
        let Some(end) = usize::try_from(size).ok().and_then(|s| at.checked_add(s)) else {
            break;
        };
        if size < header as u64 || end > to {
            break;
        }
        out.push((kind, at + header, end));
        at = end;
    }
    out
}

fn be32(buf: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(buf.get(at..at + 4)?.try_into().ok()?))
}

fn be64(buf: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(buf.get(at..at + 8)?.try_into().ok()?))
}

/// The first child of type `kind` in `buf[from..to]`.
fn child(buf: &[u8], from: usize, to: usize, kind: &[u8; 4]) -> Option<(usize, usize)> {
    boxes(buf, from, to)
        .into_iter()
        .find(|(k, _, _)| k == kind)
        .map(|(_, f, t)| (f, t))
}

/// Timescale of an `mvhd` or `mdhd` payload (version 0: 32-bit times, 1: 64-bit).
fn timescale(buf: &[u8], from: usize) -> Option<u32> {
    let at = if *buf.get(from)? == 1 {
        from + 20
    } else {
        from + 12
    };
    be32(buf, at).filter(|t| *t > 0)
}

/// `(count, value)` runs of an `stts` or `ctts` payload. `ctts` version 1 offsets are
/// signed; version 0 ones are read as signed too, as players do.
fn runs(buf: &[u8], from: usize, to: usize) -> Option<Vec<(u32, i64)>> {
    let count = be32(buf, from + 4)? as usize;
    let mut out = Vec::with_capacity(count.min(1 << 20));
    for i in 0..count {
        let at = from + 8 + i * 8;
        if at + 8 > to {
            return None;
        }
        out.push((be32(buf, at)?, i64::from(be32(buf, at + 4)? as i32)));
    }
    Some(out)
}

/// Where the video's first frame lands on the film's clock, from the track's edit list
/// (`elst`): empty edits delay it (movie timescale), the first real edit says which
/// media time is shown at that moment (track timescale). `(delay secs, media start)`.
fn edit_shift(buf: &[u8], trak: (usize, usize), movie_scale: u32) -> (f64, i64) {
    let Some((ef, et)) = child(buf, trak.0, trak.1, b"edts") else {
        return (0.0, 0);
    };
    let Some((f, t)) = child(buf, ef, et, b"elst") else {
        return (0.0, 0);
    };
    let wide = buf.get(f) == Some(&1);
    let Some(count) = be32(buf, f + 4) else {
        return (0.0, 0);
    };
    let entry = if wide { 20 } else { 12 };
    let mut delay = 0.0;
    for i in 0..count as usize {
        let at = f + 8 + i * entry;
        if at + entry > t {
            break;
        }
        let (duration, media_time) = if wide {
            (
                be64(buf, at).unwrap_or(0),
                be64(buf, at + 8).map_or(-1, |v| v as i64),
            )
        } else {
            (
                u64::from(be32(buf, at).unwrap_or(0)),
                be32(buf, at + 4).map_or(-1, |v| i64::from(v as i32)),
            )
        };
        if media_time == -1 {
            delay += duration as f64 / f64::from(movie_scale.max(1));
        } else {
            return (delay, media_time);
        }
    }
    (delay, 0)
}

/// Key frame times in seconds (sorted) of the first video track of a whole `moov`
/// payload `buf`; `None` without sample tables (fragmented MP4) or key frame list.
fn parse_moov(buf: &[u8]) -> Option<Vec<f64>> {
    let movie_scale = child(buf, 0, buf.len(), b"mvhd").and_then(|(f, _)| timescale(buf, f))?;
    let trak = boxes(buf, 0, buf.len())
        .into_iter()
        .filter(|(k, _, _)| k == b"trak")
        .find(|&(_, f, t)| {
            child(buf, f, t, b"mdia")
                .and_then(|(mf, mt)| child(buf, mf, mt, b"hdlr"))
                .and_then(|(hf, _)| buf.get(hf + 8..hf + 12))
                == Some(b"vide".as_slice())
        })
        .map(|(_, f, t)| (f, t))?;
    let (mf, mt) = child(buf, trak.0, trak.1, b"mdia")?;
    let scale = f64::from(child(buf, mf, mt, b"mdhd").and_then(|(f, _)| timescale(buf, f))?);
    let (nf, nt) = child(buf, mf, mt, b"minf")?;
    let (sf, st) = child(buf, nf, nt, b"stbl")?;
    let stts = child(buf, sf, st, b"stts").and_then(|(f, t)| runs(buf, f, t))?;
    let ctts = child(buf, sf, st, b"ctts").and_then(|(f, t)| runs(buf, f, t));
    // Every frame a key frame when there is no stss: nothing to cut at usefully.
    let (kf, kt) = child(buf, sf, st, b"stss")?;
    let count = be32(buf, kf + 4)? as usize;
    let mut sync = Vec::with_capacity(count.min(1 << 20));
    for i in 0..count {
        let at = kf + 8 + i * 4;
        if at + 4 > kt {
            return None;
        }
        sync.push(u64::from(be32(buf, at)?));
    }
    sync.sort_unstable();
    let (delay, media_start) = edit_shift(buf, trak, movie_scale);

    // Walk the decode times (stts) and composition offsets (ctts) sample by sample run.
    let mut times = Vec::with_capacity(sync.len());
    let mut sample = 1u64; // 1-based, as in stss
    let mut dts = 0i64;
    let mut next = sync.iter().peekable();
    let mut ctts_runs = ctts.unwrap_or_default().into_iter();
    let mut ctts_run: Option<(u32, i64)> = ctts_runs.next();
    let mut ctts_left = ctts_run.map_or(0, |r| u64::from(r.0));
    let mut ctts_at = 1u64; // first sample of the current ctts run
    for (run_count, delta) in stts {
        let run_end = sample + u64::from(run_count);
        while let Some(&&k) = next.peek() {
            if k >= run_end {
                break;
            }
            next.next();
            if k < sample {
                continue;
            }
            let k_dts = dts + (k - sample) as i64 * delta;
            // The composition offset of sample k.
            while ctts_run.is_some() && k >= ctts_at + ctts_left {
                ctts_at += ctts_left;
                ctts_run = ctts_runs.next();
                ctts_left = ctts_run.map_or(0, |r| u64::from(r.0));
            }
            let offset = ctts_run.map_or(0, |r| r.1);
            let pts = (k_dts + offset - media_start) as f64 / scale + delay;
            times.push((pts * 1000.0).round() / 1000.0);
        }
        dts += i64::from(run_count) * delta;
        sample = run_end;
    }
    times.retain(|t| *t >= 0.0);
    times.sort_by(f64::total_cmp);
    times.dedup();
    (times.len() >= 2).then_some(times)
}

/// Finds the top-level `moov` box: walks the box headers from the start (one small
/// read each; `mdat` is skipped by its size). `(payload start, payload size)`.
async fn find_moov(src: &Source) -> Option<(u64, u64)> {
    let mut at = 0u64;
    for _ in 0..MAX_TOP_BOXES {
        let head = src.read(at, 16).await?;
        if head.len() < 8 {
            return None;
        }
        let size = u64::from(be32(&head, 0)?);
        let (header, size) = match size {
            1 => (16, be64(&head, 8)?),
            0 => return None, // to the end of the file: mdat; moov must come before
            n => (8, n),
        };
        if size < header {
            return None;
        }
        if &head[4..8] == b"moov" {
            return Some((at + header, size - header));
        }
        at = at.checked_add(size)?;
    }
    None
}

/// Key frame times (seconds, sorted) of the MP4 file at `source` (a path or an HTTP
/// URL), from its sample tables; `None` when it has none or reading takes too long.
pub(crate) async fn keyframes(source: &str) -> Option<Vec<f64>> {
    let src = Source::of(source)?;
    tokio::time::timeout(READ_WAIT, async {
        let (at, len) = find_moov(&src).await?;
        if len > MAX_MOOV_BYTES {
            return None;
        }
        let moov = src.read(at, len).await?;
        if (moov.len() as u64) < len {
            return None;
        }
        parse_moov(&moov)
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A tiny MP4 made by FFmpeg from its own test pattern (`testsrc`, 64x36, x264 with
    /// B-frames, a key frame every 25 frames at 25 fps, `moov` first) plus a silent AAC
    /// track: its key frames are at 0, 1, 2, 3 s (ffprobe agrees).
    const FIXTURE: &[u8] = include_bytes!("../tests/fixtures/keyframes_testsrc.mp4");

    #[tokio::test]
    async fn key_frames_come_from_the_sample_tables() {
        let dir = std::env::temp_dir().join(format!("phoenix-mp4-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("k.mp4");
        std::fs::write(&path, FIXTURE).unwrap();
        let got = keyframes(&path.to_string_lossy()).await;
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(got.unwrap(), [0.0, 1.0, 2.0, 3.0]);
    }

    /// `PHOENIX_TEST_FILE=<an MP4> cargo test -p phoenix-transcode mp4 -- --ignored --nocapture`
    /// prints its key frames, to compare with
    /// `ffprobe -select_streams v -skip_frame nokey -show_entries frame=pts_time`.
    #[tokio::test]
    #[ignore = "reads PHOENIX_TEST_FILE"]
    async fn a_real_film() {
        let file = std::env::var("PHOENIX_TEST_FILE").unwrap();
        let started = std::time::Instant::now();
        let k = keyframes(&file).await.unwrap();
        println!(
            "{} key frames in {:?}; first {:?}; last {:?}",
            k.len(),
            started.elapsed(),
            &k[..k.len().min(6)],
            k.last()
        );
    }

    #[test]
    fn a_file_without_an_index_has_no_key_frames() {
        assert!(parse_moov(b"").is_none());
        assert!(boxes(b"\0\0\0\x08free", 0, 8).len() == 1);
        // A box claiming more than there is: not read past the end.
        assert!(boxes(b"\0\0\x01\0moov", 0, 8).is_empty());
    }
}
