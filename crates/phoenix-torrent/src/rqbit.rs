//! [`TorrentEngine`] on top of librqbit.

use crate::engine::{
    ManagedTorrentSummary, STORAGE_RESERVE_BYTES, StorageSpace, StreamHandle, StreamState,
    StreamStats, TorrentEngine, TorrentError, TorrentInput, TorrentListing, fits_in_free_space,
};
use crate::netguard::{KillSwitch, KillSwitchStatus, interface_online, list_network_interfaces};
use crate::persist;
use crate::pieces::{FileLayout, bit_msb0, coverage_slices};
use crate::priority::{Keep, Priority, YIELD_DOWNLOAD_BPS, YIELD_UPLOAD_BPS};
use crate::readahead::DurationMap;
use crate::server::{self, ServerState};
use crate::share::{self, Sharing};
use async_trait::async_trait;
use librqbit::api::TorrentIdOrHash;
use librqbit::dht::Id20;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, ListenerMode,
    ListenerOptions, Magnet, ManagedTorrent, Session, SessionOptions, SessionPersistenceConfig,
    TorrentStats, TorrentStatsState, torrent_from_bytes,
};
use phoenix_core::{FileEntry, FileHint, pick_video_file};
use rand::RngCore;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::num::NonZeroU32;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use url::Url;

/// librqbit reports speeds in MiB/s.
const MIB: f64 = 1024.0 * 1024.0;

/// Re-checking existing data of a big file can take a while.
const INIT_TIMEOUT: Duration = Duration::from_secs(300);

/// Maximum raw `.torrent` payload size accepted (prevents memory exhaustion).
const MAX_TORRENT_BYTES: usize = 16 * 1024 * 1024;

/// Maximum WebVTT subtitle payload stored in memory for casting.
const MAX_SUBTITLE_BYTES: usize = 8 * 1024 * 1024;

/// How often the VPN kill switch checks its interface.
const KILL_SWITCH_POLL: Duration = Duration::from_secs(1);

/// How often a running, finished torrent tries the peers it knows again (patched
/// librqbit): leechers come and go, and upstream tries each address only once.
const SEED_RETRY_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// How often the peers that worked are tried again while none is left (patched librqbit).
const LOST_PEER_RETRY_INTERVAL: Duration = Duration::from_secs(10);

/// librqbit's limit on blocking work (disk reads and writes). Every open librqbit
/// stream also holds one slot for as long as it is open, and the read-ahead opens up
/// to 32 per player connection, so librqbit's default of 8 would stall downloads.
const BLOCKING_SLOTS: usize = 256;

fn random_hex(num_bytes: usize) -> String {
    let mut buf = vec![0u8; num_bytes];
    rand::rng().fill_bytes(&mut buf);
    let mut out = String::with_capacity(num_bytes * 2);
    for b in buf {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn is_forbidden_remote_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_unspecified()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_broadcast()
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xffc0) == 0xfe80
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| v4.is_loopback() || v4.is_unspecified() || v4.is_link_local())
        }
    }
}

/// Rejects unsupported schemes, malformed magnets, oversized `.torrent` payloads,
/// and SSRF-prone loopback / cloud-metadata URLs before passing input to librqbit.
pub(crate) fn validate_input(input: &TorrentInput) -> Result<(), TorrentError> {
    match input {
        TorrentInput::TorrentBytes(bytes) => {
            if bytes.is_empty() {
                return Err(TorrentError::Add("empty .torrent payload".into()));
            }
            if bytes.len() > MAX_TORRENT_BYTES {
                return Err(TorrentError::Add(format!(
                    ".torrent payload exceeds {} MiB limit",
                    MAX_TORRENT_BYTES / (1024 * 1024)
                )));
            }
            Ok(())
        }
        TorrentInput::Magnet(raw) => {
            let trimmed = raw.trim();
            if trimmed.starts_with("magnet:") {
                Magnet::parse(trimmed)
                    .map(|_| ())
                    .map_err(|e| TorrentError::Add(format!("invalid magnet link: {e}")))
            } else if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                let parsed = Url::parse(trimmed)
                    .map_err(|e| TorrentError::Add(format!("invalid torrent URL: {e}")))?;
                if !parsed.username().is_empty() || parsed.password().is_some() {
                    return Err(TorrentError::Add(
                        "torrent URL must not contain embedded credentials".into(),
                    ));
                }
                match parsed.host() {
                    Some(url::Host::Ipv4(v4)) if is_forbidden_remote_ip(IpAddr::V4(v4)) => {
                        return Err(TorrentError::Add(
                            "refusing loopback or link-local torrent URL".into(),
                        ));
                    }
                    Some(url::Host::Ipv6(v6)) if is_forbidden_remote_ip(IpAddr::V6(v6)) => {
                        return Err(TorrentError::Add(
                            "refusing loopback or link-local torrent URL".into(),
                        ));
                    }
                    Some(url::Host::Domain(d)) => {
                        let lower = d.to_ascii_lowercase();
                        if lower == "localhost"
                            || lower.ends_with(".localhost")
                            || lower == "metadata.google.internal"
                        {
                            return Err(TorrentError::Add(
                                "refusing local or metadata torrent URL".into(),
                            ));
                        }
                    }
                    None => {
                        return Err(TorrentError::Add("torrent URL missing host".into()));
                    }
                    _ => {}
                }
                Ok(())
            } else {
                Err(TorrentError::Add(
                    "unsupported torrent input (expected magnet: or http(s):// URL)".into(),
                ))
            }
        }
    }
}

fn is_safe_relative_path(path: &Path) -> bool {
    let mut has_normal = false;
    for comp in path.components() {
        match comp {
            Component::Normal(_) => has_normal = true,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    has_normal
}

/// Settings for [`RqbitEngine::start`].
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Where torrent data is written.
    pub download_dir: PathBuf,
    /// Port range for incoming peer connections over TCP and uTP; the first free port
    /// is used (`None` = any free port).
    pub listen_port_range: Option<std::ops::Range<u16>>,
    /// Try UPnP port forwarding on the router.
    pub enable_upnp: bool,
    /// How long to wait for metadata from peers before giving up.
    pub metadata_timeout: Duration,
    /// Port for the HTTP stream server (0 = pick a free one).
    pub http_port: u16,
    /// Initial global download limit in bytes/sec (`None` = unlimited).
    pub download_limit_bps: Option<u32>,
    /// Initial global upload limit in bytes/sec (`None` = unlimited).
    pub upload_limit_bps: Option<u32>,
    /// Bytes always left free on the download drive (a stream that would go
    /// below is refused).
    pub storage_reserve_bytes: u64,
    /// Keep torrents between app runs (metadata, selected files, which pieces are on
    /// disk) in [`crate::SESSION_DIR_NAME`] inside `download_dir`, so a downloaded
    /// file opens again without peers or a full re-check.
    pub persist_session: bool,
    /// Whether streams saved from the last run stay (the user keeps downloaded files).
    /// When `false` they are deleted with their files at startup; background
    /// downloads always stay.
    pub keep_restored_streams: bool,
    /// VPN kill switch interface, known before saved downloads resume.
    pub kill_switch_interface: Option<String>,
    /// Keep sharing finished torrents after the player closes and after a restart
    /// (see [`TorrentEngine::set_sharing`]). Off: finished torrents nobody watches
    /// are paused.
    pub share_finished: bool,
    /// How often a finished torrent tries the peers it knows again (`None` = never,
    /// as upstream librqbit). Without it a shared torrent reaches each peer once and
    /// then uploads only to peers that connect to us.
    pub seed_retry_interval: Option<Duration>,
    /// How often the peers that worked are tried again while none is left, so a stream goes
    /// on soon after the network was gone (`None` = after minutes, as upstream librqbit).
    pub lost_peer_retry_interval: Option<Duration>,
}

impl EngineConfig {
    /// Sensible defaults with data stored in `download_dir`.
    pub fn new(download_dir: impl Into<PathBuf>) -> Self {
        Self {
            download_dir: download_dir.into(),
            listen_port_range: Some(42000..42100),
            enable_upnp: true,
            metadata_timeout: Duration::from_secs(90),
            http_port: 0,
            download_limit_bps: None,
            upload_limit_bps: None,
            storage_reserve_bytes: STORAGE_RESERVE_BYTES,
            persist_session: true,
            keep_restored_streams: true,
            kill_switch_interface: None,
            share_finished: false,
            seed_retry_interval: Some(SEED_RETRY_INTERVAL),
            lost_peer_retry_interval: Some(LOST_PEER_RETRY_INTERVAL),
        }
    }
}

/// Ports of `range` free for both TCP and UDP right now (uTP listens on UDP on the same
/// port), in order. With no range, port 0: the OS picks one.
fn listen_port_candidates(range: Option<std::ops::Range<u16>>) -> Vec<u16> {
    let Some(range) = range else {
        return vec![0];
    };
    range.filter(|&p| port_is_free(p)).collect()
}

/// Whether librqbit can listen on `port`: binds a dual-stack `[::]` socket (as librqbit
/// does; IPv4 `0.0.0.0` when the machine has no IPv6) for TCP and for UDP, without
/// address reuse. On Windows a dual-stack socket only collides with other dual-stack
/// ones, and librqbit's TCP listener reuses addresses, so it would share a port another
/// app instance already listens on (only its uTP bind fails then).
fn port_is_free(port: u16) -> bool {
    use socket2::{Domain, Protocol, Socket, Type};
    let bind = |ty: Type, proto: Protocol| -> std::io::Result<()> {
        match Socket::new(Domain::IPV6, ty, Some(proto)) {
            Ok(s) => {
                s.set_only_v6(false)?;
                s.bind(&SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)).into())
            }
            Err(_) => Socket::new(Domain::IPV4, ty, Some(proto))?
                .bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into()),
        }
    };
    bind(Type::STREAM, Protocol::TCP).is_ok() && bind(Type::DGRAM, Protocol::UDP).is_ok()
}

