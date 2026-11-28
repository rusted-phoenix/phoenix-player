//! Update check against the project's GitHub Releases (`phoenix-update`).

use super::app::run;
use anyhow::Result;
use phoenix_update::{check_for_update as check, GitHubReleases, UpdateStatus};

/// Result of an update check.
#[derive(Debug, Clone)]
pub struct UpdateCheckItem {
    /// A newer release than the running app is published.
    pub update_available: bool,
    /// Newest published release version (`1.2.3`), if there is one.
    pub latest_version: Option<String>,
    /// github.com release page to open when an update is available.
    pub release_url: Option<String>,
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
                release_url: Some(release.url),
            },
            UpdateStatus::UpToDate { latest } => UpdateCheckItem {
                update_available: false,
                latest_version: latest.map(|v| v.to_string()),
                release_url: None,
            },
        };
        Ok(item)
    })
    .await
}
