//! Setup from a phone (TVs): a one-time page on the TV's Wi-Fi address where
//! the phone's keyboard fills in sources, TMDB, Trakt and OpenSubtitles.com
//! (`phoenix-phone-setup`). The TV shows its address as a QR code and follows
//! what the phone does with [`phone_setup_status`].

use super::accounts::{
    current_trakt, opensubtitles_account, opensubtitles_login, opensubtitles_save_api_key,
    trakt_drop_phone_auth, trakt_phone_code, trakt_phone_sign_in, trakt_save_client_id,
    PhoneTraktSignIn,
};
use super::app::run;
use super::catalog::{drop_tmdb_own_token, has_tmdb_own_token, use_tmdb_own_token, TmdbTokenCheck};
use super::sources::{add_addon_by_url, import_sources_json, remove_source};
use anyhow::{anyhow, Result};
use phoenix_phone_setup::{
    OpenSubtitlesSetup, PageText, SetupAction, SetupCard, SetupHandler, SetupServer, SetupState,
    SourcesSetup, TmdbSetup, TmdbStatus, TraktGuideText, TraktSetup,
};
use phoenix_store::{AppStore, MetadataSource};
use std::net::IpAddr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

/// How long a page stays open without a phone using it.
const PAGE_IDLE: Duration = Duration::from_secs(30 * 60);

static SERVER: StdMutex<Option<SetupServer>> = StdMutex::new(None);

/// Bumped when the phone page changes the settings (sources, metadata source).
static SETTINGS_REVISION: AtomicU32 = AtomicU32::new(0);
/// Bumped when the phone page changes an account or Trakt approves one.
static ACCOUNTS_REVISION: AtomicU32 = AtomicU32::new(0);
/// The last thing the phone set up while the page is open.
static LAST_SET: StdMutex<Option<SetupCard>> = StdMutex::new(None);

fn set_last(card: Option<SetupCard>) {
    if let Ok(mut last) = LAST_SET.lock() {
        *last = card;
    }
}

/// Tells the TV screen what `action` changed.
fn note_change(action: &SetupAction) {
    let (revision, last) = match action {
        SetupAction::AddAddon(_) | SetupAction::ImportSources(_) => {
            (&SETTINGS_REVISION, Some(SetupCard::Sources))
        }
        SetupAction::TmdbToken(_) => (&SETTINGS_REVISION, Some(SetupCard::Tmdb)),
        SetupAction::RemoveSource { .. } | SetupAction::RemoveTmdbToken => {
            (&SETTINGS_REVISION, None)
        }
        // A Client ID is only half of it: the approval counts.
        SetupAction::TraktClientId(_) => (&ACCOUNTS_REVISION, None),
        SetupAction::OpenSubtitlesApiKey(_) | SetupAction::OpenSubtitlesLogin { .. } => {
            (&ACCOUNTS_REVISION, Some(SetupCard::OpenSubtitles))
        }
    };
    set_last(last);
    revision.fetch_add(1, Ordering::Relaxed);
}

/// Trakt approved the phone page's sign-in.
pub(crate) fn trakt_approved() {
    set_last(Some(SetupCard::Trakt));
    ACCOUNTS_REVISION.fetch_add(1, Ordering::Relaxed);
}

/// The things the phone page sets up, one card each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneSetupCard {
    /// Sources & addons.
    Sources,
    /// The user's TMDB token.
    Tmdb,
    /// Trakt.
    Trakt,
    /// OpenSubtitles.com.
    OpenSubtitles,
}

impl From<PhoneSetupCard> for SetupCard {
    fn from(card: PhoneSetupCard) -> Self {
        match card {
            PhoneSetupCard::Sources => Self::Sources,
            PhoneSetupCard::Tmdb => Self::Tmdb,
            PhoneSetupCard::Trakt => Self::Trakt,
            PhoneSetupCard::OpenSubtitles => Self::OpenSubtitles,
        }
    }
}

impl From<SetupCard> for PhoneSetupCard {
    fn from(card: SetupCard) -> Self {
        match card {
            SetupCard::Sources => Self::Sources,
            SetupCard::Tmdb => Self::Tmdb,
            SetupCard::Trakt => Self::Trakt,
            SetupCard::OpenSubtitles => Self::OpenSubtitles,
        }
    }
}

