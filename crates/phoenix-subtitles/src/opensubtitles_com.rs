//! Official OpenSubtitles.com REST API provider (optional last-resort source).
//!
//! Needs an OpenSubtitles.com consumer API key (entered in Settings → Accounts
//! or embedded via `secrets.json`). Works both signed in (free ≈ 20/day, VIP
//! higher) and anonymously with just an API key (guest ≈ 5/day per IP).
//! Downloads count against the daily quota, which is why embedded subtitles and
//! the keyless [`crate::OpenSubtitlesV3Provider`] are always preferred first.

use crate::{
    MAX_SUBTITLE_BYTES, MAX_SUBTITLE_JSON_BYTES, SubtitleError, SubtitleProvider, SubtitleTrack,
    language_display_name, read_bounded_bytes, unique_part_path, validate_public_subtitle_url,
};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::{Duration, Instant};

/// Default API host (VIP accounts get a different `base_url` at login).
pub const DEFAULT_HOST: &str = "api.opensubtitles.com";
/// `SubtitleTrack::url` scheme for files that must be fetched via `/download`.
pub const FILE_URL_PREFIX: &str = "opensubtitles-com://file/";
/// `SubtitleTrack::source` value for this provider.
pub const SOURCE: &str = "opensubtitles-com";
const USER_AGENT: &str = "PhoenixPlayer v1.0.0";

/// Verifies that a production API host returned by `/login` stays on `opensubtitles.com`
/// so API keys and Bearer JWTs can never be redirected to an attacker-controlled host.
pub(crate) fn is_allowed_oscom_host(host: &str) -> bool {
    let trimmed = host.trim();
    if trimmed.is_empty() || trimmed.len() > 253 {
        return false;
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower == "opensubtitles.com" || lower.ends_with(".opensubtitles.com")
}

/// Account details returned by login / user info.
#[derive(Clone, PartialEq, Eq)]
pub struct OsComAccount {
    /// Session token (JWT).
    pub token: String,
    /// API host to use for this account (e.g. `vip-api.opensubtitles.com`).
    pub host: String,
    /// Daily download allowance.
    pub allowed_downloads: i64,
    /// Account level label (e.g. `"Sub leecher"`).
    pub level: String,
    /// Whether the account is VIP.
    pub vip: bool,
}

impl std::fmt::Debug for OsComAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OsComAccount")
            .field("token", &"[REDACTED]")
            .field("host", &self.host)
            .field("allowed_downloads", &self.allowed_downloads)
            .field("level", &self.level)
            .field("vip", &self.vip)
            .finish()
    }
}

/// Download quota snapshot reported by OpenSubtitles.com (`/download`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsComQuota {
    /// Downloads left in the current 24h window.
    pub remaining_downloads: i64,
    /// Total daily download allowance when derivable (`requests + remaining`).
    pub allowed_downloads: Option<i64>,
}

/// Account tier and live quota returned by `GET /infos/user`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsComUserInfo {
    /// Total daily download allowance.
    pub allowed_downloads: i64,
    /// Remaining downloads today.
    pub remaining_downloads: i64,
    /// Account level label (e.g. `"Sub leecher"`).
    pub level: String,
    /// Whether the account is VIP.
    pub vip: bool,
}

/// OpenSubtitles.com provider (works with an API key alone for search and
/// guest downloads up to ~5/day, or signed in for higher daily quotas).
pub struct OpenSubtitlesComProvider {
    http: reqwest::Client,
    api_key: String,
    scheme: String,
    host: RwLock<String>,
    token: RwLock<Option<String>>,
    last_download_quota: RwLock<Option<(OsComQuota, Instant)>>,
}

impl std::fmt::Debug for OpenSubtitlesComProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenSubtitlesComProvider")
            .field("api_key", &"[REDACTED]")
            .field("scheme", &self.scheme)
            .field("host", &self.host.read().ok().map(|g| g.clone()))
            .field("signed_in", &self.is_signed_in())
            .finish()
    }
}

impl OpenSubtitlesComProvider {
    /// Creates a provider with the app's consumer `api_key` (production host).
    pub fn new(api_key: impl Into<String>) -> Result<Self, SubtitleError> {
        Self::with_endpoint(api_key, "https", DEFAULT_HOST)
    }

