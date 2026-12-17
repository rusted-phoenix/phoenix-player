//! Audio for automatic subtitle sync (ADR 0050): a stretch of one audio stream as 16 kHz
//! mono 16-bit PCM, dialogue first.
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
    /// The stream has a front-centre channel: take only that (films put dialogue there).
    pub centre: bool,
}

/// `ffmpeg` arguments for `req`, writing raw PCM to its output.
pub fn speech_args(req: &SpeechRequest<'_>) -> Vec<String> {
    let map = match req.stream {
        Some(i) => format!("0:{i}"),
        None => "0:a:0".to_owned(),
    };
    let filter = if req.centre {
        format!("pan=mono|c0=FC,{BAND}")
    } else {
        BAND.to_owned()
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
        "-map".into(),
        map,
        "-vn".into(),
        "-sn".into(),
        "-dn".into(),
        "-af".into(),
        filter,
        "-ac".into(),
        "1".into(),
        "-ar".into(),
        SPEECH_RATE.to_string(),
        "-f".into(),
        "s16le".into(),
        "pipe:1".into(),
    ]);
    args
}

/// Decodes `req` with the bundled FFmpeg: [`SPEECH_RATE`] mono samples.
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
    let cap = (req.secs.max(0.0) * f64::from(SPEECH_RATE) * 2.0) as usize + 64 * 1024;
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
        assert_eq!(args[at("-map") + 1], "0:2");
        assert!(args[at("-af") + 1].starts_with("pan=mono|c0=FC,"));
        assert_eq!(args[at("-ar") + 1], "16000");
        assert_eq!(args.last().unwrap(), "pipe:1");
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
    }
}