/// The steps to an own Trakt app, as in the app's Settings (see
/// `phoenix_phone_setup::TraktGuideText`).
#[derive(Debug, Clone)]
pub struct PhoneSetupTraktGuideItem {
    pub intro: String,
    pub account: String,
    pub open: String,
    pub create: String,
    pub redirects: String,
    pub copy: String,
    pub copied: String,
    pub client_id: String,
    pub reuse: String,
    pub unused: String,
    pub redirect_uris: Vec<String>,
}

impl From<PhoneSetupTraktGuideItem> for TraktGuideText {
    fn from(t: PhoneSetupTraktGuideItem) -> Self {
        Self {
            intro: t.intro,
            account: t.account,
            open: t.open,
            create: t.create,
            redirects: t.redirects,
            copy: t.copy,
            copied: t.copied,
            client_id: t.client_id,
            reuse: t.reuse,
            unused: t.unused,
            redirect_uris: t.redirect_uris,
        }
    }
}

/// Everything the phone page says, translated by the app (`{name}` in
/// `signed_in_as` and `trakt_connected_as` is replaced by the account name).
#[derive(Debug, Clone)]
pub struct PhoneSetupTextItem {
    pub lang: String,
    pub title: String,
    pub intro: String,
    pub connected: String,
    pub closed: String,
    pub unreachable: String,
    pub busy: String,
    pub reload_help: String,
    pub optional: String,
    pub not_set_up: String,
    pub sources_heading: String,
    pub add_addon_help: String,
    pub add_addon_label: String,
    pub add: String,
    pub import_help: String,
    pub import_label: String,
    pub import: String,
    pub installed: String,
    pub stream_label: String,
    pub subtitles_label: String,
    pub no_stream: String,
    pub remove: String,
    pub tmdb_heading: String,
    pub tmdb_help: String,
    pub tmdb_open: String,
    pub tmdb_token_label: String,
    pub tmdb_token_name: String,
    pub tmdb_save: String,
    pub tmdb_remove: String,
    pub tmdb_built_in: String,
    pub tmdb_own_token: String,
    pub tmdb_cinemeta: String,
    pub tmdb_refused: String,
    pub trakt_heading: String,
    pub trakt_guide: PhoneSetupTraktGuideItem,
    pub trakt_starting: String,
    pub trakt_waiting: String,
    pub trakt_open_sign_in: String,
    pub trakt_code_help: String,
    pub trakt_after_help: String,
    pub trakt_finished: String,
    pub trakt_connected_help: String,
    pub trakt_change_client_id: String,
    pub trakt_connected_as: String,
    pub os_heading: String,
    pub os_api_key_help: String,
    pub os_api_key_label: String,
    pub os_username_label: String,
    pub os_password_label: String,
    pub os_ready: String,
    pub save: String,
    pub sign_in: String,
    pub signed_in_as: String,
    pub saved: String,
    pub fill_in: String,
    pub footer: String,
    /// Shown when TMDB accepts the token.
    pub tmdb_accepted: String,
    /// Shown when the token was saved but TMDB couldn't be asked.
    pub tmdb_unchecked: String,
    /// Shown when TMDB refuses the token.
    pub error_tmdb_token: String,
    /// Shown when Trakt refuses the Client ID.
    pub error_trakt_client_id: String,
    /// Shown when OpenSubtitles.com refuses the username or password.
    pub error_os_login: String,
    /// Shown when OpenSubtitles.com refuses the API key.
    pub error_os_api_key: String,
    /// Shown when an addon address has no manifest (HTTP 404).
    pub error_no_manifest: String,
    /// Shown when an addon address isn't one or doesn't answer.
    pub error_addon_address: String,
    /// Shown when an addon only has a catalog.
    pub error_catalog_addon: String,
    /// Shown when Trakt or OpenSubtitles.com can't be reached.
    pub error_offline: String,
}

/// The running page: its address and a QR code for it.
#[derive(Debug, Clone)]
pub struct PhoneSetupInfoItem {
    /// `http://<lan-ip>:<port>/s/<token>`.
    pub url: String,
    /// QR modules per side.
    pub qr_size: u32,
    /// Row by row, `qr_size * qr_size` entries; true = dark.
    pub qr_dark: Vec<bool>,
}

