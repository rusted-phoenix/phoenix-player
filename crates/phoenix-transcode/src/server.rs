//! LAN HTTP server that runs `ffmpeg` and serves its output to the device.
//!
//! - `GET`/`HEAD /t/{secret}/{job}/{start}/video.ts` (DLNA): the converted stream from
//!   `start` seconds, ffmpeg's output as it comes (no length, not byte-seekable; a seek
//!   is a new URL).
//! - `GET /t/{secret}/{job}/{start}/video.m3u8` (Chromecast): a growing HLS playlist of
//!   the conversion from `start`, written by one ffmpeg into its own folder; the
//!   segments (`segNNNNN.ts`, or `init.mp4` + `segNNNNN.m4s`) sit next to it. Segments
//!   far behind what the device last fetched are deleted.
//!
//!   When the video is re-encoded ([`Plan::whole_film`]) the playlist is instead the
//!   whole film (VOD), answered at once, and `start` only says where to begin
//!   converting. A segment is served from disk, or waited for when a running ffmpeg
//!   gets there soon, or else ffmpeg is restarted at that segment: the device seeks by
//!   itself and shows the film's own time.
//! - `GET /t/{secret}/{job}/{start}/sub.vtt` (or `sub.srt`): the job's subtitle, shifted
//!   to match. A TV that asks with `getCaptionInfo.sec` gets the SRT URL in the video
//!   response's `CaptionInfo.sec` header (Samsung).
//!
//! Like the torrent stream server, every route sits under an unguessable per-run token.

use crate::plan::{
    HLS_PLAYLIST, HLS_SEGMENT_SECS, Output, Plan, Target, ffmpeg_args, run_init_name,
    run_playlist_name, run_segment_name, segment_name,
};
use crate::runner::{self, Spawned};
use crate::tools::VideoEncoder;
use crate::vtt::shift_vtt;
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio_util::io::ReaderStream;
use tokio_util::sync::CancellationToken;

/// ffmpeg processes one job may run at once. TVs often open a second connection to
/// look at the start of a stream; a third means the oldest is stale.
const MAX_RUNS_PER_JOB: usize = 2;

/// How long a playlist request waits for the first segment (the torrent may be slow).
const PLAYLIST_WAIT: Duration = Duration::from_secs(90);

/// Segments kept behind the newest one the device fetched (10 minutes of film), so the
/// TV can still skip back a little on its own.
const HLS_KEEP_BEHIND: u64 = 600 / HLS_SEGMENT_SECS;

/// Segments kept ahead of the one the device asked for last (a seek back leaves the
/// conversion that ran ahead on disk).
const FILM_KEEP_AHEAD: u64 = 1800 / HLS_SEGMENT_SECS;

/// A segment this many past where a running conversion is will come soon enough to
/// wait for it instead of starting another conversion there.
const FILM_WAIT_AHEAD: u64 = 3;

/// How long a segment request waits for its segment.
const SEGMENT_WAIT: Duration = Duration::from_secs(60);

/// A conversion younger than this is kept when another one starts (the device fetches
/// a couple of places at once while it loads).
const FILM_RUN_GRACE: Duration = Duration::from_secs(5);

/// Content type a playlist is served with (RFC 8216; the LOAD request names the
/// stream `application/x-mpegURL`, which receivers take as the same).
const HLS_MIME: &str = "application/vnd.apple.mpegurl";

/// [`HlsRun::outcome`] values.
const RUNNING: u8 = 0;
const FINISHED: u8 = 1;
const FAILED: u8 = 2;

/// Converted-stream DLNA features: time seeking (`TimeSeekRange.dlna.org`) but no byte
/// seeking, transcoded, streaming.
const DLNA_TRANSCODED_FEATURES: &str =
    "DLNA.ORG_OP=10;DLNA.ORG_CI=1;DLNA.ORG_FLAGS=01700000000000000000000000000000";

/// Request and response header of a DLNA time seek.
const TIME_SEEK_HEADER: &str = "timeseekrange.dlna.org";

/// Start of a DLNA time-seek request (`npt=123.4-`, `npt=0:02:03.4-500`), in seconds.
/// `None` when it isn't one this server understands.
fn parse_time_seek(value: &str) -> Option<f64> {
    let range = value.trim().strip_prefix("npt=")?;
    let (start, _end) = range.split_once('-')?;
    let mut secs = 0.0;
    for part in start.trim().split(':') {
        let n: f64 = part.parse().ok()?;
        if !n.is_finite() || n < 0.0 {
            return None;
        }
        secs = secs * 60.0 + n;
    }
    Some(secs)
}

/// The `TimeSeekRange.dlna.org` answer to a seek to `at` in a stream `length` long.
fn time_seek_answer(at: f64, length: Option<f64>) -> String {
    match length {
        Some(len) => format!("npt={at:.3}-{len:.3}/{len:.3}"),
        None => format!("npt={at:.3}-/*"),
    }
}

/// One cast's conversion.
pub(crate) struct JobEntry {
    pub(crate) source_url: String,
    pub(crate) plan: Plan,
    pub(crate) subtitle: Option<String>,
    /// Running ffmpeg processes, oldest first.
    pub(crate) running: Vec<(u64, CancellationToken)>,
    /// The HLS conversion a Chromecast plays (one start at a time).
    pub(crate) hls: Option<HlsRun>,
    /// The whole-film conversion ([`Plan::whole_film`]).
    pub(crate) film: Option<Arc<Mutex<FilmState>>>,
    /// DLNA time seeks the device made, with where the newest one went (seconds into
    /// the stream).
    pub(crate) time_seeks: (u64, f64),
}

impl JobEntry {
    /// A new job with nothing running.
    pub(crate) fn new(source_url: String, plan: Plan, subtitle: Option<String>) -> Self {
        Self {
            source_url,
            plan,
            subtitle,
            running: Vec::new(),
            hls: None,
            film: None,
            time_seeks: (0, 0.0),
        }
    }

