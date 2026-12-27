//! Trakt.tv integration: OAuth 2.0 Authorization Code + PKCE (`S256`) sign-in
//! (Client ID only, no client secret), token refresh, scrobbling, and two-way
//! sync of the watchlist (Phoenix "Bookmarks") and watch history.
//!
//! - [`TraktClient`]: thin typed HTTP client for the Trakt v2 API.
//! - [`PkceAuthRequest`] & [`LoopbackAuthServer`]: PKCE challenge generation,
//!   callback validation (CSRF `state` check), and a one-shot `127.0.0.1`
//!   loopback HTTP listener for desktop sign-in.
//! - [`TraktAccount`]: the signed-in session. Tokens live in a
//!   [`SecretStore`] (OS keychain / app-private file on Android), never in the
//!   app's JSON state, and are refreshed automatically before they expire.
//! - [`plan_two_way`] / [`plan_two_way_episodes`] / [`plan_watched_shows`]: pure
//!   merge logic used to sync local lists.

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use phoenix_secrets::{SecretError, SecretStore};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{Notify, oneshot};

/// Default Trakt API endpoint.
pub const DEFAULT_API_BASE: &str = "https://api.trakt.tv";
/// Default Trakt OAuth authorize host (`GET /oauth/authorize`).
pub const DEFAULT_AUTH_BASE: &str = "https://auth.trakt.tv";
/// Fixed loopback port used for desktop PKCE sign-in (`127.0.0.1`).
///
/// Using a fixed high port guarantees exact `redirect_uri` matching for both
/// Trakt Development apps and strict Production apps.
pub const DESKTOP_LOOPBACK_PORT: u16 = 43821;
/// Loopback callback path for desktop PKCE sign-in.
pub const DESKTOP_CALLBACK_PATH: &str = "/trakt/callback";
/// Full desktop redirect URI (`http://127.0.0.1:43821/trakt/callback`).
pub const DESKTOP_REDIRECT_URI: &str = "http://127.0.0.1:43821/trakt/callback";
/// Custom URL scheme used for mobile PKCE sign-in.
pub const MOBILE_CALLBACK_SCHEME: &str = "phoenix";
/// Full mobile redirect URI (`phoenix://trakt/callback`).
pub const MOBILE_REDIRECT_URI: &str = "phoenix://trakt/callback";

/// Secret-store key of the saved session tokens.
pub const TOKENS_KEY: &str = "trakt.tokens";
/// Secret-store key of the cached account username.
pub const USERNAME_KEY: &str = "trakt.username";
/// Refresh the access token when it expires within this window.
const REFRESH_MARGIN_SECS: i64 = 24 * 3600;
/// Movies / shows per `POST /sync/*` request: a first sync can send hundreds,
/// and one huge request is slow and can hit the request timeout.
pub const TITLES_PER_POST: usize = 100;
/// Episodes per `POST /sync/history*` request.
pub const EPISODES_PER_POST: usize = 500;

/// Trakt takes one write (`POST`) per second and account, and refuses the
/// others with 429. A little more, as they don't all travel equally long.
pub const WRITE_GAP: Duration = Duration::from_millis(1100);
/// How often a write that Trakt refused with 429 is sent again.
const WRITE_RETRIES: u32 = 3;
/// A longer `Retry-After` is not waited for: the next sync sends it again.
const LONGEST_WAIT: Duration = Duration::from_secs(30);
/// How long nothing is sent at most, whatever `Retry-After` says.
const LONGEST_PAUSE: Duration = Duration::from_secs(3600);

/// Errors from Trakt calls.
#[derive(Debug, thiserror::Error)]
pub enum TraktError {
    /// No Trakt Client ID is configured.
    #[error("Trakt is not configured (missing Client ID)")]
    NotConfigured,
    /// No signed-in Trakt account.
    #[error("not connected to Trakt")]
    NotConnected,
    /// User denied authorization or Trakt returned an OAuth error.
    #[error("Trakt sign-in was denied: {0}")]
    AuthDenied(String),
    /// Callback `state` did not match the pending PKCE request.
    #[error("Trakt sign-in failed security check (state mismatch)")]
    AuthInvalidState,
    /// Pending sign-in was cancelled by the user.
    #[error("Trakt sign-in was cancelled")]
    AuthCancelled,
    /// Pending browser sign-in timed out before Trakt redirected back.
    #[error("Trakt sign-in timed out waiting for browser approval")]
    AuthTimedOut,
    /// Malformed or incomplete OAuth callback URL.
    #[error("invalid Trakt callback: {0}")]
    AuthCallback(String),
    /// Could not bind the local `127.0.0.1` callback listener.
    #[error("couldn't start local sign-in listener: {0}")]
    LoopbackBind(String),
    /// Transport error.
    #[error("Trakt network error: {0}")]
    Http(#[from] reqwest::Error),
    /// Non-success HTTP status.
    #[error("Trakt returned HTTP {status}: {body}")]
    Status {
        /// HTTP status code.
        status: u16,
        /// Response body (truncated).
        body: String,
    },
    /// A partial snapshot cannot safely identify deletions.
    #[error("Trakt returned an incomplete list")]
    IncompleteList,
    /// Unexpected response JSON.
    #[error("Trakt response parse error: {0}")]
    Parse(#[from] serde_json::Error),
    /// Keychain failure.
    #[error(transparent)]
    Secrets(#[from] SecretError),
    /// Trakt refused the saved session (refresh token revoked or expired); the
    /// session was forgotten and the user has to connect again.
    #[error("Trakt sign-in expired; connect to Trakt again")]
    SessionExpired,
}

impl TraktError {
    /// Whether asking again a little later can work: the connection failed, or
    /// Trakt's servers had a problem.
    fn is_temporary(&self) -> bool {
        match self {
            Self::Http(_) => true,
            Self::Status { status, .. } => matches!(status, 408 | 500..=599),
            _ => false,
        }
    }
}

/// Movie or show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TraktKind {
    /// Feature film.
    Movie,
    /// TV series.
    Show,
}

/// A title as exchanged with Trakt (identified by IMDb id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraktMedia {
    /// Movie or show.
    pub kind: TraktKind,
    /// IMDb id (`tt…`).
    pub imdb_id: String,
    /// Display title.
    pub title: String,
    /// Release year if known.
    pub year: Option<u16>,
    /// When Trakt last saw it watched (`last_watched_at`) or put it on the
    /// watchlist (`listed_at`), Unix seconds; `None` for titles from here.
    pub at: Option<i64>,
    /// Verified play count from `/sync/watched/movies`; `None` for watchlist
    /// entries, shows (where Trakt's show total sums episodes) or local items.
    pub plays: Option<u32>,
}

/// One watched episode of a TV series (identified by show IMDb id + S/E).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TraktEpisode {
    /// Show IMDb id (`tt…`).
    pub show_imdb_id: String,
    /// Season number.
    pub season: u32,
    /// Episode number.
    pub episode: u32,
}

/// What to scrobble: a movie, or one episode of a show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScrobbleTarget {
    /// A movie by IMDb id.
    Movie {
        /// IMDb id.
        imdb_id: String,
    },
    /// An episode of a show (show IMDb id + season/episode numbers).
    Episode {
        /// Show IMDb id.
        show_imdb_id: String,
        /// Season number.
        season: u32,
        /// Episode number.
        episode: u32,
    },
}

/// Scrobble action, mirroring player state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrobbleAction {
    /// Playback started or resumed.
    Start,
    /// Playback paused.
    Pause,
    /// Playback stopped/finished (Trakt marks watched at >= 80%).
    Stop,
}

impl ScrobbleAction {
    fn path(self) -> &'static str {
        match self {
            Self::Start => "/scrobble/start",
            Self::Pause => "/scrobble/pause",
            Self::Stop => "/scrobble/stop",
        }
    }
}

/// Pending OAuth 2.0 Authorization Code + PKCE (`S256`) sign-in request.
#[derive(Clone)]
pub struct PkceAuthRequest {
    /// Browser authorization URL (`https://auth.trakt.tv/oauth/authorize?...`).
    pub authorize_url: String,
    /// Redirect URI sent to `/oauth/authorize` and reused at `/oauth/token`.
    pub redirect_uri: String,
    /// Random CSRF state token echoed back in the callback query string.
    pub state: String,
    /// Secret PKCE verifier kept in memory until token exchange.
    pub code_verifier: String,
}

impl std::fmt::Debug for PkceAuthRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PkceAuthRequest")
            .field("redirect_uri", &self.redirect_uri)
            .field("state", &"[REDACTED]")
            .field("code_verifier", &"[REDACTED]")
            .finish()
    }
}

impl PkceAuthRequest {
    /// Generates fresh CSPRNG PKCE parameters and builds the Trakt authorize URL.
    pub fn new(auth_base: &str, client_id: &str, redirect_uri: &str) -> Result<Self, TraktError> {
        let code_verifier = random_urlsafe(48); // 64 base64url chars (RFC 7636: 43..=128)
        let state = random_urlsafe(24); // 192-bit CSRF token
        Self::with_params(auth_base, client_id, redirect_uri, code_verifier, state)
    }

