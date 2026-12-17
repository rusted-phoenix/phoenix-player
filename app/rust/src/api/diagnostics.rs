//! The on-device error log (`phoenix-diagnostics`): the UI writes the errors it
//! shows, the app's own warnings arrive through tracing, and Settings can copy,
//! open or clear it. Nothing is sent anywhere.

use super::types::ErrorLogStatusItem;
use anyhow::{Context, Result};
use phoenix_diagnostics::{ErrorLog, Severity};
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// File name of the error log in the data folder.
const ERROR_LOG_FILE: &str = "errors.log";

static ERROR_LOG: OnceLock<Arc<ErrorLog>> = OnceLock::new();

/// Opens the error log in `data_root` (once; later calls return the first one).
#[flutter_rust_bridge::frb(ignore)]
pub(crate) fn open_error_log(data_root: &Path) -> Arc<ErrorLog> {
    Arc::clone(ERROR_LOG.get_or_init(|| Arc::new(ErrorLog::new(data_root.join(ERROR_LOG_FILE)))))
}

fn error_log() -> Result<&'static Arc<ErrorLog>> {
    ERROR_LOG.get().context("init_app() has not been called")
}

/// Records only an app area and a failure category. Unknown codes are
/// replaced in Rust. No error text or stack is accepted.
#[flutter_rust_bridge::frb(sync)]
pub fn log_error(area: String, kind: String) -> Result<()> {
    phoenix_diagnostics::console_error(&area, &kind);
    if let Some(log) = ERROR_LOG.get() {
        log.record(Severity::Error, &area, &kind)?;
    }
    Ok(())
}

/// A fixed console milestone. No playback information is accepted or saved.
#[flutter_rust_bridge::frb(sync)]
pub fn video_initialized() {
    tracing::info!(target: "phoenix_progress::video_initialized", "video initialized");
}

/// Recent diagnostic codes and suggested checks, empty when nothing was logged.
#[flutter_rust_bridge::frb(sync)]
pub fn error_log_text() -> Result<String> {
    let report = error_log()?.report()?;
    if report.is_empty() {
        return Ok(report);
    }
    let version = env!("PHOENIX_APP_VERSION");
    Ok(format!(
        "Diagnostics v2 | exported by Phoenix Player {version}\n{report}"
    ))
}

/// How many entries the error log holds, and how many are errors.
#[flutter_rust_bridge::frb(sync)]
pub fn error_log_status() -> Result<ErrorLogStatusItem> {
    let counts = error_log()?.counts()?;
    Ok(ErrorLogStatusItem {
        entries: u32::try_from(counts.entries).unwrap_or(u32::MAX),
        errors: u32::try_from(counts.errors).unwrap_or(u32::MAX),
    })
}

/// Deletes every entry of the error log.
#[flutter_rust_bridge::frb(sync)]
pub fn clear_error_log() -> Result<()> {
    Ok(error_log()?.clear()?)
}

/// Opens the folder holding the error log in the OS file manager (desktop).
#[flutter_rust_bridge::frb(sync)]
pub fn open_error_log_folder() -> Result<()> {
    let log = error_log()?;
    let dir = log.path().parent().context("error log has no folder")?;
    super::app::reveal_dir(dir)
}
