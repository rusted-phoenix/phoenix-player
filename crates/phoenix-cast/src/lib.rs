//! Casting and external player support for Phoenix Player.
//!
//! Supports:
//! - **DLNA / UPnP MediaRenderer** discovery (SSDP) and playback (`AVTransport:1` SOAP)
//! - **Google Chromecast** discovery (`_googlecast._tcp.local.` via mDNS) and Cast v2 playback
//! - **External Players** (`VLC`, `mpv`) auto-detection and local stream launch
//!
//! All capabilities sit behind the [`CastController`] trait so UI and bridge
//! code stay decoupled from network protocols.

pub mod chromecast;
pub mod dlna;
pub mod external;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long the locally installed external players scan (`VLC`, `mpv`) is cached
/// so opening Details / Watch Now doesn't scan `PATH` synchronously on every frame.
const EXTERNAL_PLAYERS_TTL: Duration = Duration::from_secs(60);

/// Errors returned by casting discovery or playback operations.
#[derive(Debug, thiserror::Error)]
pub enum CastError {
    /// Device discovery failed.
    #[error("cast discovery error: {0}")]
    Discovery(String),
    /// Network / HTTP / socket failure.
    #[error("cast network error: {0}")]
    Network(String),
    /// Device protocol or SOAP/Cast error.
    #[error("cast protocol error: {0}")]
    Protocol(String),
    /// No active cast session exists for the requested command.
    #[error("no active cast session")]
    NoActiveSession,
    /// Operation isn't supported for this device kind (e.g. remote pause on VLC).
    #[error("operation not supported on this device: {0}")]
    NotSupported(String),
    /// Launching a local external player failed.
    #[error("failed to launch external player: {0}")]
    Launch(String),
    /// I/O error.
    #[error("cast i/o error: {0}")]
    Io(#[from] std::io::Error),
}

/// Kind of cast target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CastDeviceKind {
    /// UPnP / DLNA Smart TV or MediaRenderer.
    Dlna,
    /// Google Chromecast / Cast-enabled TV.
    Chromecast,
    /// Locally installed external player (`VLC`, `mpv`).
    ExternalPlayer,
}

/// A discovered cast target or external media player.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastDevice {
    /// Stable identifier (used when initiating playback).
    pub id: String,
    /// Human-readable display name (e.g. `"Living Room TV"`, `"VLC"`).
    pub name: String,
    /// Target protocol kind.
    pub kind: CastDeviceKind,
    /// Control URL (DLNA), `"host:port"` (Chromecast), or executable path (external player).
    pub address: String,
    /// Optional manufacturer/model hint.
    pub model: Option<String>,
}

/// Media payload to cast or hand off to an external player.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastMedia {
    /// Stream URL reachable by the target (LAN IP for DLNA/Chromecast, loopback for local players).
    pub url: String,
    /// Display title shown on the TV / player window.
    pub title: String,
    /// MIME type (e.g. `"video/mp4"`, `"video/x-matroska"`).
    pub content_type: String,
    /// Optional poster image URL for TV backdrop/overlay.
    pub poster_url: Option<String>,
    /// Optional LAN-accessible subtitle URL (WebVTT for Chromecast, SRT/VTT for DLNA).
    pub subtitle_url: Option<String>,
    /// Optional local subtitle file path (for VLC/mpv `--sub-file`).
    pub subtitle_path: Option<String>,
    /// Optional start/resume timestamp in seconds (passed to VLC/mpv on launch).
    #[serde(default)]
    pub start_position_secs: Option<u64>,
}

/// Snapshot of the currently active cast session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastSessionInfo {
    /// Target device receiving the stream.
    pub device: CastDevice,
    /// Stream URL currently loaded.
    pub media_url: String,
    /// Media display title.
    pub title: String,
    /// Best-known playing vs paused state.
    pub playing: bool,
    /// Best-known playback position in seconds (polled live from TVs and external players).
    #[serde(default)]
    pub position_secs: Option<u64>,
    /// Best-known total media duration in seconds (polled live from TVs and external players).
    #[serde(default)]
    pub duration_secs: Option<u64>,
}

/// Whether a TV is playing, as it reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeviceState {
    /// Playing.
    Playing,
    /// Paused.
    Paused,
    /// Loading or buffering; its position may read 0 meanwhile.
    Loading,
    /// Stopped, finished, or nothing loaded.
    Stopped,
    /// A state this app doesn't know.
    #[default]
    Unknown,
}

