//! A one-time setup page that a phone opens over Wi-Fi to fill in account
//! details for this device.
//!
//! Typing a Trakt Client ID or an OpenSubtitles.com API key with a TV remote is
//! too much. The TV starts a [`SetupServer`] on its LAN address and shows the
//! page's address as a QR code ([`qr_code`]); the phone opens it and types with
//! its own keyboard. The address carries a random one-time token: every other
//! path answers 404, and the server stops when the TV screen closes or after
//! its lifetime.
//!
//! The page is plain HTML forms (no scripts). What the forms do is up to the
//! app's [`SetupHandler`]; all text on the page comes from the app
//! ([`PageText`]), already translated.

mod page;

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tokio::sync::Notify;

pub use page::PageText;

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

/// Trakt as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraktSetup {
    /// No Client ID yet: the page asks for one.
    NeedsClientId,
    /// A Client ID is set: the user enters `user_code` on Trakt's
    /// `verification_url` page, and the device signs in by itself.
    SignIn {
        /// Trakt's page for the code.
        verification_url: String,
        /// The code to enter there.
        user_code: String,
    },
    /// Trakt refused to start a sign-in (for example a wrong Client ID).
    Failed {
        /// Short message for the page.
        message: String,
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
    /// The catalog addon replacing the built-in one.
    Catalog,
}

impl SourceKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Stream => "stream",
            Self::Subtitles => "subtitles",
            Self::Catalog => "catalog",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "stream" => Some(Self::Stream),
            "subtitles" => Some(Self::Subtitles),
            "catalog" => Some(Self::Catalog),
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
    /// The catalog addon address, or `None` for the built-in catalog.
    pub catalog: Option<String>,
}

/// What the page shows, read from the app on every page load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupState {
    /// Sources & addons.
    pub sources: SourcesSetup,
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
    /// Remove an installed addon (for the catalog: back to the built-in one).
    RemoveSource {
        /// Which list.
        kind: SourceKind,
        /// The address as saved.
        url: String,
    },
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
                SourceKind::Catalog => "RemoveSource(catalog)",
            },
            Self::TraktClientId(_) => "TraktClientId",
            Self::OpenSubtitlesApiKey(_) => "OpenSubtitlesApiKey",
            Self::OpenSubtitlesLogin { .. } => "OpenSubtitlesLogin",
        };
        f.write_str(name)
    }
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
    /// The accounts as they are now.
    async fn state(&self) -> SetupState;

    /// Applies a form. `Err` carries a short message the page shows.
    async fn apply(&self, action: SetupAction) -> Result<(), String>;
}

/// The result of the last form, shown once on the next page load.
#[derive(Debug, Clone)]
struct Flash {
    ok: bool,
    message: String,
}

#[derive(Clone)]
struct ServerState {
    token: Arc<str>,
    text: Arc<PageText>,
    handler: Arc<dyn SetupHandler>,
    flash: Arc<Mutex<Option<Flash>>>,
}

/// A running setup page. Stop it with [`SetupServer::stop`]; it also stops by
/// itself after the lifetime given to [`SetupServer::start`].
pub struct SetupServer {
    url: String,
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
    /// serves it until [`Self::stop`] or `lifetime` runs out. Call inside a
    /// Tokio runtime.
    pub async fn start(
        ip: IpAddr,
        text: PageText,
        handler: Arc<dyn SetupHandler>,
        lifetime: Duration,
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
        let state = ServerState {
            token: Arc::from(token.as_str()),
            text: Arc::new(text),
            handler,
            flash: Arc::new(Mutex::new(None)),
        };
        let app = Router::new()
            .route("/s/{token}", get(show_page).post(submit_form))
            .fallback(|| async { StatusCode::NOT_FOUND })
            .layer(DefaultBodyLimit::max(MAX_FORM_BYTES))
            .with_state(state);
        let stop = Arc::new(Notify::new());
        let stop_wait = stop.clone();
        let task = tokio::spawn(async move {
            let shutdown = async move {
                tokio::select! {
                    () = stop_wait.notified() => {}
                    () = tokio::time::sleep(lifetime) => {}
                }
            };
            if let Err(e) = axum::serve(listener, app)
                .with_graceful_shutdown(shutdown)
                .await
            {
                tracing::warn!(error = %e, "phone setup page stopped");
            }
        });
        Ok(Self { url, stop, task })
    }

    /// The page's address (with its one-time token) for the QR code.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Whether the page still answers (false after its lifetime ran out).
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

/// Headers on every page answer: no caching (the page holds the token and
/// account names), no referrer (the Trakt link would otherwise send the token
/// to Trakt), nothing loaded from elsewhere.
fn page_response(status: StatusCode, html: String) -> Response {
    let mut resp = (status, html).into_response();
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'",
        ),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    resp
}

async fn show_page(State(st): State<ServerState>, Path(token): Path<String>) -> Response {
    if !token_matches(&st.token, &token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let flash = st.flash.lock().ok().and_then(|mut f| f.take());
    let state = st.handler.state().await;
    page_response(
        StatusCode::OK,
        page::render(
            &st.text,
            &state,
            flash.as_ref().map(|f| (f.ok, f.message.as_str())),
        ),
    )
}

async fn submit_form(
    State(st): State<ServerState>,
    Path(token): Path<String>,
    body: Bytes,
) -> Response {
    if !token_matches(&st.token, &token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let flash = match SetupAction::from_form(&body) {
        None => Flash {
            ok: false,
            message: st.text.fill_in.clone(),
        },
        Some(action) => {
            tracing::info!(?action, "phone setup form");
            match st.handler.apply(action).await {
                Ok(()) => Flash {
                    ok: true,
                    message: st.text.saved.clone(),
                },
                Err(message) => Flash { ok: false, message },
            }
        }
    };
    if let Ok(mut f) = st.flash.lock() {
        *f = Some(flash);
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
            let has_id = self
                .applied
                .lock()
                .unwrap()
                .iter()
                .any(|a| matches!(a, SetupAction::TraktClientId(_)));
            SetupState {
                sources: SourcesSetup::default(),
                trakt: if has_id {
                    TraktSetup::SignIn {
                        verification_url: "https://trakt.example.test/activate".into(),
                        user_code: "5055CC52".into(),
                    }
                } else {
                    TraktSetup::NeedsClientId
                },
                opensubtitles: OpenSubtitlesSetup {
                    has_api_key: false,
                    signed_in_as: None,
                },
            }
        }

        async fn apply(&self, action: SetupAction) -> Result<(), String> {
            if action == SetupAction::OpenSubtitlesApiKey("bad".into()) {
                return Err("That key didn't work".into());
            }
            self.applied.lock().unwrap().push(action);
            Ok(())
        }
    }

    #[tokio::test]
    async fn the_page_answers_only_with_its_token_and_applies_forms() {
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
        let url = server.url().to_owned();
        assert!(url.starts_with("http://127.0.0.1:"));
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();

        let page = http.get(&url).send().await.unwrap();
        assert_eq!(page.status(), 200);
        assert_eq!(page.headers()["referrer-policy"], "no-referrer");
        let html = page.text().await.unwrap();
        assert!(html.contains("Trakt Client ID"));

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
        assert!(html.contains("https://trakt.example.test/activate"));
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
    async fn the_page_stops_by_itself_after_its_lifetime() {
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