    fn with_params(
        auth_base: &str,
        client_id: &str,
        redirect_uri: &str,
        code_verifier: String,
        state: String,
    ) -> Result<Self, TraktError> {
        let challenge = pkce_s256_challenge(&code_verifier);
        let base = format!("{}/oauth/authorize", auth_base.trim_end_matches('/'));
        let mut url = url::Url::parse(&base)
            .map_err(|e| TraktError::AuthCallback(format!("invalid auth base URL: {e}")))?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(Self {
            authorize_url: url.into(),
            redirect_uri: redirect_uri.to_owned(),
            state,
            code_verifier,
        })
    }
}

/// Computes `BASE64URL-ENCODE(SHA256(ASCII(code_verifier)))` without padding (RFC 7636).
pub fn pkce_s256_challenge(code_verifier: &str) -> String {
    let digest = Sha256::digest(code_verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

fn random_urlsafe(num_bytes: usize) -> String {
    let mut buf = vec![0u8; num_bytes];
    rand::rng().fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

/// Constant-time equality for short opaque tokens (CSRF `state`).
fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Extracts and validates the authorization `code` from a Trakt OAuth callback URL.
pub fn parse_callback_url(callback_url: &str, expected_state: &str) -> Result<String, TraktError> {
    let parsed = url::Url::parse(callback_url.trim())
        .map_err(|e| TraktError::AuthCallback(format!("malformed URL: {e}")))?;
    parse_callback_query(parsed.query().unwrap_or_default(), expected_state)
}

fn parse_callback_query(query: &str, expected_state: &str) -> Result<String, TraktError> {
    let mut code: Option<String> = None;
    let mut state: Option<String> = None;
    let mut error: Option<String> = None;
    let mut error_description: Option<String> = None;

    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        match k.as_ref() {
            "code" if !v.is_empty() => code = Some(v.into_owned()),
            "state" if !v.is_empty() => state = Some(v.into_owned()),
            "error" if !v.is_empty() => error = Some(v.into_owned()),
            "error_description" if !v.is_empty() => error_description = Some(v.into_owned()),
            _ => {}
        }
    }

    if let Some(err) = error {
        let detail = error_description
            .filter(|d| !d.trim().is_empty())
            .unwrap_or(err);
        return Err(TraktError::AuthDenied(detail));
    }
    match state.as_deref() {
        Some(actual) if ct_eq(actual, expected_state) => {}
        _ => return Err(TraktError::AuthInvalidState),
    }
    code.ok_or_else(|| TraktError::AuthCallback("missing authorization code".into()))
}

/// Cancellation handle for an active [`LoopbackAuthServer`].
#[derive(Clone, Default)]
pub struct LoopbackCancel {
    cancelled: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl std::fmt::Debug for LoopbackCancel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoopbackCancel")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

impl LoopbackCancel {
    /// Signals cancellation, stopping the listener and waking [`LoopbackAuthServer::wait`].
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    /// Whether [`Self::cancel`] has been called.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    async fn wait_cancelled(&self) {
        let notified = self.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if self.is_cancelled() {
            return;
        }
        notified.await;
    }
}

type CallbackResultTx = Arc<StdMutex<Option<oneshot::Sender<Result<String, TraktError>>>>>;

#[derive(Clone)]
struct CallbackState {
    expected_state: String,
    result_tx: CallbackResultTx,
    shutdown: Arc<Notify>,
}

const CALLBACK_SUCCESS_HTML: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Phoenix Player — Trakt Connected</title>
<style>
  body{margin:0;min-height:100vh;display:grid;place-items:center;background:#0b0c10;color:#f3f4f6;font-family:system-ui,-apple-system,Segoe UI,Roboto,sans-serif}
  .card{max-width:420px;padding:28px 32px;border-radius:14px;background:#14161d;border:1px solid rgba(255,255,255,.1);text-align:center}
  .dot{width:12px;height:12px;border-radius:999px;background:#22c55e;display:inline-block;margin-bottom:14px;box-shadow:0 0 18px rgba(34,197,94,.55)}
  h1{margin:0 0 8px;font-size:20px;font-weight:650}
  p{margin:0;color:#9ca3af;font-size:14px;line-height:1.5}
</style></head>
<body><div class="card"><span class="dot"></span><h1>Connected to Trakt</h1>
<p>You can close this tab and return to Phoenix Player.</p></div></body></html>"#;

const CALLBACK_ERROR_HTML: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Phoenix Player — Trakt Sign-In Failed</title>
<style>
  body{margin:0;min-height:100vh;display:grid;place-items:center;background:#0b0c10;color:#f3f4f6;font-family:system-ui,-apple-system,Segoe UI,Roboto,sans-serif}
  .card{max-width:420px;padding:28px 32px;border-radius:14px;background:#14161d;border:1px solid rgba(255,255,255,.1);text-align:center}
  .dot{width:12px;height:12px;border-radius:999px;background:#ef4a3c;display:inline-block;margin-bottom:14px;box-shadow:0 0 18px rgba(239,74,60,.55)}
  h1{margin:0 0 8px;font-size:20px;font-weight:650}
  p{margin:0;color:#9ca3af;font-size:14px;line-height:1.5}
</style></head>
<body><div class="card"><span class="dot"></span><h1>Trakt sign-in did not complete</h1>
<p>Return to Phoenix Player to try again.</p></div></body></html>"#;

fn html_response(status: StatusCode, body: &'static str) -> Response {
    let mut resp = (status, body).into_response();
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    resp
}

async fn handle_loopback_callback(State(st): State<CallbackState>, uri: Uri) -> Response {
    let parsed = parse_callback_query(uri.query().unwrap_or_default(), &st.expected_state);
    let ok = parsed.is_ok();
    if let Ok(mut guard) = st.result_tx.lock()
        && let Some(tx) = guard.take()
    {
        let _ = tx.send(parsed);
    }
    st.shutdown.notify_waiters();
    if ok {
        html_response(StatusCode::OK, CALLBACK_SUCCESS_HTML)
    } else {
        html_response(StatusCode::BAD_REQUEST, CALLBACK_ERROR_HTML)
    }
}

/// One-shot `127.0.0.1` HTTP server waiting for Trakt's browser PKCE redirect.
pub struct LoopbackAuthServer {
    redirect_uri: String,
    rx: oneshot::Receiver<Result<String, TraktError>>,
    cancel: LoopbackCancel,
    server_task: tokio::task::JoinHandle<()>,
}

impl std::fmt::Debug for LoopbackAuthServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoopbackAuthServer")
            .field("redirect_uri", &self.redirect_uri)
            .finish()
    }
}

impl LoopbackAuthServer {
    /// Binds `127.0.0.1:{port}` and starts listening on [`DESKTOP_CALLBACK_PATH`].
    ///
    /// Pass `port = 0` in tests for an OS-assigned ephemeral port.
    pub async fn bind(port: u16, expected_state: String) -> Result<Self, TraktError> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .map_err(|e| {
                TraktError::LoopbackBind(format!(
                    "port {port} on 127.0.0.1 is unavailable ({e}); close any app using it and try again"
                ))
            })?;
        let bound_port = listener
            .local_addr()
            .map_err(|e| TraktError::LoopbackBind(e.to_string()))?
            .port();
        let redirect_uri = format!("http://127.0.0.1:{bound_port}{DESKTOP_CALLBACK_PATH}");

        let (tx, rx) = oneshot::channel();
        let cancel = LoopbackCancel::default();
        let done_shutdown = Arc::new(Notify::new());

        let st = CallbackState {
            expected_state,
            result_tx: Arc::new(StdMutex::new(Some(tx))),
            shutdown: done_shutdown.clone(),
        };
        let app = Router::new()
            .route(DESKTOP_CALLBACK_PATH, get(handle_loopback_callback))
            .route("/favicon.ico", get(|| async { StatusCode::NO_CONTENT }))
            .with_state(st);

        let shutdown_cancel = cancel.clone();
        let server_task = tokio::spawn(async move {
            let shutdown = async move {
                tokio::select! {
                    () = done_shutdown.notified() => {}
                    () = shutdown_cancel.wait_cancelled() => {}
                }
            };
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(shutdown)
                .await;
        });

        Ok(Self {
            redirect_uri,
            rx,
            cancel,
            server_task,
        })
    }

    /// The exact loopback redirect URI this listener is serving.
    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    /// Cloneable handle to cancel this listener from another task.
    pub fn cancel_handle(&self) -> LoopbackCancel {
        self.cancel.clone()
    }

    /// Cancels and closes the listener immediately so the port is released.
    pub async fn stop(self) {
        self.cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(2), self.server_task).await;
    }

    /// Waits for the browser callback, cancellation, or `timeout`, then closes
    /// the listener cleanly so the port is immediately released.
    pub async fn wait(self, timeout: Duration) -> Result<String, TraktError> {
        let Self {
            rx,
            cancel,
            server_task,
            ..
        } = self;

        let outcome = tokio::select! {
            () = cancel.wait_cancelled() => Err(TraktError::AuthCancelled),
            res = tokio::time::timeout(timeout, rx) => match res {
                Ok(Ok(code_res)) => code_res,
                Ok(Err(_)) => Err(TraktError::AuthCancelled),
                Err(_) => Err(TraktError::AuthTimedOut),
            }
        };

        cancel.cancel();
        // Wait briefly for the listener socket to close cleanly so immediate retries succeed.
        let _ = tokio::time::timeout(Duration::from_secs(2), server_task).await;
        outcome
    }
}

/// OAuth tokens (persisted as JSON in the secret store).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraktTokens {
    /// Bearer token.
    pub access_token: String,
    /// Single-use refresh token used to obtain a new access token.
    pub refresh_token: String,
    /// Unix seconds when [`Self::access_token`] expires.
    pub expires_at: i64,
    /// Redirect URI used when these tokens were issued (reused on refresh).
    #[serde(default)]
    pub redirect_uri: Option<String>,
}

impl std::fmt::Debug for TraktTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TraktTokens")
            .field("access_token", &"[REDACTED]")
            .field("refresh_token", &"[REDACTED]")
            .field("expires_at", &self.expires_at)
            .field("redirect_uri", &self.redirect_uri)
            .finish()
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: String,
    expires_in: i64,
    #[serde(default)]
    created_at: Option<i64>,
}

/// A pending device sign-in ([`TraktAccount::begin_device_auth`]): show
/// [`Self::user_code`] and [`Self::verification_url`]; the user enters the code
/// there on any phone or computer, while the device waits with
/// [`TraktAccount::wait_device_auth`]. Needs only the Client ID.
#[derive(Clone)]
pub struct DeviceAuth {
    /// The short code the user types on Trakt's page.
    pub user_code: String,
    /// Trakt's page for the code (`https://trakt.tv/activate`).
    pub verification_url: String,
    /// When the code stops working.
    pub expires_at: std::time::Instant,
    /// How long to wait between checks.
    pub interval: Duration,
    device_code: String,
}

impl std::fmt::Debug for DeviceAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceAuth")
            .field("user_code", &self.user_code)
            .field("verification_url", &self.verification_url)
            .field("device_code", &"[REDACTED]")
            .finish_non_exhaustive()
    }
}

impl DeviceAuth {
    /// Whether the code still works.
    pub fn is_live(&self) -> bool {
        std::time::Instant::now() < self.expires_at
    }
}

#[derive(Deserialize)]
struct DeviceCodeResponse {
    device_code: String,
    user_code: String,
    verification_url: String,
    expires_in: u64,
    interval: u64,
}

/// One check of a device sign-in.
enum DevicePoll {
    /// Approved: the account's tokens.
    Approved(TraktTokens),
    /// Not approved yet.
    Pending,
    /// Checking too often: wait longer.
    SlowDown,
}

impl TokenResponse {
    fn into_tokens(self, redirect_uri: Option<String>) -> TraktTokens {
        let created = self.created_at.unwrap_or_else(now_unix);
        TraktTokens {
            access_token: self.access_token,
            refresh_token: self.refresh_token,
            expires_at: created + self.expires_in,
            redirect_uri,
        }
    }
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// App credentials for the Trakt API (public OAuth PKCE client — Client ID only).
#[derive(Debug, Clone)]
pub struct TraktConfig {
    /// OAuth client id (also the `trakt-api-key` header).
    pub client_id: String,
    /// API base URL (override for tests).
    pub api_base: String,
    /// OAuth authorize base URL (`https://auth.trakt.tv`; override for tests).
    pub auth_base: String,
    /// The least time between the starts of two writes ([`WRITE_GAP`]; none in
    /// tests).
    pub write_gap: Duration,
}

impl TraktConfig {
    /// Builds a config for the public Trakt API; `None` if `client_id` is empty.
    pub fn from_client_id(client_id: &str) -> Option<Self> {
        let id = client_id.trim();
        (!id.is_empty()).then(|| Self {
            client_id: id.to_owned(),
            api_base: DEFAULT_API_BASE.to_owned(),
            auth_base: DEFAULT_AUTH_BASE.to_owned(),
            write_gap: WRITE_GAP,
        })
    }
}

/// Typed HTTP client for the Trakt v2 API.
#[derive(Debug, Clone)]
pub struct TraktClient {
    http: reqwest::Client,
    cfg: TraktConfig,
    /// When the next write may start, shared by all copies of the client. Held
    /// by the write that is on its way, until Trakt's last word on it.
    writes: Arc<tokio::sync::Mutex<Instant>>,
}

impl TraktClient {
    /// Creates a client for `cfg`.
    pub fn new(cfg: TraktConfig) -> Result<Self, TraktError> {
        let http = reqwest::Client::builder()
            .user_agent("PhoenixPlayer/0.1")
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            .pool_idle_timeout(Duration::from_secs(60))
            // Notices a connection that died while the device slept.
            .http2_keep_alive_interval(Duration::from_secs(5))
            .http2_keep_alive_timeout(Duration::from_secs(5))
            .http2_keep_alive_while_idle(true)
            .tcp_nodelay(true)
            .gzip(true)
            .build()?;
        Ok(Self {
            http,
            cfg,
            writes: Arc::new(tokio::sync::Mutex::new(Instant::now())),
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.cfg.api_base.trim_end_matches('/'))
    }

    fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        token: Option<&str>,
    ) -> reqwest::RequestBuilder {
        let mut rb = self
            .http
            .request(method, self.url(path))
            .header("Content-Type", "application/json")
            .header("trakt-api-version", "2")
            .header("trakt-api-key", &self.cfg.client_id);
        if let Some(t) = token {
            rb = rb.bearer_auth(t);
        }
        rb
    }

    async fn read_bounded(mut resp: reqwest::Response) -> Result<Vec<u8>, TraktError> {
        const MAX_TRAKT_JSON_BYTES: usize = 8 * 1024 * 1024;
        if resp
            .content_length()
            .is_some_and(|len| len > MAX_TRAKT_JSON_BYTES as u64)
        {
            return Err(TraktError::Status {
                status: resp.status().as_u16(),
                body: "response exceeded size limit".into(),
            });
        }
        let mut buf = Vec::new();
        while let Some(chunk) = resp.chunk().await? {
            if buf.len().saturating_add(chunk.len()) > MAX_TRAKT_JSON_BYTES {
                return Err(TraktError::Status {
                    status: resp.status().as_u16(),
                    body: "response exceeded size limit".into(),
                });
            }
            buf.extend_from_slice(&chunk);
        }
        Ok(buf)
    }

    async fn send_json(&self, rb: reqwest::RequestBuilder) -> Result<Value, TraktError> {
        Self::read_json(rb.send().await?).await
    }

    /// Sends a write when it is its turn, and again when Trakt says that it
    /// came too early. Nothing else is sent twice: it may have arrived, and one
    /// more add to the history is one more play.
    ///
    /// Writes go out one by one in the order they were asked for. One that is
    /// refused for now keeps its place: the write behind it may take it back,
    /// and Trakt would refuse that one as well.
    async fn send_write(&self, token: &str, path: &str, body: &Value) -> Result<Value, TraktError> {
        let mut next = self.writes.lock().await;
        let mut retries = 0;
        loop {
            if next.saturating_duration_since(Instant::now()) > LONGEST_WAIT {
                return Err(TraktError::Status {
                    status: reqwest::StatusCode::TOO_MANY_REQUESTS.as_u16(),
                    body: "not sent: Trakt wants no writes for now".into(),
                });
            }
            tokio::time::sleep_until((*next).into()).await;
            *next = Instant::now() + self.cfg.write_gap;
            let request = self.request(reqwest::Method::POST, path, Some(token));
            let resp = request.json(body).send().await?;
            if resp.status() != reqwest::StatusCode::TOO_MANY_REQUESTS {
                return Self::read_json(resp).await;
            }
            let wait = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok()?.trim().parse().ok())
                .map_or(self.cfg.write_gap, Duration::from_secs);
            *next = (*next).max(Instant::now() + wait.min(LONGEST_PAUSE));
            if retries == WRITE_RETRIES || wait > LONGEST_WAIT {
                return Self::read_json(resp).await;
            }
            retries += 1;
        }
    }

    /// Every item of a paginated GET list, page after page. Trakt returns only a
    /// first page (e.g. 100 items) when no page is asked for, so lists longer than
    /// that were cut short. Endpoints that don't paginate send no page count and
    /// are read once.
    async fn get_all_pages(
        &self,
        token: &str,
        path: &str,
        extra: &[(&str, &str)],
    ) -> Result<Value, TraktError> {
        /// Items asked for per page; Trakt clamps this to its own maximum.
        const PAGE_LIMIT: u32 = 1000;
        /// Hard stop against a misbehaving server.
        const MAX_PAGES: u32 = 200;
        let mut all = Vec::new();
        let mut page = 1;
        let mut totals = None;
        loop {
            let rb = self
                .request(reqwest::Method::GET, path, Some(token))
                .query(&[("page", page), ("limit", PAGE_LIMIT)])
                .query(extra);
            let resp = rb.send().await?;
            let headers = resp.headers().clone();
            let v = Self::read_json(resp).await?;
            let number = |key: &str| -> Result<Option<u32>, TraktError> {
                headers
                    .get(key)
                    .map(|h| {
                        h.to_str()
                            .ok()
                            .and_then(|s| s.trim().parse().ok())
                            .ok_or(TraktError::IncompleteList)
                    })
                    .transpose()
            };
            let page_count = number("x-pagination-page-count")?;
            let pages = page_count.unwrap_or(1).max(1);
            let count = number("x-pagination-item-count")?;
            if pages > MAX_PAGES
                || number("x-pagination-page")?.is_some_and(|p| p != page)
                || totals.is_some_and(|first| first != (pages, count))
            {
                return Err(TraktError::IncompleteList);
            }
            totals = Some((pages, count));
            let Value::Array(items) = v else {
                return Err(TraktError::IncompleteList);
            };
            if (items.is_empty() && pages > 1)
                || (!items.is_empty() && page_count == Some(0))
                || items.iter().any(|item| !valid_sync_item(path, item))
            {
                return Err(TraktError::IncompleteList);
            }
            all.extend(items);
            if page == pages {
                if count.is_some_and(|n| n as usize != all.len()) {
                    return Err(TraktError::IncompleteList);
                }
                break;
            }
            page += 1;
        }
        Ok(Value::Array(all))
    }

    async fn read_json(resp: reqwest::Response) -> Result<Value, TraktError> {
        let status = resp.status();
        let bytes = Self::read_bounded(resp).await?;
        if !status.is_success() {
            let body = String::from_utf8_lossy(&bytes);
            return Err(TraktError::Status {
                status: status.as_u16(),
                body: body.chars().take(300).collect(),
            });
        }
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Null);
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    /// Exchanges a PKCE authorization `code` + `code_verifier` for OAuth tokens (no client secret).
    pub async fn exchange_code(
        &self,
        code: &str,
        redirect_uri: &str,
        code_verifier: &str,
    ) -> Result<TraktTokens, TraktError> {
        let rb = self
            .request(reqwest::Method::POST, "/oauth/token", None)
            .json(&json!({
                "code": code,
                "client_id": self.cfg.client_id,
                "redirect_uri": redirect_uri,
                "grant_type": "authorization_code",
                "code_verifier": code_verifier,
            }));
        let t: TokenResponse = serde_json::from_value(self.send_json(rb).await?)?;
        Ok(t.into_tokens(Some(redirect_uri.to_owned())))
    }

    /// Exchanges a single-use refresh token for new tokens (PKCE public client, no secret).
    pub async fn refresh(
        &self,
        refresh_token: &str,
        redirect_uri: Option<&str>,
    ) -> Result<TraktTokens, TraktError> {
        let mut body = json!({
            "refresh_token": refresh_token,
            "client_id": self.cfg.client_id,
            "grant_type": "refresh_token",
        });
        if let Some(uri) = redirect_uri.filter(|u| !u.trim().is_empty()) {
            body["redirect_uri"] = Value::String(uri.to_owned());
        }
        let rb = self
            .request(reqwest::Method::POST, "/oauth/token", None)
            .json(&body);
        let t: TokenResponse = serde_json::from_value(self.send_json(rb).await?)?;
        Ok(t.into_tokens(redirect_uri.map(str::to_owned)))
    }

    /// Starts a device sign-in (Client ID only).
    async fn device_code(&self) -> Result<DeviceAuth, TraktError> {
        let rb = self
            .request(reqwest::Method::POST, "/oauth/device/code", None)
            .json(&json!({ "client_id": self.cfg.client_id }));
        let r: DeviceCodeResponse = serde_json::from_value(self.send_json(rb).await?)?;
        Ok(DeviceAuth {
            user_code: r.user_code,
            verification_url: r.verification_url,
            expires_at: std::time::Instant::now() + Duration::from_secs(r.expires_in),
            interval: Duration::from_secs(r.interval.clamp(1, 60)),
            device_code: r.device_code,
        })
    }

    /// Checks once whether the user approved the device code. Trakt answers
    /// 400 while waiting, 429 when asked too often, and 404 / 409 / 410 / 418
    /// for an unknown, used, expired or denied code.
    async fn device_token(&self, auth: &DeviceAuth) -> Result<DevicePoll, TraktError> {
        let resp = self
            .request(reqwest::Method::POST, "/oauth/device/token", None)
            .json(&json!({ "code": auth.device_code, "client_id": self.cfg.client_id }))
            .send()
            .await?;
        match resp.status().as_u16() {
            200 => {
                let t: TokenResponse = serde_json::from_slice(&Self::read_bounded(resp).await?)?;
                Ok(DevicePoll::Approved(t.into_tokens(None)))
            }
            400 => Ok(DevicePoll::Pending),
            429 => Ok(DevicePoll::SlowDown),
            410 => Err(TraktError::AuthTimedOut),
            418 => Err(TraktError::AuthDenied("the code was denied".into())),
            409 => Err(TraktError::AuthDenied("the code was already used".into())),
            status => Err(TraktError::Status {
                status,
                body: String::from_utf8_lossy(&Self::read_bounded(resp).await?)
                    .chars()
                    .take(300)
                    .collect(),
            }),
        }
    }

    /// Revokes an access token (best effort on sign-out, no client secret).
    pub async fn revoke(&self, access_token: &str) -> Result<(), TraktError> {
        let rb = self
            .request(reqwest::Method::POST, "/oauth/revoke", None)
            .json(&json!({
                "token": access_token,
                "client_id": self.cfg.client_id,
            }));
        self.send_json(rb).await.map(|_| ())
    }

    /// Username of the signed-in user.
    pub async fn username(&self, token: &str) -> Result<String, TraktError> {
        let v = self
            .send_json(self.request(reqwest::Method::GET, "/users/settings", Some(token)))
            .await?;
        Ok(v["user"]["username"]
            .as_str()
            .unwrap_or_default()
            .to_owned())
    }

    /// Sends a scrobble (`progress` in percent, 0–100).
    pub async fn scrobble(
        &self,
        token: &str,
        action: ScrobbleAction,
        target: &ScrobbleTarget,
        progress: f64,
    ) -> Result<(), TraktError> {
        let body = scrobble_body(target, progress);
        match self.send_write(token, action.path(), &body).await {
            // 409: Trakt already recorded this scrobble moments ago; not an error.
            Err(TraktError::Status { status: 409, .. }) => Ok(()),
            other => other.map(|_| ()),
        }
    }

    async fn list(
        &self,
        token: &str,
        path: &str,
        kind: TraktKind,
    ) -> Result<Vec<TraktMedia>, TraktError> {
        let v = self.get_all_pages(token, path, &[]).await?;
        Ok(parse_media_list(&v, kind))
    }

    /// Movies with at least one play in the user's history.
    pub async fn watched_movies(&self, token: &str) -> Result<Vec<TraktMedia>, TraktError> {
        self.list(token, "/sync/watched/movies", TraktKind::Movie)
            .await
    }

    /// Every watched episode across the user's TV history.
    pub async fn watched_episodes(&self, token: &str) -> Result<Vec<TraktEpisode>, TraktError> {
        self.watched_episodes_for(token, &[]).await
    }

    /// Like [`Self::watched_episodes`], but makes sure the shows in `local_show_ids`
    /// are recognised (see [`Self::watched_shows_for`]).
    pub async fn watched_episodes_for(
        &self,
        token: &str,
        local_show_ids: &[String],
    ) -> Result<Vec<TraktEpisode>, TraktError> {
        Ok(self
            .watched_shows_for(token, local_show_ids)
            .await?
            .episodes)
    }

    /// The user's watched shows: every watched episode, plus which shows are
    /// watched to the end.
    ///
    /// Since July 2026 Trakt's `/sync/watched/shows` leaves the seasons out
    /// unless `extended=progress` is asked for; without them every show looked
    /// unwatched and no episode was ever imported.
    ///
    /// The show object inside Trakt's watched list is a cached snapshot whose
    /// IMDb id can be missing or differ from the one Trakt resolves on add; such
    /// a show's episodes would look unwatched and be added again on every sync.
    /// So each show in `local_show_ids` (IMDb ids) not found by IMDb id is looked
    /// up once (`/search/imdb`) and matched by its Trakt id instead.
    pub async fn watched_shows_for(
        &self,
        token: &str,
        local_show_ids: &[String],
    ) -> Result<TraktWatchedShows, TraktError> {
        /// Lookups per sync at most (each is one request).
        const MAX_LOOKUPS: usize = 50;
        let v = self
            .get_all_pages(token, "/sync/watched/shows", &[("extended", "progress")])
            .await?;
        let listed: HashSet<&str> = v
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e["show"]["ids"]["imdb"].as_str().map(str::trim))
            .collect();
        let mut wanted: Vec<&str> = local_show_ids
            .iter()
            .map(|s| s.trim())
            .filter(|s| s.starts_with("tt") && !listed.contains(s))
            .collect();
        wanted.sort_unstable();
        wanted.dedup();
        let mut by_trakt_id = HashMap::new();
        let mut unresolved = HashSet::new();
        for (i, imdb) in wanted.into_iter().enumerate() {
            if i >= MAX_LOOKUPS {
                unresolved.insert(imdb.to_owned());
                continue;
            }
            match self.show_trakt_id(token, imdb).await {
                Ok(Some(id)) => {
                    by_trakt_id.insert(id, imdb.to_owned());
                }
                Ok(None) => {}
                // Defer this show in both directions until its membership is known.
                Err(e) => {
                    tracing::warn!(error = %e, imdb, "trakt show lookup failed");
                    unresolved.insert(imdb.to_owned());
                }
            }
        }
        let mut out = parse_watched_shows_full(&v, &by_trakt_id);
        out.unresolved = unresolved;
        Ok(out)
    }

    /// Trakt id of the show with this IMDb id, if Trakt knows it.
    async fn show_trakt_id(&self, token: &str, imdb: &str) -> Result<Option<u64>, TraktError> {
        let rb = self
            .request(
                reqwest::Method::GET,
                &format!("/search/imdb/{imdb}"),
                Some(token),
            )
            .query(&[("type", "show")]);
        let v = self.send_json(rb).await?;
        let hits = v.as_array().ok_or(TraktError::IncompleteList)?;
        if hits.is_empty() {
            return Ok(None);
        }
        hits.iter()
            .find_map(|r| r["show"]["ids"]["trakt"].as_u64())
            .map(Some)
            .ok_or(TraktError::IncompleteList)
    }

    /// Adds individual episodes to watch history; returns what Trakt reports it added.
    pub async fn add_episodes_to_history(
        &self,
        token: &str,
        items: &[TraktEpisode],
    ) -> Result<TraktAdded, TraktError> {
        let mut total = TraktAdded::default();
        for chunk in items.chunks(EPISODES_PER_POST) {
            let answer = self
                .send_write(token, "/sync/history", &episodes_body(chunk))
                .await?;
            total = total.plus(parse_added(&answer));
        }
        Ok(total)
    }

    /// Aired episodes of a show (IMDb id) the user has not watched yet, specials
    /// aside (`/shows/{id}/progress/watched`); `None` when Trakt doesn't know the show.
    pub async fn unwatched_aired_episodes(
        &self,
        token: &str,
        show_imdb_id: &str,
    ) -> Result<Option<Vec<TraktEpisode>>, TraktError> {
        let path = format!("/shows/{}/progress/watched", show_imdb_id.trim());
        let rb = self
            .request(reqwest::Method::GET, &path, Some(token))
            .query(&[("hidden", "false"), ("specials", "false")]);
        match self.send_json(rb).await {
            Ok(v) => Ok(Some(parse_unwatched_progress(&v, show_imdb_id.trim()))),
            Err(TraktError::Status { status: 404, .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Marks a whole show watched: adds only its aired episodes that are not
    /// watched yet. Adding the show itself would add another play to every
    /// episode already watched. An answer that [`TraktAdded::is_nothing`] may
    /// also mean that Trakt's lists don't show yet that they were removed.
    pub async fn add_show_to_history(
        &self,
        token: &str,
        show: &TraktMedia,
    ) -> Result<TraktAdded, TraktError> {
        match self.unwatched_aired_episodes(token, &show.imdb_id).await? {
            Some(eps) => self.add_episodes_to_history(token, &eps).await,
            // Unknown to Trakt by IMDb id: send it as is, Trakt reports it not found.
            None => self.add_to_history(token, std::slice::from_ref(show)).await,
        }
    }

    /// Removes individual episodes from watch history.
    pub async fn remove_episodes_from_history(
        &self,
        token: &str,
        items: &[TraktEpisode],
    ) -> Result<(), TraktError> {
        for chunk in items.chunks(EPISODES_PER_POST) {
            self.send_write(token, "/sync/history/remove", &episodes_body(chunk))
                .await?;
        }
        Ok(())
    }

    /// Movies + shows on the user's watchlist (fetched concurrently).
    pub async fn watchlist(&self, token: &str) -> Result<Vec<TraktMedia>, TraktError> {
        let (mut movies, shows) = tokio::try_join!(
            self.list(token, "/sync/watchlist/movies", TraktKind::Movie),
            self.list(token, "/sync/watchlist/shows", TraktKind::Show),
        )?;
        movies.extend(shows);
        Ok(movies)
    }

    async fn post_items(
        &self,
        token: &str,
        path: &str,
        items: &[TraktMedia],
    ) -> Result<TraktAdded, TraktError> {
        let mut total = TraktAdded::default();
        for chunk in items.chunks(TITLES_PER_POST) {
            let answer = self.send_write(token, path, &items_body(chunk)).await?;
            total = total.plus(parse_added(&answer));
        }
        Ok(total)
    }

    /// Adds titles to the watchlist; returns what Trakt reports it added.
    pub async fn add_to_watchlist(
        &self,
        token: &str,
        items: &[TraktMedia],
    ) -> Result<TraktAdded, TraktError> {
        self.post_items(token, "/sync/watchlist", items).await
    }

    /// Removes titles from the watchlist.
    pub async fn remove_from_watchlist(
        &self,
        token: &str,
        items: &[TraktMedia],
    ) -> Result<(), TraktError> {
        self.post_items(token, "/sync/watchlist/remove", items)
            .await
            .map(|_| ())
    }

    /// Adds titles to watch history (a show = all its episodes); returns what
    /// Trakt reports it added.
    pub async fn add_to_history(
        &self,
        token: &str,
        items: &[TraktMedia],
    ) -> Result<TraktAdded, TraktError> {
        self.post_items(token, "/sync/history", items).await
    }

    /// Removes titles from watch history.
    pub async fn remove_from_history(
        &self,
        token: &str,
        items: &[TraktMedia],
    ) -> Result<(), TraktError> {
        self.post_items(token, "/sync/history/remove", items)
            .await
            .map(|_| ())
    }
}

/// What Trakt says an add to the watchlist or history did (its `added` and
/// `not_found` response fields).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TraktAdded {
    /// Movies Trakt added.
    pub movies: u32,
    /// Shows Trakt added (watchlist only; history counts their episodes).
    pub shows: u32,
    /// Episodes Trakt added.
    pub episodes: u32,
    /// What Trakt could not match, across all kinds.
    pub missing: Vec<TraktMissing>,
}

/// Something sent to Trakt that it doesn't have.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TraktMissing {
    /// IMDb id of the movie or show, as it was sent.
    pub imdb_id: String,
    /// The season Trakt doesn't have; `None` for the whole title.
    pub season: Option<u32>,
    /// The episode Trakt doesn't have; `None` for the whole season or title.
    pub episode: Option<u32>,
}

impl TraktAdded {
    /// Whether Trakt neither added nor refused anything.
    pub fn is_nothing(&self) -> bool {
        self.movies == 0 && self.shows == 0 && self.episodes == 0 && self.missing.is_empty()
    }

    /// Both counts added together (results of several requests).
    #[must_use]
    pub fn plus(mut self, other: Self) -> Self {
        self.missing.extend(other.missing);
        Self {
            movies: self.movies.saturating_add(other.movies),
            shows: self.shows.saturating_add(other.shows),
            episodes: self.episodes.saturating_add(other.episodes),
            missing: self.missing,
        }
    }
}

/// Parses the response of `POST /sync/watchlist` or `POST /sync/history`.
/// Missing fields count as zero.
pub fn parse_added(v: &Value) -> TraktAdded {
    let n = |k: &str| {
        v["added"][k]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0)
    };
    TraktAdded {
        movies: n("movies"),
        shows: n("shows"),
        episodes: n("episodes"),
        missing: parse_missing(&v["not_found"]),
    }
}

/// Parses `not_found`. A season or episode missing under a show comes back as
/// that show once per miss, holding only that season or episode.
fn parse_missing(not_found: &Value) -> Vec<TraktMissing> {
    let number = |v: &Value| v["number"].as_u64().and_then(|n| u32::try_from(n).ok());
    let filled = |v: &Value| v.as_array().filter(|a| !a.is_empty()).cloned();
    let mut out = Vec::new();
    for (list, entries) in not_found.as_object().into_iter().flatten() {
        for entry in entries.as_array().into_iter().flatten() {
            let Some(imdb_id) = entry["ids"]["imdb"].as_str() else {
                continue;
            };
            let mut miss = |season, episode| {
                out.push(TraktMissing {
                    imdb_id: imdb_id.to_owned(),
                    season,
                    episode,
                });
            };
            let Some(seasons) = filled(&entry["seasons"]) else {
                if matches!(list.as_str(), "movies" | "shows") {
                    miss(None, None);
                }
                continue;
            };
            for s in &seasons {
                let Some(season) = number(s) else { continue };
                match filled(&s["episodes"]) {
                    Some(eps) => eps
                        .iter()
                        .filter_map(number)
                        .for_each(|e| miss(Some(season), Some(e))),
                    None => miss(Some(season), None),
                }
            }
        }
    }
    out
}

fn scrobble_body(target: &ScrobbleTarget, progress: f64) -> Value {
    let progress = (progress.clamp(0.0, 100.0) * 100.0).round() / 100.0;
    match target {
        ScrobbleTarget::Movie { imdb_id } => json!({
            "movie": { "ids": { "imdb": imdb_id } },
            "progress": progress,
        }),
        ScrobbleTarget::Episode {
            show_imdb_id,
            season,
            episode,
        } => json!({
            "show": { "ids": { "imdb": show_imdb_id } },
            "episode": { "season": season, "number": episode },
            "progress": progress,
        }),
    }
}

fn items_body(items: &[TraktMedia]) -> Value {
    let ids = |k: TraktKind| -> Vec<Value> {
        items
            .iter()
            .filter(|m| m.kind == k)
            .map(|m| json!({ "ids": { "imdb": m.imdb_id } }))
            .collect()
    };
    json!({ "movies": ids(TraktKind::Movie), "shows": ids(TraktKind::Show) })
}

fn episodes_body(items: &[TraktEpisode]) -> Value {
    let mut grouped: BTreeMap<&str, BTreeMap<u32, Vec<u32>>> = BTreeMap::new();
    for item in items {
        grouped
            .entry(item.show_imdb_id.as_str())
            .or_default()
            .entry(item.season)
            .or_default()
            .push(item.episode);
    }
    let shows: Vec<Value> = grouped
        .into_iter()
        .map(|(imdb, seasons)| {
            let seasons_json: Vec<Value> = seasons
                .into_iter()
                .map(|(s, mut eps)| {
                    eps.sort_unstable();
                    eps.dedup();
                    let eps_json: Vec<Value> =
                        eps.into_iter().map(|n| json!({ "number": n })).collect();
                    json!({ "number": s, "episodes": eps_json })
                })
                .collect();
            json!({ "ids": { "imdb": imdb }, "seasons": seasons_json })
        })
        .collect();
    json!({ "shows": shows })
}

/// A show in the user's Trakt watched list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraktWatchedShow {
    /// The show (kind [`TraktKind::Show`]).
    pub media: TraktMedia,
    /// Every aired episode (specials aside) is watched.
    pub fully_watched: bool,
    /// When an episode of it was last watched (Unix seconds), if Trakt says.
    pub last_watched_at: Option<i64>,
}

// Missing progress is different from an intentionally empty history.
fn valid_sync_item(path: &str, item: &Value) -> bool {
    let field = if path.ends_with("/movies") {
        "movie"
    } else {
        "show"
    };
    let ids = &item[field]["ids"];
    if !(ids["imdb"].as_str().is_some_and(|id| id.starts_with("tt")) || ids["trakt"].is_u64()) {
        return false;
    }
    path != "/sync/watched/shows"
        || item["seasons"].as_array().is_some_and(|seasons| {
            seasons.iter().all(|s| {
                let valid_number = |v: &Value| v.as_u64().is_some_and(|n| u32::try_from(n).is_ok());
                valid_number(&s["number"])
                    && s["episodes"]
                        .as_array()
                        .is_some_and(|eps| eps.iter().all(|e| valid_number(&e["number"])))
            })
        })
}

/// The user's Trakt watched shows ([`TraktClient::watched_shows_for`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TraktWatchedShows {
    /// Every watched episode.
    pub episodes: Vec<TraktEpisode>,
    /// Only timestamps actually supplied by Trakt.
    pub episode_dates: HashMap<TraktEpisode, i64>,
    /// Per-episode play counts actually supplied by Trakt (`>= 1`).
    /// Never populated from a show's top-level `plays` total.
    pub episode_plays: HashMap<TraktEpisode, u32>,
    /// Every show with at least one watched episode.
    pub shows: Vec<TraktWatchedShow>,
    /// Shows asked about (IMDb ids) that are not in the list by IMDb id and could
    /// not be looked up this time: whether Trakt has history for them is unknown,
    /// so a sync must not take them for removed.
    pub unresolved: HashSet<String>,
}

