//! Accounts: Trakt.tv (OAuth 2.0 PKCE sign-in, scrobbling, watchlist/history sync)
//! and optional OpenSubtitles.com sign-in. User-entered API keys, tokens, and
//! logins live in the OS keychain (`phoenix-secrets`; app-private file on Android);
//! build-time keys from `secrets.json` / CI env vars serve as optional defaults.

use super::app::{run, state};
use super::discover::now_unix;
use crate::trakt_changes as changes;
use anyhow::{anyhow, Context, Result};
use phoenix_secrets::SecretStore;
use phoenix_store::{
    change_key, episode_watched_key, parse_episode_watched_key, AppStore, LocalChange, MediaKind,
    StoredMedia, SyncedSets, HISTORY, WATCHLIST,
};
use phoenix_subtitles::{OpenSubtitlesComProvider, OsComQuota, OsComUserInfo};
use phoenix_trakt::{
    next_synced, plan_list, plan_watched_shows, DeviceAuth, ListPlan, LoopbackAuthServer,
    LoopbackCancel, PkceAuthRequest, PlaceInLine, ScrobbleAction, ScrobbleTarget, TraktAccount,
    TraktAdded, TraktClient, TraktConfig, TraktEpisode, TraktError, TraktKind, TraktMedia,
    TraktWatchedShow, TraktWatchedShows, DESKTOP_LOOPBACK_PORT, EPISODES_PER_POST,
    MOBILE_REDIRECT_URI, TITLES_PER_POST,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

pub(crate) const TRAKT_APP_KEYS_KEY: &str = "trakt.app_keys";
pub(crate) const OS_API_KEY: &str = "opensubtitles.api_key";
pub(crate) const OS_LOGIN_KEY: &str = "opensubtitles.login";
const DESKTOP_AUTH_TIMEOUT: Duration = Duration::from_secs(300);
/// How far this device's clock and Trakt's may be apart when a change here is
/// compared with a date there.
const CLOCKS_APART_SECS: i64 = 120;

/// How long a sync leaves out what Trakt refused before it tries again: Trakt
/// may know the title or episode by then.
const REFUSED_WINDOW_SECS: i64 = 7 * 24 * 3600;

fn episode_change_key(e: &TraktEpisode) -> String {
    change_key(HISTORY, &e.show_imdb_id, Some((e.season, e.episode)))
}

/// Pending Trakt OAuth PKCE session held in [`super::app::AppState`].
#[flutter_rust_bridge::frb(ignore)]
#[derive(Default)]
pub(crate) struct PendingTraktAuth {
    desktop: Option<(PkceAuthRequest, LoopbackAuthServer)>,
    desktop_cancel: Option<LoopbackCancel>,
    mobile: Option<PkceAuthRequest>,
    /// TV sign-in from the phone setup page (`api::phone_setup`): a Trakt
    /// device code and the task waiting for its approval.
    phone: Option<(DeviceAuth, tokio::task::JoinHandle<()>)>,
    /// Why Trakt gave the phone page no code, and when. The page updates every
    /// two seconds; Trakt is asked again only after [`PHONE_RETRY`].
    phone_error: Option<(Instant, String)>,
    /// Changes when the phone sign-in is dropped (the page closed, another
    /// Client ID): a code Trakt sends for an earlier request is thrown away.
    phone_round: u64,
}

/// How long the phone page shows why Trakt gave no code before asking again.
const PHONE_RETRY: Duration = Duration::from_secs(30);
/// How long the phone page waits for Trakt's code before it says so instead.
const PHONE_CODE_WAIT: Duration = Duration::from_secs(3);

/// How far the phone page's Trakt sign-in is.
#[flutter_rust_bridge::frb(ignore)]
pub(crate) enum PhoneTraktSignIn {
    /// Trakt hasn't answered yet.
    Starting,
    /// The code waits for the user's approval.
    Code(DeviceAuth),
    /// Trakt gave no code: its error.
    Failed(String),
}

impl PendingTraktAuth {
    /// Stops waiting for the phone page's device code.
    fn drop_phone(&mut self) {
        if let Some((_, task)) = self.phone.take() {
            task.abort();
        }
        self.phone_error = None;
        self.phone_round += 1;
    }

    /// What is known without asking Trakt again.
    fn phone_sign_in(&self) -> Option<PhoneTraktSignIn> {
        if let Some(auth) = self.live_phone() {
            return Some(PhoneTraktSignIn::Code(auth));
        }
        self.phone_error
            .as_ref()
            .filter(|(at, _)| at.elapsed() < PHONE_RETRY)
            .map(|(_, e)| PhoneTraktSignIn::Failed(e.clone()))
    }

    /// The phone page's device code while it still works and nobody used it.
    fn live_phone(&self) -> Option<DeviceAuth> {
        self.phone
            .as_ref()
            .filter(|(auth, task)| auth.is_live() && !task.is_finished())
            .map(|(auth, _)| auth.clone())
    }
}

/// Stored Trakt app credentials (Client ID only; ignores any legacy `client_secret` field).
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedTraktApp {
    client_id: String,
}

fn build_trakt_client_id() -> Option<String> {
    let id = env!("PHOENIX_TRAKT_CLIENT_ID").trim();
    (!id.is_empty()).then(|| id.to_owned())
}

fn build_os_api_key() -> Option<String> {
    let key = env!("PHOENIX_OPENSUBTITLES_API_KEY").trim();
    (!key.is_empty()).then(|| key.to_owned())
}

fn load_saved_trakt_client_id(secrets: &dyn SecretStore) -> Option<String> {
    let raw = secrets.get(TRAKT_APP_KEYS_KEY).ok().flatten()?;
    let parsed: SavedTraktApp = serde_json::from_str(&raw).ok()?;
    let id = parsed.client_id.trim();
    (!id.is_empty()).then(|| id.to_owned())
}

fn load_saved_os_api_key(secrets: &dyn SecretStore) -> Option<String> {
    secrets
        .get(OS_API_KEY)
        .ok()
        .flatten()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn resolve_trakt_client_id(
    secrets: &dyn SecretStore,
    build_id: Option<String>,
) -> Option<(String, bool)> {
    if let Some(id) = load_saved_trakt_client_id(secrets) {
        return Some((id, true));
    }
    build_id.map(|id| (id, false))
}

fn resolve_os_api_key(
    secrets: &dyn SecretStore,
    build_key: Option<String>,
) -> Option<(String, bool)> {
    if let Some(key) = load_saved_os_api_key(secrets) {
        return Some((key, true));
    }
    build_key.map(|key| (key, false))
}

/// Builds the initial Trakt account handler at startup from the keychain Client ID
/// (preferred) or build-time `secrets.json` / env default.
pub(crate) fn build_initial_trakt(secrets: Arc<dyn SecretStore>) -> Option<Arc<TraktAccount>> {
    let (id, _) = resolve_trakt_client_id(secrets.as_ref(), build_trakt_client_id())?;
    let cfg = TraktConfig::from_client_id(&id)?;
    match TraktAccount::new(cfg, secrets) {
        Ok(acct) => Some(Arc::new(acct)),
        Err(_) => {
            tracing::warn!(target: "phoenix_diag::accounts::unavailable", "account service unavailable");
            None
        }
    }
}

/// Builds the initial OpenSubtitles.com provider at startup from keychain API key
/// (preferred) or build-time `secrets.json` / env default.
pub(crate) fn build_initial_oscom(
    secrets: &dyn SecretStore,
) -> Option<Arc<OpenSubtitlesComProvider>> {
    let (key, _) = resolve_os_api_key(secrets, build_os_api_key())?;
    OpenSubtitlesComProvider::new(key).ok().map(Arc::new)
}

pub(crate) fn current_trakt() -> Option<Arc<TraktAccount>> {
    state()
        .ok()
        .and_then(|st| st.trakt.read().ok().and_then(|g| g.clone()))
}

fn set_current_trakt(next: Option<Arc<TraktAccount>>) -> Result<()> {
    let st = state()?;
    let mut guard = st
        .trakt
        .write()
        .map_err(|_| anyhow!("trakt state lock poisoned"))?;
    *guard = next;
    Ok(())
}

pub(crate) fn current_oscom() -> Option<Arc<OpenSubtitlesComProvider>> {
    state()
        .ok()
        .and_then(|st| st.oscom.read().ok().and_then(|g| g.clone()))
}

fn set_current_oscom(next: Option<Arc<OpenSubtitlesComProvider>>) -> Result<()> {
    let st = state()?;
    let mut guard = st
        .oscom
        .write()
        .map_err(|_| anyhow!("opensubtitles state lock poisoned"))?;
    *guard = next;
    Ok(())
}

/// Trakt connection state for Settings.
#[derive(Debug, Clone)]
pub struct TraktStatusItem {
    /// A Trakt Client ID is available (saved in Settings or embedded at build time).
    pub configured: bool,
    /// User saved a custom Trakt Client ID in Settings (OS keychain).
    pub custom_keys: bool,
    /// This build includes a default Trakt Client ID (`secrets.json` / CI env).
    pub has_build_keys: bool,
    /// A Trakt account is signed in.
    pub connected: bool,
    /// Trakt username when connected.
    pub username: Option<String>,
}

/// Browser authorization details returned when starting PKCE sign-in.
#[derive(Debug, Clone)]
pub struct TraktAuthStartItem {
    /// Full Trakt OAuth authorize URL to open in the browser.
    pub authorize_url: String,
    /// Redirect URI registered for this sign-in attempt.
    pub redirect_uri: String,
}

/// What a sync changed.
#[derive(Debug, Clone, Default)]
pub struct TraktSyncReportItem {
    /// Trakt watchlist titles added to local Bookmarks.
    pub imported_bookmarks: u32,
    /// Trakt watched movies added to local Watched.
    pub imported_watched: u32,
    /// Trakt watched episodes added to local per-episode watched state.
    pub imported_episodes: u32,
    /// Shows Trakt has watched to the end, marked watched here.
    pub imported_shows: u32,
    /// Local Bookmarks Trakt confirmed it added to the watchlist.
    pub pushed_bookmarks: u32,
    /// Local watched movies Trakt confirmed it added to history.
    pub pushed_watched: u32,
    /// Local watched episodes Trakt confirmed it added to history.
    pub pushed_episodes: u32,
    /// Shows marked watched here that were sent to Trakt as watched.
    pub pushed_shows: u32,
    /// What is watched or bookmarked here and Trakt could not match, most
    /// episodes first.
    pub not_found: Vec<TraktNotFoundItem>,
    /// Bookmarks, watched titles and episodes removed here because they were
    /// removed on Trakt (by another device) since the last sync.
    pub removed_here: u32,
    /// Bookmarks, watched movies and episodes removed on Trakt because they were
    /// removed here since the last sync and Trakt still had them.
    pub removed_on_trakt: u32,
}

/// A title Trakt could not match, or episodes of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraktNotFoundItem {
    /// Title (the IMDb id when no title is known).
    pub title: String,
    /// Episodes Trakt doesn't have under these numbers; 0 for the whole title.
    pub episodes: u32,
}

/// OpenSubtitles.com sign-in state for Settings.
#[derive(Debug, Clone)]
pub struct OpenSubtitlesStatusItem {
    /// An OpenSubtitles.com API key is available (saved in Settings or embedded at build time).
    pub configured: bool,
    /// User saved a custom OpenSubtitles.com API key in Settings (OS keychain).
    pub custom_api_key: bool,
    /// This build includes a default OpenSubtitles.com API key.
    pub has_build_key: bool,
    /// Signed in with an OpenSubtitles.com account.
    pub signed_in: bool,
    /// Account username when signed in.
    pub username: Option<String>,
    /// Account level (e.g. `"Sub leecher"`, VIP).
    pub level: Option<String>,
    /// Whether the account is VIP.
    pub vip: bool,
    /// Daily download allowance.
    pub allowed_downloads: i64,
    /// Downloads left today, if it could be fetched.
    pub remaining_downloads: Option<i64>,
}

fn trakt() -> Result<Arc<TraktAccount>> {
    current_trakt().ok_or_else(|| {
        anyhow!("Trakt is not set up yet — enter your Trakt Client ID in Settings → Accounts")
    })
}

/// Current Trakt status.
pub async fn trakt_status() -> Result<TraktStatusItem> {
    let st = state()?;
    let custom_keys = load_saved_trakt_client_id(st.secrets.as_ref()).is_some();
    let has_build_keys = build_trakt_client_id().is_some();
    let Some(acct) = current_trakt() else {
        return Ok(TraktStatusItem {
            configured: false,
            custom_keys,
            has_build_keys,
            connected: false,
            username: None,
        });
    };
    run(async move {
        let connected = acct.is_connected().await;
        Ok(TraktStatusItem {
            configured: true,
            custom_keys,
            has_build_keys,
            connected,
            username: if connected { acct.username() } else { None },
        })
    })
    .await
}

/// Saves a Trakt OAuth `client_id` (PKCE — no client secret needed) to the OS
/// keychain and activates Trakt immediately without restarting or editing files.
pub async fn trakt_save_client_id(client_id: String) -> Result<TraktStatusItem> {
    let id = client_id.trim().to_owned();
    if id.is_empty() {
        anyhow::bail!("Enter your Trakt Client ID");
    }
    let _ = trakt_cancel_auth();
    let st = state()?;
    if let Some(prev) = current_trakt() {
        let _ = run(async move {
            if prev.is_connected().await {
                let _ = prev.disconnect().await;
            }
            Ok(())
        })
        .await;
    }
    let saved = SavedTraktApp {
        client_id: id.clone(),
    };
    st.secrets
        .set(TRAKT_APP_KEYS_KEY, &serde_json::to_string(&saved)?)
        .context("couldn't save Trakt Client ID to the OS keychain")?;
    let cfg =
        TraktConfig::from_client_id(&id).ok_or_else(|| anyhow!("Enter your Trakt Client ID"))?;
    let acct = Arc::new(TraktAccount::new(cfg, st.secrets.clone())?);
    set_current_trakt(Some(acct))?;
    trakt_status().await
}

/// Removes a user-saved Trakt Client ID from the OS keychain and signs out.
/// Falls back to a build-time Client ID if present.
pub async fn trakt_clear_client_id() -> Result<TraktStatusItem> {
    let _ = trakt_cancel_auth();
    let st = state()?;
    if let Some(prev) = current_trakt() {
        let _ = run(async move {
            let _ = prev.disconnect().await;
            Ok(())
        })
        .await;
    }
    st.secrets.delete(TRAKT_APP_KEYS_KEY)?;
    let fallback = build_initial_trakt(st.secrets.clone());
    set_current_trakt(fallback)?;
    trakt_status().await
}

/// Starts desktop PKCE sign-in: binds the one-shot `127.0.0.1:43821` callback
/// server and returns the `auth.trakt.tv` URL to open in the user's browser.
/// Follow with [`trakt_wait_desktop_auth`].
pub async fn trakt_start_desktop_auth() -> Result<TraktAuthStartItem> {
    let acct = trakt()?;
    let st = state()?;
    let (prev_server, had_prev_cancel) = {
        let mut guard = st
            .trakt_auth
            .lock()
            .map_err(|_| anyhow!("trakt auth lock poisoned"))?;
        let cancelled = if let Some(c) = guard.desktop_cancel.take() {
            c.cancel();
            true
        } else {
            false
        };
        guard.mobile = None;
        (guard.desktop.take().map(|(_, s)| s), cancelled)
    };
    run(async move {
        if let Some(old) = prev_server {
            old.stop().await;
        }
        let (req, server) = match acct.begin_desktop_pkce_auth(DESKTOP_LOOPBACK_PORT).await {
            Ok(pair) => pair,
            Err(TraktError::LoopbackBind(_)) if had_prev_cancel => {
                // Give a previously cancelled in-flight listener a moment to release the socket.
                tokio::time::sleep(Duration::from_millis(80)).await;
                acct.begin_desktop_pkce_auth(DESKTOP_LOOPBACK_PORT).await?
            }
            Err(e) => return Err(e.into()),
        };
        let item = TraktAuthStartItem {
            authorize_url: req.authorize_url.clone(),
            redirect_uri: req.redirect_uri.clone(),
        };
        let cancel = server.cancel_handle();
        let st = state()?;
        let mut guard = st
            .trakt_auth
            .lock()
            .map_err(|_| anyhow!("trakt auth lock poisoned"))?;
        guard.desktop = Some((req, server));
        guard.desktop_cancel = Some(cancel);
        Ok(item)
    })
    .await
}

/// Waits for the browser callback started by [`trakt_start_desktop_auth`],
/// exchanges the PKCE code for tokens, and returns the connected username.
pub async fn trakt_wait_desktop_auth() -> Result<String> {
    let acct = trakt()?;
    let st = state()?;
    let (req, server) = {
        let mut guard = st
            .trakt_auth
            .lock()
            .map_err(|_| anyhow!("trakt auth lock poisoned"))?;
        guard
            .desktop
            .take()
            .ok_or_else(|| anyhow!("no Trakt sign-in in progress"))?
    };
    run(async move {
        let code_res = server.wait(DESKTOP_AUTH_TIMEOUT).await;
        if let Ok(st) = state() {
            if let Ok(mut guard) = st.trakt_auth.lock() {
                guard.desktop_cancel = None;
            }
        }
        let code = code_res?;
        Ok(acct.finish_pkce_auth(&req, &code).await?)
    })
    .await
}

/// Starts mobile PKCE sign-in for the `phoenix://trakt/callback` custom scheme
/// and returns the `auth.trakt.tv` URL to open via the platform browser/sheet.
/// Follow with [`trakt_finish_mobile_auth`].
pub async fn trakt_start_mobile_auth() -> Result<TraktAuthStartItem> {
    let acct = trakt()?;
    let req = acct.begin_pkce_auth(MOBILE_REDIRECT_URI)?;
    let item = TraktAuthStartItem {
        authorize_url: req.authorize_url.clone(),
        redirect_uri: req.redirect_uri.clone(),
    };
    let st = state()?;
    let mut guard = st
        .trakt_auth
        .lock()
        .map_err(|_| anyhow!("trakt auth lock poisoned"))?;
    if let Some(c) = guard.desktop_cancel.take() {
        c.cancel();
    }
    guard.desktop = None;
    guard.mobile = Some(req);
    Ok(item)
}

/// Finishes mobile PKCE sign-in with the `phoenix://trakt/callback?...` URL
/// received from the OS, returning the connected Trakt username.
pub async fn trakt_finish_mobile_auth(callback_url: String) -> Result<String> {
    let acct = trakt()?;
    let st = state()?;
    let req = {
        let guard = st
            .trakt_auth
            .lock()
            .map_err(|_| anyhow!("trakt auth lock poisoned"))?;
        guard
            .mobile
            .clone()
            .ok_or_else(|| anyhow!("no Trakt sign-in in progress"))?
    };
    run(async move {
        let res = acct.finish_pkce_callback(&req, &callback_url).await;
        // Clear pending mobile state on completion or explicit denial; keep it on
        // invalid-state errors so a stray URL can't abort a legitimate sign-in.
        if res.is_ok() || matches!(res, Err(TraktError::AuthDenied(_))) {
            if let Ok(st) = state() {
                if let Ok(mut guard) = st.trakt_auth.lock() {
                    guard.mobile = None;
                }
            }
        }
        Ok(res?)
    })
    .await
}

/// Cancels any in-progress Trakt sign-in (closing the desktop loopback listener
/// immediately and discarding pending PKCE state).
#[flutter_rust_bridge::frb(sync)]
pub fn trakt_cancel_auth() -> Result<()> {
    let Ok(st) = state() else {
        return Ok(());
    };
    let mut guard = st
        .trakt_auth
        .lock()
        .map_err(|_| anyhow!("trakt auth lock poisoned"))?;
    if let Some(c) = guard.desktop_cancel.take() {
        c.cancel();
    }
    guard.desktop = None;
    guard.mobile = None;
    guard.drop_phone();
    Ok(())
}

/// The phone setup page's Trakt sign-in: the live code, or a new one whose
/// approval is then awaited in the background (the TV signs in by itself when
/// the user allows it on Trakt's page). Never holds the page up for long.
pub(crate) async fn trakt_phone_sign_in(acct: Arc<TraktAccount>) -> Result<PhoneTraktSignIn> {
    let st = state()?;
    let pending = || {
        st.trakt_auth
            .lock()
            .map_err(|_| anyhow!("trakt auth lock poisoned"))
    };
    let round = {
        let guard = pending()?;
        if let Some(known) = guard.phone_sign_in() {
            return Ok(known);
        }
        guard.phone_round
    };
    let start = st.runtime.spawn(start_phone_sign_in(acct, round));
    // A slow Trakt goes on in the background; a later page update shows it.
    let _ = tokio::time::timeout(PHONE_CODE_WAIT, start).await;
    let known = pending()?.phone_sign_in();
    Ok(known.unwrap_or(PhoneTraktSignIn::Starting))
}

/// Asks Trakt for a device code and waits for its approval in the background.
async fn start_phone_sign_in(acct: Arc<TraktAccount>, round: u64) {
    // Every page update meanwhile lands here too: only the first one asks.
    static ASKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _asking = ASKING.lock().await;
    let Ok(st) = state() else { return };
    let outdated = |p: &PendingTraktAuth| p.phone_round != round || p.phone_sign_in().is_some();
    if st.trakt_auth.lock().map_or(true, |p| outdated(&p)) {
        return;
    }
    let answer = acct.begin_device_auth().await;
    let Ok(mut pending) = st.trakt_auth.lock() else {
        return;
    };
    if outdated(&pending) {
        return;
    }
    match answer {
        Ok(auth) => {
            let waiting = auth.clone();
            let task = st.runtime.spawn(async move {
                match acct.wait_device_auth(&waiting).await {
                    Ok(_) => {
                        tracing::info!("trakt signed in from the phone setup page");
                        super::phone_setup::trakt_approved();
                    }
                    Err(e) => tracing::info!(error = %e, "trakt device sign-in ended"),
                }
            });
            // The one before has ended or run out.
            if let Some((_, ended)) = pending.phone.replace((auth, task)) {
                ended.abort();
            }
        }
        Err(e) => {
            tracing::warn!(target: "phoenix_diag::accounts.pair::failed", "pairing failed");
            pending.phone_error = Some((Instant::now(), e.to_string()));
        }
    }
}

/// The phone setup page's Trakt code while it still works (for the TV screen).
pub(crate) fn trakt_phone_code() -> Option<DeviceAuth> {
    state().ok()?.trakt_auth.lock().ok()?.live_phone()
}

/// Stops waiting for the phone setup page's Trakt code (the page closed).
pub(crate) fn trakt_drop_phone_auth() {
    if let Ok(st) = state() {
        if let Ok(mut guard) = st.trakt_auth.lock() {
            guard.drop_phone();
        }
    }
}

/// Signs out of Trakt (revokes the token, removes it from the keychain).
pub async fn trakt_disconnect() -> Result<()> {
    let acct = trakt()?;
    if let Ok(st) = state() {
        st.recommender.clear_cache();
        crate::previews::clear();
    }
    run(async move { Ok(acct.disconnect().await?) }).await
}

fn to_trakt(m: &StoredMedia) -> TraktMedia {
    TraktMedia {
        kind: if m.kind == MediaKind::Movie {
            TraktKind::Movie
        } else {
            TraktKind::Show
        },
        imdb_id: m.imdb_id.clone(),
        title: m.title.clone(),
        year: m.year,
        at: None,
        plays: None,
    }
}

fn to_stored(m: &TraktMedia) -> StoredMedia {
    let kind = if m.kind == TraktKind::Movie {
        MediaKind::Movie
    } else {
        MediaKind::Show
    };
    StoredMedia {
        imdb_id: m.imdb_id.clone(),
        kind,
        title: m.title.clone(),
        year: m.year,
        num_seasons: 0,
        rating: None,
        // Same artwork CDN the catalog uses (Cinemeta / metahub), keyed by IMDb id.
        poster: Some(format!(
            "https://images.metahub.space/poster/medium/{}/img",
            m.imdb_id
        )),
        fanart: Some(format!(
            "https://images.metahub.space/background/medium/{}/img",
            m.imdb_id
        )),
        // When Trakt saw it watched / bookmarked; 0 = now (set by the store).
        added_at: m.at.unwrap_or(0),
        release: phoenix_core::Release::default(),
        release_from: phoenix_core::ReleaseSource::default(),
    }
}

/// Two-way sync: Bookmarks ↔ Trakt watchlist (movies + shows), watched movies ↔
/// Trakt history, watched episodes ↔ Trakt history, and shows marked watched as
/// a whole ↔ shows Trakt has watched to the end. A title added on one side is
/// copied to the other; one removed on one side since the last sync is removed
/// on the other too (`phoenix_trakt::plan_list`). Watched titles and Bookmarks
/// take Trakt's dates, so every device lists them in the same order.
pub async fn trakt_sync_now() -> Result<TraktSyncReportItem> {
    let acct = trakt()?;
    let store = state()?.store.clone();
    run(async move { sync_with_trakt(&acct, store.as_ref()).await }).await
}

/// Key of a title in a synced list.
fn media_key(m: &TraktMedia) -> String {
    m.imdb_id.trim().to_owned()
}

/// Key of an episode in a synced list (the store's watched-episode key).
fn episode_key(e: &TraktEpisode) -> String {
    episode_watched_key(&e.show_imdb_id, e.season, e.episode)
}

fn imdb_ids<'a>(items: impl IntoIterator<Item = &'a TraktMedia>) -> Vec<String> {
    items.into_iter().map(media_key).collect()
}

