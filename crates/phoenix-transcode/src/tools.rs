//! Finding the bundled `ffmpeg` / `ffprobe` and the best H.264 encoder on this machine.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use crate::runner;

/// How long an encoder test may take.
const TEST_TIMEOUT: Duration = Duration::from_secs(15);

/// File names of the two programs. Android ships them in the APK as native libraries
/// (the only place an app may run programs from), so they are named like libraries.
#[cfg(windows)]
const PROGRAMS: (&str, &str) = ("ffmpeg.exe", "ffprobe.exe");
#[cfg(target_os = "android")]
const PROGRAMS: (&str, &str) = ("libffmpeg.so", "libffprobe.so");
#[cfg(not(any(windows, target_os = "android")))]
const PROGRAMS: (&str, &str) = ("ffmpeg", "ffprobe");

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
        let ffmpeg = dir.join(PROGRAMS.0);
        let ffprobe = dir.join(PROGRAMS.1);
        (ffmpeg.is_file() && ffprobe.is_file()).then_some(Self { ffmpeg, ffprobe })
    }

    /// Finds FFmpeg: inside the app where it is linked in (iOS), else
    /// `PHOENIX_FFMPEG_DIR`, then (Android) the APK's native library folder, then the
    /// `ffmpeg` folder the Windows build puts next to the app's executable (macOS:
    /// `Contents/Resources/ffmpeg`), then `PATH`.
    pub fn locate() -> Option<Self> {
        if phoenix_fftools::LINKED {
            // Names only: the runner calls the linked-in tools.
            return Some(Self {
                ffmpeg: PathBuf::from("ffmpeg"),
                ffprobe: PathBuf::from("ffprobe"),
            });
        }
        if let Some(dir) = std::env::var_os("PHOENIX_FFMPEG_DIR")
            && let Some(found) = Self::in_dir(Path::new(&dir))
        {
            return Some(found);
        }
        if cfg!(target_os = "android") {
            return own_library_dir().and_then(|dir| Self::in_dir(&dir));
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

/// Folder of the native library this code runs in (Android: the APK's extracted native
/// libraries, where the FFmpeg programs sit beside it), from `/proc/self/maps`.
/// `None` when the libraries stay inside the APK (not extracted): nothing can run there.
fn own_library_dir() -> Option<PathBuf> {
    let here = own_library_dir as fn() -> Option<PathBuf> as usize;
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    library_dir_in_maps(&maps, here)
}

/// The folder of the file mapped at `address` in a `/proc/<pid>/maps` listing.
fn library_dir_in_maps(maps: &str, address: usize) -> Option<PathBuf> {
    maps.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        let (start, end) = fields.next()?.split_once('-')?;
        let start = usize::from_str_radix(start, 16).ok()?;
        let end = usize::from_str_radix(end, 16).ok()?;
        if !(start..end).contains(&address) {
            return None;
        }
        // perms, offset, device, inode, then the path (may hold spaces).
        let path = fields.skip(4).collect::<Vec<_>>().join(" ");
        if !path.starts_with('/') || path.contains(".apk!") {
            return None;
        }
        Path::new(&path).parent().map(Path::to_path_buf)
    })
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
    /// Android MediaCodec (the phone's hardware encoder).
    MediaCodec,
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
            Self::MediaCodec => "h264_mediacodec",
            Self::X264 => "libx264",
        }
    }

    /// The same GPU's HEVC encoder (4K/HDR conversions); `None` for x264 (software
    /// HEVC is far too slow for 4K in real time) and MediaCodec (FFmpeg feeds it 8-bit
    /// frames only: a 10-bit test clip would pass, quietly made 8-bit).
    pub fn hevc_name(self) -> Option<&'static str> {
        match self {
            Self::Nvenc => Some("hevc_nvenc"),
            Self::Qsv => Some("hevc_qsv"),
            Self::Amf => Some("hevc_amf"),
            Self::VideoToolbox => Some("hevc_videotoolbox"),
            Self::MediaCodec => None,
            Self::X264 => None,
        }
    }

    /// Hardware encoders worth trying on this OS, best first.
    fn hardware_candidates() -> &'static [VideoEncoder] {
        if cfg!(any(target_os = "macos", target_os = "ios")) {
            &[Self::VideoToolbox]
        } else if cfg!(target_os = "android") {
            &[Self::MediaCodec]
        } else {
            &[Self::Nvenc, Self::Qsv, Self::Amf]
        }
    }
}

/// A short test encode of `filter`ed test frames with `codec` (plus `extra` options).
fn test_encode(filter: &str, codec: &str, extra: &[&str]) -> Vec<String> {
    let mut args = vec![
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=1280x720:d=0.2",
        "-vf",
        filter,
        "-c:v",
        codec,
    ];
    args.extend_from_slice(extra);
    args.extend_from_slice(&["-f", "null", "-"]);
    args.into_iter().map(str::to_owned).collect()
}

/// Picks the first hardware encoder that really encodes a test clip (a listed encoder
/// fails when the GPU or its driver is missing), else x264.
pub(crate) async fn detect_encoder(ffmpeg: &Path) -> VideoEncoder {
    for &enc in VideoEncoder::hardware_candidates() {
        let args = test_encode("format=nv12", enc.ffmpeg_name(), &[]);
        if runner::ffmpeg_succeeds(ffmpeg, &args, TEST_TIMEOUT).await {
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
    let args = test_encode("format=p010le", name, &["-profile:v", "main10"]);
    let ok = runner::ffmpeg_succeeds(ffmpeg, &args, TEST_TIMEOUT).await;
    if ok {
        tracing::info!(encoder = name, "4K/HDR cast conversion available");
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::library_dir_in_maps;
    use std::path::PathBuf;

    #[test]
    fn finds_the_folder_of_the_library_this_code_runs_in() {
        let maps = "\
7a0000-7a1000 r--p 00000000 fd:05 123 /system/lib64/libc.so
7b0000-7b8000 r-xp 00010000 fd:05 456 /data/app/~~a1/org.example-b2/lib/arm64/librust_lib_phoenix.so
7c0000-7c8000 r-xp 00020000 fd:05 789 /data/app/~~a1/org.example-b2/base.apk!/lib/arm64-v8a/librust_lib_phoenix.so
7d0000-7d1000 rw-p 00000000 00:00 0 [anon:scudo]
";
        assert_eq!(
            library_dir_in_maps(maps, 0x7b4000),
            Some(PathBuf::from("/data/app/~~a1/org.example-b2/lib/arm64"))
        );
        // Libraries kept inside the APK: no folder to run programs from.
        assert_eq!(library_dir_in_maps(maps, 0x7c4000), None);
        assert_eq!(library_dir_in_maps(maps, 0x7d0010), None);
        assert_eq!(library_dir_in_maps(maps, 0x10), None);
    }
}
