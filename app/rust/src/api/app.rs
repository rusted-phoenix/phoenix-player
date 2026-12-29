//! App lifecycle: one global state with its own Tokio runtime.

use anyhow::{bail, Context, Result};
use phoenix_cast::PhoenixCastManager;
use phoenix_catalog::CatalogClient;
use phoenix_secrets::SecretStore;
use phoenix_sources::{SourceAggregator, SourcesConfig};
use phoenix_store::{AppStore, JsonFileStore, StoredSettings};
use phoenix_subtitles::{OpenSubtitlesComProvider, OpenSubtitlesV3Provider};
use phoenix_torrent::{EngineConfig, RqbitEngine, TorrentEngine};
use phoenix_trakt::TraktAccount;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex, OnceLock, RwLock};

pub(crate) fn compute_rate_limits(settings: &StoredSettings) -> (Option<u32>, Option<u32>) {
    let down = if settings.download_limit_kbps > 0 {
        Some(settings.download_limit_kbps.saturating_mul(1024))
    } else {
        None
    };
    let up = if !settings.seeding_enabled {
        // Minimal protocol trickle (~1 KiB/s) so BitTorrent peer handshakes stay healthy.
        Some(1024)
    } else if settings.upload_limit_kbps > 0 {
        Some(settings.upload_limit_kbps.saturating_mul(1024))
    } else {
        None
    };
    (down, up)
}

/// Whether finished torrents are shared: the user's choice, and only while
/// uploading is allowed at all.
pub(crate) fn sharing_on(settings: &StoredSettings) -> bool {
    settings.share_downloads && settings.seeding_enabled
}

#[flutter_rust_bridge::frb(ignore)]
pub(crate) struct AppState {
    /// All async work runs here so tasks spawned by the engine outlive a call.
    pub runtime: tokio::runtime::Runtime,
    pub catalog: Arc<CatalogClient>,
    /// On-device personal recommender (learns only from this user's activity).
    pub recommender: Arc<phoenix_recommend::Recommender>,
    pub sources: Arc<SourceAggregator>,
    pub engine: Arc<RqbitEngine>,
    pub store: Arc<JsonFileStore>,
    /// Shared HTTP downloader for cached remote subtitle files (with SSRF checks).
    pub subtitles: Arc<OpenSubtitlesV3Provider>,
    /// Active Stremio subtitle addons (defaults to `opensubtitles-v3.strem.io`, updated live).
    pub custom_subtitle_addons: RwLock<Vec<Arc<OpenSubtitlesV3Provider>>>,
    pub cast: Arc<PhoenixCastManager>,
    /// Account tokens / logins / user-entered API keys and the addon addresses
    /// (OS keychain; app-private file on Android and macOS).
    pub secrets: Arc<dyn SecretStore>,
    /// Trakt session; `None` until configured via Settings → Accounts (or `secrets.json`).
    pub trakt: RwLock<Option<Arc<TraktAccount>>>,
    /// In-flight Trakt OAuth PKCE session (desktop loopback or mobile custom scheme).
    pub trakt_auth: StdMutex<super::accounts::PendingTraktAuth>,
    /// Optional OpenSubtitles.com provider; `None` until configured via Settings → Accounts (or `secrets.json`).
    pub oscom: RwLock<Option<Arc<OpenSubtitlesComProvider>>>,
    pub torrent_cache_dir: PathBuf,
    pub subtitle_cache_dir: PathBuf,
    /// The bundled FFmpeg, when found (cast conversion, subtitle sync).
    pub ffmpeg: Option<phoenix_transcode::FfmpegTools>,
}

static STATE: OnceLock<AppState> = OnceLock::new();

pub(crate) fn state() -> Result<&'static AppState> {
    STATE.get().context("init_app() has not been called")
}

