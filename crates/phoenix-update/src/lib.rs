//! Update check for Phoenix Player against the project's GitHub Releases.
//!
//! Releases are tagged `vMAJOR.MINOR.PATCH` (see `tools/release-version.sh`). The check
//! asks GitHub for the latest published release (drafts and pre-releases are never
//! returned or offered), compares it with the running version and hands back the
//! release page to open in the browser. [`install`] downloads and verifies the
//! platform's update file for in-app updates (ADR 0032).

mod install;

pub use install::{
    APPCAST_ASSET, InstallMethod, MANIFEST_ASSET, ManifestFile, SIGNATURE_ASSET, UPDATE_PUBLIC_KEY,
    UpdateDownloader, UpdateManifest, UpdatePackage, install_method, is_installed_windows_copy,
    package_from, platform_asset, verify_manifest,
};

use async_trait::async_trait;
use serde::Deserialize;
use std::fmt;
use std::time::Duration;
use thiserror::Error;

/// GitHub repository the releases are published in (`owner/name`).
pub const GITHUB_REPO: &str = "rusted-phoenix/phoenix-player";

/// GitHub REST API base URL.
pub const GITHUB_API: &str = "https://api.github.com";

/// Environment variable that points the check at another public repository
/// (`owner/name`), to try the "update available" path before this one has releases.
pub const REPO_ENV: &str = "PHOENIX_UPDATE_REPO";

/// Environment variable that points the check (and update downloads) at a local test
/// API, `http://127.0.0.1:<port>` or `http://localhost:<port>` only. Update files are
/// still checked against the built-in signing key.
pub const API_ENV: &str = "PHOENIX_UPDATE_API";

/// Release pages and update downloads must live here.
pub(crate) const RELEASE_PAGE_PREFIX: &str = "https://github.com/";

/// Generic client name: GitHub's API rejects requests without a `User-Agent`.
const USER_AGENT: &str = "phoenix-player";

const TIMEOUT: Duration = Duration::from_secs(10);

/// Update check failures.
#[derive(Debug, Error)]
pub enum UpdateError {
    /// Network or TLS failure.
    #[error("update check request failed: {0}")]
    Http(#[from] reqwest::Error),
    /// GitHub answered with an unexpected HTTP status (rate limit, outage, …).
    #[error("update check got HTTP {0}")]
    Status(u16),
    /// The response was not the expected JSON.
    #[error("update check response was not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// The running app's version is not `MAJOR.MINOR.PATCH`.
    #[error("invalid app version: {0:?}")]
    InvalidVersion(String),
    /// The update list's signature doesn't match the built-in key.
    #[error("update list signature is not valid")]
    Signature,
    /// The signed update list doesn't fit the release (version, file, address).
    #[error("update list does not match the release: {0}")]
    Manifest(String),
    /// The release has no file for this platform (or no signed update list).
    #[error("release has no update file for this platform")]
    NoAsset,
    /// The downloaded file's size or SHA-256 differs from the signed update list.
    #[error("downloaded update does not match its checksum")]
    Mismatch,
    /// Writing the download failed.
    #[error("update download could not be saved: {0}")]
    Io(#[from] std::io::Error),
}

/// A stable release version, `MAJOR.MINOR.PATCH`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    /// Major version.
    pub major: u64,
    /// Minor version.
    pub minor: u64,
    /// Patch version.
    pub patch: u64,
}

impl Version {
    /// Parses `1.2.3`, `v1.2.3` or `1.2.3+45` (the build number is ignored).
    /// Pre-release versions (`1.2.3-beta`) and anything else give `None`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        let core = text.split_once('+').map_or(text, |(core, _build)| core);
        let mut parts = core.split('.');
        let mut next = || -> Option<u64> {
            let part = parts.next()?;
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse().ok()
        };
        let version = Self {
            major: next()?,
            minor: next()?,
            patch: next()?,
        };
        if parts.next().is_some() {
            return None;
        }
        Some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// A published release the app can offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Version from the tag.
    pub version: Version,
    /// The tag itself (`v1.2.3`).
    pub tag: String,
    /// Release page on github.com (downloads for every platform).
    pub url: String,
    /// Publication time (RFC 3339) if GitHub sent one.
    pub published_at: Option<String>,
    /// What is new, as Markdown: the release's text without what GitHub adds below it.
    /// Not covered by the update list's signature, so only ever show it as text.
    pub notes: Option<String>,
    /// Files attached to the release.
    pub assets: Vec<ReleaseAsset>,
}

/// A file attached to a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAsset {
    /// File name (`Phoenix-windows-x64-setup.exe`).
    pub name: String,
    /// Download URL (`browser_download_url`).
    pub url: String,
    /// Size in bytes as GitHub reports it (0 if unknown).
    pub size: u64,
}