    /// Stops every conversion of the job (an HLS run's folder is deleted).
    pub(crate) fn stop_all(&mut self) {
        for (_, token) in self.running.drain(..) {
            token.cancel();
        }
        if let Some(run) = self.hls.take() {
            run.token.cancel();
        }
        self.film = None;
    }
}

/// A whole-film conversion: its folder and the ffmpeg runs writing segments into it.
pub(crate) struct FilmState {
    dir: PathBuf,
    runs: Vec<FilmRun>,
    /// First segment of every run started so far, newest last: fragmented-MP4 runs
    /// name their files after it ([`run_segment_name`]).
    firsts: Vec<u64>,
    playlists: HashMap<u64, CachedPlaylist>,
    last_prune: Option<u64>,
    pruning: Arc<tokio::sync::Semaphore>,
}

impl Drop for FilmState {
    fn drop(&mut self) {
        for run in &self.runs {
            run.token.cancel();
        }
        remove_dir_soon(std::mem::take(&mut self.dir));
    }
}

impl FilmState {
    fn begin_prune(&mut self, at: u64) -> Option<tokio::sync::OwnedSemaphorePermit> {
        if self.last_prune.is_some_and(|n| at.abs_diff(n) < 8) {
            return None;
        }
        let permit = self.pruning.clone().try_acquire_owned().ok()?;
        self.last_prune = Some(at);
        Some(permit)
    }

    /// Moves each run's frontier past the segments it has written.
    fn advance_frontiers(&mut self, plan: &Plan) {
        let fmp4 = plan.hls_fmp4();
        let count = plan.segment_count();
        for run in &mut self.runs {
            if plan.copies_key_frames() {
                let Some(files) = read_run(&mut self.playlists, &self.dir, plan, run.first) else {
                    continue;
                };
                while run.frontier < count && files.complete(plan, run.frontier) {
                    run.frontier += 1;
                }
                continue;
            }
            while self
                .dir
                .join(film_segment(fmp4, run.first, run.frontier))
                .exists()
            {
                run.frontier += 1;
            }
        }
    }
}

/// Added to fragmented-MP4 whole-film times, as MPEG-TS adds its own 1.4 s: keeps the
/// decode times of video that reorders frames above 0 at the film's start. Players go
/// by the playlist's times; the same offset on every segment changes nothing.
const FMP4_OFFSET: f64 = 1.4;

/// Slack when matching a copied run's key frame files to segment starts (ffmpeg lists
/// lengths to the microsecond; key frames are at least a frame apart).
const CUT_SLACK: f64 = 0.02;

/// What a copied-video run has written, from its own playlist: each key frame file
/// with its start in film seconds, how far that reaches, and whether the run is done.
#[derive(Debug, Default, PartialEq)]
struct RunFiles {
    files: Vec<(String, f64)>,
    covered: f64,
    ended: bool,
}

impl RunFiles {
    /// Reads ffmpeg's playlist of the run that started at film second `start`; only
    /// whole entries (the name line ended) count, the playlist may be mid-write.
    fn parse(text: &str, start: f64) -> Self {
        let mut out = Self {
            covered: start,
            ..Self::default()
        };
        let mut length = None;
        for line in text.split_inclusive('\n') {
            let complete = line.ends_with('\n');
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("#EXTINF:") {
                length = rest
                    .split(',')
                    .next()
                    .and_then(|l| l.parse::<f64>().ok())
                    .filter(|n| n.is_finite() && *n > 0.0);
            } else if line == "#EXT-X-ENDLIST" {
                out.ended = true;
            } else if !line.is_empty() && !line.starts_with('#') {
                if let (true, Some(len)) = (complete, length.take()) {
                    out.files.push((line.to_owned(), out.covered));
                    out.covered += len;
                }
            }
        }
        out
    }

    /// The run has written all of segment `n`.
    fn complete(&self, plan: &Plan, n: u64) -> bool {
        if n + 1 >= plan.segment_count() {
            self.ended
        } else {
            self.covered >= plan.segment_end(n) - CUT_SLACK
        }
    }

    /// The files making up segment `n`, once the run has written all of it.
    fn segment(&self, plan: &Plan, n: u64) -> Option<Vec<&str>> {
        if !self.complete(plan, n) {
            return None;
        }
        let (from, to) = (plan.segment_start(n), plan.segment_end(n));
        let last = n + 1 >= plan.segment_count();
        let start = self.files.partition_point(|(_, t)| *t < from - CUT_SLACK);
        let names: Vec<&str> = self.files[start..]
            .iter()
            .take_while(|(_, t)| last || *t < to - CUT_SLACK)
            .map(|(name, _)| name.as_str())
            .collect();
        (!names.is_empty()).then_some(names)
    }
}

struct CachedPlaylist {
    len: u64,
    modified: std::time::SystemTime,
    files: Arc<RunFiles>,
}

/// Reuse the parsed playlist between frontier checks and waiting clients.
/// A restarted run invalidates its entry even when the filesystem clock is coarse.
fn read_run(
    cache: &mut HashMap<u64, CachedPlaylist>,
    dir: &std::path::Path,
    plan: &Plan,
    first: u64,
) -> Option<Arc<RunFiles>> {
    let path = dir.join(run_playlist_name(first));
    let meta = path.metadata().ok()?;
    let modified = meta.modified().ok();
    if let Some(hit) = cache.get(&first)
        && hit.len == meta.len()
        && Some(hit.modified) == modified
    {
        return Some(hit.files.clone());
    }
    let text = std::fs::read_to_string(path).ok()?;
    let files = Arc::new(RunFiles::parse(&text, plan.run_key_frame(first)));
    if let Some(modified) = modified
        && text.len() as u64 == meta.len()
    {
        cache.insert(
            first,
            CachedPlaylist {
                len: meta.len(),
                modified,
                files: files.clone(),
            },
        );
    }
    Some(files)
}