/// `(imdb_id, at)` for the titles in `remote` whose Trakt date differs from the
/// one here (`local`), leaving out `skip`.
fn changed_dates<'a>(
    remote: impl IntoIterator<Item = (&'a str, Option<i64>)>,
    local: &HashMap<String, i64>,
    skip: impl Fn(&str) -> bool,
) -> Vec<(String, i64)> {
    remote
        .into_iter()
        .filter_map(|(id, at)| Some((id.trim(), at?)))
        .filter(|(id, at)| local.get(*id).is_some_and(|l| l != at) && !skip(id))
        .map(|(id, at)| (id.to_owned(), at))
        .collect()
}

/// What is known about a favorite that is gone from Trakt's watchlist. Trakt
/// takes a title off it by itself once it is watched (a show after one episode).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Watch {
    /// Watched, here or on Trakt.
    Seen,
    /// Watched here until this sync, which follows Trakt in forgetting it.
    Gone,
    /// Unmarked here, and this sync takes the watch back on Trakt.
    TakenBack,
    /// Trakt could not say this time.
    Unknown,
    /// Not watched on either side.
    Unseen,
}

struct FavoritesPlan {
    list: ListPlan<TraktMedia>,
    /// Gone from the watchlist for a reason nobody could tell: a later sync
    /// decides, so these stay remembered as synced.
    undecided: Vec<String>,
}

