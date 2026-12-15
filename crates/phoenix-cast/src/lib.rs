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
mod memory;
mod sweep;

use async_trait::async_trait;
use phoenix_transcode::plan::{first_level, next_level, plan as conversion_plan};
use phoenix_transcode::{DeviceProfile, JobId, Level, MediaInfo, Transcoder};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::path::PathBuf;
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
    /// The device refused the media (format it can't play).
    #[error("the device can't play this video: {0}")]
    Unplayable(String),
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Language of the subtitle (ISO 639 code), shown in the device's subtitle menu.
    #[serde(default)]
    pub subtitle_language: Option<String>,
    /// Optional start/resume timestamp in seconds (passed to VLC/mpv on launch).
    #[serde(default)]
    pub start_position_secs: Option<u64>,
    /// Where this machine reads the media from (loopback stream URL), for probing and
    /// converting it; `None` = `url`.
    #[serde(default)]
    pub source_url: Option<String>,
    /// Length in seconds, when known (told to devices that can't find it themselves).
    #[serde(default)]
    pub duration_secs: Option<u64>,
    /// An HLS stream (`url`) whose segments are fragmented MP4, not MPEG-TS (a converted
    /// stream copying HEVC to a Chromecast).
    #[serde(default)]
    pub hls_fmp4: bool,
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
    /// The device gets a converted copy (ADR 0021): seeking reloads the stream.
    #[serde(default)]
    pub converting: bool,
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
    /// The device says it could not play the media.
    pub failed: bool,
}

/// How often a TV is asked where it has got to.
const DEVICE_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// How long a cast waits for ffprobe before casting the original as it is.
const PROBE_WAIT: Duration = Duration::from_secs(20);

/// A device that reports "stopped" this long after a load, without ever playing,
/// could not play the stream.
const FAILURE_GRACE: Duration = Duration::from_secs(5);

/// Pause before loading again on a device that dropped the connection mid-load.
const LOAD_RETRY_WAIT: Duration = Duration::from_millis(1500);

/// How long a DLNA TV gets to ask the conversion for the time it was told to seek to.
const TIME_SEEK_WAIT: Duration = Duration::from_secs(5);

/// DLNA time seeks that went unanswered in a row before a cast stops trying them and
/// only reloads.
const TIME_SEEK_TRIES: u8 = 2;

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

/// A network cast that may be converted (ADR 0021): what is known about the file and
/// how far down the Direct → Remux → Full ladder it is.
#[derive(Debug, Clone)]
struct Conversion {
    transcoder: Arc<Transcoder>,
    profile: DeviceProfile,
    info: Option<MediaInfo>,
    level: Level,
    job: Option<JobId>,
    /// Where in the film the converted stream starts; the device counts from 0 there.
    /// Always 0 for a whole-film conversion; before [`Conversion::media`], where the
    /// next load should begin.
    offset: u64,
    /// Where in the film the current load began.
    load_start: u64,
    /// The device gets the whole film and seeks in it by itself
    /// ([`phoenix_transcode::Plan::whole_film`]).
    whole_film: bool,
    /// This machine's address on the device's network.
    host: IpAddr,
    /// URL this machine reads the original from.
    source: String,
    subtitle_vtt: Option<String>,
    /// The media as the caller asked for it.
    original: CastMedia,
    /// When the current load was sent (failure detection).
    loaded_at: Instant,
    ever_played: bool,
    stopped_polls: u32,
    /// DLNA time seeks in a row the TV didn't make (see [`TIME_SEEK_TRIES`]).
    time_seek_misses: u8,
    /// The device, for [`memory::DeviceMemory`].
    device_id: String,
    /// The step the cast started at; playing further down the ladder is remembered.
    planned: Level,
    /// What this cast needed is already remembered.
    remembered: bool,
}

impl Conversion {
    fn converting(&self) -> bool {
        self.level != Level::Direct
    }

    /// A seek restarts the conversion at the new time and reloads the device (a
    /// conversion that starts where the device begins: not a whole film).
    fn seeks_by_reload(&self) -> bool {
        self.converting() && !self.whole_film
    }

    /// Length of the whole film, from the probe.
    fn total_secs(&self) -> Option<u64> {
        self.info
            .as_ref()
            .and_then(|i| i.duration_secs)
            .map(|d| d.round() as u64)
    }

    /// The media to load on the device at the current level and offset.
    async fn media(&mut self) -> Result<CastMedia, CastError> {
        let Some(plan) = conversion_plan(self.level, self.info.as_ref(), &self.profile) else {
            return Ok(self.original.clone());
        };
        let target = plan.target;
        let hls_fmp4 = plan.hls_fmp4();
        let whole_film = plan.whole_film();
        let job = match self.job {
            Some(job) => job,
            None => {
                let job = self
                    .transcoder
                    .register(self.source.clone(), plan, self.subtitle_vtt.clone())
                    .await
                    .map_err(|e| CastError::Protocol(format!("conversion: {e}")))?;
                self.job = Some(job);
                job
            }
        };
        // A whole film starts at 0 and the device is told where to begin (the URL's
        // start only says where to begin converting); otherwise the stream starts there.
        let start = self.offset;
        self.load_start = start;
        self.whole_film = whole_film;
        if whole_film {
            self.offset = 0;
        }
        let url = self
            .transcoder
            .stream_url(job, start, self.host)
            .await
            .map_err(|e| CastError::Protocol(format!("conversion: {e}")))?;
        // The subtitle, shifted to match the converted stream's start.
        let subtitle_url = self
            .transcoder
            .subtitle_url(job, self.offset, self.host)
            .await;
        Ok(CastMedia {
            url,
            content_type: target.content_type().into(),
            hls_fmp4,
            subtitle_url,
            start_position_secs: (whole_film && start > 0).then_some(start),
            source_url: None,
            duration_secs: self.total_secs().map(|t| t.saturating_sub(self.offset)),
            ..self.original.clone()
        })
    }

    /// Moves one step down the ladder; `false` when there is nowhere left to go.
    fn escalate(&mut self) -> bool {
        let Some(next) = next_level(self.level, self.info.as_ref(), &self.profile) else {
            return false;
        };
        self.release();
        self.offset = if self.level == Level::Direct {
            self.original.start_position_secs.unwrap_or(0)
        } else {
            self.load_start
        };
        self.level = next;
        true
    }

    /// Starts watching a fresh load for failure.
    fn watch_load(&mut self) {
        self.loaded_at = Instant::now();
        self.ever_played = false;
        self.stopped_polls = 0;
    }

    /// Stops the running conversion and forgets it.
    fn release(&mut self) {
        if let Some(job) = self.job.take() {
            self.transcoder.release(job);
        }
    }
}