/// Opens the phone setup page (closing an earlier one) on this device's LAN
/// address; the QR code opens it at `card`. Fails without a network.
pub async fn phone_setup_start(
    text: PhoneSetupTextItem,
    card: Option<PhoneSetupCard>,
) -> Result<PhoneSetupInfoItem> {
    phone_setup_stop().await?;
    let ip: IpAddr = phoenix_torrent::local_lan_ipv4()
        .ok_or_else(|| anyhow!("no network: connect the TV to Wi-Fi or Ethernet"))?
        .into();
    let messages = Messages {
        tmdb_accepted: text.tmdb_accepted.clone(),
        tmdb_unchecked: text.tmdb_unchecked.clone(),
        tmdb_token: text.error_tmdb_token.clone(),
        trakt_client_id: text.error_trakt_client_id.clone(),
        os_login: text.error_os_login.clone(),
        os_api_key: text.error_os_api_key.clone(),
        no_manifest: text.error_no_manifest.clone(),
        addon_address: text.error_addon_address.clone(),
        catalog_addon: text.error_catalog_addon.clone(),
        offline: text.error_offline.clone(),
    };
    let page = page_text(text);
    set_last(None);
    let server = run(async move {
        Ok(SetupServer::start(ip, page, Arc::new(TvSetup { messages }), PAGE_IDLE).await?)
    })
    .await?;
    let address = match card {
        Some(card) => server.url_for(card.into()),
        None => server.url().to_owned(),
    };
    let qr = phoenix_phone_setup::qr_code(&address)?;
    let info = PhoneSetupInfoItem {
        url: server.url().to_owned(),
        qr_size: qr.size,
        qr_dark: qr.dark,
    };
    *SERVER
        .lock()
        .map_err(|_| anyhow!("phone setup lock poisoned"))? = Some(server);
    Ok(info)
}

/// The Trakt code waiting for approval, shown on the TV too.
#[derive(Debug, Clone)]
pub struct PhoneSetupTraktCodeItem {
    /// The code, already filled in behind the phone page's button.
    pub user_code: String,
    /// Trakt's page for it (`https://trakt.tv/activate`).
    pub verification_url: String,
}

/// What the phone did so far. Cheap (nothing is asked over the network), so the
/// TV screen reads it every second.
#[derive(Debug, Clone)]
pub struct PhoneSetupStatusItem {
    /// The page is still open (it closes by itself after 30 minutes without use).
    pub running: bool,
    /// A phone has opened it.
    pub phone_opened: bool,
    /// Changes when the phone changed the settings: reload them.
    pub settings_revision: u32,
    /// Changes when an account changed: read the accounts again.
    pub accounts_revision: u32,
    /// The last thing the phone set up.
    pub last_set: Option<PhoneSetupCard>,
    /// The Trakt code while it waits for the user's approval.
    pub trakt_code: Option<PhoneSetupTraktCodeItem>,
}

/// See [`PhoneSetupStatusItem`].
#[flutter_rust_bridge::frb(sync)]
pub fn phone_setup_status() -> PhoneSetupStatusItem {
    let (running, phone_opened) = SERVER
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|s| (s.is_running(), s.opened())))
        .unwrap_or_default();
    PhoneSetupStatusItem {
        running,
        phone_opened,
        settings_revision: SETTINGS_REVISION.load(Ordering::Relaxed),
        accounts_revision: ACCOUNTS_REVISION.load(Ordering::Relaxed),
        last_set: LAST_SET.lock().ok().and_then(|l| *l).map(Into::into),
        trakt_code: trakt_phone_code().map(|a| PhoneSetupTraktCodeItem {
            user_code: a.user_code,
            verification_url: a.verification_url,
        }),
    }
}

/// Closes the phone setup page and drops a pending phone Trakt sign-in.
pub async fn phone_setup_stop() -> Result<()> {
    let server = SERVER
        .lock()
        .map_err(|_| anyhow!("phone setup lock poisoned"))?
        .take();
    if let Some(server) = server {
        run(async move {
            server.stop().await;
            Ok(())
        })
        .await?;
    }
    trakt_drop_phone_auth();
    Ok(())
}