/// [`plan_list`] for the favorites. One that is gone from the watchlist was only
/// removed by the user when it was not watched; a watched one stays here and is
/// not sent back for as long as it is watched ([`SyncedSets::watchlisted`]).
fn favorites_plan(
    local: &[StoredMedia],
    remote: &[TraktMedia],
    synced: Option<&SyncedSets>,
    watch: impl Fn(&TraktMedia) -> Watch,
) -> FavoritesPlan {
    let items: Vec<TraktMedia> = local.iter().map(to_trakt).collect();
    let known = synced.map(known_favorites);
    let mut list = plan_list(&items, remote, known.as_ref(), media_key);
    let mut undecided = Vec::new();
    let Some(synced) = synced else {
        return FavoritesPlan { list, undecided };
    };
    let dates: HashMap<&str, i64> = local
        .iter()
        .map(|m| (m.imdb_id.trim(), m.added_at))
        .collect();
    for m in std::mem::take(&mut list.remove_local) {
        let id = media_key(&m);
        let listed = synced.watchlisted.get(&id);
        if listed.is_some_and(|at| dates.get(id.as_str()) != Some(at)) {
            // Removed here and added again since: a new favorite.
            list.push.push(m);
            continue;
        }
        // Whether the last sync still found it on the watchlist.
        let was_there = synced.favorites.contains(&id);
        match watch(&m) {
            Watch::Seen => {}
            Watch::TakenBack => list.push.push(m),
            Watch::Unknown if was_there => undecided.push(id),
            Watch::Gone | Watch::Unseen if was_there => list.remove_local.push(m),
            // It had left before. Unwatched again it belongs back there, but not
            // on the word of a history that may only have come back empty.
            Watch::Unknown | Watch::Gone => {}
            Watch::Unseen => list.push.push(m),
        }
    }
    FavoritesPlan { list, undecided }
}

/// What is in the library, by the keys Trakt's lists are compared with.
struct LocalKeys<'a> {
    favorites: HashSet<&'a str>,
    movies: HashSet<&'a str>,
    episodes: HashSet<&'a TraktEpisode>,
}

/// Takes out of `synced` what isn't here and has a date on Trakt that is newer
/// than everything the last sync saw there. It was removed here and has been
/// added again since, on another device or on Trakt's site: it is new, not a
/// removal Trakt still has to hear about.
fn forget_added_again(
    synced: &mut SyncedSets,
    here: &LocalKeys<'_>,
    watchlist: &[TraktMedia],
    movies: &[TraktMedia],
    shows: &TraktWatchedShows,
) {
    let Some(newest) = synced.newest else { return };
    let is_new = |at: Option<i64>| at.is_some_and(|at| at > newest);
    for m in watchlist.iter().filter(|m| is_new(m.at)) {
        let id = m.imdb_id.trim();
        if !here.favorites.contains(id) {
            synced.favorites.remove(id);
            synced.watchlisted.remove(id);
        }
    }
    for m in movies.iter().filter(|m| is_new(m.at)) {
        let id = m.imdb_id.trim();
        if !here.movies.contains(id) {
            synced.movies.remove(id);
        }
    }
    for (e, _) in shows
        .episode_dates
        .iter()
        .filter(|(_, at)| is_new(Some(**at)))
    {
        if !here.episodes.contains(e) {
            synced.episodes.remove(&episode_key(e));
        }
    }
}

/// What the user's changes since the last sync mean for the next plan.
#[flutter_rust_bridge::frb(ignore)]
#[derive(Default)]
struct ChangesHere {
    /// Trakt was told, but its lists may not show it yet: left alone.
    told: HashSet<String>,
    /// Removed here, and Trakt wasn't told or didn't answer: it is told now.
    removed: HashSet<String>,
    /// Removed here and there, and added again elsewhere since.
    added_again: HashSet<String>,
}

/// Works [`SyncedSets::changed`] into the sets it belongs to. They alone can't
/// tell what was removed and added again here from what was removed on Trakt,
/// nor what Trakt got from here since from what another device added. Leaves
/// out what is being told right now (`recent`).
fn apply_changes(
    synced: &mut SyncedSets,
    recent: &HashSet<String>,
    dates: &HashMap<String, Option<i64>>,
    now: i64,
) -> ChangesHere {
    let mut here = ChangesHere::default();
    let changed = synced.changed.clone();
    for (key, change) in &changed {
        let before = |at: &Option<i64>| {
            at.is_none_or(|at| at <= change.at.saturating_add(CLOCKS_APART_SECS))
        };
        let listed = dates.get(key);
        if !change.added && listed.is_some_and(|at| !before(at)) {
            forget_synced(synced, key);
            here.added_again.insert(key.clone());
        } else if told_lately(change, now) {
            // Once Trakt lists what was added, there is nothing to wait for.
            if !(change.added && listed.is_some()) {
                here.told.insert(key.clone());
            }
        } else if change.told.is_some() || leaves_alone(recent, key) {
            // Its own request is on the way, or did all there was to do.
        } else if change.added {
            forget_synced(synced, key);
        } else {
            // With a show go all episodes Trakt had of it then, also those
            // that never were here.
            let of_show = format!("{key}:");
            let episodes = dates.iter().filter(|(episode, at)| {
                episode.starts_with(&of_show) && before(at) && !changed.contains_key(*episode)
            });
            here.removed.extend(episodes.map(|(key, _)| key.clone()));
            here.removed.extend(listed.map(|_| key.clone()));
        }
    }
    here
}

/// Whether `keys` has this item, or the show of this episode.
fn leaves_alone(keys: &HashSet<String>, key: &str) -> bool {
    keys.contains(key) || keys.contains(changes::title_of(key))
}

/// Whether Trakt was told of this so lately that its lists may not show it yet.
fn told_lately(change: &LocalChange, now: i64) -> bool {
    change.told.is_some_and(|at| is_lately(at, now))
}

/// Whether Trakt still has to be told of this once its lists show what it was
/// told before.
fn lists_may_be_older(change: &LocalChange, now: i64) -> bool {
    change.told.is_none() && change.told_before.is_some_and(|at| is_lately(at, now))
}

fn is_lately(at: i64, now: i64) -> bool {
    let window = i64::try_from(changes::TOLD_WINDOW.as_secs()).unwrap_or(i64::MAX);
    (0..window).contains(&now.saturating_sub(at))
}

/// Takes what [`change_key`] `key` stands for out of the synced sets.
fn forget_synced(synced: &mut SyncedSets, key: &str) {
    match key.split_once(':') {
        Some((WATCHLIST, id)) => {
            synced.favorites.remove(id);
            synced.watchlisted.remove(id);
        }
        Some((_, id)) if id.contains(':') => {
            synced.episodes.remove(id);
        }
        Some((_, id)) => {
            synced.movies.remove(id);
            synced.shows.remove(id);
        }
        None => {}
    }
}

/// Everything in Trakt's lists with its date, by [`change_key`].
fn dates_on_trakt(
    watchlist: &[TraktMedia],
    movies: &[TraktMedia],
    shows: &TraktWatchedShows,
) -> HashMap<String, Option<i64>> {
    let title =
        |list: &'static str| move |m: &TraktMedia| (change_key(list, &m.imdb_id, None), m.at);
    let episode = |e: &TraktEpisode| {
        let at = shows.episode_dates.get(e).copied();
        (episode_change_key(e), at)
    };
    watchlist
        .iter()
        .map(title(WATCHLIST))
        .chain(movies.iter().map(title(HISTORY)))
        .chain(shows.episodes.iter().map(episode))
        .collect()
}

/// Has what the user `removed` here taken off Trakt. [`plan_list`] imports it
/// when Trakt got it from here after the last sync, or when nothing is left
/// here: that could be a library lost by accident, but not a title that was
/// removed by hand.
fn take_off<T>(plan: &mut ListPlan<T>, removed: &HashSet<String>, key: impl Fn(&T) -> String) {
    let import = std::mem::take(&mut plan.import).into_iter();
    let (gone, import) = import.partition(|item| removed.contains(&key(item)));
    plan.import = import;
    plan.remove_remote.extend::<Vec<T>>(gone);
}

/// The newest date in Trakt's lists ([`SyncedSets::newest`]). One in the future
/// was typed in by hand and would hide everything that is added until then.
fn newest_date(
    watchlist: &[TraktMedia],
    movies: &[TraktMedia],
    shows: &TraktWatchedShows,
    now: i64,
) -> Option<i64> {
    let titles = watchlist.iter().chain(movies).filter_map(|m| m.at);
    titles
        .chain(shows.episode_dates.values().copied())
        .filter(|at| *at <= now.saturating_add(86_400))
        .max()
}

/// Every favorite the watchlist is known to have had.
fn known_favorites(synced: &SyncedSets) -> HashSet<String> {
    let listed = synced.watchlisted.keys();
    synced.favorites.iter().chain(listed).cloned().collect()
}

/// [`SyncedSets::watchlisted`] after a sync: the favorites here (`local`) that
/// are in `on_trakt` (listed there or accepted just now) or were remembered
/// before and are still the same.
fn next_watchlisted(
    local: &[StoredMedia],
    on_trakt: &HashSet<String>,
    before: Option<&SyncedSets>,
) -> BTreeMap<String, i64> {
    let remembered = |id: &str, at: i64| {
        before.is_some_and(|s| match s.watchlisted.get(id) {
            Some(&listed) => listed == at,
            None => s.favorites.contains(id),
        })
    };
    local
        .iter()
        .map(|m| (m.imdb_id.trim(), m.added_at))
        .filter(|&(id, at)| on_trakt.contains(id) || remembered(id, at))
        .map(|(id, at)| (id.to_owned(), at))
        .collect()
}

// A show with explicit episode history has a single writer: the episode
// plan. Only older marks without any episode detail need whole-show expansion.
struct SeriesPlan {
    episodes: ListPlan<TraktEpisode>,
    import: Vec<TraktWatchedShow>,
    push: Vec<TraktMedia>,
    remove: Vec<String>,
}

fn series_plan(
    local: &[(TraktMedia, i64)],
    local_eps: &[TraktEpisode],
    remote: &TraktWatchedShows,
    prior_shows: Option<&HashSet<String>>,
    prior_eps: Option<&HashSet<String>>,
    recent: &HashSet<String>,
    removed: &HashSet<String>,
) -> SeriesPlan {
    let mut episodes = plan_list(local_eps, &remote.episodes, prior_eps, episode_key);
    take_off(&mut episodes, removed, episode_change_key);
    let eligible = |id: &str| {
        !remote.unresolved.contains(id) && !recent.contains(&change_key(HISTORY, id, None))
    };
    episodes.retain(|e| eligible(&e.show_imdb_id) && !recent.contains(&episode_change_key(e)));
    let detailed: HashSet<_> = local_eps
        .iter()
        .filter(|e| e.season > 0)
        .map(|e| e.show_imdb_id.as_str())
        .collect();
    let incomplete: HashSet<_> = episodes
        .remove_local
        .iter()
        .chain(&episodes.remove_remote)
        .filter(|e| e.season > 0)
        .map(|e| e.show_imdb_id.as_str())
        .collect();
    let remote_ids: HashSet<_> = remote
        .shows
        .iter()
        .map(|s| s.media.imdb_id.as_str())
        .collect();
    let removed = |id: &str| {
        incomplete.contains(id)
            || (prior_shows.is_some_and(|set| set.contains(id)) && !remote_ids.contains(id))
    };
    let (mut import, mut push) = plan_watched_shows(local, &remote.shows);
    let changed_series: HashSet<_> = recent
        .iter()
        .filter_map(|key| {
            key.strip_prefix("history:")?
                .split_once(':')
                .map(|(id, _)| id)
        })
        .collect();
    import.retain(|s| {
        eligible(&s.media.imdb_id)
            && !incomplete.contains(s.media.imdb_id.as_str())
            && !changed_series.contains(s.media.imdb_id.as_str())
    });
    push.retain(|m| {
        eligible(&m.imdb_id) && !removed(&m.imdb_id) && !detailed.contains(m.imdb_id.as_str())
    });
    let remove = local
        .iter()
        .map(|(m, _)| media_key(m))
        .filter(|id| eligible(id) && removed(id))
        .collect();
    SeriesPlan {
        episodes,
        import,
        push,
        remove,
    }
}

// Unknown remote membership must survive a failed lookup, including a run
// that hits the lookup limit. A later successful sync still sees removals.
fn remember_series(
    mut next: BTreeSet<String>,
    previous: Option<&HashSet<String>>,
    unresolved: &HashSet<String>,
) -> BTreeSet<String> {
    if let Some(before) = previous {
        next.extend(
            before
                .iter()
                .filter(|key| {
                    let id = key.split_once(':').map_or(key.as_str(), |(id, _)| id);
                    unresolved.contains(id)
                })
                .cloned(),
        );
    }
    next
}

/// Takes out of `push` what Trakt refused within [`REFUSED_WINDOW_SECS`] and
/// returns it, by [`change_key`].
fn hold_refused<T>(
    push: &mut Vec<T>,
    refused: &BTreeMap<String, i64>,
    now: i64,
    key: impl Fn(&T) -> String,
) -> BTreeMap<String, i64> {
    let mut held = BTreeMap::new();
    push.retain(|item| {
        let key = key(item);
        match refused.get(&key) {
            Some(&at) if (0..REFUSED_WINDOW_SECS).contains(&now.saturating_sub(at)) => {
                held.insert(key, at);
                false
            }
            _ => true,
        }
    });
    held
}

