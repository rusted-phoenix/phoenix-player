//! Local error log for Phoenix Player.
//!
//! Errors the user saw (sent from the UI through the bridge) and the app's own
//! `WARN`/`ERROR` tracing events go to one plain-text file on the device, so a
//! user can copy it into a bug report later. Nothing is sent anywhere.
//!
//! A log may be pasted into a public bug report, so it holds no user data and
//! nothing about addons ([`redact`]): addresses, magnet links, info-hashes,
//! paths, file names, IP and e-mail addresses, secrets, title ids and the user's
//! name become placeholders (`<url>`, `<file>.mkv`, ...), both when an entry is
//! written and again when the log is read for copying ([`ErrorLog::text`]), so
//! entries from older versions come out clean too. The file is capped at
//! [`DEFAULT_MAX_BYTES`]; when full it moves to `<name>.old.log` (one generation)
//! and a new file starts.

mod redact;

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use regex::Regex;
use tracing::callsite::Identifier;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::filter::{FilterExt, LevelFilter, filter_fn};
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

/// Size at which the log moves to `<name>.old.log` (256 KiB).
pub const DEFAULT_MAX_BYTES: u64 = 256 * 1024;
/// Longest detail kept per entry, in bytes.
const MAX_DETAIL_BYTES: usize = 4 * 1024;
/// Most detail lines kept per entry.
const MAX_DETAIL_LINES: usize = 40;
/// A tracing event from the same place in the code is written at most once
/// in this window, so a warning repeated per title or per poll can't fill
/// the log.
const TRACING_REPEAT_WINDOW: Duration = Duration::from_secs(10 * 60);

/// Errors from reading or writing the log file.
#[derive(Debug, thiserror::Error)]
pub enum ErrorLogError {
    /// The log file or its folder could not be read or written.
    #[error("error log I/O: {0}")]
    Io(#[from] std::io::Error),
}

/// How serious an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Something failed.
    Error,
    /// Something went wrong but the app carried on.
    Warning,
}

impl Severity {
    fn label(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warning => "WARN",
        }
    }
}

/// Entry counts of the log ([`ErrorLog::counts`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LogCounts {
    /// Every entry, errors and warnings.
    pub entries: usize,
    /// Entries marked `ERROR`.
    pub errors: usize,
}

/// The on-device error log file (see the crate docs).
#[derive(Debug)]
pub struct ErrorLog {
    path: PathBuf,
    old_path: PathBuf,
    /// The home folder in each slash style (see [`home_patterns`]).
    home: Vec<(Regex, &'static str)>,
    max_bytes: u64,
    lock: Mutex<()>,
}

impl ErrorLog {
    /// A log at `path` (created on the first entry). `home` is the user's home
    /// folder, written as `~` in entries; `None` or a very short path (`/`) is
    /// left alone.
    pub fn new(path: impl Into<PathBuf>, home: Option<PathBuf>) -> Self {
        let path = path.into();
        let stem = path
            .file_stem()
            .map_or_else(|| "errors".to_owned(), |s| s.to_string_lossy().into_owned());
        let old_path = path.with_file_name(format!("{stem}.old.log"));
        let home = home
            .map(|h| h.to_string_lossy().trim_end_matches(['/', '\\']).to_owned())
            .map(|h| home_patterns(&h))
            .unwrap_or_default();
        Self {
            path,
            old_path,
            home,
            max_bytes: DEFAULT_MAX_BYTES,
            lock: Mutex::new(()),
        }
    }

    /// Changes the size cap (for tests).
    #[must_use]
    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes.max(1);
        self
    }