fn page_text(t: PhoneSetupTextItem) -> PageText {
    PageText {
        lang: t.lang,
        title: t.title,
        intro: t.intro,
        connected: t.connected,
        closed: t.closed,
        unreachable: t.unreachable,
        busy: t.busy,
        reload_help: t.reload_help,
        optional: t.optional,
        not_set_up: t.not_set_up,
        sources_heading: t.sources_heading,
        add_addon_help: t.add_addon_help,
        add_addon_label: t.add_addon_label,
        add: t.add,
        import_help: t.import_help,
        import_label: t.import_label,
        import: t.import,
        installed: t.installed,
        stream_label: t.stream_label,
        subtitles_label: t.subtitles_label,
        no_stream: t.no_stream,
        remove: t.remove,
        tmdb_heading: t.tmdb_heading,
        tmdb_help: t.tmdb_help,
        tmdb_open: t.tmdb_open,
        tmdb_token_label: t.tmdb_token_label,
        tmdb_token_name: t.tmdb_token_name,
        tmdb_save: t.tmdb_save,
        tmdb_remove: t.tmdb_remove,
        tmdb_built_in: t.tmdb_built_in,
        tmdb_own_token: t.tmdb_own_token,
        tmdb_cinemeta: t.tmdb_cinemeta,
        tmdb_refused: t.tmdb_refused,
        trakt_heading: t.trakt_heading,
        trakt_guide: t.trakt_guide.into(),
        trakt_starting: t.trakt_starting,
        trakt_waiting: t.trakt_waiting,
        trakt_open_sign_in: t.trakt_open_sign_in,
        trakt_code_help: t.trakt_code_help,
        trakt_after_help: t.trakt_after_help,
        trakt_finished: t.trakt_finished,
        trakt_connected_help: t.trakt_connected_help,
        trakt_change_client_id: t.trakt_change_client_id,
        trakt_connected_as: t.trakt_connected_as,
        os_heading: t.os_heading,
        os_api_key_help: t.os_api_key_help,
        os_api_key_label: t.os_api_key_label,
        os_username_label: t.os_username_label,
        os_password_label: t.os_password_label,
        os_ready: t.os_ready,
        save: t.save,
        sign_in: t.sign_in,
        signed_in_as: t.signed_in_as,
        saved: t.saved,
        fill_in: t.fill_in,
        footer: t.footer,
    }
}

/// Translated results of the forms, for the ones users can act on.
struct Messages {
    tmdb_accepted: String,
    tmdb_unchecked: String,
    tmdb_token: String,
    trakt_client_id: String,
    os_login: String,
    os_api_key: String,
    no_manifest: String,
    addon_address: String,
    catalog_addon: String,
    offline: String,
}

impl Messages {
    /// A short error for the page: a translated one for known refusals,
    /// otherwise the error's own first line.
    fn error(&self, action: &SetupAction, e: &anyhow::Error) -> String {
        let raw = format!("{e:#}");
        match action {
            SetupAction::TraktClientId(_) if raw.contains("invalid_client") => {
                self.trakt_client_id.clone()
            }
            SetupAction::AddAddon(_) | SetupAction::ImportSources(_)
                if raw.contains("404 Not Found") =>
            {
                self.no_manifest.clone()
            }
            SetupAction::OpenSubtitlesLogin { .. } if raw.contains("401") => self.os_login.clone(),
            SetupAction::OpenSubtitlesLogin { .. } | SetupAction::OpenSubtitlesApiKey(_)
                if raw.contains("403") =>
            {
                self.os_api_key.clone()
            }
            SetupAction::AddAddon(_) if raw.contains("catalog-only addon") => {
                self.catalog_addon.clone()
            }
            SetupAction::AddAddon(_) | SetupAction::ImportSources(_)
                if raw.contains("invalid addon URL") || raw.contains("network error") =>
            {
                self.addon_address.clone()
            }
            _ => self.other(&raw),
        }
    }

    /// Any other failure: no connection, or the first line of what it says.
    fn other(&self, raw: &str) -> String {
        if raw.contains("network error") {
            self.offline.clone()
        } else {
            raw.lines().next().unwrap_or_default().to_owned()
        }
    }

    /// No sign-in could be started: Trakt refused the Client ID, or something
    /// that has nothing to do with it (no connection).
    fn trakt_start(&self, raw: &str) -> TraktSetup {
        let refused = ["invalid_client", "HTTP 401", "HTTP 403"]
            .iter()
            .any(|m| raw.contains(m));
        let message = if refused {
            self.trakt_client_id.clone()
        } else {
            self.other(raw)
        };
        TraktSetup::Failed { message, refused }
    }
}