/// The [`change_key`]s of the titles in `sent` that Trakt answered it doesn't have.
fn refused_titles(list: &str, sent: &[TraktMedia], answer: &TraktAdded) -> Vec<String> {
    let missing: HashSet<&str> = answer
        .missing
        .iter()
        .filter(|m| m.season.is_none())
        .map(|m| m.imdb_id.as_str())
        .collect();
    sent.iter()
        .filter(|m| missing.contains(m.imdb_id.as_str()))
        .map(|m| change_key(list, &m.imdb_id, None))
        .collect()
}

/// The [`change_key`]s of the episodes in `sent` that Trakt answered it doesn't
/// have: the episode, its season or the whole show.
fn refused_episodes(sent: &[TraktEpisode], answer: &TraktAdded) -> Vec<String> {
    let missing: HashSet<(&str, Option<u32>, Option<u32>)> = answer
        .missing
        .iter()
        .map(|m| (m.imdb_id.as_str(), m.season, m.episode))
        .collect();
    sent.iter()
        .filter(|e| {
            let show = e.show_imdb_id.as_str();
            missing.contains(&(show, None, None))
                || missing.contains(&(show, Some(e.season), None))
                || missing.contains(&(show, Some(e.season), Some(e.episode)))
        })
        .map(episode_change_key)
        .collect()
}

/// What to tell the user about `refused` ([`change_key`]s): one line per title.
fn not_found_items(
    refused: &BTreeMap<String, i64>,
    titles: &HashMap<&str, &str>,
) -> Vec<TraktNotFoundItem> {
    let mut episodes: BTreeMap<&str, u32> = BTreeMap::new();
    for key in refused.keys() {
        let mut parts = key.splitn(3, ':').skip(1);
        let Some(id) = parts.next() else { continue };
        *episodes.entry(id).or_default() += u32::from(parts.next().is_some());
    }
    let mut items: Vec<_> = episodes
        .into_iter()
        .map(|(id, episodes)| TraktNotFoundItem {
            title: titles.get(id).copied().unwrap_or(id).to_owned(),
            episodes,
        })
        .collect();
    items.sort_by(|a, b| {
        b.episodes
            .cmp(&a.episodes)
            .then_with(|| a.title.cmp(&b.title))
    });
    items
}

/// What a sync tells Trakt, part by part. Each part waits for its turn, so what
/// the user changes meanwhile goes out in between, and is checked then: the
/// user may have changed it since the sync read the library.
struct Outgoing<'a> {
    acct: &'a TraktAccount,
    store: &'a dyn AppStore,
    started: Instant,
    /// What was added to the history.
    sent: StdMutex<Vec<String>>,
}

impl Outgoing<'_> {
    async fn add<T, F, Fut>(
        &self,
        items: &[T],
        per_turn: usize,
        key: impl Fn(&T) -> String,
        send: F,
    ) -> Result<TraktAdded, TraktError>
    where
        T: Clone,
        F: Fn(Vec<T>) -> Fut,
        Fut: std::future::Future<Output = Result<TraktAdded, TraktError>>,
    {
        let mut total = TraktAdded::default();
        for part in items.chunks(per_turn) {
            let _turn = self.acct.place_in_line().turn().await;
            let mut told = changes::Told::by_sync(part.iter().map(&key).collect());
            let part = self.unchanged(part, &key);
            if part.is_empty() {
                continue;
            }
            told.keys = part.iter().map(&key).collect();
            let added = send(part).await?;
            told.keys.retain(|key| !is_missing(key, &added));
            // A show Trakt seems to have already, so nothing was sent.
            if added.is_nothing() {
                told.keys.retain(|key| !key.starts_with(HISTORY));
            }
            note_told(self.store, &told, true);
            told.keys.retain(|key| key.starts_with(HISTORY));
            changes::sent_by_sync(told.keys.iter().cloned());
            if let Ok(mut sent) = self.sent.lock() {
                sent.extend(told.keys);
            }
            total = total.plus(added);
        }
        Ok(total)
    }

    async fn remove<T, F, Fut>(
        &self,
        items: &[T],
        per_turn: usize,
        key: impl Fn(&T) -> String,
        send: F,
    ) -> Result<usize, TraktError>
    where
        T: Clone,
        F: Fn(Vec<T>) -> Fut,
        Fut: std::future::Future<Output = Result<(), TraktError>>,
    {
        let mut removed = 0;
        for part in items.chunks(per_turn) {
            let _turn = self.acct.place_in_line().turn().await;
            let mut told = changes::Told::by_sync(part.iter().map(&key).collect());
            let part = self.unchanged(part, &key);
            if part.is_empty() {
                continue;
            }
            told.keys = part.iter().map(&key).collect();
            send(part).await?;
            removed += told.keys.len();
            note_told(self.store, &told, false);
        }
        Ok(removed)
    }

    /// Only once it is the part's turn: what is changed from then on comes
    /// behind it in the line.
    fn unchanged<T: Clone>(&self, part: &[T], key: impl Fn(&T) -> String) -> Vec<T> {
        let part = part.iter();
        part.filter(|item| !changes::changed_since(&key(item), self.started))
            .cloned()
            .collect()
    }
}

/// Whether Trakt answered that it doesn't have what `key` stands for: the
/// episode, its season or the whole title.
fn is_missing(key: &str, answer: &TraktAdded) -> bool {
    let Some((_, item)) = key.split_once(':') else {
        return false;
    };
    let (id, episode) = item.split_once(':').unwrap_or((item, ""));
    answer.missing.iter().any(|m| {
        m.imdb_id == id
            && match (m.season, m.episode) {
                (Some(s), Some(e)) => episode == format!("S{s:02}E{e:02}"),
                (Some(s), None) => episode.starts_with(&format!("S{s:02}E")),
                (None, _) => true,
            }
    })
}

/// Writes down that Trakt was told of these changes, for a sync after a restart
/// ([`SyncedSets::changed`]). A show takes its episodes along.
fn note_told(store: &dyn AppStore, told: &changes::Told, added: bool) {
    let now = now_unix();
    let keys: HashSet<&str> = told.keys.iter().map(String::as_str).collect();
    let noted = store.update_synced_sets(&mut |sets| {
        let mut sets = sets?;
        // Its lists may not show yet what a sync told it either.
        for key in &told.keys {
            sets.changed.entry(key.clone()).or_insert(LocalChange {
                added,
                at: now,
                told: None,
                told_before: None,
            });
        }
        for (key, change) in &mut sets.changed {
            if !keys.contains(key.as_str()) && !keys.contains(changes::title_of(key)) {
                continue;
            }
            if change.added == added && !told.is_outdated(key) {
                change.told = Some(now);
            } else {
                // Its own request comes later, or the next sync.
                (change.told, change.told_before) = (None, Some(now));
            }
        }
        Some(sets)
    });
    if noted.is_err() {
        tracing::warn!(target: "phoenix_diag::accounts.sync::failed", "sync failed");
    }
}

/// [`SyncedSets::changed`] after the first sync, before which nothing was
/// written down: what it `sent` to the history and what the user changed
/// meanwhile, going by the library.
fn first_changes(
    store: &dyn AppStore,
    started: Instant,
    sent: &[String],
    now: i64,
) -> BTreeMap<String, LocalChange> {
    let change = |added, told| LocalChange {
        added,
        at: now,
        told,
        told_before: None,
    };
    let sent = sent
        .iter()
        .map(|key| (key.clone(), change(true, Some(now))));
    let mut changed: BTreeMap<_, _> = sent.collect();
    for (key, told) in changes::all_since(started) {
        let Some((list, id)) = key.split_once(':') else {
            continue;
        };
        let is_it = |m: &StoredMedia| m.imdb_id.trim() == id;
        let is_here = if list == WATCHLIST {
            store.list_favorites().iter().any(is_it)
        } else if id.contains(':') {
            store.list_watched_episodes(None).iter().any(|e| e == id)
        } else {
            store.list_watched().iter().any(is_it)
        };
        changed.insert(key, change(is_here, told.then_some(now)));
    }
    changed
}