    /// Creates a provider against a custom `scheme://host` (tests/mirrors).
    pub fn with_endpoint(
        api_key: impl Into<String>,
        scheme: &str,
        host: &str,
    ) -> Result<Self, SubtitleError> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            .pool_idle_timeout(Duration::from_secs(60))
            // Notices a connection that died while the device slept.
            .http2_keep_alive_interval(Duration::from_secs(5))
            .http2_keep_alive_timeout(Duration::from_secs(5))
            .http2_keep_alive_while_idle(true)
            .tcp_nodelay(true)
            .gzip(true)
            .build()?;
        Ok(Self {
            http,
            api_key: api_key.into(),
            scheme: scheme.to_owned(),
            host: RwLock::new(host.to_owned()),
            token: RwLock::new(None),
            last_download_quota: RwLock::new(None),
        })
    }

    fn url(&self, path: &str) -> String {
        let host = self
            .host
            .read()
            .map(|h| h.clone())
            .unwrap_or_else(|_| DEFAULT_HOST.into());
        format!("{}://{host}/api/v1{path}", self.scheme)
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let mut rb = self
            .http
            .request(method, self.url(path))
            .header("Api-Key", &self.api_key)
            .header("Accept", "application/json");
        if let Some(t) = self.token.read().ok().and_then(|g| g.clone()) {
            rb = rb.bearer_auth(t);
        }
        rb
    }

    fn record_download_quota_from(&self, v: &Value) {
        if let Some(q) = parse_download_quota(v)
            && let Ok(mut guard) = self.last_download_quota.write()
        {
            *guard = Some((q, Instant::now()));
        }
    }

    async fn send(&self, rb: reqwest::RequestBuilder) -> Result<Value, SubtitleError> {
        let resp = rb.send().await?;
        let status = resp.status();
        let bytes = read_bounded_bytes(resp, MAX_SUBTITLE_JSON_BYTES).await?;
        let body = String::from_utf8_lossy(&bytes);
        if !status.is_success() {
            let parsed = serde_json::from_str::<Value>(&body).ok();
            if let Some(ref v) = parsed {
                // Quota-exhausted responses (e.g. HTTP 406) still report `remaining: 0`.
                self.record_download_quota_from(v);
            }
            let msg = parsed
                .as_ref()
                .and_then(|v| v["message"].as_str().map(str::to_owned))
                .unwrap_or_else(|| body.chars().take(200).collect());
            return Err(SubtitleError::Remote(format!(
                "OpenSubtitles.com HTTP {status}: {msg}"
            )));
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    /// Whether a user session is active.
    pub fn is_signed_in(&self) -> bool {
        self.token.read().map(|t| t.is_some()).unwrap_or(false)
    }

    /// Last download quota observed from `POST /download` in this session (if any).
    pub fn last_download_quota(&self) -> Option<OsComQuota> {
        self.last_download_quota
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|(q, _)| q.clone()))
    }

    /// Last download quota if observed within `max_age`.
    pub fn recent_download_quota(&self, max_age: Duration) -> Option<OsComQuota> {
        self.last_download_quota.read().ok().and_then(|g| {
            g.as_ref()
                .filter(|(_, at)| at.elapsed() <= max_age)
                .map(|(q, _)| q.clone())
        })
    }

    /// Restores a saved session (token + account host) without a network call.
    pub fn restore_session(&self, token: &str, host: &str) {
        if let Ok(mut t) = self.token.write() {
            *t = Some(token.to_owned());
        }
        let trimmed_host = host.trim();
        let host_ok = if self.scheme.eq_ignore_ascii_case("https") {
            is_allowed_oscom_host(trimmed_host)
        } else {
            !trimmed_host.is_empty()
                && !trimmed_host.chars().any(|c| {
                    c.is_whitespace() || c.is_control() || matches!(c, '/' | '@' | '?' | '#')
                })
        };
        if host_ok && let Ok(mut h) = self.host.write() {
            *h = trimmed_host.to_owned();
        }
    }

    /// Forgets the session locally (call [`Self::logout`] first to end it server-side).
    pub fn clear_session(&self) {
        if let Ok(mut t) = self.token.write() {
            *t = None;
        }
        if let Ok(mut h) = self.host.write() {
            *h = DEFAULT_HOST.to_owned();
        }
        if let Ok(mut q) = self.last_download_quota.write() {
            *q = None;
        }
    }

    /// Signs in; on success the session is active for searches/downloads.
    pub async fn login(
        &self,
        username: &str,
        password: &str,
    ) -> Result<OsComAccount, SubtitleError> {
        self.clear_session();
        let v = self
            .send(
                self.request(reqwest::Method::POST, "/login")
                    .json(&json!({ "username": username, "password": password })),
            )
            .await?;
        let account = parse_login(&v)?;
        self.restore_session(&account.token, &account.host);
        Ok(account)
    }

    /// Ends the session server-side (best effort) and locally.
    pub async fn logout(&self) {
        if self.is_signed_in()
            && let Err(e) = self
                .send(self.request(reqwest::Method::DELETE, "/logout"))
                .await
        {
            tracing::warn!(error = %e, "OpenSubtitles.com logout failed (clearing session anyway)");
        }
        self.clear_session();
    }

    /// Fetches live account tier and remaining daily downloads from `GET /infos/user`.
    pub async fn user_info(&self) -> Result<OsComUserInfo, SubtitleError> {
        let v = self
            .send(self.request(reqwest::Method::GET, "/infos/user"))
            .await?;
        let data = &v["data"];
        let remaining = data["remaining_downloads"].as_i64().ok_or_else(|| {
            SubtitleError::Remote(
                "OpenSubtitles.com /infos/user missing remaining_downloads".into(),
            )
        })?;
        Ok(OsComUserInfo {
            allowed_downloads: data["allowed_downloads"].as_i64().unwrap_or(0),
            remaining_downloads: remaining,
            level: data["level"].as_str().unwrap_or_default().to_owned(),
            vip: data["vip"].as_bool().unwrap_or(false),
        })
    }

    /// Remaining downloads today for the signed-in user.
    pub async fn remaining_downloads(&self) -> Result<i64, SubtitleError> {
        Ok(self.user_info().await?.remaining_downloads)
    }

    async fn search(&self, query: &[(&str, String)]) -> Result<Vec<SubtitleTrack>, SubtitleError> {
        let v = self
            .send(
                self.request(reqwest::Method::GET, "/subtitles")
                    .query(query),
            )
            .await?;
        Ok(parse_search(&v))
    }
}

