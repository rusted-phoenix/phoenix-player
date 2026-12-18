//! What to do with a file for one device: play it as it is, repackage it, or convert it,
//! and the `ffmpeg` command line for that (ADR 0021).

use crate::probe::{AudioInfo, MediaInfo, VideoInfo};
use crate::tools::VideoEncoder;
use std::sync::Arc;

/// Length of one HLS segment of a Chromecast conversion, in seconds.
pub const HLS_SEGMENT_SECS: u64 = 4;

/// Playlist file name inside an HLS conversion's folder.
pub const HLS_PLAYLIST: &str = "index.m3u8";

/// Init segment file name of an HLS conversion with fragmented MP4 segments.
pub const HLS_INIT: &str = "init.mp4";

/// Kind of device; decides the output container of a conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Chromecast Default Media Receiver: HLS, written to a folder as it converts. The
    /// receiver never starts a long progressive MP4 that is still being written.
    Chromecast,
    /// DLNA renderer: MPEG-TS.
    Dlna,
}

impl Target {
    /// MIME type of the converted stream.
    pub fn content_type(self) -> &'static str {
        match self {
            Self::Chromecast => "application/x-mpegURL",
            Self::Dlna => "video/mpeg",
        }
    }

    /// File extension used in the converted stream's URL.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Chromecast => "m3u8",
            Self::Dlna => "ts",
        }
    }
}

/// One video codec a device decodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSupport {
    /// ffprobe codec name.
    pub codec: &'static str,
    /// Also 10-bit 4:2:0 (else 8-bit only).
    pub ten_bit: bool,
    /// Tallest picture it plays.
    pub max_height: u32,
    /// Known to play it. Else only likely: a cast tries it (repackaged, never the
    /// original as it is) and moves on to a full conversion if the device refuses.
    pub sure: bool,
}

impl VideoSupport {
    const fn new(codec: &'static str, ten_bit: bool, max_height: u32, sure: bool) -> Self {
        Self {
            codec,
            ten_bit,
            max_height,
            sure,
        }
    }

    fn plays(&self, v: &VideoInfo) -> bool {
        self.codec == v.codec
            && (v.height == 0 || v.height <= self.max_height)
            && (v.is_8bit_420() || (self.ten_bit && v.is_10bit_420()))
    }
}

/// What a device plays without help.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceProfile {
    /// Device kind.
    pub target: Target,
    /// Video codecs it decodes.
    pub video: Vec<VideoSupport>,
    /// Audio codecs it decodes (ffprobe names).
    pub audio: Vec<&'static str>,
    /// Most audio channels it plays as they are; more are mixed down to stereo.
    pub max_audio_channels: u32,
    /// This machine can convert to HEVC Main 10 (see `Transcoder::hevc_output`): a
    /// device that decodes 4K HEVC then gets 4K/HDR conversions instead of 1080p H.264.
    pub hevc_output: bool,
}

const H264_1080: VideoSupport = VideoSupport::new("h264", false, 1088, true);

impl DeviceProfile {
    /// A Chromecast by its mDNS model name. Ultra and Google TV models decode HEVC
    /// (10-bit) and VP9 in 4K; the first Chromecasts and Nest Hubs H.264 up to 1080p
    /// only. Anything else (TVs with Chromecast built in, unknown models) most likely
    /// does what a Google TV does: tried, with 1080p H.264 to fall back on. Only the
    /// modern models are known to play surround sound; a TV with Chromecast built in
    /// may refuse 5.1 AAC that it plays fine in stereo, so the others get stereo.
    pub fn chromecast(model: Option<&str>) -> Self {
        let model = model.unwrap_or_default().trim().to_ascii_lowercase();
        let modern = ["ultra", "google tv", "streamer"]
            .iter()
            .any(|m| model.contains(m));
        let old = model == "chromecast" || model.contains("nest hub");
        let video = if old {
            vec![H264_1080]
        } else {
            vec![
                H264_1080,
                VideoSupport::new("h264", false, 2160, modern),
                VideoSupport::new("hevc", true, 2160, modern),
                VideoSupport::new("vp9", false, 2160, modern),
            ]
        };
        Self {
            target: Target::Chromecast,
            video,
            audio: vec!["aac", "mp3", "opus", "vorbis", "flac"],
            max_audio_channels: if modern { 8 } else { 2 },
            hevc_output: false,
        }
    }

    /// A DLNA TV. Models differ a lot; H.264 + AAC/MP3/AC3 plays almost everywhere,
    /// HEVC on most TVs from the last years (tried by copying, converted if it fails).
    pub fn dlna() -> Self {
        Self {
            target: Target::Dlna,
            video: vec![
                VideoSupport::new("h264", false, 2160, true),
                VideoSupport::new("hevc", true, 2160, false),
            ],
            audio: vec!["aac", "mp3", "ac3"],
            max_audio_channels: 8,
            hevc_output: false,
        }
    }

    /// The same device, with conversions to HEVC when `yes` (see [`Self::hevc_output`]).
    #[must_use]
    pub fn with_hevc_output(mut self, yes: bool) -> Self {
        self.hevc_output = yes;
        self
    }

    /// A conversion of `v` keeps 4K and HDR: this machine writes HEVC Main 10, the
    /// device decodes it in 4K, and there is something to keep (taller than 1080p, or HDR).
    fn keeps_4k_hdr(&self, v: &VideoInfo) -> bool {
        self.hevc_output
            && self
                .video
                .iter()
                .any(|s| s.codec == "hevc" && s.ten_bit && s.max_height >= 2160)
            && (v.height > 1088 || v.is_hdr())
    }

    /// Plays (or most likely plays) video `v`.
    fn plays_video(&self, v: &VideoInfo) -> bool {
        self.video.iter().any(|s| s.plays(v))
    }

    /// Plays audio track `a` as it is: a codec it decodes, with no more channels than
    /// it takes (unknown counts as yes).
    fn plays_audio(&self, a: &AudioInfo) -> bool {
        self.audio.contains(&a.codec.as_str())
            && (a.channels == 0 || a.channels <= self.max_audio_channels)
    }

    /// The device surely plays the original file: a container it knows plus codecs in
    /// its lists.
    pub fn plays_directly(&self, info: &MediaInfo) -> bool {
        let container = match self.target {
            Target::Chromecast => info.is_mp4(),
            Target::Dlna => info.is_mp4() || info.is_mpegts(),
        };
        // A codec it only likely plays is tried as a cheap copy first (Remux).
        let video = info
            .video
            .as_ref()
            .is_none_or(|v| self.video.iter().any(|s| s.sure && s.plays(v)));
        let audio = info.main_audio().is_none_or(|a| self.plays_audio(a));
        container && video && audio
    }
}

/// How far a cast goes to make a file playable; each failure moves one step down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// The original file, as it is.
    Direct,
    /// Copy what the device plays, convert only the rest.
    Remux,
    /// Convert everything to H.264 8-bit ≤1080p + AAC stereo.
    Full,
}