/// File name of whole-film segment `n` as the run from segment `first` writes it.
fn film_segment(fmp4: bool, first: u64, n: u64) -> String {
    if fmp4 {
        run_segment_name(first, n)
    } else {
        segment_name(n, false)
    }
}

/// One ffmpeg writing whole-film segments from `first` on.
struct FilmRun {
    first: u64,
    /// The next segment of this run not seen on disk yet.
    frontier: u64,
    started: Instant,
    token: CancellationToken,
    outcome: Arc<AtomicU8>,
}

/// Deletes `dir` once the ffmpeg processes that were just told to stop have let go of
/// its files (Windows refuses to delete open files).
fn remove_dir_soon(dir: PathBuf) {
    std::thread::spawn(move || {
        for _ in 0..20 {
            if std::fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        tracing::debug!(dir = %dir.display(), "could not delete the conversion folder");
    });
}

/// One ffmpeg writing HLS for a Chromecast.
pub(crate) struct HlsRun {
    start: u64,
    dir: PathBuf,
    /// Cancelled to stop ffmpeg and delete `dir`.
    token: CancellationToken,
    /// [`RUNNING`], [`FINISHED`] or [`FAILED`].
    outcome: Arc<AtomicU8>,
    /// Newest segment the device fetched.
    newest: u64,
}

/// State shared by the request handlers.
#[derive(Clone)]
pub(crate) struct Shared {
    pub(crate) secret: Arc<str>,
    pub(crate) jobs: Arc<Mutex<HashMap<u64, JobEntry>>>,
    pub(crate) ffmpeg: Arc<PathBuf>,
    pub(crate) encoder: VideoEncoder,
    /// `encoder` also writes HEVC Main 10 (4K/HDR conversions).
    pub(crate) hevc: bool,
    pub(crate) next_run: Arc<AtomicU64>,
    /// Folder holding this server's HLS conversions (one subfolder each).
    pub(crate) work_dir: Arc<PathBuf>,
}

/// The running server.
pub(crate) struct Server {
    pub(crate) port: u16,
    pub(crate) shared: Shared,
}

/// Binds on all interfaces (the TV must reach it) at a free port and serves forever.
pub(crate) async fn start(shared: Shared) -> std::io::Result<Server> {
    let listener = TcpListener::bind(("0.0.0.0", 0)).await?;
    let port = listener.local_addr()?.port();
    let app = Router::new()
        .route(
            "/t/{secret}/{job}/{start}/{file}",
            get(serve_job).options(preflight),
        )
        .with_state(shared.clone());
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app).await {
            tracing::warn!(error = %e, "cast conversion server stopped");
        }
    });
    Ok(Server { port, shared })
}

fn secret_matches(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

fn base_headers(content_type: &'static str) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    h
}

/// `CaptionInfo.sec` for a TV that asked (`getCaptionInfo.sec`): the job's SRT URL on
/// the host the TV used.
fn caption_info(request: &HeaderMap, secret: &str, job: u64, start: u64) -> Option<HeaderValue> {
    request.get("getcaptioninfo.sec")?;
    let host = request.get(header::HOST)?.to_str().ok()?;
    HeaderValue::from_str(&format!("http://{host}/t/{secret}/{job}/{start}/sub.srt")).ok()
}

async fn preflight() -> Response {
    let mut h = HeaderMap::new();
    h.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    h.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, HEAD, OPTIONS"),
    );
    h.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Range, Content-Type, Accept"),
    );
    (StatusCode::NO_CONTENT, h).into_response()
}