/// Runs `fut` on the app runtime and waits for it.
pub(crate) async fn run<F, T>(fut: F) -> Result<T>
where
    F: std::future::Future<Output = Result<T>> + Send + 'static,
    T: Send + 'static,
{
    state()?.runtime.spawn(fut).await.context("task panicked")?
}

/// TMDB API Read Access Token built in at compile time (`build.rs`: the
/// `PHOENIX_TMDB_TOKEN` env var or `secrets.json`); empty means Cinemeta.
/// Only ever sent as an `Authorization` header.
pub(crate) const TMDB_TOKEN: &str = env!("PHOENIX_TMDB_TOKEN");

/// Starts the catalog client and torrent engine. Call once at startup.
///
/// `cache_dir` is where torrent data and subtitles go (the platform cache
/// dir, which the OS may clear). `data_dir` is where the state file
/// (settings, library, resume points) and, on Android, account secrets live;
/// pass a persistent dir on phones, where cache dirs get purged. `None`
/// keeps everything in `cache_dir` (desktop). A state file found in
/// `cache_dir` is moved to `data_dir` once. Calling it again is a no-op.
pub fn init_app(cache_dir: String, data_dir: Option<String>) -> Result<()> {
    if STATE.get().is_some() {
        return Ok(());
    }
    let root = PathBuf::from(cache_dir);
    let data_root = data_dir
        .map(|d| d.trim().to_owned())
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| root.clone());
    // First, so a failure further down can still be logged.
    let error_log = super::diagnostics::open_error_log(&data_root);
    {
        use tracing_subscriber::prelude::*;
        // A formatting layer would echo raw provider URLs and exception text.
        let _ = tracing_subscriber::registry()
            .with(phoenix_diagnostics::tracing_layer(error_log))
            .with(phoenix_diagnostics::console_layer())
            .try_init();
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("phoenix")
        .build()
        .context("can't start runtime")?;
    let subtitle_cache_dir = root.join("subtitles");
    let store_path = data_root.join(STATE_FILE);
    migrate_state_file(&root.join(STATE_FILE), &store_path);
    let mut store = JsonFileStore::open(&store_path).context("can't open local store")?;
    // Account API keys come from the OS keychain (set in Settings → Accounts)
    // with optional build-time defaults from secrets.json / CI env vars.
    let secrets = playback_secret_store(
        &data_root,
        std::env::var_os("PHOENIX_DATA_DIR"),
        open_secret_store,
    );
    // Before anything reads the settings: the addon addresses are in there.
    crate::addon_vault::keep_addons_secret(&mut store, secrets.clone());
    let settings = store.load_settings();
    let default_torrent_dir = root.join("torrents");
    let custom_dir = settings
        .custom_cache_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let (down_bps, up_bps) = compute_rate_limits(&settings);
    let kill_switch_interface = settings.kill_switch_interface.clone();
    let make_cfg = |dir: PathBuf| {
        let mut cfg = EngineConfig::new(dir);
        cfg.download_limit_bps = down_bps;
        cfg.upload_limit_bps = up_bps;
        // Torrents are kept between runs; streams only if the user keeps
        // downloaded files. The kill switch must be known before saved downloads resume.
        cfg.keep_restored_streams = settings.keep_cache_after_playback;
        cfg.kill_switch_interface = kill_switch_interface.clone();
        cfg.share_finished = sharing_on(&settings);
        cfg
    };
    let (torrent_cache_dir, engine) = match custom_dir {
        Some(dir) => match runtime.block_on(RqbitEngine::start(make_cfg(dir.clone()))) {
            Ok(eng) => (dir, eng),
            Err(_) => {
                tracing::warn!(target: "phoenix_diag::startup.cache::failed", "using default cache");
                let eng =
                    runtime.block_on(RqbitEngine::start(make_cfg(default_torrent_dir.clone())))?;
                (default_torrent_dir, eng)
            }
        },
        None => {
            let eng =
                runtime.block_on(RqbitEngine::start(make_cfg(default_torrent_dir.clone())))?;
            (default_torrent_dir, eng)
        }
    };
    let catalog_cache_dir = root.join("catalog_cache");
    // The metadata source chosen in Settings (a 1.x custom catalog addon is
    // no longer used).
    let tmdb_token = tmdb_token_for(settings.metadata_source, secrets.as_ref());
    let catalog = Arc::new(CatalogClient::with_tmdb(
        None,
        Some(catalog_cache_dir),
        tmdb_token.as_deref(),
    )?);
    super::store::note_saved_releases(&store, &catalog);
    let sources_cfg = SourcesConfig {
        stremio_addons: settings.stream_addons.clone(),
    };
    let sources = Arc::new(
        SourceAggregator::with_config(sources_cfg)
            .context("can't start stream source aggregator")?,
    );
    let subtitles = OpenSubtitlesV3Provider::new().context("can't start subtitle provider")?;
    let custom_subtitle_addons = build_custom_subtitle_providers(&settings.subtitle_addons);
    let cast = PhoenixCastManager::new().context("can't start cast manager")?;
    // What each TV needed before (e.g. converted sound), so the next cast starts right.
    cast.remember_devices_in(data_root.join("cast-devices.json"));
    // Casts the device can't play are converted with the bundled FFmpeg (ADR 0021).
    let transcoder = phoenix_transcode::FfmpegTools::locate().map(|tools| {
        tracing::info!(ffmpeg = %tools.ffmpeg.display(), "cast conversion available");
        let transcoder = phoenix_transcode::Transcoder::new(tools);
        // Phones have no usable system temp folder: conversions go in the app's cache.
        let transcoder = if cfg!(any(target_os = "android", target_os = "ios")) {
            transcoder.with_work_dir(root.join("cast-conversion"))
        } else {
            transcoder
        };
        Arc::new(transcoder)
    });
    if transcoder.is_none() {
        tracing::info!("no FFmpeg found: casts send the original file only");
    }
    cast.set_converter(transcoder.clone());
    let ffmpeg = transcoder.as_ref().map(|t| t.tools().clone());
    let trakt = super::accounts::build_initial_trakt(secrets.clone());
    let oscom = super::accounts::build_initial_oscom(secrets.as_ref());
    let recommender = Arc::new(phoenix_recommend::Recommender::with_library_dir(
        catalog.clone(),
        data_root.join("recommendations"),
    ));
    let _ = STATE.set(AppState {
        runtime,
        catalog,
        recommender,
        sources,
        engine: Arc::new(engine),
        store: Arc::new(store),
        subtitles: Arc::new(subtitles),
        custom_subtitle_addons: RwLock::new(custom_subtitle_addons),
        cast: Arc::new(cast),
        secrets,
        trakt: RwLock::new(trakt),
        trakt_auth: StdMutex::new(super::accounts::PendingTraktAuth::default()),
        oscom: RwLock::new(oscom),
        torrent_cache_dir,
        subtitle_cache_dir,
        ffmpeg,
    });
    let _ = state().map(|s| {
        // Check the TMDB token early; a rejected one switches to the Stremio
        // catalog and the UI reloads its lists (`wait_metadata_provider_change`).
        let catalog = Arc::clone(&s.catalog);
        s.runtime.spawn(async move {
            catalog.verify_tmdb().await;
        });
        s.runtime
            .spawn(super::search::keep_titles(Arc::clone(&s.catalog)));
        s.engine.set_kill_switch(kill_switch_interface);
        s.engine.set_rate_limits(down_bps, up_bps);
        // Pick the encoder and open the conversion server now, not on the first cast.
        if let Some(tc) = transcoder {
            s.runtime.spawn(async move {
                if tc.warm_up().await.is_err() {
                    tracing::warn!(target: "phoenix_diag::cast.convert::unavailable", "conversion unavailable");
                }
            });
        }
    });
    super::accounts::restore_opensubtitles_session();
    Ok(())
}

