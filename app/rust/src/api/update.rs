//! Update check against the project's GitHub Releases and in-app update downloads
//! (`phoenix-update`, ADR 0013 + 0032).

use super::app::{run, state};
use anyhow::Result;
use phoenix_update::{
    check_for_update as check, install_method, is_installed_windows_copy, platform_asset,
    GitHubReleases, InstallMethod, ReleaseFeed, UpdateDownloader, UpdateError, UpdateStatus,
    Version,
};
use std::path::PathBuf;
use std::sync::Mutex;

/// How an available update can be installed on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateInstallMethod {
    /// Only by hand: open the release page.
    ReleasePage,
    /// Download the installer, then run it silently and quit (Windows).
    WindowsInstaller,
    /// Download the APK, then hand it to the system installer (Android).
    AndroidPackage,
    /// Ask Sparkle to install it (macOS).
    Sparkle,
}

impl From<InstallMethod> for UpdateInstallMethod {
    fn from(method: InstallMethod) -> Self {
        match method {
            InstallMethod::ReleasePage => Self::ReleasePage,
            InstallMethod::WindowsInstaller => Self::WindowsInstaller,
            InstallMethod::AndroidPackage => Self::AndroidPackage,
            InstallMethod::Sparkle => Self::Sparkle,
        }
    }
}

/// Result of an update check.
#[derive(Debug, Clone)]
pub struct UpdateCheckItem {
    /// A newer release than the running app is published.
    pub update_available: bool,
    /// Newest published release version (`1.2.3`), if there is one.
    pub latest_version: Option<String>,
    /// github.com release page to open when an update is available.
    pub release_url: Option<String>,
    /// How the available update can be installed (`ReleasePage` when none is available).
    pub install_method: UpdateInstallMethod,
    /// What is new in `latest_version`, as Markdown in English. Not signed: text only.
    pub release_notes: Option<String>,
}

/// Whether this copy of the app can be updated by the Windows installer.
fn installed_copy() -> bool {
    std::env::current_exe().is_ok_and(|exe| is_installed_windows_copy(&exe))
}

/// Asks GitHub Releases whether a version newer than `current_version`
/// (`1.2.3` or `1.2.3+45`) is published. Errors on network failures and rate limits;
/// no published release (or a private repository) counts as up to date.
pub async fn check_for_update(current_version: String) -> Result<UpdateCheckItem> {
    run(async move {
        let feed = GitHubReleases::from_env()?;
        let item = match check(&feed, &current_version).await? {
            UpdateStatus::Available(release) => UpdateCheckItem {
                update_available: true,
                latest_version: Some(release.version.to_string()),
                install_method: install_method(
                    &release,
                    std::env::consts::OS,
                    std::env::consts::ARCH,
                    installed_copy(),
                )
                .into(),
                release_url: Some(release.url),
                release_notes: release.notes,
            },
            UpdateStatus::UpToDate { latest } => UpdateCheckItem {
                update_available: false,
                latest_version: latest.as_ref().map(|r| r.version.to_string()),
                release_url: None,
                install_method: UpdateInstallMethod::ReleasePage,
                release_notes: latest.and_then(|r| r.notes),
            },
        };
        Ok(item)
    })
    .await
}

/// Where an in-app update download stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateDownloadPhase {
    /// Nothing started.
    Idle,
    /// Checking the signed update list.
    Verifying,
    /// Downloading the file.
    Downloading,
    /// Downloaded and verified: `path` is ready to install.
    Ready,
    /// Stopped: see `failure`.
    Failed,
}

/// Why an in-app update download stopped (translated in Dart).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateFailure {
    /// No connection, timeout, or GitHub answered with an error.
    Network,
    /// The signature, the update list or the file's checksum didn't match.
    Verification,
    /// The file couldn't be saved (disk full, no permission).
    Storage,
    /// Nothing newer to install, or no file for this device.
    NotAvailable,
}

