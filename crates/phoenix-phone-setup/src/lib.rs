//! A one-time setup page that a phone opens over Wi-Fi to fill in account
//! details for this device.
//!
//! Typing a Trakt Client ID or an OpenSubtitles.com API key with a TV remote is
//! too much. The TV starts a [`SetupServer`] on its LAN address and shows the
//! page's address as a QR code ([`qr_code`]); the phone opens it and types with
//! its own keyboard. The address carries a random one-time token: every other
//! path answers 404, and the server stops when the TV screen closes or when no
//! phone has used the page for a while.
//!
//! The page is one card per thing to set up, with plain HTML forms. A small
//! script (its own file; inline scripts are not allowed) asks for the cards
//! every two seconds and sends the forms without leaving the page, so what
//! happens on the TV or at Trakt shows up by itself; without it, forms reload
//! the page. What the forms do is up to the app's [`SetupHandler`]; all text on
//! the page comes from the app ([`PageText`]), already translated.

mod page;

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tokio::sync::Notify;

pub use page::{PageText, TraktGuideText};

/// Largest form body the page accepts (a pasted sources bundle is the biggest).
const MAX_FORM_BYTES: usize = 256 * 1024;

/// Errors from the setup server.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    /// The listening socket couldn't be opened.
    #[error("couldn't open the setup page: {0}")]
    Bind(String),
    /// The text doesn't fit in a QR code.
    #[error("couldn't make a QR code: {0}")]
    Qr(String),
}

/// The page's cards, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupCard {
    /// Sources & addons.
    Sources,
    /// TMDB.
    Tmdb,
    /// Trakt.
    Trakt,
    /// OpenSubtitles.com.
    OpenSubtitles,
}

impl SetupCard {
    /// The card's `id` on the page (`#trakt` in an address opens it).
    pub fn id(self) -> &'static str {
        match self {
            Self::Sources => "sources",
            Self::Tmdb => "tmdb",
            Self::Trakt => "trakt",
            Self::OpenSubtitles => "opensubtitles",
        }
    }
}

/// Where titles, posters and ratings come from right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TmdbStatus {
    /// TMDB, with the token built into the app.
    BuiltInToken,
    /// TMDB, with the user's own token.
    OwnToken,
    /// TMDB was chosen but refused the token.
    Refused,
    /// Cinemeta: chosen, or there is no token.
    Cinemeta,
}

/// TMDB as the page shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TmdbSetup {
    /// What is in use.
    pub status: TmdbStatus,
    /// The user saved a token of their own (it can be removed).
    pub has_own_token: bool,
}

/// Trakt as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraktSetup {
    /// No Client ID yet: the page asks for one.
    NeedsClientId,
    /// Trakt was asked for a code and hasn't answered yet.
    Starting,
    /// A Client ID is set: the user enters `user_code` on Trakt's
    /// `verification_url` page, and the device signs in by itself.
    SignIn {
        /// Trakt's page for the code.
        verification_url: String,
        /// The code to enter there.
        user_code: String,
    },
    /// No sign-in could be started.
    Failed {
        /// Short message for the page.
        message: String,
        /// Trakt refused the Client ID; otherwise it may be fine (for example
        /// the TV has no connection).
        refused: bool,
    },
    /// Signed in.
    Connected {
        /// Trakt username (may be empty).
        username: String,
    },
}

/// OpenSubtitles.com as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenSubtitlesSetup {
    /// An API key is available (saved or built in): the login form shows.
    pub has_api_key: bool,
    /// Username when signed in.
    pub signed_in_as: Option<String>,
}

/// Which list an installed addon is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// Stream addons (where videos come from).
    Stream,
    /// Subtitle addons.
    Subtitles,
}

impl SourceKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Stream => "stream",
            Self::Subtitles => "subtitles",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "stream" => Some(Self::Stream),
            "subtitles" => Some(Self::Subtitles),
            _ => None,
        }
    }
}

/// Installed addons as the page lists them (addresses as saved).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourcesSetup {
    /// Stream addon addresses.
    pub stream: Vec<String>,
    /// Subtitle addon addresses.
    pub subtitles: Vec<String>,
}