/// Extracts remaining (and total daily) download quota from a `/download` response.
pub fn parse_download_quota(v: &Value) -> Option<OsComQuota> {
    let remaining = v["remaining"].as_i64()?;
    let allowed = v["requests"]
        .as_i64()
        .filter(|&r| r >= 0 && remaining >= 0)
        .map(|r| r.saturating_add(remaining));
    Some(OsComQuota {
        remaining_downloads: remaining,
        allowed_downloads: allowed,
    })
}

fn imdb_number(raw: &str) -> Result<String, SubtitleError> {
    let digits = raw.trim().trim_start_matches("tt").trim_start_matches('0');
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return Err(SubtitleError::InvalidQuery(format!(
            "unrecognized IMDb ID: {raw}"
        )));
    }
    Ok(digits.to_owned())
}

/// Parses a `/login` response.
pub fn parse_login(v: &Value) -> Result<OsComAccount, SubtitleError> {
    let token = v["token"].as_str().unwrap_or_default();
    if token.is_empty() {
        return Err(SubtitleError::Remote(
            "OpenSubtitles.com login returned no token".into(),
        ));
    }
    let user = &v["user"];
    Ok(OsComAccount {
        token: token.to_owned(),
        host: v["base_url"]
            .as_str()
            .unwrap_or(DEFAULT_HOST)
            .trim()
            .to_owned(),
        allowed_downloads: user["allowed_downloads"].as_i64().unwrap_or(0),
        level: user["level"].as_str().unwrap_or_default().to_owned(),
        vip: user["vip"].as_bool().unwrap_or(false),
    })
}

