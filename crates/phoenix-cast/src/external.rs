//! Auto-detection, launching, and live playback status polling for locally
//! installed external media players (`VLC`, `mpv`).

use crate::{CastDevice, CastDeviceKind, CastError, CastMedia};
use rand::RngCore;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::Duration;
use url::Url;

/// Maximum VLC HTTP status response read into memory.
const MAX_VLC_STATUS_BYTES: usize = 256 * 1024;
/// Maximum line length accepted from mpv's JSON IPC pipe.
const MAX_MPV_IPC_LINE_BYTES: u64 = 64 * 1024;

/// Live status snapshot reported by an external player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExternalPlaybackStatus {
    /// Current playback position in seconds.
    pub position_secs: u64,
    /// Total media length in seconds (`0` if not loaded yet).
    pub duration_secs: u64,
    /// Whether the player is actively playing (vs paused/stopped).
    pub playing: bool,
    /// Whether the player explicitly reported `"stopped"` (e.g. reached EOF).
    pub stopped: bool,
}

/// Control/telemetry channel attached to a spawned external player process.
#[derive(Clone)]
pub enum ExternalControl {
    /// VLC's loopback-only HTTP interface (`127.0.0.1:<port>/requests/status.json`).
    VlcHttp {
        /// Ephemeral loopback port bound by VLC.
        port: u16,
        /// Random per-session HTTP Basic Auth password (username is empty).
        password: String,
    },
    /// mpv's local JSON IPC pipe (`\\.\pipe\...` on Windows, Unix domain socket elsewhere).
    MpvIpc {
        /// Pipe or socket path passed to `--input-ipc-server`.
        path: String,
    },
    /// No telemetry channel available.
    None,
}

impl std::fmt::Debug for ExternalControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::VlcHttp { port, .. } => f
                .debug_struct("VlcHttp")
                .field("port", port)
                .field("password", &"[REDACTED]")
                .finish(),
            Self::MpvIpc { path } => f.debug_struct("MpvIpc").field("path", path).finish(),
            Self::None => f.write_str("None"),
        }
    }
}

/// Spawned external player handle paired with its telemetry channel.
#[derive(Debug)]
pub struct LaunchedPlayer {
    /// OS child process handle.
    pub child: Child,
    /// Loopback status polling endpoint.
    pub control: ExternalControl,
}

/// Detects installed VLC and mpv binaries on the host machine.
pub fn detect_external_players() -> Vec<CastDevice> {
    let mut found = Vec::new();
    if let Some(vlc) = find_vlc() {
        found.push(CastDevice {
            id: "external:vlc".into(),
            name: "VLC Media Player".into(),
            kind: CastDeviceKind::ExternalPlayer,
            address: vlc.to_string_lossy().into_owned(),
            model: Some("External Player".into()),
        });
    }
    if let Some(mpv) = find_mpv() {
        found.push(CastDevice {
            id: "external:mpv".into(),
            name: "mpv".into(),
            kind: CastDeviceKind::ExternalPlayer,
            address: mpv.to_string_lossy().into_owned(),
            model: Some("External Player".into()),
        });
    }
    found
}

/// Generates a 128-bit CSPRNG token for VLC HTTP Basic Auth and mpv IPC pipe names.
fn next_token() -> String {
    let mut bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    let mut out = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn reserve_loopback_port() -> Option<u16> {
    TcpListener::bind(("127.0.0.1", 0))
        .ok()
        .and_then(|l| l.local_addr().ok())
        .map(|a| a.port())
}

fn mpv_ipc_path(token: &str) -> String {
    #[cfg(target_os = "windows")]
    {
        format!(r"\\.\pipe\phoenix-mpv-{token}")
    }
    #[cfg(not(target_os = "windows"))]
    {
        // Prefer XDG_RUNTIME_DIR (user-private 0700 directory) over shared /tmp when available.
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        base.join(format!("phoenix-mpv-{token}.sock"))
            .to_string_lossy()
            .into_owned()
    }
}

fn validate_media_url(raw: &str) -> Result<&str, CastError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.chars().any(char::is_control) {
        return Err(CastError::Launch(
            "invalid media URL for external player".into(),
        ));
    }
    let parsed = Url::parse(trimmed)
        .map_err(|_| CastError::Launch("invalid media URL for external player".into()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(CastError::Launch(
            "external players only accept http(s):// stream URLs".into(),
        ));
    }
    Ok(trimmed)
}

fn sanitize_title(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(256)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn safe_subtitle_path(raw: Option<&str>) -> Option<&str> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) || trimmed.contains("://") {
        return None;
    }
    Some(trimmed)
}

