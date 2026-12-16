//! Private, local diagnostic codes. No message, user input, tracing field,
//! machine metadata or timestamp is part of the on-disk or export format.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tracing::callsite::Identifier;
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::filter::{FilterExt, LevelFilter, filter_fn};
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

/// Maximum size of each of the two generations.
pub const DEFAULT_MAX_BYTES: u64 = 256 * 1024;
const TRACING_REPEAT_WINDOW: Duration = Duration::from_secs(600);

// The only vocabulary permitted on either side of the disk boundary.
// Always return a static label, never a slice of the input.
const AREAS: &[&str] = &[
    "app",
    "accounts",
    "browse",
    "cast",
    "catalog",
    "downloads",
    "home",
    "library",
    "load",
    "player",
    "settings",
    "show",
    "sources",
    "startup",
    "subtitles",
    "update",
    "ui",
    "storage",
    "stream",
];
const KINDS: &[&str] = &[
    "failed",
    "timeout",
    "network",
    "permission",
    "storage_full",
    "invalid_input",
    "not_found",
    "unavailable",
    "cancelled",
    "decode",
    "unexpected",
];

fn label(input: &str, allowed: &'static [&'static str]) -> Option<&'static str> {
    allowed.iter().copied().find(|&v| v == input)
}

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

#[derive(Clone, Copy)]
struct Entry {
    severity: Severity,
    area: &'static str,
    kind: &'static str,
}

impl Entry {
    fn line(self) -> String {
        let level = match self.severity {
            Severity::Error => "ERROR",
            Severity::Warning => "WARN",
        };
        format!("{level} {} {}\n", self.area, self.kind)
    }

    fn parse(line: &str) -> Option<Self> {
        let (level, rest) = line.split_once(' ')?;
        let (area, kind) = rest.split_once(' ')?;
        Some(Self {
            severity: match level {
                "ERROR" => Severity::Error,
                "WARN" => Severity::Warning,
                _ => return None,
            },
            area: label(area, AREAS)?,
            kind: label(kind, KINDS)?,
        })
    }
}

/// Counts of all entries and just the errors.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LogCounts {
    /// Entries including warnings.
    pub entries: usize,
    /// Entries marked ERROR.
    pub errors: usize,
}

/// A two-generation log. Every read, including Copy, decodes only complete
/// records. Incompatible files from older builds are discarded on startup.
#[derive(Debug)]
pub struct ErrorLog {
    path: PathBuf,
    old_path: PathBuf,
    max_bytes: u64,
    lock: Mutex<()>,
}

impl ErrorLog {
    /// Opens the log, retiring old free-text files even before the first event.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let old_path = path.with_extension("old.log");
        let log = Self {
            path,
            old_path,
            max_bytes: DEFAULT_MAX_BYTES,
            lock: Mutex::new(()),
        };
        for p in [&log.old_path, &log.path] {
            // Failure to clean up must not block startup. Reads still fail closed.
            let _ = log.read_file(p, |_| {});
        }
        log
    }

    /// The current log file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Append a diagnostic code. Even a malformed bridge caller can only
    /// select from the fixed vocabulary. Unknown inputs become generic codes.
    pub fn record(&self, severity: Severity, area: &str, kind: &str) -> Result<(), ErrorLogError> {
        let line = Entry {
            severity,
            area: label(area, AREAS).unwrap_or("app"),
            kind: label(kind, KINDS).unwrap_or("failed"),
        }
        .line();
        let len = line.len() as u64;
        if len > self.max_bytes {
            return Ok(());
        }
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let size = match fs::metadata(&self.path) {
            Ok(m) => m.len(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
            Err(e) => return Err(e.into()),
        };
        if size > self.max_bytes {
            remove(&self.path)?;
        } else if size > self.max_bytes - len {
            remove(&self.old_path)?;
            fs::rename(&self.path, &self.old_path)?;
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?
            .write_all(line.as_bytes())?;
        Ok(())
    }

    fn read_file(&self, path: &Path, visit: impl FnMut(Entry)) -> Result<(), ErrorLogError> {
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let mut bytes = Vec::new();
        file.take(self.max_bytes + 1).read_to_end(&mut bytes)?;
        let valid = (bytes.len() as u64 <= self.max_bytes)
            .then(|| std::str::from_utf8(&bytes).ok())
            .flatten()
            .filter(|s| s.is_empty() || s.ends_with('\n'))
            .and_then(|s| {
                s.split_terminator('\n')
                    .map(Entry::parse)
                    .collect::<Option<Vec<_>>>()
            });
        if let Some(entries) = valid {
            entries.into_iter().for_each(visit);
        } else {
            // Never export or rotate legacy messages, malformed or partial records.
            remove(path)?;
        }
        Ok(())
    }

    fn visit(&self, mut visit: impl FnMut(Entry)) -> Result<(), ErrorLogError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        for p in [&self.old_path, &self.path] {
            self.read_file(p, &mut visit)?;
        }
        Ok(())
    }

    /// Reconstruct the export exclusively from approved labels, oldest first.
    pub fn text(&self) -> Result<String, ErrorLogError> {
        let mut out = String::new();
        self.visit(|entry| out.push_str(&entry.line()))?;
        Ok(out)
    }

    /// Counts validated entries in both generations.
    pub fn counts(&self) -> Result<LogCounts, ErrorLogError> {
        let mut counts = LogCounts::default();
        self.visit(|entry| {
            counts.entries += 1;
            counts.errors += usize::from(entry.severity == Severity::Error);
        })?;
        Ok(counts)
    }

    /// Deletes both generations.
    pub fn clear(&self) -> Result<(), ErrorLogError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        remove(&self.old_path)?;
        remove(&self.path)?;
        Ok(())
    }
}

fn remove(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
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
        // Never visit event fields or format messages, even for an unknown target.
        let area = match meta.target().split("::").next() {
            Some("phoenix_sources") => "sources",
            Some("phoenix_catalog") => "catalog",
            Some("phoenix_torrent") => "stream",
            Some("phoenix_cast" | "phoenix_transcode") => "cast",
            Some("phoenix_store" | "phoenix_secrets") => "storage",
            Some("phoenix_trakt") => "accounts",
            Some("phoenix_subtitles") => "subtitles",
            Some("phoenix_update") => "update",
            _ => "app",
        };
        let _ = self.log.record(severity, area, "failed");
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