pub(crate) fn build_custom_subtitle_providers(
    urls: &[String],
) -> Vec<Arc<OpenSubtitlesV3Provider>> {
    urls.iter()
        .filter_map(|u| {
            let trimmed = u.trim().trim_end_matches('/');
            let res = if trimmed.eq_ignore_ascii_case(phoenix_store::DEFAULT_SUBTITLE_ADDON) {
                OpenSubtitlesV3Provider::with_base_url_and_label(trimmed, "opensubtitles-v3")
            } else {
                OpenSubtitlesV3Provider::with_base_url(trimmed)
            };
            match res {
                Ok(p) => Some(Arc::new(p)),
                Err(_) => {
                    tracing::warn!(target: "phoenix_diag::sources.validate::invalid_url", "invalid subtitle address");
                    None
                }
            }
        })
        .collect()
}

fn same_addons(before: &[String], after: &[String]) -> bool {
    fn normalized(url: &str) -> &str {
        url.trim().trim_end_matches('/')
    }
    before
        .iter()
        .map(|url| normalized(url))
        .eq(after.iter().map(|url| normalized(url)))
}

/// The TMDB token for `source`: the one built into the app, the user's own
/// from the keychain, or none (the Stremio catalog). An empty result also
/// means the Stremio catalog.
pub(crate) fn tmdb_token_for(
    source: phoenix_store::MetadataSource,
    secrets: &dyn SecretStore,
) -> Option<String> {
    use phoenix_store::MetadataSource;
    let token = match source {
        MetadataSource::Tmdb => Some(TMDB_TOKEN.to_owned()),
        MetadataSource::TmdbOwnToken => secrets.get(TMDB_OWN_TOKEN_KEY).ok().flatten(),
        MetadataSource::Cinemeta => None,
    };
    token.filter(|t| !t.trim().is_empty())
}