async fn serve_job(
    method: Method,
    request: HeaderMap,
    State(shared): State<Shared>,
    Path((secret, job, start, file)): Path<(String, u64, u64, String)>,
) -> Response {
    if !secret_matches(&secret, &shared.secret) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let found = shared.jobs.lock().ok().and_then(|jobs| {
        jobs.get(&job)
            .map(|j| (j.source_url.clone(), j.plan.clone(), j.subtitle.clone()))
    });
    let Some((source_url, plan, subtitle)) = found else {
        return StatusCode::NOT_FOUND.into_response();
    };

    if file == "sub.vtt" || file == "sub.srt" {
        let Some(vtt) = subtitle else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let srt = file == "sub.srt";
        let body = if method == Method::HEAD {
            String::new()
        } else if srt {
            phoenix_core::subtitle::vtt_to_srt(&shift_vtt(&vtt, start))
        } else {
            shift_vtt(&vtt, start)
        };
        let content_type = if srt {
            "application/x-subrip; charset=utf-8"
        } else {
            "text/vtt; charset=utf-8"
        };
        return (StatusCode::OK, base_headers(content_type), body).into_response();
    }
    if plan.target == Target::Chromecast {
        let playlist = file == format!("video.{}", Target::Chromecast.extension());
        return match (plan.whole_film(), playlist) {
            (true, true) => serve_film_playlist(&method, &shared, job, start, &plan, &source_url),
            (true, false) => {
                serve_film_segment(&method, &shared, job, &file, &plan, &source_url).await
            }
            (false, true) => serve_playlist(&method, &shared, job, start, &plan, &source_url).await,
            (false, false) => serve_segment(&method, &shared, job, start, &file).await,
        };
    }
    if file != format!("video.{}", plan.target.extension()) {
        return StatusCode::NOT_FOUND.into_response();
    }

    let mut headers = base_headers(plan.target.content_type());
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("none"));
    let mut seek_ms = 0;
    if plan.target == Target::Dlna {
        if let Some(value) = request.get(TIME_SEEK_HEADER) {
            let length = plan.duration_secs.map(|d| (d - start as f64).max(0.0));
            let Some(at) = value.to_str().ok().and_then(parse_time_seek) else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            if length.is_some_and(|len| at >= len) {
                return StatusCode::RANGE_NOT_SATISFIABLE.into_response();
            }
            if let Ok(answer) = HeaderValue::from_str(&time_seek_answer(at, length)) {
                headers.insert(HeaderName::from_static(TIME_SEEK_HEADER), answer);
            }
            seek_ms = (at * 1000.0).round() as u64;
            if method != Method::HEAD
                && let Ok(mut jobs) = shared.jobs.lock()
                && let Some(entry) = jobs.get_mut(&job)
            {
                entry.time_seeks = (entry.time_seeks.0 + 1, at);
            }
        }
        headers.insert(
            HeaderName::from_static("transfermode.dlna.org"),
            HeaderValue::from_static("Streaming"),
        );
        headers.insert(
            HeaderName::from_static("contentfeatures.dlna.org"),
            HeaderValue::from_static(DLNA_TRANSCODED_FEATURES),
        );
        if subtitle.is_some()
            && let Some(caption) = caption_info(&request, &secret, job, start)
        {
            headers.insert(HeaderName::from_static("captioninfo.sec"), caption);
        }
    }
    // A probe only wants the headers; don't start a conversion for it.
    if method == Method::HEAD {
        return (StatusCode::OK, headers).into_response();
    }

    let output = Output::Pipe { seek_ms };
    let args = ffmpeg_args(&plan, &source_url, start, shared.encoder, &output);
    tracing::debug!(job, start, seek_ms, ?args, "starting cast conversion");
    let Spawned {
        mut process,
        stdout: Some(stdout),
    } = (match runner::spawn(&shared.ffmpeg, &args, None, true) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(error = %e, "could not start ffmpeg");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    })
    else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };

    let run = shared.next_run.fetch_add(1, Ordering::Relaxed);
    let token = CancellationToken::new();
    if let Ok(mut jobs) = shared.jobs.lock()
        && let Some(entry) = jobs.get_mut(&job)
    {
        entry.running.push((run, token.clone()));
        while entry.running.len() > MAX_RUNS_PER_JOB {
            entry.running.remove(0).1.cancel();
        }
    }

    let jobs = shared.jobs.clone();
    tokio::spawn(async move {
        tokio::select! {
            () = token.cancelled() => {
                process.kill().await;
            }
            (ok, msg) = process.wait() => {
                let failed = !ok;
                // A device that hangs up makes ffmpeg fail on a broken pipe: not news.
                if failed && !msg.contains("Broken pipe") && !msg.contains("Invalid argument") {
                    tracing::warn!(job, start, error = %msg.trim(), "cast conversion failed");
                }
            }
        }
        if let Ok(mut jobs) = jobs.lock()
            && let Some(entry) = jobs.get_mut(&job)
        {
            entry.running.retain(|(id, _)| *id != run);
        }
    });

    let body = Body::from_stream(ReaderStream::with_capacity(stdout, 64 * 1024));
    (StatusCode::OK, headers, body).into_response()
}