/// Parses a `/subtitles` search response into tracks (first file of each result).
pub fn parse_search(v: &Value) -> Vec<SubtitleTrack> {
    let Some(items) = v["data"].as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let a = &item["attributes"];
            let file = a["files"].as_array()?.first()?;
            let file_id = file["file_id"].as_i64()?;
            let lang = a["language"].as_str().unwrap_or("und").to_ascii_lowercase();
            // pt-BR → "pob" so it ranks/labels like the keyless provider.
            let code = match lang.as_str() {
                "pt-br" => "pob".to_owned(),
                "pt-pt" => "pt".to_owned(),
                "zh-cn" | "zh-tw" => "zh".to_owned(),
                other => other.to_owned(),
            };
            Some(SubtitleTrack {
                id: format!("oscom-{file_id}"),
                language_name: language_display_name(&code).to_owned(),
                lang_code: code,
                url: format!("{FILE_URL_PREFIX}{file_id}"),
                filename: file["file_name"].as_str().map(str::to_owned),
                release_name: a["release"]
                    .as_str()
                    .map(str::to_owned)
                    .filter(|s| !s.is_empty()),
                source: SOURCE.to_owned(),
            })
        })
        .collect()
}

#[async_trait]
impl SubtitleProvider for OpenSubtitlesComProvider {
    async fn search_movie(&self, imdb_id: &str) -> Result<Vec<SubtitleTrack>, SubtitleError> {
        self.search(&[
            ("imdb_id", imdb_number(imdb_id)?),
            ("order_by", "download_count".into()),
        ])
        .await
    }

    async fn search_episode(
        &self,
        imdb_id: &str,
        season: u32,
        episode: u32,
    ) -> Result<Vec<SubtitleTrack>, SubtitleError> {
        self.search(&[
            ("parent_imdb_id", imdb_number(imdb_id)?),
            ("season_number", season.to_string()),
            ("episode_number", episode.to_string()),
            ("order_by", "download_count".into()),
        ])
        .await
    }