/// Keychain entry of the user's own TMDB API Read Access Token.
pub(crate) const TMDB_OWN_TOKEN_KEY: &str = "tmdb.own_token";

/// Switches the catalog to `source` now and checks the new token in the
/// background (a rejected one falls back to the Stremio catalog).
pub(crate) fn apply_metadata_source(st: &AppState, source: phoenix_store::MetadataSource) {
    let token = tmdb_token_for(source, st.secrets.as_ref());
    st.catalog.set_tmdb_token(token.as_deref());
    st.recommender.clear_cache();
    crate::previews::clear();
    let catalog = Arc::clone(&st.catalog);
    st.runtime.spawn(async move {
        catalog.verify_tmdb().await;
    });
}

/// Reconfigure only affected providers. Keep unrelated cached results and cooldowns.
pub(crate) fn apply_sources_settings(
    st: &AppState,
    previous: &StoredSettings,
    settings: &StoredSettings,
) {
    if previous.metadata_source != settings.metadata_source {
        apply_metadata_source(st, settings.metadata_source);
    }
    if !same_addons(&previous.stream_addons, &settings.stream_addons) {
        st.sources.configure(SourcesConfig {
            stremio_addons: settings.stream_addons.clone(),
        });
    }
    if !same_addons(&previous.subtitle_addons, &settings.subtitle_addons) {
        let providers = build_custom_subtitle_providers(&settings.subtitle_addons);
        if let Ok(mut g) = st.custom_subtitle_addons.write() {
            *g = providers;
        }
        st.subtitles.clear_cache();
    }
}

/// Tells how many minutes the device's clock is ahead of UTC (behind: negative),
/// so a movie counts as released from midnight where the viewer is.
#[flutter_rust_bridge::frb(sync)]
pub fn set_utc_offset(minutes: i32) {
    phoenix_catalog::set_utc_offset(minutes);
}

