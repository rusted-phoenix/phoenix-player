//! Account setup from a phone (TVs): a one-time page on the TV's Wi-Fi address
//! where the phone's keyboard fills in Trakt and OpenSubtitles.com
//! (`phoenix-phone-setup`, ADR 0029). The TV shows its address as a QR code.

use super::accounts::{
    current_trakt, opensubtitles_login, opensubtitles_save_api_key, opensubtitles_status,
    trakt_drop_phone_auth, trakt_finish_phone_auth, trakt_phone_authorize_url,
    trakt_save_client_id,
};
use super::app::run;
use anyhow::{anyhow, Result};
use phoenix_phone_setup::{
    OpenSubtitlesSetup, PageText, SetupAction, SetupHandler, SetupServer, SetupState, TraktSetup,
};
use std::net::IpAddr;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

/// How long a page stays open if the TV screen is left open.
const PAGE_LIFETIME: Duration = Duration::from_secs(30 * 60);

static SERVER: StdMutex<Option<SetupServer>> = StdMutex::new(None);

/// Everything the phone page says, translated by the app (`{name}` in
/// `signed_in_as` is replaced by the account name).
#[derive(Debug, Clone)]
pub struct PhoneSetupTextItem {
    pub lang: String,
    pub title: String,
    pub intro: String,
    pub trakt_heading: String,
    pub trakt_client_id_help: String,
    pub trakt_client_id_label: String,
    pub trakt_sign_in_help: String,
    pub trakt_open_sign_in: String,
    pub trakt_code_help: String,
    pub trakt_code_label: String,
    pub trakt_change_client_id: String,
    pub os_heading: String,
    pub os_api_key_help: String,
    pub os_api_key_label: String,
    pub os_username_label: String,
    pub os_password_label: String,
    pub save: String,
    pub sign_in: String,
    pub signed_in_as: String,
    pub saved: String,
    pub fill_in: String,
    pub footer: String,
    /// Shown when Trakt refuses the Client ID.
    pub error_trakt_client_id: String,
    /// Shown when Trakt refuses the code.
    pub error_trakt_code: String,
    /// Shown when OpenSubtitles.com refuses the username or password.
    pub error_os_login: String,
    /// Shown when OpenSubtitles.com refuses the API key.
    pub error_os_api_key: String,
}

/// The running page: its address and the address as a QR code.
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
/// address. Fails without a network.
pub async fn phone_setup_start(text: PhoneSetupTextItem) -> Result<PhoneSetupInfoItem> {
    phone_setup_stop().await?;
    let ip: IpAddr = phoenix_torrent::local_lan_ipv4()
        .ok_or_else(|| anyhow!("no network: connect the TV to Wi-Fi or Ethernet"))?
        .into();
    let errors = Errors {
        trakt_client_id: text.error_trakt_client_id.clone(),
        trakt_code: text.error_trakt_code.clone(),
        os_login: text.error_os_login.clone(),
        os_api_key: text.error_os_api_key.clone(),
    };
    let page = page_text(text);
    let server = run(async move {
        Ok(SetupServer::start(ip, page, Arc::new(AppAccounts { errors }), PAGE_LIFETIME).await?)
    })
    .await?;
    let qr = phoenix_phone_setup::qr_code(server.url())?;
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

/// Whether the page is still open (it closes by itself after 30 minutes).
#[flutter_rust_bridge::frb(sync)]
pub fn phone_setup_running() -> bool {
    SERVER
        .lock()
        .ok()
        .is_some_and(|g| g.as_ref().is_some_and(SetupServer::is_running))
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
        trakt_heading: t.trakt_heading,
        trakt_client_id_help: t.trakt_client_id_help,
        trakt_client_id_label: t.trakt_client_id_label,
        trakt_sign_in_help: t.trakt_sign_in_help,
        trakt_open_sign_in: t.trakt_open_sign_in,
        trakt_code_help: t.trakt_code_help,
        trakt_code_label: t.trakt_code_label,
        trakt_change_client_id: t.trakt_change_client_id,
        os_heading: t.os_heading,
        os_api_key_help: t.os_api_key_help,
        os_api_key_label: t.os_api_key_label,
        os_username_label: t.os_username_label,
        os_password_label: t.os_password_label,
        save: t.save,
        sign_in: t.sign_in,
        signed_in_as: t.signed_in_as,
        saved: t.saved,
        fill_in: t.fill_in,
        footer: t.footer,
    }
}