/// Outcome of an update check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    /// Nothing newer. `latest` is the newest published release, if there is one.
    UpToDate {
        /// Newest published release.
        latest: Option<Release>,
    },
    /// A newer release is published.
    Available(Release),
}

#[derive(Debug, Deserialize)]
struct ApiRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    published_at: Option<String>,
    body: Option<String>,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Debug, Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// What GitHub's generated release notes start with. The release workflow turns them on,
/// so GitHub puts them below the changelog section it publishes.
const GENERATED_NOTES: [&str; 3] = [
    "## What's Changed",
    "## New Contributors",
    "**Full Changelog**",
];

/// The changelog section in a release's text, with `\n` line ends. `None` when only
/// GitHub's generated part is there.
fn own_notes(body: &str) -> Option<String> {
    let lines: Vec<&str> = body
        .lines()
        .take_while(|line| !GENERATED_NOTES.iter().any(|g| line.starts_with(g)))
        .collect();
    let notes = lines.join("\n");
    let notes = notes.trim();
    (!notes.is_empty()).then(|| notes.to_owned())
}

/// Parses GitHub's `GET /repos/{owner}/{repo}/releases/latest` response.
///
/// Returns `None` for drafts, pre-releases, tags that aren't `vMAJOR.MINOR.PATCH` and
/// release pages outside github.com: none of them is offered to the user.
pub fn parse_latest_release(json: &str) -> Result<Option<Release>, UpdateError> {
    let api: ApiRelease = serde_json::from_str(json)?;
    if api.draft || api.prerelease {
        return Ok(None);
    }
    let Some(version) = api
        .tag_name
        .strip_prefix('v')
        .filter(|rest| !rest.contains('+'))
        .and_then(Version::parse)
    else {
        tracing::debug!(tag = %api.tag_name, "latest release tag is not vMAJOR.MINOR.PATCH");
        return Ok(None);
    };
    if !api.html_url.starts_with(RELEASE_PAGE_PREFIX) {
        tracing::warn!(url = %api.html_url, "release page is not on github.com; ignored");
        return Ok(None);
    }
    Ok(Some(Release {
        version,
        tag: api.tag_name,
        url: api.html_url,
        published_at: api.published_at,
        notes: api.body.as_deref().and_then(own_notes),
        assets: api
            .assets
            .into_iter()
            .map(|a| ReleaseAsset {
                name: a.name,
                url: a.browser_download_url,
                size: a.size,
            })
            .collect(),
    }))
}

/// Compares the running version with the latest published release.
pub fn compare(current: Version, latest: Option<Release>) -> UpdateStatus {
    match latest {
        Some(release) if release.version > current => UpdateStatus::Available(release),
        latest => UpdateStatus::UpToDate { latest },
    }
}

/// Where the latest release comes from.
#[async_trait]
pub trait ReleaseFeed: Send + Sync {
    /// The latest published release, or `None` when there is none to offer.
    async fn latest_release(&self) -> Result<Option<Release>, UpdateError>;
}

/// GitHub Releases of one repository, read anonymously.
#[derive(Debug, Clone)]
pub struct GitHubReleases {
    client: reqwest::Client,
    endpoint: String,
}

