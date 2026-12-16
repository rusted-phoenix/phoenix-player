//! What the error log keeps of a message: what went wrong, never whose it was or
//! what they watched. A log may be pasted into a public bug report, so every web
//! or addon address, magnet link, info-hash, file or folder path, file name, IP
//! address, e-mail address, secret and title id is replaced by a placeholder
//! (`<url>`, `<magnet>`, `<hash>`, `<path>`, `<file>.mkv`, `<ip>`, `<email>`,
//! `<secret>`, `<title>`, `<host>`). Only a media file's extension is kept: it
//! says what kind of file failed without naming it.

use regex::{Captures, Regex};
use std::sync::OnceLock;

/// Extensions kept on a redacted file name (`<file>.mkv`).
const KEPT_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "webm", "mov", "ts", "m2ts", "wmv", "flv", "mpg", "mpeg", "iso",
    "srt", "vtt", "ass", "ssa", "sub", "idx", "torrent", "nfo", "part", "json", "log", "txt",
];

/// Last labels that make `a.b` a source or program file, not a host
/// (`app.dart:12` in a stack trace, `lib.rs`, `phoenix.exe`).
const NOT_HOSTS: &[&str] = &[
    "dart",
    "rs",
    "kt",
    "kts",
    "swift",
    "cpp",
    "cc",
    "hpp",
    "java",
    "py",
    "js",
    "mjs",
    "yaml",
    "yml",
    "toml",
    "lock",
    "md",
    "exe",
    "dll",
    "so",
    "dylib",
    "framework",
    "plist",
    "xml",
];

/// One rule: a pattern and what a match becomes.
struct Rule {
    pattern: Regex,
    replace: fn(&Captures<'_>) -> String,
}

fn rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        let rule = |pattern: &str, replace: fn(&Captures<'_>) -> String| {
            // Literal patterns: a bad one is a programming error caught by the tests,
            // and is skipped rather than taking the app down.
            Regex::new(pattern).ok().map(|pattern| Rule { pattern, replace })
        };
        [
            // Magnet links, before addresses (one may hold the other).
            rule(r#"(?i)\bmagnet:\?[^\s"'<>]*"#, |_| "<magnet>".into()),
            // Any address with a scheme: web, addon (stremio://), file:///.
            rule(r#"(?i)\b[a-z][a-z0-9+.\-]{1,15}://(?:[^\s"'<>()\[\]@/]*@)?(?:\[[^\]\s]*\])?[^\s"'<>()\[\]]*"#, |_| {
                "<url>".into()
            }),
            rule(
                r"(?i)\b[a-z0-9._%+\-]+@[a-z0-9\-]+(?:\.[a-z0-9\-]+)+\b",
                |_| "<email>".into(),
            ),
            rule(
                r#"(?i)\b(authorization|access_token|refresh_token|token|api[_-]?key|apikey|client_secret|client_id|password|passwd|secret|cookie)(\s*[:=]\s*)("?)(bearer\s+|basic\s+)?[^\s"',;&]+"#,
                |c| {
                    let scheme = c.get(4).map_or("", |m| m.as_str());
                    format!("{}{}{}{scheme}<secret>", &c[1], &c[2], &c[3])
                },
            ),
            rule(r#"(?i)\b(bearer|basic)\s+[^\s"',;]+"#, |c| {
                format!("{} <secret>", &c[1])
            }),
            // Windows paths (drive, UNC, or the home folder already turned into `~`).
            // Folder names may hold spaces; a new path starts at a [`PATH_START`] mark.
            rule(
                r#"(?i)(?:\b[a-z]:|\\\\[^\\/\s"'`]+|~)(?:[\\/]+[^\\/\r\n"'`<>|*?:\x01]+)+[\\/]*"#,
                |c| path_placeholder(&c[0]),
            ),
            // Unix paths with at least two parts (`/a/b`), after a space, quote or bracket.
            rule(
                r#"(^|[\s"'(\[=,])(/[^\s"'<>|*?:/]+(?:/[^\s"'<>|*?:/]*)+)"#,
                |c| format!("{}{}", &c[1], path_placeholder(&c[2])),
            ),
            // A media, subtitle or torrent file named on its own.
            rule(
                r#"(?i)[^\s\\/"'<>|*?:()\[\]=,`]+\.(mkv|mp4|m4v|avi|webm|mov|m2ts|wmv|flv|mpg|mpeg|iso|srt|vtt|ass|ssa|sub|idx|torrent|nfo|part)\b"#,
                |c| format!("<file>.{}", c[1].to_ascii_lowercase()),
            ),
            rule(r"\[[0-9A-Fa-f:.]*:[0-9A-Fa-f:.]*(?:%[\w.\-]+)?\](?::\d{1,5})?", |_| {
                "<ip>".into()
            }),
            rule(r"\b(?:\d{1,3}\.){3}\d{1,3}(?::\d{1,5})?\b", |_| "<ip>".into()),
            rule(r"(?i)\b[0-9a-f]{1,4}(?::[0-9a-f]{0,4}){2,7}\b", |c| {
                let s = &c[0];
                // An IPv6 address, not a time (`19:48:16`) or a Rust path.
                let hexy = s.contains("::") || s.bytes().any(|b| b.is_ascii_alphabetic());
                let ends_hex = s.bytes().last().is_some_and(|b| b.is_ascii_hexdigit());
                if hexy && ends_hex {
                    "<ip>".into()
                } else {
                    s.to_owned()
                }
            }),
            // Host names without a scheme (`addon.example.test:8080`), release names
            // with dots; not `app.dart` in a stack trace.
            rule(
                r"(?i)\b(?:[a-z0-9](?:[a-z0-9\-]{0,61}[a-z0-9])?\.)+([a-z][a-z0-9\-]{1,23})(?::\d{1,5})?\b",
                |c| {
                    if NOT_HOSTS.contains(&c[1].to_ascii_lowercase().as_str()) {
                        c[0].to_owned()
                    } else {
                        "<host>".into()
                    }
                },
            ),
            // Info-hashes and other hex ids; base32 info-hashes.
            rule(r"(?i)\b[0-9a-f]{32,}\b", |_| "<hash>".into()),
            rule(r"\b[A-Z2-7]{32}\b", |_| "<hash>".into()),
            // Long random-looking tokens (letters and digits): keys, session ids.
            rule(r"\b[A-Za-z0-9_\-]{32,}\b", |c| {
                let s = &c[0];
                if s.bytes().any(|b| b.is_ascii_digit()) && s.bytes().any(|b| b.is_ascii_alphabetic())
                {
                    "<secret>".into()
                } else {
                    s.to_owned()
                }
            }),
            // Names the user gave a network adapter (VPN) or a cast device.
            rule(
                r#"(?i)\b(interface|adapter|device|receiver)\s+"[^"\r\n]*""#,
                |c| format!("{} \"<name>\"", &c[1]),
            ),
            // A magnet link in an address's query leaves `<url><magnet>`: one is enough.
            rule(r"<url>(?:<magnet>|<url>)+", |_| "<url>".into()),
            // What was watched: IMDb and other catalog ids.
            rule(r"\btt\d{5,10}\b", |_| "<title>".into()),
            rule(r"(?i)\b(?:tmdb|tvdb|kitsu|mal|anilist|trakt):\d+\b", |_| {
                "<title>".into()
            }),
        ]
        .into_iter()
        .flatten()
        .collect()
    })
}

