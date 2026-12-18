//! Audio for automatic subtitle sync (ADR 0050): a stretch of one audio stream as 16 kHz
//! 16-bit PCM: the dialogue (centre) channel of a surround track and the whole mix, or
//! the whole mix of any other track.
//!
//! The file is read from disk, where the caller has checked it is downloaded, never
//! through the stream URL (which would make the torrent fetch pieces).

use std::path::Path;
use std::time::Duration;

use tokio::io::AsyncReadExt;

use crate::tools::FfmpegTools;
use crate::{TranscodeError, runner};

/// Sample rate of the decoded audio.
pub const SPEECH_RATE: u32 = 16_000;
/// A decode that takes longer than this is stopped (a slow disk, a broken file).
const TIMEOUT: Duration = Duration::from_secs(120);
/// Speech sits in this band; music bass and hiss are cut.
const BAND: &str = "highpass=f=200,lowpass=f=3500";
/// Groups the decoder's frames first: TrueHD gives one per 40 samples, and passing
/// tens of thousands of them a minute through the filters took four times the decoding.
const GROUP: &str = "asetnsamples=n=4096:p=0";
/// A stretch is read in at most this many parts at once…
const MAX_PARTS: usize = 4;
/// …each at least this long, seconds.
const MIN_PART_SECS: f64 = 30.0;

/// What to decode.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeechRequest<'a> {
    /// The video file on disk.
    pub path: &'a Path,
    /// FFmpeg's index of the audio stream (mpv `ff-index`); the first audio stream if `None`.
    pub stream: Option<u32>,
    /// Where to start, seconds into the file.
    pub start_secs: f64,
    /// How much to decode, seconds.
    pub secs: f64,
    /// The stream has a front-centre channel: give two channels, that one (films put
    /// dialogue there) and the whole mix (some scenes put it elsewhere); else one, the mix.
    pub centre: bool,
}

/// Channels [`decode_speech`] gives for `req`, interleaved.
pub fn speech_channels(req: &SpeechRequest<'_>) -> usize {
    if req.centre { 2 } else { 1 }
}

/// `ffmpeg` arguments for `req`, writing raw PCM to its output.
pub fn speech_args(req: &SpeechRequest<'_>) -> Vec<String> {
    let input = match req.stream {
        Some(i) => format!("0:{i}"),
        None => "0:a:0".to_owned(),
    };
    let mut args: Vec<String> = ["-hide_banner", "-nostats", "-loglevel", "error"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    args.extend([
        "-ss".into(),
        format!("{:.3}", req.start_secs.max(0.0)),
        "-t".into(),
        format!("{:.3}", req.secs.max(0.0)),
        "-i".into(),
        req.path.to_string_lossy().into_owned(),
    ]);
    if req.centre {
        // One pass, two channels: the centre alone, and everything mixed down. The mix
        // branch converts in its own `aresample`: a bare `aformat` would make FFmpeg mix
        // down before the split, and the centre branch would get the mix too.
        args.extend([
            "-filter_complex".into(),
            format!(
                "[{input}]{GROUP},asplit=2[x][y];[x]pan=mono|c0=FC[c];\
                 [y]aresample,aformat=channel_layouts=mono[m];\
                 [c][m]amerge=inputs=2,{BAND}[out]"
            ),
            "-map".into(),
            "[out]".into(),
        ]);
    } else {
        args.extend([
            "-map".into(),
            input,
            "-af".into(),
            // To 16 kHz mono first: the band filters then have a twelfth of the work.
            format!("{GROUP},aresample={SPEECH_RATE},aformat=channel_layouts=mono,{BAND}"),
            "-ac".into(),
            "1".into(),
        ]);
    }
    args.extend([
        "-vn".into(),
        "-sn".into(),
        "-dn".into(),
        "-ar".into(),
        SPEECH_RATE.to_string(),
        "-f".into(),
        "s16le".into(),
        "pipe:1".into(),
    ]);
    args
}

/// Decodes `req` with the bundled FFmpeg: [`SPEECH_RATE`] samples of
/// [`speech_channels`] interleaved channels.
pub async fn decode_speech(
    tools: &FfmpegTools,
    req: &SpeechRequest<'_>,
) -> Result<Vec<i16>, TranscodeError> {
    let args = speech_args(req);
    let mut spawned = runner::spawn(&tools.ffmpeg, &args, None, true)?;
    let Some(mut out) = spawned.stdout.take() else {
        spawned.process.kill().await;
        return Err(TranscodeError::Decode("no output".into()));
    };
    // Room for the asked length, a little more for rounding; never unbounded.
    let cap = (req.secs.max(0.0) * f64::from(SPEECH_RATE) * 2.0) as usize * speech_channels(req)
        + 64 * 1024;
    let read = async {
        let mut bytes = Vec::with_capacity(cap.min(64 << 20));
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = out.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            let room = cap.saturating_sub(bytes.len());
            bytes.extend_from_slice(&buf[..n.min(room)]);
            if room <= n {
                break;
            }
        }
        Ok::<_, std::io::Error>(bytes)
    };
    let bytes = match tokio::time::timeout(TIMEOUT, read).await {
        Ok(read) => read?,
        Err(_) => {
            spawned.process.kill().await;
            return Err(TranscodeError::Decode("took too long".into()));
        }
    };
    drop(out);
    let (ok, log) = spawned.process.wait().await;
    if !ok && bytes.is_empty() {
        tracing::debug!(log = %log.trim(), "speech decode failed");
        return Err(TranscodeError::Decode("ffmpeg failed".into()));
    }
    Ok(bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect())
}