/// Starts the librqbit session on the first port of `range` it can listen on (the
/// probe in [`listen_port_candidates`] can race with other programs).
async fn start_session(
    download_dir: &Path,
    range: Option<std::ops::Range<u16>>,
    opts: impl Fn(u16) -> SessionOptions,
) -> Result<Arc<Session>, TorrentError> {
    let mut last_error = None;
    for port in listen_port_candidates(range).into_iter().take(5) {
        match Session::new_with_opts(download_dir.to_path_buf(), opts(port)).await {
            Ok(session) => return Ok(session),
            Err(e) => {
                tracing::warn!(port, error = %e, "couldn't start the torrent session");
                last_error = Some(e);
            }
        }
    }
    Err(match last_error {
        Some(e) => TorrentError::Engine(format!("can't start the torrent session: {e:#}")),
        None => TorrentError::Engine("no free port to listen for peers".into()),
    })
}

/// Streaming torrent engine backed by a librqbit [`Session`].
pub struct RqbitEngine {
    session: Arc<Session>,
    download_dir: PathBuf,
    server_url: String,
    session_token: Arc<str>,
    subtitles: Arc<RwLock<HashMap<String, String>>>,
    /// Numeric torrent IDs explicitly added via [`TorrentEngine::queue_download_input`],
    /// so closing playback never deletes a user's background download.
    queued_downloads: Mutex<HashSet<usize>>,
    /// Session folder when [`EngineConfig::persist_session`] is on (the downloads
    /// list is saved there).
    session_dir: Option<PathBuf>,
    /// Info-hashes of torrents opened only as a backup source the player hasn't taken
    /// ([`TorrentEngine::mark_backup`]); saved so the next start deletes them.
    backups: Mutex<HashSet<String>>,
    /// Bandwidth priority while the player buffers (ADR 0053).
    priority: Arc<Priority>,
    /// Video durations reported by the player (read-ahead sizing).
    durations: DurationMap,
    /// VPN kill switch.
    kill_switch: Arc<KillSwitch>,
    /// Sharing of finished torrents and which torrents a player has open.
    sharing: Arc<Sharing>,
    next_sub_id: AtomicU64,
    cancel: CancellationToken,
    metadata_timeout: Duration,
    /// See [`EngineConfig::storage_reserve_bytes`].
    storage_reserve: u64,
}

impl std::fmt::Debug for RqbitEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RqbitEngine")
            .field("server_url", &self.server_url)
            .finish_non_exhaustive()
    }
}

/// Detects this machine's primary LAN IPv4 address (for Chromecast/DLNA casting).
pub fn local_lan_ipv4() -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    for target in ["8.8.8.8:80", "1.1.1.1:80", "192.168.1.1:80"] {
        if sock.connect(target).is_ok()
            && let Ok(local) = sock.local_addr()
            && let IpAddr::V4(ip) = local.ip()
            && !ip.is_loopback()
        {
            return Some(ip);
        }
    }
    None
}

/// Rewrites `http://127.0.0.1:PORT/...` to `http://<lan_ip>:PORT/...`.
pub fn rewrite_url_for_lan(local_url: &str, lan_ip: Ipv4Addr) -> String {
    local_url
        .replacen("http://127.0.0.1:", &format!("http://{lan_ip}:"), 1)
        .replacen("http://localhost:", &format!("http://{lan_ip}:"), 1)
}

fn file_list(
    info: &librqbit::ValidatedTorrentMetaV1Info<librqbit::ByteBufOwned>,
) -> Vec<FileEntry> {
    info.iter_file_details()
        .enumerate()
        .map(|(index, d)| {
            let parts = d.filename.to_vec();
            FileEntry {
                index,
                path: if parts.is_empty() {
                    format!("file-{index}")
                } else {
                    parts.join("/")
                },
                size: d.len,
            }
        })
        .collect()
}

fn map_state(s: TorrentStatsState) -> StreamState {
    match s {
        TorrentStatsState::Initializing { .. } => StreamState::Initializing,
        TorrentStatsState::Live => StreamState::Live,
        TorrentStatsState::Paused => StreamState::Paused,
        TorrentStatsState::Error => StreamState::Error,
    }
}

/// Checks whether at least one downloaded file for a torrent still exists on disk
/// with non-zero size (protecting against stale `Cached` badges after manual deletion).
pub(crate) fn has_cached_file_on_disk(
    download_dir: &std::path::Path,
    torrent_name: Option<&str>,
    relative_paths: &[PathBuf],
    file_progress: &[u64],
) -> bool {
    let safe_name = torrent_name.filter(|name| {
        !name.contains('/') && !name.contains('\\') && is_safe_relative_path(Path::new(name))
    });
    for (idx, rel) in relative_paths.iter().enumerate() {
        let progressed = file_progress.get(idx).copied().unwrap_or(0);
        if progressed == 0 || !is_safe_relative_path(rel) {
            continue;
        }
        let direct = download_dir.join(rel);
        if std::fs::metadata(&direct).is_ok_and(|m| m.len() > 0) {
            return true;
        }
        if let Some(name) = safe_name {
            let nested = download_dir.join(name).join(rel);
            if std::fs::metadata(&nested).is_ok_and(|m| m.len() > 0) {
                return true;
            }
        }
    }
    false
}

/// Bytes a torrent still has to download: its selected files minus what is
/// on disk, or nothing when it is paused, finished or failed.
fn outstanding_of(stats: &TorrentStats) -> u64 {
    // While initializing, `total_bytes` is the whole torrent, not the
    // selected files: count it once it is live.
    if stats.finished || !matches!(stats.state, TorrentStatsState::Live) {
        return 0;
    }
    stats.total_bytes.saturating_sub(stats.progress_bytes)
}

