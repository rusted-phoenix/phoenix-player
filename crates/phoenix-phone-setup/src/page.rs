//! The setup page's HTML: one card per thing to set up.

use std::hash::{DefaultHasher, Hash, Hasher};

use crate::{
    Note, OpenSubtitlesSetup, SetupCard, SetupState, SourceKind, SourcesSetup, TmdbSetup,
    TmdbStatus, TraktSetup,
};

/// TMDB's page with the API Read Access Token.
const TMDB_TOKEN_PAGE: &str = "https://www.themoviedb.org/settings/api";

/// Trakt's page with the apps of whoever is signed in there.
const TRAKT_APPS_PAGE: &str = "https://developer.trakt.tv/apps";

/// Keeps the page in step with the TV (served as its own file, see the CSP).
pub(crate) const SCRIPT: &str = include_str!("page.js");

const STYLE: &str = include_str!("page.css");

/// How to make one's own Trakt app: the same steps as in the app's Settings.
#[derive(Debug, Clone, Default)]
pub struct TraktGuideText {
    /// Why it is needed.
    pub intro: String,
    /// Step 1: sign in to Trakt and connect GitHub.
    pub account: String,
    /// The link that opens Trakt's page.
    pub open: String,
    /// Step 2: create the app.
    pub create: String,
    /// Step 3: where [`Self::redirect_uris`] go.
    pub redirects: String,
    /// The button that copies them.
    pub copy: String,
    /// On that button once they are copied.
    pub copied: String,
    /// Step 4: paste the Client ID (field label).
    pub client_id: String,
    /// One app does for every device.
    pub reuse: String,
    /// Trakt deletes apps nobody uses.
    pub unused: String,
    /// The addresses Trakt may send a sign-in back to, one per line.
    pub redirect_uris: Vec<String>,
}

/// Every text the page shows, already translated by the app.
#[derive(Debug, Clone, Default)]
pub struct PageText {
    /// HTML `lang` code (`en`, `de`, …).
    pub lang: String,
    /// Page title.
    pub title: String,
    /// One line under the title.
    pub intro: String,
    /// The page is in touch with the TV.
    pub connected: String,
    /// The TV's setup screen was closed.
    pub closed: String,
    /// A form didn't reach the TV.
    pub unreachable: String,
    /// On a button while the TV checks what was sent ("Checking…").
    pub busy: String,
    /// Shown in browsers without scripts: reload to see changes.
    pub reload_help: String,
    /// Status of something that can stay as it is ("Optional").
    pub optional: String,
    /// Status of something not set up yet.
    pub not_set_up: String,
    /// "Sources & addons" heading.
    pub sources_heading: String,
    /// How to add one addon (paste its address).
    pub add_addon_help: String,
    /// "Addon address" field label.
    pub add_addon_label: String,
    /// "Add" button.
    pub add: String,
    /// What an import takes (pasted JSON or a bundle address).
    pub import_help: String,
    /// "JSON or bundle address" field label.
    pub import_label: String,
    /// "Import" button.
    pub import: String,
    /// "Installed" (the sources status, with their number).
    pub installed: String,
    /// "Streams" list label.
    pub stream_label: String,
    /// "Subtitles" list label.
    pub subtitles_label: String,
    /// Shown when no stream addon is installed.
    pub no_stream: String,
    /// "Remove" button.
    pub remove: String,
    /// "TMDB" heading.
    pub tmdb_heading: String,
    /// Step 1: where the token is and which one to copy.
    pub tmdb_help: String,
    /// The link that opens TMDB's page with the token.
    pub tmdb_open: String,
    /// Step 2: paste it (field label).
    pub tmdb_token_label: String,
    /// The token's name at TMDB (inside the empty field).
    pub tmdb_token_name: String,
    /// The button that checks, saves and uses the token.
    pub tmdb_save: String,
    /// "Remove token" button.
    pub tmdb_remove: String,
    /// Status: titles come from TMDB with the app's own token.
    pub tmdb_built_in: String,
    /// Status: titles come from TMDB with the user's token.
    pub tmdb_own_token: String,
    /// Status: titles come from Cinemeta.
    pub tmdb_cinemeta: String,
    /// Status: TMDB refused the token.
    pub tmdb_refused: String,
    /// "Trakt" heading.
    pub trakt_heading: String,
    /// Where to get a Client ID, with its field in the last step.
    pub trakt_guide: TraktGuideText,
    /// Status while Trakt is asked for a code.
    pub trakt_starting: String,
    /// Status while the code waits for the user.
    pub trakt_waiting: String,
    /// The link that opens Trakt's page with the code filled in.
    pub trakt_open_sign_in: String,
    /// Above the code: it is filled in already; if Trakt asks, it is this one.
    pub trakt_code_help: String,
    /// What happens after the approval.
    pub trakt_after_help: String,
    /// Shown when the approval arrives.
    pub trakt_finished: String,
    /// In the card of a connected account: what it does, where to disconnect.
    pub trakt_connected_help: String,
    /// "Use a different Client ID" (folded section).
    pub trakt_change_client_id: String,
    /// "Connected as {name}" (`{name}` is replaced).
    pub trakt_connected_as: String,
    /// "OpenSubtitles.com" heading.
    pub os_heading: String,
    /// What the API key is for and where to get one.
    pub os_api_key_help: String,
    /// "API key" field label.
    pub os_api_key_label: String,
    /// "Username" field label.
    pub os_username_label: String,
    /// "Password" field label.
    pub os_password_label: String,
    /// Status: an API key is there, nobody is signed in.
    pub os_ready: String,
    /// "Save" button.
    pub save: String,
    /// "Sign in" button.
    pub sign_in: String,
    /// "Signed in as {name}" (`{name}` is replaced).
    pub signed_in_as: String,
    /// Shown after a form worked.
    pub saved: String,
    /// Shown when a form was sent empty.
    pub fill_in: String,
    /// Small print at the bottom (the page closes with the TV screen).
    pub footer: String,
}