/// What a DLNA renderer or Chromecast reported about its playback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DevicePlaybackStatus {
    /// Transport state.
    pub state: DeviceState,
    /// Position in whole seconds, if the device reports one.
    pub position_secs: Option<u64>,
    /// Length in whole seconds, if known (never 0).
    pub duration_secs: Option<u64>,
    /// The device says the media played to its end.
    pub finished: bool,
}

/// How often a TV is asked where it has got to.
const DEVICE_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Tells cast sessions apart, so a poll never writes into a newer session.
static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);

/// Trait abstracting casting discovery and remote transport control.
#[async_trait]
pub trait CastController: Send + Sync {
    /// Discovers DLNA TVs, Chromecasts, and locally installed players (VLC, mpv).
    async fn discover(&self, timeout: Duration) -> Result<Vec<CastDevice>, CastError>;

    /// Starts playing `media` on `device`.
    async fn play(
        &self,
        device: &CastDevice,
        media: &CastMedia,
    ) -> Result<CastSessionInfo, CastError>;

    /// Pauses the active remote cast session.
    async fn pause(&self) -> Result<(), CastError>;

    /// Resumes the active remote cast session.
    async fn resume(&self) -> Result<(), CastError>;

    /// Seeks the active remote cast session to `position_secs`.
    async fn seek(&self, position_secs: f32) -> Result<(), CastError>;

    /// Stops and clears the active cast session.
    async fn stop(&self) -> Result<(), CastError>;

    /// Returns the currently active cast session, if any.
    fn active_session(&self) -> Option<CastSessionInfo>;
}

#[derive(Debug, Clone)]
enum ActiveBackend {
    Dlna {
        control_url: String,
    },
    Chromecast {
        host: String,
        port: u16,
        session_id: String,
        transport_id: String,
        media_session_id: i32,
    },
    External {
        child: Arc<Mutex<std::process::Child>>,
    },
}

#[derive(Debug, Clone)]
struct ActiveState {
    info: CastSessionInfo,
    backend: ActiveBackend,
    /// Unique per `play`.
    session: u64,
    /// Bumped by every pause, resume and seek, so a status poll that was
    /// already on its way can't undo what the user just did.
    commands: u64,
    /// Where a DLNA TV still has to be sought to once it plays: DLNA has no
    /// start time, and most renderers refuse a seek while they load.
    pending_start: Option<u64>,
}

type ExternalPlayersCache = Arc<Mutex<Option<(Instant, Vec<CastDevice>)>>>;

/// Combined DLNA + Chromecast + External Player cast manager.
#[derive(Debug, Clone)]
pub struct PhoenixCastManager {
    http: reqwest::Client,
    active: Arc<Mutex<Option<ActiveState>>>,
    /// Last external player session snapshot preserved right when its process exits,
    /// so the UI can flush the final polled timestamp even if it polls after exit.
    last_ended_external: Arc<Mutex<Option<CastSessionInfo>>>,
    /// Short-lived cache of installed VLC / mpv paths to avoid repeated `PATH` scans.
    external_players_cache: ExternalPlayersCache,
}

impl PhoenixCastManager {
    /// Creates a new cast manager with a shared HTTP client.
    pub fn new() -> Result<Self, CastError> {
        let http = reqwest::Client::builder()
            .user_agent("PhoenixPlayer/0.1 UPnP/1.0")
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .tcp_nodelay(true)
            .build()
            .map_err(|e| CastError::Network(e.to_string()))?;
        Ok(Self {
            http,
            active: Arc::new(Mutex::new(None)),
            last_ended_external: Arc::new(Mutex::new(None)),
            external_players_cache: Arc::new(Mutex::new(None)),
        })
    }

    /// Resolves `device` against locally detected VLC/mpv binaries so arbitrary
    /// executable paths passed from callers can never be spawned.
    fn resolve_allowed_external(&self, device: &CastDevice) -> Result<CastDevice, CastError> {
        let detected = self.list_external_players();
        detected
            .into_iter()
            .find(|d| d.id == device.id || d.address == device.address)
            .ok_or_else(|| {
                CastError::Launch(format!(
                    "external player '{}' is not an installed VLC or mpv binary",
                    device.name
                ))
            })
    }

    /// Returns and clears the final snapshot of an external player session that
    /// recently exited, ensuring no last-second progress poll is lost on close.
    pub fn take_last_ended_external(&self) -> Option<CastSessionInfo> {
        self.last_ended_external.lock().ok()?.take()
    }

    fn current(&self) -> Result<ActiveState, CastError> {
        self.active
            .lock()
            .map_err(|_| CastError::Protocol("cast lock poisoned".into()))?
            .clone()
            .ok_or(CastError::NoActiveSession)
    }