/// Builds CLI arguments and telemetry channel for launching VLC or mpv.
pub(crate) fn build_player_args(
    device: &CastDevice,
    media: &CastMedia,
    vlc_port: Option<u16>,
    token: &str,
) -> Result<(Vec<String>, ExternalControl), CastError> {
    let url = validate_media_url(&media.url)?;
    let title = sanitize_title(&media.title);
    let subtitle_path = safe_subtitle_path(media.subtitle_path.as_deref());
    let is_vlc = device.id.contains("vlc") || device.address.to_ascii_lowercase().contains("vlc");
    let mut args = Vec::new();
    if is_vlc {
        // Dedicated VLC window so closing it exits this process even if the user
        // enabled "Allow only one instance" in VLC preferences.
        args.push("--no-one-instance".into());
        args.push(format!("--meta-title={title}"));
        if let Some(secs) = media.start_position_secs.filter(|s| *s > 0) {
            args.push(format!("--start-time={secs}"));
        }
        if let Some(sub) = subtitle_path {
            args.push(format!("--sub-file={sub}"));
        }
        let control = if let Some(port) = vlc_port {
            let password = token.to_owned();
            args.push("--extraintf=http".into());
            args.push("--http-host=127.0.0.1".into());
            args.push(format!("--http-port={port}"));
            args.push(format!("--http-password={password}"));
            ExternalControl::VlcHttp { port, password }
        } else {
            ExternalControl::None
        };
        args.push("--".into());
        args.push(url.to_owned());
        Ok((args, control))
    } else {
        args.push(format!("--force-media-title={title}"));
        if let Some(secs) = media.start_position_secs.filter(|s| *s > 0) {
            args.push(format!("--start={secs}"));
        }
        if let Some(sub) = subtitle_path {
            args.push(format!("--sub-file={sub}"));
        }
        let ipc_path = mpv_ipc_path(token);
        args.push(format!("--input-ipc-server={ipc_path}"));
        args.push("--".into());
        args.push(url.to_owned());
        Ok((args, ExternalControl::MpvIpc { path: ipc_path }))
    }
}

/// Spawns VLC or mpv pointed at `media.url` (with optional resume position, title,
/// subtitle file, and loopback telemetry channel), returning the child handle.
pub fn launch_player(device: &CastDevice, media: &CastMedia) -> Result<LaunchedPlayer, CastError> {
    let token = next_token();
    let port = reserve_loopback_port();
    let (args, control) = build_player_args(device, media, port, &token)?;
    let child = Command::new(&device.address)
        .args(&args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| CastError::Launch(format!("{}: {e}", device.name)))?;
    Ok(LaunchedPlayer { child, control })
}

/// Polls the live playback position & duration from a launched VLC/mpv process.
pub async fn poll_status(
    http: &reqwest::Client,
    control: &ExternalControl,
) -> Option<ExternalPlaybackStatus> {
    match control {
        ExternalControl::VlcHttp { port, password } => poll_vlc_http(http, *port, password).await,
        ExternalControl::MpvIpc { path } => {
            let path = path.clone();
            tokio::task::spawn_blocking(move || poll_mpv_ipc(&path))
                .await
                .ok()
                .flatten()
        }
        ExternalControl::None => None,
    }
}

async fn poll_vlc_http(
    http: &reqwest::Client,
    port: u16,
    password: &str,
) -> Option<ExternalPlaybackStatus> {
    let url = format!("http://127.0.0.1:{port}/requests/status.json");
    let resp = match http
        .get(&url)
        .basic_auth("", Some(password))
        .timeout(Duration::from_millis(2000))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!(port, error = %e, "vlc http status poll failed");
            return None;
        }
    };
    if !resp.status().is_success() {
        tracing::debug!(port, status = %resp.status(), "vlc http status returned non-success");
        return None;
    }
    let mut resp = resp;
    let mut buf = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        if buf.len().saturating_add(chunk.len()) > MAX_VLC_STATUS_BYTES {
            return None;
        }
        buf.extend_from_slice(&chunk);
    }
    let body = String::from_utf8(buf).ok()?;
    parse_vlc_status_json(&body)
}

fn json_secs(v: Option<&serde_json::Value>) -> u64 {
    let Some(raw) = v else {
        return 0;
    };
    if let Some(n) = raw.as_u64() {
        return n;
    }
    if let Some(f) = raw.as_f64()
        && f.is_finite()
        && f > 0.0
    {
        return f.floor() as u64;
    }
    if let Some(s) = raw.as_str()
        && let Ok(f) = s.trim().parse::<f64>()
        && f.is_finite()
        && f > 0.0
    {
        return f.floor() as u64;
    }
    0
}

