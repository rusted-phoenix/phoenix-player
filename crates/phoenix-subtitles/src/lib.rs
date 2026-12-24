//! External subtitle search, caching download, and SRT→WebVTT conversion.
//!
//! Uses a trait ([`SubtitleProvider`]) so multiple backends (Stremio keyless
//! OpenSubtitles v3, authenticated OpenSubtitles.com REST API, local files)
//! can be composed without coupling the UI to any network protocol.

pub mod opensubtitles_com;
pub mod sync;

pub use opensubtitles_com::{OpenSubtitlesComProvider, OsComAccount, OsComQuota, OsComUserInfo};

use async_trait::async_trait;
use serde::Deserialize;
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use url::Url;

/// Maximum downloaded subtitle file size (protects against gzip bombs / giant payloads).
pub(crate) const MAX_SUBTITLE_BYTES: usize = 8 * 1024 * 1024;
/// Maximum JSON API response size from subtitle providers.
pub(crate) const MAX_SUBTITLE_JSON_BYTES: usize = 16 * 1024 * 1024;
/// How long Stremio subtitle search results stay cached in memory (5 minutes).
const SUBTITLE_SEARCH_CACHE_TTL: Duration = Duration::from_secs(5 * 60);
/// Upper bound on cached subtitle search lists per provider instance.
const SUBTITLE_SEARCH_CACHE_MAX: usize = 64;
/// Default cooldown when a subtitle addon returns HTTP `429`, `403`, or `503`.
const DEFAULT_COOLDOWN_SECS: u64 = 180;
/// Lower bound for `Retry-After` clamping.
const MIN_COOLDOWN_SECS: u64 = 30;
/// Upper bound for `Retry-After` clamping.
const MAX_COOLDOWN_SECS: u64 = 600;

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

pub(crate) fn unique_part_path(final_path: &Path) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = final_path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "sub".into());
    final_path.with_file_name(format!("{file_name}.{}.{seq}.part", std::process::id()))
}

fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64)
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
                || v6.to_ipv4_mapped().is_some_and(|v4| {
                    v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified()
                })
        }
    }
}