/// What happens to the video stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoAction {
    /// Copied as it is.
    Copy,
    /// Converted to H.264 8-bit, at most 1080p.
    Encode {
        /// Tone-map HDR to SDR first.
        tonemap: bool,
    },
    /// Converted to HEVC Main 10 at most 4K, HDR kept, on the graphics card.
    EncodeHevc,
}

/// What happens to the audio stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioAction {
    /// Copied as it is.
    Copy,
    /// Converted to AAC stereo.
    Encode,
}

/// A conversion: output kind plus what happens to each stream.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Device kind (output container).
    pub target: Target,
    /// Video stream handling.
    pub video: VideoAction,
    /// Copying an HEVC stream (MP4 then needs the `hvc1` tag).
    pub hevc_copy: bool,
    /// Absolute index of the audio stream to keep (`None`: the first audio, if any).
    pub audio_index: Option<usize>,
    /// Audio stream handling.
    pub audio: AudioAction,
    /// Length of the film in seconds, from the probe.
    pub duration_secs: Option<f64>,
    /// Copied video: where each whole-film segment starts (seconds; key frames of the
    /// original, see [`segment_starts`]). `None` when the file's key frames are unknown.
    pub cuts: Option<Arc<[f64]>>,
}

/// Seconds MPEG-TS whole-film segments run behind the film's clock (plus the 1.4 s the
/// muxer adds); see [`Output::HlsSegments`].
pub const TS_LEAD: f64 = 1.0;

/// How far past a key frame a stream-copy run seeks: ffmpeg seeks 3/23 s early when the
/// video reorders frames, which would land on the key frame before.
const COPY_SEEK_PAST: f64 = 0.2;

impl Plan {
    /// A Chromecast gets the whole film as one HLS playlist of segments, each converted
    /// when the device asks for it: the device shows the film's own time and seeks by
    /// itself. Needs a known length and either re-encoded video (every
    /// [`HLS_SEGMENT_SECS`], forced key frames) or copied video with its key frames
    /// known ([`Plan::cuts`]).
    pub fn whole_film(&self) -> bool {
        let video = match self.video {
            VideoAction::Encode { .. } | VideoAction::EncodeHevc => true,
            VideoAction::Copy => self.cuts.is_some(),
        };
        self.target == Target::Chromecast && video && self.duration_secs.is_some_and(|d| d >= 1.0)
    }

    /// Copied video cut at the original's key frames ([`Plan::cuts`]).
    pub fn copies_key_frames(&self) -> bool {
        self.video == VideoAction::Copy && self.cuts.is_some()
    }

    /// Segments of the whole-film playlist (see [`Plan::whole_film`]).
    /// A remainder under a quarter second joins the last segment: ffmpeg writes no
    /// segment that short.
    pub fn segment_count(&self) -> u64 {
        if let Some(cuts) = self.cuts.as_ref().filter(|_| self.copies_key_frames()) {
            return cuts.len() as u64;
        }
        let secs = self.duration_secs.unwrap_or(0.0).max(0.0);
        ((secs - 0.25) / HLS_SEGMENT_SECS as f64).ceil().max(1.0) as u64
    }

    /// Where whole-film segment `n` starts, in seconds of the film.
    pub fn segment_start(&self, n: u64) -> f64 {
        match self.cuts.as_ref().filter(|_| self.copies_key_frames()) {
            Some(cuts) => usize::try_from(n)
                .ok()
                .and_then(|i| cuts.get(i))
                .copied()
                .unwrap_or_else(|| self.duration_secs.unwrap_or(0.0)),
            None => (n * HLS_SEGMENT_SECS) as f64,
        }
    }

    /// The segment that plays film second `secs`.
    pub fn segment_at(&self, secs: f64) -> u64 {
        let last = self.segment_count().saturating_sub(1);
        match self.cuts.as_ref().filter(|_| self.copies_key_frames()) {
            Some(cuts) => cuts.partition_point(|&s| s <= secs).saturating_sub(1) as u64,
            None => ((secs.max(0.0) / HLS_SEGMENT_SECS as f64) as u64).min(last),
        }
    }

    /// Where segment `n` ends: the next one's start, or the end of the film.
    pub fn segment_end(&self, n: u64) -> f64 {
        if n + 1 >= self.segment_count() {
            self.duration_secs.unwrap_or(0.0)
        } else {
            self.segment_start(n + 1)
        }
    }

    /// The first key frame a whole-film run from segment `first` writes. Copied video
    /// starts a segment early: ffmpeg's guessed decode times of copied Matroska video
    /// settle only after the first key frame, and segments where they haven't would
    /// not join smoothly onto another run's.
    pub fn run_key_frame(&self, first: u64) -> f64 {
        if self.copies_key_frames() {
            self.segment_start(first.saturating_sub(1))
        } else {
            self.segment_start(first)
        }
    }

    /// The `-ss` of a whole-film run from segment `first` (0: none): where its
    /// converted audio starts.
    pub fn run_start(&self, first: u64) -> f64 {
        let key = self.run_key_frame(first);
        if key > 0.0 && self.copies_key_frames() {
            key + COPY_SEEK_PAST
        } else {
            key
        }
    }

    /// The whole-film HLS playlist (VOD): [`HLS_SEGMENT_SECS`] segments named
    /// `segNNNNN.ts` (fragmented MP4: `segNNNNN.m4s` after [`HLS_INIT`]), the last one
    /// what is left. `None` unless [`Plan::whole_film`].
    pub fn whole_film_playlist(&self) -> Option<String> {
        use std::fmt::Write;
        if !self.whole_film() {
            return None;
        }
        let count = self.segment_count();
        let fmp4 = self.hls_fmp4();
        let longest = (0..count)
            .map(|n| self.segment_end(n) - self.segment_start(n))
            .fold(HLS_SEGMENT_SECS as f64, f64::max);
        let mut p = format!(
            "#EXTM3U\n#EXT-X-VERSION:{}\n#EXT-X-TARGETDURATION:{}\n#EXT-X-MEDIA-SEQUENCE:0\n\
             #EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-INDEPENDENT-SEGMENTS\n",
            if fmp4 { 7 } else { 3 },
            longest.ceil() as u64 + 1
        );
        if fmp4 {
            let _ = writeln!(p, "#EXT-X-MAP:URI=\"{HLS_INIT}\"");
        }
        for n in 0..count {
            let len = self.segment_end(n) - self.segment_start(n);
            let _ = write!(p, "#EXTINF:{len:.3},\n{}\n", segment_name(n, fmp4));
        }
        p.push_str("#EXT-X-ENDLIST\n");
        Some(p)
    }

    /// HLS segments are fragmented MP4 (else MPEG-TS) when a Chromecast gets HEVC,
    /// copied or converted: the receiver reads HEVC from MP4 only.
    pub fn hls_fmp4(&self) -> bool {
        self.target == Target::Chromecast
            && (self.hevc_copy || self.video == VideoAction::EncodeHevc)
    }
}