/// Progress of the in-app update download.
#[derive(Debug, Clone)]
pub struct UpdateDownloadStatus {
    /// Current phase.
    pub phase: UpdateDownloadPhase,
    /// Version being downloaded (`1.2.3`).
    pub version: Option<String>,
    /// Bytes downloaded so far.
    pub downloaded: u64,
    /// File size in bytes (0 until known).
    pub total: u64,
    /// The verified file, when `phase` is `Ready`.
    pub path: Option<String>,
    /// Why it stopped, when `phase` is `Failed`.
    pub failure: Option<UpdateFailure>,
}

impl UpdateDownloadStatus {
    const IDLE: Self = Self {
        phase: UpdateDownloadPhase::Idle,
        version: None,
        downloaded: 0,
        total: 0,
        path: None,
        failure: None,
    };
}

static DOWNLOAD: Mutex<UpdateDownloadStatus> = Mutex::new(UpdateDownloadStatus::IDLE);

fn set_status(change: impl FnOnce(&mut UpdateDownloadStatus)) {
    // A poisoned lock only means a panic mid-update; the data is still usable.
    let mut status = DOWNLOAD.lock().unwrap_or_else(|e| e.into_inner());
    change(&mut status);
}

/// The in-app update download's progress (poll it while it runs).
pub fn update_download_status() -> UpdateDownloadStatus {
    DOWNLOAD.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn failure_of(error: &UpdateError) -> UpdateFailure {
    match error {
        UpdateError::Http(_) | UpdateError::Status(_) => UpdateFailure::Network,
        UpdateError::Signature | UpdateError::Manifest(_) | UpdateError::Mismatch => {
            UpdateFailure::Verification
        }
        UpdateError::Io(_) => UpdateFailure::Storage,
        UpdateError::Json(_) | UpdateError::InvalidVersion(_) | UpdateError::NoAsset => {
            UpdateFailure::NotAvailable
        }
    }
}

/// Starts downloading the newest release's file for this device into `dir` (the app's
/// cache folder) in the background, after checking the signed update list. Returns at
/// once; poll [`update_download_status`]. Does nothing while a download is running.
pub fn start_update_download(current_version: String, dir: String) -> Result<()> {
    {
        let mut status = DOWNLOAD.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(
            status.phase,
            UpdateDownloadPhase::Verifying | UpdateDownloadPhase::Downloading
        ) {
            return Ok(());
        }
        *status = UpdateDownloadStatus {
            phase: UpdateDownloadPhase::Verifying,
            ..UpdateDownloadStatus::IDLE
        };
    }
    state()?.runtime.spawn(async move {
        match download(&current_version, PathBuf::from(dir)).await {
            Ok(path) => set_status(|s| {
                s.phase = UpdateDownloadPhase::Ready;
                s.path = Some(path.to_string_lossy().into_owned());
            }),
            Err(error) => {
                tracing::warn!(target: "phoenix_diag::update.download::failed", "update download failed");
                set_status(|s| {
                    s.phase = UpdateDownloadPhase::Failed;
                    s.failure = Some(failure_of(&error));
                });
            }
        }
    });
    Ok(())
}

async fn download(current_version: &str, dir: PathBuf) -> Result<PathBuf, UpdateError> {
    let current = Version::parse(current_version)
        .ok_or_else(|| UpdateError::InvalidVersion(current_version.to_owned()))?;
    let asset =
        platform_asset(std::env::consts::OS, std::env::consts::ARCH).ok_or(UpdateError::NoAsset)?;
    let release = GitHubReleases::from_env()?
        .latest_release()
        .await?
        .filter(|r| r.version > current)
        .ok_or(UpdateError::NoAsset)?;
    set_status(|s| s.version = Some(release.version.to_string()));
    let downloader = UpdateDownloader::from_env()?;
    let package = downloader.verified_package(&release, asset).await?;
    set_status(|s| {
        s.phase = UpdateDownloadPhase::Downloading;
        s.total = package.size;
    });
    downloader
        .download(&package, &dir, &mut |done, total| {
            set_status(|s| {
                s.downloaded = done;
                s.total = total;
            });
        })
        .await
}