/// What the page shows, read from the app on every page load and every two
/// seconds while a phone has the page open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupState {
    /// Sources & addons.
    pub sources: SourcesSetup,
    /// TMDB.
    pub tmdb: TmdbSetup,
    /// Trakt.
    pub trakt: TraktSetup,
    /// OpenSubtitles.com.
    pub opensubtitles: OpenSubtitlesSetup,
}

/// A form sent from the phone.
#[derive(Clone, PartialEq, Eq)]
pub enum SetupAction {
    /// Add the addon at this address (its manifest decides which lists).
    AddAddon(String),
    /// Import a sources bundle: pasted JSON or the bundle's address.
    ImportSources(String),
    /// Remove an installed addon.
    RemoveSource {
        /// Which list.
        kind: SourceKind,
        /// The address as saved.
        url: String,
    },
    /// Check, save and use this TMDB API Read Access Token.
    TmdbToken(String),
    /// Forget the user's TMDB token.
    RemoveTmdbToken,
    /// Save this Trakt Client ID.
    TraktClientId(String),
    /// Save this OpenSubtitles.com API key.
    OpenSubtitlesApiKey(String),
    /// Sign in to OpenSubtitles.com.
    OpenSubtitlesLogin {
        /// Account username.
        username: String,
        /// Account password.
        password: String,
    },
}

impl std::fmt::Debug for SetupAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never log what the user typed: keys, codes and passwords.
        let name = match self {
            Self::AddAddon(_) => "AddAddon",
            Self::ImportSources(_) => "ImportSources",
            Self::RemoveSource { kind, .. } => match kind {
                SourceKind::Stream => "RemoveSource(stream)",
                SourceKind::Subtitles => "RemoveSource(subtitles)",
            },
            Self::TmdbToken(_) => "TmdbToken",
            Self::RemoveTmdbToken => "RemoveTmdbToken",
            Self::TraktClientId(_) => "TraktClientId",
            Self::OpenSubtitlesApiKey(_) => "OpenSubtitlesApiKey",
            Self::OpenSubtitlesLogin { .. } => "OpenSubtitlesLogin",
        };
        f.write_str(name)
    }
}

/// The card whose form sends `action`.
fn card_of(action: &str) -> Option<SetupCard> {
    match action {
        "add_addon" | "import_sources" | "remove_source" => Some(SetupCard::Sources),
        "tmdb_token" | "tmdb_remove" => Some(SetupCard::Tmdb),
        "trakt_client_id" => Some(SetupCard::Trakt),
        "os_api_key" | "os_login" => Some(SetupCard::OpenSubtitles),
        _ => None,
    }
}

/// The card a form body came from, also when its fields are empty.
fn form_card(body: &[u8]) -> Option<SetupCard> {
    url::form_urlencoded::parse(body)
        .find(|(k, _)| k == "action")
        .and_then(|(_, v)| card_of(&v))
}

impl SetupAction {
    /// Reads a form body (`application/x-www-form-urlencoded`). `None` for an
    /// unknown action or an empty value.
    fn from_form(body: &[u8]) -> Option<Self> {
        let mut action = None;
        let mut value = String::new();
        let mut username = String::new();
        let mut password = String::new();
        let mut kind = String::new();
        for (k, v) in url::form_urlencoded::parse(body) {
            match k.as_ref() {
                "action" => action = Some(v.into_owned()),
                "value" => value = v.trim().to_owned(),
                "username" => username = v.trim().to_owned(),
                // Passwords may start or end with spaces.
                "password" => password = v.into_owned(),
                "kind" => kind = v.into_owned(),
                _ => {}
            }
        }
        let filled = |s: String| (!s.is_empty()).then_some(s);
        match action?.as_str() {
            "add_addon" => filled(value).map(Self::AddAddon),
            "import_sources" => filled(value).map(Self::ImportSources),
            "remove_source" => Some(Self::RemoveSource {
                kind: SourceKind::parse(&kind)?,
                url: filled(value)?,
            }),
            "tmdb_token" => filled(value).map(Self::TmdbToken),
            "tmdb_remove" => Some(Self::RemoveTmdbToken),
            "trakt_client_id" => filled(value).map(Self::TraktClientId),
            "os_api_key" => filled(value).map(Self::OpenSubtitlesApiKey),
            "os_login" if !username.is_empty() && !password.is_empty() => {
                Some(Self::OpenSubtitlesLogin { username, password })
            }
            _ => None,
        }
    }
}