    fn set_playing(&self, playing: bool) {
        if let Ok(mut guard) = self.active.lock()
            && let Some(st) = guard.as_mut()
        {
            st.info.playing = playing;
            st.commands += 1;
        }
    }

    fn set_position(&self, position_secs: f32) {
        if let Ok(mut guard) = self.active.lock()
            && let Some(st) = guard.as_mut()
        {
            st.info.position_secs = Some(position_secs.max(0.0).floor() as u64);
            st.commands += 1;
            st.pending_start = None;
        }
    }
    /// Detects locally installed external media players (VLC, mpv) separately from network Cast devices.
    pub fn list_external_players(&self) -> Vec<CastDevice> {
        if let Ok(guard) = self.external_players_cache.lock()
            && let Some((at, cached)) = guard.as_ref()
            && at.elapsed() < EXTERNAL_PLAYERS_TTL
        {
            return cached.clone();
        }
        let detected = external::detect_external_players();
        if let Ok(mut guard) = self.external_players_cache.lock() {
            *guard = Some((Instant::now(), detected.clone()));
        }
        detected
    }

    /// Launches `media` directly in a locally installed external player (VLC / mpv).
    pub fn launch_external_player(
        &self,
        device: &CastDevice,
        media: &CastMedia,
    ) -> Result<(), CastError> {
        let allowed = self.resolve_allowed_external(device)?;
        let _child = external::launch_player(&allowed, media)?;
        Ok(())
    }
}

#[async_trait]
impl CastController for PhoenixCastManager {
    async fn discover(&self, timeout: Duration) -> Result<Vec<CastDevice>, CastError> {
        let dlna_fut = dlna::discover_dlna(&self.http, timeout);
        let cc_fut = chromecast::discover_chromecasts(timeout);

        let (dlna_res, cc_res) = tokio::join!(dlna_fut, cc_fut);

        let mut devices = Vec::new();
        match cc_res {
            Ok(list) => devices.extend(list),
            Err(e) => tracing::warn!(error = %e, "chromecast discovery failed"),
        }
        match dlna_res {
            Ok(list) => devices.extend(list),
            Err(e) => tracing::warn!(error = %e, "dlna discovery failed"),
        }
        Ok(devices)
    }

    async fn play(
        &self,
        device: &CastDevice,
        media: &CastMedia,
    ) -> Result<CastSessionInfo, CastError> {
        let backend = match device.kind {
            CastDeviceKind::Dlna => {
                dlna::play(&self.http, &device.address, media).await?;
                ActiveBackend::Dlna {
                    control_url: device.address.clone(),
                }
            }
            CastDeviceKind::Chromecast => {
                let (host, port) = parse_host_port(&device.address)?;
                if let Ok(ip) = host.parse::<std::net::IpAddr>() {
                    if !dlna::is_safe_lan_ip(ip) {
                        return Err(CastError::Protocol(
                            "refusing non-LAN Chromecast address".into(),
                        ));
                    }
                } else if host.eq_ignore_ascii_case("localhost")
                    || host.to_ascii_lowercase().ends_with(".localhost")
                {
                    return Err(CastError::Protocol(
                        "refusing loopback Chromecast address".into(),
                    ));
                }
                let cc = chromecast::play(host.clone(), port, media.clone()).await?;
                ActiveBackend::Chromecast {
                    host,
                    port,
                    session_id: cc.session_id,
                    transport_id: cc.transport_id,
                    media_session_id: cc.media_session_id,
                }
            }
            CastDeviceKind::ExternalPlayer => {
                let allowed = self.resolve_allowed_external(device)?;
                let launched = external::launch_player(&allowed, media)?;
                let child = Arc::new(Mutex::new(launched.child));
                let active_ref = self.active.clone();
                let ended_ref = self.last_ended_external.clone();
                let http_ref = self.http.clone();
                let control = launched.control;
                let child_ref = child.clone();
                tokio::spawn(async move {
                    poll_external_player_loop(http_ref, active_ref, ended_ref, child_ref, control)
                        .await;
                });
                ActiveBackend::External { child }
            }
        };

        if let Ok(mut ended) = self.last_ended_external.lock() {
            *ended = None;
        }
        let info = CastSessionInfo {
            device: device.clone(),
            media_url: media.url.clone(),
            title: media.title.clone(),
            playing: true,
            position_secs: media.start_position_secs,
            duration_secs: None,
        };
        let session = NEXT_SESSION_ID.fetch_add(1, Ordering::Relaxed);
        let polls_device = !matches!(backend, ActiveBackend::External { .. });
        let pending_start = match backend {
            ActiveBackend::Dlna { .. } => media.start_position_secs.filter(|s| *s > 0),
            _ => None,
        };
        if let Ok(mut guard) = self.active.lock() {
            *guard = Some(ActiveState {
                info: info.clone(),
                backend,
                session,
                commands: 0,
                pending_start,
            });
        }
        if polls_device {
            tokio::spawn(poll_device_loop(
                self.http.clone(),
                self.active.clone(),
                session,
            ));
        }
        Ok(info)
    }

