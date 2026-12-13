//! Key frame times of a Matroska file from its own index (`Cues`), read with two or
//! three small range requests: no need to read (or download) the whole film.

use std::time::Duration;

const EBML: u32 = 0x1A45_DFA3;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114D_9B74;
const SEEK: u32 = 0x4DBB;
const SEEK_ID: u32 = 0x53AB;
const SEEK_POSITION: u32 = 0x53AC;
const INFO: u32 = 0x1549_A966;
const TIMESTAMP_SCALE: u32 = 0x2A_D7B1;
const TRACKS: u32 = 0x1654_AE6B;
const TRACK_ENTRY: u32 = 0xAE;
const TRACK_NUMBER: u32 = 0xD7;
const TRACK_TYPE: u32 = 0x83;
const CLUSTER: u32 = 0x1F43_B675;
const CUES: u32 = 0x1C53_BB6B;
const CUE_POINT: u32 = 0xBB;
const CUE_TIME: u32 = 0xB3;
const CUE_TRACK_POSITIONS: u32 = 0xB7;
const CUE_TRACK: u32 = 0xF7;

/// Bytes read from the start of the file: header, `SeekHead`, `Info`, `Tracks`.
const HEAD_BYTES: u64 = 256 * 1024;
/// Largest `Cues` or `Tracks` element read (a long film's index is a few hundred KB;
/// many subtitle tracks make `Tracks` large).
const MAX_ELEMENT_BYTES: u64 = 32 * 1024 * 1024;
/// How long reading the index may take (the end of a torrent may need fetching).
pub(crate) const READ_WAIT: Duration = Duration::from_secs(20);

/// One element's header: ID, payload size (`None`: unknown) and header length.
fn header(buf: &[u8], at: usize) -> Option<(u32, Option<u64>, usize)> {
    let first = *buf.get(at)?;
    let id_len = first.leading_zeros() as usize + 1;
    if id_len > 4 {
        return None;
    }
    let id = buf
        .get(at..at + id_len)?
        .iter()
        .fold(0u32, |v, b| (v << 8) | u32::from(*b));
    let size_at = at + id_len;
    let first = *buf.get(size_at)?;
    let size_len = first.leading_zeros() as usize + 1;
    if size_len > 8 {
        return None;
    }
    let bytes = buf.get(size_at..size_at + size_len)?;
    let mask = if size_len == 8 { 0 } else { 0xFFu8 >> size_len };
    let mut size = u64::from(bytes[0] & mask);
    let mut all_ones = bytes[0] & mask == mask;
    for b in &bytes[1..] {
        size = (size << 8) | u64::from(*b);
        all_ones &= *b == 0xFF;
    }
    Some((id, (!all_ones).then_some(size), id_len + size_len))
}

/// The children of `buf[from..to]` as (ID, payload start, payload end); stops at a
/// child that is cut off or of unknown size.
fn children(buf: &[u8], from: usize, to: usize) -> Vec<(u32, usize, usize)> {
    let mut out = Vec::new();
    let mut at = from;
    while at < to {
        let Some((id, Some(size), len)) = header(buf, at) else {
            break;
        };
        let start = at + len;
        let Some(end) = usize::try_from(size)
            .ok()
            .and_then(|s| start.checked_add(s))
        else {
            break;
        };
        if end > to {
            break;
        }
        out.push((id, start, end));
        at = end;
    }
    out
}

fn uint(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .take(8)
        .fold(0, |v, b| (v << 8) | u64::from(*b))
}

/// What the start of the file tells: where the segment's payload starts, the `Cues`
/// position (from the segment payload), the timestamp scale and the video track.
#[derive(Debug, Default, PartialEq)]
struct Head {
    segment_start: u64,
    cues_at: Option<u64>,
    /// `Tracks` position, for when it doesn't fit in the bytes read first.
    tracks_at: Option<u64>,
    scale: u64,
    video_track: Option<u64>,
}