/// Where titles come from, as the phone page says it.
fn tmdb_status(source: MetadataSource, built_in: bool, own: bool, refused: bool) -> TmdbStatus {
    let (token, status) = match source {
        MetadataSource::Tmdb => (built_in, TmdbStatus::BuiltInToken),
        MetadataSource::TmdbOwnToken => (own, TmdbStatus::OwnToken),
        MetadataSource::Cinemeta => (false, TmdbStatus::Cinemeta),
    };
    match (token, refused) {
        (false, _) => TmdbStatus::Cinemeta,
        (true, true) => TmdbStatus::Refused,
        (true, false) => status,
    }
}

/// The app behind the phone page.
struct TvSetup {
    messages: Messages,
}

#[async_trait::async_trait]
impl SetupHandler for TvSetup {
    async fn state(&self) -> SetupState {
        let trakt = match current_trakt() {
            None => TraktSetup::NeedsClientId,
            Some(acct) if acct.is_connected().await => TraktSetup::Connected {
                username: acct.username().unwrap_or_default(),
            },
            Some(acct) => match trakt_phone_sign_in(acct).await {
                Ok(PhoneTraktSignIn::Starting) => TraktSetup::Starting,
                Ok(PhoneTraktSignIn::Code(auth)) => TraktSetup::SignIn {
                    verification_url: auth.verification_url,
                    user_code: auth.user_code,
                },
                Ok(PhoneTraktSignIn::Failed(e)) => self.messages.trakt_start(&e),
                Err(e) => self.messages.trakt_start(&format!("{e:#}")),
            },
        };
        let (has_api_key, signed_in_as) = opensubtitles_account();
        let has_own_token = has_tmdb_own_token().unwrap_or(false);
        let (sources, status) = super::app::state()
            .map(|st| {
                let s = st.store.load_settings();
                let status = tmdb_status(
                    s.metadata_source,
                    super::catalog::tmdb_built_in(),
                    has_own_token,
                    st.catalog.tmdb_rejected(),
                );
                let sources = SourcesSetup {
                    stream: s.stream_addons,
                    subtitles: s.subtitle_addons,
                };
                (sources, status)
            })
            .unwrap_or((SourcesSetup::default(), TmdbStatus::Cinemeta));
        SetupState {
            sources,
            tmdb: TmdbSetup {
                status,
                has_own_token,
            },
            trakt,
            opensubtitles: OpenSubtitlesSetup {
                has_api_key,
                signed_in_as,
            },
        }
    }

