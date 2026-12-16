//! The on-device error log (`phoenix-diagnostics`): the UI writes the errors it
//! shows, the app's own warnings arrive through tracing, and Settings can copy,
//! open or clear it. Nothing is sent anywhere.

use super::types::ErrorLogStatusItem;
use anyhow::{Context, Result};
use phoenix_diagnostics::{ErrorLog, Severity};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// File name of the error log in the data folder.
const ERROR_LOG_FILE: &str = "errors.log";

static ERROR_LOG: OnceLock<Arc<ErrorLog>> = OnceLock::new();

/// Opens the error log in `data_root` (once; later calls return the first one).
#[flutter_rust_bridge::frb(ignore)]
pub(crate) fn open_error_log(data_root: &Path) -> Arc<ErrorLog> {
    Arc::clone(
        ERROR_LOG
            .get_or_init(|| Arc::new(ErrorLog::new(data_root.join(ERROR_LOG_FILE), home_dir()))),
    )
}

fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).map(PathBuf::from)
}

fn error_log() -> Result<&'static Arc<ErrorLog>> {
    ERROR_LOG.get().context("init_app() has not been called")
}

/// Adds an error the user saw: `source` says where (`downloads`, `settings`),
/// `message` is the text shown, `detail` the full error (cause chain, stack).
/// Does nothing before `init_app`.
#[flutter_rust_bridge::frb(sync)]
pub fn log_error(source: String, message: String, detail: Option<String>) -> Result<()> {
    let Some(log) = ERROR_LOG.get() else {
        return Ok(());
    };
    log.record(Severity::Error, &source, &message, detail.as_deref())?;
    Ok(())
}

/// The whole error log as text, oldest first (empty when nothing was logged).
#[flutter_rust_bridge::frb(sync)]
pub fn error_log_text() -> Result<String> {
    Ok(error_log()?.text()?)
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