/// Where `ffmpeg` writes a conversion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    /// MPEG-TS to stdout (DLNA: the TV reads the response as it is written).
    Pipe {
        /// Where in the stream the TV asked to begin (DLNA time seek,
        /// `TimeSeekRange.dlna.org`), in milliseconds after `start_secs`. The stream's
        /// timestamps then count from there, as if it had played up to it.
        seek_ms: u64,
    },
    /// An HLS playlist ([`HLS_PLAYLIST`]) and its segments in the current folder
    /// (Chromecast); run ffmpeg in the conversion's own folder. Relative names, since
    /// ffmpeg finds the playlist's folder by `/` only and reads `%` in names.
    Hls,
    /// Segments of a whole-film playlist ([`Plan::whole_film`]) from segment `first`
    /// on, in the current folder; `start_secs` must be `first * HLS_SEGMENT_SECS`.
    /// MPEG-TS segments ([`segment_name`]) carry the film's own timestamps. Fragmented
    /// MP4 ones start at 0 whatever ffmpeg is told: they are written per run
    /// ([`run_segment_name`], [`run_init_name`]) and shifted to film time when served.
    /// ffmpeg's own playlist (`run-<first>.m3u8`) is unused.
    HlsSegments {
        /// Number of the first segment written.
        first: u64,
    },
}

/// Where a cast starts: the original when the device surely plays it (or when nothing
/// is known about the file), else a conversion.
pub fn first_level(info: Option<&MediaInfo>, profile: &DeviceProfile) -> Level {
    match info {
        Some(i) if !profile.plays_directly(i) => Level::Remux,
        _ => Level::Direct,
    }
}

/// The next step after `level` failed, skipping a step that would run the same
/// conversion again. `None` when even a full conversion failed.
pub fn next_level(
    level: Level,
    info: Option<&MediaInfo>,
    profile: &DeviceProfile,
) -> Option<Level> {
    let candidates: &[Level] = match level {
        // Nothing known about the file: repackaging can't be planned.
        Level::Direct if info.is_none() => &[Level::Full],
        Level::Direct => &[Level::Remux, Level::Full],
        Level::Remux => &[Level::Full],
        Level::Full => &[],
    };
    let current = plan(level, info, profile);
    candidates
        .iter()
        .copied()
        .find(|&l| plan(l, info, profile) != current)
}

/// The conversion for `level`; `None` for [`Level::Direct`].
pub fn plan(level: Level, info: Option<&MediaInfo>, profile: &DeviceProfile) -> Option<Plan> {
    let tonemap = info
        .and_then(|i| i.video.as_ref())
        .is_some_and(VideoInfo::is_hdr);
    let audio = info.and_then(MediaInfo::main_audio);
    match level {
        Level::Direct => None,
        Level::Remux => {
            let Some(info) = info else {
                // Nothing known about the file: only a full conversion is safe.
                return plan(Level::Full, None, profile);
            };
            let video_copy = info.video.as_ref().is_some_and(|v| profile.plays_video(v));
            let hevc = info.video.as_ref().is_some_and(|v| profile.keeps_4k_hdr(v));
            let hevc_copy = video_copy && info.video.as_ref().is_some_and(|v| v.codec == "hevc");
            let cuts: Option<Arc<[f64]>> = match (video_copy, &info.keyframes, info.duration_secs) {
                (true, Some(keys), Some(total)) => Some(segment_starts(keys, total).into()),
                _ => None,
            };
            // Copied HEVC cut at key frames for a Chromecast (fragmented MP4): audio is
            // always converted, so it starts exactly where each run seeks.
            let fmp4_cuts = profile.target == Target::Chromecast && hevc_copy && cuts.is_some();
            Some(Plan {
                duration_secs: info.duration_secs,
                target: profile.target,
                video: match (video_copy, hevc) {
                    (true, _) => VideoAction::Copy,
                    (false, true) => VideoAction::EncodeHevc,
                    (false, false) => VideoAction::Encode { tonemap },
                },
                hevc_copy,
                audio_index: audio.map(|a| a.index),
                audio: if audio.is_some_and(|a| profile.plays_audio(a)) && !fmp4_cuts {
                    AudioAction::Copy
                } else {
                    AudioAction::Encode
                },
                cuts,
            })
        }
        Level::Full => Some(Plan {
            duration_secs: info.and_then(|i| i.duration_secs),
            target: profile.target,
            video: VideoAction::Encode { tonemap },
            hevc_copy: false,
            audio_index: audio.map(|a| a.index),
            audio: AudioAction::Encode,
            cuts: None,
        }),
    }
}

/// Whole-film segment starts for copied video: the film's start, then each key frame
/// at least [`HLS_SEGMENT_SECS`] after the previous start and a second before the end.
pub fn segment_starts(keyframes: &[f64], duration: f64) -> Vec<f64> {
    let mut starts = vec![0.0];
    for &k in keyframes {
        let last = starts.last().copied().unwrap_or(0.0);
        if k - last >= HLS_SEGMENT_SECS as f64 && duration - k >= 1.0 {
            starts.push(k);
        }
    }
    starts
}

/// HDR → SDR (BT.709) with the `hable` curve, after scaling down.
// Linear light and BT.709 primaries in one zscale pass: about 25% less filter time
// than two (4K60 HDR -> 1080p H.264 went from 1.44x to 1.62x realtime on a 12-core PC).
const TONEMAP: &str = "zscale=t=linear:npl=100:p=bt709,format=gbrpf32le,\
                       tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv";

