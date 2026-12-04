//! Finding the bundled `ffmpeg` / `ffprobe` and the best H.264 encoder on this machine.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

#[cfg(windows)]
const EXE_SUFFIX: &str = ".exe";
#[cfg(not(windows))]
const EXE_SUFFIX: &str = "";

/// Paths of the two FFmpeg programs the app runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfmpegTools {
    /// `ffmpeg` executable.
    pub ffmpeg: PathBuf,
    /// `ffprobe` executable.
    pub ffprobe: PathBuf,
}

impl FfmpegTools {
    /// Both programs in `dir`, if they are there.
    pub fn in_dir(dir: &Path) -> Option<Self> {
        let ffmpeg = dir.join(format!("ffmpeg{EXE_SUFFIX}"));
        let ffprobe = dir.join(format!("ffprobe{EXE_SUFFIX}"));
        (ffmpeg.is_file() && ffprobe.is_file()).then_some(Self { ffmpeg, ffprobe })
    }

    /// Finds FFmpeg: `PHOENIX_FFMPEG_DIR`, then the `ffmpeg` folder the Windows build puts
    /// next to the app's executable (macOS: `Contents/Resources/ffmpeg`), then `PATH`.
    pub fn locate() -> Option<Self> {
        if let Some(dir) = std::env::var_os("PHOENIX_FFMPEG_DIR")
            && let Some(found) = Self::in_dir(Path::new(&dir))
        {
            return Some(found);
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(exe_dir) = exe.parent()
        {
            let bundled = [
                exe_dir.join("ffmpeg"),
                exe_dir.join("..").join("Resources").join("ffmpeg"),
            ];
            if let Some(found) = bundled.iter().find_map(|d| Self::in_dir(d)) {
                return Some(found);
            }
        }
        std::env::var_os("PATH")
            .and_then(|path| std::env::split_paths(&path).find_map(|d| Self::in_dir(&d)))
    }
}

/// A command for an FFmpeg program: no console window, no stdin, killed when dropped.
pub(crate) fn command(program: &Path) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(program);
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    {
        /// `CREATE_NO_WINDOW`: no console flashes up for each conversion.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// H.264 encoder used for conversions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoEncoder {
    /// NVIDIA NVENC.
    Nvenc,
    /// Intel Quick Sync.
    Qsv,
    /// AMD AMF.
    Amf,
    /// Apple VideoToolbox.
    VideoToolbox,
    /// Software x264 (always there, uses the CPU).
    X264,
}

impl VideoEncoder {
    /// FFmpeg encoder name.
    pub fn ffmpeg_name(self) -> &'static str {
        match self {
            Self::Nvenc => "h264_nvenc",
            Self::Qsv => "h264_qsv",
            Self::Amf => "h264_amf",
            Self::VideoToolbox => "h264_videotoolbox",
            Self::X264 => "libx264",
        }
    }

    /// The same GPU's HEVC encoder (4K/HDR conversions); `None` for x264 (software
    /// HEVC is far too slow for 4K in real time).
    pub fn hevc_name(self) -> Option<&'static str> {
        match self {
            Self::Nvenc => Some("hevc_nvenc"),
            Self::Qsv => Some("hevc_qsv"),
            Self::Amf => Some("hevc_amf"),
            Self::VideoToolbox => Some("hevc_videotoolbox"),
            Self::X264 => None,
        }
    }

    /// Hardware encoders worth trying on this OS, best first.
    fn hardware_candidates() -> &'static [VideoEncoder] {
        if cfg!(target_os = "macos") {
            &[Self::VideoToolbox]
        } else {
            &[Self::Nvenc, Self::Qsv, Self::Amf]
        }
    }
}

/// Picks the first hardware encoder that really encodes a test clip (a listed encoder
/// fails when the GPU or its driver is missing), else x264.
pub(crate) async fn detect_encoder(ffmpeg: &Path) -> VideoEncoder {
    for &enc in VideoEncoder::hardware_candidates() {
        let mut cmd = command(ffmpeg);
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=1280x720:d=0.2",
            "-vf",
            "format=nv12",
            "-c:v",
            enc.ffmpeg_name(),
            "-f",
            "null",
            "-",
        ]);
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
        let ok = tokio::time::timeout(Duration::from_secs(15), cmd.status())
            .await
            .is_ok_and(|r| r.is_ok_and(|s| s.success()));
        if ok {
            tracing::info!(
                encoder = enc.ffmpeg_name(),
                "cast conversion uses hardware encoding"
            );
            return enc;
        }
    }
    tracing::info!("cast conversion uses software encoding (x264)");
    VideoEncoder::X264
}

/// Whether `encoder`'s GPU also encodes 10-bit HEVC (Main 10): what 4K/HDR conversions
/// need. Checked by encoding a test clip, like [`detect_encoder`].
pub(crate) async fn detect_hevc(ffmpeg: &Path, encoder: VideoEncoder) -> bool {
    let Some(name) = encoder.hevc_name() else {
        return false;
    };
    let mut cmd = command(ffmpeg);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=1280x720:d=0.2",
        "-vf",
        "format=p010le",
        "-c:v",
        name,
        "-profile:v",
        "main10",
        "-f",
        "null",
        "-",
    ]);
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    let ok = tokio::time::timeout(Duration::from_secs(15), cmd.status())
        .await
        .is_ok_and(|r| r.is_ok_and(|s| s.success()));
    if ok {
        tracing::info!(encoder = name, "4K/HDR cast conversion available");
    }
    ok
}