    async fn pause(&self) -> Result<(), CastError> {
        let state = self.current()?;
        match state.backend {
            ActiveBackend::Dlna { control_url } => {
                dlna::pause(&self.http, &control_url).await?;
            }
            ActiveBackend::Chromecast {
                host,
                port,
                transport_id,
                media_session_id,
                ..
            } => {
                chromecast::pause(host, port, transport_id, media_session_id).await?;
            }
            ActiveBackend::External { .. } => {
                return Err(CastError::NotSupported(
                    "external players are controlled in their own window".into(),
                ));
            }
        }
        self.set_playing(false);
        Ok(())
    }

    async fn resume(&self) -> Result<(), CastError> {
        let state = self.current()?;
        match state.backend {
            ActiveBackend::Dlna { control_url } => {
                dlna::resume(&self.http, &control_url).await?;
            }
            ActiveBackend::Chromecast {
                host,
                port,
                transport_id,
                media_session_id,
                ..
            } => {
                chromecast::resume(host, port, transport_id, media_session_id).await?;
            }
            ActiveBackend::External { .. } => {
                return Err(CastError::NotSupported(
                    "external players are controlled in their own window".into(),
                ));
            }
        }
        self.set_playing(true);
        Ok(())
    }

    async fn seek(&self, position_secs: f32) -> Result<(), CastError> {
        let state = self.current()?;
        match state.backend {
            ActiveBackend::Dlna { control_url } => {
                dlna::seek(&self.http, &control_url, position_secs).await?;
            }
            ActiveBackend::Chromecast {
                host,
                port,
                transport_id,
                media_session_id,
                ..
            } => {
                chromecast::seek(host, port, transport_id, media_session_id, position_secs).await?;
            }
            ActiveBackend::External { .. } => {
                return Err(CastError::NotSupported(
                    "external players are controlled in their own window".into(),
                ));
            }
        }
        self.set_position(position_secs);
        Ok(())
    }