/// How many parts to read a stretch of `secs` in at once: a core is left for playback,
/// and FFmpeg inside the app (iOS) runs one job at a time.
pub fn speech_parts(secs: f64) -> usize {
    if phoenix_fftools::LINKED {
        return 1;
    }
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let by_length = (secs / MIN_PART_SECS).floor().max(1.0) as usize;
    cores.saturating_sub(1).clamp(1, MAX_PARTS).min(by_length)
}

/// Decodes `secs` from `start_secs` of the audio stream `stream` (with `channels`
/// channels) for subtitle sync, one mono stretch per take, best first: the centre channel
/// and the whole mix of a surround track, else the whole mix. `None` when less than half
/// the stretch could be read (not downloaded, or past the end).
///
/// The stretch is read in [`speech_parts`] parts at once; each part is cut or padded with
/// silence to its exact length, so one that comes up short never shifts the next.
pub async fn decode_speech_window(
    tools: &FfmpegTools,
    path: &Path,
    stream: Option<u32>,
    channels: u32,
    start_secs: f64,
    secs: f64,
) -> Result<Option<Vec<Vec<i16>>>, TranscodeError> {
    let parts = speech_parts(secs);
    let part_secs = secs / parts as f64;
    let rate = f64::from(SPEECH_RATE);
    let read = |centre: bool| async move {
        let mut running = tokio::task::JoinSet::new();
        for k in 0..parts {
            let (tools, path) = (tools.clone(), path.to_path_buf());
            running.spawn(async move {
                let req = SpeechRequest {
                    path: &path,
                    stream,
                    start_secs: start_secs + k as f64 * part_secs,
                    secs: part_secs,
                    centre,
                };
                let width = speech_channels(&req);
                (k, decode_speech(&tools, &req).await.map(|pcm| (pcm, width)))
            });
        }
        let mut done: Vec<(usize, Vec<i16>, usize)> = Vec::with_capacity(parts);
        let mut failed = None;
        while let Some(joined) = running.join_next().await {
            match joined {
                Ok((k, Ok((pcm, width)))) => done.push((k, pcm, width)),
                // A part that cannot be read (past the end) stays silent; the others count.
                Ok((_, Err(e))) => failed = Some(e),
                Err(e) => failed = Some(TranscodeError::Decode(e.to_string())),
            }
        }
        if done.is_empty()
            && let Some(e) = failed
        {
            return Err(e);
        }
        done.sort_by_key(|d| d.0);
        let mut takes: Vec<Vec<i16>> = Vec::new();
        let mut heard = 0usize;
        for (k, pcm, width) in done {
            takes.resize_with(width, Vec::new);
            // Where this part's samples belong.
            let from = (k as f64 * part_secs * rate).round() as usize;
            let to = ((k + 1) as f64 * part_secs * rate).round() as usize;
            heard += (pcm.len() / width).min(to - from);
            for (c, take) in takes.iter_mut().enumerate() {
                take.resize(from, 0);
                take.extend(pcm.iter().skip(c).step_by(width).take(to - from));
                take.resize(to, 0);
            }
        }
        Ok::<_, TranscodeError>((takes, heard))
    };
    let enough = |heard: usize| heard as f64 >= secs * rate * 0.5;
    if channels >= 5 {
        // A layout without a centre channel after all fails here: then the mix alone.
        if let Ok((takes, heard)) = read(true).await
            && enough(heard)
        {
            return Ok(Some(takes));
        }
    }
    let (takes, heard) = read(false).await?;
    Ok(enough(heard).then_some(takes))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_stream_seeks_first_and_takes_the_centre_channel() {
        let path = Path::new("/media/Sintel.mkv");
        let args = speech_args(&SpeechRequest {
            path,
            stream: Some(2),
            start_secs: 600.25,
            secs: 300.0,
            centre: true,
        });
        let at = |flag: &str| args.iter().position(|a| a == flag).unwrap();
        // Seek before the input: fast, by the container's index.
        assert!(at("-ss") < at("-i"));
        assert_eq!(args[at("-ss") + 1], "600.250");
        assert_eq!(args[at("-t") + 1], "300.000");
        let graph = &args[at("-filter_complex") + 1];
        assert!(graph.starts_with("[0:2]asetnsamples="), "{graph}");
        assert!(graph.contains("asplit=2"), "{graph}");
        assert!(graph.contains("pan=mono|c0=FC[c]"), "{graph}");
        assert!(graph.contains("amerge=inputs=2"), "{graph}");
        assert_eq!(args[at("-map") + 1], "[out]");
        assert!(!args.contains(&"-ac".to_owned()));
        assert_eq!(args[at("-ar") + 1], "16000");
        assert_eq!(args.last().unwrap(), "pipe:1");
    }

    #[test]
    fn the_phone_ffmpeg_builds_have_every_filter_and_format_sync_uses() {
        // Their trimmed FFmpeg had none of the speech filters nor raw PCM output: every
        // sync on a phone failed to decode.
        for centre in [true, false] {
            let args = speech_args(&SpeechRequest {
                path: Path::new("a.mkv"),
                stream: Some(1),
                start_secs: 0.0,
                secs: 60.0,
                centre,
            });
            let missing = crate::trimmed_build::missing(&args);
            assert!(missing.is_empty(), "centre {centre}: {missing:?}");
        }
    }

    #[test]
    fn long_stretches_are_read_in_parts_short_ones_whole() {
        let ten_minutes = speech_parts(600.0);
        assert!((1..=MAX_PARTS).contains(&ten_minutes));
        assert_eq!(speech_parts(45.0), 1);
        assert!(speech_parts(70.0) <= 2);
        if !phoenix_fftools::LINKED {
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
            assert!(ten_minutes < cores || cores == 1, "a core stays free");
        }
    }

    #[test]
    fn without_a_stream_or_centre_it_downmixes_the_first_audio() {
        let args = speech_args(&SpeechRequest {
            path: Path::new("a.mp4"),
            stream: None,
            start_secs: -3.0,
            secs: 10.0,
            centre: false,
        });
        assert!(args.windows(2).any(|w| w == ["-map", "0:a:0"]));
        assert!(args.windows(2).any(|w| w == ["-ss", "0.000"]));
        assert!(!args.iter().any(|a| a.contains("pan=")));
        assert!(args.windows(2).any(|w| w == ["-ac", "1"]));
    }
}