/// Escapes text for HTML content and attribute values.
pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// `https://trakt.tv/activate` → `trakt.tv/activate`.
fn short_url(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.strip_suffix('/').unwrap_or(rest)
}

/// Trakt's activation page with the code filled in
/// (`https://trakt.tv/activate/5055CC52`); the plain page for a code that
/// could be anything but letters and digits.
fn activation_link(verification_url: &str, user_code: &str) -> String {
    let page = verification_url.trim_end_matches('/');
    if user_code.is_empty()
        || page.contains(['?', '#'])
        || !user_code.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return verification_url.to_owned();
    }
    format!("{page}/{user_code}")
}

fn named(text: &str, name: &str) -> String {
    text.replace("{name}", name)
}

/// One card, ready to be written into the page or sent to its script.
pub(crate) struct Card {
    pub id: &'static str,
    /// Changes with anything the card shows (not with what is open or noted).
    pub hash: String,
    /// Nothing left to do here: the card is folded and has a check mark.
    done: bool,
    /// The status says what went wrong (shown in red).
    failed: bool,
    /// Said by the script when the card becomes done while the page is open.
    finished: Option<String>,
    /// Heading, status and body.
    summary: String,
    body: String,
}

impl Card {
    fn new(card: SetupCard, title: &str, status: &str, done: bool, body: String) -> Self {
        let summary = format!(
            r#"<summary><span class="mark"></span><span class="name"><b>{}</b><span>{}</span></span></summary>"#,
            escape(title),
            escape(status)
        );
        let mut h = DefaultHasher::new();
        (&summary, &body, done).hash(&mut h);
        Self {
            id: card.id(),
            hash: format!("{:x}", h.finish()),
            done,
            failed: false,
            finished: None,
            summary,
            body,
        }
    }