/// Marks where a new Windows path starts after a space, so one path with
/// spaces in its folder names doesn't run into the next (`a b C:\x`).
const PATH_START: char = '\u{1}';

/// `<file>.mkv` for a path to a known kind of file, else `<path>`. The text
/// after a file name with a known extension (`a.mkv failed to open`), a
/// trailing OS error (`(os error 5)`) and closing punctuation stay as they were.
fn path_placeholder(matched: &str) -> String {
    static FILE_END: OnceLock<Option<Regex>> = OnceLock::new();
    let file_end = FILE_END.get_or_init(|| {
        let exts = KEPT_EXTENSIONS.join("|");
        Regex::new(&format!(r"(?i)\.(?:{exts})(\s)")).ok()
    });
    let cut = [
        matched.find(" (os error"),
        matched.find(" (OS Error"),
        file_end
            .as_ref()
            .and_then(|re| re.captures(matched))
            .and_then(|c| c.get(1))
            .map(|m| m.start()),
    ]
    .into_iter()
    .flatten()
    .min();
    let (path, rest) = match cut {
        Some(i) => matched.split_at(i),
        None => (matched, ""),
    };
    let trimmed = path.trim_end_matches(['.', ',', ';', ')', ']', ' ']);
    let tail = &path[trimmed.len()..];
    let name = trimmed.rsplit(['\\', '/']).next().unwrap_or_default();
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .filter(|e| KEPT_EXTENSIONS.contains(&e.as_str()));
    let placeholder = ext.map_or_else(|| "<path>".to_owned(), |e| format!("<file>.{e}"));
    format!("{placeholder}{tail}{rest}")
}

