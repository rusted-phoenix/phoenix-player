//! Local & LAN-accessible HTTP server exposing torrent files and WebVTT subtitles.
//!
//! Every route is scoped under an unguessable per-session capability token (`/s/{secret}/...`)
//! so LAN peers on shared networks and browser tabs on localhost cannot enumerate active
//! streams or subtitles, while Chromecast, DLNA, and local external players work seamlessly.
//!
//! - `GET`/`HEAD`/`OPTIONS /s/{secret}/stream/{torrent_id}/{file_index}` with `Range` + CORS + DLNA headers.
//! - `GET`/`OPTIONS /s/{secret}/subtitle/{token}.vtt` (or `.srt`, converted) serving registered
//!   subtitles with CORS. A stream URL with `?sub={token}` answers a TV's `getCaptionInfo.sec`
//!   request header with `CaptionInfo.sec: <srt url>` (Samsung's way to find subtitles).
//! - `GET /s/{secret}/health` health check.

use crate::range::parse_range;
use crate::readahead::{DurationMap, ReadAheadStream};
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, options};
use axum::serve::ListenerExt;
use librqbit::Session;
use librqbit::api::TorrentIdOrHash;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::net::TcpListener;
use tokio_util::io::ReaderStream;
use tokio_util::sync::CancellationToken;

/// Read buffer per HTTP response chunk.
const CHUNK: usize = 256 * 1024;

/// How long a request waits for a torrent that is still checking its data.
const INIT_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

/// Shared HTTP server state.
#[derive(Clone)]
pub(crate) struct ServerState {
    pub(crate) session: Arc<Session>,
    pub(crate) subtitles: Arc<RwLock<HashMap<String, String>>>,
    /// Per-session 128-bit hex capability token required in stream & subtitle URLs.
    pub(crate) token: Arc<str>,
    /// Video durations reported by the player (sizes the read-ahead window).
    pub(crate) durations: DurationMap,
}

/// Constant-time byte-slice comparison for capability tokens.
pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub(crate) fn mime_for(path: &str) -> &'static str {
    let Some((_, ext)) = path.rsplit_once('.') else {
        return "application/octet-stream";
    };
    if ext.eq_ignore_ascii_case("mkv") {
        "video/x-matroska"
    } else if ext.eq_ignore_ascii_case("mp4") || ext.eq_ignore_ascii_case("m4v") {
        "video/mp4"
    } else if ext.eq_ignore_ascii_case("webm") {
        "video/webm"
    } else if ext.eq_ignore_ascii_case("avi") {
        "video/x-msvideo"
    } else if ext.eq_ignore_ascii_case("mov") {
        "video/quicktime"
    } else if ext.eq_ignore_ascii_case("ts") || ext.eq_ignore_ascii_case("m2ts") {
        "video/mp2t"
    } else if ext.eq_ignore_ascii_case("wmv") {
        "video/x-ms-wmv"
    } else if ext.eq_ignore_ascii_case("mpg") || ext.eq_ignore_ascii_case("mpeg") {
        "video/mpeg"
    } else if ext.eq_ignore_ascii_case("srt") {
        "application/x-subrip"
    } else if ext.eq_ignore_ascii_case("vtt") {
        "text/vtt; charset=utf-8"
    } else {
        "application/octet-stream"
    }
}

fn add_cors_headers(headers: &mut HeaderMap) {
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, HEAD, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Range, Content-Type, Accept"),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("Content-Length, Content-Range, Accept-Ranges"),
    );
}

fn add_security_headers(headers: &mut HeaderMap) {
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
}

pub(crate) fn build_router(state: ServerState) -> Router {
    Router::new()
        .route(
            "/s/{secret}/stream/{torrent}/{file}",
            get(stream_file).options(cors_preflight),
        )
        .route(
            "/s/{secret}/subtitle/{token}",
            get(serve_subtitle).options(cors_preflight),
        )
        .route("/s/{secret}/health", get(health_check))
        .route("/{*rest}", options(cors_preflight))
        .with_state(state)
}

pub(crate) async fn serve(
    state: ServerState,
    listener: TcpListener,
    cancel: CancellationToken,
) -> std::io::Result<()> {
    let app = build_router(state);
    // Disable Nagle's algorithm so small Range headers and seek probes aren't
    // held up by TCP delayed-ACK timers on loopback or LAN casting.
    let listener = listener.tap_io(|tcp_stream| {
        let _ = tcp_stream.set_nodelay(true);
    });
    axum::serve(listener, app)
        .with_graceful_shutdown(cancel.cancelled_owned())
        .await
}