/// Full `ffmpeg` arguments that read `source_url` from `start_secs` and write the
/// converted stream to `output`.
pub fn ffmpeg_args(
    plan: &Plan,
    source_url: &str,
    start_secs: u64,
    encoder: VideoEncoder,
    output: &Output,
) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    let mut push = |items: &[&str]| a.extend(items.iter().map(|s| (*s).to_owned()));
    push(&["-hide_banner", "-nostdin", "-loglevel", "error"]);
    // HTTP-only options: ffmpeg refuses them for a file path.
    if source_url.starts_with("http://") || source_url.starts_with("https://") {
        push(&[
            "-reconnect",
            "1",
            "-reconnect_on_network_error",
            "1",
            "-reconnect_delay_max",
            "10",
        ]);
    }
    // Whole-film runs seek to their first segment (exactly, or just past a key frame).
    let seek = match output {
        Output::HlsSegments { first } => format_secs(plan.run_start(*first)),
        Output::Pipe { seek_ms } => format_secs(start_secs as f64 + *seek_ms as f64 / 1000.0),
        Output::Hls => start_secs.to_string(),
    };
    if seek != "0" {
        push(&["-ss", &seek]);
    }
    if matches!(output, Output::Hls | Output::HlsSegments { .. }) {
        // HLS segments pile up on disk: convert a minute ahead, then about as fast as
        // the film plays (catching up after the torrent stalls), not the whole film at once.
        push(&[
            "-readrate",
            "1",
            "-readrate_initial_burst",
            "60",
            "-readrate_catchup",
            "4",
        ]);
    }
    push(&["-fflags", "+genpts", "-i", source_url]);
    push(&["-map", "0:V:0?"]);
    match plan.audio_index {
        Some(i) => push(&["-map", &format!("0:{i}")]),
        None => push(&["-map", "0:a:0?"]),
    }
    push(&["-sn", "-dn", "-map_metadata", "-1", "-map_chapters", "-1"]);

    match plan.video {
        VideoAction::Copy => {
            push(&["-c:v", "copy"]);
            if plan.hls_fmp4() {
                push(&["-tag:v", "hvc1"]);
            }
        }
        VideoAction::Encode { tonemap } => {
            let scale = "scale=w='min(1920,iw)':h='min(1080,ih)':\
                         force_original_aspect_ratio=decrease:force_divisible_by=2";
            let filter = if tonemap {
                format!("{scale},{TONEMAP},format=nv12")
            } else {
                format!("{scale},format=nv12")
            };
            push(&["-vf", &filter, "-c:v", encoder.ffmpeg_name()]);
            // The forced key frames below must be IDR frames, or HLS can't cut there
            // (AMF otherwise keeps its 250-frame GOP).
            match encoder {
                VideoEncoder::X264 => {
                    push(&["-preset", "veryfast", "-crf", "21", "-forced-idr", "1"]);
                }
                VideoEncoder::Nvenc => push(&["-preset", "p4", "-b:v", "8M", "-forced-idr", "1"]),
                VideoEncoder::Qsv => push(&["-preset", "faster", "-b:v", "8M", "-forced_idr", "1"]),
                VideoEncoder::Amf => {
                    push(&["-quality", "balanced", "-b:v", "8M", "-forced_idr", "1"]);
                }
                VideoEncoder::VideoToolbox => push(&["-b:v", "8M", "-realtime", "1"]),
                // MediaCodec ignores forced key frames: a key frame every second
                // instead (`-g` frames / the frame rate, rounded: 1 s for 20-60 fps).
                VideoEncoder::MediaCodec => {
                    push(&["-b:v", "8M", "-bitrate_mode", "vbr", "-g", "30"]);
                }
            }
            push(&["-maxrate", "12M", "-bufsize", "24M", "-profile:v", "high"]);
            // A key frame every 2 s keeps start-up, segments and fragments short.
            push(&["-force_key_frames", "expr:gte(t,n_forced*2)"]);
        }
        VideoAction::EncodeHevc => {
            // 10-bit 4:2:0 up to 4K; colour tags (BT.2020, PQ/HLG) carry over from the
            // source. Decoding stays on the processor: faster than the card here.
            let filter = "scale=w='min(3840,iw)':h='min(2160,ih)':\
                          force_original_aspect_ratio=decrease:force_divisible_by=2,\
                          format=p010le";
            // Only planned when the encoder writes HEVC (`DeviceProfile::hevc_output`).
            let name = encoder.hevc_name().unwrap_or("libx265");
            push(&["-vf", filter, "-c:v", name, "-profile:v", "main10"]);
            match encoder {
                VideoEncoder::Nvenc => push(&["-preset", "p4", "-forced-idr", "1"]),
                VideoEncoder::Qsv => push(&["-preset", "faster", "-forced_idr", "1"]),
                VideoEncoder::Amf => push(&["-quality", "balanced", "-forced_idr", "1"]),
                VideoEncoder::VideoToolbox => push(&["-realtime", "1"]),
                // Never planned: no 10-bit input (`VideoEncoder::hevc_name`).
                VideoEncoder::MediaCodec => push(&["-bitrate_mode", "vbr", "-g", "30"]),
                VideoEncoder::X264 => push(&["-preset", "veryfast"]),
            }
            push(&["-b:v", "20M", "-maxrate", "30M", "-bufsize", "60M"]);
            push(&["-force_key_frames", "expr:gte(t,n_forced*2)"]);
            if plan.hls_fmp4() {
                push(&["-tag:v", "hvc1"]);
            }
        }
    }
    match plan.audio {
        AudioAction::Copy => push(&["-c:a", "copy"]),
        AudioAction::Encode => {
            push(&["-c:a", "aac", "-ac", "2", "-b:a", "192k"]);
            // The AAC encoder opens with a frame of start-up silence (its "priming"),
            // stamped one frame (21 ms) before the run's start. Where a device plays on
            // from one run's segments into another's, that frame took the place of the
            // earlier run's last real one: 21 ms of silence and a repeated timestamp at
            // every such join (and, in fMP4, all of a run's sound 21 ms late). Each run
            // drops it, so its sound starts at its start.
            if matches!(output, Output::HlsSegments { .. }) {
                push(&["-bsf:a", "noise=drop=not(n)"]);
            }
        }
    }
    // Streams start at 0, except MPEG-TS whole-film segments: they keep the film's
    // clock exactly (make_zero would undo -output_ts_offset; make_non_negative would
    // move the film's start by a reordering delay, and no later run's). MPEG-TS adds
    // its own 1.4 s, so nothing goes below 0.
    // A DLNA time seek likewise keeps the clock of the stream the TV asked into.
    let shift = match output {
        Output::HlsSegments { .. } if !plan.hls_fmp4() => "disabled",
        Output::Pipe { seek_ms } if *seek_ms > 0 => "disabled",
        _ => "make_zero",
    };
    push(&[
        "-avoid_negative_ts",
        shift,
        "-max_muxing_queue_size",
        "4096",
    ]);
    match output {
        Output::Pipe { seek_ms } => {
            if *seek_ms > 0 {
                push(&["-output_ts_offset", &format_secs(*seek_ms as f64 / 1000.0)]);
            }
            push(&["-f", "mpegts", "pipe:1"]);
        }
        Output::Hls => {
            // An EVENT playlist that grows as segments are written (temp_file: a segment
            // is listed only once complete); the receiver plays it from the start.
            push(&[
                "-f",
                "hls",
                "-hls_time",
                &HLS_SEGMENT_SECS.to_string(),
                "-hls_list_size",
                "0",
                "-hls_playlist_type",
                "event",
                "-hls_flags",
                "independent_segments+temp_file",
            ]);
            let segments = if plan.hls_fmp4() {
                push(&[
                    "-hls_segment_type",
                    "fmp4",
                    "-hls_fmp4_init_filename",
                    HLS_INIT,
                ]);
                "seg%05d.m4s"
            } else {
                push(&["-hls_segment_type", "mpegts"]);
                "seg%05d.ts"
            };
            push(&["-hls_segment_filename", segments, HLS_PLAYLIST]);
        }
        Output::HlsSegments { first } => {
            let fmp4 = plan.hls_fmp4();
            let copy = plan.copies_key_frames();
            if !fmp4 {
                // Timestamps on the film's clock, so segments of different runs line up,
                // a second late: video that reorders frames then never decodes before 0
                // (the muxer would move run 0 alone by that delay).
                let offset = format_secs(plan.run_start(*first) + TS_LEAD);
                push(&["-output_ts_offset", &offset]);
            }
            // Copied video: a file at every key frame (numbered from 0), joined into the
            // playlist's segments when served. Else one file per segment.
            let (hls_time, start_number) = if copy {
                ("0.001".to_owned(), "0".to_owned())
            } else {
                (HLS_SEGMENT_SECS.to_string(), first.to_string())
            };
            push(&[
                "-f",
                "hls",
                "-hls_time",
                &hls_time,
                "-hls_list_size",
                "0",
                "-hls_flags",
                "independent_segments+temp_file",
                "-start_number",
                &start_number,
            ]);
            let segments = if fmp4 {
                // No edit list: every run's init segment is then the same, and a
                // segment's time is only its `tfdt` (shifted when served).
                push(&[
                    "-hls_segment_type",
                    "fmp4",
                    "-hls_fmp4_init_filename",
                    &run_init_name(*first),
                    "-hls_segment_options",
                    "use_editlist=0",
                ]);
                if copy {
                    format!("r{first}-k%05d.m4s")
                } else {
                    format!("r{first}-seg%05d.m4s")
                }
            } else {
                push(&["-hls_segment_type", "mpegts"]);
                if copy {
                    format!("r{first}-k%05d.ts")
                } else {
                    "seg%05d.ts".to_owned()
                }
            };
            push(&[
                "-hls_segment_filename",
                &segments,
                &run_playlist_name(*first),
            ]);
        }
    }
    a
}