    async fn download(
        &self,
        track: &SubtitleTrack,
        dest_dir: &Path,
    ) -> Result<PathBuf, SubtitleError> {
        let file_id: i64 = track
            .url
            .strip_prefix(FILE_URL_PREFIX)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| {
                SubtitleError::InvalidQuery(format!("not an OpenSubtitles.com file: {}", track.url))
            })?;
        tokio::fs::create_dir_all(dest_dir).await?;
        // Named from the parsed numeric id (same name as `oscom-{file_id}` track ids), never
        // from raw strings, so the cache path can't leave `dest_dir`.
        let lang: String = track
            .lang_code
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(12)
            .collect();
        let path = dest_dir.join(format!("oscom-{file_id}_{lang}.srt"));
        if tokio::fs::try_exists(&path).await.unwrap_or(false) {
            return Ok(path); // cached: don't spend another download from the quota
        }
        let v = self
            .send(
                self.request(reqwest::Method::POST, "/download")
                    .json(&json!({ "file_id": file_id })),
            )
            .await?;
        self.record_download_quota_from(&v);
        let link = v["link"].as_str().ok_or_else(|| {
            SubtitleError::Remote("OpenSubtitles.com returned no download link".into())
        })?;
        let target = if self.scheme.eq_ignore_ascii_case("https") {
            validate_public_subtitle_url(link)?.to_string()
        } else {
            link.to_owned()
        };
        let resp = self.http.get(&target).send().await?.error_for_status()?;
        let bytes = read_bounded_bytes(resp, MAX_SUBTITLE_BYTES).await?;
        let tmp = unique_part_path(&path);
        tokio::fs::write(&tmp, &bytes).await?;
        tokio::fs::rename(&tmp, &path).await?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock_http(
        responses: Vec<(&'static str, String)>,
    ) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let handle = tokio::spawn(async move {
            let mut seen = Vec::new();
            for (status_line, body) in responses {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                seen.push(String::from_utf8_lossy(&buf[..n]).into_owned());
                let resp = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
            seen
        });
        (addr, handle)
    }

    #[test]
    fn parses_real_search_download_and_login_fixtures() {
        let login: Value =
            serde_json::from_str(include_str!("../tests/fixtures/oscom_login.json")).unwrap();
        let acct = parse_login(&login).unwrap();
        assert_eq!(acct.host, "vip-api.opensubtitles.com");
        assert_eq!(acct.allowed_downloads, 20);
        assert!(!acct.vip);

        // Movie search (structure captured from the live API, titles replaced with
        // Sintel): covers single-CD, 2-CD multi-file, and language code
        // normalization (en, pt-BR, zh-TW, es, pt-PT).
        let search: Value =
            serde_json::from_str(include_str!("../tests/fixtures/oscom_search.json")).unwrap();
        let tracks = parse_search(&search);
        assert_eq!(tracks.len(), 6);
        assert_eq!(tracks[0].id, "oscom-4681568");
        assert_eq!(tracks[0].url, "opensubtitles-com://file/4681568");
        assert_eq!(tracks[0].lang_code, "en");
        assert_eq!(tracks[0].language_name, "English");
        assert_eq!(
            tracks[0].release_name.as_deref(),
            Some("Sintel 2010 1080p OpenMovie v1")
        );
        assert_eq!(tracks[0].source, SOURCE);
        // 2-CD release uses the first file entry.
        assert_eq!(tracks[1].url, "opensubtitles-com://file/4650377");
        // Regional language code mapping.
        assert_eq!(tracks[2].lang_code, "pob");
        assert_eq!(tracks[2].language_name, "Portuguese (Brazil)");
        assert_eq!(tracks[3].lang_code, "zh");
        assert_eq!(tracks[3].language_name, "Chinese");
        assert_eq!(tracks[4].lang_code, "es");
        assert_eq!(tracks[4].language_name, "Spanish");
        assert_eq!(tracks[5].lang_code, "pt");
        assert_eq!(tracks[5].language_name, "Portuguese");

        // Episode search (captured structure, made-up series "Open Horizons" S01E01).
        let ep_search: Value =
            serde_json::from_str(include_str!("../tests/fixtures/oscom_search_episode.json"))
                .unwrap();
        let ep_tracks = parse_search(&ep_search);
        assert_eq!(ep_tracks.len(), 4);
        assert_eq!(ep_tracks[0].url, "opensubtitles-com://file/2616484");
        assert_eq!(ep_tracks[0].language_name, "English");
        assert_eq!(ep_tracks[1].lang_code, "pob");
        assert_eq!(ep_tracks[2].lang_code, "fr");
        assert_eq!(ep_tracks[3].lang_code, "es");

        // Captured /download response (redacted token/uk, neutral file name).
        let dl: Value =
            serde_json::from_str(include_str!("../tests/fixtures/oscom_download.json")).unwrap();
        assert!(validate_public_subtitle_url(dl["link"].as_str().unwrap()).is_ok());
        assert_eq!(
            parse_download_quota(&dl),
            Some(OsComQuota {
                remaining_downloads: 2,
                allowed_downloads: Some(5),
            })
        );
    }

    #[test]
    fn parse_search_skips_entries_without_files() {
        let payload = json!({
            "data": [
                {
                    "id": "1",
                    "attributes": {
                        "language": "en",
                        "release": "With.File",
                        "files": [{ "file_id": 1001, "file_name": "ok.srt" }]
                    }
                },
                {
                    "id": "2",
                    "attributes": { "language": "fr", "release": "No.Files", "files": [] }
                }
            ]
        });
        let tracks = parse_search(&payload);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].url, "opensubtitles-com://file/1001");
    }

    #[test]
    fn imdb_number_strips_prefix_and_zeros() {
        assert_eq!(imdb_number("tt0468569").unwrap(), "468569");
        assert!(imdb_number("abc").is_err());
    }

    #[tokio::test]
    async fn download_records_quota_for_guest_and_exhausted_responses() {
        let dir = std::env::temp_dir().join(format!("phoenix-oscom-guest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // 1) POST /download -> returns link + guest quota (1 used, 4 remaining = 5 total)
        // 2) GET /sub.srt -> returns SRT body
        // 3) POST /download (second track) -> 406 quota exhausted (5 used, 0 remaining)
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let srt_link = format!("http://{addr}/sub.srt");
        let server = tokio::spawn(async move {
            let responses = vec![
                (
                    "200 OK",
                    json!({
                        "link": srt_link,
                        "requests": 1,
                        "remaining": 4,
                    })
                    .to_string(),
                ),
                (
                    "200 OK",
                    "1\n00:00:01,000 --> 00:00:02,000\nhello\n".to_owned(),
                ),
                (
                    "406 Not Acceptable",
                    json!({
                        "requests": 5,
                        "remaining": 0,
                        "message": "You have downloaded your allowed subtitles for 24h.",
                    })
                    .to_string(),
                ),
            ];
            let mut reqs = Vec::new();
            for (status_line, body) in responses {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                reqs.push(String::from_utf8_lossy(&buf[..n]).into_owned());
                let resp = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
            reqs
        });

        let p = OpenSubtitlesComProvider::with_endpoint("guest-api-key", "http", &addr).unwrap();
        assert!(!p.is_signed_in());
        let mut tracks = parse_search(
            &serde_json::from_str(include_str!("../tests/fixtures/oscom_search.json")).unwrap(),
        );
        let first = tracks.remove(0);
        let second = tracks.remove(0);

        let path = p.download(&first, &dir).await.unwrap();
        assert!(path.exists());
        assert_eq!(
            p.last_download_quota(),
            Some(OsComQuota {
                remaining_downloads: 4,
                allowed_downloads: Some(5),
            })
        );

        let err = p.download(&second, &dir).await.unwrap_err();
        assert!(err.to_string().contains("406"));
        assert_eq!(
            p.last_download_quota(),
            Some(OsComQuota {
                remaining_downloads: 0,
                allowed_downloads: Some(5),
            })
        );

        let reqs = server.await.unwrap();
        // Guest download must send Api-Key without an Authorization bearer header.
        assert!(
            reqs[0]
                .to_ascii_lowercase()
                .contains("api-key: guest-api-key")
        );
        assert!(!reqs[0].to_ascii_lowercase().contains("authorization:"));

        p.clear_session();
        assert_eq!(p.last_download_quota(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn user_info_parses_live_quota_and_tier() {
        let (addr, server) = spawn_mock_http(vec![(
            "200 OK",
            json!({
                "data": {
                    "allowed_downloads": 20,
                    "remaining_downloads": 13,
                    "level": "Sub leecher",
                    "vip": false,
                }
            })
            .to_string(),
        )])
        .await;
        let p = OpenSubtitlesComProvider::with_endpoint("k", "http", &addr).unwrap();
        p.restore_session("jwt-token", &addr);
        let info = p.user_info().await.unwrap();
        assert_eq!(
            info,
            OsComUserInfo {
                allowed_downloads: 20,
                remaining_downloads: 13,
                level: "Sub leecher".into(),
                vip: false,
            }
        );
        let reqs = server.await.unwrap();
        assert!(reqs[0].contains("Bearer jwt-token"));
    }

    #[tokio::test]
    async fn download_cache_path_stays_inside_dest_dir() {
        let dir = std::env::temp_dir().join(format!("phoenix-oscom-cache-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cached = dir.join("oscom-4681568_eng.srt");
        std::fs::write(&cached, "1\n00:00:01,000 --> 00:00:02,000\nhi\n").unwrap();

        let p = OpenSubtitlesComProvider::with_endpoint("key", "http", "127.0.0.1:9").unwrap();
        p.restore_session("token", "127.0.0.1:9");
        let mut t = parse_search(
            &serde_json::from_str(include_str!("../tests/fixtures/oscom_search.json")).unwrap(),
        )
        .remove(0);
        t.id = "../../escaped".into();
        t.lang_code = "../eng".into();
        // Served from the cache inside `dir` (no network: the endpoint is unreachable).
        assert_eq!(p.download(&t, &dir).await.unwrap(), cached);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn host_pinning_and_debug_redaction() {
        assert!(is_allowed_oscom_host("api.opensubtitles.com"));
        assert!(is_allowed_oscom_host("vip-api.opensubtitles.com"));
        assert!(!is_allowed_oscom_host("evil.com"));
        assert!(!is_allowed_oscom_host("api.opensubtitles.com.evil.com"));
        assert!(!is_allowed_oscom_host("api.opensubtitles.com/evil"));

        let p = OpenSubtitlesComProvider::new("super-secret-api-key").unwrap();
        p.restore_session("super-secret-jwt", "evil.example.com");
        // Untrusted host must be ignored on https production client.
        assert_eq!(p.host.read().unwrap().as_str(), DEFAULT_HOST);
        let dbg = format!("{p:?}");
        assert!(!dbg.contains("super-secret-api-key"));
        assert!(!dbg.contains("super-secret-jwt"));
    }
}