async fn sync_with_trakt(acct: &TraktAccount, store: &dyn AppStore) -> Result<TraktSyncReportItem> {
    // One sync at a time: two at once would both send the same items.
    let _sync = acct.sync_guard().await;
    // What the user changes from here on isn't in the lists read below.
    let started = Instant::now();

    let local_favs_all = store.list_favorites();
    let local_watched_all = store.list_watched();
    let local_watched: Vec<TraktMedia> = local_watched_all
        .iter()
        .filter(|m| m.kind == MediaKind::Movie)
        .map(to_trakt)
        .collect();
    // Shows marked watched as a whole, with when they were marked.
    let local_shows_watched: Vec<(TraktMedia, i64)> = local_watched_all
        .iter()
        .filter(|m| m.kind == MediaKind::Show)
        .map(|m| (to_trakt(m), m.added_at))
        .collect();
    let local_eps: Vec<TraktEpisode> = store
        .list_watched_episodes(None)
        .iter()
        .filter_map(|k| parse_episode_watched_key(k))
        .map(|(show_imdb_id, season, episode)| TraktEpisode {
            show_imdb_id,
            season,
            episode,
        })
        .collect();

    // What the last sync with this account saw on both sides.
    let account = acct.username().unwrap_or_default();
    changes::of_account(&account);
    let mut synced = store
        .synced_sets()
        .filter(|s| !account.is_empty() && s.account == account);
    let changed_before = synced.as_ref().map(|s| s.changed.clone());

    // Shows known here, so Trakt can match them by its own id.
    let mut local_shows: Vec<String> = local_eps.iter().map(|e| e.show_imdb_id.clone()).collect();
    local_shows.extend(local_shows_watched.iter().map(|(m, _)| m.imdb_id.clone()));

    // A locally deleted last episode may exist only in the previous snapshot.
    if let Some(previous) = &synced {
        local_shows.extend(previous.shows.iter().cloned());
        local_shows.extend(
            previous
                .episodes
                .iter()
                .filter_map(|key| parse_episode_watched_key(key).map(|(id, _, _)| id)),
        );
    }
    // Fetch all remote Trakt lists concurrently (retried once with a fresh
    // token if Trakt rejects the current one).
    let ((remote_watchlist, remote_watched, mut remote_shows), token) = acct
        .with_token(|token| {
            let local_shows = &local_shows;
            async move {
                let c = acct.client();
                let lists = tokio::try_join!(
                    c.watchlist(&token),
                    c.watched_movies(&token),
                    c.watched_shows_for(&token, local_shows),
                )?;
                Ok((lists, token))
            }
        })
        .await?;
    let client = acct.client();
    let listed: HashSet<String> = remote_watchlist.iter().map(media_key).collect();

    // A favorite show that left the watchlist and has no history under its IMDb
    // id: Trakt may only list its history without that id. Ask before taking it
    // for removed.
    let unexplained: Vec<String> = {
        let asked: HashSet<&str> = local_shows
            .iter()
            .map(String::as_str)
            .chain(remote_shows.shows.iter().map(|s| s.media.imdb_id.as_str()))
            .collect();
        let was_listed = |id: &str| synced.as_ref().is_some_and(|s| s.favorites.contains(id));
        local_favs_all
            .iter()
            .filter(|m| m.kind == MediaKind::Show)
            .map(|m| m.imdb_id.trim())
            .filter(|id| was_listed(id) && !listed.contains(*id) && !asked.contains(id))
            .map(str::to_owned)
            .collect()
    };
    if !unexplained.is_empty() {
        local_shows.extend(unexplained);
        remote_shows = client.watched_shows_for(&token, &local_shows).await?;
    }

    // Shows whose Trakt history could not be checked this time.
    let unresolved = &remote_shows.unresolved;

    // Leave out what the user has just changed: Trakt is told, but its lists may
    // not show it yet.
    let mut recent = changes::recent();
    let mut newest = None;
    let mut here_since = ChangesHere::default();
    if let Some(synced) = &mut synced {
        let here = LocalKeys {
            favorites: local_favs_all.iter().map(|m| m.imdb_id.trim()).collect(),
            movies: local_watched.iter().map(|m| m.imdb_id.trim()).collect(),
            episodes: local_eps.iter().collect(),
        };
        forget_added_again(
            synced,
            &here,
            &remote_watchlist,
            &remote_watched,
            &remote_shows,
        );
        newest = synced.newest;
        let dates = dates_on_trakt(&remote_watchlist, &remote_watched, &remote_shows);
        here_since = apply_changes(synced, &recent, &dates, now_unix());
        recent.retain(|key| changes::on_its_way(key) || !here_since.added_again.contains(key));
    }
    let (synced, recent) = (synced, recent);
    let ChangesHere { told, removed, .. } = here_since;
    // Nor what it was told before the app was last closed, or by a sync.
    let left_alone: HashSet<String> = recent
        .iter()
        .cloned()
        .chain(told)
        .chain(changes::recently_sent_by_sync())
        .collect();
    let newest = newest_date(
        &remote_watchlist,
        &remote_watched,
        &remote_shows,
        now_unix(),
    )
    .max(newest);
    let as_set = |keys: &BTreeSet<String>| keys.iter().cloned().collect::<HashSet<String>>();
    let synced_favs = synced.as_ref().map(known_favorites);
    let synced_movies = synced.as_ref().map(|s| as_set(&s.movies));
    let synced_shows = synced.as_ref().map(|s| as_set(&s.shows));
    let synced_eps = synced.as_ref().map(|s| as_set(&s.episodes));

    let mut movies = plan_list(
        &local_watched,
        &remote_watched,
        synced_movies.as_ref(),
        media_key,
    );
    let title_key = |list: &'static str| move |m: &TraktMedia| change_key(list, &m.imdb_id, None);
    take_off(&mut movies, &removed, title_key(HISTORY));
    let fresh = |list: &'static str| {
        let left_alone = &left_alone;
        move |m: &TraktMedia| !left_alone.contains(&change_key(list, &m.imdb_id, None))
    };
    movies.retain(fresh(HISTORY));
    let SeriesPlan {
        episodes: mut eps,
        import: import_shows,
        push: mut push_shows,
        remove: remove_shows,
    } = series_plan(
        &local_shows_watched,
        &local_eps,
        &remote_shows,
        synced_shows.as_ref(),
        synced_eps.as_ref(),
        &left_alone,
        &removed,
    );

    let watch = {
        let ids = |items: &[TraktMedia]| items.iter().map(media_key).collect::<HashSet<_>>();
        let shows = |eps: &[TraktEpisode], without: &[TraktEpisode]| {
            let without: HashSet<&TraktEpisode> = without.iter().collect();
            eps.iter()
                .filter(|e| !without.contains(e))
                .map(|e| e.show_imdb_id.trim().to_owned())
                .collect::<HashSet<_>>()
        };
        let mut gone = ids(&movies.remove_local);
        let mut taken_back = ids(&movies.remove_remote);
        // Every title with a watch that stays, on either side.
        let mut seen: HashSet<String> = &ids(&local_watched) - &gone;
        seen.extend(&ids(&remote_watched) - &taken_back);
        seen.extend(shows(&local_eps, &eps.remove_local));
        seen.extend(shows(&remote_shows.episodes, &eps.remove_remote));
        let marked = local_shows_watched.iter().map(|(m, _)| media_key(m));
        seen.extend(marked.filter(|id| !remove_shows.contains(id)));
        // Trakt's history may not show yet what this run told it.
        let told = left_alone
            .iter()
            .filter_map(|key| key.strip_prefix("history:"));
        seen.extend(told.map(|key| key.split(':').next().unwrap_or(key).to_owned()));
        gone.extend(shows(&eps.remove_local, &[]));
        gone.extend(remove_shows.iter().cloned());
        taken_back.extend(shows(&eps.remove_remote, &[]));
        move |m: &TraktMedia| match media_key(m) {
            id if seen.contains(&id) => Watch::Seen,
            id if taken_back.contains(&id) => Watch::TakenBack,
            id if unresolved.contains(&id) => Watch::Unknown,
            id if gone.contains(&id) => Watch::Gone,
            _ => Watch::Unseen,
        }
    };
    let FavoritesPlan {
        list: mut favs,
        undecided,
    } = favorites_plan(&local_favs_all, &remote_watchlist, synced.as_ref(), watch);
    take_off(&mut favs, &removed, title_key(WATCHLIST));
    favs.retain(fresh(WATCHLIST));

    // Nor what Trakt refused lately: it would only refuse it again.
    let now = now_unix();
    let refused_before = synced.as_ref().map(|s| &s.refused);
    let mut refused = BTreeMap::new();
    if let Some(before) = refused_before {
        let (listed, seen) = (title_key(WATCHLIST), title_key(HISTORY));
        refused.extend(hold_refused(&mut favs.push, before, now, listed));
        refused.extend(hold_refused(&mut movies.push, before, now, seen));
        refused.extend(hold_refused(&mut push_shows, before, now, seen));
        refused.extend(hold_refused(&mut eps.push, before, now, episode_change_key));
    }

    // From here on the library changes. Whatever the user changed since the sync
    // began stays as it is now.
    let untouched = |key: String| !changes::changed_since(&key, started);
    let untouched_title = |list: &'static str| {
        move |m: &TraktMedia| !changes::changed_since(&change_key(list, &m.imdb_id, None), started)
    };
    let untouched_episode = |e: &TraktEpisode| untouched(episode_change_key(e));

    // Titles both sides have take Trakt's date: when it last saw them watched
    // (whole shows: only those it has watched to the end) or bookmarked.
    let fav_dates_here: HashMap<String, i64> = local_favs_all
        .iter()
        .map(|m| (m.imdb_id.trim().to_owned(), m.added_at))
        .collect();
    let watched_dates_here: HashMap<String, i64> = local_watched_all
        .iter()
        .map(|m| (m.imdb_id.trim().to_owned(), m.added_at))
        .collect();
    let fav_dates = changed_dates(
        remote_watchlist.iter().map(|m| (m.imdb_id.as_str(), m.at)),
        &fav_dates_here,
        |id| recent.contains(&change_key(WATCHLIST, id, None)),
    );
    let watched_dates = changed_dates(
        remote_watched
            .iter()
            .map(|m| (m.imdb_id.as_str(), m.at))
            .chain(
                remote_shows
                    .shows
                    .iter()
                    .filter(|s| s.fully_watched)
                    .map(|s| (s.media.imdb_id.as_str(), s.last_watched_at)),
            ),
        &watched_dates_here,
        |id| recent.contains(&change_key(HISTORY, id, None)),
    );

    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let mut report = TraktSyncReportItem {
        imported_bookmarks: count(
            store.add_favorites(
                favs.import
                    .iter()
                    .filter(|m| untouched_title(WATCHLIST)(m))
                    .map(to_stored)
                    .collect(),
            )?,
        ),
        imported_watched: count(
            store.add_watched(
                movies
                    .import
                    .iter()
                    .filter(|m| untouched_title(HISTORY)(m))
                    .map(to_stored)
                    .collect(),
            )?,
        ),
        imported_episodes: count(
            store.import_episodes(
                eps.import
                    .iter()
                    .filter(|e| untouched_episode(e))
                    .map(|e| (episode_key(e), remote_shows.episode_dates.get(e).copied()))
                    .collect(),
            )?,
        ),
        // Dated when Trakt last saw them watched, not now: a later new season
        // then doesn't make this mark look newer than Trakt's history.
        imported_shows: count(
            store.add_watched(
                import_shows
                    .iter()
                    .filter(|s| untouched_title(HISTORY)(&s.media))
                    .map(|s| StoredMedia {
                        added_at: s.last_watched_at.unwrap_or(0),
                        ..to_stored(&s.media)
                    })
                    .collect(),
            )?,
        ),
        removed_here: count(
            store.remove_favorites(&imdb_ids(
                favs.remove_local
                    .iter()
                    .filter(|m| untouched_title(WATCHLIST)(m)),
            ))? + store.remove_watched(&imdb_ids(
                movies
                    .remove_local
                    .iter()
                    .filter(|m| untouched_title(HISTORY)(m)),
            ))? + store.remove_watched(
                &remove_shows
                    .iter()
                    .filter(|id| untouched(change_key(HISTORY, id, None)))
                    .cloned()
                    .collect::<Vec<_>>(),
            )? + store.remove_watched_episodes(
                &eps.remove_local
                    .iter()
                    .filter(|e| untouched_episode(e))
                    .map(episode_key)
                    .collect::<Vec<_>>(),
            )?,
        ),
        ..TraktSyncReportItem::default()
    };
    let untouched_dates = |list: &'static str, dates: Vec<(String, i64)>| -> Vec<_> {
        dates
            .into_iter()
            .filter(|(id, _)| untouched(change_key(list, id, None)))
            .collect()
    };
    store.redate_favorites(&untouched_dates(WATCHLIST, fav_dates))?;
    store.redate_watched(&untouched_dates(HISTORY, watched_dates))?;
    let ep_redates: Vec<(String, i64)> = remote_shows
        .episode_dates
        .iter()
        .filter(|(e, _)| !recent.contains(&episode_change_key(e)) && untouched_episode(e))
        .map(|(e, &ts)| (episode_key(e), ts))
        .collect();
    store.redate_watched_episodes(&ep_redates)?;
    let mut play_updates: Vec<(String, u16)> = remote_watched
        .iter()
        .filter_map(|m| {
            let p = m.plays.filter(|&n| n >= 1)?;
            Some((
                m.imdb_id.trim().to_owned(),
                u16::try_from(p).unwrap_or(u16::MAX),
            ))
        })
        .collect();
    play_updates.extend(
        remote_shows
            .episode_plays
            .iter()
            .filter(|&(_, &p)| p >= 1)
            .map(|(e, &p)| (episode_key(e), u16::try_from(p).unwrap_or(u16::MAX))),
    );
    let merged_plays = store.merge_play_counts(&play_updates)?;
    let account_changed = store
        .synced_sets()
        .is_some_and(|s| !account.is_empty() && s.account != account);
    if account_changed
        || merged_plays > 0
        || report.imported_bookmarks > 0
        || report.imported_watched > 0
        || report.imported_episodes > 0
        || report.imported_shows > 0
        || report.removed_here > 0
    {
        crate::previews::clear();
    }

    // Send all local changes. Each runs to the end even when another fails (a
    // half-sent list is simply completed next time); the first error is
    // reported after all of them ran. Count what Trakt says it added, not what
    // was sent: it doesn't have every title, and numbers some shows differently.
    let out = Outgoing {
        acct,
        store,
        started,
        sent: StdMutex::default(),
    };
    let token = token.as_str();
    let shows_push = async {
        let mut total = TraktAdded::default();
        let mut sent = 0u32;
        for show in &push_shows {
            let add = |show: Vec<TraktMedia>| async move {
                let mut added = TraktAdded::default();
                for show in &show {
                    added = added.plus(client.add_show_to_history(token, show).await?);
                }
                Ok(added)
            };
            let added = out
                .add(std::slice::from_ref(show), 1, title_key(HISTORY), add)
                .await?;
            if added.episodes > 0 || added.shows > 0 {
                sent = sent.saturating_add(1);
            }
            total = total.plus(added);
        }
        Ok::<_, TraktError>((sent, total))
    };
    let removals = async {
        let favorites = out.remove(
            &favs.remove_remote,
            TITLES_PER_POST,
            title_key(WATCHLIST),
            |items| async move { client.remove_from_watchlist(token, &items).await },
        );
        let favorites = favorites.await?;
        let watched = out.remove(
            &movies.remove_remote,
            TITLES_PER_POST,
            title_key(HISTORY),
            |items| async move { client.remove_from_history(token, &items).await },
        );
        let watched = watched.await?;
        let episodes = out.remove(
            &eps.remove_remote,
            EPISODES_PER_POST,
            episode_change_key,
            |items| async move { client.remove_episodes_from_history(token, &items).await },
        );
        Ok::<_, TraktError>(favorites + watched + episodes.await?)
    };
    let (fav_res, watched_res, eps_res, shows_res, removed_res) = tokio::join!(
        out.add(
            &favs.push,
            TITLES_PER_POST,
            title_key(WATCHLIST),
            |items| async move { client.add_to_watchlist(token, &items).await }
        ),
        out.add(
            &movies.push,
            TITLES_PER_POST,
            title_key(HISTORY),
            |items| async move { client.add_to_history(token, &items).await }
        ),
        out.add(
            &eps.push,
            EPISODES_PER_POST,
            episode_change_key,
            |items| async move { client.add_episodes_to_history(token, &items).await }
        ),
        shows_push,
        removals,
    );
    let mut first_err = None;
    let mut take = |r: Result<TraktAdded, TraktError>| match r {
        Ok(a) => a,
        Err(e) => {
            first_err.get_or_insert(e);
            TraktAdded::default()
        }
    };
    let fav_added = take(fav_res);
    let watched_added = take(watched_res);
    let eps_added = take(eps_res);
    let (shows_sent, shows_added) = match shows_res {
        Ok(v) => v,
        Err(e) => {
            first_err.get_or_insert(e);
            (0, TraktAdded::default())
        }
    };
    match removed_res {
        Ok(n) => report.removed_on_trakt = count(n),
        Err(e) => {
            first_err.get_or_insert(e);
        }
    }
    report.pushed_bookmarks = fav_added.movies.saturating_add(fav_added.shows);
    report.pushed_watched = watched_added.movies;
    report.pushed_episodes = eps_added.episodes;
    report.pushed_shows = shows_sent;
    if let Some(e) = first_err {
        // Not remembered: the next sync works from the last finished one.
        return Err(e.into());
    }

    let refused_favs = refused_titles(WATCHLIST, &favs.push, &fav_added);
    let mut on_watchlist = listed.clone();
    on_watchlist.extend(
        favs.push
            .iter()
            .filter(|m| !refused_favs.contains(&change_key(WATCHLIST, &m.imdb_id, None)))
            .map(media_key),
    );
    let refused_now = [
        refused_favs,
        refused_titles(HISTORY, &movies.push, &watched_added),
        refused_titles(HISTORY, &push_shows, &shows_added),
        refused_episodes(&eps.push, &eps_added),
    ];
    refused.extend(refused_now.into_iter().flatten().map(|key| (key, now)));
    let titles: HashMap<&str, &str> = remote_shows
        .shows
        .iter()
        .map(|s| (s.media.imdb_id.as_str(), s.media.title.as_str()))
        .chain(
            local_favs_all
                .iter()
                .chain(&local_watched_all)
                .map(|m| (m.imdb_id.trim(), m.title.as_str())),
        )
        .filter(|(_, title)| !title.trim().is_empty())
        .collect();
    report.not_found = not_found_items(&refused, &titles);

    // Remember what both sides have now, for the next sync to tell additions
    // from removals.
    if !account.is_empty() {
        let favorites_here = store.list_favorites();
        let favs_here: HashSet<String> = favorites_here
            .iter()
            .map(|m| m.imdb_id.trim().to_owned())
            .collect();
        let watched_here = store.list_watched();
        let ids_of = |kind: MediaKind| -> HashSet<String> {
            watched_here
                .iter()
                .filter(|m| m.kind == kind)
                .map(|m| m.imdb_id.trim().to_owned())
                .collect()
        };
        let eps_here: HashSet<String> = store.list_watched_episodes(None).into_iter().collect();
        let keep =
            |remote: Vec<String>, here: &HashSet<String>, before: Option<&HashSet<String>>| {
                next_synced(remote, here, before)
                    .into_iter()
                    .collect::<BTreeSet<String>>()
            };
        let mut favorites = keep(
            listed.into_iter().collect(),
            &favs_here,
            synced_favs.as_ref(),
        );
        favorites.extend(undecided.into_iter().filter(|id| favs_here.contains(id)));
        let sets = SyncedSets {
            favorites,
            watchlisted: next_watchlisted(&favorites_here, &on_watchlist, synced.as_ref()),
            movies: keep(
                remote_watched.iter().map(media_key).collect(),
                &ids_of(MediaKind::Movie),
                synced_movies.as_ref(),
            ),
            shows: remember_series(
                keep(
                    remote_shows
                        .shows
                        .iter()
                        .map(|s| media_key(&s.media))
                        .collect(),
                    &ids_of(MediaKind::Show),
                    synced_shows.as_ref(),
                ),
                synced_shows.as_ref(),
                unresolved,
            ),
            episodes: remember_series(
                keep(
                    remote_shows.episodes.iter().map(episode_key).collect(),
                    &eps_here,
                    synced_eps.as_ref(),
                ),
                synced_eps.as_ref(),
                unresolved,
            ),
            refused,
            account,
            newest,
            changed: BTreeMap::new(),
        };
        let of_unresolved = |key: &str| {
            let id = key.split(':').nth(1).unwrap_or_default();
            unresolved.contains(id)
        };
        let sent = out.sent.into_inner().unwrap_or_default();
        store.update_synced_sets(&mut |before| {
            let mut sets = sets.clone();
            sets.changed = match (&changed_before, before) {
                (Some(settled), Some(before)) => {
                    let mut changed = before.changed;
                    // A show waits for its episodes.
                    let older = changed
                        .iter()
                        .filter(|(_, c)| lists_may_be_older(c, now))
                        .map(|(key, _)| changes::title_of(key).to_owned())
                        .collect::<HashSet<String>>();
                    changed.retain(|key, change| {
                        settled.get(key) != Some(change)
                            || told_lately(change, now)
                            || lists_may_be_older(change, now)
                            || (change.told.is_none() && older.contains(key))
                            || leaves_alone(&left_alone, key)
                            || of_unresolved(key)
                            || changes::changed_since(key, started)
                    });
                    changed
                }
                // Nobody has written down yet what changed during the first sync.
                _ => first_changes(store, started, &sent, now),
            };
            Some(sets)
        })?;
    }
    Ok(report)
}