/// Translated texts for the errors users can fix themselves.
struct Errors {
    trakt_client_id: String,
    trakt_code: String,
    os_login: String,
    os_api_key: String,
}

impl Errors {
    /// A short message for the page: a translated one for known refusals,
    /// otherwise the error's own first line.
    fn message(&self, action: &SetupAction, e: &anyhow::Error) -> String {
        let raw = format!("{e:#}");
        match action {
            SetupAction::TraktClientId(_) | SetupAction::TraktCode(_)
                if raw.contains("invalid_client") =>
            {
                self.trakt_client_id.clone()
            }
            SetupAction::TraktCode(_) if raw.contains("invalid_grant") || raw.contains("400") => {
                self.trakt_code.clone()
            }
            SetupAction::OpenSubtitlesLogin { .. } if raw.contains("401") => self.os_login.clone(),
            SetupAction::OpenSubtitlesLogin { .. } | SetupAction::OpenSubtitlesApiKey(_)
                if raw.contains("403") =>
            {
                self.os_api_key.clone()
            }
            _ => raw.lines().next().unwrap_or_default().to_owned(),
        }
    }
}

struct AppAccounts {
    errors: Errors,
}

#[async_trait::async_trait]
impl SetupHandler for AppAccounts {
    async fn state(&self) -> SetupState {
        let trakt = match current_trakt() {
            None => TraktSetup::NeedsClientId,
            Some(acct) if acct.is_connected().await => TraktSetup::Connected {
                username: acct.username().unwrap_or_default(),
            },
            Some(acct) => match trakt_phone_authorize_url(&acct) {
                Ok(authorize_url) => TraktSetup::SignIn { authorize_url },
                Err(e) => {
                    tracing::warn!(error = %e, "trakt sign-in link for the phone page");
                    TraktSetup::NeedsClientId
                }
            },
        };
        let opensubtitles = match opensubtitles_status().await {
            Ok(s) => OpenSubtitlesSetup {
                has_api_key: s.configured,
                signed_in_as: s.signed_in.then(|| s.username.unwrap_or_default()),
            },
            Err(_) => OpenSubtitlesSetup {
                has_api_key: false,
                signed_in_as: None,
            },
        };
        SetupState {
            trakt,
            opensubtitles,
        }
    }

    async fn apply(&self, action: SetupAction) -> Result<(), String> {
        let result = match action.clone() {
            SetupAction::TraktClientId(id) => trakt_save_client_id(id).await.map(|_| ()),
            SetupAction::TraktCode(code) => trakt_finish_phone_auth(code).await.map(|_| ()),
            SetupAction::OpenSubtitlesApiKey(key) => {
                opensubtitles_save_api_key(key).await.map(|_| ())
            }
            SetupAction::OpenSubtitlesLogin { username, password } => {
                opensubtitles_login(username, password, None)
                    .await
                    .map(|_| ())
            }
        };
        result.map_err(|e| self.errors.message(&action, &e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn errors() -> Errors {
        Errors {
            trakt_client_id: "bad id".into(),
            trakt_code: "bad code".into(),
            os_login: "bad login".into(),
            os_api_key: "bad key".into(),
        }
    }

    #[test]
    fn known_refusals_get_the_translated_message() {
        let e = errors();
        let code = SetupAction::TraktCode("x".into());
        assert_eq!(
            e.message(&code, &anyhow!("HTTP 401: invalid_client")),
            "bad id"
        );
        assert_eq!(
            e.message(&code, &anyhow!("HTTP 400: invalid_grant")),
            "bad code"
        );
        let login = SetupAction::OpenSubtitlesLogin {
            username: "u".into(),
            password: "p".into(),
        };
        assert_eq!(
            e.message(&login, &anyhow!("OpenSubtitles HTTP 401")),
            "bad login"
        );
        assert_eq!(
            e.message(
                &SetupAction::OpenSubtitlesApiKey("k".into()),
                &anyhow!("OpenSubtitles HTTP 403")
            ),
            "bad key"
        );
        assert_eq!(
            e.message(
                &SetupAction::TraktClientId("x".into()),
                &anyhow!("timed out\nmore")
            ),
            "timed out"
        );
    }
}