impl RqbitEngine {
    /// Creates the session and starts the HTTP stream server on `0.0.0.0`
    /// (accessible locally via `127.0.0.1` and from LAN devices for casting).
    ///
    /// Must be called inside a Tokio runtime.
    pub async fn start(config: EngineConfig) -> Result<Self, TorrentError> {
        std::fs::create_dir_all(&config.download_dir)
            .map_err(|e| TorrentError::Engine(format!("can't create download dir: {e}")))?;
        let session_dir = config
            .persist_session
            .then(|| persist::session_dir(&config.download_dir));
        // Everything saved comes back paused (no network before the kill switch is
        // set up); downloads that were running are resumed below.
        let (was_running, saved_downloads, saved_backups) = match &session_dir {
            Some(dir) => (
                persist::pause_saved_torrents(dir),
                persist::load_downloads(dir),
                persist::load_backups(dir),
            ),
            None => Default::default(),
        };
        let session_opts = |listen_port: u16| {
            let mut opts = SessionOptions {
                // Peers connect over TCP and uTP (most other clients prefer uTP).
                listen: Some(ListenerOptions {
                    mode: ListenerMode::TcpAndUtp,
                    listen_addr: (Ipv6Addr::UNSPECIFIED, listen_port).into(),
                    enable_upnp_port_forwarding: config.enable_upnp,
                    ..Default::default()
                }),
                // No saved DHT state: avoids colliding on a persisted UDP port (e.g.
                // 61444, os error 10048) across quick restarts or several instances.
                dht: Some(DhtSessionConfig {
                    persistence: None,
                    ..Default::default()
                }),
                persistence: session_dir
                    .clone()
                    .map(|folder| SessionPersistenceConfig::Json {
                        folder: Some(folder),
                    }),
                fastresume: session_dir.is_some(),
                seed_peer_retry_interval: config.seed_retry_interval,
                lost_peer_retry_interval: config.lost_peer_retry_interval,
                runtime_worker_threads: Some(BLOCKING_SLOTS),
                ..Default::default()
            };
            opts.ratelimits.download_bps = config.download_limit_bps.and_then(NonZeroU32::new);
            opts.ratelimits.upload_bps = config.upload_limit_bps.and_then(NonZeroU32::new);
            opts
        };
        let session = start_session(
            &config.download_dir,
            config.listen_port_range.clone(),
            session_opts,
        )
        .await?;

        let listener = TcpListener::bind(("0.0.0.0", config.http_port))
            .await
            .map_err(|e| TorrentError::Engine(format!("can't bind stream server: {e}")))?;
        let port = listener
            .local_addr()
            .map_err(|e| TorrentError::Engine(e.to_string()))?
            .port();
        let subtitles = Arc::new(RwLock::new(HashMap::new()));
        let session_token: Arc<str> = Arc::from(random_hex(16));
        let cancel = CancellationToken::new();
        let durations = DurationMap::default();
        let kill_switch = Arc::new(KillSwitch::default());
        kill_switch.set_interface(config.kill_switch_interface.clone());
        tokio::spawn(watch_kill_switch(
            session.clone(),
            Arc::clone(&kill_switch),
            cancel.clone(),
        ));
        let sharing = Arc::new(Sharing::new(config.share_finished));
        let priority = Arc::new(Priority::default());
        tokio::spawn(watch_priority(
            session.clone(),
            Arc::clone(&priority),
            cancel.clone(),
        ));
        tokio::spawn(pause_idle_finished(
            session.clone(),
            Arc::clone(&kill_switch),
            Arc::clone(&sharing),
            cancel.clone(),
        ));
        tokio::spawn({
            let state = ServerState {
                session: session.clone(),
                subtitles: subtitles.clone(),
                token: Arc::clone(&session_token),
                durations: Arc::clone(&durations),
            };
            let cancel = cancel.clone();
            async move {
                if let Err(e) = server::serve(state, listener, cancel).await {
                    tracing::error!(error = %e, "stream server stopped");
                }
            }
        });
        let server_url = format!("http://127.0.0.1:{port}");
        tracing::info!(target: "phoenix_progress::engine_initialized", "engine initialized");
        let engine = Self {
            session,
            download_dir: config.download_dir,
            server_url,
            session_token,
            subtitles,
            queued_downloads: Mutex::new(HashSet::new()),
            session_dir,
            backups: Mutex::new(HashSet::new()),
            priority,
            durations,
            kill_switch,
            sharing,
            next_sub_id: AtomicU64::new(1),
            cancel,
            metadata_timeout: config.metadata_timeout,
            storage_reserve: config.storage_reserve_bytes,
        };
        engine
            .adopt_restored(
                saved_downloads.as_ref(),
                &was_running,
                &saved_backups,
                config.keep_restored_streams,
            )
            .await;
        if !saved_backups.is_empty()
            && let Err(e) = engine.save_backups()
        {
            tracing::warn!(error = %e, "could not clear the backups list");
        }
        Ok(engine)
    }

    /// Sorts the torrents restored from the last run: saved downloads are marked as
    /// downloads again and resume if they were running (now, or once the kill switch
    /// interface is back); other restored torrents are earlier streams, deleted with
    /// their files unless the user keeps downloaded files. Backup sources the player
    /// never took (`backups`) are always deleted. Finished torrents that
    /// were running start again only when sharing is on ([`share::resume_restored`]).
    async fn adopt_restored(
        &self,
        saved_downloads: Option<&HashSet<String>>,
        was_running: &HashSet<String>,
        backups: &HashSet<String>,
        keep_streams: bool,
    ) {
        let restored: Vec<(usize, Arc<ManagedTorrent>)> = self
            .session
            .with_torrents(|iter| iter.map(|(id, h)| (id, Arc::clone(h))).collect());
        if restored.is_empty() {
            // A fresh session needs an explicit empty queue so ordinary temporary
            // streams can still be cleaned up after an interrupted first run.
            if let Some(dir) = &self.session_dir
                && let Err(e) = persist::initialize_downloads(dir)
            {
                tracing::warn!(error = %e, "could not initialize the downloads list");
            }
            return;
        }
        let mut downloads = HashSet::new();
        let mut resume = Vec::new();
        for (id, handle) in restored {
            let hash = handle.info_hash().as_string().to_ascii_lowercase();
            let running = was_running.contains(&hash);
            // If the ownership record is lost, protect every restored file.
            // Leave unknown entries paused until the user explicitly resumes them.
            if saved_downloads.is_none_or(|set| set.contains(&hash)) {
                downloads.insert(id);
                if running && saved_downloads.is_some() {
                    resume.push((id, handle, true));
                }
            } else if !keep_streams || backups.contains(&hash) {
                tracing::info!(torrent_id = id, "deleting a stream kept from the last run");
                if let Err(e) = self.session.delete(TorrentIdOrHash::Id(id), true).await {
                    tracing::warn!(torrent_id = id, error = %e, "couldn't delete a restored stream");
                }
            } else if running && self.sharing.is_on() {
                // A kept stream that was shared: shared again once it checks as finished.
                resume.push((id, handle, false));
            }
        }
        tracing::info!(
            downloads = downloads.len(),
            resuming = resume.len(),
            "restored torrents from the last run"
        );
        if let Ok(mut q) = self.queued_downloads.lock() {
            *q = downloads;
        }
        // Rewrite the list so downloads deleted outside the app drop out of it.
        if saved_downloads.is_some() {
            if let Err(e) = self.save_downloads() {
                tracing::warn!(error = %e, "could not refresh saved downloads");
            }
        } else {
            tracing::warn!("download ownership unavailable, preserving restored files");
        }
        if resume.is_empty() {
            return;
        }
        // Unpausing has to wait for the restore check of each torrent.
        let session = Arc::clone(&self.session);
        let ks = Arc::clone(&self.kill_switch);
        let sharing = Arc::clone(&self.sharing);
        tokio::spawn(async move {
            for (id, handle, is_download) in resume {
                if tokio::time::timeout(INIT_TIMEOUT, handle.wait_until_initialized())
                    .await
                    .is_err()
                {
                    continue;
                }
                let stats = handle.stats();
                if !matches!(stats.state, TorrentStatsState::Paused)
                    || !share::resume_restored(true, is_download, stats.finished, sharing.is_on())
                {
                    continue;
                }
                if ks.check_now().is_err() {
                    // Resumed by the kill switch watcher once the interface is back.
                    ks.set_tripped(true);
                    ks.remember_paused(id);
                    continue;
                }
                if let Err(e) = session.unpause(&handle).await {
                    tracing::warn!(torrent_id = id, error = %e, "couldn't resume a saved download");
                }
            }
        });
    }

    /// A running torrent's own (download, upload) limits in bytes/s, `None` where it has
    /// none; `None` overall when stream `id` isn't running. For tests and diagnostics.
    pub fn torrent_speed_limits(&self, id: &str) -> Option<(Option<u32>, Option<u32>)> {
        let (handle, _) = self.handle(id).ok()?;
        let live = handle.live()?;
        let limits = live.ratelimits();
        Some((
            limits.get_download_bps().map(NonZeroU32::get),
            limits.get_upload_bps().map(NonZeroU32::get),
        ))
    }

    /// Marks `stream`'s torrent as open in a player until `stop_stream`, so the idle check
    /// leaves it running. A finished torrent counts as idle until then, so the check may
    /// have paused it after `open_file` made sure it runs: start it again. (A pause still
    /// in flight is undone by the check itself, which looks again once it has paused.)
    async fn claim_stream(&self, stream: &StreamHandle) {
        let Ok((torrent, _)) = Self::parse_id(&stream.id) else {
            return;
        };
        self.sharing.opened(torrent);
        if let Some(h) = self.session.get(TorrentIdOrHash::Id(torrent))
            && matches!(h.stats().state, TorrentStatsState::Paused)
            && !self.kill_switch.is_tripped()
            && let Err(e) = self.session.unpause(&h).await
        {
            tracing::debug!(torrent_id = torrent, error = %e, "couldn't resume an opened stream");
        }
    }