/// Parses VLC's `/requests/status.json` payload.
pub(crate) fn parse_vlc_status_json(body: &str) -> Option<ExternalPlaybackStatus> {
    let val: serde_json::Value = serde_json::from_str(body).ok()?;
    let state = val
        .get("state")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let length = json_secs(val.get("length"));
    let time = json_secs(val.get("time"));
    let playing = state.eq_ignore_ascii_case("playing");
    let stopped = state.eq_ignore_ascii_case("stopped");
    Some(ExternalPlaybackStatus {
        position_secs: time,
        duration_secs: length,
        playing,
        stopped,
    })
}

fn parse_mpv_ipc_lines(lines: &[String]) -> Option<ExternalPlaybackStatus> {
    let mut pos: Option<u64> = None;
    let mut dur: Option<u64> = None;
    let mut paused: Option<bool> = None;
    for line in lines {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let req_id = v.get("request_id").and_then(serde_json::Value::as_u64);
        let data = v.get("data");
        match req_id {
            Some(1) => pos = Some(json_secs(data)),
            Some(2) => dur = Some(json_secs(data)),
            Some(3) => paused = data.and_then(serde_json::Value::as_bool),
            _ => {}
        }
    }
    let duration_secs = dur.unwrap_or(0);
    let position_secs = pos.unwrap_or(0);
    if duration_secs == 0 && pos.is_none() && paused.is_none() {
        return None;
    }
    Some(ExternalPlaybackStatus {
        position_secs,
        duration_secs,
        playing: !paused.unwrap_or(false),
        stopped: false,
    })
}

fn poll_mpv_ipc(path: &str) -> Option<ExternalPlaybackStatus> {
    const PAYLOAD: &[u8] = concat!(
        r#"{"command":["get_property","time-pos"],"request_id":1}"#,
        "\n",
        r#"{"command":["get_property","duration"],"request_id":2}"#,
        "\n",
        r#"{"command":["get_property","pause"],"request_id":3}"#,
        "\n"
    )
    .as_bytes();

    #[cfg(target_os = "windows")]
    {
        let mut pipe = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .ok()?;
        pipe.write_all(PAYLOAD).ok()?;
        let _ = pipe.flush();
        let mut reader = BufReader::new(pipe);
        let mut lines = Vec::new();
        for _ in 0..8 {
            let mut line = String::new();
            if reader
                .by_ref()
                .take(MAX_MPV_IPC_LINE_BYTES)
                .read_line(&mut line)
                .ok()?
                == 0
            {
                break;
            }
            let trimmed = line.trim().to_owned();
            if !trimmed.is_empty() {
                lines.push(trimmed);
            }
            if lines
                .iter()
                .filter(|l| l.contains("\"request_id\""))
                .count()
                >= 3
            {
                break;
            }
        }
        parse_mpv_ipc_lines(&lines)
    }
    #[cfg(not(target_os = "windows"))]
    {
        use std::os::unix::net::UnixStream;
        let mut stream = UnixStream::connect(path).ok()?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
        stream.write_all(PAYLOAD).ok()?;
        let _ = stream.flush();
        let mut reader = BufReader::new(stream);
        let mut lines = Vec::new();
        for _ in 0..8 {
            let mut line = String::new();
            match reader
                .by_ref()
                .take(MAX_MPV_IPC_LINE_BYTES)
                .read_line(&mut line)
            {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let trimmed = line.trim().to_owned();
                    if !trimmed.is_empty() {
                        lines.push(trimmed);
                    }
                    if lines
                        .iter()
                        .filter(|l| l.contains("\"request_id\""))
                        .count()
                        >= 3
                    {
                        break;
                    }
                }
            }
        }
        parse_mpv_ipc_lines(&lines)
    }
}

fn find_in_path(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// First candidate that exists as a file. Only the Windows and macOS lookups use fixed
/// install locations; on Linux players are found on `PATH` alone.
#[cfg(any(target_os = "windows", target_os = "macos"))]
fn first_existing(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|p| p.is_file()).cloned()
}