    async fn stop(&self) -> Result<(), CastError> {
        let state = {
            let mut guard = self
                .active
                .lock()
                .map_err(|_| CastError::Protocol("cast lock poisoned".into()))?;
            guard.take()
        };
        let Some(state) = state else {
            return Ok(());
        };
        match state.backend {
            ActiveBackend::Dlna { control_url } => {
                let _ = dlna::stop(&self.http, &control_url).await;
            }
            ActiveBackend::Chromecast {
                host,
                port,
                session_id,
                ..
            } => {
                let _ = chromecast::stop(host, port, session_id).await;
            }
            ActiveBackend::External { child } => {
                if let Ok(mut c) = child.lock()
                    && matches!(c.try_wait(), Ok(None))
                {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
        }
        Ok(())
    }

    fn active_session(&self) -> Option<CastSessionInfo> {
        let mut guard = self.active.lock().ok()?;
        let exited = match guard.as_ref().map(|s| &s.backend) {
            Some(ActiveBackend::External { child }) => child
                .lock()
                .ok()
                .and_then(|mut c| c.try_wait().ok())
                .is_some_and(|status| status.is_some()),
            _ => false,
        };
        if exited {
            if let Some(st) = guard.take()
                && let Ok(mut ended) = self.last_ended_external.lock()
            {
                *ended = Some(st.info);
            }
            return None;
        }
        guard.as_ref().map(|s| s.info.clone())
    }
}

fn parse_host_port(addr: &str) -> Result<(String, u16), CastError> {
    let (host, port_str) = addr
        .rsplit_once(':')
        .ok_or_else(|| CastError::Protocol(format!("invalid chromecast address: {addr}")))?;
    let port: u16 = port_str
        .parse()
        .map_err(|_| CastError::Protocol(format!("invalid chromecast port: {addr}")))?;
    Ok((host.to_owned(), port))
}

async fn poll_external_player_loop(
    http: reqwest::Client,
    active: Arc<Mutex<Option<ActiveState>>>,
    last_ended_external: Arc<Mutex<Option<CastSessionInfo>>>,
    child: Arc<Mutex<std::process::Child>>,
    control: external::ExternalControl,
) {
    // Poll quickly right after launch (350ms), then every 500ms so seeks and
    // short sessions are captured reliably before the user closes VLC/mpv.
    let mut delay = Duration::from_millis(350);
    loop {
        tokio::time::sleep(delay).await;
        delay = Duration::from_millis(500);
        let exited = child
            .lock()
            .ok()
            .and_then(|mut c| c.try_wait().ok())
            .is_some_and(|s| s.is_some());
        if exited {
            if let Ok(mut guard) = active.lock()
                && let Some(st) = guard.as_ref()
                && let ActiveBackend::External { child: cur } = &st.backend
                && Arc::ptr_eq(cur, &child)
                && let Some(st) = guard.take()
                && let Ok(mut ended) = last_ended_external.lock()
            {
                *ended = Some(st.info);
            }
            break;
        }
        let still_active = active
            .lock()
            .ok()
            .and_then(|g| {
                g.as_ref().map(|st| match &st.backend {
                    ActiveBackend::External { child: cur } => Arc::ptr_eq(cur, &child),
                    _ => false,
                })
            })
            .unwrap_or(false);
        if !still_active {
            break;
        }
        if let Some(status) = external::poll_status(&http, &control).await
            && let Ok(mut guard) = active.lock()
            && let Some(st) = guard.as_mut()
            && let ActiveBackend::External { child: cur } = &st.backend
            && Arc::ptr_eq(cur, &child)
        {
            apply_external_status(&mut st.info, status);
        }
    }
}

/// Asks the TV of cast `session` every [`DEVICE_POLL_INTERVAL`] where it has
/// got to, until that session ends or is replaced.
async fn poll_device_loop(
    http: reqwest::Client,
    active: Arc<Mutex<Option<ActiveState>>>,
    session: u64,
) {
    let mut failures = 0u32;
    loop {
        tokio::time::sleep(DEVICE_POLL_INTERVAL).await;
        let Some((backend, commands)) = active.lock().ok().and_then(|guard| {
            guard
                .as_ref()
                .filter(|st| st.session == session)
                .map(|st| (st.backend.clone(), st.commands))
        }) else {
            break;
        };
        let result = match &backend {
            ActiveBackend::Dlna { control_url } => dlna::status(&http, control_url).await,
            ActiveBackend::Chromecast {
                host,
                port,
                transport_id,
                media_session_id,
                ..
            } => {
                chromecast::status(host.clone(), *port, transport_id.clone(), *media_session_id)
                    .await
            }
            ActiveBackend::External { .. } => break,
        };
        match result {
            Ok(status) => {
                failures = 0;
                let mut start_at = None;
                if let Ok(mut guard) = active.lock()
                    && let Some(st) = guard.as_mut()
                    && st.session == session
                    && st.commands == commands
                {
                    if matches!(status.state, DeviceState::Playing | DeviceState::Paused) {
                        start_at = st.pending_start.take();
                    }
                    if start_at.is_none() {
                        apply_device_status(&mut st.info, status);
                    }
                }
                if let (Some(start), ActiveBackend::Dlna { control_url }) = (start_at, &backend) {
                    match dlna::seek(&http, control_url, start as f32).await {
                        Ok(()) => {
                            if let Ok(mut guard) = active.lock()
                                && let Some(st) = guard.as_mut()
                                && st.session == session
                                && st.commands == commands
                            {
                                st.info.position_secs = Some(start);
                                st.info.duration_secs =
                                    status.duration_secs.or(st.info.duration_secs);
                                st.info.playing = status.state == DeviceState::Playing;
                            }
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "TV refused the seek to the resume point");
                        }
                    }
                }
            }
            Err(e) => {
                failures += 1;
                // Once per outage, not every two seconds.
                if failures == 3 {
                    tracing::warn!(error = %e, "cast device stopped answering status polls");
                }
            }
        }
    }
}

/// Folds one TV status report into the session snapshot.
fn apply_device_status(info: &mut CastSessionInfo, status: DevicePlaybackStatus) {
    if let Some(duration) = status.duration_secs {
        info.duration_secs = Some(duration);
    }
    match status.state {
        DeviceState::Playing | DeviceState::Paused => {
            info.playing = status.state == DeviceState::Playing;
            if let Some(pos) = status.position_secs {
                info.position_secs = Some(pos);
            }
        }
        // Positions read 0 while a TV loads or seeks: keep the last good one.
        DeviceState::Loading => {}
        DeviceState::Stopped => {
            info.playing = false;
            let near_end = matches!(
                (info.position_secs, info.duration_secs),
                (Some(pos), Some(dur)) if dur > 0 && pos.saturating_mul(100) >= dur.saturating_mul(90)
            );
            // Played to the end: record it, so it counts as watched.
            if (status.finished || near_end)
                && let Some(dur) = info.duration_secs
            {
                info.position_secs = Some(dur);
            }
        }
        DeviceState::Unknown => {
            if let Some(pos) = status.position_secs.filter(|p| *p > 0) {
                info.position_secs = Some(pos);
            }
        }
    }
}

fn apply_external_status(info: &mut CastSessionInfo, status: external::ExternalPlaybackStatus) {
    info.playing = status.playing;
    if status.duration_secs > 0 {
        info.duration_secs = Some(status.duration_secs);
        if !status.stopped {
            info.position_secs = Some(status.position_secs);
        }
    } else if !status.stopped && status.position_secs > 0 {
        // Some streams report length=0 while playing; still record live position.
        info.position_secs = Some(status.position_secs);
    } else if status.stopped
        && let (Some(prev_pos), Some(prev_dur)) = (info.position_secs, info.duration_secs)
        && prev_dur > 0
        && prev_pos.saturating_mul(100) >= prev_dur.saturating_mul(90)
    {
        // VLC reports time=0/length=0 on EOF; preserve completion so Continue Watching marks watched.
        info.position_secs = Some(prev_dur);
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn sample_external_info() -> CastSessionInfo {
        CastSessionInfo {
            device: CastDevice {
                id: "external:vlc".into(),
                name: "VLC Media Player".into(),
                kind: CastDeviceKind::ExternalPlayer,
                address: "vlc".into(),
                model: Some("External Player".into()),
            },
            media_url: "http://127.0.0.1:9999/stream/0/0".into(),
            title: "Test Movie".into(),
            playing: true,
            position_secs: None,
            duration_secs: None,
        }
    }

    fn status(state: DeviceState, pos: Option<u64>, dur: Option<u64>) -> DevicePlaybackStatus {
        DevicePlaybackStatus {
            state,
            position_secs: pos,
            duration_secs: dur,
            finished: false,
        }
    }

    #[test]
    fn tv_status_tracks_position_and_keeps_it_through_loading() {
        let mut info = sample_external_info();
        info.position_secs = Some(600); // cast resumed from 10:00
        apply_device_status(&mut info, status(DeviceState::Loading, Some(0), None));
        assert_eq!(info.position_secs, Some(600), "a loading TV reads 0:00");
        apply_device_status(
            &mut info,
            status(DeviceState::Playing, Some(1830), Some(5400)),
        );
        assert_eq!(
            (info.position_secs, info.duration_secs),
            (Some(1830), Some(5400))
        );
        assert!(info.playing);
        apply_device_status(&mut info, status(DeviceState::Paused, Some(1832), None));
        assert_eq!(info.position_secs, Some(1832));
        assert_eq!(
            info.duration_secs,
            Some(5400),
            "kept when a report lacks it"
        );
        assert!(!info.playing);
        apply_device_status(&mut info, status(DeviceState::Unknown, Some(0), None));
        assert_eq!(info.position_secs, Some(1832));
    }

    #[test]
    fn tv_that_stops_at_the_end_counts_as_watched() {
        let mut info = sample_external_info();
        apply_device_status(
            &mut info,
            status(DeviceState::Playing, Some(5290), Some(5400)),
        );
        // DLNA renderers stop and reset RelTime to 0 at the end.
        apply_device_status(&mut info, status(DeviceState::Stopped, Some(0), None));
        assert_eq!(info.position_secs, Some(5400));
        assert!(!info.playing);

        // Stopped half-way: the position stays where it was.
        let mut info = sample_external_info();
        apply_device_status(
            &mut info,
            status(DeviceState::Playing, Some(2000), Some(5400)),
        );
        apply_device_status(&mut info, status(DeviceState::Stopped, None, None));
        assert_eq!(info.position_secs, Some(2000));

        // A Chromecast says so outright.
        let mut info = sample_external_info();
        apply_device_status(
            &mut info,
            status(DeviceState::Playing, Some(1000), Some(5400)),
        );
        apply_device_status(
            &mut info,
            DevicePlaybackStatus {
                finished: true,
                ..status(DeviceState::Stopped, None, None)
            },
        );
        assert_eq!(info.position_secs, Some(5400));
    }

    /// A DLNA renderer that loads for a moment, then plays in real time.
    #[derive(Default)]
    struct FakeRenderer {
        actions: Vec<String>,
        polls: u32,
        position: u64,
    }

    async fn serve_fake_renderer(listener: tokio::net::TcpListener, tv: Arc<Mutex<FakeRenderer>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut sock, _)) = listener.accept().await {
            let tv = tv.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                // Read headers + body (the envelopes are small).
                loop {
                    let Ok(n) = sock.read(&mut chunk).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf);
                    if let Some(head_end) = text.find("\r\n\r\n") {
                        let len = text[..head_end]
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                        if buf.len() >= head_end + 4 + len {
                            break;
                        }
                    }
                }
                let text = String::from_utf8_lossy(&buf).to_string();
                let action = text
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("soapaction"))
                    .and_then(|l| l.rsplit('#').next())
                    .map(|a| a.trim().trim_end_matches('"').to_owned())
                    .unwrap_or_default();
                let body = {
                    let mut tv = tv.lock().expect("tv");
                    tv.actions.push(action.clone());
                    match action.as_str() {
                        "Seek" => {
                            let target = dlna::extract_xml_tag(&text, "Target").unwrap_or_default();
                            tv.position = dlna::parse_rel_time(&target).unwrap_or(0);
                            String::new()
                        }
                        "GetTransportInfo" => {
                            tv.polls += 1;
                            // Loading on the first poll, playing after.
                            let state = if tv.polls == 1 {
                                "TRANSITIONING"
                            } else {
                                "PLAYING"
                            };
                            if tv.polls > 2 {
                                tv.position += 2;
                            }
                            format!("<CurrentTransportState>{state}</CurrentTransportState>")
                        }
                        "GetPositionInfo" => format!(
                            "<TrackDuration>1:30:00</TrackDuration><RelTime>{}</RelTime>",
                            dlna::format_rel_time(tv.position as f32)
                        ),
                        _ => String::new(),
                    }
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    }

