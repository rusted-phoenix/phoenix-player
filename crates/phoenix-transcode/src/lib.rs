//! Converts videos for Chromecast and DLNA TVs with a bundled FFmpeg (ADR 0021).
//!
//! - [`probe`]: what is inside a file (`ffprobe`).
//! - [`plan`]: what a device plays, the Direct → Remux → Full ladder, `ffmpeg` arguments.
//! - [`Transcoder`]: runs conversions behind a small LAN HTTP server, one URL per start
//!   time, so a seek is a reload at a new URL.
//!
//! Casting decides when to use it (`phoenix-cast`); without FFmpeg the app plays
//! originals only.

mod fmp4;
mod mkv;
mod mp4;
pub mod plan;
pub mod probe;
mod runner;
mod server;
pub mod speech;
pub mod tools;
#[cfg(test)]
mod trimmed_build;
pub mod vtt;

pub use plan::{DeviceProfile, Level, Output, Plan, Target};
pub use probe::MediaInfo;
pub use speech::{
    SPEECH_RATE, SpeechRequest, decode_speech, decode_speech_window, speech_channels,
};
pub use tools::{FfmpegTools, VideoEncoder};

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Conversions kept registered; older ones are stopped and forgotten.
const MAX_JOBS: usize = 4;

/// Errors from probing or converting.
#[derive(Debug, thiserror::Error)]
pub enum TranscodeError {
    /// ffprobe failed or its output made no sense.
    #[error("could not read the video: {0}")]
    Probe(String),
    /// The conversion server could not start.
    #[error("conversion server: {0}")]
    Server(String),
    /// Running a program failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// Decoding audio for subtitle sync failed.
    #[error("could not decode the audio: {0}")]
    Decode(String),
}

/// A registered conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct JobId(u64);

/// Probes files and serves conversions.
pub struct Transcoder {
    tools: FfmpegTools,
    /// Where HLS conversions are written (a subfolder per app run).
    work_dir: PathBuf,
    server: tokio::sync::OnceCell<server::Server>,
    next_job: AtomicU64,
}

impl std::fmt::Debug for Transcoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transcoder")
            .field("tools", &self.tools)
            .finish_non_exhaustive()
    }
}