    /// The current log file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends one entry: `source` says where it happened (`downloads`,
    /// `phoenix_sources`), `message` is one line, `detail` optional extra lines
    /// (cause chain, stack). All of it is shortened by [`redact`] first.
    pub fn record(
        &self,
        severity: Severity,
        source: &str,
        message: &str,
        detail: Option<&str>,
    ) -> Result<(), ErrorLogError> {
        let entry = self.format_entry(severity, source, message, detail);
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let size = fs::metadata(&self.path).map_or(0, |m| m.len());
        if size > 0 && size + entry.len() as u64 > self.max_bytes {
            let _ = fs::remove_file(&self.old_path);
            fs::rename(&self.path, &self.old_path)?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(entry.as_bytes())?;
        Ok(())
    }

    /// The whole log, older file first, with personal data stripped again
    /// ([`redact`], covers entries written by older versions); empty when
    /// nothing was logged. This is what the user copies.
    pub fn text(&self) -> Result<String, ErrorLogError> {
        Ok(redact_with(&self.raw_text()?, &self.home))
    }

    /// The log files as they are on disk, older first.
    fn raw_text(&self) -> Result<String, ErrorLogError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = String::new();
        for p in [&self.old_path, &self.path] {
            match fs::read(p) {
                Ok(bytes) => out.push_str(&String::from_utf8_lossy(&bytes)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(out)
    }

    /// How many entries the log holds (errors and warnings).
    pub fn entry_count(&self) -> Result<usize, ErrorLogError> {
        Ok(self.counts()?.entries)
    }

    /// How many entries the log holds, and how many of them are errors.
    pub fn counts(&self) -> Result<LogCounts, ErrorLogError> {
        let text = self.raw_text()?;
        let mut counts = LogCounts::default();
        for line in text
            .lines()
            .filter(|l| l.as_bytes().first().is_some_and(u8::is_ascii_digit))
        {
            counts.entries += 1;
            // `YYYY-MM-DD HH:MM:SSZ LEVEL source: message`
            if line.split_whitespace().nth(2) == Some(Severity::Error.label()) {
                counts.errors += 1;
            }
        }
        Ok(counts)
    }

    /// Deletes every entry.
    pub fn clear(&self) -> Result<(), ErrorLogError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        for p in [&self.old_path, &self.path] {
            match fs::remove_file(p) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    fn format_entry(
        &self,
        severity: Severity,
        source: &str,
        message: &str,
        detail: Option<&str>,
    ) -> String {
        let home = self.home.as_slice();
        let message = redact_with(&single_line(message), home);
        let source = single_line(source);
        let mut entry = format!(
            "{} {:<5} {source}: {message}\n",
            utc_timestamp(SystemTime::now()),
            severity.label()
        );
        // A detail that only repeats the message adds nothing.
        let detail = detail
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(|d| redact_with(truncate(d, MAX_DETAIL_BYTES), home))
            .filter(|d| d.trim() != message.trim());
        if let Some(detail) = detail {
            for line in detail
                .lines()
                .filter(|l| !l.trim().is_empty())
                .take(MAX_DETAIL_LINES)
            {
                entry.push_str("    ");
                entry.push_str(line.trim_end());
                entry.push('\n');
            }
        }
        entry
    }
}

/// Strips user data and anything about addons from `text`: the home folder
/// and the user's name (taken from `home`), then every address, magnet link,
/// info-hash, path, file name (only a media file's extension stays: `<file>.mkv`),
/// IP and e-mail address, secret and title id (see `redact.rs`).
pub fn redact(text: &str, home: Option<&str>) -> String {
    redact_with(text, &home.map(home_patterns).unwrap_or_default())
}

/// Patterns for `home` written with `\`, `/` and `\\` (JSON) separators, each
/// matching only the whole folder (`C:\Users\Al` must not turn `C:\Users\Alice`
/// into `~ice`), then the user's name on its own (the folder's last part).
/// Nothing for a root-like home (`/`, `C:`).
fn home_patterns(home: &str) -> Vec<(Regex, &'static str)> {
    if home.len() < 3 {
        return Vec::new();
    }
    let mut patterns: Vec<(Regex, &'static str)> = [
        home.to_owned(),
        home.replace('\\', "/"),
        home.replace('\\', "\\\\"),
    ]
    .iter()
    .filter_map(|v| {
        Regex::new(&format!(
            r"(?i){}(?P<after>[^\p{{L}}\p{{N}}_.\-]|$)",
            regex::escape(v)
        ))
        .ok()
        .map(|re| (re, "~${after}"))
    })
    .collect();
    let name = home.rsplit(['\\', '/']).next().unwrap_or_default();
    if name.chars().count() >= 3 {
        if let Ok(re) = Regex::new(&format!(r"(?i)\b{}\b", regex::escape(name))) {
            patterns.push((re, "<user>"));
        }
    }
    patterns
}

fn redact_with(text: &str, home: &[(Regex, &'static str)]) -> String {
    let mut out = text.to_owned();
    // The whole folder first (`~`), then the name on its own (`<user>`).
    for (re, with) in home {
        out = re.replace_all(&out, *with).into_owned();
    }
    redact::strip_personal_data(&out)
}

fn single_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// `YYYY-MM-DD HH:MM:SSZ` in UTC.
fn utc_timestamp(at: SystemTime) -> String {
    let secs = at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Days since 1970-01-01 to a (year, month, day) date (H. Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    // In range by construction: d is 1..=31, m is 1..=12.
    (
        y,
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

/// A tracing layer that writes the app's own (`phoenix*` targets) `WARN` and
/// `ERROR` events to `log`. Other crates' events (librqbit, reqwest) are left out.
pub fn tracing_layer<S>(log: Arc<ErrorLog>) -> impl Layer<S>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    let ours = filter_fn(|meta| meta.target().starts_with("phoenix"));
    ErrorLogLayer {
        log,
        last_written: Mutex::new(HashMap::new()),
    }
    .with_filter(LevelFilter::WARN.and(ours))
}

struct ErrorLogLayer {
    log: Arc<ErrorLog>,
    /// When each event callsite was last written ([`TRACING_REPEAT_WINDOW`]).
    last_written: Mutex<HashMap<Identifier, Instant>>,
}

impl ErrorLogLayer {
    /// Whether an event from `callsite` may be written now (and notes it).
    fn should_write(&self, callsite: Identifier) -> bool {
        let now = Instant::now();
        let mut last = self.last_written.lock().unwrap_or_else(|e| e.into_inner());
        match last.get(&callsite) {
            Some(at) if now.duration_since(*at) < TRACING_REPEAT_WINDOW => false,
            _ => {
                last.insert(callsite, now);
                true
            }
        }
    }
}

impl<S: Subscriber> Layer<S> for ErrorLogLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let meta = event.metadata();
        if !self.should_write(meta.callsite()) {
            return;
        }
        let severity = if *meta.level() == Level::ERROR {
            Severity::Error
        } else {
            Severity::Warning
        };
        let mut fields = FieldText::default();
        event.record(&mut fields);
        let mut message = fields.message;
        if !fields.rest.is_empty() {
            if !message.is_empty() {
                message.push(' ');
            }
            message.push_str(&fields.rest.join(" "));
        }
        // Writing the log must never log (no tracing calls in `record`).
        let _ = self.log.record(severity, meta.target(), &message, None);
    }
}

#[derive(Default)]
struct FieldText {
    message: String,
    rest: Vec<String>,
}

impl Visit for FieldText {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = value.to_owned();
        } else {
            self.rest.push(format!("{}={value}", field.name()));
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        } else {
            self.rest.push(format!("{}={value:?}", field.name()));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use tracing_subscriber::prelude::*;

    fn temp_log(name: &str) -> (PathBuf, ErrorLog) {
        let dir =
            std::env::temp_dir().join(format!("phoenix-diagnostics-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("errors.log");
        let log = ErrorLog::new(&path, Some(PathBuf::from(r"D:\Profiles\Viewer")));
        (dir, log)
    }

    #[test]
    fn redacts_home_urls_credentials_and_magnets() {
        let home = Some(r"D:\Profiles\Viewer");
        let text = r#"open D:\Profiles\Viewer\Videos\a.mkv and d:/profiles/viewer/x and "D:\\Profiles\\Viewer\\y" as viewer via https://addon.example.test/secretkey123/stream/movie/tt1.json?x=1 or http://user:pw@host.example.test:8080/ or https://bare.example.test and magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Sintel stremio://addon.example.test/key/manifest.json"#;
        let out = redact(text, home);
        assert_eq!(
            out,
            r#"open <file>.mkv and <path> "<path>" as <user> via <url> or <url> or <url> and <magnet> <url>"#
        );
        for gone in [
            "iewer",
            "example",
            "secretkey",
            "user:pw",
            "Sintel",
            "0123",
            "key/",
        ] {
            assert!(!out.contains(gone), "{gone} in {out}");
        }
    }

    #[test]
    fn parallel_writers_across_rotation_never_tear_an_entry() {
        let (dir, log) = temp_log("parallel");
        let log = Arc::new(log.with_max_bytes(8 * 1024));
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let log = Arc::clone(&log);
                std::thread::spawn(move || {
                    for i in 0..200 {
                        log.record(
                            Severity::Error,
                            "stress",
                            &format!("thread {t} entry {i}"),
                            Some("line one\nline two"),
                        )
                        .unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert!(fs::metadata(log.path()).unwrap().len() <= 8 * 1024);
        let text = log.text().unwrap();
        let mut expect_detail = 0;
        for line in text.lines() {
            if expect_detail > 0 {
                assert!(line.starts_with("    line "), "torn entry: {line:?}");
                expect_detail -= 1;
            } else {
                assert!(
                    line.as_bytes()[0].is_ascii_digit() && line.contains("ERROR stress: thread "),
                    "torn entry: {line:?}"
                );
                expect_detail = 2;
            }
        }
        assert_eq!(expect_detail, 0);
        assert_eq!(log.counts().unwrap().errors, log.counts().unwrap().entries);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn huge_and_multibyte_details_are_cut_on_a_char_boundary() {
        let (dir, log) = temp_log("multibyte");
        let detail = "é🎬".repeat(5000) + "\n" + &"x\n".repeat(500);
        log.record(Severity::Error, "test", &"ü".repeat(100), Some(&detail))
            .unwrap();
        let text = log.text().unwrap();
        assert!(text.len() < 5 * 1024, "{}", text.len());
        assert!(text.lines().count() <= 1 + MAX_DETAIL_LINES);
        assert_eq!(log.entry_count().unwrap(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn redaction_survives_odd_homes_and_addresses() {
        // Regex metacharacters in the home folder are taken literally; the other
        // folder is a path of its own.
        let out = redact(
            r"C:\Users\a.b (c)+\x C:\Users\aXb (c)+\x",
            Some(r"C:\Users\a.b (c)+"),
        );
        assert_eq!(out, "<path> <path>", "{out}");
        // No home, or a root-like one: nothing but addresses change.
        assert_eq!(redact("/ is root", Some("/")), "/ is root");
        assert_eq!(redact("plain text", None), "plain text");
        let out = redact(
            "a (https://addon.example.test/key/manifest.json) b [http://[::1]:8080/x] c https://host.example.test:443 d",
            None,
        );
        assert_eq!(out, "a (<url>) b [<url>] c <url> d");
        // A magnet inside a URL query goes with it.
        let out = redact("https://x.example.test/?m=magnet:?xt=urn:btih:a111", None);
        assert_eq!(out, "<url>");
    }

    #[test]
    fn home_is_only_replaced_as_a_whole_folder() {
        // `Al` is too short to be taken out on its own; the folders still go.
        let out = redact(
            r"D:\Profiles\Al\a.mkv D:\Profiles\Alice\b.mkv D:\Profiles\Al Al",
            Some(r"D:\Profiles\Al"),
        );
        assert_eq!(out, "<file>.mkv <file>.mkv ~ Al", "{out}");
        // A longer user name is taken out wherever it stands, as a whole word.
        // (A folder name may hold spaces, so a path runs up to the next quote
        // or known file name: `~/x and` above loses its "and".)
        let out = redact(
            "viewer@ or Viewer, not Viewers",
            Some(r"D:\Profiles\Viewer"),
        );
        assert_eq!(out, "<user>@ or <user>, not Viewers", "{out}");
    }

    #[test]
    fn copy_strips_entries_written_before_this_redaction() {
        let (dir, log) = temp_log("old-entries");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            log.path(),
            "2026-01-01 00:00:00Z ERROR sources: failed for https://addon.example.test/…\n    at D:\\Torrents\\Sintel (2010)\\Sintel.mkv\n",
        )
        .unwrap();
        let text = log.text().unwrap();
        assert_eq!(
            text,
            "2026-01-01 00:00:00Z ERROR sources: failed for <url>\n    at <file>.mkv\n"
        );
        assert_eq!(log.counts().unwrap().errors, 1);
        drop(log);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn counts_errors_apart_from_warnings() {
        let (dir, log) = temp_log("counts");
        log.record(Severity::Error, "downloads", "bad", None)
            .unwrap();
        log.record(Severity::Warning, "phoenix_sources", "ERROR in text", None)
            .unwrap();
        assert_eq!(
            log.counts().unwrap(),
            LogCounts {
                entries: 2,
                errors: 1
            }
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_repeated_warning_is_written_once() {
        let (dir, log) = temp_log("repeat-warn");
        let log = Arc::new(log);
        let subscriber = tracing_subscriber::registry().with(tracing_layer(Arc::clone(&log)));
        tracing::subscriber::with_default(subscriber, || {
            for imdb in ["tt0000001", "tt0000002", "tt0000003"] {
                tracing::warn!(target: "phoenix_sources", imdb, "stremio movie source query failed");
            }
            tracing::warn!(target: "phoenix_sources", "another warning");
        });
        assert_eq!(log.entry_count().unwrap(), 2, "{}", log.text().unwrap());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detail_that_repeats_the_message_is_left_out() {
        let (dir, log) = temp_log("repeat");
        log.record(
            Severity::Error,
            "downloads",
            "bad torrent",
            Some("bad torrent\n"),
        )
        .unwrap();
        assert_eq!(
            log.text().unwrap().lines().count(),
            1,
            "{}",
            log.text().unwrap()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn records_reads_counts_and_clears_entries() {
        let (dir, log) = temp_log("basic");
        assert_eq!(log.text().unwrap(), "");
        assert_eq!(log.entry_count().unwrap(), 0);
        log.record(
            Severity::Error,
            "downloads",
            "couldn't add torrent:\nbad data",
            Some(r"Caused by: D:\Profiles\Viewer\x.torrent"),
        )
        .unwrap();
        log.record(Severity::Warning, "phoenix_sources", "addon failed", None)
            .unwrap();
        let text = log.text().unwrap();
        assert_eq!(log.entry_count().unwrap(), 2, "{text}");
        let first = text.lines().next().unwrap();
        assert!(
            first.ends_with("ERROR downloads: couldn't add torrent: bad data"),
            "{first}"
        );
        assert!(
            first.as_bytes()[0].is_ascii_digit() && first.contains('Z'),
            "{first}"
        );
        assert!(text.contains("    Caused by: <file>.torrent"), "{text}");
        assert!(
            text.contains("WARN  phoenix_sources: addon failed"),
            "{text}"
        );
        log.clear().unwrap();
        assert_eq!(log.entry_count().unwrap(), 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn full_log_moves_to_old_file_and_both_are_read() {
        let (dir, log) = temp_log("rotate");
        let log = log.with_max_bytes(300);
        for i in 0..10 {
            log.record(
                Severity::Error,
                "test",
                &format!("entry number {i} {}", "x".repeat(40)),
                None,
            )
            .unwrap();
        }
        assert!(fs::metadata(log.path()).unwrap().len() <= 300);
        assert!(dir.join("errors.old.log").exists());
        let text = log.text().unwrap();
        assert!(text.contains("entry number 9"), "{text}");
        assert!(!text.contains("entry number 0 "), "{text}");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn tracing_layer_keeps_only_our_warnings_and_errors() {
        let (dir, log) = temp_log("layer");
        let log = Arc::new(log);
        let subscriber = tracing_subscriber::registry().with(tracing_layer(Arc::clone(&log)));
        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(target: "phoenix_sources", provider = "https://addon.example.test/key", "stremio movie source query failed");
            tracing::error!(target: "phoenix_torrent::rqbit", "disk full");
            tracing::info!(target: "phoenix_sources", "just info");
            tracing::warn!(target: "librqbit::peer", "noisy peer");
        });
        let text = log.text().unwrap();
        assert_eq!(log.entry_count().unwrap(), 2, "{text}");
        assert!(
            text.contains(
                "WARN  phoenix_sources: stremio movie source query failed provider=<url>"
            ),
            "{text}"
        );
        assert!(
            text.contains("ERROR phoenix_torrent::rqbit: disk full"),
            "{text}"
        );
        assert!(
            !text.contains("noisy") && !text.contains("just info"),
            "{text}"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn timestamps_are_utc_calendar_dates() {
        assert_eq!(utc_timestamp(UNIX_EPOCH), "1970-01-01 00:00:00Z");
        let t = UNIX_EPOCH + std::time::Duration::from_secs(1_797_449_052);
        assert_eq!(utc_timestamp(t), "2026-12-16 19:24:12Z");
        let leap = UNIX_EPOCH + std::time::Duration::from_secs(951_782_400);
        assert_eq!(utc_timestamp(leap), "2000-02-29 00:00:00Z");
    }
}