    /// The card's HTML, with the result of a form if there is one.
    pub(crate) fn html(&self, open: bool, note: Option<&Note>) -> String {
        let finished = self
            .finished
            .as_deref()
            .map(|f| format!(r#" data-finished="{}""#, escape(f)))
            .unwrap_or_default();
        let (class, message) =
            note.map_or(("note", String::new()), |n| (n.class(), escape(&n.message)));
        format!(
            r#"<section class="card" id="{id}" data-hash="{hash}" data-done="{done}"{failed}{finished}><details class="fold"{open}>{summary}<div class="body">{body}</div></details><p class="{class}" role="status">{message}</p></section>"#,
            id = self.id,
            hash = self.hash,
            done = u8::from(self.done),
            failed = if self.failed {
                r#" data-failed="1""#
            } else {
                ""
            },
            open = if open { " open" } else { "" },
            summary = self.summary,
            body = self.body,
        )
    }
}

fn soft(text: &str) -> String {
    format!(r#"<p class="soft">{}</p>"#, escape(text))
}

/// A link to another site's page: opens beside this one, and never says where
/// it was opened from (the address holds the token). `main`: the card's main
/// button (white); one per card.
fn link_button(url: &str, label: &str, main: bool) -> String {
    format!(
        r#"<a class="button{}" href="{}" target="_blank" rel="noreferrer noopener">{}</a>"#,
        if main { " main" } else { "" },
        escape(url),
        escape(label)
    )
}

/// One field and its button, posting `action`.
struct Form<'a> {
    action: &'a str,
    label: &'a str,
    placeholder: &'a str,
    button: &'a str,
    /// The card's main button (white); one per card.
    main: bool,
}

impl Form<'_> {
    fn html(&self) -> String {
        format!(
            r#"<form method="post"><input type="hidden" name="action" value="{action}"><label>{label}<input name="value" type="text" placeholder="{placeholder}" autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" required></label><button{main}>{button}</button></form>"#,
            action = self.action,
            label = escape(self.label),
            placeholder = escape(self.placeholder),
            main = if self.main { r#" class="main""# } else { "" },
            button = escape(self.button),
        )
    }
}

/// An addon address as listed: host and path, without the scheme and
/// `/manifest.json` (configured addresses can be long).
fn addon_label(url: &str) -> &str {
    let rest = short_url(url);
    rest.strip_suffix("/manifest.json").unwrap_or(rest)
}

/// One installed addon with its Remove button.
fn installed_row(text: &PageText, kind: SourceKind, url: &str) -> String {
    format!(
        r#"<form method="post" class="row"><input type="hidden" name="action" value="remove_source"><input type="hidden" name="kind" value="{kind}"><input type="hidden" name="value" value="{url}"><span>{label}</span><button>{remove}</button></form>"#,
        kind = kind.as_str(),
        url = escape(url),
        label = escape(addon_label(url)),
        remove = escape(&text.remove),
    )
}

/// Add one addon, import a bundle, and the installed addons with Remove.
fn sources_card(text: &PageText, sources: &SourcesSetup) -> Card {
    let mut body = soft(&text.add_addon_help);
    // Text, not `url`: a bare `host/path` is fine (the app adds https://).
    body.push_str(
        &Form {
            action: "add_addon",
            label: &text.add_addon_label,
            placeholder: "",
            button: &text.add,
            main: true,
        }
        .html(),
    );
    body.push_str(&format!(
        r#"<details class="more"><summary>{summary}</summary>{help}<form method="post"><input type="hidden" name="action" value="import_sources"><label>{label}<textarea name="value" rows="5" autocapitalize="off" autocorrect="off" spellcheck="false" required></textarea></label><button>{button}</button></form></details>"#,
        summary = escape(&text.import),
        help = soft(&text.import_help),
        label = escape(&text.import_label),
        button = escape(&text.import),
    ));
    for (label, kind, urls) in [
        (&text.stream_label, SourceKind::Stream, &sources.stream),
        (
            &text.subtitles_label,
            SourceKind::Subtitles,
            &sources.subtitles,
        ),
    ] {
        if urls.is_empty() {
            continue;
        }
        body.push_str(&format!("<h3>{}</h3>", escape(label)));
        for url in urls {
            body.push_str(&installed_row(text, kind, url));
        }
    }
    // Without a stream addon nothing plays: say so instead of a count.
    let done = !sources.stream.is_empty();
    let status = if done {
        format!(
            "{}: {}",
            text.installed,
            sources.stream.len() + sources.subtitles.len()
        )
    } else {
        text.no_stream.clone()
    };
    Card::new(
        SetupCard::Sources,
        &text.sources_heading,
        &status,
        done,
        body,
    )
}

fn tmdb_card(text: &PageText, tmdb: &TmdbSetup) -> Card {
    let status = match tmdb.status {
        TmdbStatus::BuiltInToken => &text.tmdb_built_in,
        TmdbStatus::OwnToken => &text.tmdb_own_token,
        TmdbStatus::Refused => &text.tmdb_refused,
        TmdbStatus::Cinemeta => &text.tmdb_cinemeta,
    };
    let mut body = soft(&text.tmdb_help);
    body.push_str(&link_button(TMDB_TOKEN_PAGE, &text.tmdb_open, true));
    body.push_str(
        &Form {
            action: "tmdb_token",
            label: &text.tmdb_token_label,
            placeholder: &text.tmdb_token_name,
            button: &text.tmdb_save,
            main: false,
        }
        .html(),
    );
    if tmdb.has_own_token {
        body.push_str(&format!(
            r#"<form method="post"><input type="hidden" name="action" value="tmdb_remove"><button>{}</button></form>"#,
            escape(&text.tmdb_remove)
        ));
    }
    let done = tmdb.status == TmdbStatus::OwnToken;
    Card::new(SetupCard::Tmdb, &text.tmdb_heading, status, done, body)
}

/// The steps to an own Trakt app; the last one takes its Client ID. `main`:
/// opening Trakt is what the card asks for now.
fn trakt_guide(text: &PageText, main: bool) -> String {
    let guide = &text.trakt_guide;
    let client_id = Form {
        action: "trakt_client_id",
        label: &guide.client_id,
        placeholder: "",
        button: &text.save,
        main: false,
    };
    format!(
        r#"{intro}<ol class="steps"><li>{account}{open}</li><li>{create}</li><li>{redirects}<pre class="lines">{lines}</pre><button type="button" class="copy" data-copied="{copied}">{copy}</button></li><li>{client_id}</li></ol><p class="soft small">{reuse}</p><p class="soft small">{unused}</p>"#,
        intro = soft(&guide.intro),
        account = escape(&guide.account),
        open = link_button(TRAKT_APPS_PAGE, &guide.open, main),
        create = escape(&guide.create),
        redirects = escape(&guide.redirects),
        lines = escape(&guide.redirect_uris.join("\n")),
        copied = escape(&guide.copied),
        copy = escape(&guide.copy),
        client_id = client_id.html(),
        reuse = escape(&guide.reuse),
        unused = escape(&guide.unused),
    )
}

fn trakt_card(text: &PageText, trakt: &TraktSetup) -> Card {
    let change_client_id = || {
        format!(
            r#"<details class="more"><summary>{}</summary>{}</details>"#,
            escape(&text.trakt_change_client_id),
            trakt_guide(text, false)
        )
    };
    let (status, done, body) = match trakt {
        TraktSetup::NeedsClientId => (text.not_set_up.clone(), false, trakt_guide(text, true)),
        TraktSetup::Starting => (text.trakt_starting.clone(), false, change_client_id()),
        TraktSetup::SignIn {
            verification_url,
            user_code,
        } => (
            text.trakt_waiting.clone(),
            false,
            format!(
                r#"{open}<p class="soft">{help}</p><p class="code">{code}</p><p class="addr">{address}</p>{after}{change}"#,
                open = link_button(
                    &activation_link(verification_url, user_code),
                    &text.trakt_open_sign_in,
                    true
                ),
                help = escape(&text.trakt_code_help),
                code = escape(user_code),
                // Also as text: on iPhones Safari may hand the link to the Trakt
                // app, so the address can be typed in the browser instead.
                address = escape(short_url(verification_url)),
                after = soft(&text.trakt_after_help),
                change = change_client_id(),
            ),
        ),
        TraktSetup::Failed {
            message,
            refused: true,
        } => (message.clone(), false, trakt_guide(text, true)),
        // The Client ID may be fine: no call to make a new app.
        TraktSetup::Failed { message, .. } => (message.clone(), false, change_client_id()),
        TraktSetup::Connected { username } => (
            named(&text.trakt_connected_as, username),
            true,
            soft(&text.trakt_connected_help),
        ),
    };
    let mut card = Card::new(SetupCard::Trakt, &text.trakt_heading, &status, done, body);
    card.failed = matches!(trakt, TraktSetup::Failed { .. });
    card.finished = done.then(|| text.trakt_finished.clone());
    card
}

fn opensubtitles_card(text: &PageText, os: &OpenSubtitlesSetup) -> Card {
    let mut body = String::new();
    if os.has_api_key {
        body.push_str(&format!(
            r#"<form method="post"><input type="hidden" name="action" value="os_login"><label>{}<input name="username" type="text" autocomplete="username" autocapitalize="off" autocorrect="off" spellcheck="false" required></label><label>{}<input name="password" type="password" autocomplete="current-password" required></label><button class="main">{}</button></form>"#,
            escape(&text.os_username_label),
            escape(&text.os_password_label),
            escape(&text.sign_in),
        ));
    }
    // Signed in: the form above changes the account; a new key would sign out.
    if os.signed_in_as.is_none() {
        body.push_str(&soft(&text.os_api_key_help));
        body.push_str(
            &Form {
                action: "os_api_key",
                label: &text.os_api_key_label,
                placeholder: "",
                button: &text.save,
                main: !os.has_api_key,
            }
            .html(),
        );
    }
    let status = match &os.signed_in_as {
        Some(name) => named(&text.signed_in_as, name),
        None if os.has_api_key => text.os_ready.clone(),
        None => text.optional.clone(),
    };
    Card::new(
        SetupCard::OpenSubtitles,
        &text.os_heading,
        &status,
        os.signed_in_as.is_some(),
        body,
    )
}

/// The page's cards for `state`, in order.
pub(crate) fn cards(text: &PageText, state: &SetupState) -> [Card; 4] {
    [
        sources_card(text, &state.sources),
        tmdb_card(text, &state.tmdb),
        trakt_card(text, &state.trakt),
        opensubtitles_card(text, &state.opensubtitles),
    ]
}

/// The whole page for `state`, with the last form's result on its card.
/// `script` is the address of [`SCRIPT`].
pub(crate) fn render(
    text: &PageText,
    state: &SetupState,
    note: Option<&Note>,
    script: &str,
) -> String {
    let cards = cards(text, state);
    let noted = note.and_then(|n| n.card).map(SetupCard::id);
    // Open: the card a form was just sent from, else the first one that still
    // needs the user (TMDB and OpenSubtitles.com work as they are).
    let open = noted.or_else(|| {
        cards
            .iter()
            .find(|c| !c.done && [SetupCard::Sources.id(), SetupCard::Trakt.id()].contains(&c.id))
            .map(|c| c.id)
    });
    let mut body = String::new();
    if let Some(n) = note.filter(|n| n.card.is_none()) {
        body.push_str(&format!(
            r#"<p class="{}" role="status">{}</p>"#,
            n.class(),
            escape(&n.message)
        ));
    }
    for card in &cards {
        let its_note = note.filter(|_| noted == Some(card.id));
        body.push_str(&card.html(open == Some(card.id), its_note));
    }
    format!(
        r##"<!doctype html><html lang="{lang}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover"><meta name="referrer" content="no-referrer"><meta name="theme-color" content="#1f232b"><title>{title}</title><style>{STYLE}</style><noscript><style>.copy{{display:none}}</style></noscript></head><body data-busy="{busy}"><main><h1>{title}</h1><p class="soft">{intro}</p><p class="link" id="link" role="status" data-connected="{connected}" data-closed="{closed}" data-unreachable="{unreachable}" hidden></p><noscript><p class="soft small">{reload}</p></noscript>{body}<p class="soft small">{footer}</p></main><script src="{script}"></script></body></html>"##,
        lang = escape(&text.lang),
        title = escape(&text.title),
        busy = escape(&text.busy),
        intro = escape(&text.intro),
        connected = escape(&text.connected),
        closed = escape(&text.closed),
        unreachable = escape(&text.unreachable),
        reload = escape(&text.reload_help),
        footer = escape(&text.footer),
        script = escape(script),
    )
}

#[cfg(test)]
impl PageText {
    pub(crate) fn english_for_tests() -> Self {
        Self {
            lang: "en".into(),
            title: "Set up Phoenix Player".into(),
            intro: "Type here instead of with the remote.".into(),
            connected: "Connected to the TV".into(),
            closed: "The setup screen on the TV is closed.".into(),
            unreachable: "The TV didn't answer.".into(),
            busy: "Checking…".into(),
            reload_help: "Reload to see changes.".into(),
            optional: "Optional".into(),
            not_set_up: "Not set up".into(),
            sources_heading: "Sources & addons".into(),
            add_addon_help: "Paste an addon's address.".into(),
            add_addon_label: "Addon address".into(),
            add: "Add".into(),
            import_help: "Paste a JSON bundle or its address.".into(),
            import_label: "JSON or address".into(),
            import: "Import".into(),
            installed: "Installed".into(),
            stream_label: "Streams".into(),
            subtitles_label: "Subtitles".into(),
            no_stream: "No stream addon yet.".into(),
            remove: "Remove".into(),
            tmdb_heading: "TMDB".into(),
            tmdb_help: "1. Copy your API Read Access Token.".into(),
            tmdb_open: "Open TMDB".into(),
            tmdb_token_label: "2. Paste it here".into(),
            tmdb_token_name: "API Read Access Token".into(),
            tmdb_save: "Check and use it".into(),
            tmdb_remove: "Remove token".into(),
            tmdb_built_in: "Built-in token".into(),
            tmdb_own_token: "Your token".into(),
            tmdb_cinemeta: "Titles come from Cinemeta".into(),
            tmdb_refused: "TMDB refused the token".into(),
            trakt_heading: "Trakt".into(),
            trakt_guide: TraktGuideText {
                intro: "Trakt needs a free app of your own.".into(),
                account: "Sign in and choose \"Connect GitHub\".".into(),
                open: "Open Trakt".into(),
                create: "Choose \"Create app\".".into(),
                redirects: "Paste both lines into \"Redirect URIs\".".into(),
                copy: "Copy both lines".into(),
                copied: "Copied".into(),
                client_id: "Paste the app's Client ID here".into(),
                reuse: "Use the same Client ID on every device.".into(),
                unused: "Trakt deletes unused apps.".into(),
                redirect_uris: vec![
                    "http://127.0.0.1:43821/trakt/callback".into(),
                    "phoenix://trakt/callback".into(),
                ],
            },
            trakt_starting: "Asking Trakt for a code…".into(),
            trakt_waiting: "Waiting for your approval".into(),
            trakt_open_sign_in: "Allow on Trakt".into(),
            trakt_code_help: "If Trakt asks for a code:".into(),
            trakt_after_help: "The TV then connects by itself.".into(),
            trakt_finished: "All set.".into(),
            trakt_connected_help: "Disconnect in the TV's Settings.".into(),
            trakt_change_client_id: "Use a different Client ID".into(),
            trakt_connected_as: "Connected as {name}".into(),
            os_heading: "OpenSubtitles.com".into(),
            os_api_key_help: "Subtitles work without it.".into(),
            os_api_key_label: "API key".into(),
            os_username_label: "Username".into(),
            os_password_label: "Password".into(),
            os_ready: "Ready, not signed in".into(),
            save: "Save".into(),
            sign_in: "Sign in".into(),
            signed_in_as: "Signed in as {name}".into(),
            saved: "Saved".into(),
            fill_in: "Fill in the field first.".into(),
            footer: "This page closes with the TV screen.".into(),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn state(trakt: TraktSetup) -> SetupState {
        SetupState {
            sources: SourcesSetup::default(),
            tmdb: TmdbSetup {
                status: TmdbStatus::BuiltInToken,
                has_own_token: false,
            },
            trakt,
            opensubtitles: OpenSubtitlesSetup {
                has_api_key: false,
                signed_in_as: None,
            },
        }
    }

    fn sign_in() -> TraktSetup {
        TraktSetup::SignIn {
            verification_url: "https://trakt.example.test/activate".into(),
            user_code: "5055CC52".into(),
        }
    }

    fn page(state: &SetupState, note: Option<&Note>) -> String {
        render(&PageText::english_for_tests(), state, note, "/s/t/app.js")
    }

    /// The HTML of one card.
    fn card<'a>(html: &'a str, id: &str) -> &'a str {
        let start = html
            .find(&format!(r#"<section class="card" id="{id}""#))
            .unwrap();
        &html[start..start + html[start..].find("</section>").unwrap()]
    }

    #[test]
    fn escapes_everything_that_comes_from_outside() {
        assert_eq!(
            escape(r#"<a href="x">'&'</a>"#),
            "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;"
        );
        let mut st = state(TraktSetup::Connected {
            username: "<b>me</b>".into(),
        });
        st.opensubtitles.signed_in_as = Some("\"os\"".into());
        st.sources.stream = vec!["https://a.example.test/<i>\"x\"".into()];
        let note = Note {
            card: Some(SetupCard::Trakt),
            ok: false,
            message: "<script>x</script>".into(),
        };
        let html = page(&st, Some(&note));
        assert!(!html.contains("<b>me</b>") && html.contains("&lt;b&gt;me&lt;/b&gt;"));
        assert!(!html.contains("<script>x") && html.contains("&lt;script&gt;"));
        assert!(html.contains("&quot;os&quot;"));
        assert!(!html.contains("<i>") && html.contains("&lt;i&gt;&quot;x&quot;"));
        // The only script is the page's own file.
        assert_eq!(html.matches("<script").count(), 1);
        assert!(html.contains(r#"<script src="/s/t/app.js"></script>"#));
    }

    #[test]
    fn the_trakt_button_carries_the_code() {
        assert_eq!(
            activation_link("https://trakt.example.test/activate", "5055CC52"),
            "https://trakt.example.test/activate/5055CC52"
        );
        assert_eq!(
            activation_link("https://trakt.example.test/activate/", "5055CC52"),
            "https://trakt.example.test/activate/5055CC52"
        );
        // Anything unexpected: the plain page, and the user types the code.
        for (url, code) in [
            ("https://trakt.example.test/activate", "../x"),
            ("https://trakt.example.test/activate", ""),
            ("https://trakt.example.test/activate?a=1", "5055CC52"),
        ] {
            assert_eq!(activation_link(url, code), url);
        }
        let html = page(&state(sign_in()), None);
        let trakt = card(&html, "trakt");
        assert!(trakt.contains(r#"href="https://trakt.example.test/activate/5055CC52""#));
        assert!(trakt.contains(r#"rel="noreferrer noopener""#));
        assert!(trakt.contains(r#"<p class="code">5055CC52</p>"#));
        assert!(trakt.contains(r#"<p class="addr">trakt.example.test/activate</p>"#));
        assert_eq!(short_url("https://trakt.tv/"), "trakt.tv");
    }

    #[test]
    fn each_trakt_step_has_its_own_card() {
        let html = page(&state(TraktSetup::NeedsClientId), None);
        let trakt = card(&html, "trakt");
        assert!(trakt.contains("Not set up") && trakt.contains(r#"value="trakt_client_id""#));
        assert!(trakt.contains(r#"data-done="0""#));

        let html = page(&state(TraktSetup::Starting), None);
        assert!(card(&html, "trakt").contains("Asking Trakt for a code"));

        let failed = TraktSetup::Failed {
            message: "Trakt refused the Client ID".into(),
            refused: true,
        };
        let html = page(&state(failed), None);
        let trakt = card(&html, "trakt");
        assert!(trakt.contains("Trakt refused the Client ID"));
        assert!(trakt.contains(r#" data-failed="1""#));
        assert!(trakt.contains(r#"value="trakt_client_id""#));

        let connected = TraktSetup::Connected {
            username: "me".into(),
        };
        let html = page(&state(connected), None);
        let trakt = card(&html, "trakt");
        assert!(trakt.contains("Connected as me") && trakt.contains(r#"data-done="1""#));
        assert!(trakt.contains(r#"data-finished="All set.""#));
        assert!(!trakt.contains("trakt_client_id"));
    }

    #[test]
    fn the_trakt_guide_comes_with_every_client_id_field() {
        let failed = TraktSetup::Failed {
            message: "Trakt doesn't know it".into(),
            refused: true,
        };
        // The card's main button: "Open Trakt", or "Allow on Trakt" once there is a code.
        for (trakt, main) in [
            (TraktSetup::NeedsClientId, 1),
            (failed, 1),
            (TraktSetup::Starting, 0),
            (sign_in(), 1),
        ] {
            let html = page(&state(trakt), None);
            let t = card(&html, "trakt");
            assert_eq!(t.matches("<li>").count(), 4);
            assert_eq!(t.matches(r#"value="trakt_client_id""#).count(), 1);
            assert_eq!(t.matches(r#"class="button main""#).count(), main);
            assert!(t.contains(r#"href="https://developer.trakt.tv/apps""#));
            assert!(t.contains(
                "<pre class=\"lines\">http://127.0.0.1:43821/trakt/callback\nphoenix://trakt/callback</pre>"
            ));
            assert!(t.contains(r#"<button type="button" class="copy" data-copied="Copied">"#));
        }
        // Without scripts the copy button would do nothing.
        let html = page(&state(TraktSetup::NeedsClientId), None);
        assert!(html.contains("<noscript><style>.copy{display:none}</style></noscript>"));
    }

    #[test]
    fn a_trakt_failure_without_a_refusal_keeps_the_guide_folded() {
        let offline = TraktSetup::Failed {
            message: "The TV can't connect".into(),
            refused: false,
        };
        let html = page(&state(offline), None);
        let t = card(&html, "trakt");
        assert!(t.contains("The TV can&#39;t connect") && t.contains(r#" data-failed="1""#));
        // The Client ID may be fine: nothing asks for a new app.
        assert!(!t.contains(r#"class="button main""#));
        let (before, folded) = t.split_once(r#"<details class="more">"#).unwrap();
        assert!(!before.contains(r#"<ol class="steps">"#));
        assert!(folded.contains(r#"<ol class="steps">"#));
    }

    #[test]
    fn the_tmdb_card_takes_a_token_and_offers_to_remove_the_saved_one() {
        let mut st = state(TraktSetup::NeedsClientId);
        let html = page(&st, None);
        let tmdb = card(&html, "tmdb");
        assert!(tmdb.contains("Built-in token") && tmdb.contains(r#"data-done="0""#));
        assert!(tmdb.contains(r#"href="https://www.themoviedb.org/settings/api""#));
        assert!(tmdb.contains(r#"value="tmdb_token""#));
        assert!(!tmdb.contains("tmdb_remove"));

        st.tmdb = TmdbSetup {
            status: TmdbStatus::OwnToken,
            has_own_token: true,
        };
        let html = page(&st, None);
        let tmdb = card(&html, "tmdb");
        assert!(tmdb.contains("Your token") && tmdb.contains(r#"data-done="1""#));
        assert!(tmdb.contains(r#"value="tmdb_remove""#));

        // Saved but refused later: not done, and it can be replaced or removed.
        st.tmdb.status = TmdbStatus::Refused;
        let html = page(&st, None);
        let tmdb = card(&html, "tmdb");
        assert!(tmdb.contains("TMDB refused the token") && tmdb.contains(r#"data-done="0""#));
        assert!(tmdb.contains("tmdb_remove"));
    }

    #[test]
    fn opensubtitles_asks_for_what_is_missing() {
        let mut st = state(TraktSetup::NeedsClientId);
        let html = page(&st, None);
        let os = card(&html, "opensubtitles");
        assert!(os.contains("Optional") && os.contains(r#"value="os_api_key""#));
        assert!(!os.contains("os_login"), "no login without an API key");

        st.opensubtitles.has_api_key = true;
        let html = page(&st, None);
        let os = card(&html, "opensubtitles");
        assert!(os.contains("Ready, not signed in") && os.contains(r#"value="os_login""#));

        st.opensubtitles.signed_in_as = Some("you".into());
        let html = page(&st, None);
        let os = card(&html, "opensubtitles");
        assert!(os.contains("Signed in as you") && os.contains(r#"data-done="1""#));
        assert!(!os.contains("os_api_key"), "a new key would sign out");
    }

    #[test]
    fn lists_installed_addons_with_remove_buttons() {
        let mut st = state(TraktSetup::NeedsClientId);
        let html = page(&st, None);
        let empty = card(&html, "sources");
        assert!(empty.contains("value=\"add_addon\""));
        assert!(empty.contains("value=\"import_sources\""));
        assert!(empty.contains("<textarea name=\"value\""));
        assert!(empty.contains("No stream addon yet."));
        assert!(!empty.contains("value=\"remove_source\""));

        st.sources = SourcesSetup {
            stream: vec!["https://addon.example.test/cfg=\"x\"/manifest.json".into()],
            subtitles: vec!["https://subs.example.test/manifest.json".into()],
        };
        let html = page(&st, None);
        let sources = card(&html, "sources");
        assert!(!sources.contains("No stream addon yet."));
        assert!(sources.contains("Installed: 2") && sources.contains(r#"data-done="1""#));
        assert_eq!(sources.matches("value=\"remove_source\"").count(), 2);
        assert!(sources.contains(r#"name="kind" value="stream""#));
        assert!(sources.contains(r#"name="kind" value="subtitles""#));
        // The address travels in the form, escaped; the label drops scheme and manifest.
        assert!(
            sources
                .contains(r#"value="https://addon.example.test/cfg=&quot;x&quot;/manifest.json""#)
        );
        assert!(sources.contains("<span>subs.example.test</span>"));
    }

    #[test]
    fn opens_the_card_that_needs_the_user() {
        let open = |html: &str| -> Vec<&'static str> {
            ["sources", "tmdb", "trakt", "opensubtitles"]
                .into_iter()
                .filter(|id| card(html, id).contains(r#"<details class="fold" open>"#))
                .collect()
        };
        let mut st = state(sign_in());
        assert_eq!(open(&page(&st, None)), ["sources"], "nothing plays without");
        st.sources.stream = vec!["https://a.example.test".into()];
        assert_eq!(open(&page(&st, None)), ["trakt"]);
        st.trakt = TraktSetup::Connected {
            username: "me".into(),
        };
        assert!(open(&page(&st, None)).is_empty(), "the rest is optional");
        // A form's result opens its card and stands on it, not on another.
        let note = Note {
            card: Some(SetupCard::Tmdb),
            ok: false,
            message: "Wrong token".into(),
        };
        let html = page(&st, Some(&note));
        assert_eq!(open(&html), ["tmdb"]);
        assert!(card(&html, "tmdb").contains(r#"<p class="note bad" role="status">Wrong token"#));
        assert_eq!(html.matches("Wrong token").count(), 1);
    }

    #[test]
    fn a_cards_hash_changes_only_with_its_own_content() {
        let t = PageText::english_for_tests();
        let hashes = |st: &SetupState| cards(&t, st).map(|c| c.hash);
        let mut st = state(TraktSetup::NeedsClientId);
        let before = hashes(&st);
        assert_eq!(before, hashes(&st));
        st.trakt = sign_in();
        let after = hashes(&st);
        assert_ne!(before[2], after[2]);
        assert_eq!(
            [&before[0], &before[1], &before[3]],
            [&after[0], &after[1], &after[3]]
        );
    }
}