impl GitHubReleases {
    /// Releases of [`GITHUB_REPO`] on github.com.
    pub fn new() -> Result<Self, UpdateError> {
        Self::with_api(GITHUB_API, GITHUB_REPO)
    }

    /// Releases of [`GITHUB_REPO`], or of the repository in [`REPO_ENV`] when it is a
    /// valid `owner/name`.
    pub fn from_env() -> Result<Self, UpdateError> {
        let repo = std::env::var(REPO_ENV).ok().filter(|r| is_repo_slug(r));
        if let Some(repo) = &repo {
            tracing::info!(%repo, "update check uses {REPO_ENV}");
        }
        let api = api_override();
        if let Some(api) = &api {
            tracing::info!(%api, "update check uses {API_ENV}");
        }
        Self::with_api(
            api.as_deref().unwrap_or(GITHUB_API),
            repo.as_deref().unwrap_or(GITHUB_REPO),
        )
    }

    /// Releases of `repo` (`owner/name`) on the API at `api_base` (tests use a local server).
    pub fn with_api(api_base: &str, repo: &str) -> Result<Self, UpdateError> {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(TIMEOUT)
            .build()?;
        Ok(Self {
            client,
            endpoint: format!(
                "{}/repos/{}/releases/latest",
                api_base.trim_end_matches('/'),
                repo
            ),
        })
    }
}

/// The loopback test API from [`API_ENV`], if set to one.
pub(crate) fn api_override() -> Option<String> {
    std::env::var(API_ENV)
        .ok()
        .map(|v| v.trim_end_matches('/').to_owned())
        .filter(|v| is_loopback_api(v))
}