async fn health_check(State(state): State<ServerState>, Path(secret): Path<String>) -> Response {
    if !constant_time_eq(secret.as_bytes(), state.token.as_bytes()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    (StatusCode::OK, "ok").into_response()
}

async fn cors_preflight() -> Response {
    let mut out = HeaderMap::new();
    add_cors_headers(&mut out);
    (StatusCode::NO_CONTENT, out).into_response()
}

fn plain(status: StatusCode, msg: impl Into<String>) -> Response {
    let mut resp = (status, msg.into()).into_response();
    add_cors_headers(resp.headers_mut());
    add_security_headers(resp.headers_mut());
    resp
}

async fn serve_subtitle(
    State(state): State<ServerState>,
    Path((secret, token)): Path<(String, String)>,
) -> Response {
    if !constant_time_eq(secret.as_bytes(), state.token.as_bytes()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let (key, srt) = match token.strip_suffix(".srt") {
        Some(k) => (k, true),
        None => (token.strip_suffix(".vtt").unwrap_or(&token), false),
    };
    let content = state
        .subtitles
        .read()
        .ok()
        .and_then(|map| map.get(key).cloned());
    let Some(vtt) = content else {
        return plain(StatusCode::NOT_FOUND, "subtitle not found");
    };
    let mut out = HeaderMap::new();
    add_cors_headers(&mut out);
    add_security_headers(&mut out);
    if srt {
        out.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/x-subrip; charset=utf-8"),
        );
        return (
            StatusCode::OK,
            out,
            phoenix_core::subtitle::vtt_to_srt(&vtt),
        )
            .into_response();
    }
    out.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/vtt; charset=utf-8"),
    );
    (StatusCode::OK, out, vtt).into_response()
}

/// `CaptionInfo.sec` for a TV that asked (`getCaptionInfo.sec: 1`) about a stream URL
/// carrying `?sub={token}`: the absolute SRT URL on the host the TV used.
pub(crate) fn caption_info_header(
    request: &HeaderMap,
    query: Option<&str>,
    secret: &str,
) -> Option<HeaderValue> {
    request.get("getcaptioninfo.sec")?;
    let token = query?
        .split('&')
        .find_map(|kv| kv.strip_prefix("sub="))
        .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))?;
    let host = request.get(header::HOST)?.to_str().ok()?;
    HeaderValue::from_str(&format!("http://{host}/s/{secret}/subtitle/{token}.srt")).ok()
}