/// Opens an `http://` or `https://` URL in the OS default browser (e.g. movie trailers).
#[flutter_rust_bridge::frb(sync)]
pub fn open_external_url(url: String) -> Result<()> {
    let trimmed = checked_external_url(&url)?;
    let (program, args) = browser_command(trimmed);
    std::process::Command::new(program)
        .args(&args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .context("failed to launch browser")?;
    Ok(())
}

/// Accepts only well-formed `http(s)://` URLs with a valid host and without
/// embedded credentials, whitespace, quotes, or control characters.
///
/// The URL can come from remote catalog data (trailers), so nothing that a launcher could
/// split or re-interpret is let through. Valid URLs percent-encode all of these.
fn checked_external_url(url: &str) -> Result<&str> {
    let trimmed = url.trim();
    let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
    else {
        bail!("only http/https URLs can be opened externally");
    };
    if rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\') {
        bail!("invalid external URL host");
    }
    if trimmed
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '`' | '\\'))
    {
        bail!("refusing to open a URL with whitespace, quotes, backslashes or control characters");
    }
    let parsed = url::Url::parse(trimmed).context("invalid external URL")?;
    if !matches!(parsed.scheme(), "https" | "http") || parsed.host().is_none() {
        bail!("invalid external URL host or scheme");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!("refusing to open a URL with embedded credentials");
    }
    Ok(trimmed)
}

/// The OS launcher for `url`. Never goes through a shell: on Windows `cmd /C start`
/// treats `&`, `|`, `^` in the URL (every query string has `&`) as command syntax.
fn browser_command(url: &str) -> (&'static str, Vec<String>) {
    if cfg!(target_os = "windows") {
        (
            "rundll32.exe",
            vec!["url.dll,FileProtocolHandler".into(), url.into()],
        )
    } else if cfg!(target_os = "macos") {
        ("open", vec![url.into()])
    } else {
        ("xdg-open", vec![url.into()])
    }
}

/// Opens the active torrent cache directory in the OS file manager (Explorer / Finder / xdg-open).
#[flutter_rust_bridge::frb(sync)]
pub fn open_cache_dir() -> Result<()> {
    reveal_dir(&state()?.torrent_cache_dir)
}

/// Opens `dir` (created if missing) in the OS file manager (Explorer / Finder / xdg-open).
pub(crate) fn reveal_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("can't access folder {}", dir.display()))?;
    let target = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    // Strip Windows extended-length prefix (`\\?\`) which Explorer rejects.
    #[cfg(target_os = "windows")]
    let target = {
        let s = target.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            PathBuf::from(stripped)
        } else {
            target
        }
    };
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer.exe")
            .arg(&target)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .context("failed to open Explorer")?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("--")
            .arg(&target)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .context("failed to open Finder")?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&target)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .context("failed to open file manager")?;
    }
    Ok(())
}

#[flutter_rust_bridge::frb(init)]
pub fn init_bridge() {
    // The default bridge initializer installs a raw trace logger on Android
    // and Apple platforms. Keep panic payloads out of stderr as well. Avoid
    // taking the diagnostic mutex here: a panic can occur while it is held.
    phoenix_diagnostics::install_panic_hook();
}

/// File name of the local state (settings, library, progress).
const STATE_FILE: &str = "phoenix_state.json";

/// File name of the account secrets on platforms that keep them in a file.
#[cfg(any(target_os = "android", target_os = "macos"))]
const SECRETS_FILE: &str = "secrets.json";

/// Keychain service the account secrets are grouped under.
#[cfg(not(target_os = "android"))]
const KEYCHAIN_SERVICE: &str = "Phoenix Player";

/// Every secret the app saves; earlier macOS builds kept them in the keychain.
#[cfg(any(target_os = "macos", test))]
const LEGACY_SECRET_KEYS: &[&str] = &[
    phoenix_trakt::TOKENS_KEY,
    phoenix_trakt::USERNAME_KEY,
    super::accounts::TRAKT_APP_KEYS_KEY,
    super::accounts::OS_API_KEY,
    super::accounts::OS_LOGIN_KEY,
];