fn is_loopback_api(url: &str) -> bool {
    ["http://127.0.0.1:", "http://localhost:"]
        .iter()
        .any(|prefix| {
            url.strip_prefix(prefix)
                .is_some_and(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// `owner/name` with GitHub's allowed characters only (nothing that could change the URL).
fn is_repo_slug(text: &str) -> bool {
    let ok = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
    };
    matches!(text.split_once('/'), Some((owner, name)) if ok(owner) && ok(name))
}

#[async_trait]
impl ReleaseFeed for GitHubReleases {
    async fn latest_release(&self) -> Result<Option<Release>, UpdateError> {
        let response = self
            .client
            .get(&self.endpoint)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .await?;
        let status = response.status();
        // 404: no published release yet (or the repository isn't public).
        if status == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(UpdateError::Status(status.as_u16()));
        }
        parse_latest_release(&response.text().await?)
    }
}

/// Checks `feed` for a release newer than `current_version` (`1.2.3` or `1.2.3+45`).
pub async fn check_for_update(
    feed: &dyn ReleaseFeed,
    current_version: &str,
) -> Result<UpdateStatus, UpdateError> {
    let current = Version::parse(current_version)
        .ok_or_else(|| UpdateError::InvalidVersion(current_version.to_owned()))?;
    Ok(compare(current, feed.latest_release().await?))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const LATEST: &str = include_str!("../tests/fixtures/github_latest_release.json");
    const OTHER_TAG_SCHEME: &str =
        include_str!("../tests/fixtures/github_latest_release_other_tag_scheme.json");
    const NOT_FOUND: &str = include_str!("../tests/fixtures/github_no_release.json");

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn parses_plain_tagged_and_build_versions() {
        let expect = |major, minor, patch| Version {
            major,
            minor,
            patch,
        };
        assert_eq!(Version::parse("0.1.0"), Some(expect(0, 1, 0)));
        assert_eq!(Version::parse("v1.2.3"), Some(expect(1, 2, 3)));
        assert_eq!(Version::parse("0.1.0+100"), Some(expect(0, 1, 0)));
        assert_eq!(Version::parse(" 10.20.30 "), Some(expect(10, 20, 30)));
        assert_eq!(v("1.2.3").to_string(), "1.2.3");
    }

    #[test]
    fn rejects_other_version_shapes() {
        for bad in [
            "",
            "1.2",
            "1.2.3.4",
            "1.2.3-beta",
            "v",
            "a.b.c",
            "1..3",
            "+1.2.3",
            "1.2.-3",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn orders_numerically_not_lexically() {
        assert!(v("0.9.0") < v("0.10.0"));
        assert!(v("1.0.0") > v("0.99.99"));
    }

    fn release(tag: &str) -> Release {
        Release {
            version: v(tag),
            tag: tag.into(),
            url: format!("https://github.com/example/app/releases/tag/{tag}"),
            published_at: None,
            notes: None,
            assets: Vec::new(),
        }
    }

    #[test]
    fn offers_only_newer_releases() {
        let current = v("0.2.0");
        assert!(matches!(
            compare(current, Some(release("v0.2.1"))),
            UpdateStatus::Available(r) if r.tag == "v0.2.1"
        ));
        assert_eq!(
            compare(current, Some(release("v0.2.0"))),
            UpdateStatus::UpToDate {
                latest: Some(release("v0.2.0"))
            }
        );
        assert_eq!(
            compare(current, Some(release("v0.1.9"))),
            UpdateStatus::UpToDate {
                latest: Some(release("v0.1.9"))
            }
        );
        assert_eq!(
            compare(current, None),
            UpdateStatus::UpToDate { latest: None }
        );
    }

    #[test]
    fn accepts_only_plain_repo_slugs() {
        assert!(is_repo_slug("rusted-phoenix/phoenix-player"));
        assert!(is_repo_slug("sharkdp/fd"));
        assert!(is_repo_slug("a_b/c.d"));
        for bad in [
            "", "fd", "/fd", "sharkdp/", "a/b/c", "../x", "a/..", "a/b?x=1", "a/b#", "a b/c",
        ] {
            assert!(!is_repo_slug(bad), "{bad}");
        }
    }

    #[test]
    fn accepts_only_loopback_test_apis() {
        assert!(is_loopback_api("http://127.0.0.1:8080"));
        assert!(is_loopback_api("http://localhost:1"));
        for bad in [
            "https://api.github.com",
            "http://127.0.0.1",
            "http://127.0.0.1:80/x",
            "http://127.0.0.1:80@evil.example.test",
            "http://localhost.example.test:80",
            "http://10.0.0.1:80",
        ] {
            assert!(!is_loopback_api(bad), "{bad}");
        }
    }

    #[test]
    fn parses_a_real_github_latest_release() {
        let release = parse_latest_release(LATEST).unwrap().unwrap();
        assert_eq!(release.version, v("10.5.2"));
        assert_eq!(release.tag, "v10.5.2");
        assert_eq!(
            release.url,
            "https://github.com/sharkdp/fd/releases/tag/v10.5.2"
        );
        assert_eq!(
            release.published_at.as_deref(),
            Some("2026-11-07T07:23:35Z")
        );
        let deb = release.asset("fd-musl_10.5.2_amd64.deb").unwrap();
        assert!(
            deb.url
                .starts_with("https://github.com/sharkdp/fd/releases/download/v10.5.2/")
        );
        assert!(deb.size > 0);
    }

    #[test]
    fn ignores_tags_that_are_not_v_semver() {
        // Real release tagged `is-7_1_1`.
        assert_eq!(parse_latest_release(OTHER_TAG_SCHEME).unwrap(), None);
    }

    fn with_field(field: &str, value: serde_json::Value) -> String {
        let mut json: serde_json::Value = serde_json::from_str(LATEST).unwrap();
        json[field] = value;
        json.to_string()
    }

    #[test]
    fn notes_end_where_githubs_own_text_begins() {
        let notes = |body: &str| {
            parse_latest_release(&with_field("body", body.into()))
                .unwrap()
                .unwrap()
                .notes
        };
        // The shape the release workflow publishes.
        let ours = "### Added\r\n\r\n- One.\r\n- Two.\r\n\r\n### Fixed\r\n\r\n- Three.\r\n";
        let clean = "### Added\n\n- One.\n- Two.\n\n### Fixed\n\n- Three.";
        let link = "**Full Changelog**: https://github.com/example/app/compare/v1.0.0...v1.1.0";
        for body in [
            ours.to_owned(),
            format!("{ours}\r\n\r\n{link}"),
            format!("{ours}\r\n## What's Changed\r\n* A change by @someone\r\n\r\n{link}"),
            format!("{ours}\r\n## New Contributors\r\n* @someone\r\n\r\n{link}"),
        ] {
            assert_eq!(notes(&body).as_deref(), Some(clean), "{body}");
        }
        // Said inside an entry, the same words are ours.
        let entry = "- The **Full Changelog** opens from Settings.";
        assert_eq!(notes(entry).as_deref(), Some(entry));
        // Nothing of ours: no notes instead of an empty page.
        assert_eq!(notes(""), None);
        assert_eq!(notes(&format!("\r\n\r\n{link}")), None);
        let json = with_field("body", serde_json::Value::Null);
        assert_eq!(parse_latest_release(&json).unwrap().unwrap().notes, None);
    }

    #[test]
    fn ignores_drafts_prereleases_and_foreign_pages() {
        for json in [
            with_field("draft", true.into()),
            with_field("prerelease", true.into()),
            with_field("tag_name", "v1.2.3-rc1".into()),
            with_field("tag_name", "v1.2.3+4".into()),
            with_field("html_url", "https://downloads.example.test/app".into()),
            with_field(
                "html_url",
                "http://github.com/x/y/releases/tag/v1.0.0".into(),
            ),
        ] {
            assert_eq!(parse_latest_release(&json).unwrap(), None, "{json:.120}");
        }
    }

    #[test]
    fn rejects_non_release_json() {
        assert!(matches!(
            parse_latest_release(NOT_FOUND),
            Err(UpdateError::Json(_))
        ));
    }

    /// Local stand-in for the GitHub API answering `/repos/{repo}/releases/latest`.
    async fn serve(status: u16, body: &'static str) -> String {
        use axum::http::StatusCode;
        let app = axum::Router::new().route(
            "/repos/example/app/releases/latest",
            axum::routing::get(
                move || async move { (StatusCode::from_u16(status).unwrap(), body) },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn reports_a_newer_release_from_the_api() {
        let feed = GitHubReleases::with_api(&serve(200, LATEST).await, "example/app").unwrap();
        let status = check_for_update(&feed, "10.5.1+100501").await.unwrap();
        assert!(matches!(status, UpdateStatus::Available(r) if r.version == v("10.5.2")));
        let status = check_for_update(&feed, "10.5.2").await.unwrap();
        let UpdateStatus::UpToDate {
            latest: Some(latest),
        } = status
        else {
            panic!("{status:?}");
        };
        assert_eq!(latest.version, v("10.5.2"));
        // Settings shows what is new in the running version too.
        assert!(latest.notes.is_some());
    }

    #[tokio::test]
    async fn treats_404_as_no_release_yet() {
        let feed = GitHubReleases::with_api(&serve(404, NOT_FOUND).await, "example/app").unwrap();
        let status = check_for_update(&feed, "0.1.0").await.unwrap();
        assert_eq!(status, UpdateStatus::UpToDate { latest: None });
    }

    #[tokio::test]
    async fn surfaces_rate_limits_as_errors() {
        let feed = GitHubReleases::with_api(&serve(403, "{}").await, "example/app").unwrap();
        assert!(matches!(
            check_for_update(&feed, "0.1.0").await,
            Err(UpdateError::Status(403))
        ));
    }

    #[tokio::test]
    async fn rejects_a_bad_running_version_before_any_request() {
        let feed = GitHubReleases::with_api("http://127.0.0.1:9", "example/app").unwrap();
        assert!(matches!(
            check_for_update(&feed, "dev").await,
            Err(UpdateError::InvalidVersion(_))
        ));
    }
}