/// The HLS playlist of the conversion from `start`, once it lists a segment. Starts
/// the conversion (and stops one from another start) when needed.
async fn serve_playlist(
    method: &Method,
    shared: &Shared,
    job: u64,
    start: u64,
    plan: &Plan,
    source_url: &str,
) -> Response {
    let headers = base_headers(HLS_MIME);
    if method == Method::HEAD {
        return (StatusCode::OK, headers).into_response();
    }
    let Some((dir, outcome)) = ensure_hls(shared, job, start, plan, source_url) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let deadline = Instant::now() + PLAYLIST_WAIT;
    loop {
        // Read the outcome first: a run that just finished has written its last playlist.
        let state = outcome.load(Ordering::Acquire);
        if let Ok(text) = tokio::fs::read_to_string(dir.join(HLS_PLAYLIST)).await
            && text.contains("#EXTINF")
        {
            return (StatusCode::OK, headers, playlist_from_start(&text)).into_response();
        }
        if state != RUNNING {
            return StatusCode::BAD_GATEWAY.into_response();
        }
        if Instant::now() >= deadline {
            return StatusCode::GATEWAY_TIMEOUT.into_response();
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// `playlist` told to play from its start: an EVENT playlist may otherwise be joined at
/// its newest segment, like a live stream.
fn playlist_from_start(playlist: &str) -> String {
    if playlist.contains("#EXT-X-START") {
        return playlist.to_owned();
    }
    match playlist.split_once('\n') {
        Some((first, rest)) => format!("{first}\n#EXT-X-START:TIME-OFFSET=0\n{rest}"),
        None => playlist.to_owned(),
    }
}

/// The folder and outcome of the job's HLS run from `start`, starting it when the job
/// has none (an older start's run is stopped first). `None` when the job is gone or
/// ffmpeg won't start.
fn ensure_hls(
    shared: &Shared,
    job: u64,
    start: u64,
    plan: &Plan,
    source_url: &str,
) -> Option<(PathBuf, Arc<AtomicU8>)> {
    let mut jobs = shared.jobs.lock().ok()?;
    let entry = jobs.get_mut(&job)?;
    if let Some(run) = &entry.hls
        && run.start == start
    {
        return Some((run.dir.clone(), run.outcome.clone()));
    }
    if let Some(old) = entry.hls.take() {
        old.token.cancel();
    }
    let run = shared.next_run.fetch_add(1, Ordering::Relaxed);
    let dir = shared.work_dir.join(format!("{job}-{start}-{run}"));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        tracing::warn!(error = %e, dir = %dir.display(), "could not create the conversion folder");
        return None;
    }
    let args = ffmpeg_args(plan, source_url, start, shared.encoder, &Output::Hls);
    tracing::debug!(job, start, ?args, "starting cast conversion (HLS)");
    let mut process = match runner::spawn(&shared.ffmpeg, &args, Some(&dir), false) {
        Ok(s) => s.process,
        Err(e) => {
            tracing::warn!(error = %e, "could not start ffmpeg");
            let _ = std::fs::remove_dir_all(&dir);
            return None;
        }
    };
    let token = CancellationToken::new();
    let outcome = Arc::new(AtomicU8::new(RUNNING));
    entry.hls = Some(HlsRun {
        start,
        dir: dir.clone(),
        token: token.clone(),
        outcome: outcome.clone(),
        newest: 0,
    });

    let (run_dir, run_outcome) = (dir.clone(), outcome.clone());
    tokio::spawn(async move {
        tokio::select! {
            () = token.cancelled() => {
                process.kill().await;
            }
            (ok, msg) = process.wait() => {
                run_outcome.store(if ok { FINISHED } else { FAILED }, Ordering::Release);
                if !ok {
                    tracing::warn!(job, start, error = %msg.trim(), "cast conversion failed");
                }
                // The finished film stays until the cast moves on.
                token.cancelled().await;
            }
        }
        if let Err(e) = tokio::fs::remove_dir_all(&run_dir).await {
            tracing::debug!(error = %e, "could not delete the conversion folder");
        }
    });
    Some((dir, outcome))
}

/// The whole-film playlist; starts converting at `start` seconds (where the device
/// will begin) unless a conversion is running already.
fn serve_film_playlist(
    method: &Method,
    shared: &Shared,
    job: u64,
    start: u64,
    plan: &Plan,
    source_url: &str,
) -> Response {
    let headers = base_headers(HLS_MIME);
    let Some(playlist) = plan.whole_film_playlist() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if method == Method::HEAD {
        return (StatusCode::OK, headers).into_response();
    }
    let first = plan.segment_at(start as f64);
    let Some(state) = film_state(shared, job) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(mut film) = state.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    if !film
        .runs
        .iter()
        .any(|r| r.outcome.load(Ordering::Acquire) == RUNNING)
        && !start_film_run(shared, job, &mut film, first, plan, source_url)
    {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    (StatusCode::OK, headers, playlist).into_response()
}

/// Only hold the global lock to look up a job. Disk access and ffmpeg startup
/// are serialized within each film, independently of every other job.
fn film_state(shared: &Shared, job: u64) -> Option<Arc<Mutex<FilmState>>> {
    let mut jobs = shared.jobs.lock().ok()?;
    let entry = jobs.get_mut(&job)?;
    Some(
        entry
            .film
            .get_or_insert_with(|| {
                Arc::new(Mutex::new(FilmState {
                    dir: shared.work_dir.join(format!("{job}-film")),
                    runs: Vec::new(),
                    firsts: Vec::new(),
                    playlists: HashMap::new(),
                    last_prune: None,
                    pruning: Arc::new(tokio::sync::Semaphore::new(1)),
                }))
            })
            .clone(),
    )
}

/// Starts ffmpeg writing segments from `first` on. Stops the other runs, except one
/// that only just started (the device may be fetching two places while it loads).
fn start_film_run(
    shared: &Shared,
    job: u64,
    film: &mut FilmState,
    first: u64,
    plan: &Plan,
    source_url: &str,
) -> bool {
    if let Err(e) = std::fs::create_dir_all(&film.dir) {
        tracing::warn!(error = %e, "could not create the conversion folder");
        return false;
    }
    film.runs.retain(|r| {
        let keep =
            r.started.elapsed() < FILM_RUN_GRACE && r.outcome.load(Ordering::Acquire) == RUNNING;
        if !keep {
            r.token.cancel();
        }
        keep
    });
    while film.runs.len() > 1 {
        film.runs.remove(0).token.cancel();
    }
    let start = first * HLS_SEGMENT_SECS;
    let args = ffmpeg_args(
        plan,
        source_url,
        start,
        shared.encoder,
        &Output::HlsSegments { first },
    );
    tracing::debug!(job, first, "starting cast conversion (whole film)");
    let mut process = match runner::spawn(&shared.ffmpeg, &args, Some(&film.dir), false) {
        Ok(s) => s.process,
        Err(e) => {
            tracing::warn!(error = %e, "could not start ffmpeg");
            return false;
        }
    };
    film.playlists.remove(&first);
    film.firsts.retain(|&f| f != first);
    film.firsts.push(first);
    let token = CancellationToken::new();
    let outcome = Arc::new(AtomicU8::new(RUNNING));
    film.runs.push(FilmRun {
        first,
        frontier: first,
        started: Instant::now(),
        token: token.clone(),
        outcome: outcome.clone(),
    });
    tokio::spawn(async move {
        tokio::select! {
            () = token.cancelled() => {
                process.kill().await;
                outcome.store(FINISHED, Ordering::Release);
            }
            (ok, msg) = process.wait() => {
                outcome.store(if ok { FINISHED } else { FAILED }, Ordering::Release);
                if !ok {
                    tracing::warn!(job, first, error = %msg.trim(), "cast conversion failed");
                }
            }
        }
    });
    true
}

/// What a whole-film segment request does next.
enum FilmStep {
    /// Serve these files, joined, written by the run from segment `first`.
    Serve {
        paths: Vec<PathBuf>,
        first: u64,
    },
    Wait,
    Fail(StatusCode),
}

/// Serves whole-film segment `file` (or, for fragmented MP4, the init segment),
/// converting it first when nobody has.
async fn serve_film_segment(
    method: &Method,
    shared: &Shared,
    job: u64,
    file: &str,
    plan: &Plan,
    source_url: &str,
) -> Response {
    let fmp4 = plan.hls_fmp4();
    // `None`: the init segment.
    let wanted = match hls_file(file) {
        Some(None) if fmp4 => None,
        Some(Some(n)) if n < plan.segment_count() && file == segment_name(n, fmp4) => Some(n),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let headers = base_headers(if fmp4 { "video/mp4" } else { "video/mp2t" });
    if method == Method::HEAD {
        return (StatusCode::OK, headers).into_response();
    }
    let deadline = Instant::now() + SEGMENT_WAIT;
    loop {
        let Some(state) = film_state(shared, job) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let step = {
            let (shared, plan, url) = (shared.clone(), plan.clone(), source_url.to_owned());
            tokio::task::spawn_blocking(move || {
                let mut film = state.lock().ok()?;
                film.advance_frontiers(&plan);
                Some(match wanted {
                    None => init_step(&shared, job, &mut film, &plan, &url),
                    Some(n) => segment_step(&shared, job, &mut film, n, &plan, &url),
                })
            })
            .await
            .unwrap_or(Some(FilmStep::Fail(StatusCode::INTERNAL_SERVER_ERROR)))
        };
        match step {
            None => return StatusCode::NOT_FOUND.into_response(),
            Some(FilmStep::Fail(code)) => return code.into_response(),
            Some(FilmStep::Serve { paths, first }) => {
                let mut bytes = Vec::new();
                for path in &paths {
                    match tokio::fs::read(path).await {
                        Ok(b) => bytes.extend_from_slice(&b),
                        Err(_) => return StatusCode::NOT_FOUND.into_response(),
                    }
                }
                let Some(dir) = paths.first().and_then(|p| p.parent()).map(PathBuf::from) else {
                    return StatusCode::NOT_FOUND.into_response();
                };
                match wanted {
                    // Still being written: wait for the rest.
                    None if crate::fmp4::tracks(&bytes).is_none() => {}
                    None => return (StatusCode::OK, headers, bytes).into_response(),
                    Some(n) => {
                        // Video: this segment's key frame where the playlist has it; audio:
                        // from where the run seeked to.
                        let video_at = plan.segment_start(n) + FMP4_OFFSET;
                        let other_at = plan.run_start(first) + FMP4_OFFSET;
                        if fmp4 && !to_film_time(&dir, first, video_at, other_at, &mut bytes).await
                        {
                            tracing::warn!(job, n, "could not move a segment to film time");
                            return StatusCode::BAD_GATEWAY.into_response();
                        }
                        if let Some(state) = film_state(shared, job)
                            && let Ok(mut film) = state.try_lock()
                            && let Some(permit) = film.begin_prune(n)
                        {
                            let plan = plan.clone();
                            let runs: Vec<_> =
                                film.playlists.values().map(|p| p.files.clone()).collect();
                            tokio::spawn(async move {
                                let _permit = permit;
                                prune_film(dir, plan, n, runs).await;
                            });
                        }
                        return (StatusCode::OK, headers, bytes).into_response();
                    }
                }
            }
            Some(FilmStep::Wait) => {}
        }
        if Instant::now() >= deadline {
            return StatusCode::GATEWAY_TIMEOUT.into_response();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The init segment: any run's will do (they are all the same). Starts a run when
/// none is writing one.
fn init_step(
    shared: &Shared,
    job: u64,
    film: &mut FilmState,
    plan: &Plan,
    source_url: &str,
) -> FilmStep {
    for &first in film.firsts.iter().rev() {
        let path = film.dir.join(run_init_name(first));
        if path.exists() {
            return FilmStep::Serve {
                paths: vec![path],
                first,
            };
        }
    }
    if !film
        .runs
        .iter()
        .any(|r| r.outcome.load(Ordering::Acquire) == RUNNING)
    {
        if film
            .runs
            .last()
            .is_some_and(|r| r.outcome.load(Ordering::Acquire) == FAILED)
        {
            return FilmStep::Fail(StatusCode::BAD_GATEWAY);
        }
        if !start_film_run(shared, job, film, 0, plan, source_url) {
            return FilmStep::Fail(StatusCode::BAD_GATEWAY);
        }
    }
    FilmStep::Wait
}

/// Segment `n`: serves it if written, else waits for the run about to write it or
/// starts one there.
fn segment_step(
    shared: &Shared,
    job: u64,
    film: &mut FilmState,
    n: u64,
    plan: &Plan,
    source_url: &str,
) -> FilmStep {
    let fmp4 = plan.hls_fmp4();
    for &first in film.firsts.iter().rev().filter(|&&f| f <= n) {
        let paths = if plan.copies_key_frames() {
            read_run(&mut film.playlists, &film.dir, plan, first)
                .and_then(|run| {
                    run.segment(plan, n)
                        .map(|names| names.iter().map(|f| film.dir.join(f)).collect())
                })
                .unwrap_or_default()
        } else {
            vec![film.dir.join(film_segment(fmp4, first, n))]
        };
        if !paths.is_empty() && paths.iter().all(|p| p.exists()) {
            return FilmStep::Serve { paths, first };
        }
    }
    // A run that started right here and ended without it: there is no such segment
    // (past the real end), or ffmpeg failed.
    if let Some(run) = film.runs.iter().rev().find(|r| r.first == n) {
        match run.outcome.load(Ordering::Acquire) {
            FINISHED if !run.token.is_cancelled() => return FilmStep::Fail(StatusCode::NOT_FOUND),
            FAILED => return FilmStep::Fail(StatusCode::BAD_GATEWAY),
            _ => {}
        }
    }
    // Coming soon: a run is about to write it. (Behind a run's frontier but not on
    // disk means deleted since: convert it again.)
    let coming = film.runs.iter().any(|r| {
        r.outcome.load(Ordering::Acquire) == RUNNING
            && r.frontier <= n
            && n <= r.frontier + FILM_WAIT_AHEAD
    });
    if !coming && !start_film_run(shared, job, film, n, plan, source_url) {
        return FilmStep::Fail(StatusCode::BAD_GATEWAY);
    }
    FilmStep::Wait
}

/// Shifts fragmented-MP4 segment `bytes` (in `dir`, from the run that started at
/// segment `first`) from that run's clock to the film's (see [`crate::fmp4::shift`]).
async fn to_film_time(
    dir: &std::path::Path,
    first: u64,
    video_at: f64,
    other_at: f64,
    bytes: &mut [u8],
) -> bool {
    let Ok(init) = tokio::fs::read(dir.join(run_init_name(first))).await else {
        return false;
    };
    crate::fmp4::tracks(&init)
        .and_then(|tracks| crate::fmp4::shift(bytes, &tracks, video_at, other_at))
        .is_some()
}

/// Deletes whole-film segments far from segment `at`, the one the device asked for
/// last: more than [`HLS_KEEP_BEHIND`] behind or [`FILM_KEEP_AHEAD`] ahead (copied
/// video: the key frame files that far from it in time).
async fn prune_film(dir: PathBuf, plan: Plan, at: u64, runs: Vec<Arc<RunFiles>>) {
    let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
        return;
    };
    let behind = (HLS_KEEP_BEHIND * HLS_SEGMENT_SECS) as f64;
    let ahead = (FILM_KEEP_AHEAD * HLS_SEGMENT_SECS) as f64;
    let now = plan.segment_start(at);
    let expired: std::collections::HashSet<&str> = runs
        .iter()
        .flat_map(|run| &run.files)
        .filter(|(_, t)| *t < now - behind || *t > now + ahead)
        .map(|(file, _)| file.as_str())
        .collect();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if expired.contains(name)
            || film_segment_number(name)
                .is_some_and(|n| n + HLS_KEEP_BEHIND < at || n > at + FILM_KEEP_AHEAD)
        {
            let _ = tokio::fs::remove_file(entry.path()).await;
        }
    }
}

/// Number of a whole-film segment file: `segNNNNN.ts`, or `r<first>-segNNNNN.m4s`.
fn film_segment_number(name: &str) -> Option<u64> {
    let rest = match name.strip_prefix('r').and_then(|r| r.split_once('-')) {
        Some((first, rest)) if !first.is_empty() && first.bytes().all(|b| b.is_ascii_digit()) => {
            rest
        }
        _ => name,
    };
    hls_file(rest).flatten()
}

/// A file an HLS conversion writes: `Some(None)` for the init segment,
/// `Some(Some(n))` for segment `n`, `None` for any other name.
fn hls_file(name: &str) -> Option<Option<u64>> {
    if name == crate::plan::HLS_INIT {
        return Some(None);
    }
    let (stem, ext) = name.rsplit_once('.')?;
    let digits = stem.strip_prefix("seg")?;
    if !matches!(ext, "ts" | "m4s")
        || digits.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    digits.parse().ok().map(Some)
}

/// A segment of the job's HLS run from `start`; fetching one deletes those far behind.
async fn serve_segment(
    method: &Method,
    shared: &Shared,
    job: u64,
    start: u64,
    file: &str,
) -> Response {
    let Some(index) = hls_file(file) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let found = shared.jobs.lock().ok().and_then(|mut jobs| {
        let run = jobs
            .get_mut(&job)?
            .hls
            .as_mut()
            .filter(|r| r.start == start)?;
        let prune = match index {
            Some(n) if n > run.newest => {
                run.newest = n;
                n.checked_sub(HLS_KEEP_BEHIND)
            }
            _ => None,
        };
        Some((run.dir.clone(), prune))
    });
    let Some((dir, prune_below)) = found else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let content_type = if file.ends_with(".ts") {
        "video/mp2t"
    } else {
        "video/mp4"
    };
    let headers = base_headers(content_type);
    if method == Method::HEAD {
        return (StatusCode::OK, headers).into_response();
    }
    let Ok(bytes) = tokio::fs::read(dir.join(file)).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if let Some(below) = prune_below {
        tokio::spawn(prune_segments(dir, below));
    }
    (StatusCode::OK, headers, bytes).into_response()
}

/// Deletes the segments numbered below `below` in `dir`.
async fn prune_segments(dir: PathBuf, below: u64) {
    let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        if let Some(Some(n)) = name.to_str().and_then(hls_file)
            && n < below
        {
            let _ = tokio::fs::remove_file(entry.path()).await;
        }
    }
}

/// Deletes conversion folders an earlier run of the app left behind (it quit or crashed
/// mid-cast): every folder in `base` other than `keep` untouched for a day.
pub(crate) fn sweep_stale(base: &std::path::Path, keep: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(24 * 3600));
        if path != keep && stale && path.is_dir() {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_and_answers_dlna_time_seeks() {
        use super::{parse_time_seek, time_seek_answer};
        assert_eq!(parse_time_seek("npt=125.5-"), Some(125.5));
        assert_eq!(parse_time_seek(" npt=0:02:05.500-"), Some(125.5));
        assert_eq!(parse_time_seek("npt=1:00:00-1:30:00"), Some(3600.0));
        assert_eq!(parse_time_seek("npt=0-"), Some(0.0));
        assert_eq!(parse_time_seek("bytes=0-"), None);
        assert_eq!(parse_time_seek("npt=now-"), None);
        assert_eq!(parse_time_seek("npt=-5-"), None);
        assert_eq!(
            time_seek_answer(125.5, Some(5400.0)),
            "npt=125.500-5400.000/5400.000"
        );
        assert_eq!(time_seek_answer(3.0, None), "npt=3.000-/*");
    }
    use super::*;

    #[test]
    fn only_segment_names_are_served() {
        assert_eq!(hls_file("seg00012.ts"), Some(Some(12)));
        assert_eq!(hls_file("seg00012.m4s"), Some(Some(12)));
        assert_eq!(hls_file("init.mp4"), Some(None));
        for bad in [
            "index.m3u8",
            "seg.ts",
            "seg12.mp4",
            "seg-1.ts",
            "../seg00001.ts",
            "seg0001.ts.tmp",
            "video.ts",
        ] {
            assert_eq!(hls_file(bad), None, "{bad}");
        }
    }

    #[test]
    fn whole_film_runs_name_their_segments() {
        assert_eq!(film_segment_number("seg00012.ts"), Some(12));
        assert_eq!(film_segment_number("r285-seg00290.m4s"), Some(290));
        assert_eq!(film_segment(true, 285, 290), "r285-seg00290.m4s");
        assert_eq!(film_segment(false, 285, 290), "seg00290.ts");
        for keep in [
            "r285-init.mp4",
            "run-285.m3u8",
            "r-seg00001.m4s",
            "rx-seg00001.m4s",
        ] {
            assert_eq!(film_segment_number(keep), None, "{keep}");
        }
    }

    #[tokio::test]
    async fn missing_encoder_fails_promptly_and_playlists_are_cached_per_run()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::plan::{AudioAction, VideoAction};
        let plan = Plan {
            target: Target::Chromecast,
            video: VideoAction::Copy,
            hevc_copy: false,
            audio_index: None,
            audio: AudioAction::Copy,
            duration_secs: Some(30.0),
            cuts: Some(vec![0.0, 4.5, 10.427, 20.0].into()),
        };
        let shared = Shared {
            secret: "test".into(),
            jobs: Arc::new(Mutex::new(HashMap::from([(
                1,
                JobEntry::new(String::new(), plan.clone(), None),
            )]))),
            ffmpeg: Arc::new(PathBuf::from("missing-encoder.example.test/ffmpeg")),
            encoder: VideoEncoder::X264,
            hevc: false,
            next_run: Arc::new(AtomicU64::new(0)),
            work_dir: Arc::new(
                std::env::temp_dir().join(format!("phoenix-test-{}", std::process::id())),
            ),
        };
        let response = tokio::time::timeout(
            Duration::from_secs(2),
            serve_film_segment(
                &Method::GET,
                &shared,
                1,
                &segment_name(0, plan.hls_fmp4()),
                &plan,
                "test",
            ),
        )
        .await?;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(
            serve_film_playlist(&Method::GET, &shared, 1, 0, &plan, "test").status(),
            StatusCode::BAD_GATEWAY
        );
        let state = film_state(&shared, 1).ok_or("missing film fixture")?;
        let mut film = state.lock().map_err(|_| "film lock poisoned")?;
        let permit = film.begin_prune(1).ok_or("missing film fixture")?;
        assert!(film.begin_prune(30).is_none());
        drop(permit);
        assert!(film.begin_prune(2).is_none());
        assert!(film.begin_prune(30).is_some());
        let dir = film.dir.clone();
        let path = dir.join(run_playlist_name(0));
        std::fs::write(&path, "#EXTINF:4.5,\nr0-k00000.ts\n")?;
        let first = read_run(&mut film.playlists, &dir, &plan, 0).ok_or("missing film fixture")?;
        assert!(Arc::ptr_eq(
            &first,
            &read_run(&mut film.playlists, &dir, &plan, 0).ok_or("missing film fixture")?
        ));
        std::fs::write(&path, "#EXTINF:4.5,\nr0-k00000.ts\n#EXT-X-ENDLIST\n")?;
        assert!(
            read_run(&mut film.playlists, &dir, &plan, 0)
                .ok_or("missing film fixture")?
                .ended
        );
        Ok(())
    }

    #[test]
    fn a_copied_run_s_key_frame_files_are_joined_into_segments() {
        use crate::plan::{AudioAction, VideoAction};
        let plan = Plan {
            target: Target::Chromecast,
            video: VideoAction::Copy,
            hevc_copy: false,
            audio_index: None,
            audio: AudioAction::Copy,
            duration_secs: Some(30.0),
            cuts: Some(vec![0.0, 4.5, 10.427, 20.0].into()),
        };
        // ffmpeg's playlist of the run from segment 1 (4.5 s), mid-write: the last
        // name has no line end yet.
        let text = "#EXTM3U\n#EXT-X-VERSION:6\n#EXTINF:2.461000,\nr1-k00000.ts\n\
                    #EXTINF:3.466000,\nr1-k00001.ts\n#EXTINF:4.000000,\nr1-k00002.ts\n\
                    #EXTINF:5.573000,\nr1-k00003.ts\n#EXTINF:4.2,\nr1-k0000";
        let run = RunFiles::parse(text, 4.5);
        assert_eq!(run.files.len(), 4);
        assert!(!run.ended);
        assert!((run.covered - 20.0).abs() < 1e-6);
        assert_eq!(
            run.segment(&plan, 1),
            Some(vec!["r1-k00000.ts", "r1-k00001.ts"])
        );
        assert_eq!(
            run.segment(&plan, 2),
            Some(vec!["r1-k00002.ts", "r1-k00003.ts"])
        );
        // The last segment needs the run to have ended.
        assert!(!run.complete(&plan, 3));
        assert_eq!(run.segment(&plan, 3), None);
        let done = RunFiles::parse(
            "#EXTINF:4.5,\nr1-k00000.ts\n#EXTINF:5.927,\nr1-k00001.ts\n\
             #EXTINF:9.573,\nr1-k00002.ts\n#EXTINF:10.0,\nr1-k00003.ts\n#EXT-X-ENDLIST\n",
            4.5,
        );
        assert_eq!(done.segment(&plan, 3), Some(vec!["r1-k00003.ts"]));
    }

    #[test]
    fn the_playlist_is_played_from_its_start() {
        let p = "#EXTM3U\n#EXT-X-VERSION:6\n#EXTINF:4.0,\nseg00000.ts\n";
        let out = playlist_from_start(p);
        assert!(out.starts_with("#EXTM3U\n#EXT-X-START:TIME-OFFSET=0\n#EXT-X-VERSION:6"));
        assert_eq!(playlist_from_start(&out), out);
    }
}
