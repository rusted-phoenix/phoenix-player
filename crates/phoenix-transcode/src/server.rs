//! LAN HTTP server that runs `ffmpeg` per request and streams its output to the device.
//!
//! - `GET`/`HEAD /t/{secret}/{job}/{start}/video.{mp4|ts}`: the converted stream from
//!   `start` seconds (no length, not byte-seekable; a seek is a new URL).
//! - `GET /t/{secret}/{job}/{start}/sub.vtt` (or `sub.srt`): the job's subtitle, shifted
//!   to match. A TV that asks with `getCaptionInfo.sec` gets the SRT URL in the video
//!   response's `CaptionInfo.sec` header (Samsung).
//!
//! Like the torrent stream server, every route sits under an unguessable per-run token.

use crate::plan::{Plan, Target, ffmpeg_args};
use crate::tools::{VideoEncoder, command};
use crate::vtt::shift_vtt;
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use tokio_util::io::ReaderStream;
use tokio_util::sync::CancellationToken;

/// ffmpeg processes one job may run at once. TVs often open a second connection to
/// look at the start of a stream; a third means the oldest is stale.
const MAX_RUNS_PER_JOB: usize = 2;

/// Converted-stream DLNA features: no byte or time seeking, transcoded, streaming.
const DLNA_TRANSCODED_FEATURES: &str =
    "DLNA.ORG_OP=00;DLNA.ORG_CI=1;DLNA.ORG_FLAGS=01700000000000000000000000000000";

/// One cast's conversion.
pub(crate) struct JobEntry {
    pub(crate) source_url: String,
    pub(crate) plan: Plan,
    pub(crate) subtitle: Option<String>,
    /// Running ffmpeg processes, oldest first.
    pub(crate) running: Vec<(u64, CancellationToken)>,
}

impl JobEntry {
    pub(crate) fn stop_all(&mut self) {
        for (_, token) in self.running.drain(..) {
            token.cancel();
        }
    }
}

/// State shared by the request handlers.
#[derive(Clone)]
pub(crate) struct Shared {
    pub(crate) secret: Arc<str>,
    pub(crate) jobs: Arc<Mutex<HashMap<u64, JobEntry>>>,
    pub(crate) ffmpeg: Arc<PathBuf>,
    pub(crate) encoder: VideoEncoder,
    pub(crate) next_run: Arc<AtomicU64>,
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
    if file != format!("video.{}", plan.target.extension()) {
        return StatusCode::NOT_FOUND.into_response();
    }

    let mut headers = base_headers(plan.target.content_type());
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("none"));
    if plan.target == Target::Dlna {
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

    let args = ffmpeg_args(&plan, &source_url, start, shared.encoder);
    tracing::debug!(job, start, ?args, "starting cast conversion");
    let mut cmd = command(&shared.ffmpeg);
    cmd.args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "could not start ffmpeg");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let (Some(stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else {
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
        let err_tail = tokio::spawn(async move {
            let mut buf = Vec::new();
            let _ = (&mut stderr).take(16 * 1024).read_to_end(&mut buf).await;
            String::from_utf8_lossy(&buf).into_owned()
        });
        tokio::select! {
            () = token.cancelled() => {
                let _ = child.kill().await;
            }
            status = child.wait() => {
                let failed = status.as_ref().map_or(true, |s| !s.success());
                let msg = err_tail.await.unwrap_or_default();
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