/// Seconds for an ffmpeg option: whole numbers as they are, else to the millisecond.
fn format_secs(secs: f64) -> String {
    if secs.fract() == 0.0 {
        format!("{secs:.0}")
    } else {
        format!("{secs:.3}")
    }
}

/// ffmpeg's own playlist of the whole-film run from segment `first` (copied video:
/// lists the run's key frame files and their lengths).
pub fn run_playlist_name(first: u64) -> String {
    format!("run-{first}.m3u8")
}

/// File name of segment `n` (`segNNNNN.ts`, or `.m4s` for fragmented MP4).
pub fn segment_name(n: u64, fmp4: bool) -> String {
    format!("seg{n:05}.{}", if fmp4 { "m4s" } else { "ts" })
}

/// File name of fragmented-MP4 segment `n` as the whole-film run from segment
/// `first` writes it (see [`Output::HlsSegments`]).
pub fn run_segment_name(first: u64, n: u64) -> String {
    format!("r{first}-seg{n:05}.m4s")
}

/// File name of the init segment the whole-film run from segment `first` writes.
pub fn run_init_name(first: u64) -> String {
    format!("r{first}-init.mp4")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::probe::AudioInfo;

    fn info(format: &str, video: (&str, &str, u32), audio: &[&str]) -> MediaInfo {
        MediaInfo {
            format_name: format.into(),
            duration_secs: Some(5400.0),
            video: Some(VideoInfo {
                index: 0,
                codec: video.0.into(),
                pix_fmt: Some(video.1.into()),
                height: video.2,
                color_transfer: None,
            }),
            audio: audio
                .iter()
                .enumerate()
                .map(|(i, c)| AudioInfo {
                    index: i + 1,
                    codec: (*c).into(),
                    default: false,
                    channels: 2,
                })
                .collect(),
            keyframes: None,
        }
    }

    const MP4: &str = "mov,mp4,m4a,3gp,3g2,mj2";
    const MKV: &str = "matroska,webm";

    #[test]
    fn plain_mp4_plays_directly_everywhere() {
        let file = info(MP4, ("h264", "yuv420p", 1080), &["aac"]);
        for p in [DeviceProfile::chromecast(None), DeviceProfile::dlna()] {
            assert_eq!(first_level(Some(&file), &p), Level::Direct);
            assert_eq!(plan(Level::Direct, Some(&file), &p), None);
        }
    }

    #[test]
    fn surround_sound_is_mixed_down_for_a_chromecast_tv_and_the_video_kept() {
        let mut file = info(MP4, ("h264", "yuv420p", 1080), &["aac"]);
        file.audio[0].channels = 6;
        // A TV with Chromecast built in refused 5.1 AAC that it played in stereo.
        for model in [Some("Smart TV Pro"), Some("Chromecast"), None] {
            let tv = DeviceProfile::chromecast(model);
            assert_eq!(first_level(Some(&file), &tv), Level::Remux, "{model:?}");
            let p = plan(Level::Remux, Some(&file), &tv).unwrap();
            assert_eq!((p.video, p.audio), (VideoAction::Copy, AudioAction::Encode));
            let args = ffmpeg_args(
                &p,
                "http://127.0.0.1:1/x",
                0,
                VideoEncoder::X264,
                &Output::Hls,
            );
            assert!(args.windows(2).any(|w| w == ["-ac", "2"]));
        }
        // Stereo, or an unknown channel count, still plays as it is.
        for channels in [2, 0] {
            file.audio[0].channels = channels;
            let tv = DeviceProfile::chromecast(Some("Smart TV Pro"));
            assert_eq!(first_level(Some(&file), &tv), Level::Direct);
        }
        // A Google TV and a DLNA TV keep the surround track.
        file.audio[0].channels = 6;
        let gtv = DeviceProfile::chromecast(Some("Chromecast with Google TV"));
        assert_eq!(first_level(Some(&file), &gtv), Level::Direct);
        assert_eq!(
            first_level(Some(&file), &DeviceProfile::dlna()),
            Level::Direct
        );
    }

    #[test]
    fn mkv_with_h264_is_only_repackaged() {
        let file = info(MKV, ("h264", "yuv420p", 1080), &["aac"]);
        let p = DeviceProfile::chromecast(Some("Chromecast"));
        assert_eq!(first_level(Some(&file), &p), Level::Remux);
        let plan = plan(Level::Remux, Some(&file), &p).unwrap();
        assert_eq!(plan.video, VideoAction::Copy);
        assert_eq!(plan.audio, AudioAction::Copy);
    }

    #[test]
    fn dts_audio_is_converted_and_the_video_kept() {
        let file = info(MKV, ("h264", "yuv420p", 1080), &["dts"]);
        let plan = plan(Level::Remux, Some(&file), &DeviceProfile::dlna()).unwrap();
        assert_eq!(plan.video, VideoAction::Copy);
        assert_eq!(plan.audio, AudioAction::Encode);
        assert_eq!(plan.audio_index, Some(1));
    }

    #[test]
    fn hevc_10bit_depends_on_the_chromecast_model() {
        let file = info(MKV, ("hevc", "yuv420p10le", 2160), &["eac3"]);
        let old = plan(
            Level::Remux,
            Some(&file),
            &DeviceProfile::chromecast(Some("Chromecast")),
        )
        .unwrap();
        assert_eq!(old.video, VideoAction::Encode { tonemap: false });
        let gtv = plan(
            Level::Remux,
            Some(&file),
            &DeviceProfile::chromecast(Some("Chromecast with Google TV")),
        )
        .unwrap();
        assert_eq!(gtv.video, VideoAction::Copy);
        assert!(gtv.hevc_copy);
        assert!(gtv.hls_fmp4());
        let args = ffmpeg_args(
            &gtv,
            "http://127.0.0.1:1/x",
            0,
            VideoEncoder::X264,
            &Output::Hls,
        );
        assert!(args.windows(2).any(|w| w == ["-tag:v", "hvc1"]));
        assert!(args.windows(2).any(|w| w == ["-hls_segment_type", "fmp4"]));
        assert_eq!(args.last().map(String::as_str), Some(HLS_PLAYLIST));
    }

    #[test]
    fn an_unknown_chromecast_tv_tries_hevc_and_4k_then_falls_back_to_h264() {
        let file = info(MKV, ("hevc", "yuv420p10le", 1080), &["eac3"]);
        for model in [Some("Smart TV Pro"), Some("BRAVIA 4K VH2"), None] {
            let tv = DeviceProfile::chromecast(model);
            assert_eq!(first_level(Some(&file), &tv), Level::Remux);
            let copy = plan(Level::Remux, Some(&file), &tv).unwrap();
            assert_eq!(copy.video, VideoAction::Copy, "{model:?}");
            assert!(copy.hls_fmp4());
            assert_eq!(
                next_level(Level::Remux, Some(&file), &tv),
                Some(Level::Full)
            );
            assert_eq!(
                plan(Level::Full, Some(&file), &tv).unwrap().video,
                VideoAction::Encode { tonemap: false }
            );
            // Even an MP4 it would likely play is repackaged first, never sent as it is.
            let mp4 = info(MP4, ("hevc", "yuv420p10le", 2160), &["aac"]);
            assert_eq!(first_level(Some(&mp4), &tv), Level::Remux);
        }
        // The first Chromecasts and Nest Hubs: H.264 only, no HEVC to try.
        for model in ["Chromecast", "Google Nest Hub"] {
            let old = DeviceProfile::chromecast(Some(model));
            assert_eq!(
                plan(Level::Remux, Some(&file), &old).unwrap().video,
                VideoAction::Encode { tonemap: false },
                "{model}"
            );
        }
        // A Google TV surely plays an HEVC MP4: sent as it is.
        let mp4 = info(MP4, ("hevc", "yuv420p10le", 2160), &["aac"]);
        let gtv = DeviceProfile::chromecast(Some("Chromecast with Google TV"));
        assert_eq!(first_level(Some(&mp4), &gtv), Level::Direct);
    }

    #[test]
    fn hevc_on_dlna_is_tried_as_a_copy_then_converted() {
        let file = info(MKV, ("hevc", "yuv420p10le", 2160), &["aac"]);
        let p = DeviceProfile::dlna();
        assert_eq!(first_level(Some(&file), &p), Level::Remux);
        assert_eq!(
            plan(Level::Remux, Some(&file), &p).unwrap().video,
            VideoAction::Copy
        );
        assert_eq!(next_level(Level::Remux, Some(&file), &p), Some(Level::Full));
        assert_eq!(next_level(Level::Full, Some(&file), &p), None);
    }

    #[test]
    fn ladder_skips_a_step_that_changes_nothing() {
        // AV1 + TrueHD: the repackage step already converts everything.
        let file = info(MKV, ("av1", "yuv420p", 1080), &["truehd"]);
        let p = DeviceProfile::dlna();
        assert_eq!(next_level(Level::Remux, Some(&file), &p), None);
        // Unknown file: straight from the original to a full conversion.
        assert_eq!(next_level(Level::Direct, None, &p), Some(Level::Full));
    }

    #[test]
    fn hdr_is_tone_mapped_when_converted() {
        let mut file = info(MKV, ("hevc", "yuv420p10le", 2160), &["aac"]);
        if let Some(v) = file.video.as_mut() {
            v.color_transfer = Some("smpte2084".into());
        }
        let full = plan(Level::Full, Some(&file), &DeviceProfile::dlna()).unwrap();
        assert_eq!(full.video, VideoAction::Encode { tonemap: true });
        let args = ffmpeg_args(
            &full,
            "http://127.0.0.1:1/x",
            600,
            VideoEncoder::Amf,
            &Output::Pipe { seek_ms: 0 },
        );
        let vf = args
            .iter()
            .position(|a| a == "-vf")
            .map(|i| args[i + 1].clone());
        assert!(vf.is_some_and(|f| f.contains("tonemap=hable") && f.ends_with("format=nv12")));
        // Seeking is done on the input, before -i.
        let ss = args.iter().position(|a| a == "-ss");
        let input = args.iter().position(|a| a == "-i");
        assert!(matches!((ss, input), (Some(s), Some(i)) if s < i));
        assert_eq!(args.last().map(String::as_str), Some("pipe:1"));
        assert!(args.windows(2).any(|w| w == ["-f", "mpegts"]));
        // A pipe is paced by the TV reading it: no read rate limit.
        assert!(!args.iter().any(|a| a == "-readrate"));
        // AMF cuts only at IDR frames.
        assert!(args.windows(2).any(|w| w == ["-forced_idr", "1"]));
        assert!(!args.iter().any(|a| a == "-output_ts_offset"));
    }

    #[test]
    fn a_dlna_time_seek_converts_from_there_on_the_stream_s_clock() {
        let file = info(MKV, ("hevc", "yuv420p", 1080), &["eac3"]);
        let full = plan(Level::Full, Some(&file), &DeviceProfile::dlna()).unwrap();
        // The stream began at 600 s; the TV asked for 125.5 s into it.
        let args = ffmpeg_args(
            &full,
            "x.mkv",
            600,
            VideoEncoder::Amf,
            &Output::Pipe { seek_ms: 125_500 },
        );
        let has = |pair: [&str; 2]| args.windows(2).any(|w| w == pair);
        assert!(has(["-ss", "725.500"]));
        assert!(has(["-output_ts_offset", "125.500"]));
        // make_zero would undo the offset.
        assert!(has(["-avoid_negative_ts", "disabled"]));
        assert_eq!(args.last().map(String::as_str), Some("pipe:1"));
    }

    #[test]
    fn a_chromecast_gets_a_growing_hls_playlist_with_ts_segments() {
        let file = info(MKV, ("hevc", "yuv420p10le", 1080), &["eac3"]);
        let p = DeviceProfile::chromecast(Some("Chromecast"));
        let plan = plan(Level::Remux, Some(&file), &p).unwrap();
        assert_eq!(plan.video, VideoAction::Encode { tonemap: false });
        assert!(!plan.hls_fmp4());
        assert_eq!(Target::Chromecast.content_type(), "application/x-mpegURL");
        let args = ffmpeg_args(
            &plan,
            "http://127.0.0.1:1/x",
            102,
            VideoEncoder::Amf,
            &Output::Hls,
        );
        assert!(args.windows(2).any(|w| w == ["-f", "hls"]));
        assert!(
            args.windows(2)
                .any(|w| w == ["-hls_playlist_type", "event"])
        );
        assert!(
            args.windows(2)
                .any(|w| w == ["-hls_segment_type", "mpegts"])
        );
        assert!(args.windows(2).any(|w| w == ["-hls_list_size", "0"]));
        assert!(
            args.windows(2)
                .any(|w| w == ["-hls_segment_filename", "seg%05d.ts"])
        );
        // Paced to the film after a head start; the rate limit is an input option.
        let rate = args.iter().position(|a| a == "-readrate");
        let input = args.iter().position(|a| a == "-i");
        assert!(matches!((rate, input), (Some(r), Some(i)) if r < i));
        assert!(!args.iter().any(|a| a == "pipe:1"));
    }

    #[test]
    fn a_converted_film_is_one_playlist_from_start_to_end() {
        let mut file = info(MKV, ("hevc", "yuv420p10le", 1080), &["eac3"]);
        file.duration_secs = Some(10.5);
        let p = DeviceProfile::chromecast(Some("Chromecast"));
        let plan = plan(Level::Remux, Some(&file), &p).unwrap();
        assert!(plan.whole_film());
        assert_eq!(plan.segment_count(), 3);
        let playlist = plan.whole_film_playlist().unwrap();
        assert!(playlist.contains("#EXT-X-PLAYLIST-TYPE:VOD"));
        assert!(playlist.ends_with("#EXT-X-ENDLIST\n"));
        assert!(playlist.contains(
            "#EXTINF:4.000,\nseg00000.ts\n#EXTINF:4.000,\nseg00001.ts\n#EXTINF:2.500,\nseg00002.ts\n"
        ));
        // A last bit too short for its own segment joins the one before.
        file.duration_secs = Some(20.006);
        let short = super::plan(Level::Remux, Some(&file), &p).unwrap();
        assert_eq!(short.segment_count(), 5);
        assert!(
            short
                .whole_film_playlist()
                .unwrap()
                .contains("#EXTINF:4.006,\nseg00004.ts\n")
        );

        // A run from segment 285 (19:00) keeps the film's clock and numbering.
        let args = ffmpeg_args(
            &plan,
            "http://127.0.0.1:1/x",
            285 * HLS_SEGMENT_SECS,
            VideoEncoder::Amf,
            &Output::HlsSegments { first: 285 },
        );
        let ss = args.iter().position(|a| a == "-ss").unwrap();
        assert_eq!(args[ss + 1], "1140");
        assert!(args.windows(2).any(|w| w == ["-output_ts_offset", "1141"]));
        assert!(
            args.windows(2)
                .any(|w| w == ["-avoid_negative_ts", "disabled"])
        );
        assert!(args.windows(2).any(|w| w == ["-start_number", "285"]));
        assert!(
            args.windows(2)
                .any(|w| w == ["-hls_segment_filename", "seg%05d.ts"])
        );
        assert_eq!(args.last().map(String::as_str), Some("run-285.m3u8"));
    }

    #[test]
    fn the_phone_ffmpeg_builds_have_everything_a_cast_conversion_uses() {
        // HDR HEVC + AC3: video and audio converted, tone-mapped, every output.
        let mut file = info(MKV, ("hevc", "yuv420p10le", 2160), &["ac3"]);
        file.duration_secs = Some(30.0);
        if let Some(v) = file.video.as_mut() {
            v.color_transfer = Some("smpte2084".into());
        }
        let cc = DeviceProfile::chromecast(Some("Chromecast"));
        let p = plan(Level::Full, Some(&file), &cc).unwrap();
        assert_eq!(p.audio, AudioAction::Encode);
        for output in [
            Output::HlsSegments { first: 0 },
            Output::Hls,
            Output::Pipe { seek_ms: 4000 },
        ] {
            for encoder in [VideoEncoder::VideoToolbox, VideoEncoder::MediaCodec] {
                let args = ffmpeg_args(&p, "x.mkv", 0, encoder, &output);
                let missing = crate::trimmed_build::missing(&args);
                assert!(missing.is_empty(), "{output:?} {encoder:?}: {missing:?}");
            }
        }
    }

    #[test]
    fn whole_film_runs_drop_the_aac_encoder_s_start_up_frame() {
        // AC3 -> AAC for an H.264-only Chromecast: the film in runs that a device plays
        // on from one into the next.
        let mut file = info(MKV, ("hevc", "yuv420p10le", 2160), &["ac3"]);
        file.duration_secs = Some(30.0);
        let cc = DeviceProfile::chromecast(Some("Chromecast"));
        let p = plan(Level::Full, Some(&file), &cc).unwrap();
        assert!(p.whole_film());
        assert_eq!(p.audio, AudioAction::Encode);
        let drops = |output: &Output| {
            ffmpeg_args(&p, "x.mkv", 0, VideoEncoder::Amf, output)
                .windows(2)
                .any(|w| w == ["-bsf:a", "noise=drop=not(n)"])
        };
        // Every run, the first one too: all runs then keep the same timing.
        assert!(drops(&Output::HlsSegments { first: 0 }));
        assert!(drops(&Output::HlsSegments { first: 3 }));
        // A single run (growing playlist, DLNA pipe) joins nothing: left as it is.
        assert!(!drops(&Output::Hls));
        assert!(!drops(&Output::Pipe { seek_ms: 4000 }));
    }

    #[test]
    fn a_4k_hdr_conversion_stays_4k_hdr_where_the_device_and_this_machine_can() {
        let mut file = info(MKV, ("av1", "yuv420p10le", 2160), &["eac3"]);
        if let Some(v) = file.video.as_mut() {
            v.color_transfer = Some("smpte2084".into());
        }
        let gtv = DeviceProfile::chromecast(Some("Chromecast with Google TV"));
        // This machine writes no HEVC: 1080p H.264, tone-mapped.
        let sdr = plan(Level::Remux, Some(&file), &gtv).unwrap();
        assert_eq!(sdr.video, VideoAction::Encode { tonemap: true });
        assert!(!sdr.hls_fmp4());

        let gtv = gtv.with_hevc_output(true);
        let hdr = plan(Level::Remux, Some(&file), &gtv).unwrap();
        assert_eq!(hdr.video, VideoAction::EncodeHevc);
        assert!(hdr.whole_film() && hdr.hls_fmp4());
        let playlist = hdr.whole_film_playlist().unwrap();
        assert!(playlist.contains("#EXT-X-VERSION:7\n"));
        assert!(playlist.contains("#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:4.000,\nseg00000.m4s\n"));
        // The last step is still 1080p H.264, the one every device plays.
        assert_eq!(
            next_level(Level::Remux, Some(&file), &gtv),
            Some(Level::Full)
        );
        assert_eq!(
            plan(Level::Full, Some(&file), &gtv).unwrap().video,
            VideoAction::Encode { tonemap: true }
        );

        let args = ffmpeg_args(
            &hdr,
            "http://127.0.0.1:1/x",
            285 * HLS_SEGMENT_SECS,
            VideoEncoder::Amf,
            &Output::HlsSegments { first: 285 },
        );
        let has = |pair: [&str; 2]| args.windows(2).any(|w| w == pair);
        assert!(has(["-c:v", "hevc_amf"]) && has(["-profile:v", "main10"]));
        assert!(has(["-tag:v", "hvc1"]) && has(["-forced_idr", "1"]));
        assert!(has(["-hls_segment_type", "fmp4"]));
        assert!(has(["-hls_fmp4_init_filename", "r285-init.mp4"]));
        assert!(has(["-hls_segment_options", "use_editlist=0"]));
        assert!(has(["-hls_segment_filename", "r285-seg%05d.m4s"]));
        assert!(has(["-avoid_negative_ts", "make_zero"]));
        // fMP4 ignores the offset; segments are moved to film time when served.
        assert!(!args.iter().any(|a| a == "-output_ts_offset"));
        let vf = args.iter().position(|a| a == "-vf").map(|i| &args[i + 1]);
        assert!(vf.is_some_and(|f| f.contains("min(3840,iw)") && f.ends_with("format=p010le")));
        assert!(!vf.is_some_and(|f| f.contains("tonemap")));

        // Nothing to keep (1080p SDR) or an old Chromecast: H.264 as before.
        let small = info(MKV, ("av1", "yuv420p", 1080), &["eac3"]);
        assert_eq!(
            plan(Level::Remux, Some(&small), &gtv).unwrap().video,
            VideoAction::Encode { tonemap: false }
        );
        let old = DeviceProfile::chromecast(Some("Chromecast")).with_hevc_output(true);
        assert_eq!(
            plan(Level::Remux, Some(&file), &old).unwrap().video,
            VideoAction::Encode { tonemap: true }
        );
        // A DLNA TV gets 4K HEVC in MPEG-TS first, then 1080p H.264 if that fails.
        let tv = DeviceProfile::dlna().with_hevc_output(true);
        let dlna = plan(Level::Remux, Some(&file), &tv).unwrap();
        assert_eq!(dlna.video, VideoAction::EncodeHevc);
        assert!(!dlna.hls_fmp4());
        let args = ffmpeg_args(
            &dlna,
            "x.mkv",
            0,
            VideoEncoder::Nvenc,
            &Output::Pipe { seek_ms: 0 },
        );
        assert!(args.windows(2).any(|w| w == ["-c:v", "hevc_nvenc"]));
        assert!(!args.iter().any(|a| a == "hvc1"));
    }

    #[test]
    fn copied_video_is_cut_at_its_own_key_frames() {
        let mut file = info(MKV, ("h264", "yuv420p", 1080), &["eac3"]);
        file.duration_secs = Some(30.0);
        file.keyframes = Some(vec![0.0, 2.29, 4.58, 6.88, 9.17, 11.46, 25.0, 29.5]);
        let cc = DeviceProfile::chromecast(Some("Chromecast"));
        let p = plan(Level::Remux, Some(&file), &cc).unwrap();
        assert_eq!(p.video, VideoAction::Copy);
        assert!(p.whole_film() && p.copies_key_frames() && !p.hls_fmp4());
        // At least 4 s apart, and not in the last second.
        assert_eq!(p.cuts.as_deref(), Some(&[0.0, 4.58, 9.17, 25.0][..]));
        assert_eq!(p.segment_count(), 4);
        assert_eq!(
            [0.0, 9.0, 9.17, 1140.0].map(|s| p.segment_at(s)),
            [0, 1, 2, 3]
        );
        let playlist = p.whole_film_playlist().unwrap();
        assert!(
            playlist.contains(
                "#EXT-X-TARGETDURATION:17
"
            ),
            "{playlist}"
        );
        assert!(playlist.contains(
            "#EXTINF:4.590,
seg00001.ts
#EXTINF:15.830,
seg00002.ts
"
        ));
        assert!(playlist.contains(
            "#EXTINF:5.000,
seg00003.ts
#EXT-X-ENDLIST"
        ));

        // A run for segment 2 starts a key frame early, just past it; a file per key frame.
        assert_eq!(p.run_key_frame(2), 4.58);
        let args = ffmpeg_args(
            &p,
            "x.mkv",
            0,
            VideoEncoder::Amf,
            &Output::HlsSegments { first: 2 },
        );
        let has = |pair: [&str; 2]| args.windows(2).any(|w| w == pair);
        assert!(has(["-ss", "4.780"]) && has(["-output_ts_offset", "5.780"]));
        assert!(has(["-c:v", "copy"]) && has(["-hls_time", "0.001"]));
        assert!(has(["-start_number", "0"]) && has(["-hls_segment_filename", "r2-k%05d.ts"]));
        assert!(has(["-avoid_negative_ts", "disabled"]));
        assert_eq!(args.last().map(String::as_str), Some("run-2.m3u8"));

        // A Google TV gets copied HEVC in fragmented MP4, with the audio converted (its
        // start must be exact), even AAC it would play.
        let mut hevc = info(MKV, ("hevc", "yuv420p10le", 1080), &["aac"]);
        hevc.keyframes = file.keyframes.clone();
        hevc.duration_secs = Some(30.0);
        let gtv = DeviceProfile::chromecast(Some("Chromecast with Google TV"));
        let p = plan(Level::Remux, Some(&hevc), &gtv).unwrap();
        assert!(p.copies_key_frames() && p.hls_fmp4());
        assert_eq!(p.audio, AudioAction::Encode);
        let args = ffmpeg_args(
            &p,
            "x.mkv",
            0,
            VideoEncoder::Amf,
            &Output::HlsSegments { first: 0 },
        );
        assert!(!args.iter().any(|a| a == "-ss" || a == "-output_ts_offset"));
        assert!(
            args.windows(2)
                .any(|w| w == ["-hls_segment_filename", "r0-k%05d.m4s"])
        );
        // Without the key frames: the growing playlist, audio copied.
        hevc.keyframes = None;
        let p = plan(Level::Remux, Some(&hevc), &gtv).unwrap();
        assert!(!p.whole_film());
        assert_eq!(p.audio, AudioAction::Copy);
    }

    #[test]
    fn copied_video_or_an_unknown_length_is_not_a_whole_film() {
        // H.264 is copied: segments can only start at the original's key frames.
        let h264 = info(MKV, ("h264", "yuv420p", 1080), &["eac3"]);
        let cc = DeviceProfile::chromecast(Some("Chromecast"));
        assert!(!plan(Level::Remux, Some(&h264), &cc).unwrap().whole_film());
        let mut unknown = info(MKV, ("hevc", "yuv420p10le", 1080), &["eac3"]);
        unknown.duration_secs = None;
        let p = plan(Level::Full, Some(&unknown), &cc).unwrap();
        assert!(!p.whole_film() && p.whole_film_playlist().is_none());
        // DLNA keeps its live stream.
        assert!(
            !plan(Level::Full, Some(&h264), &DeviceProfile::dlna())
                .unwrap()
                .whole_film()
        );
    }
}