/// Number of the first video track in the `Tracks` payload `buf[from..to]`.
fn video_track(buf: &[u8], from: usize, to: usize) -> Option<u64> {
    children(buf, from, to)
        .into_iter()
        .filter(|c| c.0 == TRACK_ENTRY)
        .find_map(|(_, e_from, e_to)| {
            let mut number = None;
            let mut video = false;
            for (id, f, t) in children(buf, e_from, e_to) {
                match id {
                    TRACK_NUMBER => number = Some(uint(&buf[f..t])),
                    TRACK_TYPE => video = uint(&buf[f..t]) == 1,
                    _ => {}
                }
            }
            number.filter(|_| video)
        })
}

fn parse_head(buf: &[u8]) -> Option<Head> {
    let (id, Some(size), len) = header(buf, 0)? else {
        return None;
    };
    if id != EBML {
        return None;
    }
    let seg_at = len + usize::try_from(size).ok()?;
    let (id, _, len) = header(buf, seg_at)?;
    if id != SEGMENT {
        return None;
    }
    let start = seg_at + len;
    let mut head = Head {
        segment_start: start as u64,
        scale: 1_000_000,
        ..Head::default()
    };
    for (id, from, to) in children(buf, start, buf.len()) {
        match id {
            SEEK_HEAD => {
                for (_, s_from, s_to) in children(buf, from, to).into_iter().filter(|c| c.0 == SEEK)
                {
                    let mut target = None;
                    let mut pos = None;
                    for (id, f, t) in children(buf, s_from, s_to) {
                        match id {
                            SEEK_ID => target = Some(uint(&buf[f..t])),
                            SEEK_POSITION => pos = Some(uint(&buf[f..t])),
                            _ => {}
                        }
                    }
                    if target == Some(u64::from(CUES)) {
                        head.cues_at = pos;
                    } else if target == Some(u64::from(TRACKS)) {
                        head.tracks_at = pos;
                    }
                }
            }
            INFO => {
                if let Some((_, f, t)) = children(buf, from, to)
                    .into_iter()
                    .find(|c| c.0 == TIMESTAMP_SCALE)
                {
                    head.scale = uint(&buf[f..t]).max(1);
                }
            }
            TRACKS => head.video_track = video_track(buf, from, to),
            // Cues before the clusters: position of its header in the segment.
            CUES => head.cues_at = cues_header(buf, start, from).map(|at| (at - start) as u64),
            CLUSTER => break,
            _ => {}
        }
    }
    Some(head)
}

/// Start of the `Cues` header whose payload starts at `payload`, walking the
/// segment's children from `start`.
fn cues_header(buf: &[u8], start: usize, payload: usize) -> Option<usize> {
    let mut at = start;
    while at < payload {
        let (id, size, len) = header(buf, at)?;
        if id == CUES && at + len == payload {
            return Some(at);
        }
        at = at
            .checked_add(len)?
            .checked_add(usize::try_from(size?).ok()?)?;
    }
    None
}

/// Key frame times in seconds from a whole `Cues` element (header included), for the
/// video track `track`, sorted. (Cue points of other tracks, like subtitles, aren't key
/// frames of the video.)
fn parse_cues(buf: &[u8], scale: u64, track: u64) -> Option<Vec<f64>> {
    let (id, Some(_), len) = header(buf, 0)? else {
        return None;
    };
    if id != CUES {
        return None;
    }
    let mut times = Vec::new();
    for (_, from, to) in children(buf, len, buf.len())
        .into_iter()
        .filter(|c| c.0 == CUE_POINT)
    {
        let mut time = None;
        let mut ours = false;
        for (id, f, t) in children(buf, from, to) {
            match id {
                CUE_TIME => time = Some(uint(&buf[f..t])),
                CUE_TRACK_POSITIONS => {
                    ours |= children(buf, f, t)
                        .iter()
                        .any(|&(id, a, b)| id == CUE_TRACK && uint(&buf[a..b]) == track);
                }
                _ => {}
            }
        }
        if let (Some(t), true) = (time, ours) {
            times.push(t as f64 * scale as f64 / 1e9);
        }
    }
    times.sort_by(f64::total_cmp);
    times.dedup();
    (times.len() >= 2).then_some(times)
}

/// Reads byte ranges of a local file or an HTTP URL.
pub(crate) enum Source {
    File(std::path::PathBuf),
    Http(reqwest::Client, String),
}