    /// Saves the info-hashes of unclaimed backup sources, when the session is kept.
    fn save_backups(&self) -> Result<(), TorrentError> {
        let Some(dir) = &self.session_dir else {
            return Ok(());
        };
        // Held through the rename so snapshots are written in order.
        let hashes = self
            .backups
            .lock()
            .map_err(|_| TorrentError::Engine("backups list unavailable".into()))?;
        persist::save_backups(dir, &hashes)
            .map_err(|e| TorrentError::Engine(format!("could not save backups: {e}")))
    }

    /// Adds torrent `torrent` to the backups list or takes it off. Taking off a torrent
    /// that is gone (or was never listed) is not an error.
    fn set_backup(&self, torrent: usize, backup: bool) -> Result<(), TorrentError> {
        let Some(handle) = self.session.get(TorrentIdOrHash::Id(torrent)) else {
            return if backup {
                Err(TorrentError::UnknownStream(torrent.to_string()))
            } else {
                Ok(())
            };
        };
        let hash = handle.info_hash().as_string().to_ascii_lowercase();
        let changed = {
            let mut set = self
                .backups
                .lock()
                .map_err(|_| TorrentError::Engine("backups list unavailable".into()))?;
            if backup {
                set.insert(hash)
            } else {
                set.remove(&hash)
            }
        };
        if changed { self.save_backups() } else { Ok(()) }
    }

    /// Saves the info-hashes of background downloads, when the session is kept.
    fn save_downloads(&self) -> Result<(), TorrentError> {
        let Some(dir) = &self.session_dir else {
            return Ok(());
        };
        // Serialize the snapshot and its atomic rename with queue mutations.
        let ids = self
            .queued_downloads
            .lock()
            .map_err(|_| TorrentError::Engine("download queue unavailable".into()))?;
        let hashes = ids
            .iter()
            .filter_map(|id| self.session.get(TorrentIdOrHash::Id(*id)))
            .map(|h| h.info_hash().as_string().to_ascii_lowercase())
            .collect();
        persist::save_downloads(dir, &hashes)
            .map_err(|e| TorrentError::Engine(format!("could not save downloads: {e}")))
    }

    fn torrent_has_disk_data(&self, handle: &ManagedTorrent, file_progress: &[u64]) -> bool {
        let Ok(rel_paths) = handle.with_metadata(|m| {
            m.file_infos
                .iter()
                .map(|fi| fi.relative_filename.clone())
                .collect::<Vec<_>>()
        }) else {
            return false;
        };
        let name = handle.name();
        has_cached_file_on_disk(
            &self.download_dir,
            name.as_deref(),
            &rel_paths,
            file_progress,
        )
    }

    /// Stops the stream server and the session.
    pub async fn shutdown(&self) {
        self.cancel.cancel();
        self.session.stop().await;
    }

    /// Stream ids are `"{torrent_id}/{file_index}"`.
    fn parse_id(id: &str) -> Result<(usize, usize), TorrentError> {
        let unknown = || TorrentError::UnknownStream(id.into());
        let (t, f) = id.split_once('/').ok_or_else(unknown)?;
        Ok((
            t.parse().map_err(|_| unknown())?,
            f.parse().map_err(|_| unknown())?,
        ))
    }

    fn handle(&self, id: &str) -> Result<(Arc<ManagedTorrent>, usize), TorrentError> {
        let (torrent, file) = Self::parse_id(id)?;
        let handle = self
            .session
            .get(TorrentIdOrHash::Id(torrent))
            .ok_or_else(|| TorrentError::UnknownStream(id.into()))?;
        Ok((handle, file))
    }