/// Reports player state to Trakt (`action`: `"start"`, `"pause"`, `"stop"`;
/// `progress` 0–100). Movies: no season/episode. Episodes: show IMDb id + numbers.
/// No-op when Trakt isn't connected. Returns at once: Trakt is told in the
/// background, in the order of the calls and of the changes to the library.
#[flutter_rust_bridge::frb(sync)]
pub fn trakt_scrobble(
    action: String,
    imdb_id: String,
    season: Option<u32>,
    episode: Option<u32>,
    progress: f64,
) -> Result<()> {
    let Some(acct) = current_trakt() else {
        return Ok(());
    };
    let st = state()?;
    let store = st.store.clone();
    let action = match action.as_str() {
        "start" => ScrobbleAction::Start,
        "pause" => ScrobbleAction::Pause,
        "stop" => ScrobbleAction::Stop,
        other => return Err(anyhow!("unknown scrobble action: {other}")),
    };
    let target = match (season, episode) {
        (Some(s), Some(e)) => ScrobbleTarget::Episode {
            show_imdb_id: imdb_id,
            season: s,
            episode: e,
        },
        _ => ScrobbleTarget::Movie { imdb_id },
    };
    let report = PlayerReport::new(&acct, action, target, progress);
    st.runtime.spawn(async move {
        if report.send(&acct, store.as_ref()).await.is_err() {
            tracing::warn!(target: "phoenix_diag::accounts.sync::failed", "sync failed");
        }
    });
    Ok(())
}

/// How far the player is, on its way to Trakt.
struct PlayerReport {
    action: ScrobbleAction,
    target: ScrobbleTarget,
    progress: f64,
    place: PlaceInLine,
    /// When Trakt will mark it watched.
    watched: Option<changes::OnItsWay>,
    number: u64,
}

/// Counts what the player reported.
static REPORTS: AtomicU64 = AtomicU64::new(0);

impl PlayerReport {
    /// Call it when the player reports: that decides the order.
    fn new(
        acct: &TraktAccount,
        action: ScrobbleAction,
        target: ScrobbleTarget,
        progress: f64,
    ) -> Self {
        let (id, episode) = Self::title(&target);
        let key = change_key(HISTORY, id, episode);
        // Trakt marks a stop at 80 % or more as watched.
        let watched = if action != ScrobbleAction::Stop {
            changes::playing(key);
            None
        } else if progress >= 80.0 {
            Some(changes::OnItsWay::begin(vec![key]))
        } else {
            changes::stopped(&key);
            None
        };
        Self {
            action,
            target,
            progress,
            place: acct.place_in_line(),
            watched,
            number: REPORTS.fetch_add(1, Ordering::Relaxed) + 1,
        }
    }

    fn title(target: &ScrobbleTarget) -> (&str, Option<(u32, u32)>) {
        match target {
            ScrobbleTarget::Movie { imdb_id } => (imdb_id, None),
            ScrobbleTarget::Episode {
                show_imdb_id,
                season,
                episode,
            } => (show_imdb_id, Some((*season, *episode))),
        }
    }

    async fn send(self, acct: &TraktAccount, store: &dyn AppStore) -> Result<()> {
        let turn = self.place.turn().await;
        if !acct.is_connected().await {
            return Ok(());
        }
        // Playing or paused is only news until the next report. Trakt takes a
        // write per second, and the stop must not wait behind old ones.
        let outdated = self.number != REPORTS.load(Ordering::Relaxed);
        if outdated && self.action != ScrobbleAction::Stop {
            return Ok(());
        }
        let (action, target, progress) = (self.action, &self.target, self.progress);
        acct.with_token(|token| async move {
            acct.client()
                .scrobble(&token, action, target, progress)
                .await
        })
        .await?;
        let told = self.watched.map(changes::OnItsWay::told);
        if let Some(told) = told {
            note_told(store, &told, true);
            drop(turn);
            note_favorite(acct, store, Self::title(target).0, Told::Watch).await;
        }
        Ok(())
    }
}

/// What Trakt was just told about a favorite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    /// It is one: Trakt accepted it for the watchlist.
    Favorite,
    /// Something about its history.
    Watch,
}

/// Remembers a favorite Trakt was told something about outside a sync
/// ([`SyncedSets::watchlisted`]). Trakt may have taken it off the watchlist
/// by then, so a sync that doesn't find it there must not take it for removed;
/// once one finds it there again, it counts as synced as before.
async fn note_favorite(acct: &TraktAccount, store: &dyn AppStore, id: &str, told: Told) {
    let id = id.trim();
    let is_it = |m: &StoredMedia| m.imdb_id.trim() == id;
    if !store.list_favorites().iter().any(is_it) {
        return;
    }
    // A sync under way saves its own sets when it is done, and may give the
    // favorite another date.
    let _sync = acct.sync_guard().await;
    let favorites = store.list_favorites();
    let Some(at) = favorites.iter().find(|m| is_it(m)).map(|m| m.added_at) else {
        return;
    };
    let account = acct.username().unwrap_or_default();
    let Some(mut sets) = store
        .synced_sets()
        .filter(|s| !account.is_empty() && s.account == account)
    else {
        return; // The first sync only adds.
    };
    let was_synced = sets.favorites.remove(id);
    if told == Told::Watch && !was_synced && !sets.watchlisted.contains_key(id) {
        return; // Not sent yet: the next sync does that.
    }
    if told == Told::Favorite || was_synced {
        sets.watchlisted.insert(id.to_owned(), at);
    }
    if store.set_synced_sets(Some(sets)).is_err() {
        tracing::warn!(target: "phoenix_diag::accounts.sync::failed", "sync failed");
    }
}

/// Whether this title is a favorite with nothing of it watched here: it belongs
/// on the watchlist, which Trakt took it off when it was watched. A show goes by
/// its episodes, as Trakt's history does.
fn is_unwatched_favorite(store: &dyn AppStore, id: &str) -> bool {
    let id = id.trim();
    let is_it = |m: &StoredMedia| m.imdb_id.trim() == id;
    let is_watched_movie = |m: &StoredMedia| m.kind == MediaKind::Movie && is_it(m);
    store.list_favorites().iter().any(is_it)
        && !store.list_watched().iter().any(is_watched_movie)
        && store.list_watched_episodes(Some(id)).is_empty()
}

/// Takes watches back on Trakt with `remove` and puts the title back on the
/// watchlist if it is a favorite nobody has watched any more. The favorite comes
/// first, so no other device sees it on neither list, but never stands in the way.
async fn take_watch_back<F>(
    client: &TraktClient,
    token: &str,
    favorite: Option<&TraktMedia>,
    remove: F,
) -> Result<(), TraktError>
where
    F: std::future::Future<Output = Result<(), TraktError>>,
{
    if let Some(media) = favorite {
        let items = std::slice::from_ref(media);
        if client.add_to_watchlist(token, items).await.is_err() {
            tracing::warn!(target: "phoenix_diag::accounts.sync::failed", "sync failed");
        }
    }
    remove.await
}

/// A change the user makes, before it is made: a sync leaves it alone from here
/// on, and Trakt will be told in the order in which these were taken.
pub(crate) struct Telling {
    change: changes::OnItsWay,
    place: PlaceInLine,
}

impl Telling {
    fn new(acct: &TraktAccount, keys: Vec<String>) -> Self {
        // In this order: a sync that has its turn before this one, but doesn't
        // know of the change, is put right by it.
        let change = changes::OnItsWay::begin(keys);
        let place = acct.place_in_line();
        Self { change, place }
    }

    /// For a title's button. `None` when Trakt isn't set up.
    pub(crate) fn of_title(imdb_id: &str, list: TraktList) -> Option<Self> {
        let key = change_key(list.key(), imdb_id, None);
        Some(Self::new(current_trakt()?.as_ref(), vec![key]))
    }

    /// For the marks of a show's episodes. `None` when Trakt isn't set up.
    pub(crate) fn of_episodes(show_imdb_id: &str, episodes: &[(u32, u32)]) -> Option<Self> {
        let keys = episode_keys(show_imdb_id, episodes);
        Some(Self::new(current_trakt()?.as_ref(), keys))
    }
}

fn episode_keys(show_imdb_id: &str, episodes: &[(u32, u32)]) -> Vec<String> {
    let episodes = episodes.iter();
    episodes
        .map(|&ep| change_key(HISTORY, show_imdb_id, Some(ep)))
        .collect()
}

/// Pushes one local Bookmark / Watched change to Trakt in the background.
/// Called by the store API after a toggle; failures are logged only.
pub(crate) fn push_toggle_in_background(
    telling: Option<Telling>,
    item: StoredMedia,
    list: TraktList,
    added: bool,
) {
    let (Some(telling), Some(acct)) = (telling, current_trakt()) else {
        return;
    };
    let Ok(st) = state() else { return };
    let store = st.store.clone();
    st.runtime.spawn(async move {
        push_toggle(&acct, store.as_ref(), telling, &item, list, added).await
    });
}

async fn push_toggle(
    acct: &TraktAccount,
    store: &dyn AppStore,
    telling: Telling,
    item: &StoredMedia,
    list: TraktList,
    added: bool,
) {
    let turn = telling.place.turn().await;
    if !acct.is_connected().await {
        return;
    }
    let media = to_trakt(item);
    let media = &media;
    let unmarked = matches!((list, added), (TraktList::History, false));
    let back = (unmarked && is_unwatched_favorite(store, &item.imdb_id)).then_some(media);
    let result = acct
        .with_token(|token| {
            let items = std::slice::from_ref(media);
            async move {
                let c = acct.client();
                match (list, added) {
                    (TraktList::Watchlist, true) => {
                        c.add_to_watchlist(&token, items).await.map(Some)
                    }
                    (TraktList::Watchlist, false) => {
                        c.remove_from_watchlist(&token, items).await.map(|()| None)
                    }
                    // A whole show: only its aired episodes not watched yet.
                    (TraktList::History, true) if media.kind == TraktKind::Show => {
                        c.add_show_to_history(&token, media).await.map(Some)
                    }
                    (TraktList::History, true) => c.add_to_history(&token, items).await.map(Some),
                    (TraktList::History, false) => {
                        let remove = c.remove_from_history(&token, items);
                        take_watch_back(c, &token, back, remove)
                            .await
                            .map(|()| None)
                    }
                }
            }
        })
        .await;
    match result {
        Ok(answer) => {
            // Nothing was sent for a show Trakt seems to have already. If that is
            // only because its lists still show what was removed just now, the
            // next sync adds it.
            let nothing = |a: &TraktAdded| list == TraktList::History && a.is_nothing();
            if answer.as_ref().is_some_and(nothing) {
                drop(telling.change);
            } else {
                note_told(store, &telling.change.told(), added);
            }
            if back.is_some() {
                changes::told_too(change_key(WATCHLIST, &item.imdb_id, None));
            }
            // Below it may have to wait for a sync, and that for its turn.
            drop(turn);
            let refused = answer.is_some_and(|a| !a.missing.is_empty());
            let told = match list {
                TraktList::History => Some(Told::Watch),
                TraktList::Watchlist => (added && !refused).then_some(Told::Favorite),
            };
            if let Some(told) = told {
                note_favorite(acct, store, &item.imdb_id, told).await;
            }
        }
        Err(_) => tracing::warn!(target: "phoenix_diag::accounts.sync::failed", "sync failed"),
    }
}