impl Source {
    /// A path or an HTTP URL; HTTP reads give up after [`READ_WAIT`].
    pub(crate) fn of(source: &str) -> Option<Self> {
        Some(
            if source.starts_with("http://") || source.starts_with("https://") {
                Self::Http(
                    reqwest::Client::builder().timeout(READ_WAIT).build().ok()?,
                    source.to_owned(),
                )
            } else {
                Self::File(source.into())
            },
        )
    }

    /// `len` bytes from byte `at` (fewer at the end of the file).
    pub(crate) async fn read(&self, at: u64, len: u64) -> Option<Vec<u8>> {
        match self {
            Self::File(path) => {
                use tokio::io::{AsyncReadExt, AsyncSeekExt};
                let mut f = tokio::fs::File::open(path).await.ok()?;
                f.seek(std::io::SeekFrom::Start(at)).await.ok()?;
                let mut buf = Vec::new();
                f.take(len).read_to_end(&mut buf).await.ok()?;
                Some(buf)
            }
            Self::Http(client, url) => {
                let mut resp = client
                    .get(url)
                    .header(
                        reqwest::header::RANGE,
                        format!("bytes={at}-{}", at + len.saturating_sub(1)),
                    )
                    .send()
                    .await
                    .ok()?;
                // A server that ignores the range sends the whole file: fine for the start.
                let status = resp.status();
                if status != reqwest::StatusCode::PARTIAL_CONTENT
                    && !(status.is_success() && at == 0)
                {
                    return None;
                }
                let mut buf = Vec::new();
                while (buf.len() as u64) < len {
                    match resp.chunk().await.ok()? {
                        Some(chunk) => buf.extend_from_slice(&chunk),
                        None => break,
                    }
                }
                buf.truncate(usize::try_from(len).ok()?);
                Some(buf)
            }
        }
    }
}

/// The whole element `id` at byte `at` (header included) and its header length.
async fn read_element(src: &Source, at: u64, id: u32) -> Option<(Vec<u8>, usize)> {
    let first = src.read(at, 16).await?;
    let (found, Some(size), len) = header(&first, 0)? else {
        return None;
    };
    if found != id || size > MAX_ELEMENT_BYTES {
        return None;
    }
    let whole = src.read(at, len as u64 + size).await?;
    Some((whole, len))
}