    fn make_add_torrent(input: &TorrentInput) -> AddTorrent<'_> {
        match input {
            TorrentInput::Magnet(url) => AddTorrent::from_url(url.as_str()),
            TorrentInput::TorrentBytes(bytes) => AddTorrent::from_bytes(bytes.clone()),
        }
    }

    /// Extracts the BitTorrent v1 info-hash locally (no network I/O) so we can
    /// short-circuit `list_only` metadata resolution when the torrent is already
    /// managed in this session (cached movies, season-pack episode switches).
    fn input_info_hash(input: &TorrentInput) -> Option<Id20> {
        match input {
            TorrentInput::Magnet(url) => Magnet::parse(url.trim()).ok()?.as_id20(),
            TorrentInput::TorrentBytes(bytes) => torrent_from_bytes(bytes.as_slice())
                .ok()
                .map(|t| t.info_hash),
        }
    }

    /// Looks up an already-managed torrent matching `input` without hitting DHT/trackers.
    fn existing_for_input(&self, input: &TorrentInput) -> Option<(usize, Arc<ManagedTorrent>)> {
        let hash = Self::input_info_hash(input)?;
        self.session.with_torrents(|iter| {
            for (id, h) in iter {
                if h.info_hash() == hash {
                    return Some((id, Arc::clone(h)));
                }
            }
            None
        })
    }

    /// Free bytes on the download drive, `None` when the system can't tell.
    fn free_bytes(&self) -> Option<u64> {
        fs4::available_space(&self.download_dir).ok()
    }

    /// Bytes that running torrents other than `keep` still have to download
    /// (their selected files minus what is on disk). Paused and finished
    /// torrents don't grow, so they count nothing.
    fn outstanding_bytes(&self, keep: Option<usize>) -> u64 {
        self.session
            .with_torrents(|iter| iter.map(|(id, h)| (id, Arc::clone(h))).collect::<Vec<_>>())
            .into_iter()
            .filter(|(id, _)| Some(*id) != keep)
            .map(|(_, h)| outstanding_of(&h.stats()))
            .fold(0u64, u64::saturating_add)
    }

    /// Streams of this session whose data may be deleted to make room: every
    /// torrent except background downloads and `keep`, oldest first, with the
    /// bytes each holds on disk.
    fn reclaimable(&self, keep: Option<usize>) -> Vec<(usize, u64)> {
        let queued: HashSet<usize> = self
            .queued_downloads
            .lock()
            .map(|q| q.clone())
            .unwrap_or_default();
        let mut out: Vec<(usize, u64)> = self
            .session
            .with_torrents(|iter| iter.map(|(id, h)| (id, Arc::clone(h))).collect::<Vec<_>>())
            .into_iter()
            .filter(|(id, _)| Some(*id) != keep && !queued.contains(id))
            .filter_map(|(id, h)| {
                let stats = h.stats();
                (stats.progress_bytes > 0 && self.torrent_has_disk_data(&h, &stats.file_progress))
                    .then_some((id, stats.progress_bytes))
            })
            .collect();
        out.sort_by_key(|(id, _)| *id);
        out
    }

    /// Makes sure `needed` more bytes fit on the drive, next to what running
    /// torrents (streams and queued downloads) still have to download. With
    /// `free_space`, deletes earlier streams of this session (oldest first)
    /// until they do.
    async fn make_room(
        &self,
        needed: u64,
        keep: Option<usize>,
        free_space: bool,
    ) -> Result<(), TorrentError> {
        // Can't measure (unusual file system): don't block playback.
        let Some(free) = self.free_bytes() else {
            return Ok(());
        };
        let mut free = free.saturating_sub(self.outstanding_bytes(keep));
        if fits_in_free_space(needed, free, self.storage_reserve) {
            return Ok(());
        }
        if free_space {
            for (id, bytes) in self.reclaimable(keep) {
                tracing::info!(
                    torrent_id = id,
                    bytes,
                    needed,
                    free,
                    "deleting an earlier stream to make room"
                );
                if let Err(e) = self.delete_torrent(id, true).await {
                    tracing::warn!(torrent_id = id, error = %e, "couldn't delete an earlier stream");
                    continue;
                }
                if let Some(now) = self.free_bytes() {
                    free = now.saturating_sub(self.outstanding_bytes(keep));
                }
                if fits_in_free_space(needed, free, self.storage_reserve) {
                    return Ok(());
                }
            }
        }
        Err(TorrentError::NotEnoughSpace {
            needed,
            available: free.saturating_sub(self.storage_reserve),
        })
    }

    /// Refuses network work while the kill switch interface is down.
    fn ensure_network(&self) -> Result<(), TorrentError> {
        self.kill_switch
            .check_now()
            .map_err(TorrentError::KillSwitch)
    }

    async fn with_timeout<T>(
        &self,
        fut: impl std::future::Future<Output = anyhow::Result<T>>,
    ) -> Result<T, TorrentError> {
        match tokio::time::timeout(self.metadata_timeout, fut).await {
            Ok(r) => r.map_err(|e| TorrentError::Add(format!("{e:#}"))),
            Err(_) => Err(TorrentError::MetadataTimeout),
        }
    }

    /// Adds or reuses the torrent, picks the file (`file_index`, else the best
    /// video), makes room for it and starts downloading it. Shared by streams and
    /// background downloads.
    async fn open_file(
        &self,
        input: &TorrentInput,
        hint: &FileHint,
        file_index: Option<usize>,
        free_space: bool,
    ) -> Result<StreamHandle, TorrentError> {
        validate_input(input)?;
        self.ensure_network()?;
        let choose = |files: &[FileEntry]| -> Result<usize, TorrentError> {
            match file_index {
                Some(i) if files.iter().any(|f| f.index == i) => Ok(i),
                _ => pick_video_file(files, hint).ok_or_else(|| {
                    if hint.season_episode.is_some()
                        && files.iter().any(|f| phoenix_core::is_video_file(&f.path))
                    {
                        TorrentError::EpisodeFileRequired
                    } else {
                        TorrentError::NoVideoFile
                    }
                }),
            }
        };
        let size_of = |files: &[FileEntry], chosen: usize| -> u64 {
            files
                .iter()
                .find(|f| f.index == chosen)
                .map_or(0, |f| f.size)
        };

        // Fast path: if this torrent is already in the session (cached replay or next
        // episode of a season pack), reuse it directly without a `list_only` network
        // round-trip (`librqbit` resolves magnets over the swarm before checking `db`).
        let (id, handle, files) = if let Some((existing_id, existing_h)) =
            self.existing_for_input(input)
        {
            let files = existing_h.with_metadata(|m| file_list(&m.info))?;
            let stats = existing_h.stats();
            if stats.progress_bytes > 0
                && !self.torrent_has_disk_data(&existing_h, &stats.file_progress)
            {
                let chosen = choose(&files)?;
                self.make_room(size_of(&files, chosen), Some(existing_id), free_space)
                    .await?;
                let _ = self.delete_torrent(existing_id, false).await;
                let added = self
                    .with_timeout(self.session.add_torrent(
                        Self::make_add_torrent(input),
                        Some(AddTorrentOptions {
                            only_files: Some(vec![chosen]),
                            overwrite: true,
                            ..Default::default()
                        }),
                    ))
                    .await?;
                match added {
                    AddTorrentResponse::Added(new_id, new_h)
                    | AddTorrentResponse::AlreadyManaged(new_id, new_h) => {
                        let new_files = new_h.with_metadata(|m| file_list(&m.info))?;
                        (new_id, new_h, new_files)
                    }
                    AddTorrentResponse::ListOnly(_) => {
                        return Err(TorrentError::Engine("unexpected list-only response".into()));
                    }
                }
            } else {
                // Already in the session (replay, next episode of a pack): only the
                // part of the file not on disk yet needs room.
                let chosen = choose(&files)?;
                let have = stats.file_progress.get(chosen).copied().unwrap_or(0);
                self.make_room(
                    size_of(&files, chosen).saturating_sub(have),
                    Some(existing_id),
                    free_space,
                )
                .await?;
                (existing_id, existing_h, files)
            }
        } else {
            let listed = self
                .with_timeout(self.session.add_torrent(
                    Self::make_add_torrent(input),
                    Some(AddTorrentOptions {
                        list_only: true,
                        ..Default::default()
                    }),
                ))
                .await?;

            match listed {
                AddTorrentResponse::ListOnly(list) => {
                    let files = file_list(&list.info);
                    let chosen = choose(&files)?;
                    self.make_room(size_of(&files, chosen), None, free_space)
                        .await?;
                    // Seed the new torrent immediately with every peer that answered during
                    // metadata resolution instead of waiting for a second tracker/DHT wave.
                    let initial_peers = (!list.seen_peers.is_empty()).then_some(list.seen_peers);
                    let added = self
                        .with_timeout(self.session.add_torrent(
                            AddTorrent::from_bytes(list.torrent_bytes),
                            Some(AddTorrentOptions {
                                only_files: Some(vec![chosen]),
                                overwrite: true,
                                initial_peers,
                                ..Default::default()
                            }),
                        ))
                        .await?;
                    match added {
                        AddTorrentResponse::Added(id, h)
                        | AddTorrentResponse::AlreadyManaged(id, h) => (id, h, files),
                        AddTorrentResponse::ListOnly(_) => {
                            return Err(TorrentError::Engine(
                                "unexpected list-only response".into(),
                            ));
                        }
                    }
                }
                AddTorrentResponse::AlreadyManaged(id, h) | AddTorrentResponse::Added(id, h) => {
                    let files = h.with_metadata(|m| file_list(&m.info))?;
                    (id, h, files)
                }
            }
        };

        let chosen = choose(&files)?;
        tokio::time::timeout(INIT_TIMEOUT, handle.wait_until_initialized())
            .await
            .map_err(|_| TorrentError::Engine("torrent took too long to initialize".into()))??;

        tracing::info!(target: "phoenix_progress::metadata_received", "metadata received");
        let mut only: HashSet<usize> = handle
            .only_files()
            .unwrap_or_default()
            .into_iter()
            .collect();
        if only.insert(chosen) {
            self.session.update_only_files(&handle, &only).await?;
        }
        if matches!(handle.stats().state, TorrentStatsState::Paused) {
            let _ = self.session.unpause(&handle).await;
        }
        let file = files
            .iter()
            .find(|f| f.index == chosen)
            .cloned()
            .ok_or(TorrentError::NoVideoFile)?;

        tracing::info!(target: "phoenix_progress::stream_ready", "stream ready");
        Ok(StreamHandle {
            id: format!("{id}/{chosen}"),
            info_hash: handle.info_hash().as_string(),
            torrent_name: handle.name(),
            url: format!(
                "{}/s/{}/stream/{id}/{chosen}",
                self.server_url, self.session_token
            ),
            file,
            files,
        })
    }
}

/// Polls the kill switch interface; pauses everything while it is down and resumes
/// what it paused once it is back (or the kill switch is turned off).
async fn watch_kill_switch(session: Arc<Session>, ks: Arc<KillSwitch>, cancel: CancellationToken) {
    let mut tick = tokio::time::interval(KILL_SWITCH_POLL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = cancel.cancelled() => return,
            _ = tick.tick() => {}
        }
        let down = match ks.interface() {
            Some(name) => {
                let ifaces = tokio::task::spawn_blocking(list_network_interfaces)
                    .await
                    .unwrap_or_default();
                (!interface_online(&ifaces, &name)).then_some(name)
            }
            None => None,
        };
        match down {
            Some(name) => {
                if !ks.is_tripped() {
                    tracing::warn!(interface = %name, "VPN kill switch: interface down, pausing all torrents");
                    ks.set_tripped(true);
                }
                let handles: Vec<(usize, Arc<ManagedTorrent>)> =
                    session.with_torrents(|iter| iter.map(|(id, h)| (id, Arc::clone(h))).collect());
                for (id, h) in handles {
                    if matches!(h.stats().state, TorrentStatsState::Paused) {
                        continue;
                    }
                    match session.pause(&h).await {
                        Ok(()) => ks.remember_paused(id),
                        Err(e) => {
                            tracing::debug!(torrent_id = id, error = %e, "kill switch couldn't pause yet");
                        }
                    }
                }
            }
            None if ks.is_tripped() => {
                ks.set_tripped(false);
                let ids = ks.take_paused();
                tracing::warn!(
                    resumed = ids.len(),
                    "VPN kill switch: interface back, resuming torrents"
                );
                for id in ids {
                    if let Some(h) = session.get(TorrentIdOrHash::Id(id))
                        && matches!(h.stats().state, TorrentStatsState::Paused)
                        && let Err(e) = session.unpause(&h).await
                    {
                        tracing::warn!(torrent_id = id, error = %e, "kill switch couldn't resume torrent");
                    }
                }
            }
            None => {}
        }
    }
}

/// Keeps bandwidth priority in force every second: a torrent that resumed (user, kill
/// switch, sharing) has a fresh live state without a limit, and a hold that wasn't
/// renewed ends here.
async fn watch_priority(session: Arc<Session>, priority: Arc<Priority>, cancel: CancellationToken) {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = cancel.cancelled() => return,
            _ = tick.tick() => {}
        }
        if priority.busy() {
            apply_priority(&session, &priority);
        }
    }
}

/// Slows down or restores running torrents as [`Priority::plan`] says.
fn apply_priority(session: &Session, priority: &Priority) {
    let live: Vec<_> = session.with_torrents(|iter| {
        iter.filter_map(|(id, h)| h.live().map(|l| (id, h.info_hash(), l)))
            .collect()
    });
    let running: Vec<(usize, Id20)> = live.iter().map(|(id, hash, _)| (*id, *hash)).collect();
    let plan = priority.plan(&running, std::time::Instant::now());
    for (id, _, l) in &live {
        let limits = if plan.throttle.contains(id) {
            (
                NonZeroU32::new(YIELD_DOWNLOAD_BPS),
                NonZeroU32::new(YIELD_UPLOAD_BPS),
            )
        } else if plan.restore.contains(id) {
            (None, None)
        } else {
            continue;
        };
        set_torrent_limits(l.ratelimits(), limits.0, limits.1);
    }
}