fn random_hex(bytes: usize) -> String {
    use rand::RngCore;
    use std::fmt::Write;
    let mut buf = vec![0u8; bytes];
    rand::rng().fill_bytes(&mut buf);
    buf.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// `program` as an absolute path when it is a relative path (`bin/ffmpeg`); a bare
/// name (`ffmpeg`, found on `PATH`) stays as it is.
fn absolute_program(program: &std::path::Path) -> PathBuf {
    if program.components().count() > 1 {
        std::path::absolute(program).unwrap_or_else(|_| program.to_path_buf())
    } else {
        program.to_path_buf()
    }
}

impl Transcoder {
    /// A transcoder using `tools`; nothing runs until the first probe or conversion.
    /// Chromecast conversions are written under the system temp folder.
    pub fn new(tools: FfmpegTools) -> Self {
        Self {
            tools,
            work_dir: std::env::temp_dir().join("phoenix-cast"),
            server: tokio::sync::OnceCell::new(),
            next_job: AtomicU64::new(1),
        }
    }

    /// Writes Chromecast conversions under `dir` instead (a phone's app cache folder:
    /// the system temp folder isn't writable there). Call before the first conversion.
    #[must_use]
    pub fn with_work_dir(mut self, dir: PathBuf) -> Self {
        self.work_dir = dir;
        self
    }

    /// The FFmpeg programs in use.
    pub fn tools(&self) -> &FfmpegTools {
        &self.tools
    }

    /// Picks the encoder and starts the server now, so the first cast doesn't wait.
    pub async fn warm_up(&self) -> Result<(), TranscodeError> {
        self.server().await.map(|_| ())
    }

    /// The encoder conversions use (picked on first use).
    pub async fn encoder(&self) -> Result<VideoEncoder, TranscodeError> {
        Ok(self.server().await?.shared.encoder)
    }

    /// Conversions can be HEVC Main 10 up to 4K with HDR kept (this machine's graphics
    /// card writes it); set [`DeviceProfile::hevc_output`] from it.
    pub async fn hevc_output(&self) -> bool {
        self.server().await.is_ok_and(|s| s.shared.hevc)
    }

    async fn server(&self) -> Result<&server::Server, TranscodeError> {
        self.server
            .get_or_try_init(|| async {
                let encoder = tools::detect_encoder(&self.tools.ffmpeg).await;
                let hevc = tools::detect_hevc(&self.tools.ffmpeg, encoder).await;
                let secret = random_hex(16);
                let work_dir = self.work_dir.join(&secret[..8]);
                server::sweep_stale(&self.work_dir, &work_dir);
                server::start(server::Shared {
                    secret: Arc::from(secret),
                    jobs: Arc::new(Mutex::new(HashMap::new())),
                    // Absolute: HLS conversions run in their own folder.
                    ffmpeg: Arc::new(absolute_program(&self.tools.ffmpeg)),
                    encoder,
                    hevc,
                    next_run: Arc::new(AtomicU64::new(1)),
                    work_dir: Arc::new(work_dir),
                })
                .await
                .map_err(|e| TranscodeError::Server(e.to_string()))
            })
            .await
    }

    /// Reads what is inside the file at `url`.
    /// Matroska and MP4 files also get their key frame times, from the file's own index.
    pub async fn probe(&self, url: &str) -> Result<MediaInfo, TranscodeError> {
        let mut info = probe::probe(&self.tools, url).await?;
        if info.format_name.starts_with("matroska") {
            info.keyframes = mkv::keyframes(url).await;
        } else if info.is_mp4() {
            info.keyframes = mp4::keyframes(url).await;
        }
        Ok(info)
    }

    /// Registers a conversion of `source_url` (read by this machine) following `plan`,
    /// with an optional WebVTT subtitle to serve in step with it.
    pub async fn register(
        &self,
        source_url: String,
        plan: Plan,
        subtitle_vtt: Option<String>,
    ) -> Result<JobId, TranscodeError> {
        let server = self.server().await?;
        let id = self.next_job.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut jobs) = server.shared.jobs.lock() {
            while jobs.len() >= MAX_JOBS {
                let Some(oldest) = jobs.keys().min().copied() else {
                    break;
                };
                if let Some(mut old) = jobs.remove(&oldest) {
                    old.stop_all();
                }
            }
            jobs.insert(id, server::JobEntry::new(source_url, plan, subtitle_vtt));
        }
        Ok(JobId(id))
    }

    /// URL a device at the other end of `host` (this machine's address on the device's
    /// network) plays the conversion from, starting at `start_secs`.
    pub async fn stream_url(
        &self,
        job: JobId,
        start_secs: u64,
        host: IpAddr,
    ) -> Result<String, TranscodeError> {
        let server = self.server().await?;
        let ext = server
            .shared
            .jobs
            .lock()
            .ok()
            .and_then(|j| j.get(&job.0).map(|e| e.plan.target.extension()))
            .ok_or_else(|| TranscodeError::Server("conversion no longer registered".into()))?;
        Ok(format!(
            "http://{}/t/{}/{}/{start_secs}/video.{ext}",
            SocketAddr::new(host, server.port),
            server.shared.secret,
            job.0
        ))
    }

    /// URL of the job's subtitle shifted to `start_secs`, if it has one.
    pub async fn subtitle_url(&self, job: JobId, start_secs: u64, host: IpAddr) -> Option<String> {
        let server = self.server().await.ok()?;
        let has = server
            .shared
            .jobs
            .lock()
            .ok()?
            .get(&job.0)
            .is_some_and(|e| e.subtitle.is_some());
        has.then(|| {
            format!(
                "http://{}/t/{}/{}/{start_secs}/sub.vtt",
                SocketAddr::new(host, server.port),
                server.shared.secret,
                job.0
            )
        })
    }

    /// Swaps the job's subtitle (`None` turns it off). The next load picks it up.
    pub fn set_subtitle(&self, job: JobId, subtitle_vtt: Option<String>) {
        if let Some(server) = self.server.get()
            && let Ok(mut jobs) = server.shared.jobs.lock()
            && let Some(entry) = jobs.get_mut(&job.0)
        {
            entry.subtitle = subtitle_vtt;
        }
    }

    /// How many DLNA time seeks (`TimeSeekRange.dlna.org`) the device made in the job's
    /// stream, and where the newest one went (seconds into the stream). `None` for an
    /// unknown job.
    pub fn time_seeks(&self, job: JobId) -> Option<(u64, f64)> {
        let server = self.server.get()?;
        let jobs = server.shared.jobs.lock().ok()?;
        jobs.get(&job.0).map(|entry| entry.time_seeks)
    }

    /// Stops the job's running conversions but keeps it (before loading a new start).
    pub fn stop_runs(&self, job: JobId) {
        if let Some(server) = self.server.get()
            && let Ok(mut jobs) = server.shared.jobs.lock()
            && let Some(entry) = jobs.get_mut(&job.0)
        {
            entry.stop_all();
        }
    }

    /// Stops the job's conversions and forgets it.
    pub fn release(&self, job: JobId) {
        if let Some(server) = self.server.get()
            && let Ok(mut jobs) = server.shared.jobs.lock()
            && let Some(mut entry) = jobs.remove(&job.0)
        {
            entry.stop_all();
        }
    }
}