fn find_vlc() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let mut paths = vec![
            PathBuf::from(r"C:\Program Files\VideoLAN\VLC\vlc.exe"),
            PathBuf::from(r"C:\Program Files (x86)\VideoLAN\VLC\vlc.exe"),
        ];
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            paths.push(PathBuf::from(local).join(r"Programs\VideoLAN\VLC\vlc.exe"));
        }
        first_existing(&paths).or_else(|| find_in_path("vlc.exe"))
    }
    #[cfg(target_os = "macos")]
    {
        first_existing(&[PathBuf::from("/Applications/VLC.app/Contents/MacOS/VLC")])
            .or_else(|| find_in_path("vlc"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        find_in_path("vlc")
    }
}

fn find_mpv() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let mut paths = vec![PathBuf::from(r"C:\Program Files\mpv\mpv.exe")];
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            paths.push(PathBuf::from(local).join(r"Programs\mpv\mpv.exe"));
        }
        find_in_path("mpv.exe").or_else(|| first_existing(&paths))
    }
    #[cfg(target_os = "macos")]
    {
        find_in_path("mpv").or_else(|| {
            first_existing(&[
                PathBuf::from("/opt/homebrew/bin/mpv"),
                PathBuf::from("/usr/local/bin/mpv"),
                PathBuf::from("/Applications/mpv.app/Contents/MacOS/mpv"),
            ])
        })
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        find_in_path("mpv")
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn sample_media(start: Option<u64>) -> CastMedia {
        CastMedia {
            url: "http://127.0.0.1:4242/stream/0/0".into(),
            title: "The Odyssey".into(),
            content_type: "video/x-matroska".into(),
            poster_url: None,
            subtitle_url: None,
            subtitle_path: None,
            subtitle_language: None,
            start_position_secs: start,
            source_url: None,
            duration_secs: None,
            hls_fmp4: false,
        }
    }

    #[test]
    fn vlc_args_include_start_time_and_loopback_http() {
        let dev = CastDevice {
            id: "external:vlc".into(),
            name: "VLC Media Player".into(),
            kind: CastDeviceKind::ExternalPlayer,
            address: "vlc.exe".into(),
            model: None,
        };
        let (args, ctrl) = build_player_args(&dev, &sample_media(Some(862)), Some(51234), "tok123")
            .expect("valid vlc args");
        assert!(args.iter().any(|a| a == "--no-one-instance"));
        assert!(args.iter().any(|a| a == "--meta-title=The Odyssey"));
        assert!(args.iter().any(|a| a == "--start-time=862"));
        assert!(args.iter().any(|a| a == "--extraintf=http"));
        assert!(args.iter().any(|a| a == "--http-host=127.0.0.1"));
        assert!(args.iter().any(|a| a == "--http-port=51234"));
        assert!(args.iter().any(|a| a == "--http-password=tok123"));
        assert_eq!(args[args.len() - 2], "--");
        assert!(matches!(ctrl, ExternalControl::VlcHttp { port: 51234, .. }));
        // Password must never leak via Debug formatting.
        assert!(!format!("{ctrl:?}").contains("tok123"));
    }

    #[test]
    fn mpv_args_include_start_and_ipc_server() {
        let dev = CastDevice {
            id: "external:mpv".into(),
            name: "mpv".into(),
            kind: CastDeviceKind::ExternalPlayer,
            address: "mpv.exe".into(),
            model: None,
        };
        let (args, ctrl) =
            build_player_args(&dev, &sample_media(Some(120)), None, "tok456").expect("valid mpv");
        assert!(args.iter().any(|a| a == "--start=120"));
        assert!(args.iter().any(|a| a.starts_with("--input-ipc-server=")));
        assert_eq!(args[args.len() - 2], "--");
        assert!(matches!(ctrl, ExternalControl::MpvIpc { .. }));
    }

    #[test]
    fn external_player_rejects_non_http_schemes_and_flag_injection() {
        let dev = CastDevice {
            id: "external:mpv".into(),
            name: "mpv".into(),
            kind: CastDeviceKind::ExternalPlayer,
            address: "mpv.exe".into(),
            model: None,
        };
        for bad in [
            "--script=/tmp/evil.lua",
            "file:///etc/passwd",
            "edl://evil",
            "http://127.0.0.1:4242/a\nb",
        ] {
            let mut m = sample_media(None);
            m.url = bad.into();
            assert!(
                build_player_args(&dev, &m, None, "tok").is_err(),
                "accepted {bad}"
            );
        }
        // CSPRNG token is 32 hex chars and non-repeating.
        let t1 = next_token();
        let t2 = next_token();
        assert_eq!(t1.len(), 32);
        assert_ne!(t1, t2);
    }

    #[test]
    fn parses_vlc_status_json_and_mpv_ipc_lines() {
        let vlc = parse_vlc_status_json(r#"{"state":"playing","time":862,"length":6480}"#)
            .expect("vlc status");
        assert_eq!(vlc.position_secs, 862);
        assert_eq!(vlc.duration_secs, 6480);
        assert!(vlc.playing);
        assert!(!vlc.stopped);

        let mpv = parse_mpv_ipc_lines(&[
            r#"{"event":"property-change"}"#.into(),
            r#"{"data":425.7,"request_id":1,"error":"success"}"#.into(),
            r#"{"data":3600.2,"request_id":2,"error":"success"}"#.into(),
            r#"{"data":true,"request_id":3,"error":"success"}"#.into(),
        ])
        .expect("mpv status");
        assert_eq!(mpv.position_secs, 425);
        assert_eq!(mpv.duration_secs, 3600);
        assert!(!mpv.playing);
    }
}