/// Sets a torrent's own limits, only where they change: setting one starts a full new
/// token bucket, which would let a second's worth through again.
fn set_torrent_limits(
    limits: &librqbit::limits::Limits,
    down: Option<NonZeroU32>,
    up: Option<NonZeroU32>,
) {
    if limits.get_download_bps() != down {
        limits.set_download_bps(down);
    }
    if limits.get_upload_bps() != up {
        limits.set_upload_bps(up);
    }
}

/// With sharing off, pauses finished torrents that no player has open (a background
/// download that just finished, mostly), so they stop uploading.
async fn pause_idle_finished(
    session: Arc<Session>,
    ks: Arc<KillSwitch>,
    sharing: Arc<Sharing>,
    cancel: CancellationToken,
) {
    let mut tick = tokio::time::interval(share::IDLE_CHECK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = cancel.cancelled() => return,
            _ = tick.tick() => {}
        }
        // The kill switch holds everything paused already.
        if sharing.is_on() || ks.is_tripped() {
            continue;
        }
        pause_finished_unwatched(&session, &sharing).await;
    }
}

/// Pauses every running, finished torrent no player has open (sharing off).
async fn pause_finished_unwatched(session: &Arc<Session>, sharing: &Sharing) {
    let handles: Vec<(usize, Arc<ManagedTorrent>)> =
        session.with_torrents(|iter| iter.map(|(id, h)| (id, Arc::clone(h))).collect());
    for (id, h) in handles {
        let stats = h.stats();
        let running = matches!(stats.state, TorrentStatsState::Live);
        if !share::pause_when_idle(
            running,
            stats.finished,
            sharing.is_open(id),
            sharing.is_on(),
        ) {
            continue;
        }
        tracing::info!(torrent_id = id, "finished and not shared: pausing");
        if let Err(e) = session.pause(&h).await {
            tracing::debug!(torrent_id = id, error = %e, "couldn't pause a finished torrent");
            continue;
        }
        // A player opened it while it was being paused (`claim_stream` looked before
        // this pause landed): it has to keep running.
        if sharing.is_open(id)
            && let Err(e) = session.unpause(&h).await
        {
            tracing::debug!(torrent_id = id, error = %e, "couldn't resume an opened stream");
        }
    }
}

impl Drop for RqbitEngine {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[async_trait]
impl TorrentEngine for RqbitEngine {
    async fn list_files(&self, input: &TorrentInput) -> Result<TorrentListing, TorrentError> {
        validate_input(input)?;
        self.ensure_network()?;
        if let Some((_, h)) = self.existing_for_input(input)
            && let Ok(files) = h.with_metadata(|m| file_list(&m.info))
        {
            return Ok(TorrentListing {
                name: h.name(),
                files,
            });
        }

        let listed = self
            .with_timeout(self.session.add_torrent(
                Self::make_add_torrent(input),
                Some(AddTorrentOptions {
                    list_only: true,
                    ..Default::default()
                }),
            ))
            .await?;

        match listed {
            AddTorrentResponse::ListOnly(list) => Ok(TorrentListing {
                name: list.info.name().map(|n| n.into_owned()),
                files: file_list(&list.info),
            }),
            AddTorrentResponse::AlreadyManaged(_, h) | AddTorrentResponse::Added(_, h) => {
                let files = h.with_metadata(|m| file_list(&m.info))?;
                Ok(TorrentListing {
                    name: h.name(),
                    files,
                })
            }
        }
    }

    async fn start_stream_input(
        &self,
        input: &TorrentInput,
        hint: &FileHint,
        file_index: Option<usize>,
        free_space: bool,
    ) -> Result<StreamHandle, TorrentError> {
        let handle = self.open_file(input, hint, file_index, free_space).await?;
        self.claim_stream(&handle).await;
        Ok(handle)
    }

    async fn queue_download_input(
        &self,
        input: &TorrentInput,
        hint: &FileHint,
        file_index: Option<usize>,
    ) -> Result<String, TorrentError> {
        let h = self.open_file(input, hint, file_index, false).await?;
        if let Ok((torrent_id, _)) = Self::parse_id(&h.id)
            && let Ok(mut queued) = self.queued_downloads.lock()
        {
            queued.insert(torrent_id);
        }
        self.save_downloads()?;
        Ok(h.torrent_name.unwrap_or(h.file.path))
    }

    fn storage_space(&self) -> StorageSpace {
        StorageSpace {
            free_bytes: self
                .free_bytes()
                .map(|f| f.saturating_sub(self.outstanding_bytes(None))),
            reclaimable_bytes: self.reclaimable(None).iter().map(|(_, b)| b).sum(),
            reserve_bytes: self.storage_reserve,
        }
    }

    fn stats(&self, id: &str) -> Result<StreamStats, TorrentError> {
        let (handle, chosen) = self.handle(id)?;
        let stats = handle.stats();
        let state = map_state(stats.state);
        let file_size = handle
            .with_metadata(|m| m.file_infos.get(chosen).map(|f| f.len).unwrap_or(0))
            .unwrap_or(0);
        let (down, up, live, seen) = stats
            .live
            .as_ref()
            .map(|l| {
                let p = &l.snapshot.peer_stats;
                (
                    l.download_speed.mbps * MIB,
                    l.upload_speed.mbps * MIB,
                    p.live,
                    p.seen,
                )
            })
            .unwrap_or_default();
        Ok(StreamStats {
            state,
            file_downloaded: stats.file_progress.get(chosen).copied().unwrap_or(0),
            file_size,
            download_bps: down,
            upload_bps: up,
            peers_live: live,
            peers_seen: seen,
            error: stats.error,
        })
    }

    fn file_pieces(&self, id: &str, slices: usize) -> Result<Option<Vec<u8>>, TorrentError> {
        let (handle, chosen) = self.handle(id)?;
        let layout = handle
            .with_metadata(|m| {
                let lengths = m.lengths();
                m.file_infos.get(chosen).map(|f| FileLayout {
                    piece_len: u64::from(lengths.default_piece_length()),
                    total_len: lengths.total_length(),
                    file_offset: f.offset_in_torrent,
                    file_len: f.len,
                })
            })
            .ok()
            .flatten();
        let Some(layout) = layout else {
            return Ok(None);
        };
        // The only public way to the piece bitfield; it fails while the torrent is
        // still opening, which the seek bar shows as "not known yet".
        let api = librqbit::Api::new(self.session.clone(), None);
        let Ok((haves, _)) = api.api_dump_haves(TorrentIdOrHash::Id(handle.id())) else {
            return Ok(None);
        };
        let bytes = haves.as_raw_slice();
        Ok(Some(coverage_slices(layout, slices, |p| {
            bit_msb0(bytes, p)
        })))
    }

    fn file_path(&self, id: &str) -> Result<Option<PathBuf>, TorrentError> {
        let (handle, chosen) = self.handle(id)?;
        let relative = handle
            .with_metadata(|m| {
                m.file_infos
                    .get(chosen)
                    .map(|f| f.relative_filename.clone())
            })
            .ok()
            .flatten();
        // The same join librqbit's file storage makes.
        Ok(relative
            .filter(|r| is_safe_relative_path(r))
            .map(|r| handle.output_folder().join(r)))
    }

    async fn warm_stream(
        &self,
        id: &str,
        ranges: &[std::ops::Range<u64>],
        timeout: Duration,
    ) -> Result<bool, TorrentError> {
        let (handle, file) = self.handle(id)?;
        let open = |range: std::ops::Range<u64>| {
            let handle = Arc::clone(&handle);
            async move {
                let demand = crate::warm::warm_demand(&range);
                handle.stream_from(file, range.start, demand).await
            }
        };
        Ok(crate::warm::read_ranges(open, ranges, timeout).await)
    }

    fn mark_backup(&self, id: &str, backup: bool) -> Result<(), TorrentError> {
        let (torrent, _) = Self::parse_id(id)?;
        self.set_backup(torrent, backup)
    }

    fn hold_priority(&self, streams: &[String], magnets: &[String]) -> Result<bool, TorrentError> {
        let mut keep = Keep::default();
        let mut readable = true;
        for id in streams {
            match Self::parse_id(id) {
                Ok((torrent, _)) => {
                    keep.torrents.insert(torrent);
                }
                Err(_) => readable = false,
            }
        }
        for magnet in magnets {
            match Magnet::parse(magnet.trim()).ok().and_then(|m| m.as_id20()) {
                Some(hash) => {
                    keep.hashes.insert(hash);
                }
                None => readable = false,
            }
        }
        if !readable || keep.is_empty() {
            self.release_priority();
            return Ok(false);
        }
        self.priority.hold(keep, std::time::Instant::now());
        apply_priority(&self.session, &self.priority);
        Ok(true)
    }