/// Parses `/sync/watched/shows` into individual watched episodes (skipping shows
/// without an IMDb id).
pub fn parse_watched_shows(v: &Value) -> Vec<TraktEpisode> {
    parse_watched_shows_with(v, &HashMap::new())
}

/// [`parse_watched_shows`], with shows in `imdb_by_trakt_id` keyed by our IMDb id
/// whatever IMDb id (or none) the list's show snapshot carries.
pub fn parse_watched_shows_with(
    v: &Value,
    imdb_by_trakt_id: &HashMap<u64, String>,
) -> Vec<TraktEpisode> {
    parse_watched_shows_full(v, imdb_by_trakt_id).episodes
}

/// Parses `/sync/watched/shows?extended=progress`: the watched episodes and, per
/// show, whether every aired episode is watched (the show's `aired_episodes`
/// against its distinct watched episodes outside season 0).
pub fn parse_watched_shows_full(
    v: &Value,
    imdb_by_trakt_id: &HashMap<u64, String>,
) -> TraktWatchedShows {
    let mut out = TraktWatchedShows::default();
    let Some(shows) = v.as_array() else {
        return out;
    };
    for entry in shows {
        let show = &entry["show"];
        let ids = &show["ids"];
        let Some(imdb) = ids["trakt"]
            .as_u64()
            .and_then(|id| imdb_by_trakt_id.get(&id))
            .map(String::as_str)
            .or_else(|| ids["imdb"].as_str().map(str::trim))
        else {
            continue;
        };
        if !imdb.starts_with("tt") {
            continue;
        }
        let mut regular: HashSet<(u32, u32)> = HashSet::new();
        for s in entry["seasons"].as_array().into_iter().flatten() {
            let Some(season) = s["number"].as_u64().and_then(|n| u32::try_from(n).ok()) else {
                continue;
            };
            for e in s["episodes"].as_array().into_iter().flatten() {
                if let Some(episode) = e["number"].as_u64().and_then(|n| u32::try_from(n).ok()) {
                    let key = TraktEpisode {
                        show_imdb_id: imdb.to_owned(),
                        season,
                        episode,
                    };
                    if let Some(ts) = e["last_watched_at"].as_str().and_then(parse_trakt_time) {
                        out.episode_dates.insert(key.clone(), ts);
                    }
                    if let Some(plays) = e["plays"]
                        .as_u64()
                        .filter(|&n| n >= 1)
                        .and_then(|n| u32::try_from(n).ok())
                    {
                        out.episode_plays.insert(key.clone(), plays);
                    }
                    out.episodes.push(key);
                    if season > 0 {
                        regular.insert((season, episode));
                    }
                }
            }
        }
        let aired = show["aired_episodes"].as_u64().unwrap_or(0);
        out.shows.push(TraktWatchedShow {
            media: TraktMedia {
                kind: TraktKind::Show,
                imdb_id: imdb.to_owned(),
                title: show["title"].as_str().unwrap_or_default().to_owned(),
                year: show["year"].as_u64().and_then(|y| u16::try_from(y).ok()),
                at: None,
                plays: None,
            },
            fully_watched: aired > 0 && regular.len() as u64 >= aired,
            last_watched_at: entry["last_watched_at"].as_str().and_then(parse_trakt_time),
        });
    }
    out
}