/// Validates that a remote subtitle download URL is public `http(s)://` (preventing SSRF
/// to localhost, private LAN services, or cloud metadata endpoints).
pub(crate) fn validate_public_subtitle_url(raw: &str) -> Result<Url, SubtitleError> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed)
        .map_err(|_| SubtitleError::InvalidQuery("invalid subtitle download URL".into()))?;
    if !matches!(parsed.scheme(), "https" | "http") {
        return Err(SubtitleError::InvalidQuery(
            "subtitle URL must use http or https".into(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(SubtitleError::InvalidQuery(
            "subtitle URL must not contain credentials".into(),
        ));
    }
    match parsed.host() {
        Some(url::Host::Ipv4(v4)) if is_non_public_ip(IpAddr::V4(v4)) => {
            return Err(SubtitleError::InvalidQuery(
                "refusing non-public subtitle download host".into(),
            ));
        }
        Some(url::Host::Ipv6(v6)) if is_non_public_ip(IpAddr::V6(v6)) => {
            return Err(SubtitleError::InvalidQuery(
                "refusing non-public subtitle download host".into(),
            ));
        }
        Some(url::Host::Domain(d)) => {
            let lower = d.to_ascii_lowercase();
            if lower == "localhost"
                || lower.ends_with(".localhost")
                || lower == "metadata.google.internal"
            {
                return Err(SubtitleError::InvalidQuery(
                    "refusing local subtitle download host".into(),
                ));
            }
        }
        None => {
            return Err(SubtitleError::InvalidQuery(
                "subtitle URL missing host".into(),
            ));
        }
        _ => {}
    }
    Ok(parsed)
}

pub(crate) async fn read_bounded_bytes(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, SubtitleError> {
    if resp
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return Err(SubtitleError::Remote(format!(
            "subtitle response exceeds {} MiB limit",
            max_bytes / (1024 * 1024)
        )));
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(SubtitleError::Remote(format!(
                "subtitle response exceeds {} MiB limit",
                max_bytes / (1024 * 1024)
            )));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

/// Errors returned by subtitle providers.
#[derive(Debug, thiserror::Error)]
pub enum SubtitleError {
    /// HTTP transport or non-success response error.
    #[error("subtitle network error: {0}")]
    Http(#[from] reqwest::Error),
    /// Parsing provider response failed.
    #[error("subtitle parse error: {0}")]
    Parse(#[from] serde_json::Error),
    /// Saving downloaded subtitle file failed.
    #[error("subtitle i/o error: {0}")]
    Io(#[from] std::io::Error),
    /// Invalid IMDb ID or parameters.
    #[error("invalid subtitle query: {0}")]
    InvalidQuery(String),
    /// The provider refused the request (auth, quota, …) with a message.
    #[error("{0}")]
    Remote(String),
}

/// One downloadable external subtitle candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleTrack {
    /// Provider-scoped unique ID.
    pub id: String,
    /// ISO 639-2 / provider language code (e.g. `"eng"`, `"spa"`, `"pob"`).
    pub lang_code: String,
    /// Human-readable language label (e.g. `"English"`, `"Portuguese (Brazil)"`).
    pub language_name: String,
    /// Direct download URL (UTF-8 `.srt` or `.vtt`).
    pub url: String,
    /// Original filename if known.
    pub filename: Option<String>,
    /// Release name / group hint if known.
    pub release_name: Option<String>,
    /// Which provider produced it (`"opensubtitles-v3"` or `"opensubtitles-com"`).
    pub source: String,
}

/// Abstraction over external subtitle sources.
#[async_trait]
pub trait SubtitleProvider: Send + Sync {
    /// Finds subtitles for a movie by IMDb ID (e.g. `"tt0468569"`).
    async fn search_movie(&self, imdb_id: &str) -> Result<Vec<SubtitleTrack>, SubtitleError>;

    /// Finds subtitles for a TV episode by IMDb ID, season, and episode number.
    async fn search_episode(
        &self,
        imdb_id: &str,
        season: u32,
        episode: u32,
    ) -> Result<Vec<SubtitleTrack>, SubtitleError>;

    /// Downloads `track` into `dest_dir` (reusing a cached file if present) and
    /// returns the local path.
    async fn download(
        &self,
        track: &SubtitleTrack,
        dest_dir: &Path,
    ) -> Result<PathBuf, SubtitleError>;
}

const DEFAULT_BASE_URL: &str = "https://opensubtitles-v3.strem.io";

/// Validates and normalizes a Stremio subtitle addon URL (`https://...`,
/// `http://...`, `stremio://...` or a bare `host/path`, which gets `https://`),
/// stripping trailing `/manifest.json` and `/`.
pub fn normalize_stremio_subtitle_url(raw: &str) -> Result<String, SubtitleError> {
    let with_scheme = phoenix_core::assume_https(raw);
    let trimmed = with_scheme.as_ref();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(SubtitleError::InvalidQuery(format!(
            "invalid subtitle addon URL: {raw}"
        )));
    }
    let normalized = if let Some(rest) = trimmed.strip_prefix("stremio://") {
        format!("https://{rest}")
    } else {
        trimmed.to_owned()
    };
    let parsed = Url::parse(&normalized)
        .map_err(|_| SubtitleError::InvalidQuery(format!("invalid subtitle addon URL: {raw}")))?;
    if !matches!(parsed.scheme(), "https" | "http")
        || parsed.host().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(SubtitleError::InvalidQuery(format!(
            "subtitle addon URL must be a plain http(s) URL without credentials or query: {raw}"
        )));
    }
    let mut s = parsed.as_str().trim_end_matches('/').to_owned();
    if let Some(stripped) = s.strip_suffix("/manifest.json") {
        s = stripped.trim_end_matches('/').to_owned();
    }
    Ok(s)
}

fn parse_cooldown_secs(status: reqwest::StatusCode, retry_after: Option<&str>) -> Option<u64> {
    if !matches!(
        status,
        reqwest::StatusCode::TOO_MANY_REQUESTS
            | reqwest::StatusCode::FORBIDDEN
            | reqwest::StatusCode::SERVICE_UNAVAILABLE
    ) {
        return None;
    }
    Some(
        retry_after
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map_or(DEFAULT_COOLDOWN_SECS, |s| {
                s.clamp(MIN_COOLDOWN_SECS, MAX_COOLDOWN_SECS)
            }),
    )
}

type SearchCache = HashMap<String, (Instant, Vec<SubtitleTrack>)>;

/// Keyless Stremio-protocol subtitle provider (defaults to Stremio's public
/// OpenSubtitles v3 gateway, and also powers any user-added Stremio subtitle
/// addon URL) with a 5-minute search cache and `429`/`403`/`503` cooldown.
#[derive(Debug, Clone)]
pub struct OpenSubtitlesV3Provider {
    client: reqwest::Client,
    base_url: String,
    source_label: String,
    cache: Arc<Mutex<SearchCache>>,
    cooldown_until: Arc<Mutex<Option<Instant>>>,
}

impl OpenSubtitlesV3Provider {
    /// Creates a provider pointed at the default public OpenSubtitles v3 endpoint.
    pub fn new() -> Result<Self, SubtitleError> {
        Self::with_base_url_and_label(DEFAULT_BASE_URL, "opensubtitles-v3")
    }

    /// Creates a provider pointed at a custom Stremio subtitle addon URL.
    pub fn with_base_url(base_url: impl Into<String>) -> Result<Self, SubtitleError> {
        let raw = base_url.into();
        let label = Url::parse(&raw)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_else(|| "stremio-subtitles".into());
        Self::with_base_url_and_label(raw, label)
    }

    /// Creates a provider pointed at a custom Stremio subtitle addon URL with an
    /// explicit `source` label for returned tracks.
    pub fn with_base_url_and_label(
        base_url: impl Into<String>,
        source_label: impl Into<String>,
    ) -> Result<Self, SubtitleError> {
        let normalized = normalize_stremio_subtitle_url(&base_url.into())?;
        let client = reqwest::Client::builder()
            .user_agent(concat!("PhoenixPlayer/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(6))
            .timeout(Duration::from_secs(15))
            .pool_idle_timeout(Duration::from_secs(60))
            // Notices a connection that died while the device slept.
            .http2_keep_alive_interval(Duration::from_secs(5))
            .http2_keep_alive_timeout(Duration::from_secs(5))
            .http2_keep_alive_while_idle(true)
            .tcp_nodelay(true)
            .gzip(true)
            .build()?;
        Ok(Self {
            client,
            base_url: normalized,
            source_label: source_label.into(),
            cache: Arc::new(Mutex::new(HashMap::new())),
            cooldown_until: Arc::new(Mutex::new(None)),
        })
    }

    /// Clears cached subtitle search lists and any active rate-limit cooldown.
    pub fn clear_cache(&self) {
        if let Ok(mut c) = self.cache.lock() {
            c.clear();
        }
        if let Ok(mut cd) = self.cooldown_until.lock() {
            *cd = None;
        }
    }

    /// Downloads any subtitle URL into `dest_dir` using `id` and `lang_code` as cache key.
    pub async fn download_by_url(
        &self,
        id: &str,
        url: &str,
        lang_code: &str,
        dest_dir: &Path,
    ) -> Result<PathBuf, SubtitleError> {
        let validated_url = validate_public_subtitle_url(url)?;
        tokio::fs::create_dir_all(dest_dir).await?;
        let safe_id: String = id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(48)
            .collect();
        let safe_lang: String = lang_code
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(12)
            .collect();
        let ext = if url.to_ascii_lowercase().contains(".vtt") {
            "vtt"
        } else {
            "srt"
        };
        let path = dest_dir.join(cache_file_name(&safe_id, &safe_lang, url, ext));
        if tokio::fs::try_exists(&path).await.unwrap_or(false) {
            return Ok(path);
        }
        let resp = self
            .client
            .get(validated_url)
            .send()
            .await?
            .error_for_status()?;
        let bytes = read_bounded_bytes(resp, MAX_SUBTITLE_BYTES).await?;
        let tmp = unique_part_path(&path);
        tokio::fs::write(&tmp, &bytes).await?;
        tokio::fs::rename(&tmp, &path).await?;
        Ok(path)
    }

    async fn fetch_list(&self, url: &str) -> Result<Vec<SubtitleTrack>, SubtitleError> {
        if let Ok(mut g) = self.cache.lock() {
            if let Some((at, cached)) = g.get(url) {
                if at.elapsed() < SUBTITLE_SEARCH_CACHE_TTL {
                    return Ok(cached.clone());
                }
                g.remove(url);
            }
        }
        if let Ok(mut cd) = self.cooldown_until.lock()
            && let Some(until) = *cd
        {
            if until > Instant::now() {
                let rem = until
                    .saturating_duration_since(Instant::now())
                    .as_secs()
                    .max(1);
                return Err(SubtitleError::Remote(format!(
                    "{} rate-limited (cooldown {rem}s)",
                    self.source_label
                )));
            }
            *cd = None;
        }
        let resp = self.client.get(url).send().await?;
        let status = resp.status();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok());
        if let Some(secs) = parse_cooldown_secs(status, retry_after) {
            if let Ok(mut cd) = self.cooldown_until.lock() {
                *cd = Some(Instant::now() + Duration::from_secs(secs));
            }
            tracing::warn!(
                provider = %self.source_label,
                %status,
                cooldown_secs = secs,
                "subtitle provider rate-limited or blocked; entering cooldown"
            );
        }
        let resp = resp.error_for_status()?;
        let body = read_bounded_bytes(resp, MAX_SUBTITLE_JSON_BYTES).await?;
        let tracks = parse_stremio_v3_bytes_with_source(&body, &self.source_label)?;
        if let Ok(mut g) = self.cache.lock() {
            if g.len() >= SUBTITLE_SEARCH_CACHE_MAX {
                g.retain(|_, (at, _)| at.elapsed() < SUBTITLE_SEARCH_CACHE_TTL);
            }
            if g.len() >= SUBTITLE_SEARCH_CACHE_MAX
                && let Some(oldest) = g
                    .iter()
                    .min_by_key(|(_, (at, _))| *at)
                    .map(|(k, _)| k.clone())
            {
                g.remove(&oldest);
            }
            g.insert(url.to_owned(), (Instant::now(), tracks.clone()));
        }
        Ok(tracks)
    }
}

#[async_trait]
impl SubtitleProvider for OpenSubtitlesV3Provider {
    async fn search_movie(&self, imdb_id: &str) -> Result<Vec<SubtitleTrack>, SubtitleError> {
        let clean = normalize_imdb(imdb_id)?;
        let url = format!("{}/subtitles/movie/{clean}.json", self.base_url);
        self.fetch_list(&url).await
    }

    async fn search_episode(
        &self,
        imdb_id: &str,
        season: u32,
        episode: u32,
    ) -> Result<Vec<SubtitleTrack>, SubtitleError> {
        let clean = normalize_imdb(imdb_id)?;
        let url = format!(
            "{}/subtitles/series/{clean}:{season}:{episode}.json",
            self.base_url
        );
        self.fetch_list(&url).await
    }

    async fn download(
        &self,
        track: &SubtitleTrack,
        dest_dir: &Path,
    ) -> Result<PathBuf, SubtitleError> {
        self.download_by_url(&track.id, &track.url, &track.lang_code, dest_dir)
            .await
    }
}

/// Cache file name for a downloaded subtitle: `<id>_<lang>_<url hash>.<ext>`.
///
/// The URL hash keeps two different subtitles apart when their ids collide (ids missing
/// from the response fall back to `sub-<index>`, which repeats across titles).
fn cache_file_name(safe_id: &str, safe_lang: &str, url: &str, ext: &str) -> String {
    // FNV-1a: stable across runs and Rust versions, unlike `DefaultHasher`.
    let hash = url.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!(
        "{}_{}_{hash:016x}.{ext}",
        if safe_id.is_empty() { "sub" } else { safe_id },
        if safe_lang.is_empty() {
            "und"
        } else {
            safe_lang
        },
    )
}

fn normalize_imdb(raw: &str) -> Result<String, SubtitleError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SubtitleError::InvalidQuery("empty IMDb ID".into()));
    }
    let digits = trimmed.strip_prefix("tt").unwrap_or(trimmed);
    if !digits.is_empty() && digits.len() <= 16 && digits.bytes().all(|b| b.is_ascii_digit()) {
        Ok(format!("tt{digits}"))
    } else {
        Err(SubtitleError::InvalidQuery(format!(
            "unrecognized IMDb ID: {trimmed}"
        )))
    }
}

#[derive(Debug, Deserialize)]
struct StremioSubtitlesResponse {
    #[serde(default)]
    subtitles: Vec<StremioSubtitleEntry>,
}

#[derive(Debug, Deserialize)]
struct StremioSubtitleEntry {
    id: Option<String>,
    url: String,
    #[serde(default)]
    lang: String,
    #[serde(rename = "subtitleFileName")]
    subtitle_file_name: Option<String>,
    #[serde(rename = "movieReleaseName")]
    movie_release_name: Option<String>,
}

/// Parses a Stremio OpenSubtitles v3 JSON payload into normalized [`SubtitleTrack`]s.
pub fn parse_stremio_v3_response(json: &str) -> Result<Vec<SubtitleTrack>, SubtitleError> {
    parse_stremio_v3_bytes_with_source(json.as_bytes(), "opensubtitles-v3")
}

fn parse_stremio_v3_bytes_with_source(
    bytes: &[u8],
    source_label: &str,
) -> Result<Vec<SubtitleTrack>, SubtitleError> {
    let parsed: StremioSubtitlesResponse = serde_json::from_slice(bytes)?;
    let mut tracks = Vec::with_capacity(parsed.subtitles.len());
    for (idx, entry) in parsed.subtitles.into_iter().enumerate() {
        let trimmed_url = entry.url.trim();
        if !(trimmed_url.starts_with("https://") || trimmed_url.starts_with("http://")) {
            continue;
        }
        let code = entry.lang.trim().to_ascii_lowercase();
        let id = entry
            .id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("sub-{idx}"));
        tracks.push(SubtitleTrack {
            id,
            language_name: language_display_name(&code).to_owned(),
            lang_code: code,
            url: entry.url,
            filename: entry.subtitle_file_name.filter(|s| !s.trim().is_empty()),
            release_name: entry.movie_release_name.filter(|s| !s.trim().is_empty()),
            source: source_label.to_owned(),
        });
    }
    Ok(tracks)
}

/// Orders and caps subtitle results so `preferred_lang` (e.g. `"English"` or `"eng"`)
/// appears first, followed by English, then other languages alphabetically, with at
/// most `max_per_lang` entries per language code. Within a language the input order
/// is kept (and decides the cut), and the same file listed twice counts once.
pub fn rank_and_limit(
    tracks: Vec<SubtitleTrack>,
    preferred_lang: Option<&str>,
    max_per_lang: usize,
) -> Vec<SubtitleTrack> {
    let pref = preferred_lang.map(str::trim).unwrap_or("");
    let pref_lower = pref.to_ascii_lowercase();
    // Settings store two-letter codes ("de"), providers send three-letter ones
    // ("ger"): compare the languages they name, not the spelling.
    let pref_language = language_display_name(&pref_lower);

    let mut per_lang: HashMap<String, usize> = HashMap::new();
    let mut ranked: Vec<(u8, SubtitleTrack)> = Vec::new();
    for t in tracks {
        let prio = if !pref_lower.is_empty()
            && (t.lang_code.eq_ignore_ascii_case(&pref_lower)
                || t.language_name
                    .to_ascii_lowercase()
                    .starts_with(&pref_lower)
                || (pref_language != "Other"
                    && language_display_name(&t.lang_code) == pref_language))
        {
            0
        } else if t.lang_code == "eng" || t.lang_code == "en" {
            1
        } else {
            2
        };
        ranked.push((prio, t));
    }

    // Stable: within a language, the order the providers listed them (their own
    // relevance, e.g. download count) decides which files make the cut. Ids carry
    // no such meaning. The caller hands the providers' results over in a fixed
    // order, so the same search keeps the same choices.
    ranked.sort_by(|(pa, a), (pb, b)| {
        pa.cmp(pb)
            .then_with(|| a.language_name.cmp(&b.language_name))
    });
    // Admit unique files in ranked order, at most `max_per_lang` per language.
    let mut seen = std::collections::HashSet::new();
    ranked
        .into_iter()
        .map(|(_, t)| t)
        .filter(|t| {
            let count = per_lang.entry(t.lang_code.clone()).or_default();
            if *count >= max_per_lang || !seen.insert((t.lang_code.clone(), t.url.clone())) {
                return false;
            }
            *count += 1;
            true
        })
        .collect()
}

/// Converts a SubRip (`.srt`) string to WebVTT (`.vtt`) for Chromecast / web players.
pub fn srt_to_vtt(srt: &str) -> String {
    let body = srt.strip_prefix('\u{feff}').unwrap_or(srt);
    if body.trim_start().starts_with("WEBVTT") {
        let mut out = String::with_capacity(body.len());
        for line in body.split('\n') {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(line.strip_suffix('\r').unwrap_or(line));
        }
        return out;
    }
    let mut out = String::with_capacity(body.len() + 16);
    out.push_str("WEBVTT\n\n");
    for raw_line in body.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some((left, right)) = line.split_once("-->") {
            push_vtt_timestamp(&mut out, left.trim());
            out.push_str(" --> ");
            push_vtt_timestamp(&mut out, right.trim());
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

fn push_vtt_timestamp(out: &mut String, part: &str) {
    for ch in part.chars() {
        out.push(if ch == ',' { '.' } else { ch });
    }
}

/// Maps ISO 639-2 / OpenSubtitles language codes to readable English names.
pub fn language_display_name(code: &str) -> &'static str {
    match code.to_ascii_lowercase().as_str() {
        "eng" | "en" => "English",
        "spa" | "es" => "Spanish",
        "fra" | "fre" | "fr" => "French",
        "deu" | "ger" | "de" => "German",
        "ita" | "it" => "Italian",
        "por" | "pt" => "Portuguese",
        "pob" | "pb" => "Portuguese (Brazil)",
        "rus" | "ru" => "Russian",
        "jpn" | "ja" => "Japanese",
        "kor" | "ko" => "Korean",
        "zho" | "chi" | "zh" | "zht" => "Chinese",
        "ara" | "ar" => "Arabic",
        "hin" | "hi" => "Hindi",
        "nld" | "dut" | "nl" => "Dutch",
        "pol" | "pl" => "Polish",
        "tur" | "tr" => "Turkish",
        "swe" | "sv" => "Swedish",
        "nor" | "no" => "Norwegian",
        "dan" | "da" => "Danish",
        "fin" | "fi" => "Finnish",
        "ces" | "cze" | "cs" => "Czech",
        "hun" | "hu" => "Hungarian",
        "ron" | "rum" | "ro" => "Romanian",
        "ell" | "gre" | "el" => "Greek",
        "heb" | "he" => "Hebrew",
        "ukr" | "uk" => "Ukrainian",
        "vie" | "vi" => "Vietnamese",
        "tha" | "th" => "Thai",
        "ind" | "id" => "Indonesian",
        "bul" | "bg" => "Bulgarian",
        "hrv" | "hr" => "Croatian",
        "srp" | "sr" => "Serbian",
        "slv" | "sl" => "Slovenian",
        "slk" | "slo" | "sk" => "Slovak",
        "fas" | "per" | "fa" => "Persian",
        "kat" | "geo" | "ka" => "Georgian",
        _ => "Other",
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn parses_captured_movie_fixture() {
        let raw = include_str!("../tests/fixtures/movie_tt1727587.json");
        let tracks = parse_stremio_v3_response(raw).unwrap();
        assert!(!tracks.is_empty());
        assert!(tracks.iter().all(|t| t.url.starts_with("http")));
    }

    #[test]
    fn parses_captured_series_fixture() {
        let raw = include_str!("../tests/fixtures/series_tt9900001_s1e1.json");
        let tracks = parse_stremio_v3_response(raw).unwrap();
        assert!(!tracks.is_empty());
        assert!(tracks.iter().all(|t| !t.lang_code.is_empty()));
    }

    #[test]
    fn ranks_preferred_language_first_and_caps_per_lang() {
        let mk = |id: &str, code: &str| SubtitleTrack {
            id: id.into(),
            lang_code: code.into(),
            language_name: language_display_name(code).into(),
            url: format!("https://example.com/{id}.srt"),
            filename: None,
            release_name: None,
            source: "opensubtitles-v3".into(),
        };
        // The provider's own order (best first) decides the cut, not the ids;
        // the same file listed twice counts once.
        let tracks = vec![
            mk("9", "spa"),
            mk("9", "spa"),
            mk("10", "spa"),
            mk("11", "spa"),
        ];
        assert_eq!(
            rank_and_limit(tracks, None, 2)
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            ["9", "10"]
        );
        let input = vec![
            mk("1", "fra"),
            mk("2", "spa"),
            mk("3", "spa"),
            mk("4", "spa"),
            mk("5", "eng"),
        ];
        let ranked = rank_and_limit(input, Some("Spanish"), 2);
        assert_eq!(ranked.len(), 4);
        assert_eq!(ranked[0].lang_code, "spa");
        assert_eq!(ranked[1].lang_code, "spa");
        assert_eq!(ranked[2].lang_code, "eng");
        assert_eq!(ranked[3].lang_code, "fra");
    }

    #[test]
    fn ranks_preferred_language_first_from_a_two_letter_code() {
        let mk = |id: &str, code: &str| SubtitleTrack {
            id: id.into(),
            lang_code: code.into(),
            language_name: language_display_name(code).into(),
            url: format!("https://example.com/{id}.srt"),
            filename: None,
            release_name: None,
            source: "opensubtitles-v3".into(),
        };
        // Settings keep "de"/"es"/"pt"/"tr"/"zh"; the addon sends ISO 639-2 codes,
        // whose names don't start with the two-letter code ("German" vs "de").
        for (pref, wanted) in [
            ("de", "ger"),
            ("es", "spa"),
            ("pt", "por"),
            ("tr", "tur"),
            ("zh", "chi"),
        ] {
            let input = vec![
                mk("1", "ara"),
                mk("2", "eng"),
                mk("3", wanted),
                mk("4", "pob"),
            ];
            let ranked = rank_and_limit(input, Some(pref), 5);
            assert_eq!(ranked[0].lang_code, wanted, "preferred {pref}");
            assert_eq!(ranked[1].lang_code, "eng", "English next for {pref}");
        }
        // Brazilian Portuguese stays its own language.
        let ranked = rank_and_limit(vec![mk("1", "por"), mk("2", "pob")], Some("pob"), 5);
        assert_eq!(ranked[0].lang_code, "pob");
    }

    #[test]
    fn cache_names_differ_for_same_id_and_language() {
        // Fallback ids repeat across titles; different URLs must not share a cache file.
        let a = cache_file_name("sub-0", "eng", "https://subs.test/movie-a.srt", "srt");
        let b = cache_file_name("sub-0", "eng", "https://subs.test/movie-b.srt", "srt");
        assert_ne!(a, b);
        assert_eq!(
            a,
            cache_file_name("sub-0", "eng", "https://subs.test/movie-a.srt", "srt")
        );
        assert!(a.starts_with("sub-0_eng_") && a.ends_with(".srt"));
        assert!(cache_file_name("", "", "u", "vtt").starts_with("sub_und_"));
    }

    #[test]
    fn converts_srt_to_webvtt() {
        let srt = "\u{feff}1\r\n00:00:01,500 --> 00:00:04,000\r\nHello world!\r\n\r\n2\r\n00:00:05,000 --> 00:00:06,250\r\nSecond line\r\n";
        let vtt = srt_to_vtt(srt);
        assert!(vtt.starts_with("WEBVTT\n\n"));
        assert!(vtt.contains("00:00:01.500 --> 00:00:04.000"));
        assert!(vtt.contains("00:00:05.000 --> 00:00:06.250"));
        assert!(!vtt.contains('\r'));
    }

    #[test]
    fn rejects_imdb_path_traversal_and_ssrf_subtitle_urls() {
        assert_eq!(normalize_imdb("tt0468569").unwrap(), "tt0468569");
        assert_eq!(normalize_imdb("0468569").unwrap(), "tt0468569");
        assert!(normalize_imdb("tt/../../evil").is_err());
        assert!(normalize_imdb("tt0468569?foo=bar").is_err());
        assert!(normalize_imdb("tt").is_err());

        assert!(validate_public_subtitle_url("https://subs.opensubtitles.org/123.srt").is_ok());
        assert!(validate_public_subtitle_url("file:///etc/passwd").is_err());
        assert!(validate_public_subtitle_url("http://127.0.0.1:8080/sub.srt").is_err());
        assert!(validate_public_subtitle_url("http://169.254.169.254/latest").is_err());
        assert!(validate_public_subtitle_url("http://192.168.1.1/sub.srt").is_err());
        assert!(validate_public_subtitle_url("http://localhost/sub.srt").is_err());
    }

    #[test]
    fn normalizes_stremio_subtitle_addon_urls_and_parses_cooldown() {
        assert_eq!(
            normalize_stremio_subtitle_url("stremio://subs.example.test/manifest.json").unwrap(),
            "https://subs.example.test"
        );
        assert_eq!(
            normalize_stremio_subtitle_url("http://127.0.0.1:7001/sub/manifest.json/").unwrap(),
            "http://127.0.0.1:7001/sub"
        );
        assert!(normalize_stremio_subtitle_url("https://user:pass@subs.example.test").is_err());
        assert!(normalize_stremio_subtitle_url("https://subs.example.test?a=1").is_err());
        assert_eq!(
            normalize_stremio_subtitle_url("subs.example.test/manifest.json").unwrap(),
            "https://subs.example.test"
        );

        assert_eq!(
            parse_cooldown_secs(reqwest::StatusCode::TOO_MANY_REQUESTS, Some("5")),
            Some(MIN_COOLDOWN_SECS)
        );
        assert_eq!(
            parse_cooldown_secs(reqwest::StatusCode::FORBIDDEN, None),
            Some(DEFAULT_COOLDOWN_SECS)
        );
        assert_eq!(
            parse_cooldown_secs(reqwest::StatusCode::SERVICE_UNAVAILABLE, Some("99999")),
            Some(MAX_COOLDOWN_SECS)
        );
        assert_eq!(parse_cooldown_secs(reqwest::StatusCode::OK, None), None);
    }

    #[tokio::test]
    async fn caches_search_results_and_backs_off_on_429() {
        use std::sync::atomic::AtomicUsize;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = Arc::clone(&hits);

        let srv = tokio::spawn(async move {
            for _ in 0..3 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 1024];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let c = hits_srv.fetch_add(1, Ordering::SeqCst);
                let resp = if req.contains("tt9999999") {
                    "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 45\r\nContent-Length: 0\r\n\r\n"
                        .to_owned()
                } else {
                    let body = r#"{"subtitles":[{"id":"1","lang":"eng","url":"https://subs.example.test/1.srt"}]}"#;
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    )
                };
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
                if c >= 2 {
                    break;
                }
            }
        });

        let provider = OpenSubtitlesV3Provider::with_base_url_and_label(
            format!("http://{addr}"),
            "test-addon",
        )
        .unwrap();

        let first = provider.search_movie("tt0468569").await.unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].source, "test-addon");

        // Second identical search hits the 5-min in-memory cache (still only 1 HTTP call).
        let second = provider.search_movie("tt0468569").await.unwrap();
        assert_eq!(second.len(), 1);
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // 429 puts the provider into cooldown; subsequent non-cached request skips network.
        assert!(provider.search_movie("tt9999999").await.is_err());
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        let err = provider.search_movie("tt0111161").await.unwrap_err();
        assert!(err.to_string().contains("cooldown"));
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        srv.abort();
    }
}