/// Key frame times (seconds, sorted) of the Matroska file at `source` (a path or an
/// HTTP URL), from its `Cues`; `None` when it has none or reading takes too long.
pub(crate) async fn keyframes(source: &str) -> Option<Vec<f64>> {
    let src = Source::of(source)?;
    tokio::time::timeout(READ_WAIT, async {
        let head_buf = src.read(0, HEAD_BYTES).await?;
        let head = parse_head(&head_buf)?;
        let track = match head.video_track {
            Some(t) => t,
            None => {
                let at = head.segment_start + head.tracks_at?;
                let (tracks, len) = read_element(&src, at, TRACKS).await?;
                video_track(&tracks, len, tracks.len())?
            }
        };
        let (cues, _) = read_element(&src, head.segment_start + head.cues_at?, CUES).await?;
        parse_cues(&cues, head.scale, track)
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn el(id: u32, payload: &[u8]) -> Vec<u8> {
        let mut v: Vec<u8> = id
            .to_be_bytes()
            .into_iter()
            .skip_while(|b| *b == 0)
            .collect();
        // 8-byte size, as some muxers write.
        v.push(0x01);
        v.extend_from_slice(&(payload.len() as u64).to_be_bytes()[1..]);
        v.extend_from_slice(payload);
        v
    }

    fn num(id: u32, n: u64) -> Vec<u8> {
        el(id, &n.to_be_bytes())
    }

    fn cue(time: u64, track: u64) -> Vec<u8> {
        el(
            CUE_POINT,
            &[
                num(CUE_TIME, time),
                el(CUE_TRACK_POSITIONS, &num(CUE_TRACK, track)),
            ]
            .concat(),
        )
    }

    /// EBML header, then a segment with SeekHead → Cues + Tracks, Info, Tracks (audio 1,
    /// video 2), a cluster, and the Cues at the end (as muxers write them). Cue points
    /// at 0, 4.17 and 9.8 s for the video; 4.17 and 6 s for the audio.
    fn file(cues_in_seekhead: bool) -> (Vec<u8>, Vec<u8>) {
        let cues = el(
            CUES,
            &[
                cue(0, 2),
                cue(4170, 2),
                cue(4170, 1),
                cue(6_000, 1),
                cue(9_800, 2),
            ]
            .concat(),
        );
        let info = el(INFO, &num(TIMESTAMP_SCALE, 1_000_000));
        let tracks = el(
            TRACKS,
            &[
                el(
                    TRACK_ENTRY,
                    &[num(TRACK_NUMBER, 1), num(TRACK_TYPE, 2)].concat(),
                ),
                el(
                    TRACK_ENTRY,
                    &[num(TRACK_NUMBER, 2), num(TRACK_TYPE, 1)].concat(),
                ),
            ]
            .concat(),
        );
        let cluster = el(CLUSTER, &[0; 64]);
        // SeekHead has a fixed size here, so positions are known up front.
        let entry = |id: u32, pos: u64| {
            el(
                SEEK,
                &[num(SEEK_ID, u64::from(id)), num(SEEK_POSITION, pos)].concat(),
            )
        };
        let seek = |cues: u64, tracks: u64| {
            el(
                SEEK_HEAD,
                &[entry(CUES, cues), entry(TRACKS, tracks)].concat(),
            )
        };
        let seek_len = seek(0, 0).len();
        let before = seek_len + info.len() + tracks.len() + cluster.len();
        let head = if cues_in_seekhead {
            seek(before as u64, (seek_len + info.len()) as u64)
        } else {
            el(0xEC, &[0; 26]) // A Void.
        };
        let body = [head, info, tracks, cluster, cues.clone()].concat();
        let mut out = el(EBML, &num(0x4282, 0x6D61_746B));
        out.extend(el(SEGMENT, &body));
        (out, cues)
    }

    #[test]
    fn the_head_says_where_the_index_is_and_which_track_is_video() {
        let (f, cues) = file(true);
        let head = parse_head(&f).unwrap();
        assert_eq!(head.video_track, Some(2));
        assert_eq!(head.scale, 1_000_000);
        let at = usize::try_from(head.segment_start + head.cues_at.unwrap()).unwrap();
        assert_eq!(&f[at..], &cues[..]);
        // Tracks cut off in the bytes read first: its position instead.
        let tracks_at = usize::try_from(head.segment_start + head.tracks_at.unwrap()).unwrap();
        let cut = parse_head(&f[..tracks_at + 20]).unwrap();
        assert_eq!(cut.video_track, None);
        assert_eq!(cut.tracks_at, head.tracks_at);
        let (_, _, len) = header(&f, tracks_at).unwrap();
        assert_eq!(video_track(&f, tracks_at + len, f.len()), Some(2));
        // No SeekHead entry: no index known from the head.
        assert_eq!(parse_head(&file(false).0).unwrap().cues_at, None);
        assert!(parse_head(b"not a video").is_none());
    }

    #[test]
    fn the_index_gives_the_video_key_frames_in_seconds() {
        let (_, cues) = file(true);
        // Only the video's: 6 s is an audio cue point.
        assert_eq!(parse_cues(&cues, 1_000_000, 2).unwrap(), [0.0, 4.17, 9.8]);
        // A 100 µs scale.
        assert_eq!(parse_cues(&cues, 100_000, 2).unwrap(), [0.0, 0.417, 0.98]);
        // A track without cue points.
        assert!(parse_cues(&cues, 1_000_000, 7).is_none());
        assert!(parse_cues(&cues[..cues.len() - 4], 1_000_000, 2).is_some_and(|t| t.len() == 2));
    }

    #[tokio::test]
    async fn a_file_is_read_in_three_small_pieces() {
        let (f, _) = file(true);
        let dir = std::env::temp_dir().join(format!("phoenix-mkv-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cues.mkv");
        std::fs::write(&path, &f).unwrap();
        let got = keyframes(&path.to_string_lossy()).await;
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(got.unwrap(), [0.0, 4.17, 9.8]);
    }
}