    /// This machine's private LAN address (DLNA control URLs must be on the LAN).
    fn lan_ipv4() -> Option<std::net::IpAddr> {
        let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        sock.connect("10.255.255.255:9").ok()?;
        let ip = sock.local_addr().ok()?.ip();
        dlna::is_safe_lan_ip(ip).then_some(ip)
    }

    #[tokio::test]
    #[ignore = "binds a fake TV on this machine's LAN address and waits ~9 s"]
    async fn dlna_cast_starts_at_the_resume_point_and_reports_the_tv_position() {
        let ip = lan_ipv4().expect("needs a private LAN IPv4 address");
        let listener = tokio::net::TcpListener::bind((ip, 0)).await.expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let tv = Arc::new(Mutex::new(FakeRenderer::default()));
        tokio::spawn(serve_fake_renderer(listener, tv.clone()));

        let manager = PhoenixCastManager::new().expect("manager");
        let device = CastDevice {
            id: "dlna:test".into(),
            name: "Test TV".into(),
            kind: CastDeviceKind::Dlna,
            address: format!("http://{ip}:{port}/upnp/control/avtransport"),
            model: None,
        };
        let media = CastMedia {
            url: format!("http://{ip}:5000/stream/0/0"),
            title: "Sintel".into(),
            content_type: "video/mp4".into(),
            poster_url: None,
            subtitle_url: None,
            subtitle_path: None,
            start_position_secs: Some(600),
        };
        let started = manager.play(&device, &media).await.expect("play");
        assert_eq!(started.position_secs, Some(600));

        // Poll 1 (2 s): loading, no seek yet. Poll 2 (4 s): playing, so it seeks to 10:00.
        tokio::time::sleep(Duration::from_millis(4600)).await;
        {
            let tv = tv.lock().expect("tv");
            assert_eq!(
                tv.actions.iter().filter(|a| *a == "Seek").count(),
                1,
                "{:?}",
                tv.actions
            );
            assert!(tv.position >= 600, "TV sought to the resume point");
        }
        // Polls 3 and 4: the TV moves on and the session follows it.
        tokio::time::sleep(Duration::from_millis(4000)).await;
        let live = manager.active_session().expect("session");
        assert!(live.playing);
        assert_eq!(live.duration_secs, Some(5400));
        assert!(
            matches!(live.position_secs, Some(p) if (602..=606).contains(&p)),
            "{live:?}"
        );

        // A user seek shows at once, before the next poll.
        manager.seek(1800.0).await.expect("seek");
        assert_eq!(
            manager.active_session().expect("session").position_secs,
            Some(1800)
        );
        manager.stop().await.expect("stop");
    }