/// Parses a Trakt UTC timestamp (`2026-12-13T18:47:00.000Z`) into Unix seconds.
pub fn parse_trakt_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let (date, time) = s.split_once('T')?;
    let mut d = date.splitn(3, '-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: i64 = d.next()?.parse().ok()?;
    let day: i64 = d.next()?.parse().ok()?;
    let time = time.strip_suffix('Z').unwrap_or(time);
    let time = time.split('.').next()?;
    let mut t = time.splitn(3, ':');
    let hour: i64 = t.next()?.parse().ok()?;
    let minute: i64 = t.next()?.parse().ok()?;
    let second: i64 = t.next().map_or(Some(0), |x| x.parse().ok())?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    // Days from civil (proleptic Gregorian), H. Hinnant's algorithm.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

/// How much later than Trakt's last watch of a partly watched show a local
/// "whole show watched" mark must be to be sent: covers clocks that differ
/// between devices and Trakt rounding watch times to the minute.
const SHOW_MARK_SLACK_SECS: i64 = 3600;

/// Plan for shows marked watched as a whole: `(to_import_locally, to_push_to_trakt)`.
///
/// `local` = shows marked watched here, with when they were marked (Unix seconds).
/// - Import: shows Trakt has watched to the end that are not marked here.
/// - Push: shows marked here that Trakt has no history for at all, or that were
///   marked after Trakt's last watch of them. A show marked long ago that Trakt
///   has since seen new episodes for (a new season) is not sent again, since
///   that would mark the new, unwatched episodes as watched.
pub fn plan_watched_shows(
    local: &[(TraktMedia, i64)],
    remote: &[TraktWatchedShow],
) -> (Vec<TraktWatchedShow>, Vec<TraktMedia>) {
    let local_ids: HashSet<&str> = local.iter().map(|(m, _)| m.imdb_id.as_str()).collect();
    let remote_by_id: HashMap<&str, &TraktWatchedShow> = remote
        .iter()
        .map(|r| (r.media.imdb_id.as_str(), r))
        .collect();
    let import = remote
        .iter()
        .filter(|r| r.fully_watched && !local_ids.contains(r.media.imdb_id.as_str()))
        .cloned()
        .collect();
    let push = local
        .iter()
        .filter(
            |(m, marked_at)| match remote_by_id.get(m.imdb_id.as_str()) {
                None => true,
                Some(r) if r.fully_watched => false,
                Some(r) => r
                    .last_watched_at
                    .is_none_or(|last| *marked_at > last.saturating_add(SHOW_MARK_SLACK_SECS)),
            },
        )
        .map(|(m, _)| m.clone())
        .collect();
    (import, push)
}

/// Parses `/shows/{id}/progress/watched` into the aired episodes not completed yet.
pub fn parse_unwatched_progress(v: &Value, show_imdb_id: &str) -> Vec<TraktEpisode> {
    let mut out = Vec::new();
    for s in v["seasons"].as_array().into_iter().flatten() {
        let Some(season) = s["number"].as_u64().and_then(|n| u32::try_from(n).ok()) else {
            continue;
        };
        if season == 0 {
            continue;
        }
        for e in s["episodes"].as_array().into_iter().flatten() {
            if e["completed"].as_bool() == Some(true) {
                continue;
            }
            if let Some(episode) = e["number"].as_u64().and_then(|n| u32::try_from(n).ok()) {
                out.push(TraktEpisode {
                    show_imdb_id: show_imdb_id.to_owned(),
                    season,
                    episode,
                });
            }
        }
    }
    out
}

/// Two-way additive merge plan for watched episodes: `(to_import_locally, to_push_to_trakt)`.
pub fn plan_two_way_episodes(
    local: &[TraktEpisode],
    remote: &[TraktEpisode],
) -> (Vec<TraktEpisode>, Vec<TraktEpisode>) {
    let local_set: HashSet<&TraktEpisode> = local.iter().collect();
    let remote_set: HashSet<&TraktEpisode> = remote.iter().collect();
    let import = remote
        .iter()
        .filter(|e| !local_set.contains(e))
        .cloned()
        .collect();
    let push = local
        .iter()
        .filter(|e| !remote_set.contains(e))
        .cloned()
        .collect();
    (import, push)
}

/// Parses `/sync/watched/*` or `/sync/watchlist/*` arrays (`[{ movie|show: {...} }]`).
/// Entries without an IMDb id are skipped.
pub fn parse_media_list(v: &Value, kind: TraktKind) -> Vec<TraktMedia> {
    let field = match kind {
        TraktKind::Movie => "movie",
        TraktKind::Show => "show",
    };
    v.as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|e| {
                    let m = &e[field];
                    let imdb = m["ids"]["imdb"].as_str()?.trim();
                    if !imdb.starts_with("tt") {
                        return None;
                    }
                    Some(TraktMedia {
                        kind,
                        imdb_id: imdb.to_owned(),
                        title: m["title"].as_str().unwrap_or_default().to_owned(),
                        year: m["year"].as_u64().and_then(|y| u16::try_from(y).ok()),
                        at: e["last_watched_at"]
                            .as_str()
                            .or_else(|| e["listed_at"].as_str())
                            .and_then(parse_trakt_time),
                        plays: (kind == TraktKind::Movie)
                            .then(|| {
                                e["plays"]
                                    .as_u64()
                                    .filter(|&n| n >= 1)
                                    .and_then(|n| u32::try_from(n).ok())
                            })
                            .flatten(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Two-way merge plan: `(to_import_locally, to_push_to_trakt)` by `(kind, imdb_id)`.
/// Additive only: nothing is deleted on either side.
pub fn plan_two_way(
    local: &[TraktMedia],
    remote: &[TraktMedia],
) -> (Vec<TraktMedia>, Vec<TraktMedia>) {
    fn key(m: &TraktMedia) -> (TraktKind, &str) {
        (m.kind, m.imdb_id.as_str())
    }
    let local_keys: HashSet<_> = local.iter().map(key).collect();
    let remote_keys: HashSet<_> = remote.iter().map(key).collect();
    let import = remote
        .iter()
        .filter(|m| !local_keys.contains(&key(m)))
        .cloned()
        .collect();
    let push = local
        .iter()
        .filter(|m| !remote_keys.contains(&key(m)))
        .cloned()
        .collect();
    (import, push)
}

/// What a sync does with one list ([`plan_list`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListPlan<T> {
    /// On Trakt only and new: add here.
    pub import: Vec<T>,
    /// Here only and new: send to Trakt.
    pub push: Vec<T>,
    /// Both had it at the last sync and Trakt no longer does: remove here.
    pub remove_local: Vec<T>,
    /// Both had it at the last sync and it is no longer here: remove on Trakt.
    pub remove_remote: Vec<T>,
}

impl<T> ListPlan<T> {
    /// Keeps only the items `keep` accepts, in all four parts.
    pub fn retain(&mut self, keep: impl Fn(&T) -> bool) {
        self.import.retain(&keep);
        self.push.retain(&keep);
        self.remove_local.retain(&keep);
        self.remove_remote.retain(&keep);
    }
}

/// Three-way plan for one list: `local` and `remote` now, `synced` = the keys
/// both sides had after the last sync (`None` before the first one, which then
/// only adds on both sides).
///
/// An item on one side only was either added there (not in `synced`: copy it
/// across) or removed on the other side (in `synced`: remove it here too). So a
/// title removed on one device is removed on Trakt and then on every other
/// device, instead of being sent back by the next device that still has it.
/// When the list here is empty while `synced` is not, nothing is removed on
/// Trakt: Trakt's titles are imported back instead (a library emptied by
/// accident must not empty Trakt's history; titles removed here one by one were
/// removed on Trakt right away). Merely holding them back would not do: they
/// stay remembered, so the first title added here later would make the next
/// sync remove them all on Trakt. A Trakt list that
/// comes back empty by mistake costs nothing lasting: the next sync, which no
/// longer remembers those titles, imports them again.
pub fn plan_list<T, K, F>(
    local: &[T],
    remote: &[T],
    synced: Option<&HashSet<K>>,
    key: F,
) -> ListPlan<T>
where
    T: Clone,
    K: Eq + std::hash::Hash,
    F: Fn(&T) -> K,
{
    let empty = HashSet::new();
    let synced = synced.unwrap_or(&empty);
    let hold_remote = !synced.is_empty() && local.is_empty();
    let local_keys: HashSet<K> = local.iter().map(&key).collect();
    let remote_keys: HashSet<K> = remote.iter().map(&key).collect();
    let mut plan = ListPlan {
        import: Vec::new(),
        push: Vec::new(),
        remove_local: Vec::new(),
        remove_remote: Vec::new(),
    };
    for m in remote {
        let k = key(m);
        if local_keys.contains(&k) {
            continue;
        }
        if hold_remote || !synced.contains(&k) {
            plan.import.push(m.clone());
        } else {
            plan.remove_remote.push(m.clone());
        }
    }
    for m in local {
        let k = key(m);
        if remote_keys.contains(&k) {
            continue;
        }
        if synced.contains(&k) {
            plan.remove_local.push(m.clone());
        } else {
            plan.push.push(m.clone());
        }
    }
    plan
}

/// Keys to remember for a list after a sync: what Trakt had (`remote`) that is
/// here now or was synced before. A title removed here stays remembered until
/// Trakt drops it too (its removal may still be on the way); a title sent to
/// Trakt is remembered once a later sync sees it there.
pub fn next_synced<K: Eq + std::hash::Hash + Clone>(
    remote: impl IntoIterator<Item = K>,
    local_after: &HashSet<K>,
    synced: Option<&HashSet<K>>,
) -> HashSet<K> {
    remote
        .into_iter()
        .filter(|k| local_after.contains(k) || synced.is_some_and(|s| s.contains(k)))
        .collect()
}

/// The signed-in Trakt session: tokens in the secret store, refreshed on demand.
pub struct TraktAccount {
    client: TraktClient,
    secrets: Arc<dyn SecretStore>,
    tokens: tokio::sync::Mutex<Option<TraktTokens>>,
    /// Held for a whole two-way sync, so two syncs never send the same items
    /// twice (each send adds another play on Trakt).
    sync_lock: tokio::sync::Mutex<()>,
    /// Whose turn it is to change something on Trakt ([`Self::place_in_line`]).
    line: Arc<tokio::sync::Mutex<()>>,
}

/// A place in the line of changes ([`TraktAccount::place_in_line`]). Dropping
/// it leaves the line.
pub struct PlaceInLine(Pin<Box<dyn Future<Output = Turn> + Send>>);

/// The turn to change something on Trakt, until it is dropped.
pub struct Turn(#[allow(dead_code)] tokio::sync::OwnedMutexGuard<()>);

impl PlaceInLine {
    /// Waits until everything before it is done.
    pub async fn turn(self) -> Turn {
        self.0.await
    }
}

impl TraktAccount {
    /// Creates the account and loads any saved tokens from `secrets`.
    pub fn new(cfg: TraktConfig, secrets: Arc<dyn SecretStore>) -> Result<Self, TraktError> {
        let saved = secrets
            .get(TOKENS_KEY)?
            .and_then(|s| serde_json::from_str::<TraktTokens>(&s).ok());
        Ok(Self {
            client: TraktClient::new(cfg)?,
            secrets,
            tokens: tokio::sync::Mutex::new(saved),
            sync_lock: tokio::sync::Mutex::new(()),
            line: Arc::default(),
        })
    }

    /// Takes the next place in the line of changes. Trakt is told of changes in
    /// the order they were made, one after the other: a change can take several
    /// requests, and the one behind it may take it back. The place is taken by
    /// the call itself, not when the turn is waited for, so call it where the
    /// change is made and not in the task that sends it.
    pub fn place_in_line(&self) -> PlaceInLine {
        let line = Arc::clone(&self.line);
        // `unconstrained`: a poll that only gives way to other tasks would not
        // take the place.
        let mut turn = Box::pin(tokio::task::unconstrained(async move {
            Turn(line.lock_owned().await)
        }));
        // The lock is fair and counts from the first poll on.
        let mut poll = std::task::Context::from_waker(std::task::Waker::noop());
        match turn.as_mut().poll(&mut poll) {
            std::task::Poll::Ready(turn) => PlaceInLine(Box::pin(std::future::ready(turn))),
            std::task::Poll::Pending => PlaceInLine(turn),
        }
    }

    /// The underlying API client.
    pub fn client(&self) -> &TraktClient {
        &self.client
    }

    /// Whether a session is stored.
    pub async fn is_connected(&self) -> bool {
        self.tokens.lock().await.is_some()
    }

    /// Cached username of the connected account.
    pub fn username(&self) -> Option<String> {
        self.secrets.get(USERNAME_KEY).ok().flatten()
    }

    /// Creates a PKCE authorization request for a custom/fixed `redirect_uri`
    /// (used for mobile custom-scheme sign-in).
    pub fn begin_pkce_auth(&self, redirect_uri: &str) -> Result<PkceAuthRequest, TraktError> {
        PkceAuthRequest::new(
            &self.client.cfg.auth_base,
            &self.client.cfg.client_id,
            redirect_uri,
        )
    }

    /// Starts a device sign-in: show the returned code and page to the user,
    /// then call [`Self::wait_device_auth`].
    pub async fn begin_device_auth(&self) -> Result<DeviceAuth, TraktError> {
        self.client.device_code().await
    }

    /// Waits until the user approves `auth` on Trakt's page (checking at the
    /// interval Trakt asked for), saves the tokens and returns the username.
    /// Fails when the code expires or is denied; network and server errors in
    /// between are waited out. Drop the future to stop.
    pub async fn wait_device_auth(&self, auth: &DeviceAuth) -> Result<String, TraktError> {
        let mut interval = auth.interval;
        loop {
            tokio::time::sleep(interval).await;
            if !auth.is_live() {
                return Err(TraktError::AuthTimedOut);
            }
            match self.client.device_token(auth).await {
                Ok(DevicePoll::Pending) => {}
                Ok(DevicePoll::SlowDown) => interval += Duration::from_secs(1),
                Ok(DevicePoll::Approved(t)) => return self.signed_in(t).await,
                // The user may be approving right now: a dropped connection
                // must not end the sign-in. The code's lifetime ends the loop.
                Err(e) if e.is_temporary() => {
                    tracing::debug!(error = %e, "trakt device check failed, trying again");
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Starts a one-shot `127.0.0.1` loopback listener on `port` and creates a
    /// matching PKCE authorization request (used for desktop sign-in).
    pub async fn begin_desktop_pkce_auth(
        &self,
        port: u16,
    ) -> Result<(PkceAuthRequest, LoopbackAuthServer), TraktError> {
        let code_verifier = random_urlsafe(48);
        let state = random_urlsafe(24);
        let server = LoopbackAuthServer::bind(port, state.clone()).await?;
        let req = PkceAuthRequest::with_params(
            &self.client.cfg.auth_base,
            &self.client.cfg.client_id,
            server.redirect_uri(),
            code_verifier,
            state,
        )?;
        Ok((req, server))
    }

    /// Exchanges an authorization `code` from a completed PKCE flow, persists
    /// tokens + username in the secret store, and returns the Trakt username.
    pub async fn finish_pkce_auth(
        &self,
        req: &PkceAuthRequest,
        code: &str,
    ) -> Result<String, TraktError> {
        let t = self
            .client
            .exchange_code(code, &req.redirect_uri, &req.code_verifier)
            .await?;
        self.signed_in(t).await
    }

    /// Keeps fresh tokens, looks up and keeps the username, and returns it.
    async fn signed_in(&self, t: TraktTokens) -> Result<String, TraktError> {
        self.save_tokens(Some(&t))?;
        let name = match self.client.username(&t.access_token).await {
            Ok(name) => {
                if !name.is_empty() {
                    self.secrets.set(USERNAME_KEY, &name)?;
                }
                name
            }
            Err(e) => {
                tracing::warn!(error = %e, "trakt username lookup failed after sign-in");
                String::new()
            }
        };
        *self.tokens.lock().await = Some(t);
        Ok(name)
    }

    /// Validates a full OAuth callback URL (checking CSRF `state` and OAuth
    /// error params) and finishes the PKCE token exchange.
    pub async fn finish_pkce_callback(
        &self,
        req: &PkceAuthRequest,
        callback_url: &str,
    ) -> Result<String, TraktError> {
        let code = parse_callback_url(callback_url, &req.state)?;
        self.finish_pkce_auth(req, &code).await
    }

    /// Signs out: revokes the token (best effort) and forgets it.
    pub async fn disconnect(&self) -> Result<(), TraktError> {
        let old = self.tokens.lock().await.take();
        if let Some(t) = old
            && let Err(e) = self.client.revoke(&t.access_token).await
        {
            tracing::warn!(error = %e, "trakt token revoke failed (forgetting it anyway)");
        }
        self.save_tokens(None)?;
        self.secrets.delete(USERNAME_KEY)?;
        Ok(())
    }

    fn save_tokens(&self, t: Option<&TraktTokens>) -> Result<(), TraktError> {
        match t {
            Some(t) => self.secrets.set(TOKENS_KEY, &serde_json::to_string(t)?)?,
            None => self.secrets.delete(TOKENS_KEY)?,
        }
        Ok(())
    }

    /// A valid access token, refreshing it first when it expires within a day.
    pub async fn access_token(&self) -> Result<String, TraktError> {
        let mut guard = self.tokens.lock().await;
        let current = guard.clone().ok_or(TraktError::NotConnected)?;
        if current.expires_at - now_unix() > REFRESH_MARGIN_SECS {
            return Ok(current.access_token);
        }
        self.refresh_locked(&mut guard, &current).await
    }

    /// Exchanges `current`'s refresh token for new tokens and keeps them. When
    /// Trakt refuses the refresh token (revoked, expired or already used), the
    /// session is dead: it is forgotten so Settings shows "not connected"
    /// instead of every call failing.
    async fn refresh_locked(
        &self,
        guard: &mut Option<TraktTokens>,
        current: &TraktTokens,
    ) -> Result<String, TraktError> {
        match self
            .client
            .refresh(&current.refresh_token, current.redirect_uri.as_deref())
            .await
        {
            Ok(fresh) => {
                self.save_tokens(Some(&fresh))?;
                let token = fresh.access_token.clone();
                *guard = Some(fresh);
                Ok(token)
            }
            Err(TraktError::Status {
                status: 400 | 401, ..
            }) => {
                tracing::warn!("trakt refused the refresh token; forgetting the session");
                *guard = None;
                self.save_tokens(None)?;
                let _ = self.secrets.delete(USERNAME_KEY);
                Err(TraktError::SessionExpired)
            }
            Err(e) => Err(e),
        }
    }

    /// Runs `f` with a valid access token. When Trakt answers 401 (the token
    /// was revoked or expired early), refreshes once and runs `f` again.
    pub async fn with_token<T, F, Fut>(&self, f: F) -> Result<T, TraktError>
    where
        F: Fn(String) -> Fut,
        Fut: std::future::Future<Output = Result<T, TraktError>>,
    {
        let token = self.access_token().await?;
        match f(token.clone()).await {
            Err(TraktError::Status { status: 401, .. }) => {
                let fresh = {
                    let mut guard = self.tokens.lock().await;
                    let current = guard.clone().ok_or(TraktError::NotConnected)?;
                    if current.access_token == token {
                        self.refresh_locked(&mut guard, &current).await?
                    } else {
                        // Another call refreshed meanwhile.
                        current.access_token
                    }
                };
                f(fresh).await
            }
            other => other,
        }
    }

    /// Waits until no other sync runs; hold the guard for a whole sync.
    pub async fn sync_guard(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.sync_lock.lock().await
    }
}

#[cfg(test)]
mod tests;