/// Applies every rule to `text`, in order (see the module docs).
pub(crate) fn strip_personal_data(text: &str) -> String {
    static NEW_PATH: OnceLock<Option<Regex>> = OnceLock::new();
    let new_path = NEW_PATH.get_or_init(|| Regex::new(r#"(\s)([A-Za-z]:[\\/]|\\\\|~[\\/])"#).ok());
    let mut out = match new_path {
        Some(re) => re
            .replace_all(text, format!("${{1}}{PATH_START}${{2}}"))
            .into_owned(),
        None => text.to_owned(),
    };
    for rule in rules() {
        out = rule
            .pattern
            .replace_all(&out, |c: &Captures<'_>| (rule.replace)(c))
            .into_owned();
    }
    out.retain(|c| c != PATH_START);
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_rule_compiles() {
        assert_eq!(rules().len(), 19);
    }

    fn check(input: &str, expected: &str) {
        assert_eq!(strip_personal_data(input), expected, "input: {input}");
    }

    #[test]
    fn addresses_and_magnets_leave_nothing_behind() {
        check(
            "for url (https://addon.example.test/k3y/stream/movie/tt1234567.json?x=1)",
            "for url (<url>)",
        );
        check("stremio://addon.example.test/manifest.json", "<url>");
        check("http://user:pw@host.example.test:8080/", "<url>");
        check("file:///C:/Videos/a.mkv", "<url>");
        check(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Sintel&tr=udp://tracker.example.test:80",
            "<magnet>",
        );
        check("addon.example.test:8080 refused", "<host> refused");
        check("Sintel.2010.1080p.WEB refused", "<host> refused");
    }

    #[test]
    fn hashes_ids_and_secrets() {
        check(
            "hash 0123456789abcdef0123456789abcdef01234567 gone",
            "hash <hash> gone",
        );
        check(
            "hash ABCDEFGHIJKLMNOPQRSTUVWXYZ234567 gone",
            "hash <hash> gone",
        );
        check("imdb=tt1234567 tmdb:12345", "imdb=<title> <title>");
        check(
            "Authorization: Bearer abc.def",
            "Authorization: Bearer <secret>",
        );
        check(
            "api_key=s3cr3t&x=1 password: hunter2",
            "api_key=<secret>&x=1 password: <secret>",
        );
        check(
            "session a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6q7 expired",
            "session <secret> expired",
        );
        check("mail me@example.test now", "mail <email> now");
        check(
            r#"VPN interface "Home VPN" is down"#,
            r#"VPN interface "<name>" is down"#,
        );
    }

    #[test]
    fn paths_and_file_names_keep_only_the_extension() {
        check(
            r"can't open D:\Movies\Sintel (2010)\Sintel.2010.mkv (os error 5)",
            "can't open <file>.mkv (os error 5)",
        );
        check(
            r"can't access folder E:\Torrents\x: denied",
            "can't access folder <path>: denied",
        );
        check(r"\\nas\share\Sintel.mkv.", "<file>.mkv.");
        check(
            r"D:\Videos\Big Film (2010)\a.mkv failed to open; E:\Other Dir\x",
            "<file>.mkv failed to open; <path>",
        );
        check(r"open `D:\a\b.srt`: denied", "open `<file>.srt`: denied");
        check(r"~\Videos\a.srt", "<file>.srt");
        check(r#""D:\\Profiles\\Viewer\\y.json""#, r#""<file>.json""#);
        check(
            "open /home/viewer/Videos/Sintel.mkv failed",
            "open <file>.mkv failed",
        );
        check("open /var/tmp/x failed", "open <path> failed");
        check("file=Sintel.2010.1080p.mkv", "file=<file>.mkv");
    }

    #[test]
    fn ip_addresses_but_not_times_or_code() {
        check("cast to 192.168.1.20:8009 failed", "cast to <ip> failed");
        check(
            "peer [fe80::1%eth0]:6881 and fe80::1 and 2001:db8::7",
            "peer <ip> and <ip> and <ip>",
        );
        check("at 19:48:16 in 00:01:23", "at 19:48:16 in 00:01:23");
        check(
            "phoenix_torrent::rqbit and phoenix_store::JsonFileStore",
            "phoenix_torrent::rqbit and phoenix_store::JsonFileStore",
        );
    }

    #[test]
    fn plain_error_text_stays_readable() {
        for text in [
            "couldn't add torrent: error decoding torrent: missing field `info`",
            "Access is denied. (os error 5)",
            "#0 open (package:phoenix/features/a/b.dart:12:3)",
            "v1.5.0 on Windows 10.0 (Build 26300)",
            "HTTP status client error (404 Not Found) for url (<url>)",
            "2026-12-16 19:48:16Z ERROR downloads: e.g. this",
        ] {
            check(text, text);
        }
    }

    #[test]
    fn placeholders_survive_a_second_pass() {
        let once = strip_personal_data(
            r"D:\Movies\a.mkv https://addon.example.test/x 10.0.0.1 tt1234567 magnet:?xt=a111",
        );
        assert_eq!(strip_personal_data(&once), once);
    }
}