/// Pushes individual episode watched toggles to Trakt in the background.
pub(crate) fn push_episodes_in_background(
    telling: Option<Telling>,
    show_imdb_id: String,
    episodes: Vec<(u32, u32)>,
    added: bool,
) {
    if episodes.is_empty() {
        return;
    }
    let (Some(telling), Some(acct)) = (telling, current_trakt()) else {
        return;
    };
    let Ok(st) = state() else { return };
    let store = st.store.clone();
    st.runtime.spawn(async move {
        let (acct, store) = (acct.as_ref(), store.as_ref());
        push_episodes(acct, store, telling, &show_imdb_id, &episodes, added).await;
    });
}

async fn push_episodes(
    acct: &TraktAccount,
    store: &dyn AppStore,
    telling: Telling,
    show_imdb_id: &str,
    episodes: &[(u32, u32)],
    added: bool,
) {
    let turn = telling.place.turn().await;
    if !acct.is_connected().await {
        return;
    }
    let items: Vec<TraktEpisode> = episodes
        .iter()
        .map(|&(season, episode)| TraktEpisode {
            show_imdb_id: show_imdb_id.to_owned(),
            season,
            episode,
        })
        .collect();
    let show = TraktMedia {
        kind: TraktKind::Show,
        imdb_id: show_imdb_id.to_owned(),
        title: String::new(),
        year: None,
        at: None,
        plays: None,
    };
    let back = (!added && is_unwatched_favorite(store, show_imdb_id)).then_some(&show);
    let result = acct
        .with_token(|token| {
            let items = &items;
            async move {
                let c = acct.client();
                if added {
                    c.add_episodes_to_history(&token, items).await.map(|_| ())
                } else {
                    let remove = c.remove_episodes_from_history(&token, items);
                    take_watch_back(c, &token, back, remove).await
                }
            }
        })
        .await;
    match result {
        Ok(()) => {
            note_told(store, &telling.change.told(), added);
            if back.is_some() {
                changes::told_too(change_key(WATCHLIST, show_imdb_id, None));
            }
            drop(turn);
            note_favorite(acct, store, show_imdb_id, Told::Watch).await;
        }
        Err(_) => tracing::warn!(target: "phoenix_diag::accounts.sync::failed", "sync failed"),
    }
}

/// Which Trakt list a local toggle maps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TraktList {
    /// Bookmarks ↔ watchlist.
    Watchlist,
    /// Watched ↔ history.
    History,
}

impl TraktList {
    fn key(self) -> &'static str {
        match self {
            Self::Watchlist => WATCHLIST,
            Self::History => HISTORY,
        }
    }
}

// ---------------------------------------------------------------- OpenSubtitles.com

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedOsLogin {
    username: String,
    password: String,
    token: String,
    host: String,
    level: String,
    vip: bool,
    allowed_downloads: i64,
}

fn load_os_login(secrets: &dyn SecretStore) -> Option<SavedOsLogin> {
    secrets
        .get(OS_LOGIN_KEY)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
}

/// Restores a saved OpenSubtitles.com session at startup (no network).
pub(crate) fn restore_opensubtitles_session() {
    let Ok(st) = state() else { return };
    if let (Some(p), Some(saved)) = (current_oscom(), load_os_login(st.secrets.as_ref())) {
        p.restore_session(&saved.token, &saved.host);
    }
}

/// Re-logs in with the saved credentials (token expired); returns whether it worked.
pub(crate) async fn relogin_opensubtitles() -> bool {
    let Ok(st) = state() else { return false };
    let (Some(p), Some(saved)) = (current_oscom(), load_os_login(st.secrets.as_ref())) else {
        return false;
    };
    match p.login(&saved.username, &saved.password).await {
        Ok(acct) => {
            let updated = SavedOsLogin {
                token: acct.token,
                host: acct.host,
                ..saved
            };
            if let Ok(json) = serde_json::to_string(&updated) {
                let _ = st.secrets.set(OS_LOGIN_KEY, &json);
            }
            true
        }
        Err(_) => {
            tracing::warn!(target: "phoenix_diag::accounts.sign_in::failed", "session renewal failed");
            false
        }
    }
}

/// Documented OpenSubtitles.com anonymous (API-key-only) daily quota.
const OS_GUEST_DEFAULT_QUOTA: i64 = 5;

/// Combines live `/infos/user` data with any very recent `/download` quota
/// observation (guarding against brief server-side `/infos/user` cache lag
/// right after downloading a subtitle) and falls back gracefully when offline.
fn resolve_signed_in_quota(
    saved_allowed: i64,
    user_info: Option<&OsComUserInfo>,
    recent_download: Option<&OsComQuota>,
    last_download: Option<&OsComQuota>,
) -> (i64, Option<i64>) {
    if let Some(info) = user_info {
        let allowed = if info.allowed_downloads > 0 {
            info.allowed_downloads
        } else {
            saved_allowed
        };
        let remaining = match recent_download {
            Some(q) if q.remaining_downloads < info.remaining_downloads => q.remaining_downloads,
            _ => info.remaining_downloads,
        };
        return (allowed, Some(remaining));
    }
    if let Some(q) = last_download {
        return (
            q.allowed_downloads.unwrap_or(saved_allowed),
            Some(q.remaining_downloads),
        );
    }
    (saved_allowed, None)
}

/// Current OpenSubtitles.com status (fetches live remaining downloads when signed in,
/// or reports observed guest quota when only an API key is configured).
pub async fn opensubtitles_status() -> Result<OpenSubtitlesStatusItem> {
    let st = state()?;
    let custom_api_key = load_saved_os_api_key(st.secrets.as_ref()).is_some();
    let has_build_key = build_os_api_key().is_some();
    let Some(p) = current_oscom() else {
        return Ok(OpenSubtitlesStatusItem {
            configured: false,
            custom_api_key,
            has_build_key,
            signed_in: false,
            username: None,
            level: None,
            vip: false,
            allowed_downloads: 0,
            remaining_downloads: None,
        });
    };
    let saved = load_os_login(st.secrets.as_ref());
    let signed_in = p.is_signed_in() && saved.is_some();
    if !signed_in {
        let guest_quota = p.last_download_quota();
        return Ok(OpenSubtitlesStatusItem {
            configured: true,
            custom_api_key,
            has_build_key,
            signed_in: false,
            username: None,
            level: None,
            vip: false,
            allowed_downloads: guest_quota
                .as_ref()
                .and_then(|q| q.allowed_downloads)
                .unwrap_or(OS_GUEST_DEFAULT_QUOTA),
            remaining_downloads: guest_quota.map(|q| q.remaining_downloads),
        });
    }
    let p_fetch = p.clone();
    let info = run(async move {
        let res = match p_fetch.user_info().await {
            Ok(info) => Some(info),
            Err(e) if e.to_string().contains("401") && relogin_opensubtitles().await => {
                p_fetch.user_info().await.ok()
            }
            Err(_) => None,
        };
        Ok(res)
    })
    .await?;
    let recent = p.recent_download_quota(Duration::from_secs(30));
    let last = p.last_download_quota();
    let saved_allowed = saved.as_ref().map_or(0, |s| s.allowed_downloads);
    let (allowed, remaining) =
        resolve_signed_in_quota(saved_allowed, info.as_ref(), recent.as_ref(), last.as_ref());
    Ok(OpenSubtitlesStatusItem {
        configured: true,
        custom_api_key,
        has_build_key,
        signed_in: true,
        username: saved.as_ref().map(|s| s.username.clone()),
        level: info
            .as_ref()
            .map(|i| i.level.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| saved.as_ref().map(|s| s.level.clone())),
        vip: info
            .as_ref()
            .map(|i| i.vip)
            .unwrap_or_else(|| saved.as_ref().is_some_and(|s| s.vip)),
        allowed_downloads: allowed,
        remaining_downloads: remaining,
    })
}

/// Whether OpenSubtitles.com has an API key, and who is signed in, without
/// asking its server (the phone setup page looks every two seconds).
pub(crate) fn opensubtitles_account() -> (bool, Option<String>) {
    let Some(provider) = current_oscom() else {
        return (false, None);
    };
    let name = state()
        .ok()
        .filter(|_| provider.is_signed_in())
        .and_then(|st| load_os_login(st.secrets.as_ref()))
        .map(|login| login.username);
    (true, name)
}

/// Saves an OpenSubtitles.com consumer API key without requiring a user login,
/// enabling guest mode (~5 downloads/day per IP, used as last resort after
/// embedded subtitles and Stremio v3).
pub async fn opensubtitles_save_api_key(api_key: String) -> Result<OpenSubtitlesStatusItem> {
    let key = api_key.trim().to_owned();
    if key.is_empty() {
        anyhow::bail!("Enter your OpenSubtitles.com API key (free at opensubtitles.com/consumers)");
    }
    opensubtitles_logout().await?;
    let st = state()?;
    st.secrets
        .set(OS_API_KEY, &key)
        .context("couldn't save OpenSubtitles API key to the OS keychain")?;
    let provider = Arc::new(OpenSubtitlesComProvider::new(&key)?);
    set_current_oscom(Some(provider))?;
    opensubtitles_status().await
}

/// Signs in to OpenSubtitles.com; credentials (and optional user-entered API
/// key) are kept in the OS keychain so the session can be renewed when its
/// token expires.
pub async fn opensubtitles_login(
    username: String,
    password: String,
    api_key: Option<String>,
) -> Result<OpenSubtitlesStatusItem> {
    let st = state()?;
    let user = username.trim().to_owned();
    if user.is_empty() || password.is_empty() {
        anyhow::bail!("Enter your OpenSubtitles.com username and password");
    }
    let entered_key = api_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let active_key = entered_key
        .clone()
        .or_else(|| resolve_os_api_key(st.secrets.as_ref(), build_os_api_key()).map(|(k, _)| k))
        .ok_or_else(|| {
            anyhow!("Enter your OpenSubtitles.com API key (free at opensubtitles.com/consumers)")
        })?;
    let provider = Arc::new(OpenSubtitlesComProvider::new(&active_key)?);
    let secrets = st.secrets.clone();
    let provider_for_login = provider.clone();
    run(async move {
        let acct = provider_for_login.login(&user, &password).await?;
        let saved = SavedOsLogin {
            username: user,
            password,
            token: acct.token,
            host: acct.host,
            level: acct.level,
            vip: acct.vip,
            allowed_downloads: acct.allowed_downloads,
        };
        if let Some(k) = entered_key {
            secrets
                .set(OS_API_KEY, &k)
                .context("couldn't save OpenSubtitles API key to the OS keychain")?;
        }
        secrets
            .set(OS_LOGIN_KEY, &serde_json::to_string(&saved)?)
            .context("couldn't save the login to the OS keychain")?;
        Ok(())
    })
    .await?;
    set_current_oscom(Some(provider))?;
    opensubtitles_status().await
}

/// Signs out of OpenSubtitles.com and forgets the saved login.
pub async fn opensubtitles_logout() -> Result<()> {
    let st = state()?;
    let secrets = st.secrets.clone();
    if let Some(p) = current_oscom() {
        run(async move {
            p.logout().await;
            Ok(())
        })
        .await?;
    }
    secrets.delete(OS_LOGIN_KEY)?;
    Ok(())
}

/// Removes a user-saved OpenSubtitles.com API key from the OS keychain and signs out.
/// Falls back to a build-time key if present.
pub async fn opensubtitles_clear_api_key() -> Result<OpenSubtitlesStatusItem> {
    opensubtitles_logout().await?;
    let st = state()?;
    st.secrets.delete(OS_API_KEY)?;
    let fallback = build_initial_oscom(st.secrets.as_ref());
    set_current_oscom(fallback)?;
    opensubtitles_status().await
}