/// Moves the state file from its old location (`from`, the cache dir) to
/// `to` (the persistent data dir) when `to` doesn't exist yet. Never
/// overwrites `to`; failures are logged and leave both files untouched.
fn migrate_state_file(from: &Path, to: &Path) {
    if from == to || to.exists() || !from.is_file() {
        return;
    }
    let moved = to
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| {
            std::fs::rename(from, to).or_else(|_| {
                // Different filesystems: copy, then remove the old file.
                std::fs::copy(from, to).and_then(|_| std::fs::remove_file(from))
            })
        });
    if moved.is_err() {
        tracing::warn!(target: "phoenix_diag::startup.migrate::storage_io", "migration failed");
    }
}

// A desktop playback test must never submit synthetic history using a real account.
fn playback_secret_store(
    root: &Path,
    test_dir: Option<std::ffi::OsString>,
    open: impl FnOnce(&Path) -> Arc<dyn SecretStore>,
) -> Arc<dyn SecretStore> {
    if !cfg!(any(target_os = "android", target_os = "ios"))
        && test_dir
            .as_deref()
            .is_some_and(|dir| !dir.is_empty() && Path::new(dir) == root)
    {
        return Arc::new(phoenix_secrets::MemorySecretStore::default());
    }
    open(root)
}

/// Where account secrets live: an owner-only file in the app's private data dir
/// on Android (no `keyring` backend there) and macOS (ADR 0031), the OS
/// keychain elsewhere (Windows Credential Manager, iOS Keychain).
#[cfg(any(target_os = "android", target_os = "macos"))]
fn open_secret_store(data_root: &Path) -> Arc<dyn SecretStore> {
    let path = data_root.join(SECRETS_FILE);
    let fresh = !path.exists();
    let Some(store) = open_secrets_file(&path) else {
        return Arc::new(phoenix_secrets::MemorySecretStore::default());
    };
    #[cfg(target_os = "macos")]
    if fresh {
        take_over_macos_keychain(&store);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = fresh;
    Arc::new(store)
}

/// Opens the secrets file. An unreadable one is moved aside (kept for
/// inspection) and a fresh one started, so new sign-ins are still saved.
#[cfg(any(target_os = "android", target_os = "macos"))]
fn open_secrets_file(path: &Path) -> Option<phoenix_secrets::FileSecretStore> {
    match phoenix_secrets::FileSecretStore::open(path) {
        Ok(store) => Some(store),
        Err(_) => {
            tracing::warn!(target: "phoenix_diag::storage.credentials::input_unreadable", "credential storage unreadable");
            let _ = std::fs::rename(path, path.with_extension("json.corrupt"));
            phoenix_secrets::FileSecretStore::open(path).ok()
        }
    }
}

/// Moves what earlier macOS builds kept in the keychain into the secrets file,
/// once (the file's existence records it). macOS may ask one last time per
/// item; a declined item is left in the keychain and the user signs in again.
#[cfg(target_os = "macos")]
fn take_over_macos_keychain(store: &phoenix_secrets::FileSecretStore) {
    let keychain = phoenix_secrets::KeyringSecretStore::new(KEYCHAIN_SERVICE);
    let moved = phoenix_secrets::move_secrets(&keychain, store, LEGACY_SECRET_KEYS);
    if moved > 0 {
        tracing::info!(moved, "account secrets moved from the keychain");
    }
    if store.save().is_err() {
        tracing::warn!(target: "phoenix_diag::storage.credentials::storage_io", "credential storage unavailable");
    }
}

/// Where account secrets live: the OS keychain (Windows Credential Manager,
/// iOS Keychain).
#[cfg(not(any(target_os = "android", target_os = "macos")))]
fn open_secret_store(_data_root: &Path) -> Arc<dyn SecretStore> {
    Arc::new(phoenix_secrets::SplitSecretStore::for_keyring(
        phoenix_secrets::KeyringSecretStore::new(KEYCHAIN_SERVICE),
    ))
}

#[cfg(test)]
mod tests {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    fn desktop_playback_tests_never_share_account_state() {
        let root = std::path::Path::new("isolated-player-test");
        let isolated = || {
            super::playback_secret_store(root, Some(root.into()), |_| {
                panic!("opened real credentials")
            })
        };
        let first = isolated();
        first.set("test-key", "sample").unwrap();
        let next = isolated();
        assert_eq!(next.get("test-key").unwrap(), None);
    }

    #[test]
    fn addon_cache_identity_preserves_order_and_ignores_trailing_slashes() {
        let urls = [
            "https://a.example.test".to_owned(),
            "https://b.example.test".to_owned(),
        ];
        let formatted = urls.clone().map(|url| format!(" {url}/ "));
        assert!(super::same_addons(&urls, &formatted));
        assert!(!super::same_addons(&urls, &urls[..1]));
        assert!(!super::same_addons(
            &urls,
            &[urls[1].clone(), urls[0].clone()]
        ));
    }

    use super::*;

    /// The keychain take-over on macOS must name every saved secret once.
    #[test]
    fn legacy_secret_keys_are_distinct() {
        let unique: std::collections::BTreeSet<_> = LEGACY_SECRET_KEYS.iter().collect();
        assert_eq!(unique.len(), LEGACY_SECRET_KEYS.len());
        assert_eq!(LEGACY_SECRET_KEYS.len(), 5);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-app-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    /// Regression: phones kept favorites / progress / settings in the cache
    /// dir, which the OS may purge. The file must move to the data dir.
    #[test]
    fn state_file_moves_from_cache_to_data_dir() {
        let base = temp_dir("migrate");
        let from = base.join("cache").join(STATE_FILE);
        let to = base.join("data").join("nested").join(STATE_FILE);
        std::fs::create_dir_all(from.parent().expect("parent")).expect("mkdir");
        std::fs::write(&from, b"{\"favorites\":[]}").expect("write");
        migrate_state_file(&from, &to);
        assert!(!from.exists());
        assert_eq!(std::fs::read(&to).expect("read"), b"{\"favorites\":[]}");
        std::fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn state_file_migration_never_overwrites_existing_data() {
        let base = temp_dir("keep");
        let from = base.join("old.json");
        let to = base.join("new.json");
        std::fs::write(&from, b"old").expect("write");
        std::fs::write(&to, b"new").expect("write");
        migrate_state_file(&from, &to);
        assert_eq!(std::fs::read(&to).expect("read"), b"new");
        assert_eq!(std::fs::read(&from).expect("read"), b"old");
        migrate_state_file(&to, &to);
        assert_eq!(std::fs::read(&to).expect("read"), b"new");
        std::fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn external_urls_are_validated() {
        assert_eq!(
            checked_external_url("  https://www.youtube.com/watch?v=abc&t=10 ").ok(),
            Some("https://www.youtube.com/watch?v=abc&t=10")
        );
        assert!(checked_external_url("file:///C:/Windows/System32/calc.exe").is_err());
        assert!(checked_external_url("https://x.test/a b").is_err());
        assert!(checked_external_url("https://x.test/\"&calc").is_err());
        assert!(checked_external_url("https://x.test/\ncalc").is_err());
        assert!(checked_external_url("https://user:pass@x.test/").is_err());
        assert!(checked_external_url("https:///nohost").is_err());
    }

    #[test]
    fn browser_launch_never_goes_through_a_shell() {
        let url = "https://www.youtube.com/watch?v=abc&calc.exe";
        let (program, args) = browser_command(url);
        assert!(!program.eq_ignore_ascii_case("cmd") && !program.eq_ignore_ascii_case("cmd.exe"));
        // The URL is passed through untouched as one argument.
        assert_eq!(args.last().map(String::as_str), Some(url));
    }
}