    #[test]
    fn apply_external_status_preserves_progress_on_vlc_eof_stop() {
        let mut info = sample_external_info();
        apply_external_status(
            &mut info,
            external::ExternalPlaybackStatus {
                position_secs: 920,
                duration_secs: 1000,
                playing: true,
                stopped: false,
            },
        );
        assert_eq!(info.position_secs, Some(920));
        assert_eq!(info.duration_secs, Some(1000));
        assert!(info.playing);

        // VLC reports time=0/length=0 after EOF; must NOT wipe saved progress and should snap to duration.
        apply_external_status(
            &mut info,
            external::ExternalPlaybackStatus {
                position_secs: 0,
                duration_secs: 0,
                playing: false,
                stopped: true,
            },
        );
        assert_eq!(info.position_secs, Some(1000));
        assert_eq!(info.duration_secs, Some(1000));
        assert!(!info.playing);
    }

    #[test]
    fn external_player_session_clears_when_process_exits() {
        let manager = PhoenixCastManager::new().expect("manager");
        #[cfg(target_os = "windows")]
        let child = std::process::Command::new("cmd")
            .args(["/C", "exit 0"])
            .spawn()
            .expect("spawn cmd");
        #[cfg(not(target_os = "windows"))]
        let child = std::process::Command::new("true")
            .spawn()
            .expect("spawn true");

        let child = Arc::new(Mutex::new(child));
        let mut info = sample_external_info();
        info.position_secs = Some(142);
        info.duration_secs = Some(5400);
        *manager.active.lock().expect("lock") = Some(ActiveState {
            info,
            backend: ActiveBackend::External {
                child: child.clone(),
            },
            session: 0,
            commands: 0,
            pending_start: None,
        });

        // Wait up to 2s for the short-lived process to finish; active_session() must clear it
        // while preserving the final polled snapshot in take_last_ended_external().
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while manager.active_session().is_some() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            manager.active_session().is_none(),
            "session should clear automatically once external player exits"
        );
        let ended = manager
            .take_last_ended_external()
            .expect("final external snapshot must be preserved on exit");
        assert_eq!(ended.position_secs, Some(142));
        assert_eq!(ended.duration_secs, Some(5400));
        assert!(manager.take_last_ended_external().is_none());
    }

    #[test]
    fn rejects_arbitrary_external_player_binary_path() {
        let manager = PhoenixCastManager::new().expect("manager");
        let rogue = CastDevice {
            id: "external:evil".into(),
            name: "Evil".into(),
            kind: CastDeviceKind::ExternalPlayer,
            address: "cmd.exe".into(),
            model: None,
        };
        let media = CastMedia {
            url: "http://127.0.0.1:9999/s/tok/stream/0/0".into(),
            title: "Test".into(),
            content_type: "video/mp4".into(),
            poster_url: None,
            subtitle_url: None,
            subtitle_path: None,
            start_position_secs: None,
        };
        assert!(manager.launch_external_player(&rogue, &media).is_err());
    }

    #[tokio::test]
    #[ignore = "launches real local VLC against PHOENIX_TEST_URL"]
    async fn vlc_live_http_tracking() {
        let url = std::env::var("PHOENIX_TEST_URL").expect("set PHOENIX_TEST_URL");
        let manager = PhoenixCastManager::new().expect("manager");
        let vlc = manager
            .list_external_players()
            .into_iter()
            .find(|d| d.id == "external:vlc")
            .expect("VLC installed");
        let initial = manager
            .play(
                &vlc,
                &CastMedia {
                    url,
                    title: "Live VLC Test".into(),
                    content_type: "video/x-matroska".into(),
                    poster_url: None,
                    subtitle_url: None,
                    subtitle_path: None,
                    start_position_secs: Some(30),
                },
            )
            .await
            .expect("play");
        println!(
            "initial: pos={:?} dur={:?} playing={}",
            initial.position_secs, initial.duration_secs, initial.playing
        );
        let mut saw_duration = false;
        for i in 0..10 {
            tokio::time::sleep(Duration::from_millis(600)).await;
            if let Some(s) = manager.active_session() {
                println!(
                    "tick {i}: pos={:?} dur={:?} playing={}",
                    s.position_secs, s.duration_secs, s.playing
                );
                if s.duration_secs.unwrap_or(0) > 0 {
                    saw_duration = true;
                }
            } else {
                println!("tick {i}: session=None");
            }
        }
        let _ = manager.stop().await;
        assert!(saw_duration, "expected live VLC duration_secs > 0");
    }
}