async fn stream_file(
    method: Method,
    uri: Uri,
    State(state): State<ServerState>,
    Path((secret, torrent, file)): Path<(String, usize, usize)>,
    headers: HeaderMap,
) -> Response {
    if !constant_time_eq(secret.as_bytes(), state.token.as_bytes()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(handle) = state.session.get(TorrentIdOrHash::Id(torrent)) else {
        return plain(StatusCode::NOT_FOUND, "no such torrent");
    };
    let meta = handle
        .with_metadata(|m| {
            m.file_infos
                .get(file)
                .map(|f| (f.relative_filename.to_string_lossy().into_owned(), f.len))
        })
        .ok()
        .flatten();
    let Some((name, meta_len)) = meta else {
        return plain(StatusCode::NOT_FOUND, "no such file");
    };
    match tokio::time::timeout(INIT_WAIT, handle.wait_until_initialized()).await {
        Ok(Ok(())) => {}
        Ok(Err(_)) => {
            tracing::warn!(target: "phoenix_diag::stream.init::failed", "torrent initialization failed during stream");
            return plain(StatusCode::INTERNAL_SERVER_ERROR, "stream unavailable");
        }
        Err(_) => {
            return plain(
                StatusCode::SERVICE_UNAVAILABLE,
                "torrent still initializing",
            );
        }
    }

    let mut out = HeaderMap::new();
    add_cors_headers(&mut out);
    add_security_headers(&mut out);
    out.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    out.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(mime_for(&name)),
    );
    out.insert(
        HeaderName::from_static("transfermode.dlna.org"),
        HeaderValue::from_static("Streaming"),
    );
    out.insert(
        HeaderName::from_static("contentfeatures.dlna.org"),
        HeaderValue::from_static(
            "DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000",
        ),
    );
    if let Some(caption) = caption_info_header(&headers, uri.query(), &state.token) {
        out.insert(HeaderName::from_static("captioninfo.sec"), caption);
    }

    let (status, start, count) = match headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(|v| parse_range(v, meta_len))
        .unwrap_or(Ok(None))
    {
        Err(()) => {
            let mut resp = plain(StatusCode::RANGE_NOT_SATISFIABLE, "range not satisfiable");
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{meta_len}")) {
                resp.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            return resp;
        }
        Ok(None) => (StatusCode::OK, 0, meta_len),
        Ok(Some(r)) => {
            if let Ok(v) = HeaderValue::from_str(&format!("bytes {}-{}/{meta_len}", r.start, r.end))
            {
                out.insert(header::CONTENT_RANGE, v);
            }
            (StatusCode::PARTIAL_CONTENT, r.start, r.len())
        }
    };
    if let Ok(v) = HeaderValue::from_str(&count.to_string()) {
        out.insert(header::CONTENT_LENGTH, v);
    }
    tracing::debug!(torrent, file, start, count, %method, "stream request");

    // Answer HEAD directly from metadata without allocating a librqbit FileStream
    // or triggering piece reprioritization.
    if method == Method::HEAD {
        return (status, out, Body::empty()).into_response();
    }

    let mut stream = match handle.clone().stream(file).await {
        Ok(s) => s,
        Err(_) => {
            tracing::warn!(target: "phoenix_diag::stream.open::failed", "failed to open torrent stream");
            return plain(StatusCode::INTERNAL_SERVER_ERROR, "stream unavailable");
        }
    };
    if start > 0 && stream.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        tracing::warn!(target: "phoenix_diag::stream.seek::storage_io", "stream seek failed");
        return plain(StatusCode::INTERNAL_SERVER_ERROR, "seek failed");
    }
    let piece_len = handle
        .with_metadata(|m| u64::from(m.lengths().default_piece_length()))
        .unwrap_or(0);
    let shadow_handle = Arc::clone(&handle);
    let speed_handle = Arc::clone(&handle);
    let reader = ReadAheadStream::new(
        stream,
        start,
        meta_len,
        piece_len,
        (torrent, file),
        Arc::clone(&state.durations),
        // Shadows are opened from inside a read, so only if librqbit can open one at
        // once (a stream slot is free); otherwise the next re-plan tries again.
        Box::new(move || {
            let fut = std::pin::pin!(Arc::clone(&shadow_handle).stream(file));
            match fut.poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
                std::task::Poll::Ready(r) => r,
                std::task::Poll::Pending => Err(anyhow::anyhow!("no free stream slot right now")),
            }
        }),
        Box::new(move || {
            speed_handle
                .stats()
                .live
                .as_ref()
                .map(|l| l.download_speed.mbps * 1024.0 * 1024.0)
                .unwrap_or(0.0)
        }),
    );
    let buf_cap = usize::try_from(count).map_or(CHUNK, |n| n.clamp(1, CHUNK));
    let body = Body::from_stream(ReaderStream::with_capacity(reader.take(count), buf_cap));
    (status, out, body).into_response()
}

#[cfg(test)]
mod tests {
    use super::{caption_info_header, constant_time_eq, mime_for};
    use axum::http::{HeaderMap, HeaderValue, header};

    #[test]
    fn tells_a_samsung_tv_where_the_subtitle_is() {
        let mut asked = HeaderMap::new();
        asked.insert("getcaptioninfo.sec", HeaderValue::from_static("1"));
        asked.insert(header::HOST, HeaderValue::from_static("192.168.1.10:5000"));
        let got = caption_info_header(&asked, Some("sub=sub-1-abcd"), "tok");
        assert_eq!(
            got.as_ref().and_then(|v| v.to_str().ok()),
            Some("http://192.168.1.10:5000/s/tok/subtitle/sub-1-abcd.srt")
        );
        // Not asked, no subtitle, or a token that could break out of the path.
        assert!(caption_info_header(&HeaderMap::new(), Some("sub=sub-1"), "tok").is_none());
        assert!(caption_info_header(&asked, None, "tok").is_none());
        assert!(caption_info_header(&asked, Some("sub=../x"), "tok").is_none());
    }

    #[test]
    fn mime_types() {
        assert_eq!(mime_for("a/b/Movie.MKV"), "video/x-matroska");
        assert_eq!(mime_for("x.mp4"), "video/mp4");
        assert_eq!(mime_for("sub.vtt"), "text/vtt; charset=utf-8");
        assert_eq!(mime_for("noext"), "application/octet-stream");
    }

    #[test]
    fn capability_token_constant_time_check() {
        assert!(constant_time_eq(b"abcdef0123456789", b"abcdef0123456789"));
        assert!(!constant_time_eq(b"abcdef0123456789", b"abcdef0123456780"));
        assert!(!constant_time_eq(b"short", b"longer"));
    }
}