    fn release_priority(&self) {
        self.priority.release();
        apply_priority(&self.session, &self.priority);
    }

    async fn stop_stream(&self, id: &str, delete_files: bool) -> Result<(), TorrentError> {
        let (torrent, _) = Self::parse_id(id)?;
        // Whatever happens to it now, it is no longer a backup waiting to be taken.
        if let Err(e) = self.set_backup(torrent, false) {
            tracing::warn!(error = %e, "could not clear a backup mark");
        }
        if self.sharing.closed(torrent) > 0 {
            // Another player stream (the next episode of a pack) still reads it.
            return Ok(());
        }
        let is_queued = self
            .queued_downloads
            .lock()
            .ok()
            .is_some_and(|q| q.contains(&torrent));
        if is_queued {
            // Preserve background downloads explicitly added via the Download button.
            return Ok(());
        }
        if delete_files {
            self.delete_torrent(torrent, true).await
        } else {
            // Keep downloaded files on disk and keep the torrent visible in Downloads
            // so `Cached` badges stay accurate, re-playing is instant, and Clear Cache
            // cleans it. Paused, unless it is finished and shared.
            let finished = self
                .session
                .get(TorrentIdOrHash::Id(torrent))
                .is_some_and(|h| h.stats().finished);
            if !share::keep_running_after_close(finished, self.sharing.is_on()) {
                let _ = self.pause_torrent(torrent).await;
            }
            Ok(())
        }
    }

    fn list_managed(&self) -> Vec<ManagedTorrentSummary> {
        // Snapshot handles under librqbit's session read lock, then drop the lock
        // before running stats/metadata/disk checks so adds/deletes never stall on I/O.
        let snapshot: Vec<(usize, Arc<ManagedTorrent>)> = self
            .session
            .with_torrents(|iter| iter.map(|(id, h)| (id, Arc::clone(h))).collect());
        snapshot
            .into_iter()
            .map(|(torrent_id, handle)| {
                let stats = handle.stats();
                let (down, up, live, seen) = stats
                    .live
                    .as_ref()
                    .map(|l| {
                        let p = &l.snapshot.peer_stats;
                        (
                            l.download_speed.mbps * MIB,
                            l.upload_speed.mbps * MIB,
                            p.live,
                            p.seen,
                        )
                    })
                    .unwrap_or_default();
                let files = handle
                    .with_metadata(|m| file_list(&m.info))
                    .unwrap_or_default();
                let downloaded_bytes = if stats.progress_bytes > 0
                    && !self.torrent_has_disk_data(&handle, &stats.file_progress)
                {
                    0
                } else {
                    stats.progress_bytes
                };
                let info_hash = handle.info_hash().as_string();
                let name = handle.name().unwrap_or_else(|| info_hash.clone());
                ManagedTorrentSummary {
                    torrent_id,
                    info_hash,
                    name,
                    state: map_state(stats.state),
                    downloaded_bytes,
                    total_bytes: stats.total_bytes,
                    download_bps: down,
                    upload_bps: up,
                    peers_live: live,
                    peers_seen: seen,
                    error: stats.error,
                    files,
                }
            })
            .collect()
    }

    async fn pause_torrent(&self, torrent_id: usize) -> Result<(), TorrentError> {
        self.kill_switch.forget(torrent_id);
        let handle = self
            .session
            .get(TorrentIdOrHash::Id(torrent_id))
            .ok_or_else(|| TorrentError::UnknownStream(torrent_id.to_string()))?;
        self.session.pause(&handle).await?;
        Ok(())
    }

    async fn resume_torrent(&self, torrent_id: usize) -> Result<(), TorrentError> {
        self.ensure_network()?;
        let handle = self
            .session
            .get(TorrentIdOrHash::Id(torrent_id))
            .ok_or_else(|| TorrentError::UnknownStream(torrent_id.to_string()))?;
        self.session.unpause(&handle).await?;
        Ok(())
    }

    async fn delete_torrent(
        &self,
        torrent_id: usize,
        delete_files: bool,
    ) -> Result<(), TorrentError> {
        if let Ok(mut queued) = self.queued_downloads.lock() {
            queued.remove(&torrent_id);
        }
        self.kill_switch.forget(torrent_id);
        self.sharing.forget(torrent_id);
        if let Ok(mut d) = self.durations.write() {
            d.retain(|(t, _), _| *t != torrent_id);
        }
        let result = self
            .session
            .delete(TorrentIdOrHash::Id(torrent_id), delete_files)
            .await;
        self.save_downloads()?;
        result?;
        Ok(())
    }

    async fn clear_all_torrents(&self, delete_files: bool) -> Result<(), TorrentError> {
        if let Ok(mut queued) = self.queued_downloads.lock() {
            queued.clear();
        }
        let _ = self.kill_switch.take_paused();
        self.sharing.forget_all();
        if let Ok(mut d) = self.durations.write() {
            d.clear();
        }
        let ids: Vec<usize> = self
            .session
            .with_torrents(|iter| iter.map(|(id, _)| id).collect());
        let mut set = tokio::task::JoinSet::new();
        for id in ids {
            let session = Arc::clone(&self.session);
            set.spawn(async move {
                if let Err(e) = session
                    .delete(TorrentIdOrHash::Id(id), delete_files)
                    .await
                {
                    tracing::warn!(torrent_id = id, error = %e, "failed removing torrent during cache clear");
                }
            });
        }
        while set.join_next().await.is_some() {}
        self.save_downloads()?;
        Ok(())
    }

    fn set_rate_limits(&self, download_bps: Option<u32>, upload_bps: Option<u32>) {
        self.session
            .ratelimits
            .set_download_bps(download_bps.and_then(NonZeroU32::new));
        self.session
            .ratelimits
            .set_upload_bps(upload_bps.and_then(NonZeroU32::new));
    }

    fn register_subtitle(&self, mut vtt_content: String) -> String {
        if vtt_content.len() > MAX_SUBTITLE_BYTES {
            let mut end = MAX_SUBTITLE_BYTES;
            while end > 0 && !vtt_content.is_char_boundary(end) {
                end -= 1;
            }
            vtt_content.truncate(end);
        }
        let id = self.next_sub_id.fetch_add(1, Ordering::Relaxed);
        let token = format!("sub-{id}-{}", random_hex(8));
        if let Ok(mut map) = self.subtitles.write() {
            // Keep memory bounded if many subtitles are tried in one session.
            if map.len() > 32 {
                map.clear();
            }
            map.insert(token.clone(), vtt_content);
        }
        format!(
            "{}/s/{}/subtitle/{token}.vtt",
            self.server_url, self.session_token
        )
    }

    fn lan_url_for(&self, local_url: &str) -> Option<String> {
        let ip = local_lan_ipv4()?;
        Some(rewrite_url_for_lan(local_url, ip))
    }

    fn server_url(&self) -> &str {
        &self.server_url
    }

    fn set_stream_duration(&self, id: &str, duration_secs: f64) {
        if !duration_secs.is_finite() || duration_secs < 1.0 {
            return;
        }
        if let Ok(key) = Self::parse_id(id)
            && let Ok(mut d) = self.durations.write()
        {
            d.insert(key, duration_secs);
        }
    }

    fn set_kill_switch(&self, interface: Option<String>) {
        self.kill_switch.set_interface(interface);
    }

    fn kill_switch_status(&self) -> KillSwitchStatus {
        self.kill_switch.status()
    }