/// The app side of the page: reads what to show and applies what the phone sends.
#[async_trait::async_trait]
pub trait SetupHandler: Send + Sync + 'static {
    /// Everything as it is now. Asked for every two seconds: answer from what
    /// the app knows, without waiting for other servers.
    async fn state(&self) -> SetupState;

    /// Applies a form. Both results can carry a short message for the page
    /// (`Ok(None)`: the usual "Saved").
    async fn apply(&self, action: SetupAction) -> Result<Option<String>, String>;
}

/// The result of a form. For a browser without scripts it is kept and shown
/// once, on the next page load.
#[derive(Debug, Clone)]
struct Note {
    /// The card it stands on (none: above the cards).
    card: Option<SetupCard>,
    ok: bool,
    message: String,
}

impl Note {
    fn class(&self) -> &'static str {
        if self.ok { "note good" } else { "note bad" }
    }

    /// The note, unless it says "Saved" on a card that says it failed: a
    /// Trakt Client ID can be saved and still be refused.
    fn unless_failed(self, state: &SetupState) -> Option<Self> {
        let failed = matches!(state.trakt, TraktSetup::Failed { .. });
        (!(self.ok && failed && self.card == Some(SetupCard::Trakt))).then_some(self)
    }
}

#[derive(Clone)]
struct ServerState {
    token: Arc<str>,
    text: Arc<PageText>,
    handler: Arc<dyn SetupHandler>,
    note: Arc<Mutex<Option<Note>>>,
    opened: Arc<AtomicBool>,
    /// Told about every request with the right token.
    used: Arc<Notify>,
}

impl ServerState {
    /// Whether `token` is the page's; if so, the page counts as used.
    fn admits(&self, token: &str) -> bool {
        let ok = token_matches(&self.token, token);
        if ok {
            self.used.notify_one();
        }
        ok
    }
}

/// A running setup page. Stop it with [`SetupServer::stop`]; it also stops by
/// itself after going unused for as long as [`SetupServer::start`] allows.
pub struct SetupServer {
    url: String,
    opened: Arc<AtomicBool>,
    stop: Arc<Notify>,
    task: tokio::task::JoinHandle<()>,
}

impl std::fmt::Debug for SetupServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The URL holds the one-time token.
        f.debug_struct("SetupServer").finish_non_exhaustive()
    }
}

impl SetupServer {
    /// Opens the page on `ip` (the device's LAN address) at a free port and
    /// serves it until [`Self::stop`], or until no request with its token came
    /// for `idle`. Call inside a Tokio runtime.
    pub async fn start(
        ip: IpAddr,
        text: PageText,
        handler: Arc<dyn SetupHandler>,
        idle: Duration,
    ) -> Result<Self, SetupError> {
        // Every interface, so the phone reaches the address shown even when the
        // TV has a second network (Ethernet + Wi-Fi); the token guards the page.
        let bind_ip: IpAddr = match ip {
            IpAddr::V4(_) => IpAddr::from([0, 0, 0, 0]),
            IpAddr::V6(_) => IpAddr::from([0u16; 8]),
        };
        let listener = tokio::net::TcpListener::bind(SocketAddr::new(bind_ip, 0))
            .await
            .map_err(|e| SetupError::Bind(e.to_string()))?;
        let port = listener
            .local_addr()
            .map_err(|e| SetupError::Bind(e.to_string()))?
            .port();
        let token = new_token();
        let host = match ip {
            IpAddr::V4(v4) => v4.to_string(),
            IpAddr::V6(v6) => format!("[{v6}]"),
        };
        let url = format!("http://{host}:{port}/s/{token}");
        let opened = Arc::new(AtomicBool::new(false));
        let used = Arc::new(Notify::new());
        let state = ServerState {
            token: Arc::from(token.as_str()),
            text: Arc::new(text),
            handler,
            note: Arc::new(Mutex::new(None)),
            opened: opened.clone(),
            used: used.clone(),
        };
        let app = Router::new()
            .route("/s/{token}", get(show_page).post(submit_form))
            .route("/s/{token}/live", get(live_cards))
            .route("/s/{token}/app.js", get(page_script))
            .fallback(|| async { StatusCode::NOT_FOUND })
            .layer(DefaultBodyLimit::max(MAX_FORM_BYTES))
            .with_state(state);
        let stop = Arc::new(Notify::new());
        let stop_wait = stop.clone();
        let task = tokio::spawn(async move {
            let shutdown = async move {
                loop {
                    tokio::select! {
                        () = stop_wait.notified() => break,
                        () = used.notified() => {}
                        () = tokio::time::sleep(idle) => break,
                    }
                }
            };
            if let Err(e) = axum::serve(listener, app)
                .with_graceful_shutdown(shutdown)
                .await
            {
                tracing::warn!(error = %e, "phone setup page stopped");
            }
        });
        Ok(Self {
            url,
            opened,
            stop,
            task,
        })
    }

