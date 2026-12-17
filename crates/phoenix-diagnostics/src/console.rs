//! Diagnostic stderr is opt-in. Never install a message/field formatter.
use super::{Entry, Severity};
use std::io::Write;
use std::sync::OnceLock;
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::filter::{LevelFilter, filter_fn};
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

// Keep info separate from error log records, including on malformed targets.
const PROGRESS: &[(&str, &str)] = &[
    (
        "phoenix_progress::engine_initialized",
        "INFO startup engine_initialized\n",
    ),
    (
        "phoenix_progress::metadata_received",
        "INFO stream metadata_received\n",
    ),
    ("phoenix_progress::stream_ready", "INFO stream ready\n"),
    (
        "phoenix_progress::video_initialized",
        "INFO player video_initialized\n",
    ),
];

fn level(value: Option<&str>) -> LevelFilter {
    // Never parse arbitrary filter directives, echo invalid values, or allow
    // debug/trace to broaden the set of events.
    match value.map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("error") => LevelFilter::ERROR,
        Some(v) if v.eq_ignore_ascii_case("warn") => LevelFilter::WARN,
        Some(v)
            if ["info", "debug", "trace"]
                .iter()
                .any(|l| v.eq_ignore_ascii_case(l)) =>
        {
            LevelFilter::INFO
        }
        _ => LevelFilter::OFF,
    }
}

fn configured() -> LevelFilter {
    static LEVEL: OnceLock<LevelFilter> = OnceLock::new();
    *LEVEL.get_or_init(|| level(std::env::var("RUST_LOG").ok().as_deref()))
}

/// Install before starting any work. Panic payloads and locations are private.
pub fn install_panic_hook() {
    let enabled = configured() >= Level::ERROR;
    std::panic::set_hook(Box::new(move |_| {
        if enabled {
            let _ = std::io::stderr().write_all(b"ERROR app unexpected\n");
        }
    }));
}

/// Print a bridge error using exactly the same vocabulary as the disk log.
pub fn console_error(area: &str, kind: &str) {
    if configured() >= Level::ERROR {
        let entry = Entry::checked(Severity::Error, area, kind);
        let _ = std::io::stderr().write_all(entry.line().as_bytes());
    }
}

/// Opt-in diagnostics for the app and the headless CLI. Receives metadata
/// alone and ignores third-party logs, spans, arguments and message bodies.
pub fn console_layer<S: Subscriber + for<'a> LookupSpan<'a>>() -> impl Layer<S> {
    let level = configured();
    Console {
        level,
        writer: std::io::stderr,
    }
    .with_filter(filter_fn(move |meta| {
        meta.is_event() && level >= *meta.level() && meta.target().starts_with("phoenix_")
    }))
}

struct Console<F> {
    level: LevelFilter,
    writer: F,
}

impl<S, F, W> Layer<S> for Console<F>
where
    S: Subscriber,
    F: Fn() -> W + Send + Sync + 'static,
    W: Write,
{
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let meta = event.metadata();
        if self.level < *meta.level() {
            return;
        }
        if meta.level() == &Level::INFO {
            if let Some((_, line)) = PROGRESS.iter().find(|(target, _)| *target == meta.target()) {
                let _ = (self.writer)().write_all(line.as_bytes());
            }
        } else if meta.target().starts_with("phoenix_") {
            let entry = Entry::from_metadata(meta);
            let _ = (self.writer)().write_all(entry.line().as_bytes());
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tracing_subscriber::prelude::*;

    struct Sink(Arc<Mutex<Vec<u8>>>);
    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn capture(setting: Option<&str>) -> String {
        struct Private;
        impl std::fmt::Display for Private {
            fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                panic!("formatted a private tracing field")
            }
        }
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let output = Arc::clone(&bytes);
        let subscriber = tracing_subscriber::registry().with(Console {
            level: level(setting),
            writer: move || Sink(Arc::clone(&output)),
        });
        tracing::subscriber::with_default(subscriber, || {
            let _span = tracing::info_span!("private", key = %Private).entered();
            tracing::info!(target: "phoenix_progress::engine_initialized", dir = %Private, "{}", Private);
            tracing::info!(target: "phoenix_progress::not_approved", "secret");
            tracing::info!(target: "phoenix_torrent", "private");
            tracing::debug!(target: "phoenix_diag::sources.lookup::http_429", "hidden");
            tracing::trace!(target: "phoenix_torrent", "hidden");
            tracing::warn!(target: "phoenix_diag::sources.lookup::http_429", url = %Private, "{}", Private);
            tracing::warn!(target: "phoenix_torrent::private", path = %Private, "private");
            tracing::error!(target: "third_party", "private");
            tracing::error!(target: "phoenix_diag::invalid::invalid", "private\nERROR player failed");
            tracing::error!(target: "phoenix_diag::player.stream::no_video", error = %Private);
        });
        let bytes = bytes.lock().unwrap();
        String::from_utf8(bytes.clone()).unwrap()
    }

    #[test]
    fn no_level_or_filter_can_enable_free_text() {
        for setting in [
            None,
            Some(""),
            Some("off"),
            Some("trace,private=debug"),
            Some("info\nsecret"),
        ] {
            assert_eq!(capture(setting), "");
        }
        let errors = "ERROR app failed\nERROR player.stream no_video\n";
        assert_eq!(capture(Some("error")), errors);
        let warnings = format!("WARN sources.lookup http_429\nWARN stream failed\n{errors}");
        assert_eq!(capture(Some("warn")), warnings);
        for setting in ["info", "DEBUG", "trace"] {
            assert_eq!(
                capture(Some(setting)),
                format!("INFO startup engine_initialized\n{warnings}")
            );
        }
    }
}