    async fn set_sharing(&self, on: bool) {
        if !self.sharing.set(on) {
            return;
        }
        tracing::info!(on, "sharing finished torrents");
        if !on {
            pause_finished_unwatched(&self.session, &self.sharing).await;
            return;
        }
        let handles: Vec<(usize, Arc<ManagedTorrent>)> = self
            .session
            .with_torrents(|iter| iter.map(|(id, h)| (id, Arc::clone(h))).collect());
        for (id, h) in handles {
            let stats = h.stats();
            if !stats.finished || !matches!(stats.state, TorrentStatsState::Paused) {
                continue;
            }
            if self.kill_switch.check_now().is_err() {
                // Started by the kill switch watcher once the interface is back.
                self.kill_switch.set_tripped(true);
                self.kill_switch.remember_paused(id);
                continue;
            }
            if let Err(e) = self.session.unpause(&h).await {
                tracing::warn!(torrent_id = id, error = %e, "couldn't start sharing a torrent");
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A socket bound the way librqbit binds its listeners (dual-stack `[::]`; TCP with
    /// address reuse).
    fn like_librqbit(ty: socket2::Type, proto: socket2::Protocol) -> (socket2::Socket, u16) {
        let s = socket2::Socket::new(socket2::Domain::IPV6, ty, Some(proto)).unwrap();
        s.set_only_v6(false).unwrap();
        if proto == socket2::Protocol::TCP {
            s.set_reuse_address(true).unwrap();
        }
        s.bind(&SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)).into())
            .unwrap();
        let port = s.local_addr().unwrap().as_socket().unwrap().port();
        (s, port)
    }

    // A second app instance (dual-stack sockets) used to look free to an IPv4 probe, and
    // the new session then shared its TCP port and had no uTP.
    #[test]
    fn listen_ports_another_instance_holds_are_skipped() {
        let (tcp, tcp_port) = like_librqbit(socket2::Type::STREAM, socket2::Protocol::TCP);
        tcp.listen(8).unwrap();
        assert!(listen_port_candidates(Some(tcp_port..tcp_port + 1)).is_empty());

        let (_udp, udp_port) = like_librqbit(socket2::Type::DGRAM, socket2::Protocol::UDP);
        assert!(listen_port_candidates(Some(udp_port..udp_port + 1)).is_empty());

        assert_eq!(listen_port_candidates(None), vec![0]);
    }

    fn stats_of(
        state: TorrentStatsState,
        total: u64,
        progress: u64,
        finished: bool,
    ) -> TorrentStats {
        TorrentStats {
            state,
            file_progress: Vec::new(),
            error: None,
            progress_bytes: progress,
            uploaded_bytes: 0,
            total_bytes: total,
            finished,
            live: None,
        }
    }

    #[test]
    fn only_running_torrents_still_need_space() {
        // A running download still claims what it hasn't fetched yet.
        assert_eq!(
            outstanding_of(&stats_of(TorrentStatsState::Live, 1000, 300, false)),
            700
        );
        // Paused, finished, failed or still initializing: nothing more is written.
        assert_eq!(
            outstanding_of(&stats_of(TorrentStatsState::Paused, 1000, 300, false)),
            0
        );
        assert_eq!(
            outstanding_of(&stats_of(TorrentStatsState::Live, 1000, 1000, true)),
            0
        );
        assert_eq!(
            outstanding_of(&stats_of(TorrentStatsState::Error, 1000, 0, false)),
            0
        );
        assert_eq!(
            outstanding_of(&stats_of(
                TorrentStatsState::Initializing { paused: false },
                1000,
                0,
                false
            )),
            0
        );
    }

    #[test]
    fn rewrites_loopback_to_lan_ip() {
        let ip = Ipv4Addr::new(192, 168, 1, 42);
        assert_eq!(
            rewrite_url_for_lan("http://127.0.0.1:54321/stream/0/2", ip),
            "http://192.168.1.42:54321/stream/0/2"
        );
        assert_eq!(
            rewrite_url_for_lan("http://localhost:8080/subtitle/sub-1.vtt", ip),
            "http://192.168.1.42:8080/subtitle/sub-1.vtt"
        );
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn cached_file_check_handles_single_nested_deleted_and_zero_progress() {
        let root = std::env::temp_dir().join(format!(
            "phoenix-torrent-cache-check-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("MyMovie")).expect("create nested dir");

        let single = root.join("movie.mkv");
        let nested = root.join("MyMovie").join("video.mp4");
        std::fs::write(&single, b"data").expect("write single");
        std::fs::write(&nested, b"data").expect("write nested");

        assert!(has_cached_file_on_disk(
            &root,
            None,
            &[PathBuf::from("movie.mkv")],
            &[4]
        ));
        assert!(has_cached_file_on_disk(
            &root,
            Some("MyMovie"),
            &[PathBuf::from("video.mp4")],
            &[4]
        ));
        // Zero downloaded progress must NOT report as cached even if a file exists on disk.
        assert!(!has_cached_file_on_disk(
            &root,
            None,
            &[PathBuf::from("movie.mkv")],
            &[0]
        ));

        // Deleting the file on disk immediately clears the cached flag.
        std::fs::remove_file(&single).expect("remove single");
        assert!(!has_cached_file_on_disk(
            &root,
            None,
            &[PathBuf::from("movie.mkv")],
            &[4]
        ));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn extracts_info_hash_from_magnet_without_network() {
        let hex = "0123456789abcdef0123456789abcdef01234567";
        let magnet = format!("magnet:?xt=urn:btih:{hex}&dn=Example");
        let parsed = RqbitEngine::input_info_hash(&TorrentInput::Magnet(magnet));
        assert_eq!(parsed.map(|h| h.as_string()), Some(hex.to_owned()));
        assert_eq!(
            RqbitEngine::input_info_hash(&TorrentInput::Magnet("not-a-magnet".into())),
            None
        );
    }

    #[test]
    fn validate_input_blocks_ssrf_and_invalid_schemes() {
        let valid_magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567";
        assert!(validate_input(&TorrentInput::Magnet(valid_magnet.into())).is_ok());
        assert!(
            validate_input(&TorrentInput::Magnet(
                "https://releases.ubuntu.com/test.torrent".into()
            ))
            .is_ok()
        );
        assert!(validate_input(&TorrentInput::Magnet("file:///etc/passwd".into())).is_err());
        assert!(
            validate_input(&TorrentInput::Magnet(
                "http://127.0.0.1:8080/a.torrent".into()
            ))
            .is_err()
        );
        assert!(
            validate_input(&TorrentInput::Magnet(
                "http://localhost:9000/a.torrent".into()
            ))
            .is_err()
        );
        assert!(
            validate_input(&TorrentInput::Magnet(
                "http://169.254.169.254/latest/meta-data/".into()
            ))
            .is_err()
        );
        assert!(
            validate_input(&TorrentInput::Magnet("http://[::1]:8080/a.torrent".into())).is_err()
        );
        assert!(validate_input(&TorrentInput::TorrentBytes(Vec::new())).is_err());
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn cached_file_check_rejects_path_traversal() {
        let root =
            std::env::temp_dir().join(format!("phoenix-torrent-traversal-{}", std::process::id()));
        let sub = root.join("cache");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&sub).expect("create cache dir");
        std::fs::write(root.join("outside.mkv"), b"secret").expect("write outside");

        assert!(!has_cached_file_on_disk(
            &sub,
            None,
            &[PathBuf::from("../outside.mkv")],
            &[6]
        ));
        assert!(!has_cached_file_on_disk(
            &sub,
            Some(".."),
            &[PathBuf::from("outside.mkv")],
            &[6]
        ));

        let _ = std::fs::remove_dir_all(&root);
    }

    // The idle check (finished, nobody watching, sharing off) could pause a finished
    // torrent after `open_file` had made sure it runs but before the stream was marked
    // open; nothing started it again, so the player's stream stayed paused.
    #[tokio::test(flavor = "multi_thread")]
    #[allow(clippy::unwrap_used)]
    async fn a_stream_paused_by_the_idle_check_while_opening_runs_again() {
        let dir = std::env::temp_dir().join(format!("phoenix-claim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Sintel.Test.mkv");
        let data: Vec<u8> = (0..(2 * 1024 * 1024 + 77))
            .map(|i| (i % 251) as u8)
            .collect();
        std::fs::write(&path, &data).unwrap();
        let torrent = librqbit::create_torrent(
            &path,
            librqbit::CreateTorrentOptions::default(),
            &librqbit::spawn_utils::BlockingSpawner::new(1),
        )
        .await
        .unwrap()
        .as_bytes()
        .unwrap()
        .to_vec();
        let mut cfg = crate::EngineConfig::new(&dir);
        cfg.enable_upnp = false;
        cfg.listen_port_range = None;
        cfg.share_finished = false;
        let engine = RqbitEngine::start(cfg).await.unwrap();

        let stream = engine
            .open_file(
                &TorrentInput::TorrentBytes(torrent),
                &phoenix_core::FileHint::default(),
                None,
                false,
            )
            .await
            .unwrap();
        // The idle check lands between the two steps of `start_stream_input`.
        pause_finished_unwatched(&engine.session, &engine.sharing).await;
        assert!(
            engine.torrent_speed_limits(&stream.id).is_none(),
            "paused by the check"
        );
        engine.claim_stream(&stream).await;
        assert!(
            engine.torrent_speed_limits(&stream.id).is_some(),
            "the opened stream runs again"
        );

        engine.shutdown().await;
        drop(engine);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