    /// The page's address (with its one-time token) for the QR code.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The page's address opening `card`, for a QR code.
    pub fn url_for(&self, card: SetupCard) -> String {
        format!("{}#{}", self.url, card.id())
    }

    /// Whether a phone has opened the page.
    pub fn opened(&self) -> bool {
        self.opened.load(Ordering::Relaxed)
    }

    /// Whether the page still answers (false once it went unused for too long).
    pub fn is_running(&self) -> bool {
        !self.task.is_finished()
    }

    /// Closes the page and frees its port.
    pub async fn stop(self) {
        self.stop.notify_one();
        let _ = tokio::time::timeout(Duration::from_secs(2), self.task).await;
    }
}

/// 128 random bits as 32 hex digits.
fn new_token() -> String {
    let bytes: [u8; 16] = rand::random();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Compares the token without stopping at the first different byte.
fn token_matches(expected: &str, given: &str) -> bool {
    let (a, b) = (expected.as_bytes(), given.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Headers on every answer: no caching (the page holds the token and account
/// names), no referrer (the links to Trakt and TMDB would otherwise send the
/// token there), nothing loaded from elsewhere, and only the page's own script
/// file runs.
fn answer(content_type: &'static str, body: String) -> Response {
    let mut resp = body.into_response();
    let h = resp.headers_mut();
    for (name, value) in [
        (header::CONTENT_TYPE, content_type),
        (header::CACHE_CONTROL, "no-store"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; script-src 'self'; connect-src 'self'; \
             style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'",
        ),
    ] {
        h.insert(name, HeaderValue::from_static(value));
    }
    resp
}

/// The cards (and a form's result) for the page's script.
fn cards_json(st: &ServerState, state: &SetupState, note: Option<&Note>) -> Response {
    let cards: Vec<_> = page::cards(&st.text, state)
        .iter()
        .map(|c| serde_json::json!({ "id": c.id, "hash": c.hash, "html": c.html(false, None) }))
        .collect();
    let note = note.map(|n| serde_json::json!({ "ok": n.ok, "message": n.message }));
    answer(
        "application/json",
        serde_json::json!({ "cards": cards, "note": note }).to_string(),
    )
}

async fn show_page(State(st): State<ServerState>, Path(token): Path<String>) -> Response {
    if !st.admits(&token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    st.opened.store(true, Ordering::Relaxed);
    let note = st.note.lock().ok().and_then(|mut n| n.take());
    let state = st.handler.state().await;
    let note = note.and_then(|n| n.unless_failed(&state));
    let script = format!("/s/{}/app.js", st.token);
    answer(
        "text/html; charset=utf-8",
        page::render(&st.text, &state, note.as_ref(), &script),
    )
}

async fn live_cards(State(st): State<ServerState>, Path(token): Path<String>) -> Response {
    if !st.admits(&token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let state = st.handler.state().await;
    cards_json(&st, &state, None)
}

async fn page_script(State(st): State<ServerState>, Path(token): Path<String>) -> Response {
    if !st.admits(&token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    answer("text/javascript; charset=utf-8", page::SCRIPT.to_owned())
}

async fn submit_form(
    State(st): State<ServerState>,
    Path(token): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !st.admits(&token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let (ok, message) = match SetupAction::from_form(&body) {
        None => (false, st.text.fill_in.clone()),
        Some(action) => {
            tracing::info!(?action, "phone setup form");
            match st.handler.apply(action).await {
                Ok(message) => (true, message.unwrap_or_else(|| st.text.saved.clone())),
                Err(message) => (false, message),
            }
        }
    };
    let note = Note {
        card: form_card(&body),
        ok,
        message,
    };
    let from_script = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("application/json"));
    if from_script {
        let state = st.handler.state().await;
        return cards_json(&st, &state, note.unless_failed(&state).as_ref());
    }
    if let Ok(mut n) = st.note.lock() {
        *n = Some(note);
    }
    // Back to the page with a GET, so reloading it doesn't send the form again.
    let mut resp = StatusCode::SEE_OTHER.into_response();
    if let Ok(loc) = HeaderValue::from_str(&format!("/s/{}", st.token)) {
        resp.headers_mut().insert(header::LOCATION, loc);
    }
    resp.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    resp
}

/// A QR code as rows of dark (true) and light modules, `size` × `size`, with
/// no quiet zone (the app draws the white border).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrMatrix {
    /// Modules per side.
    pub size: u32,
    /// Row by row, `size * size` entries.
    pub dark: Vec<bool>,
}

/// Encodes `text` (the page address) as a QR code.
pub fn qr_code(text: &str) -> Result<QrMatrix, SetupError> {
    let code = qrcode::QrCode::new(text.as_bytes()).map_err(|e| SetupError::Qr(e.to_string()))?;
    let size = u32::try_from(code.width()).map_err(|e| SetupError::Qr(e.to_string()))?;
    let dark = code
        .to_colors()
        .into_iter()
        .map(|c| c == qrcode::Color::Dark)
        .collect();
    Ok(QrMatrix { size, dark })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn reads_each_form_and_refuses_empty_ones() {
        assert_eq!(
            SetupAction::from_form(b"action=trakt_client_id&value=+abc123+"),
            Some(SetupAction::TraktClientId("abc123".into()))
        );
        assert_eq!(
            SetupAction::from_form(b"action=os_api_key&value=k%2Fy"),
            Some(SetupAction::OpenSubtitlesApiKey("k/y".into()))
        );
        assert_eq!(
            SetupAction::from_form(b"action=os_login&username=me&password=+p%26ss+"),
            Some(SetupAction::OpenSubtitlesLogin {
                username: "me".into(),
                password: " p&ss ".into()
            })
        );
        assert_eq!(
            SetupAction::from_form(b"action=os_login&username=me&password="),
            None
        );
        assert_eq!(SetupAction::from_form(b"action=trakt_code&value=x"), None);
        assert_eq!(SetupAction::from_form(b"action=os_api_key&value=+"), None);
        assert_eq!(SetupAction::from_form(b"action=delete_all&value=x"), None);
        assert_eq!(SetupAction::from_form(b"value=x"), None);
        assert_eq!(
            SetupAction::from_form(b"action=add_addon&value=+addon.example.test+"),
            Some(SetupAction::AddAddon("addon.example.test".into()))
        );
        assert_eq!(
            SetupAction::from_form(b"action=import_sources&value=%7B%22a%22%3A1%7D"),
            Some(SetupAction::ImportSources("{\"a\":1}".into()))
        );
        assert_eq!(
            SetupAction::from_form(
                b"action=remove_source&kind=subtitles&value=https%3A%2F%2Fs.example.test"
            ),
            Some(SetupAction::RemoveSource {
                kind: SourceKind::Subtitles,
                url: "https://s.example.test".into()
            })
        );
        assert_eq!(
            SetupAction::from_form(b"action=tmdb_token&value=+eyJ.abc.def%0A"),
            Some(SetupAction::TmdbToken("eyJ.abc.def".into()))
        );
        assert_eq!(SetupAction::from_form(b"action=tmdb_token&value="), None);
        assert_eq!(
            SetupAction::from_form(b"action=tmdb_remove"),
            Some(SetupAction::RemoveTmdbToken)
        );
        assert_eq!(
            SetupAction::from_form(b"action=remove_source&kind=all&value=x"),
            None
        );
        assert_eq!(
            SetupAction::from_form(b"action=remove_source&kind=stream"),
            None
        );
    }

    #[test]
    fn debug_never_shows_what_was_typed() {
        let a = SetupAction::OpenSubtitlesLogin {
            username: "me".into(),
            password: "secret".into(),
        };
        assert_eq!(format!("{a:?}"), "OpenSubtitlesLogin");
        assert!(!format!("{:?}", SetupAction::TraktClientId("id-123".into())).contains("id-123"));
        assert_eq!(
            format!("{:?}", SetupAction::TmdbToken("eyJ".into())),
            "TmdbToken"
        );
    }

    #[test]
    fn tokens_are_random_and_compared_exactly() {
        let a = new_token();
        assert_eq!(a.len(), 32);
        assert_ne!(a, new_token());
        assert!(token_matches(&a, &a.clone()));
        assert!(!token_matches(&a, &a[..31]));
        let last = if a.ends_with('0') { '1' } else { '0' };
        assert!(!token_matches(&a, &format!("{}{last}", &a[..31])));
    }

    #[test]
    fn qr_code_is_square() {
        let qr = qr_code("http://192.168.1.20:40123/s/0123456789abcdef0123456789abcdef").unwrap();
        assert!(qr.size >= 21);
        assert_eq!(qr.dark.len(), (qr.size * qr.size) as usize);
        assert!(qr.dark.iter().any(|d| *d) && qr.dark.iter().any(|d| !*d));
    }

    struct FakeAccounts {
        applied: Mutex<Vec<SetupAction>>,
    }

    #[async_trait::async_trait]
    impl SetupHandler for FakeAccounts {
        async fn state(&self) -> SetupState {
            let client_id = self
                .applied
                .lock()
                .unwrap()
                .iter()
                .rev()
                .find_map(|a| match a {
                    SetupAction::TraktClientId(id) => Some(id.clone()),
                    _ => None,
                });
            SetupState {
                sources: SourcesSetup::default(),
                tmdb: TmdbSetup {
                    status: TmdbStatus::BuiltInToken,
                    has_own_token: false,
                },
                trakt: match client_id.as_deref() {
                    None => TraktSetup::NeedsClientId,
                    Some("unknown") => TraktSetup::Failed {
                        message: "Trakt doesn't know it".into(),
                        refused: true,
                    },
                    Some(_) => TraktSetup::SignIn {
                        verification_url: "https://trakt.example.test/activate".into(),
                        user_code: "5055CC52".into(),
                    },
                },
                opensubtitles: OpenSubtitlesSetup {
                    has_api_key: false,
                    signed_in_as: None,
                },
            }
        }

        async fn apply(&self, action: SetupAction) -> Result<Option<String>, String> {
            if action == SetupAction::OpenSubtitlesApiKey("bad".into()) {
                return Err("That key didn't work".into());
            }
            let message = matches!(action, SetupAction::TmdbToken(_))
                .then(|| "TMDB accepted the token".to_owned());
            self.applied.lock().unwrap().push(action);
            Ok(message)
        }
    }

    async fn start() -> (SetupServer, Arc<FakeAccounts>, reqwest::Client) {
        let accounts = Arc::new(FakeAccounts {
            applied: Mutex::new(Vec::new()),
        });
        let server = SetupServer::start(
            IpAddr::from([127, 0, 0, 1]),
            PageText::english_for_tests(),
            accounts.clone(),
            Duration::from_secs(60),
        )
        .await
        .unwrap();
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        (server, accounts, http)
    }

    async fn json(resp: reqwest::Response) -> serde_json::Value {
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.headers()["content-type"], "application/json");
        serde_json::from_str(&resp.text().await.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn the_script_gets_the_cards_and_the_result_of_its_forms() {
        let (server, accounts, http) = start().await;
        let url = server.url().to_owned();
        assert!(!server.opened());
        let page = http.get(&url).send().await.unwrap();
        assert!(server.opened(), "the TV can say that a phone is there");
        let csp = page.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .to_owned();
        assert!(csp.contains("script-src 'self';") && csp.contains("connect-src 'self';"));
        let html = page.text().await.unwrap();
        let script = format!("/s/{}/app.js", url.rsplit('/').next().unwrap());
        assert!(html.contains(&format!(r#"<script src="{script}"></script>"#)));
        let resp = http.get(format!("{url}/app.js")).send().await.unwrap();
        assert!(
            resp.headers()["content-type"]
                .to_str()
                .unwrap()
                .starts_with("text/javascript")
        );

        let live = json(http.get(format!("{url}/live")).send().await.unwrap()).await;
        let cards = live["cards"].as_array().unwrap();
        let ids: Vec<_> = cards.iter().map(|c| c["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["sources", "tmdb", "trakt", "opensubtitles"]);
        // The page's first cards have the same hashes: nothing is replaced.
        for c in cards {
            let hash = c["hash"].as_str().unwrap();
            assert!(html.contains(&format!(r#"data-hash="{hash}""#)));
        }

        let post = |body: &'static str| {
            http.post(&url)
                .header("accept", "application/json")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(body)
                .send()
        };
        let sent = json(post("action=trakt_client_id&value=abc").await.unwrap()).await;
        assert_eq!(sent["note"]["ok"], true);
        assert_eq!(sent["note"]["message"], "Saved");
        assert_ne!(sent["cards"][2]["hash"], live["cards"][2]["hash"]);
        assert!(
            sent["cards"][2]["html"]
                .as_str()
                .unwrap()
                .contains("5055CC52")
        );
        let sent = json(post("action=tmdb_token&value=eyJ").await.unwrap()).await;
        assert_eq!(sent["note"]["message"], "TMDB accepted the token");
        let sent = json(post("action=os_api_key&value=bad").await.unwrap()).await;
        assert_eq!(sent["note"]["ok"], false);
        assert_eq!(sent["note"]["message"], "That key didn't work");
        let sent = json(post("action=os_api_key&value=+").await.unwrap()).await;
        assert_eq!(sent["note"]["message"], "Fill in the field first.");
        assert_eq!(accounts.applied.lock().unwrap().len(), 2);

        // The answer to a script is not shown again on the next page load.
        let html = http.get(&url).send().await.unwrap().text().await.unwrap();
        assert!(!html.contains("Fill in the field first."));

        // The token guards every address.
        let wrong = url.replace("/s/", "/s/0");
        for path in ["", "/live", "/app.js"] {
            let resp = http.get(format!("{wrong}{path}")).send().await.unwrap();
            assert_eq!(resp.status(), 404, "{path}");
        }
        server.stop().await;
    }

    #[tokio::test]
    async fn a_refused_client_id_is_not_called_saved() {
        let (server, _, http) = start().await;
        let form = "action=trakt_client_id&value=unknown";
        let post = |accept: &'static str| {
            http.post(server.url())
                .header("accept", accept)
                .header("content-type", "application/x-www-form-urlencoded")
                .body(form)
                .send()
        };
        let sent = json(post("application/json").await.unwrap()).await;
        assert!(sent["note"].is_null(), "{}", sent["note"]);
        let card = sent["cards"][2]["html"].as_str().unwrap();
        assert!(card.contains("Trakt doesn&#39;t know it") && card.contains("data-failed"));
        // The same without the script.
        assert_eq!(post("text/html").await.unwrap().status(), 303);
        let html = http.get(server.url()).send().await.unwrap();
        let html = html.text().await.unwrap();
        assert!(html.contains("Trakt doesn&#39;t know it") && !html.contains(">Saved<"));
        server.stop().await;
    }

    #[tokio::test]
    async fn an_address_can_open_one_card() {
        let (server, _, http) = start().await;
        let url = server.url_for(SetupCard::Tmdb);
        assert_eq!(url, format!("{}#tmdb", server.url()));
        assert_eq!(http.get(&url).send().await.unwrap().status(), 200);
    }

    #[tokio::test]
    async fn the_page_answers_only_with_its_token_and_applies_forms() {
        let (server, accounts, http) = start().await;
        let url = server.url().to_owned();
        assert!(url.starts_with("http://127.0.0.1:"));

        let page = http.get(&url).send().await.unwrap();
        assert_eq!(page.status(), 200);
        assert_eq!(page.headers()["referrer-policy"], "no-referrer");
        let html = page.text().await.unwrap();
        assert!(html.contains("Paste the app&#39;s Client ID here"));

        // Wrong token, other paths: nothing.
        let wrong = url.replace("/s/", "/s/0");
        assert_eq!(http.get(&wrong).send().await.unwrap().status(), 404);
        let root = url.split("/s/").next().unwrap().to_owned() + "/";
        assert_eq!(http.get(&root).send().await.unwrap().status(), 404);

        // A form: applied, then back to the page (GET) with the result once.
        let resp = http
            .post(&url)
            .header("content-type", "application/x-www-form-urlencoded")
            .body("action=trakt_client_id&value=abc123")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 303);
        assert_eq!(
            accounts.applied.lock().unwrap().as_slice(),
            &[SetupAction::TraktClientId("abc123".into())]
        );
        let html = http.get(&url).send().await.unwrap().text().await.unwrap();
        assert!(html.contains("Saved"));
        assert!(html.contains("https://trakt.example.test/activate/5055CC52"));
        assert!(html.contains("5055CC52"));
        let html = http.get(&url).send().await.unwrap().text().await.unwrap();
        assert!(!html.contains("Saved"), "the result shows once");

        // An error message comes back to the page, escaped.
        http.post(&url)
            .header("content-type", "application/x-www-form-urlencoded")
            .body("action=os_api_key&value=bad")
            .send()
            .await
            .unwrap();
        let html = http.get(&url).send().await.unwrap().text().await.unwrap();
        assert!(html.contains("That key didn&#39;t work"));

        // Exercise both sides of the wire-size limit. With a much larger
        // upload the server can close while the client is still sending,
        // masking the 413 with a socket error on Windows.
        let prefix = "action=import_sources&value=";
        let value = "x".repeat(MAX_FORM_BYTES - prefix.len());
        let form = format!("{prefix}{value}");
        let resp = http
            .post(&url)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 303);
        let resp = http
            .post(&url)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(format!("{form}x"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 413);
        assert_eq!(
            accounts.applied.lock().unwrap().as_slice(),
            &[
                SetupAction::TraktClientId("abc123".into()),
                SetupAction::ImportSources(value),
            ]
        );

        assert!(server.is_running());
        server.stop().await;
        assert!(http.get(&url).send().await.is_err(), "closed after stop");
    }

    #[tokio::test]
    async fn the_page_stays_open_while_a_phone_uses_it() {
        let accounts = Arc::new(FakeAccounts {
            applied: Mutex::new(Vec::new()),
        });
        let server = SetupServer::start(
            IpAddr::from([127, 0, 0, 1]),
            PageText::english_for_tests(),
            accounts,
            Duration::from_millis(500),
        )
        .await
        .unwrap();
        let url = server.url().to_owned();
        let http = reqwest::Client::new();
        for _ in 0..12 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let live = http.get(format!("{url}/live")).send().await.unwrap();
            assert_eq!(live.status(), 200);
        }
        assert!(server.is_running(), "in use for 1.2 s, may idle for 0.5 s");
        // Requests without the token don't keep it open.
        let wrong = url.replace("/s/", "/s/0");
        for _ in 0..12 {
            if !server.is_running() {
                break; // Windows takes two seconds to refuse a closed port.
            }
            let _ = http.get(&wrong).send().await;
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(!server.is_running());
    }

    #[tokio::test]
    async fn the_page_stops_by_itself_when_unused() {
        let accounts = Arc::new(FakeAccounts {
            applied: Mutex::new(Vec::new()),
        });
        let server = SetupServer::start(
            IpAddr::from([127, 0, 0, 1]),
            PageText::english_for_tests(),
            accounts,
            Duration::from_millis(100),
        )
        .await
        .unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(!server.is_running());
    }
}