    async fn apply(&self, action: SetupAction) -> Result<Option<String>, String> {
        let m = &self.messages;
        // `Some`: a message of its own instead of "Saved"; none after removing
        // something, which the card shows by itself.
        let removed = || Some(String::new());
        let result = match action.clone() {
            SetupAction::AddAddon(url) => add_addon_by_url(url).await.map(|()| None),
            SetupAction::ImportSources(input) => import_sources_json(input).await.map(|_| None),
            SetupAction::RemoveSource { kind, url } => {
                remove_source(kind, &url).map(|()| removed())
            }
            SetupAction::TmdbToken(token) => match use_tmdb_own_token(token).await {
                Ok(TmdbTokenCheck::Accepted) => Ok(Some(m.tmdb_accepted.clone())),
                Ok(TmdbTokenCheck::Unchecked) => Ok(Some(m.tmdb_unchecked.clone())),
                Ok(TmdbTokenCheck::Rejected) => return Err(m.tmdb_token.clone()),
                Err(e) => Err(e),
            },
            SetupAction::RemoveTmdbToken => drop_tmdb_own_token().map(|()| removed()),
            SetupAction::TraktClientId(id) => trakt_save_client_id(id).await.map(|_| None),
            SetupAction::OpenSubtitlesApiKey(key) => {
                opensubtitles_save_api_key(key).await.map(|_| None)
            }
            SetupAction::OpenSubtitlesLogin { username, password } => {
                opensubtitles_login(username, password, None)
                    .await
                    .map(|_| None)
            }
        };
        match result {
            Ok(message) => {
                note_change(&action);
                Ok(message)
            }
            Err(e) => Err(m.error(&action, &e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guide_shows_the_redirect_uris_the_sign_in_uses() {
        let guide =
            include_str!("../../../lib/features/accounts/presentation/trakt_app_guide.dart");
        for uri in [
            phoenix_trakt::DESKTOP_REDIRECT_URI,
            phoenix_trakt::MOBILE_REDIRECT_URI,
        ] {
            assert!(guide.contains(&format!("'{uri}'")), "{uri}");
        }
    }

    fn messages() -> Messages {
        Messages {
            tmdb_accepted: "token ok".into(),
            tmdb_unchecked: "token saved".into(),
            tmdb_token: "bad token".into(),
            trakt_client_id: "bad id".into(),
            os_login: "bad login".into(),
            os_api_key: "bad key".into(),
            no_manifest: "no manifest".into(),
            addon_address: "bad address".into(),
            catalog_addon: "only a catalog".into(),
            offline: "offline".into(),
        }
    }

    #[test]
    fn known_refusals_get_the_translated_message() {
        let e = messages();
        assert_eq!(
            e.error(
                &SetupAction::AddAddon("a.example.test".into()),
                &anyhow!("sources network error: HTTP 404 Not Found")
            ),
            "no manifest"
        );
        assert_eq!(
            e.error(
                &SetupAction::TraktClientId("x".into()),
                &anyhow!("HTTP 401: invalid_client")
            ),
            "bad id"
        );
        // Only a refusal asks for another Client ID.
        for (raw, expected, is_refusal) in [
            ("Trakt returned HTTP 403: nope", "bad id", true),
            ("network down\nmore", "network down", false),
            (
                "Trakt network error: error sending request",
                "offline",
                false,
            ),
        ] {
            let TraktSetup::Failed { message, refused } = e.trakt_start(raw) else {
                panic!("{raw}");
            };
            assert_eq!((message.as_str(), refused), (expected, is_refusal), "{raw}");
        }
        for (raw, expected) in [
            ("invalid source query: invalid addon URL: x", "bad address"),
            (
                "sources network error: error sending request for url (http://a.example.test/)",
                "bad address",
            ),
            ("catalog-only addon: metadata comes from", "only a catalog"),
        ] {
            let add = SetupAction::AddAddon("a.example.test".into());
            assert_eq!(e.error(&add, &anyhow!(raw)), expected);
        }
        let login = SetupAction::OpenSubtitlesLogin {
            username: "u".into(),
            password: "p".into(),
        };
        assert_eq!(
            e.error(&login, &anyhow!("OpenSubtitles HTTP 401")),
            "bad login"
        );
        assert_eq!(
            e.error(
                &SetupAction::OpenSubtitlesApiKey("k".into()),
                &anyhow!("OpenSubtitles HTTP 403")
            ),
            "bad key"
        );
        assert_eq!(
            e.error(
                &SetupAction::TraktClientId("x".into()),
                &anyhow!("timed out\nmore")
            ),
            "timed out"
        );
    }

    #[test]
    fn the_page_says_where_titles_really_come_from() {
        use MetadataSource::{Cinemeta, Tmdb, TmdbOwnToken};
        for (source, built_in, own, refused, expected) in [
            (Tmdb, true, false, false, TmdbStatus::BuiltInToken),
            (Tmdb, true, true, false, TmdbStatus::BuiltInToken),
            (Tmdb, true, false, true, TmdbStatus::Refused),
            (Tmdb, false, false, false, TmdbStatus::Cinemeta),
            (TmdbOwnToken, true, true, false, TmdbStatus::OwnToken),
            (TmdbOwnToken, true, true, true, TmdbStatus::Refused),
            (TmdbOwnToken, true, false, false, TmdbStatus::Cinemeta),
            (Cinemeta, true, true, false, TmdbStatus::Cinemeta),
        ] {
            assert_eq!(
                tmdb_status(source, built_in, own, refused),
                expected,
                "{source:?} {built_in} {own} {refused}"
            );
        }
    }

    #[test]
    fn the_tv_hears_about_every_change() {
        let read = || {
            let s = phone_setup_status();
            (s.settings_revision, s.accounts_revision, s.last_set)
        };
        let (settings, accounts, _) = read();
        note_change(&SetupAction::TmdbToken("t".into()));
        assert_eq!(
            read(),
            (settings + 1, accounts, Some(PhoneSetupCard::Tmdb)),
            "the metadata source changed"
        );
        note_change(&SetupAction::RemoveTmdbToken);
        assert_eq!(read(), (settings + 2, accounts, None));
        note_change(&SetupAction::TraktClientId("id".into()));
        assert_eq!(read(), (settings + 2, accounts + 1, None));
        trakt_approved();
        assert_eq!(
            read(),
            (settings + 2, accounts + 2, Some(PhoneSetupCard::Trakt))
        );
    }
}