/// This machine's address on the route to `target` (the URL a TV can reach us at).
fn local_ip_towards(target: IpAddr) -> Option<IpAddr> {
    let sock = std::net::UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    sock.connect((target, 9)).ok()?;
    let ip = sock.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

/// `media` with `?sub=<token>` on its URL when its subtitle is served by the same torrent
/// stream server (`.../subtitle/<token>.vtt`): that server then answers a Samsung TV's
/// `getCaptionInfo.sec` with the subtitle's address.
fn with_caption_query(media: &CastMedia) -> CastMedia {
    let mut out = media.clone();
    let (Some(sub), Ok(mut video)) = (
        media
            .subtitle_url
            .as_deref()
            .and_then(|u| url::Url::parse(u).ok()),
        url::Url::parse(&media.url),
    ) else {
        return out;
    };
    let token = sub
        .path()
        .rsplit_once("/subtitle/")
        .and_then(|(_, file)| file.strip_suffix(".vtt"))
        .filter(|t| !t.is_empty() && !t.contains('/'));
    if let Some(token) = token
        && sub.origin() == video.origin()
    {
        video.query_pairs_mut().append_pair("sub", token);
        out.url = video.into();
    }
    out
}

/// The device's IP address, from its control URL (DLNA) or `host:port` (Chromecast).
fn device_ip(device: &CastDevice) -> Option<IpAddr> {
    match device.kind {
        CastDeviceKind::Dlna => url::Url::parse(&device.address)
            .ok()?
            .host_str()?
            .trim_matches(['[', ']'])
            .parse()
            .ok(),
        CastDeviceKind::Chromecast => parse_host_port(&device.address).ok()?.0.parse().ok(),
        CastDeviceKind::ExternalPlayer => None,
    }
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
    /// Network casts while FFmpeg is available: conversion state and failure watch.
    conversion: Option<Conversion>,
    /// The media as the caller asked for it (reloaded when the subtitle changes).
    media: CastMedia,
    /// The device has played this cast (a later `Stopped` is not a load still starting).
    ever_played: bool,
    /// The device stopped after playing (finished, stopped or closed on the TV): play
    /// and seek load the video there again instead of commanding media that is gone.
    device_stopped: bool,
    last_contact: Instant,
    estimates_position: bool,
    /// `Stopped` reports in a row since it last played: one can be a blip (some TVs
    /// say STOPPED around a jump), so only the second marks the device stopped.
    stopped_polls: u32,
}

impl ActiveState {
    /// The device was told to load the cast again: watch it start afresh.
    fn reloaded(&mut self) {
        self.last_contact = Instant::now();
        self.estimates_position = false;
        self.ever_played = false;
        self.device_stopped = false;
        self.stopped_polls = 0;
    }

    fn snapshot(&self) -> CastSessionInfo {
        let mut info = self.info.clone();
        if !matches!(self.backend, ActiveBackend::External { .. }) {
            if self.last_contact.elapsed() >= Duration::from_secs(10) {
                info.playing = false;
            }
            if self.estimates_position {
                info.position_secs = None;
            }
        }
        info
    }

    /// Folds one device report into the cast. `commands` is the command count when
    /// the poll began: a report from before a later command is dropped, media session
    /// id included. Returns the resume point a DLNA TV still has to be sought to.
    fn fold_poll(
        &mut self,
        commands: u64,
        status: DevicePlaybackStatus,
        media_session: Option<i32>,
    ) -> Option<u64> {
        if self.commands != commands {
            return None;
        }
        if let (
            Some(id),
            ActiveBackend::Chromecast {
                media_session_id, ..
            },
        ) = (media_session, &mut self.backend)
        {
            *media_session_id = id;
        }
        if matches!(
            status.state,
            DeviceState::Playing | DeviceState::Paused | DeviceState::Stopped
        ) || (status.state == DeviceState::Unknown && status.position_secs.is_some())
        {
            self.last_contact = Instant::now();
            self.estimates_position =
                status.state != DeviceState::Stopped && status.position_secs.is_none();
        }
        let mut start_at = None;
        match status.state {
            DeviceState::Playing | DeviceState::Paused => {
                start_at = self.pending_start.take();
                self.ever_played = true;
                self.device_stopped = false;
                self.stopped_polls = 0;
            }
            DeviceState::Stopped if self.ever_played => {
                self.stopped_polls += 1;
                if self.stopped_polls >= 2 {
                    self.device_stopped = true;
                }
            }
            _ => self.stopped_polls = 0,
        }
        if start_at.is_none() {
            apply_device_status(&mut self.info, status);
        }
        start_at
    }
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
    /// Converts what a device can't play (ADR 0021); `None` = originals only.
    converter: Arc<Mutex<Option<Arc<Transcoder>>>>,
    /// One pause/resume/seek/subtitle change at a time: two at once (quick ±10 s presses)
    /// made two loads race on the device ("Load cancelled by another request") and could
    /// store the older load's ids last.
    commands: Arc<tokio::sync::Mutex<()>>,
    /// What each device needed before, so a cast starts at the step that plays.
    memory: Arc<Mutex<memory::DeviceMemory>>,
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
            converter: Arc::new(Mutex::new(None)),
            commands: Arc::new(tokio::sync::Mutex::new(())),
            memory: Arc::new(Mutex::new(memory::DeviceMemory::default())),
        })
    }

    /// Keeps what each device turned out to need in `path` (JSON), across app runs:
    /// a kind of file that only played converted on a device starts converted there.
    pub fn remember_devices_in(&self, path: PathBuf) {
        if let Ok(mut guard) = self.memory.lock() {
            *guard = memory::DeviceMemory::open(path);
        }
    }

    /// Turns on conversion for casts a device can't play (ADR 0021); `None` turns it off.
    pub fn set_converter(&self, transcoder: Option<Arc<Transcoder>>) {
        if let Ok(mut guard) = self.converter.lock() {
            *guard = transcoder;
        }
    }

    fn converter(&self) -> Option<Arc<Transcoder>> {
        self.converter.lock().ok()?.clone()
    }

    /// Probes the file and picks the first ladder step for `device`; `None` when there
    /// is no FFmpeg or no way to tell the device where to fetch a conversion.
    async fn prepare_conversion(
        &self,
        device: &CastDevice,
        media: &CastMedia,
    ) -> Option<Conversion> {
        let transcoder = self.converter()?;
        let profile = match device.kind {
            CastDeviceKind::Dlna => DeviceProfile::dlna(),
            CastDeviceKind::Chromecast => DeviceProfile::chromecast(device.model.as_deref()),
            CastDeviceKind::ExternalPlayer => return None,
        }
        .with_hevc_output(transcoder.hevc_output().await);
        let host = device_ip(device).and_then(local_ip_towards).or_else(|| {
            url::Url::parse(&media.url)
                .ok()?
                .host_str()?
                .parse::<IpAddr>()
                .ok()
                .filter(|ip| !ip.is_loopback())
        })?;
        let source = media
            .source_url
            .clone()
            .unwrap_or_else(|| media.url.clone());
        let info = match tokio::time::timeout(PROBE_WAIT, transcoder.probe(&source)).await {
            Ok(Ok(info)) => Some(info),
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "could not probe the video before casting");
                None
            }
            Err(_) => {
                tracing::warn!("probing the video took too long; casting it as it is");
                None
            }
        };
        let subtitle_vtt = match media.subtitle_url.as_deref() {
            Some(u) => self.fetch_text(u).await,
            None => None,
        };
        let planned = first_level(info.as_ref(), &profile);
        let learned = info
            .as_ref()
            .and_then(|i| self.memory.lock().ok()?.start_level(&device.id, i));
        let level = learned.map_or(planned, |l| l.max(planned));
        tracing::info!(?level, ?learned, model = ?device.model, "cast plan");
        Some(Conversion {
            transcoder,
            profile,
            info,
            level,
            job: None,
            offset: if level == Level::Direct {
                0
            } else {
                media.start_position_secs.unwrap_or(0)
            },
            load_start: media.start_position_secs.unwrap_or(0),
            whole_film: false,
            host,
            source,
            subtitle_vtt,
            original: media.clone(),
            loaded_at: Instant::now(),
            ever_played: false,
            stopped_polls: 0,
            time_seek_misses: 0,
            device_id: device.id.clone(),
            planned: level,
            remembered: false,
        })
    }

    /// Loads `media` on a TV or Chromecast; returns its control handle.
    async fn load_backend(
        &self,
        device: &CastDevice,
        media: &CastMedia,
    ) -> Result<ActiveBackend, CastError> {
        match device.kind {
            CastDeviceKind::Dlna => {
                dlna::play(&self.http, &device.address, &with_caption_query(media)).await?;
                Ok(ActiveBackend::Dlna {
                    control_url: device.address.clone(),
                })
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
                Ok(ActiveBackend::Chromecast {
                    host,
                    port,
                    session_id: cc.session_id,
                    transport_id: cc.transport_id,
                    media_session_id: cc.media_session_id,
                })
            }
            CastDeviceKind::ExternalPlayer => Err(CastError::NotSupported(
                "external players are launched, not loaded".into(),
            )),
        }
    }

    /// Loads the cast, moving down the conversion ladder while the device refuses it.
    /// A device that drops the connection mid-load gets the same step once more, then
    /// the next step: a TV hiccup or a receiver that chokes on the stream must not end
    /// the cast while there is something left to try.
    async fn load_with_ladder(
        &self,
        device: &CastDevice,
        media: &CastMedia,
        conversion: &mut Option<Conversion>,
    ) -> Result<ActiveBackend, CastError> {
        let mut retried = false;
        loop {
            let effective = match conversion.as_mut() {
                Some(c) => c.media().await?,
                None => media.clone(),
            };
            match self.load_backend(device, &effective).await {
                Ok(backend) => {
                    if let Some(c) = conversion.as_mut() {
                        c.watch_load();
                    }
                    return Ok(backend);
                }
                Err(CastError::Unplayable(msg))
                    if conversion.as_mut().is_some_and(Conversion::escalate) =>
                {
                    retried = false;
                    tracing::warn!(error = %msg, "device refused the video; trying a converted copy");
                }
                Err(e) if connection_lost(&e) && !retried => {
                    retried = true;
                    tracing::warn!(error = %e, "the device dropped the connection while loading; trying again");
                    tokio::time::sleep(LOAD_RETRY_WAIT).await;
                }
                Err(e)
                    if connection_lost(&e)
                        && conversion.as_mut().is_some_and(Conversion::escalate) =>
                {
                    retried = false;
                    tracing::warn!(error = %e, "the device dropped the connection again; trying the next step");
                }
                Err(e) => {
                    if let Some(c) = conversion.as_mut() {
                        c.release();
                    }
                    return Err(e);
                }
            }
        }
    }

    /// The device of cast `session` couldn't play what it got: cast the next step of
    /// the ladder. `false` when there is none or it failed too.
    async fn retry_converted(&self, session: u64) -> bool {
        let Some((device, conversion)) = self.active.lock().ok().and_then(|guard| {
            let st = guard.as_ref().filter(|st| st.session == session)?;
            Some((st.info.device.clone(), st.conversion.clone()?))
        }) else {
            return false;
        };
        let mut conversion = Some(conversion);
        if !conversion.as_mut().is_some_and(Conversion::escalate) {
            return false;
        }
        let original = conversion
            .as_ref()
            .map(|c| c.original.clone())
            .unwrap_or_default();
        tracing::warn!(
            level = ?conversion.as_ref().map(|c| c.level),
            "the device did not play the stream; casting a converted copy"
        );
        match self
            .load_with_ladder(&device, &original, &mut conversion)
            .await
        {
            Ok(backend) => {
                if let Ok(mut guard) = self.active.lock()
                    && let Some(st) = guard.as_mut()
                    && st.session == session
                {
                    let offset = conversion.as_ref().map_or(0, |c| c.load_start);
                    st.backend = backend;
                    st.info.converting = conversion.as_ref().is_some_and(Conversion::converting);
                    st.info.position_secs = Some(offset);
                    st.info.playing = true;
                    st.pending_start = None;
                    st.commands += 1;
                    st.reloaded();
                    st.conversion = conversion;
                    return true;
                }
                if let Some(c) = conversion.as_mut() {
                    c.release();
                }
                false
            }
            Err(e) => {
                tracing::warn!(error = %e, "the converted copy failed too");
                // Remember how far down the ladder this got, so the next failure report
                // moves on from there instead of trying the same step again.
                if let Ok(mut guard) = self.active.lock()
                    && let Some(st) = guard.as_mut()
                    && st.session == session
                    && let Some(c) = conversion
                {
                    st.conversion = Some(c);
                }
                false
            }
        }
    }

    /// Tells a DLNA TV to seek in a converted stream; `true` once the TV asked the
    /// conversion for that time ([`phoenix_transcode::Transcoder::time_seeks`]).
    async fn dlna_time_seek(
        &self,
        control_url: &str,
        conversion: &Conversion,
        position_secs: f32,
    ) -> bool {
        let Some(job) = conversion.job else {
            return false;
        };
        let at = position_secs - conversion.offset as f32;
        let before = conversion.transcoder.time_seeks(job).map_or(0, |(n, _)| n);
        if let Err(e) = dlna::seek(&self.http, control_url, at).await {
            tracing::debug!(error = %e, "the TV refused a time seek");
            return false;
        }
        let deadline = Instant::now() + TIME_SEEK_WAIT;
        while Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if let Some((n, went)) = conversion.transcoder.time_seeks(job)
                && n > before
                && (went - f64::from(at)).abs() <= 10.0
            {
                return true;
            }
        }
        false
    }

    /// Seeks a converted stream: restart the conversion at `position_secs` and reload.
    async fn seek_converted(
        &self,
        state: ActiveState,
        mut conversion: Conversion,
        position_secs: f32,
    ) -> Result<(), CastError> {
        let mut target = position_secs.max(0.0).floor() as u64;
        if let Some(total) = conversion.total_secs() {
            target = target.min(total.saturating_sub(5));
        }
        conversion.offset = target;
        if let Some(job) = conversion.job {
            conversion.transcoder.stop_runs(job);
        }
        let media = conversion.media().await?;
        let backend = self.reload(state.backend, media).await?;
        if let Ok(mut guard) = self.active.lock()
            && let Some(st) = guard.as_mut()
            && st.session == state.session
        {
            st.backend = backend;
            st.conversion = Some(conversion);
            st.media = state.media;
            st.info.position_secs = Some(target);
            st.info.playing = true;
            st.commands += 1;
            st.pending_start = None;
            st.reloaded();
        }
        Ok(())
    }

    /// Loads `media` again on the device the cast is on (a new start or subtitle).
    async fn reload(
        &self,
        backend: ActiveBackend,
        media: CastMedia,
    ) -> Result<ActiveBackend, CastError> {
        Ok(match backend {
            ActiveBackend::Dlna { control_url } => {
                dlna::play(&self.http, &control_url, &with_caption_query(&media)).await?;
                ActiveBackend::Dlna { control_url }
            }
            ActiveBackend::Chromecast {
                host,
                port,
                session_id,
                transport_id,
                ..
            } => {
                let cc =
                    chromecast::reload(host.clone(), port, transport_id, session_id, media).await?;
                ActiveBackend::Chromecast {
                    host,
                    port,
                    session_id: cc.session_id,
                    transport_id: cc.transport_id,
                    media_session_id: cc.media_session_id,
                }
            }
            ActiveBackend::External { .. } => {
                return Err(CastError::NotSupported(
                    "external players are controlled in their own window".into(),
                ));
            }
        })
    }

    /// Shows another subtitle on the cast device (`subtitle_url` is WebVTT on the LAN,
    /// `None` turns subtitles off): the device reloads where it is.
    pub async fn set_subtitle(
        &self,
        subtitle_url: Option<String>,
        language: Option<String>,
    ) -> Result<(), CastError> {
        let _one_at_a_time = self.commands.lock().await;
        let mut state = self.current()?;
        if matches!(state.backend, ActiveBackend::External { .. }) {
            return Err(CastError::NotSupported(
                "external players are controlled in their own window".into(),
            ));
        }
        let position = state.info.position_secs.unwrap_or(0);
        state.media.subtitle_url = subtitle_url.clone();
        state.media.subtitle_language = language.clone();
        let mut conversion = state.conversion.clone();
        if let Some(c) = conversion.as_mut() {
            let vtt = match subtitle_url.as_deref() {
                Some(u) => self.fetch_text(u).await,
                None => None,
            };
            if let Some(job) = c.job {
                c.transcoder.set_subtitle(job, vtt.clone());
            }
            c.subtitle_vtt = vtt;
            c.original.subtitle_url = subtitle_url;
            c.original.subtitle_language = language;
        }
        state.conversion = conversion;
        self.restart_at(state, position).await
    }

    /// Loads the cast on its device again at `position` (a new subtitle, or the device
    /// stopped and the user plays or seeks).
    async fn restart_at(&self, state: ActiveState, position: u64) -> Result<(), CastError> {
        let mut conversion = state.conversion.clone();
        if let Some(c) = conversion.as_mut() {
            if c.converting() {
                let c = c.clone();
                return self.seek_converted(state, c, position as f32).await;
            }
            c.original.start_position_secs = Some(position);
        }
        let mut media = state.media.clone();
        media.start_position_secs = Some(position);
        let is_dlna = matches!(state.backend, ActiveBackend::Dlna { .. });
        let backend = self.reload(state.backend, media).await?;
        if let Some(c) = conversion.as_mut() {
            c.watch_load();
        }
        if let Ok(mut guard) = self.active.lock()
            && let Some(st) = guard.as_mut()
            && st.session == state.session
        {
            st.backend = backend;
            st.conversion = conversion;
            st.media = state.media;
            st.info.position_secs = Some(position);
            st.info.playing = true;
            st.commands += 1;
            st.reloaded();
            // DLNA has no start time: seek once the TV plays.
            st.pending_start = (is_dlna && position > 0).then_some(position);
        }
        Ok(())
    }

    /// GETs a small text file (a subtitle) from one of our own stream servers.
    async fn fetch_text(&self, url: &str) -> Option<String> {
        match self.http.get(url).send().await {
            Ok(r) if r.status().is_success() => r.text().await.ok(),
            _ => None,
        }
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

    /// Notes that nothing plays on the device of cast `session` any more.
    fn mark_device_stopped(&self, session: u64) {
        if let Ok(mut guard) = self.active.lock()
            && let Some(st) = guard.as_mut()
            && st.session == session
        {
            st.device_stopped = true;
            st.info.playing = false;
        }
    }

    /// Keeps the media session id a Chromecast uses now (it may start a new one by itself).
    fn adopt_media_session(&self, session: u64, id: i32) {
        if let Ok(mut guard) = self.active.lock()
            && let Some(st) = guard.as_mut()
            && st.session == session
            && let ActiveBackend::Chromecast {
                media_session_id, ..
            } = &mut st.backend
        {
            *media_session_id = id;
        }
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
        // Without multicast (iOS, some routers) Chromecasts still answer unicast.
        let cc_unicast_fut = sweep::discover_chromecasts_unicast(timeout);

        let (dlna_res, cc_res, cc_unicast) = tokio::join!(dlna_fut, cc_fut, cc_unicast_fut);

        let mut devices = Vec::new();
        match cc_res {
            Ok(list) => devices.extend(list),
            Err(e) => tracing::warn!(error = %e, "chromecast discovery failed"),
        }
        for dev in cc_unicast {
            if !devices.iter().any(|d| d.id == dev.id) {
                devices.push(dev);
            }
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
        // A new cast ends the previous one's conversion.
        if let Ok(mut guard) = self.active.lock()
            && let Some(c) = guard.as_mut().and_then(|st| st.conversion.as_mut())
        {
            c.release();
        }
        let mut conversion = None;
        let backend = match device.kind {
            CastDeviceKind::Dlna | CastDeviceKind::Chromecast => {
                // A Chromecast starts its player while the file is probed.
                let warm_up = async {
                    if device.kind == CastDeviceKind::Chromecast
                        && let Ok((host, port)) = parse_host_port(&device.address)
                        && host.parse::<IpAddr>().is_ok_and(dlna::is_safe_lan_ip)
                    {
                        chromecast::warm_up(host, port).await;
                    }
                };
                (conversion, ()) = tokio::join!(self.prepare_conversion(device, media), warm_up);
                self.load_with_ladder(device, media, &mut conversion)
                    .await?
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
            duration_secs: conversion.as_ref().and_then(Conversion::total_secs),
            converting: conversion.as_ref().is_some_and(Conversion::converting),
        };
        let session = NEXT_SESSION_ID.fetch_add(1, Ordering::Relaxed);
        let polls_device = !matches!(backend, ActiveBackend::External { .. });
        // A conversion starts where it should by itself; a DLNA original needs a seek.
        let pending_start = match backend {
            ActiveBackend::Dlna { .. } if !info.converting => {
                media.start_position_secs.filter(|s| *s > 0)
            }
            _ => None,
        };
        if let Ok(mut guard) = self.active.lock() {
            *guard = Some(ActiveState {
                info: info.clone(),
                backend,
                session,
                commands: 0,
                pending_start,
                conversion,
                media: media.clone(),
                ever_played: false,
                device_stopped: false,
                last_contact: Instant::now(),
                estimates_position: false,
                stopped_polls: 0,
            });
        }
        if polls_device {
            tokio::spawn(poll_device_loop(self.clone(), session));
        }
        Ok(info)
    }

    async fn pause(&self) -> Result<(), CastError> {
        let _one_at_a_time = self.commands.lock().await;
        let state = self.current()?;
        // Nothing plays on the device: there is nothing to pause.
        if !state.device_stopped {
            match &state.backend {
                ActiveBackend::Dlna { control_url } => {
                    dlna::pause(&self.http, control_url).await?;
                }
                ActiveBackend::Chromecast { .. } => {
                    match chromecast::pause(chromecast_target(&state.backend)?).await {
                        Ok(id) => self.adopt_media_session(state.session, id),
                        Err(CastError::NoActiveSession) => {
                            self.mark_device_stopped(state.session);
                        }
                        Err(e) => return Err(e),
                    }
                }
                ActiveBackend::External { .. } => {
                    return Err(CastError::NotSupported(
                        "external players are controlled in their own window".into(),
                    ));
                }
            }
        }
        self.set_playing(false);
        Ok(())
    }

    async fn resume(&self) -> Result<(), CastError> {
        let _one_at_a_time = self.commands.lock().await;
        let state = self.current()?;
        if state.device_stopped {
            let at = restart_position(&state.info);
            return self.restart_at(state, at).await;
        }
        match &state.backend {
            ActiveBackend::Dlna { control_url } => {
                dlna::resume(&self.http, control_url).await?;
            }
            ActiveBackend::Chromecast { .. } => {
                match chromecast::resume(chromecast_target(&state.backend)?).await {
                    Ok(id) => self.adopt_media_session(state.session, id),
                    // Closed or finished on the TV: load it there again.
                    Err(CastError::NoActiveSession) => {
                        let at = restart_position(&state.info);
                        return self.restart_at(state, at).await;
                    }
                    Err(e) => return Err(e),
                }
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
        let _one_at_a_time = self.commands.lock().await;
        let state = self.current()?;
        if state.device_stopped {
            return self
                .restart_at(state, position_secs.max(0.0).floor() as u64)
                .await;
        }
        if let Some(mut conversion) = state.conversion.clone().filter(Conversion::seeks_by_reload) {
            // A DLNA TV asks the conversion for the new time by itself (time seek);
            // else, or before the stream's start, the conversion restarts there.
            if let ActiveBackend::Dlna { control_url } = &state.backend
                && conversion.time_seek_misses < TIME_SEEK_TRIES
                && position_secs >= conversion.offset as f32
            {
                let seeked = self
                    .dlna_time_seek(control_url, &conversion, position_secs)
                    .await;
                if seeked {
                    if let Ok(mut guard) = self.active.lock()
                        && let Some(st) = guard.as_mut()
                        && st.session == state.session
                        && let Some(c) = st.conversion.as_mut()
                    {
                        c.time_seek_misses = 0;
                    }
                    self.set_position(position_secs);
                    return Ok(());
                }
                conversion.time_seek_misses += 1;
                tracing::debug!(
                    misses = conversion.time_seek_misses,
                    "the TV did not seek in the converted stream; reloading there"
                );
            }
            return self.seek_converted(state, conversion, position_secs).await;
        }
        match &state.backend {
            ActiveBackend::Dlna { control_url } => {
                dlna::seek(&self.http, control_url, position_secs).await?;
            }
            ActiveBackend::Chromecast { .. } => {
                match chromecast::seek(chromecast_target(&state.backend)?, position_secs).await {
                    Ok(id) => self.adopt_media_session(state.session, id),
                    Err(CastError::NoActiveSession) => {
                        let at = position_secs.max(0.0).floor() as u64;
                        return self.restart_at(state, at).await;
                    }
                    Err(e) => return Err(e),
                }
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
        // After a command still on its way (a reload can launch the cast app on the TV
        // again): stopping first would leave that video playing there, out of reach.
        let _one_at_a_time = self.commands.lock().await;
        let state = {
            let mut guard = self
                .active
                .lock()
                .map_err(|_| CastError::Protocol("cast lock poisoned".into()))?;
            guard.take()
        };
        let Some(mut state) = state else {
            return Ok(());
        };
        if let Some(c) = state.conversion.as_mut() {
            c.release();
        }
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
        guard.as_ref().map(ActiveState::snapshot)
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
/// got to, until that session ends or is replaced. Also notices a device that never
/// starts playing and moves the cast down the conversion ladder.
async fn poll_device_loop(manager: PhoenixCastManager, session: u64) {
    let http = manager.http.clone();
    let active = manager.active.clone();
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
            ActiveBackend::Dlna { control_url } => {
                dlna::status(&http, control_url).await.map(|s| (s, None))
            }
            ActiveBackend::Chromecast { .. } => match chromecast_target(&backend) {
                Ok(target) => chromecast::status(target).await,
                Err(e) => Err(e),
            },
            ActiveBackend::External { .. } => break,
        };
        match result {
            Ok((mut status, media_session)) => {
                tracing::debug!(?status, "cast device status");
                failures = 0;
                let mut retry = false;
                let mut learn = None;
                if let Ok(mut guard) = active.lock()
                    && let Some(st) = guard.as_mut()
                    && st.session == session
                    && st.commands == commands
                    && let Some(c) = st.conversion.as_mut()
                {
                    retry = watch_conversion(c, &mut status);
                    learn = learned_step(c);
                }
                if let Some((device, info, level)) = learn
                    && let Ok(mut memory) = manager.memory.lock()
                {
                    memory.learn(&device, &info, level);
                }
                if retry && manager.retry_converted(session).await {
                    continue;
                }
                let mut start_at = None;
                if let Ok(mut guard) = active.lock()
                    && let Some(st) = guard.as_mut()
                    && st.session == session
                    && st.commands == commands
                {
                    start_at = st.fold_poll(commands, status, media_session);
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

/// Puts a converted stream's device report on the film's clock (the device counts from
/// the conversion's start) and watches a fresh load for failure. Returns `true` when
/// the device gave up before it ever played: time for the next ladder step.
fn watch_conversion(c: &mut Conversion, status: &mut DevicePlaybackStatus) -> bool {
    if c.converting() {
        status.position_secs = status.position_secs.map(|p| p + c.offset);
        status.duration_secs = c
            .total_secs()
            .or(status.duration_secs.map(|d| d + c.offset));
    }
    match status.state {
        DeviceState::Playing | DeviceState::Paused => {
            c.ever_played = true;
            c.stopped_polls = 0;
        }
        DeviceState::Stopped if !c.ever_played && c.loaded_at.elapsed() >= FAILURE_GRACE => {
            c.stopped_polls += 1;
        }
        _ => {}
    }
    !c.ever_played && (status.failed || c.stopped_polls >= 2)
}

/// The device went away mid-request (closed the connection, stopped answering), as
/// opposed to answering with a refusal.
fn connection_lost(e: &CastError) -> bool {
    match e {
        CastError::Network(_) | CastError::Io(_) => true,
        CastError::Protocol(msg) => {
            let m = msg.to_ascii_lowercase();
            [
                "failed to fill whole buffer",
                "unexpected eof",
                "close_notify",
                "no answer",
                "timed out",
                "connection",
                "broken pipe",
                "os error",
            ]
            .iter()
            .any(|s| m.contains(s))
        }
        _ => false,
    }
}

/// A cast that plays only further down the ladder than it started: what to remember
/// (device, kind of file, the step that plays). Once per cast.
fn learned_step(c: &mut Conversion) -> Option<(String, MediaInfo, Level)> {
    if !c.ever_played || c.remembered || c.level <= c.planned {
        return None;
    }
    c.remembered = true;
    Some((c.device_id.clone(), c.info.clone()?, c.level))
}

/// The ids a Chromecast backend needs for a media command.
fn chromecast_target(backend: &ActiveBackend) -> Result<chromecast::Target, CastError> {
    match backend {
        ActiveBackend::Chromecast {
            host,
            port,
            session_id,
            transport_id,
            media_session_id,
        } => Ok(chromecast::Target {
            host: host.clone(),
            port: *port,
            session_id: session_id.clone(),
            transport_id: transport_id.clone(),
            media_session_id: *media_session_id,
        }),
        _ => Err(CastError::NotSupported("not a Chromecast cast".into())),
    }
}

/// Where to load a cast again after the device stopped: where it was, or from the start
/// when it had played to the end.
fn restart_position(info: &CastSessionInfo) -> u64 {
    let pos = info.position_secs.unwrap_or(0);
    match info.duration_secs {
        Some(dur) if dur > 0 && pos.saturating_add(10) >= dur => 0,
        _ => pos,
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
            converting: false,
        }
    }

    fn status(state: DeviceState, pos: Option<u64>, dur: Option<u64>) -> DevicePlaybackStatus {
        DevicePlaybackStatus {
            state,
            position_secs: pos,
            duration_secs: dur,
            finished: false,
            failed: false,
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
        /// Every `CurrentURI` it was given.
        uris: Vec<String>,
        /// Acts like a TV that can't play the first thing it gets: it stays stopped.
        refuses_first: bool,
        /// Seeks by asking its stream for the new time (DLNA time seek).
        time_seeks: bool,
        /// `TimeSeekRange.dlna.org` answers and body sizes the stream gave it.
        time_seek_answers: Vec<(String, usize)>,
        /// Stopped with the TV's own remote: reports STOPPED until it gets a new URI.
        stopped_on_tv: bool,
        /// Hangs up without an answer on this many loads (SetAVTransportURI).
        drops_loads: u32,
    }

    /// The fake TV asks `uri` for the stream from `at` seconds, like a TV that seeks.
    async fn fake_time_seek(tv: Arc<Mutex<FakeRenderer>>, uri: String, at: u64) {
        let Ok(resp) = reqwest::Client::new()
            .get(&uri)
            .header("TimeSeekRange.dlna.org", format!("npt={at}.000-"))
            .send()
            .await
        else {
            return;
        };
        let answer = resp
            .headers()
            .get("timeseekrange.dlna.org")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        let size = resp.bytes().await.map_or(0, |b| b.len());
        tv.lock()
            .expect("tv")
            .time_seek_answers
            .push((answer, size));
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
                let mut seek_to = None;
                {
                    let mut tv = tv.lock().expect("tv");
                    if action == "SetAVTransportURI" && tv.drops_loads > 0 {
                        tv.drops_loads -= 1;
                        tv.actions.push("dropped".into());
                        return;
                    }
                }
                let body = {
                    let mut tv = tv.lock().expect("tv");
                    tv.actions.push(action.clone());
                    match action.as_str() {
                        "Seek" => {
                            let target = dlna::extract_xml_tag(&text, "Target").unwrap_or_default();
                            tv.position = dlna::parse_rel_time(&target).unwrap_or(0);
                            if tv.time_seeks {
                                seek_to = tv.uris.last().cloned().map(|u| (u, tv.position));
                            }
                            String::new()
                        }
                        "SetAVTransportURI" => {
                            let uri =
                                dlna::extract_xml_tag(&text, "CurrentURI").unwrap_or_default();
                            tv.uris.push(uri);
                            tv.polls = 0;
                            tv.stopped_on_tv = false;
                            String::new()
                        }
                        "GetTransportInfo" if tv.stopped_on_tv => {
                            "<CurrentTransportState>STOPPED</CurrentTransportState>".to_owned()
                        }
                        "GetTransportInfo" if tv.refuses_first && tv.uris.len() < 2 => {
                            "<CurrentTransportState>STOPPED</CurrentTransportState>".to_owned()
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
                if let Some((uri, at)) = seek_to {
                    fake_time_seek(tv, uri, at).await;
                }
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
            subtitle_language: None,
            start_position_secs: Some(600),
            source_url: None,
            duration_secs: None,
            hls_fmp4: false,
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

    #[tokio::test]
    #[ignore = "binds a fake TV on this machine's LAN address and waits ~5 s"]
    async fn a_new_subtitle_reloads_the_tv_where_it_was() {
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
            url: format!("http://{ip}:5000/s/tok/stream/0/0"),
            title: "Sintel".into(),
            content_type: "video/mp4".into(),
            ..CastMedia::default()
        };
        manager.play(&device, &media).await.expect("play");
        manager.seek(900.0).await.expect("seek");

        let sub = format!("http://{ip}:5000/s/tok/subtitle/sub-1-ab.vtt");
        manager
            .set_subtitle(Some(sub), Some("en".into()))
            .await
            .expect("subtitle");
        {
            let tv = tv.lock().expect("tv");
            assert_eq!(tv.uris.len(), 2, "{:?}", tv.uris);
            assert!(
                tv.uris[1].ends_with("/stream/0/0?sub=sub-1-ab"),
                "{:?}",
                tv.uris
            );
        }
        // Once the TV plays the reloaded stream it is sent back to 15:00.
        tokio::time::sleep(Duration::from_millis(4600)).await;
        assert!(tv.lock().expect("tv").position >= 900);
        manager.stop().await.expect("stop");
    }

    #[tokio::test]
    #[ignore = "binds a fake TV on this machine's LAN address and waits ~14 s"]
    async fn play_after_the_tv_stopped_loads_the_video_there_again() {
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
            url: format!("http://{ip}:5000/s/tok/stream/0/0"),
            title: "Sintel".into(),
            content_type: "video/mp4".into(),
            ..CastMedia::default()
        };
        manager.play(&device, &media).await.expect("play");
        tokio::time::sleep(Duration::from_millis(4500)).await;
        manager.seek(600.0).await.expect("seek");

        // Stopped with the TV's remote: the app shows it paused (two reports in a row,
        // one can be a blip).
        tv.lock().expect("tv").stopped_on_tv = true;
        tokio::time::sleep(Duration::from_millis(4500)).await;
        assert!(!manager.active_session().expect("cast").playing);
        // Pause has nothing to pause on the TV; play loads the video there again.
        manager.pause().await.expect("pause");
        manager.resume().await.expect("play again");
        {
            let tv = tv.lock().expect("tv");
            assert!(
                !tv.actions.contains(&"Pause".to_owned()),
                "{:?}",
                tv.actions
            );
            assert_eq!(tv.uris.len(), 2, "{:?}", tv.actions);
        }
        // ... and sends it back to 10:00 once it plays.
        tokio::time::sleep(Duration::from_millis(4600)).await;
        assert!(tv.lock().expect("tv").position >= 600);
        assert!(manager.active_session().expect("cast").playing);
        manager.stop().await.expect("stop");
    }

    #[tokio::test]
    #[ignore = "binds a fake TV on this machine's LAN address"]
    async fn a_tv_that_hangs_up_on_a_load_gets_it_again() {
        let ip = lan_ipv4().expect("needs a private LAN IPv4 address");
        let listener = tokio::net::TcpListener::bind((ip, 0)).await.expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let tv = Arc::new(Mutex::new(FakeRenderer {
            drops_loads: 1,
            ..FakeRenderer::default()
        }));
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
            url: format!("http://{ip}:5000/s/tok/stream/0/0"),
            title: "Sintel".into(),
            content_type: "video/mp4".into(),
            ..CastMedia::default()
        };
        manager
            .play(&device, &media)
            .await
            .expect("play despite the hang-up");
        {
            let tv = tv.lock().expect("tv");
            assert_eq!(tv.actions.first().map(String::as_str), Some("dropped"));
            assert_eq!(tv.uris.len(), 1, "{:?}", tv.actions);
        }
        manager.stop().await.expect("stop");
    }

    #[test]
    fn a_dropped_connection_is_told_apart_from_a_refusal() {
        for lost in [
            CastError::Protocol("failed to fill whole buffer".into()),
            CastError::Protocol("no answer from the cast device in time".into()),
            CastError::Protocol(
                "An existing connection was forcibly closed (os error 10054)".into(),
            ),
            CastError::Network("connection timed out".into()),
        ] {
            assert!(connection_lost(&lost), "{lost}");
        }
        for refusal in [
            CastError::Unplayable("Failed to load media.".into()),
            CastError::Protocol("Invalid request (INVALID_MEDIA_SESSION_ID)".into()),
            CastError::NoActiveSession,
        ] {
            assert!(!connection_lost(&refusal), "{refusal}");
        }
    }

    #[test]
    fn a_stopped_cast_starts_again_where_it_was_or_from_the_start_at_the_end() {
        let mut info = sample_external_info();
        info.position_secs = Some(600);
        info.duration_secs = Some(5400);
        assert_eq!(restart_position(&info), 600);
        info.position_secs = Some(5395);
        assert_eq!(restart_position(&info), 0);
        info.duration_secs = None;
        assert_eq!(restart_position(&info), 5395);
    }

    fn cast_state(backend: ActiveBackend) -> ActiveState {
        ActiveState {
            info: sample_external_info(),
            backend,
            session: 7,
            commands: 0,
            pending_start: None,
            conversion: None,
            media: CastMedia::default(),
            ever_played: false,
            device_stopped: false,
            last_contact: Instant::now(),
            estimates_position: false,
            stopped_polls: 0,
        }
    }

    fn chromecast_backend(media_session_id: i32) -> ActiveBackend {
        ActiveBackend::Chromecast {
            host: "192.168.1.50".into(),
            port: 8009,
            session_id: "app-1".into(),
            transport_id: "web-1".into(),
            media_session_id,
        }
    }

    fn media_session_of(st: &ActiveState) -> Option<i32> {
        match &st.backend {
            ActiveBackend::Chromecast {
                media_session_id, ..
            } => Some(*media_session_id),
            _ => None,
        }
    }

    #[test]
    fn failed_polls_freeze_progress_until_a_current_report_arrives() {
        let mut st = cast_state(chromecast_backend(3));
        st.fold_poll(0, status(DeviceState::Playing, None, Some(5400)), None);
        assert!(st.snapshot().playing);
        assert_eq!(st.snapshot().position_secs, None);
        st.last_contact = Instant::now() - Duration::from_secs(11);
        st.fold_poll(1, status(DeviceState::Playing, Some(60), None), None);
        assert!(!st.snapshot().playing);
        st.fold_poll(0, status(DeviceState::Playing, Some(62), None), None);
        assert!(st.snapshot().playing);
        assert_eq!(st.snapshot().position_secs, Some(62));
    }

    #[test]
    fn one_stopped_report_is_not_yet_a_stopped_device() {
        let mut st = cast_state(chromecast_backend(3));
        st.fold_poll(0, status(DeviceState::Playing, Some(60), Some(5400)), None);
        // A blip (some TVs report STOPPED around a jump): pause still reaches the TV.
        st.fold_poll(0, status(DeviceState::Stopped, None, None), None);
        assert!(!st.device_stopped);
        st.fold_poll(0, status(DeviceState::Playing, Some(70), Some(5400)), None);
        st.fold_poll(0, status(DeviceState::Stopped, None, None), None);
        assert!(!st.device_stopped, "the count starts again after it played");
        st.fold_poll(0, status(DeviceState::Stopped, None, None), None);
        assert!(st.device_stopped);
        // Loaded again: it has to play before a stop counts.
        st.reloaded();
        st.fold_poll(0, status(DeviceState::Stopped, None, None), None);
        st.fold_poll(0, status(DeviceState::Stopped, None, None), None);
        assert!(!st.device_stopped);
    }

    #[test]
    fn a_poll_from_before_a_command_changes_nothing() {
        let mut st = cast_state(chromecast_backend(5));
        // The poll began before a reload stored media session 5 (commands 0 -> 1).
        st.commands = 1;
        st.ever_played = true;
        st.stopped_polls = 1;
        let start = st.fold_poll(0, status(DeviceState::Stopped, None, None), Some(4));
        assert_eq!(start, None);
        assert_eq!(media_session_of(&st), Some(5), "the stale id is not taken");
        assert!(!st.device_stopped);
        // A current poll takes the receiver's live id.
        st.fold_poll(1, status(DeviceState::Playing, Some(10), None), Some(6));
        assert_eq!(media_session_of(&st), Some(6));
    }

    /// A DLNA cast whose TV is unreachable (commands fail fast, stop ignores it).
    fn manager_with_dead_dlna_cast() -> PhoenixCastManager {
        let manager = PhoenixCastManager::new().expect("manager");
        *manager.active.lock().expect("lock") = Some(cast_state(ActiveBackend::Dlna {
            control_url: "http://127.0.0.1:9/upnp/control/avtransport".into(),
        }));
        manager
    }

    #[tokio::test]
    async fn commands_wait_for_the_one_on_its_way() {
        let manager = manager_with_dead_dlna_cast();
        let busy = manager.commands.clone().lock_owned().await;
        let pause = tokio::spawn({
            let manager = manager.clone();
            async move { manager.pause().await }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!pause.is_finished(), "a second command waits");
        drop(busy);
        let _ = pause.await.expect("pause task");
    }

    #[tokio::test]
    async fn stop_waits_for_a_reload_on_its_way() {
        let manager = manager_with_dead_dlna_cast();
        let busy = manager.commands.clone().lock_owned().await;
        let stop = tokio::spawn({
            let manager = manager.clone();
            async move { manager.stop().await }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        // Stop must not end the cast under a reload still loading the video on the TV.
        assert!(!stop.is_finished());
        assert!(manager.active_session().is_some());
        drop(busy);
        stop.await.expect("stop task").expect("stop");
        assert!(manager.active_session().is_none());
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
            conversion: None,
            media: CastMedia::default(),
            ever_played: false,
            device_stopped: false,
            last_contact: Instant::now(),
            estimates_position: false,
            stopped_polls: 0,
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
            subtitle_language: None,
            start_position_secs: None,
            source_url: None,
            duration_secs: None,
            hls_fmp4: false,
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
                    subtitle_language: None,
                    start_position_secs: Some(30),
                    source_url: None,
                    duration_secs: None,
                    hls_fmp4: false,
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

    fn conversion_for_test(level: Level) -> Conversion {
        Conversion {
            transcoder: Arc::new(Transcoder::new(phoenix_transcode::FfmpegTools {
                ffmpeg: "ffmpeg".into(),
                ffprobe: "ffprobe".into(),
            })),
            profile: DeviceProfile::dlna(),
            info: Some(MediaInfo {
                format_name: "matroska,webm".into(),
                duration_secs: Some(5400.4),
                video: None,
                audio: Vec::new(),
                keyframes: None,
            }),
            level,
            job: None,
            offset: 600,
            load_start: 600,
            whole_film: false,
            host: IpAddr::from([192, 168, 1, 10]),
            source: "http://127.0.0.1:5000/stream/0/0".into(),
            subtitle_vtt: None,
            original: CastMedia::default(),
            loaded_at: Instant::now() - FAILURE_GRACE,
            ever_played: false,
            stopped_polls: 0,
            time_seek_misses: 0,
            device_id: "dlna:test".into(),
            planned: level,
            remembered: false,
        }
    }

    #[test]
    fn a_cast_that_played_further_down_the_ladder_is_remembered_once() {
        let mut c = conversion_for_test(Level::Direct);
        assert!(c.escalate());
        // Not yet playing: nothing learned.
        assert!(learned_step(&mut c).is_none());
        let mut st = status(DeviceState::Playing, Some(30), None);
        assert!(!watch_conversion(&mut c, &mut st));
        let (device, _, level) = learned_step(&mut c).expect("learned");
        assert_eq!((device.as_str(), level), ("dlna:test", c.level));
        assert!(learned_step(&mut c).is_none(), "only once");
        // A cast that played where it started teaches nothing.
        let mut plain = conversion_for_test(Level::Remux);
        assert!(!watch_conversion(&mut plain, &mut st));
        assert!(learned_step(&mut plain).is_none());
    }

    #[test]
    fn converted_positions_count_from_the_conversion_start() {
        let mut c = conversion_for_test(Level::Remux);
        let mut st = status(DeviceState::Playing, Some(30), None);
        assert!(!watch_conversion(&mut c, &mut st));
        assert_eq!(
            (st.position_secs, st.duration_secs),
            (Some(630), Some(5400))
        );
        // The original plays on the device's own clock.
        let mut c = conversion_for_test(Level::Direct);
        let mut st = status(DeviceState::Playing, Some(30), Some(5400));
        watch_conversion(&mut c, &mut st);
        assert_eq!(st.position_secs, Some(30));
    }

    #[tokio::test]
    async fn a_resumed_converted_film_shows_film_time_and_seeks_on_the_device() {
        // 10-bit HEVC on a Chromecast that plays H.264 only, resumed at 19:00.
        let mut c = conversion_for_test(Level::Remux);
        c.transcoder = Arc::new(Transcoder::new(phoenix_transcode::FfmpegTools {
            ffmpeg: "no-such-ffmpeg".into(),
            ffprobe: "no-such-ffprobe".into(),
        }));
        c.profile = DeviceProfile::chromecast(Some("Chromecast"));
        c.info = Some(MediaInfo {
            format_name: "matroska,webm".into(),
            duration_secs: Some(5400.4),
            video: Some(phoenix_transcode::probe::VideoInfo {
                index: 0,
                codec: "hevc".into(),
                pix_fmt: Some("yuv420p10le".into()),
                height: 1080,
                color_transfer: None,
            }),
            audio: Vec::new(),
            keyframes: None,
        });
        c.offset = 1140;
        c.load_start = 1140;

        let Ok(media) = c.media().await else {
            panic!("no media for the device");
        };
        // The whole film, with the device told where to begin: it shows 19:00 of 1:30:00
        // and can go back to the start.
        assert!(c.whole_film);
        assert_eq!(c.offset, 0);
        assert_eq!(media.start_position_secs, Some(1140));
        assert_eq!(media.duration_secs, Some(5400));
        assert_eq!(media.content_type, "application/x-mpegURL");
        assert!(media.url.ends_with("/1140/video.m3u8"), "{}", media.url);
        // Seeks go to the device; positions are already film time.
        assert!(!c.seeks_by_reload());
        let mut st = status(DeviceState::Playing, Some(1150), None);
        watch_conversion(&mut c, &mut st);
        assert_eq!(
            (st.position_secs, st.duration_secs),
            (Some(1150), Some(5400))
        );
        c.release();
    }

    #[test]
    fn a_dlna_stream_tells_the_tv_which_subtitle_goes_with_it() {
        let media = CastMedia {
            url: "http://192.168.1.10:5000/s/tok/stream/0/0".into(),
            subtitle_url: Some("http://192.168.1.10:5000/s/tok/subtitle/sub-1-ab.vtt".into()),
            ..CastMedia::default()
        };
        assert_eq!(
            with_caption_query(&media).url,
            "http://192.168.1.10:5000/s/tok/stream/0/0?sub=sub-1-ab"
        );
        // Another server's subtitle (a conversion's) or none: the URL stays.
        let other = CastMedia {
            subtitle_url: Some("http://192.168.1.10:6000/t/x/1/0/sub.vtt".into()),
            ..media.clone()
        };
        assert_eq!(with_caption_query(&other).url, media.url);
        let none = CastMedia {
            subtitle_url: None,
            ..media.clone()
        };
        assert_eq!(with_caption_query(&none).url, media.url);
    }

    #[test]
    fn a_device_that_never_plays_gets_the_next_step() {
        // Stopped twice after the grace period, never played: retry.
        let mut c = conversion_for_test(Level::Remux);
        assert!(!watch_conversion(
            &mut c,
            &mut status(DeviceState::Stopped, None, None)
        ));
        assert!(watch_conversion(
            &mut c,
            &mut status(DeviceState::Stopped, None, None)
        ));
        // A Chromecast says so at once.
        let mut c = conversion_for_test(Level::Remux);
        let mut failed = status(DeviceState::Stopped, None, None);
        failed.failed = true;
        assert!(watch_conversion(&mut c, &mut failed));
        // Loading is not failing, and once it played a stop is just a stop.
        let mut c = conversion_for_test(Level::Remux);
        assert!(!watch_conversion(
            &mut c,
            &mut status(DeviceState::Loading, None, None)
        ));
        assert!(!watch_conversion(
            &mut c,
            &mut status(DeviceState::Playing, Some(1), None)
        ));
        for _ in 0..3 {
            assert!(!watch_conversion(
                &mut c,
                &mut status(DeviceState::Stopped, None, None)
            ));
        }
        // Right after a load a TV may still say stopped.
        let mut c = conversion_for_test(Level::Remux);
        c.loaded_at = Instant::now();
        for _ in 0..3 {
            assert!(!watch_conversion(
                &mut c,
                &mut status(DeviceState::Stopped, None, None)
            ));
        }
    }

    #[tokio::test]
    #[ignore = "binds a fake TV on the LAN address and runs the bundled FFmpeg (~15 s)"]
    async fn dlna_tv_that_cannot_play_the_copy_gets_a_full_conversion() {
        let ffmpeg_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../third_party/ffmpeg/windows-x64");
        let tools = phoenix_transcode::FfmpegTools::in_dir(&ffmpeg_dir)
            .or_else(phoenix_transcode::FfmpegTools::locate)
            .expect("FFmpeg: run tools/fetch-ffmpeg.ps1");
        // A 20 s HEVC 10-bit + AC3 MKV (test pattern); `PHOENIX_TEST_SAMPLE` names one
        // made elsewhere (Android's FFmpeg can't make it).
        let given = std::env::var_os("PHOENIX_TEST_SAMPLE").map(std::path::PathBuf::from);
        let sample = given.clone().unwrap_or_else(|| {
            std::env::temp_dir().join(format!("phoenix-cast-{}.mkv", std::process::id()))
        });
        let made = if given.is_some() {
            std::process::ExitStatus::default()
        } else {
            tokio::process::Command::new(&tools.ffmpeg)
                .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi"])
                .args([
                    "-i",
                    "testsrc2=s=1280x720:r=24:d=20",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=d=20",
                ])
                .args(["-c:v", "libx265", "-pix_fmt", "yuv420p10le", "-x265-params"])
                .args(["log-level=error", "-c:a", "ac3"])
                .arg(&sample)
                .status()
                .await
                .expect("ffmpeg")
        };
        assert!(made.success());

        let ip = lan_ipv4().expect("needs a private LAN IPv4 address");
        let listener = tokio::net::TcpListener::bind((ip, 0)).await.expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let tv = Arc::new(Mutex::new(FakeRenderer {
            refuses_first: true,
            ..FakeRenderer::default()
        }));
        tokio::spawn(serve_fake_renderer(listener, tv.clone()));

        let manager = PhoenixCastManager::new().expect("manager");
        manager.set_converter(Some(Arc::new(Transcoder::new(tools))));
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
            content_type: "video/x-matroska".into(),
            start_position_secs: Some(5),
            source_url: Some(sample.to_string_lossy().into_owned()),
            ..CastMedia::default()
        };
        let started = manager.play(&device, &media).await.expect("play");
        assert!(
            started.converting,
            "MKV with HEVC + AC3 goes to the TV repackaged"
        );
        assert_eq!(started.duration_secs, Some(20));

        // Stopped at 2 s (grace), 4 s, 6 s, 8 s: the second stop after the grace retries.
        tokio::time::sleep(Duration::from_millis(9000)).await;
        let uris = tv.lock().expect("tv").uris.clone();
        assert_eq!(uris.len(), 2, "{uris:?}");
        assert!(uris.iter().all(|u| u.ends_with("/5/video.ts")), "{uris:?}");
        assert_ne!(uris[0], uris[1], "a new conversion job");

        // The full conversion really streams H.264 from 0:05.
        let bytes = reqwest::get(&uris[1])
            .await
            .expect("get")
            .bytes()
            .await
            .expect("body");
        assert!(bytes.len() > 50_000, "{} bytes", bytes.len());

        // The TV now plays. This one doesn't time-seek: seeking reloads the conversion
        // at the new point.
        tokio::time::sleep(Duration::from_millis(4500)).await;
        let live = manager.active_session().expect("session");
        assert!(live.playing && live.converting, "{live:?}");
        manager.seek(12.0).await.expect("seek");
        let uris = tv.lock().expect("tv").uris.clone();
        assert!(
            uris.last().is_some_and(|u| u.ends_with("/12/video.ts")),
            "{uris:?}"
        );
        assert_eq!(
            manager.active_session().expect("session").position_secs,
            Some(12)
        );

        // A TV that time-seeks stays on its stream and asks it for the new time.
        tv.lock().expect("tv").time_seeks = true;
        manager.seek(16.0).await.expect("seek");
        let (uris, answers) = {
            let tv = tv.lock().expect("tv");
            (tv.uris.clone(), tv.time_seek_answers.clone())
        };
        assert_eq!(uris.len(), 3, "no reload: {uris:?}");
        assert_eq!(
            manager.active_session().expect("session").position_secs,
            Some(16)
        );
        // 4 s into the stream that starts at 0:12 of the 20 s film.
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut answers = answers;
        while answers.is_empty() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(250)).await;
            answers = tv.lock().expect("tv").time_seek_answers.clone();
        }
        assert_eq!(answers.len(), 1, "{answers:?}");
        // (The test film is 20.006 s long.)
        assert!(answers[0].0.starts_with("npt=4.000-8.0"), "{answers:?}");
        assert!(answers[0].1 > 20_000, "{answers:?}");

        // Before the stream's start the TV can't seek: the conversion restarts there.
        manager.seek(3.0).await.expect("seek");
        let uris = tv.lock().expect("tv").uris.clone();
        assert!(
            uris.last().is_some_and(|u| u.ends_with("/3/video.ts")),
            "{uris:?}"
        );
        manager.stop().await.expect("stop");
        assert_eq!(reqwest::get(&uris[2]).await.expect("get").status(), 404);
        if given.is_none() {
            let _ = std::fs::remove_file(sample);
        }
    }
}