#[cfg(test)]
mod favorites_tests;
#[cfg(test)]
mod order_tests;

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use phoenix_secrets::MemorySecretStore;

    #[test]
    fn a_refused_phone_sign_in_is_kept_for_a_while_and_dropped_with_the_page() {
        let mut pending = PendingTraktAuth::default();
        assert!(pending.phone_sign_in().is_none(), "Trakt is asked");
        pending.phone_error = Some((Instant::now(), "invalid_client".into()));
        assert!(matches!(
            pending.phone_sign_in(),
            Some(PhoneTraktSignIn::Failed(e)) if e == "invalid_client"
        ));
        if let Some(long_ago) = Instant::now().checked_sub(PHONE_RETRY) {
            pending.phone_error = Some((long_ago, "invalid_client".into()));
            assert!(pending.phone_sign_in().is_none(), "asked again");
        }
        // Another Client ID or a closed page: start over, and throw away what
        // Trakt still answers to the request before.
        pending.phone_error = Some((Instant::now(), "invalid_client".into()));
        let round = pending.phone_round;
        pending.drop_phone();
        assert!(pending.phone_sign_in().is_none());
        assert_ne!(pending.phone_round, round);
    }

    #[test]
    fn episode_plan_owns_series_and_preserves_unresolved_removals() {
        let id = "tt0000001";
        let show = TraktMedia {
            kind: TraktKind::Show,
            imdb_id: id.into(),
            title: "Demo".into(),
            year: None,
            at: None,
            plays: None,
        };
        let local = [(show.clone(), 100_000)];
        let eps = [1, 2].map(|episode| TraktEpisode {
            show_imdb_id: id.into(),
            season: 1,
            episode,
        });
        let mut remote = TraktWatchedShows::default();
        let empty = HashSet::new();
        let first = series_plan(&local, &eps, &remote, None, None, &empty, &empty);
        assert_eq!(first.episodes.push.len(), 2);
        assert!(first.push.is_empty());
        let prior = HashSet::from(eps.clone().map(|e| episode_key(&e)));
        let shows = HashSet::from([id.to_owned()]);
        remote.unresolved.insert(id.into());
        let unknown = series_plan(
            &local,
            &eps,
            &remote,
            Some(&shows),
            Some(&prior),
            &empty,
            &empty,
        );
        assert!(unknown.push.is_empty() && unknown.remove.is_empty());
        assert!(unknown.episodes.push.is_empty() && unknown.episodes.remove_local.is_empty());
        let saved: HashSet<_> = remember_series(BTreeSet::new(), Some(&prior), &remote.unresolved)
            .into_iter()
            .collect();
        assert_eq!(saved, prior);
        remote.unresolved.clear();
        remote.shows.push(TraktWatchedShow {
            media: show,
            fully_watched: false,
            last_watched_at: Some(10_000),
        });
        remote.episodes.push(eps[0].clone());
        let plan = series_plan(
            &local,
            &eps,
            &remote,
            Some(&shows),
            Some(&saved),
            &empty,
            &empty,
        );
        assert_eq!(plan.remove, [id]);
        assert_eq!(plan.episodes.remove_local, [eps[1].clone()]);
        assert!(plan.push.is_empty() && plan.episodes.push.is_empty());
        remote.shows[0].fully_watched = true;
        remote.episodes.push(eps[1].clone());
        let reversed = series_plan(
            &[],
            &eps[..1],
            &remote,
            Some(&shows),
            Some(&saved),
            &empty,
            &empty,
        );
        assert_eq!(reversed.episodes.remove_remote, [eps[1].clone()]);
        assert!(reversed.import.is_empty());
    }

    /// A Trakt that numbers a show on over its seasons (season 2 starts at 3)
    /// and answers a history write like the real one: what it doesn't know
    /// comes back once per miss. Returns its address and the writes it got.
    async fn trakt_with_other_numbers() -> (String, Arc<StdMutex<Vec<serde_json::Value>>>) {
        use axum::{
            routing::{get, post},
            Json, Router,
        };
        use serde_json::{json, Value};

        async fn none() -> Json<Value> {
            Json(json!([]))
        }
        fn refuse(sent: &Value) -> Value {
            let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
            let (mut seasons, mut episodes) = (Vec::new(), Vec::new());
            let mut added = 0;
            for show in list(&sent["shows"]) {
                for season in list(&show["seasons"]) {
                    let known: &[u64] = match season["number"].as_u64() {
                        Some(1) => &[1, 2],
                        Some(2) => &[3, 4],
                        _ => {
                            seasons.push(json!({
                                "ids": show["ids"], "seasons": [{ "number": season["number"] }]
                            }));
                            continue;
                        }
                    };
                    for ep in list(&season["episodes"]) {
                        if ep["number"].as_u64().is_some_and(|n| known.contains(&n)) {
                            added += 1;
                        } else {
                            episodes.push(json!({
                                "ids": show["ids"],
                                "seasons": [{ "number": season["number"], "episodes": [ep] }]
                            }));
                        }
                    }
                }
            }
            json!({
                "added": { "movies": 0, "episodes": added },
                "not_found": {
                    "movies": sent["movies"], "shows": [], "seasons": seasons, "episodes": episodes
                }
            })
        }

        let writes = Arc::new(StdMutex::new(Vec::new()));
        let write = {
            let writes = writes.clone();
            move |Json(sent): Json<Value>| async move {
                let answer = refuse(&sent);
                writes.lock().unwrap().push(sent);
                Json(answer)
            }
        };
        let app = Router::new()
            .route("/sync/watchlist/movies", get(none))
            .route("/sync/watchlist/shows", get(none))
            .route("/sync/watched/movies", get(none))
            .route(
                "/sync/watched/shows",
                get(|| async {
                    Json(json!([{
                        "show": { "title": "Long Runner", "aired_episodes": 4,
                                  "ids": { "trakt": 1, "imdb": "tt0000901" } },
                        "seasons": [
                            { "number": 1, "episodes": [{ "number": 1 }, { "number": 2 }] },
                            { "number": 2, "episodes": [{ "number": 3 }, { "number": 4 }] }
                        ]
                    }]))
                }),
            )
            .route("/sync/history", post(write.clone()))
            .route("/sync/watchlist", post(write));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), writes)
    }

    pub(super) fn trakt_account(base: &str) -> TraktAccount {
        let secrets = MemorySecretStore::default();
        let tokens = serde_json::json!({
            "access_token": "tok", "refresh_token": "ref", "expires_at": i64::MAX
        });
        secrets
            .set(phoenix_trakt::TOKENS_KEY, &tokens.to_string())
            .unwrap();
        secrets.set(phoenix_trakt::USERNAME_KEY, "sintel").unwrap();
        let cfg = TraktConfig {
            client_id: "cid".into(),
            api_base: base.into(),
            auth_base: base.into(),
            write_gap: std::time::Duration::ZERO,
        };
        TraktAccount::new(cfg, Arc::new(secrets)).unwrap()
    }

    /// A library with a show in the catalog's numbers (each season starts at 1)
    /// and a movie Trakt doesn't know.
    fn library_with_other_numbers(name: &str) -> phoenix_store::JsonFileStore {
        let dir = std::env::temp_dir().join(format!("phoenix-trakt-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = phoenix_store::JsonFileStore::open(dir.join("state.json")).unwrap();
        let title = |id: &str, kind, title: &str| TraktMedia {
            kind,
            imdb_id: id.into(),
            title: title.into(),
            year: None,
            at: Some(100),
            plays: None,
        };
        store
            .add_watched(vec![
                to_stored(&title("tt0000901", TraktKind::Show, "Long Runner")),
                to_stored(&title("tt0000902", TraktKind::Movie, "Home Movie")),
            ])
            .unwrap();
        let eps = ["S01E01", "S01E02", "S02E01", "S02E02", "S03E01"];
        store
            .add_watched_episodes(eps.map(|e| format!("tt0000901:{e}")).to_vec())
            .unwrap();
        store
    }

    #[tokio::test]
    async fn a_sync_does_not_send_again_what_trakt_refused() {
        let _turn = crate::previews::TEST_TURN.lock().await;
        let (base, writes) = trakt_with_other_numbers().await;
        let acct = trakt_account(&base);
        let store = library_with_other_numbers("refused");

        sync_with_trakt(&acct, &store).await.unwrap();
        assert_eq!(writes.lock().unwrap().len(), 2, "the movie, the episodes");
        sync_with_trakt(&acct, &store).await.unwrap();
        assert_eq!(writes.lock().unwrap().len(), 2, "nothing new to send");

        // A new mark still goes out, alone.
        store
            .add_watched_episodes(vec!["tt0000901:S03E02".into()])
            .unwrap();
        sync_with_trakt(&acct, &store).await.unwrap();
        let writes = writes.lock().unwrap();
        assert_eq!(writes.len(), 3);
        assert_eq!(
            writes[2]["shows"][0]["seasons"],
            serde_json::json!([{ "number": 3, "episodes": [{ "number": 2 }] }])
        );
    }

    #[tokio::test]
    async fn a_sync_names_what_is_not_on_trakt_every_time() {
        let _turn = crate::previews::TEST_TURN.lock().await;
        let (base, _) = trakt_with_other_numbers().await;
        let acct = trakt_account(&base);
        let store = library_with_other_numbers("names");
        // Also a favorite: one line per title, whatever list it was sent for.
        store
            .add_favorites(vec![store
                .list_watched()
                .into_iter()
                .find(|m| m.imdb_id == "tt0000902")
                .unwrap()])
            .unwrap();
        let names = |r: &TraktSyncReportItem| -> Vec<(String, u32)> {
            r.not_found
                .iter()
                .map(|n| (n.title.clone(), n.episodes))
                .collect()
        };
        let all = [("Long Runner".to_owned(), 3), ("Home Movie".to_owned(), 0)];

        let first = sync_with_trakt(&acct, &store).await.unwrap();
        assert_eq!(names(&first), all);
        let again = sync_with_trakt(&acct, &store).await.unwrap();
        assert_eq!(names(&again), all, "also when nothing is sent");

        // No longer watched here: nothing to say about it.
        store.remove_watched(&["tt0000902".into()]).unwrap();
        store.remove_favorites(&["tt0000902".into()]).unwrap();
        let later = sync_with_trakt(&acct, &store).await.unwrap();
        assert_eq!(names(&later), all[..1]);
    }

    #[tokio::test]
    async fn what_trakt_refused_is_tried_again_after_a_week() {
        let _turn = crate::previews::TEST_TURN.lock().await;
        let (base, writes) = trakt_with_other_numbers().await;
        let acct = trakt_account(&base);
        let store = library_with_other_numbers("week");
        sync_with_trakt(&acct, &store).await.unwrap();
        let age = |secs: i64| {
            let mut sets = store.synced_sets().unwrap();
            sets.refused.values_mut().for_each(|at| *at -= secs);
            store.set_synced_sets(Some(sets)).unwrap();
        };
        age(REFUSED_WINDOW_SECS - 60);
        sync_with_trakt(&acct, &store).await.unwrap();
        assert_eq!(writes.lock().unwrap().len(), 2, "not a week yet");
        age(120);
        sync_with_trakt(&acct, &store).await.unwrap();
        assert_eq!(writes.lock().unwrap().len(), 4);
    }

    #[test]
    fn resolve_trakt_client_id_prefers_keychain_and_reads_legacy_json() {
        let secrets = MemorySecretStore::default();
        assert_eq!(resolve_trakt_client_id(&secrets, None), None);
        assert_eq!(
            resolve_trakt_client_id(&secrets, Some("b-id".into())),
            Some(("b-id".into(), false))
        );

        // Legacy entries written with client_secret still load client_id cleanly.
        secrets
            .set(
                TRAKT_APP_KEYS_KEY,
                r#"{"client_id":" u-id ","client_secret":"legacy-sec"}"#,
            )
            .unwrap();
        assert_eq!(
            resolve_trakt_client_id(&secrets, Some("b-id".into())),
            Some(("u-id".into(), true))
        );

        let current = SavedTraktApp {
            client_id: " pkce-id ".into(),
        };
        secrets
            .set(
                TRAKT_APP_KEYS_KEY,
                &serde_json::to_string(&current).unwrap(),
            )
            .unwrap();
        assert_eq!(
            resolve_trakt_client_id(&secrets, Some("b-id".into())),
            Some(("pkce-id".into(), true))
        );
    }

    #[test]
    fn resolve_os_api_key_prefers_saved_keychain_over_build_default() {
        let secrets = MemorySecretStore::default();
        assert_eq!(resolve_os_api_key(&secrets, None), None);
        assert_eq!(
            resolve_os_api_key(&secrets, Some("build-key".into())),
            Some(("build-key".into(), false))
        );

        secrets.set(OS_API_KEY, "  user-key  ").unwrap();
        assert_eq!(
            resolve_os_api_key(&secrets, Some("build-key".into())),
            Some(("user-key".into(), true))
        );
    }

    #[test]
    fn resolve_signed_in_quota_prefers_fresher_download_and_falls_back_offline() {
        let info = OsComUserInfo {
            allowed_downloads: 20,
            remaining_downloads: 14,
            level: "Sub leecher".into(),
            vip: false,
        };
        // Normal live /infos/user response.
        assert_eq!(
            resolve_signed_in_quota(20, Some(&info), None, None),
            (20, Some(14))
        );

        // Recent /download already decremented to 13 while /infos/user still says 14.
        let recent = OsComQuota {
            remaining_downloads: 13,
            allowed_downloads: Some(20),
        };
        assert_eq!(
            resolve_signed_in_quota(20, Some(&info), Some(&recent), Some(&recent)),
            (20, Some(13))
        );

        // If 24h reset raised /infos/user back to 20, an old last_download doesn't pin it down.
        let reset = OsComUserInfo {
            remaining_downloads: 20,
            ..info.clone()
        };
        assert_eq!(
            resolve_signed_in_quota(20, Some(&reset), None, Some(&recent)),
            (20, Some(20))
        );

        // Offline /infos/user falls back to last observed /download quota.
        assert_eq!(
            resolve_signed_in_quota(20, None, None, Some(&recent)),
            (20, Some(13))
        );
    }
}
