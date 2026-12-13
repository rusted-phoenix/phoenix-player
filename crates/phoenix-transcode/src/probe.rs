//! What is inside a video file, as `ffprobe` reports it.

use crate::TranscodeError;
use crate::runner;
use crate::tools::FfmpegTools;
use serde::Deserialize;
use std::time::Duration;

/// How long a probe may take: the start of a torrent may still be downloading.
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

/// The parts of a file that decide whether a device can play it.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaInfo {
    /// ffprobe's container name list, e.g. `"matroska,webm"` or `"mov,mp4,m4a,3gp,3g2,mj2"`.
    pub format_name: String,
    /// Length in seconds, if the container says.
    pub duration_secs: Option<f64>,
    /// The main video stream (cover pictures skipped).
    pub video: Option<VideoInfo>,
    /// Every audio stream, in file order.
    pub audio: Vec<AudioInfo>,
    /// Key frame times of the video in seconds, sorted, from the file's own index
    /// (Matroska `Cues`); `None` when unknown.
    pub keyframes: Option<Vec<f64>>,
}

/// One video stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoInfo {
    /// Absolute stream index in the file.
    pub index: usize,
    /// ffprobe codec name (`h264`, `hevc`, `av1`, `vp9`, `mpeg4`…).
    pub codec: String,
    /// Pixel format (`yuv420p`, `yuv420p10le`…), if known.
    pub pix_fmt: Option<String>,
    /// Picture height in pixels (0 when unknown).
    pub height: u32,
    /// Transfer characteristics (`smpte2084` = HDR10, `arib-std-b67` = HLG).
    pub color_transfer: Option<String>,
}

impl VideoInfo {
    /// 8-bit 4:2:0, the only kind every device decodes. Unknown counts as yes.
    pub fn is_8bit_420(&self) -> bool {
        match self.pix_fmt.as_deref() {
            None => true,
            Some(f) => matches!(f, "yuv420p" | "yuvj420p" | "nv12"),
        }
    }

    /// 10-bit 4:2:0 (HEVC Main10 and the like).
    pub fn is_10bit_420(&self) -> bool {
        matches!(
            self.pix_fmt.as_deref(),
            Some("yuv420p10le" | "yuv420p10be" | "p010le")
        )
    }

    /// HDR10 or HLG, which needs tone mapping when converted to plain H.264.
    pub fn is_hdr(&self) -> bool {
        matches!(
            self.color_transfer.as_deref(),
            Some("smpte2084" | "arib-std-b67")
        )
    }
}

/// One audio stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioInfo {
    /// Absolute stream index in the file.
    pub index: usize,
    /// ffprobe codec name (`aac`, `ac3`, `eac3`, `dts`, `truehd`, `opus`…).
    pub codec: String,
    /// Marked as the default track.
    pub default: bool,
    /// Number of channels (2 = stereo, 6 = 5.1); 0 when unknown.
    pub channels: u32,
}

impl MediaInfo {
    /// The audio track a player would pick: the default one, else the first.
    pub fn main_audio(&self) -> Option<&AudioInfo> {
        self.audio
            .iter()
            .find(|a| a.default)
            .or_else(|| self.audio.first())
    }

    /// The container is in the MP4 family.
    pub fn is_mp4(&self) -> bool {
        self.format_name
            .split(',')
            .any(|f| f == "mp4" || f == "mov")
    }

    /// The container is MPEG-TS.
    pub fn is_mpegts(&self) -> bool {
        self.format_name.split(',').any(|f| f == "mpegts")
    }
}

#[derive(Deserialize)]
struct Probe {
    #[serde(default)]
    streams: Vec<ProbeStream>,
    format: Option<ProbeFormat>,
}

#[derive(Deserialize)]
struct ProbeFormat {
    #[serde(default)]
    format_name: String,
    duration: Option<String>,
}

#[derive(Deserialize)]
struct ProbeStream {
    index: usize,
    codec_type: Option<String>,
    #[serde(default)]
    codec_name: String,
    pix_fmt: Option<String>,
    height: Option<u32>,
    color_transfer: Option<String>,
    channels: Option<u32>,
    #[serde(default)]
    disposition: Disposition,
}

#[derive(Deserialize, Default)]
struct Disposition {
    #[serde(default)]
    default: u8,
    #[serde(default)]
    attached_pic: u8,
}

/// Reads `ffprobe -print_format json -show_format -show_streams` output.
pub fn parse_ffprobe_json(json: &str) -> Result<MediaInfo, TranscodeError> {
    let probe: Probe =
        serde_json::from_str(json).map_err(|e| TranscodeError::Probe(e.to_string()))?;
    let format = probe
        .format
        .ok_or_else(|| TranscodeError::Probe("ffprobe found no container in the file".into()))?;
    let video = probe
        .streams
        .iter()
        .find(|s| s.codec_type.as_deref() == Some("video") && s.disposition.attached_pic == 0)
        .map(|s| VideoInfo {
            index: s.index,
            codec: s.codec_name.clone(),
            pix_fmt: s.pix_fmt.clone(),
            height: s.height.unwrap_or(0),
            color_transfer: s.color_transfer.clone(),
        });
    let audio = probe
        .streams
        .iter()
        .filter(|s| s.codec_type.as_deref() == Some("audio"))
        .map(|s| AudioInfo {
            index: s.index,
            codec: s.codec_name.clone(),
            default: s.disposition.default == 1,
            channels: s.channels.unwrap_or(0),
        })
        .collect();
    Ok(MediaInfo {
        format_name: format.format_name,
        duration_secs: format
            .duration
            .and_then(|d| d.parse::<f64>().ok())
            .filter(|d| d.is_finite() && *d > 0.0),
        video,
        audio,
        keyframes: None,
    })
}

/// Runs ffprobe on `url`.
pub(crate) async fn probe(tools: &FfmpegTools, url: &str) -> Result<MediaInfo, TranscodeError> {
    let args = [
        "-v",
        "error",
        "-rw_timeout",
        "30000000",
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
        "-i",
        url,
    ]
    .map(str::to_owned);
    let out = runner::ffprobe(&tools.ffprobe, &args, PROBE_TIMEOUT)
        .await?
        .ok_or_else(|| TranscodeError::Probe("ffprobe timed out".into()))?;
    if !out.ok {
        return Err(TranscodeError::Probe(
            out.log.trim().chars().take(300).collect(),
        ));
    }
    parse_ffprobe_json(&String::from_utf8_lossy(&out.report))
}
