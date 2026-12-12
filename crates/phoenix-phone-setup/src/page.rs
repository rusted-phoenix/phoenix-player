//! The setup page's HTML.

use crate::{SetupState, SourceKind, SourcesSetup, TraktSetup};

/// Every text the page shows, already translated by the app.
#[derive(Debug, Clone, Default)]
pub struct PageText {
    /// HTML `lang` code (`en`, `de`, …).
    pub lang: String,
    /// Page title.
    pub title: String,
    /// One line under the title.
    pub intro: String,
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
    /// "Installed" heading above the lists.
    pub installed: String,
    /// "Streams" list label.
    pub stream_label: String,
    /// "Subtitles" list label.
    pub subtitles_label: String,
    /// "Catalog" label.
    pub catalog_label: String,
    /// Shown for the built-in catalog.
    pub catalog_default: String,
    /// Shown when no stream addon is installed.
    pub no_stream: String,
    /// "Remove" button.
    pub remove: String,
    /// "Trakt" heading.
    pub trakt_heading: String,
    /// Where to get a Client ID (shown while none is set).
    pub trakt_client_id_help: String,
    /// "Trakt Client ID" field label.
    pub trakt_client_id_label: String,
    /// How to sign in: open Trakt's page and enter the code shown below.
    pub trakt_sign_in_help: String,
    /// The link that opens Trakt's page for the code.
    pub trakt_open_sign_in: String,
    /// Label above the code ("Your code").
    pub trakt_code_label: String,
    /// What happens after the code is entered (the TV signs in; reload).
    pub trakt_after_help: String,
    /// "Use a different Client ID" (folded section).
    pub trakt_change_client_id: String,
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

#[cfg(test)]
impl PageText {
    pub(crate) fn english_for_tests() -> Self {
        Self {
            lang: "en".into(),
            title: "Set up Phoenix Player".into(),
            intro: "Type here instead of with the remote.".into(),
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
            catalog_label: "Catalog".into(),
            catalog_default: "Built-in".into(),
            no_stream: "No stream addon yet.".into(),
            remove: "Remove".into(),
            trakt_heading: "Trakt".into(),
            trakt_client_id_help: "Create an app on trakt.tv.".into(),
            trakt_client_id_label: "Trakt Client ID".into(),
            trakt_sign_in_help: "Open Trakt and enter this code.".into(),
            trakt_open_sign_in: "Open Trakt".into(),
            trakt_code_label: "Your code".into(),
            trakt_after_help: "The TV signs in by itself; reload this page.".into(),
            trakt_change_client_id: "Use a different Client ID".into(),
            os_heading: "OpenSubtitles.com".into(),
            os_api_key_help: "Optional.".into(),
            os_api_key_label: "API key".into(),
            os_username_label: "Username".into(),
            os_password_label: "Password".into(),
            save: "Save".into(),
            sign_in: "Sign in".into(),
            signed_in_as: "Signed in as {name}".into(),
            saved: "Saved".into(),
            fill_in: "Fill in the field first.".into(),
            footer: "This page closes with the TV screen.".into(),
        }
    }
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

fn signed_in(text: &PageText, name: &str) -> String {
    format!(
        r#"<p class="ok">&#10003; {}</p>"#,
        escape(&text.signed_in_as.replace("{name}", name))
    )
}

/// One field and its button, posting `action`. `kind` is the input type.
fn form(action: &str, label: &str, kind: &str, button: &str, autocomplete: &str) -> String {
    format!(
        r#"<form method="post"><input type="hidden" name="action" value="{action}"><label>{label}<input name="value" type="{kind}" autocomplete="{autocomplete}" autocapitalize="off" autocorrect="off" spellcheck="false" required></label><button>{button}</button></form>"#,
        label = escape(label),
        button = escape(button),
    )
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
        r#"<form method="post" class="row"><input type="hidden" name="action" value="remove_source"><input type="hidden" name="kind" value="{kind}"><input type="hidden" name="value" value="{url}"><span class="addon">{label}</span><button class="small">{remove}</button></form>"#,
        kind = kind.as_str(),
        url = escape(url),
        label = escape(addon_label(url)),
        remove = escape(&text.remove),
    )
}

/// Add one addon, import a bundle, and the installed addons with Remove.
fn sources_section(text: &PageText, sources: &SourcesSetup) -> String {
    let mut out = format!("<section><h2>{}</h2>", escape(&text.sources_heading));
    out.push_str(&format!(
        "<p class=\"muted\">{}</p>",
        escape(&text.add_addon_help)
    ));
    // Text, not `url`: a bare `host/path` is fine (the app adds https://).
    out.push_str(&form(
        "add_addon",
        &text.add_addon_label,
        "text",
        &text.add,
        "off",
    ));
    out.push_str(&format!(
        r#"<details><summary>{summary}</summary><p class="muted">{help}</p><form method="post"><input type="hidden" name="action" value="import_sources"><label>{label}<textarea name="value" rows="5" autocapitalize="off" autocorrect="off" spellcheck="false" required></textarea></label><button>{button}</button></form></details>"#,
        summary = escape(&text.import),
        help = escape(&text.import_help),
        label = escape(&text.import_label),
        button = escape(&text.import),
    ));
    out.push_str(&format!("<h3>{}</h3>", escape(&text.installed)));
    out.push_str(&format!(
        "<p class=\"label\">{}</p>",
        escape(&text.stream_label)
    ));
    if sources.stream.is_empty() {
        out.push_str(&format!(
            "<p class=\"muted\">{}</p>",
            escape(&text.no_stream)
        ));
    }
    for url in &sources.stream {
        out.push_str(&installed_row(text, SourceKind::Stream, url));
    }
    if !sources.subtitles.is_empty() {
        out.push_str(&format!(
            "<p class=\"label\">{}</p>",
            escape(&text.subtitles_label)
        ));
        for url in &sources.subtitles {
            out.push_str(&installed_row(text, SourceKind::Subtitles, url));
        }
    }
    out.push_str(&format!(
        "<p class=\"label\">{}</p>",
        escape(&text.catalog_label)
    ));
    match &sources.catalog {
        Some(url) => out.push_str(&installed_row(text, SourceKind::Catalog, url)),
        None => out.push_str(&format!(
            "<p class=\"muted\">{}</p>",
            escape(&text.catalog_default)
        )),
    }
    out.push_str("</section>");
    out
}

/// The whole page for `state`, with the last form's result (`ok`, message).
pub(crate) fn render(text: &PageText, state: &SetupState, flash: Option<(bool, &str)>) -> String {
    let mut body = String::new();
    body.push_str(&format!(
        "<h1>{}</h1><p class=\"muted\">{}</p>",
        escape(&text.title),
        escape(&text.intro)
    ));
    if let Some((ok, message)) = flash {
        body.push_str(&format!(
            r#"<p class="flash {}">{}</p>"#,
            if ok { "good" } else { "bad" },
            escape(message)
        ));
    }

    body.push_str(&sources_section(text, &state.sources));

    // Trakt.
    body.push_str(&format!(
        "<section><h2>{}</h2>",
        escape(&text.trakt_heading)
    ));
    let client_id_form = form(
        "trakt_client_id",
        &text.trakt_client_id_label,
        "text",
        &text.save,
        "off",
    );
    match &state.trakt {
        TraktSetup::NeedsClientId => {
            body.push_str(&format!(
                "<p class=\"muted\">{}</p>",
                escape(&text.trakt_client_id_help)
            ));
            body.push_str(&client_id_form);
        }
        TraktSetup::SignIn {
            verification_url,
            user_code,
        } => {
            body.push_str(&format!(
                r#"<p>{}</p><p class="muted small">{}</p><p class="code">{}</p><a class="button" href="{}" target="_blank" rel="noreferrer noopener">{}</a><p class="addr">{}</p><p class="muted">{}</p>"#,
                escape(&text.trakt_sign_in_help),
                escape(&text.trakt_code_label),
                escape(user_code),
                escape(verification_url),
                escape(&text.trakt_open_sign_in),
                // Also as text: on iPhones Safari may hand the link to the Trakt
                // app, so the address can be typed in the browser instead.
                escape(short_url(verification_url)),
                escape(&text.trakt_after_help),
            ));
            body.push_str(&format!(
                "<details><summary>{}</summary>{}</details>",
                escape(&text.trakt_change_client_id),
                client_id_form
            ));
        }
        TraktSetup::Failed { message } => {
            body.push_str(&format!(r#"<p class="flash bad">{}</p>"#, escape(message)));
            body.push_str(&client_id_form);
        }
        TraktSetup::Connected { username } => body.push_str(&signed_in(text, username)),
    }
    body.push_str("</section>");

    // OpenSubtitles.com.
    body.push_str(&format!("<section><h2>{}</h2>", escape(&text.os_heading)));
    let os = &state.opensubtitles;
    if let Some(name) = &os.signed_in_as {
        body.push_str(&signed_in(text, name));
    } else {
        if os.has_api_key {
            body.push_str(&format!(
                r#"<form method="post"><input type="hidden" name="action" value="os_login"><label>{}<input name="username" type="text" autocomplete="username" autocapitalize="off" autocorrect="off" spellcheck="false" required></label><label>{}<input name="password" type="password" autocomplete="current-password" required></label><button>{}</button></form>"#,
                escape(&text.os_username_label),
                escape(&text.os_password_label),
                escape(&text.sign_in),
            ));
        }
        body.push_str(&format!(
            "<p class=\"muted\">{}</p>",
            escape(&text.os_api_key_help)
        ));
        body.push_str(&form(
            "os_api_key",
            &text.os_api_key_label,
            "text",
            &text.save,
            "off",
        ));
    }
    body.push_str("</section>");
    body.push_str(&format!(
        "<p class=\"muted small\">{}</p>",
        escape(&text.footer)
    ));

    format!(
        r#"<!doctype html><html lang="{lang}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta name="referrer" content="no-referrer"><title>{title}</title><style>{STYLE}</style></head><body><main>{body}</main></body></html>"#,
        lang = escape(&text.lang),
        title = escape(&text.title),
    )
}

const STYLE: &str = "\
:root{color-scheme:dark}\
body{margin:0;background:#0e0f14;color:#f2f2f5;font:16px/1.45 system-ui,-apple-system,Segoe UI,Roboto,sans-serif}\
main{max-width:520px;margin:0 auto;padding:24px 18px 40px}\
h1{font-size:24px;margin:0 0 4px}h2{font-size:18px;margin:0 0 10px}\
section{background:#191b23;border:1px solid #2a2d38;border-radius:12px;padding:16px;margin:16px 0}\
.muted{color:#a3a6b4}.small{font-size:13px}\
label{display:block;margin:10px 0 4px;color:#c9cbd6;font-size:14px}\
input{display:block;box-sizing:border-box;width:100%;margin-top:4px;padding:12px;font-size:16px;color:#f2f2f5;background:#0e0f14;border:1px solid #3a3e4c;border-radius:8px}\
button,.button{display:inline-block;margin-top:10px;padding:12px 18px;font-size:16px;font-weight:600;color:#fff;background:#e5484d;border:0;border-radius:999px;text-decoration:none}\
form{margin:6px 0 12px}details{margin-top:8px}summary{color:#a3a6b4;cursor:pointer}\
.flash{padding:10px 12px;border-radius:8px}.good{background:#15361f;color:#8ee6a5}.bad{background:#3a1518;color:#ffb3b5}\
.ok{color:#8ee6a5;font-weight:600}\
textarea{display:block;box-sizing:border-box;width:100%;margin-top:4px;padding:12px;font:14px/1.4 ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;color:#f2f2f5;background:#0e0f14;border:1px solid #3a3e4c;border-radius:8px}\
h3{font-size:15px;margin:16px 0 4px}.label{margin:10px 0 2px;color:#c9cbd6;font-size:14px;font-weight:600}\
.row{display:flex;align-items:center;gap:10px;margin:4px 0}.addon{flex:1;min-width:0;overflow-wrap:anywhere;font-size:14px}\
button.small{margin:0;padding:8px 14px;font-size:14px;background:#2a2d38}\
.addr{margin:8px 0 0;font:600 15px/1.3 ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;-webkit-user-select:all;user-select:all}\
.code{font:700 32px/1.2 ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;letter-spacing:4px;margin:4px 0 6px;-webkit-user-select:all;user-select:all}";

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::OpenSubtitlesSetup;

    fn state(trakt: TraktSetup, os: OpenSubtitlesSetup) -> SetupState {
        SetupState {
            sources: SourcesSetup::default(),
            trakt,
            opensubtitles: os,
        }
    }

    #[test]
    fn escapes_everything_that_comes_from_outside() {
        assert_eq!(
            escape(r#"<a href="x">'&'</a>"#),
            "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;"
        );
        let html = render(
            &PageText::english_for_tests(),
            &state(
                TraktSetup::Connected {
                    username: "<b>me</b>".into(),
                },
                OpenSubtitlesSetup {
                    has_api_key: true,
                    signed_in_as: Some("\"os\"".into()),
                },
            ),
            Some((false, "<script>x</script>")),
        );
        assert!(!html.contains("<b>me</b>") && html.contains("&lt;b&gt;me&lt;/b&gt;"));
        assert!(!html.contains("<script>x") && html.contains("&lt;script&gt;"));
        assert!(html.contains("&quot;os&quot;"));
    }

    #[test]
    fn shows_the_step_each_account_is_at() {
        let t = PageText::english_for_tests();
        let none = render(
            &t,
            &state(
                TraktSetup::NeedsClientId,
                OpenSubtitlesSetup {
                    has_api_key: false,
                    signed_in_as: None,
                },
            ),
            None,
        );
        assert!(none.contains("value=\"trakt_client_id\""));
        assert!(
            !none.contains("value=\"os_login\""),
            "no login without an API key"
        );
        assert!(none.contains("value=\"os_api_key\""));

        let sign_in = render(
            &t,
            &state(
                TraktSetup::SignIn {
                    verification_url: "https://trakt.example.test/activate?a=1&b=2".into(),
                    user_code: "5055CC52".into(),
                },
                OpenSubtitlesSetup {
                    has_api_key: true,
                    signed_in_as: None,
                },
            ),
            None,
        );
        assert!(sign_in.contains(r#"href="https://trakt.example.test/activate?a=1&amp;b=2""#));
        assert!(sign_in.contains(r#"<p class="code">5055CC52</p>"#));
        assert!(sign_in.contains(r#"<p class="addr">trakt.example.test/activate?a=1&amp;b=2</p>"#));
        assert_eq!(short_url("https://trakt.tv/activate"), "trakt.tv/activate");
        assert_eq!(short_url("https://trakt.tv/"), "trakt.tv");
        assert!(sign_in.contains(r#"rel="noreferrer noopener""#));
        assert!(
            !sign_in.contains("value=\"trakt_code\""),
            "no code to type back"
        );
        assert!(sign_in.contains("value=\"os_login\""));

        let done = render(
            &t,
            &state(
                TraktSetup::Connected {
                    username: "me".into(),
                },
                OpenSubtitlesSetup {
                    has_api_key: true,
                    signed_in_as: Some("you".into()),
                },
            ),
            None,
        );
        assert!(done.contains("Signed in as me") && done.contains("Signed in as you"));
        // Signed in to both: only the sources forms are left.
        for action in ["trakt_client_id", "os_login", "os_api_key"] {
            assert!(!done.contains(&format!("value=\"{action}\"")), "{action}");
        }
    }

    #[test]
    fn lists_installed_addons_with_remove_buttons() {
        let t = PageText::english_for_tests();
        let mut st = state(
            TraktSetup::NeedsClientId,
            OpenSubtitlesSetup {
                has_api_key: false,
                signed_in_as: None,
            },
        );
        let empty = render(&t, &st, None);
        assert!(empty.contains("value=\"add_addon\""));
        assert!(empty.contains("value=\"import_sources\""));
        assert!(empty.contains("<textarea name=\"value\""));
        assert!(empty.contains("No stream addon yet."));
        assert!(empty.contains("Built-in"));
        assert!(!empty.contains("value=\"remove_source\""));
        assert!(
            empty.find("Sources &amp; addons") < empty.find("<h2>Trakt</h2>"),
            "sources come first"
        );

        st.sources = SourcesSetup {
            stream: vec!["https://addon.example.test/cfg=\"x\"/manifest.json".into()],
            subtitles: vec!["https://subs.example.test/manifest.json".into()],
            catalog: Some("https://cat.example.test/manifest.json".into()),
        };
        let html = render(&t, &st, None);
        assert!(!html.contains("No stream addon yet."));
        assert_eq!(html.matches("value=\"remove_source\"").count(), 3);
        assert!(html.contains(r#"name="kind" value="stream""#));
        assert!(html.contains(r#"name="kind" value="subtitles""#));
        assert!(html.contains(r#"name="kind" value="catalog""#));
        // The address travels in the form, escaped; the label drops scheme and manifest.
        assert!(
            html.contains(r#"value="https://addon.example.test/cfg=&quot;x&quot;/manifest.json""#)
        );
        assert!(html.contains(r#"<span class="addon">subs.example.test</span>"#));
        assert!(!html.contains("Built-in"));
    }
}
