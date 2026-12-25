//! Stream source aggregator for Phoenix Player.
//!
//! Ships with no providers. Users add Stremio stream addons
//! (`/stream/movie/{imdb}.json`, `/stream/series/{imdb}:{s}:{e}.json`) in Settings.
//! Addons are queried in parallel, results are deduplicated by
//! `(info_hash, file_index)`, hosts that answer `429`/`403`/`503` get a cooldown,
//! and the list is sorted by swarm health (`seeds + peers`).

use async_trait::async_trait;
use phoenix_core::{Quality, TorrentSource};
use serde::Deserialize;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use url::Url;

/// How long aggregated torrent lists stay cached in memory.
const SOURCES_CACHE_TTL: Duration = Duration::from_secs(3 * 60);
/// Upper bound on cached movie/episode source lists.
const SOURCES_CACHE_MAX: usize = 128;
/// Max time to wait on slower straggler providers once at least one fast
/// provider has already returned live results.
const STRAGGLER_GRACE: Duration = Duration::from_millis(1_500);
/// Hard cap for Stremio stream addon queries.
const STREMIO_TIMEOUT: Duration = Duration::from_secs(8);
/// Hard cap for `/manifest.json` inspection calls.
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(8);
/// Maximum JSON payload read from any stream addon (stops gzip-bomb OOM).
const MAX_ADDON_BODY_BYTES: usize = 16 * 1024 * 1024;
/// Maximum JSON payload read when inspecting an addon manifest (2 MiB).
const MAX_MANIFEST_BODY_BYTES: usize = 2 * 1024 * 1024;
/// Maximum JSON payload read when importing a remote sources bundle (512 KiB).
const MAX_BUNDLE_BODY_BYTES: usize = 512 * 1024;

/// Default cooldown when an upstream returns `429`, `403`, or `503` (3 min).
const DEFAULT_COOLDOWN_SECS: u64 = 180;
/// Lower bound for `Retry-After` clamping (30s).
const MIN_COOLDOWN_SECS: u64 = 30;
/// Upper bound for `Retry-After` clamping (10m).
const MAX_COOLDOWN_SECS: u64 = 600;

async fn read_bounded_bytes(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, SourcesError> {
    if resp
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return Err(SourcesError::InvalidQuery(
            "addon response exceeds size limit".into(),
        ));
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(SourcesError::InvalidQuery(
                "addon response exceeds size limit".into(),
            ));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

/// Errors from torrent source providers.
#[derive(Debug, thiserror::Error)]
pub enum SourcesError {
    /// HTTP transport or non-2xx error.
    #[error("sources network error: {0}")]
    Http(#[from] reqwest::Error),
    /// Parsing provider JSON failed.
    #[error("sources parse error: {0}")]
    Parse(#[from] serde_json::Error),
    /// This request was throttled or skipped because its host is cooling down.
    #[error("source temporarily unavailable")]
    CoolingDown,
    /// Invalid IMDb ID, addon URL, or parameters.
    #[error("invalid source query: {0}")]
    InvalidQuery(String),
}

/// User-configured stream providers (empty by default).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourcesConfig {
    /// Stremio stream addon base URLs (e.g. `https://addon.example.test`).
    pub stremio_addons: Vec<String>,
}

/// Metadata parsed from a Stremio addon's `/manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StremioManifestInfo {
    /// Display name from the manifest (or host fallback).
    pub name: String,
    /// Optional addon version string.
    pub version: Option<String>,
    /// Optional human-readable description.
    pub description: Option<String>,
    /// Normalized addon base URL (without `/manifest.json`).
    pub base_url: String,
    /// Whether the addon declares the `stream` resource.
    pub has_stream: bool,
    /// Whether the addon declares the `subtitles` resource.
    pub has_subtitles: bool,
    /// Whether the addon declares the `catalog` resource or non-empty `catalogs`.
    pub has_catalog: bool,
}

/// Validates and normalizes a Stremio addon URL (`https://...`, `http://...`,
/// `stremio://...` or a bare `host/path`, which gets `https://`), stripping any
/// trailing `/manifest.json` and `/`.
pub fn normalize_stremio_addon_url(raw: &str) -> Result<String, SourcesError> {
    let with_scheme = phoenix_core::assume_https(raw);
    let trimmed = with_scheme.as_ref();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(SourcesError::InvalidQuery(format!(
            "invalid addon URL: {raw}"
        )));
    }
    let normalized = if let Some(rest) = trimmed.strip_prefix("stremio://") {
        format!("https://{rest}")
    } else {
        trimmed.to_owned()
    };
    let parsed = Url::parse(&normalized)
        .map_err(|_| SourcesError::InvalidQuery(format!("invalid addon URL: {raw}")))?;
    if !matches!(parsed.scheme(), "https" | "http")
        || parsed.host().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(SourcesError::InvalidQuery(format!(
            "addon URL must be a plain http(s) URL without credentials or query: {raw}"
        )));
    }
    let mut s = parsed.as_str().trim_end_matches('/').to_owned();
    if let Some(stripped) = s.strip_suffix("/manifest.json") {
        s = stripped.trim_end_matches('/').to_owned();
    }
    Ok(s)
}

/// Derives a short display label for an addon URL (e.g. `addon.example.test`).
fn label_for_url(base_url: &str) -> String {
    Url::parse(base_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_else(|| "Addon".into())
}

/// Trait implemented by every torrent source provider.
#[async_trait]
pub trait TorrentSourceProvider: Send + Sync {
    /// Human-readable provider name.
    fn name(&self) -> &'static str;

    /// Fetches torrent sources for a movie by IMDb ID (`tt...`).
    async fn movie_sources(&self, imdb_id: &str) -> Result<Vec<TorrentSource>, SourcesError>;

    /// Fetches torrent sources for a TV episode.
    async fn episode_sources(
        &self,
        imdb_id: &str,
        season: u32,
        episode: u32,
    ) -> Result<Vec<TorrentSource>, SourcesError>;
}

/// Per-host circuit breaker / cooldown table for HTTP `429`, `403`, and `503`.
#[derive(Debug, Default)]
struct HostCooldown {
    until: Mutex<HashMap<String, Instant>>,
}

impl HostCooldown {
    fn host_key(url: &str) -> Option<String> {
        Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
    }

    fn remaining_secs(&self, host: &str) -> Option<u64> {
        let mut g = self.until.lock().ok()?;
        let now = Instant::now();
        if let Some(&deadline) = g.get(host) {
            if deadline > now {
                return Some(deadline.saturating_duration_since(now).as_secs().max(1));
            }
            g.remove(host);
        }
        None
    }

    fn record_http_status(
        &self,
        host: &str,
        status: reqwest::StatusCode,
        retry_after: Option<&str>,
    ) -> Option<Duration> {
        if !matches!(
            status,
            reqwest::StatusCode::TOO_MANY_REQUESTS
                | reqwest::StatusCode::FORBIDDEN
                | reqwest::StatusCode::SERVICE_UNAVAILABLE
        ) {
            return None;
        }
        let secs = retry_after
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map_or(DEFAULT_COOLDOWN_SECS, |s| {
                s.clamp(MIN_COOLDOWN_SECS, MAX_COOLDOWN_SECS)
            });
        let dur = Duration::from_secs(secs);
        if let Ok(mut g) = self.until.lock() {
            g.insert(host.to_ascii_lowercase(), Instant::now() + dur);
        }
        Some(dur)
    }

    fn snapshot(&self) -> Vec<(String, u64)> {
        let Ok(mut g) = self.until.lock() else {
            return Vec::new();
        };
        let now = Instant::now();
        g.retain(|_, &mut deadline| deadline > now);
        g.iter()
            .map(|(h, &d)| (h.clone(), d.saturating_duration_since(now).as_secs().max(1)))
            .collect()
    }

    #[cfg(test)]
    fn clear(&self) {
        if let Ok(mut g) = self.until.lock() {
            g.clear();
        }
    }
}

/// The streams and explanations for one movie or episode lookup.
#[derive(Debug, Clone, Default)]
pub struct SourceResults {
    /// All playable sources, sorted by peer health.
    pub sources: Vec<TorrentSource>,
    /// Labels of providers with only web links in this response.
    pub web_only_addons: Vec<String>,
    /// Hosts throttled or skipped during this lookup.
    pub cooling_down_hosts: Vec<String>,
}

type CachedSources = Arc<SourceResults>;
type SourceTx = watch::Sender<Option<Option<CachedSources>>>;

#[derive(Debug, Default)]
struct SourcesCacheInner {
    entries: HashMap<String, (Instant, CachedSources)>,
    in_flight: HashMap<String, SourceTx>,
}

/// Aggregates user-configured Stremio stream addons in parallel, deduplicates
/// by `(info_hash, file_index)`, and sorts by peer health.
#[derive(Debug)]
pub struct SourceAggregator {
    http: reqwest::Client,
    providers: RwLock<Arc<ProviderSet>>,
}

// All request state belongs to one configuration. A late reply can populate
// only the old set, which goes away when its last caller finishes.
#[derive(Debug, Default)]
struct ProviderSet {
    config: SourcesConfig,
    cooldown: Arc<HostCooldown>,
    cache: Mutex<SourcesCacheInner>,
}

impl SourceAggregator {
    /// Creates an aggregator with no providers.
    pub fn new() -> Result<Self, SourcesError> {
        Self::with_config(SourcesConfig::default())
    }

    /// Creates an aggregator with an initial [`SourcesConfig`].
    pub fn with_config(config: SourcesConfig) -> Result<Self, SourcesError> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("PhoenixPlayer/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .pool_idle_timeout(Duration::from_secs(60))
            // Notices a connection that died while the device slept.
            .http2_keep_alive_interval(Duration::from_secs(5))
            .http2_keep_alive_timeout(Duration::from_secs(5))
            .http2_keep_alive_while_idle(true)
            .tcp_nodelay(true)
            .gzip(true)
            .build()?;
        let normalized = normalize_config(config);
        Ok(Self {
            http,
            providers: RwLock::new(Arc::new(ProviderSet {
                config: normalized,
                ..Default::default()
            })),
        })
    }

    /// Replaces the active provider configuration live (e.g. after saving
    /// Settings → Sources & Addons) and clears cached source lists and cooldowns.
    pub fn configure(&self, config: SourcesConfig) {
        let normalized = normalize_config(config);
        if let Ok(mut g) = self.providers.write()
            && g.config != normalized
        {
            *g = Arc::new(ProviderSet {
                config: normalized,
                ..Default::default()
            });
        }
    }

    /// Returns whether at least one stream addon is configured.
    pub fn has_configured_providers(&self) -> bool {
        !self.current_config().config.stremio_addons.is_empty()
    }

    /// Lists hosts currently in HTTP `429`/`403`/`503` cooldown as `(host, remaining_secs)`.
    pub fn cooling_down_hosts(&self) -> Vec<(String, u64)> {
        self.current_config().cooldown.snapshot()
    }

    /// Fetches and validates a Stremio addon's `/manifest.json`.
    pub async fn inspect_stremio_addon(
        &self,
        raw_url: &str,
    ) -> Result<StremioManifestInfo, SourcesError> {
        inspect_stremio_addon(&self.http, raw_url).await
    }

    /// Fetches a user-provided data-only JSON sources bundle from `raw_url`
    /// (bounded to 512 KiB, 8s timeout, plain `http(s)://` without credentials).
    pub async fn fetch_bundle_json(&self, raw_url: &str) -> Result<String, SourcesError> {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(SourcesError::InvalidQuery(format!(
                "invalid bundle URL: {raw_url}"
            )));
        }
        let parsed = Url::parse(trimmed)
            .map_err(|_| SourcesError::InvalidQuery(format!("invalid bundle URL: {raw_url}")))?;
        if !matches!(parsed.scheme(), "https" | "http")
            || parsed.host().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err(SourcesError::InvalidQuery(
                "bundle URL must use http:// or https:// without credentials".into(),
            ));
        }
        let resp = self
            .http
            .get(parsed)
            .timeout(MANIFEST_TIMEOUT)
            .send()
            .await?
            .error_for_status()?;
        let bytes = read_bounded_bytes(resp, MAX_BUNDLE_BODY_BYTES).await?;
        String::from_utf8(bytes)
            .map_err(|_| SourcesError::InvalidQuery("bundle response is not valid UTF-8".into()))
    }

    fn current_config(&self) -> Arc<ProviderSet> {
        self.providers
            .read()
            .map(|g| Arc::clone(&g))
            .unwrap_or_default()
    }
}

impl ProviderSet {
    async fn cached_or_fetch<F, Fut>(
        &self,
        key: &str,
        fetch: F,
    ) -> Result<SourceResults, SourcesError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<SourceResults, SourcesError>>,
    {
        enum Action {
            Hit(CachedSources),
            Wait(watch::Receiver<Option<Option<CachedSources>>>),
            Leader(SourceTx),
        }

        let action = self.cache.lock().ok().map(|mut g| {
            if let Some((at, list)) = g.entries.get(key) {
                if at.elapsed() < SOURCES_CACHE_TTL {
                    return Action::Hit(Arc::clone(list));
                }
                g.entries.remove(key);
            }
            if let Some(tx) = g.in_flight.get(key) {
                return Action::Wait(tx.subscribe());
            }
            let (tx, _rx) = watch::channel(None);
            g.in_flight.insert(key.to_owned(), tx.clone());
            Action::Leader(tx)
        });

        match action {
            Some(Action::Hit(list)) => Ok((*list).clone()),
            Some(Action::Wait(mut rx)) => {
                loop {
                    if let Some(res) = rx.borrow().clone() {
                        if let Some(list) = res {
                            return Ok((*list).clone());
                        }
                        break;
                    }
                    if rx.changed().await.is_err() {
                        break;
                    }
                }
                fetch().await
            }
            Some(Action::Leader(tx)) => {
                struct Guard<'a> {
                    cache: &'a Mutex<SourcesCacheInner>,
                    key: String,
                    tx: Option<SourceTx>,
                }
                impl Drop for Guard<'_> {
                    fn drop(&mut self) {
                        if let Some(tx) = self.tx.take() {
                            if let Ok(mut g) = self.cache.lock() {
                                g.in_flight.remove(&self.key);
                            }
                            let _ = tx.send(Some(None));
                        }
                    }
                }
                let mut guard = Guard {
                    cache: &self.cache,
                    key: key.to_owned(),
                    tx: Some(tx),
                };
                match fetch().await {
                    Ok(list) => {
                        let shared: CachedSources = Arc::new(list.clone());
                        if let Ok(mut g) = self.cache.lock() {
                            g.in_flight.remove(key);
                            if !list.sources.is_empty() {
                                if g.entries.len() >= SOURCES_CACHE_MAX {
                                    g.entries
                                        .retain(|_, (at, _)| at.elapsed() < SOURCES_CACHE_TTL);
                                }
                                if g.entries.len() >= SOURCES_CACHE_MAX
                                    && let Some(oldest) = g
                                        .entries
                                        .iter()
                                        .min_by_key(|(_, (at, _))| *at)
                                        .map(|(k, _)| k.clone())
                                {
                                    g.entries.remove(&oldest);
                                }
                                g.entries
                                    .insert(key.to_owned(), (Instant::now(), Arc::clone(&shared)));
                            }
                        }
                        if let Some(tx) = guard.tx.take() {
                            let _ = tx.send(Some(Some(shared)));
                        }
                        Ok(list)
                    }
                    Err(e) => Err(e),
                }
            }
            None => fetch().await,
        }
    }
}

impl SourceAggregator {
    /// Looks up a movie with its own provider hints.
    pub async fn movie_sources(&self, imdb_id: &str) -> Result<SourceResults, SourcesError> {
        let id = normalize_imdb(imdb_id)?;
        self.lookup(format!("movie/{id}")).await
    }

    /// Looks up an episode with its own provider hints.
    pub async fn episode_sources(
        &self,
        imdb_id: &str,
        season: u32,
        episode: u32,
    ) -> Result<SourceResults, SourcesError> {
        let id = normalize_imdb(imdb_id)?;
        self.lookup(format!("series/{id}:{season}:{episode}")).await
    }

    async fn lookup(&self, resource: String) -> Result<SourceResults, SourcesError> {
        let cfg = self.current_config();
        cfg.cached_or_fetch(&resource, || async {
            let mut set = tokio::task::JoinSet::new();
            for addon in &cfg.config.stremio_addons {
                let label = label_for_url(addon);
                let url = format!("{addon}/stream/{resource}.json");
                let http = self.http.clone();
                let cooldown = Arc::clone(&cfg.cooldown);
                set.spawn(async move {
                    let fetch = async {
                        let body = send_with_cooldown(&http, &cooldown, &url).await?;
                        parse_stremio_streams_bytes(&body, &label)
                    };
                    let mut batch = SourceResults::default();
                    match tokio::time::timeout(STREMIO_TIMEOUT, fetch).await {
                        Ok(Ok(answer)) => {
                            if answer.is_web_only() {
                                batch.web_only_addons.push(label);
                            }
                            batch.sources = answer.sources;
                        }
                        Ok(Err(SourcesError::CoolingDown)) => batch.cooling_down_hosts.push(label),
                        Ok(Err(error)) => warn_lookup_failure(&error),
                        Err(_) => tracing::warn!(target: "phoenix_diag::sources.lookup::timeout", "source query timed out"),
                    }
                    batch
                });
            }
            Ok(collect_with_straggler_grace(set, STRAGGLER_GRACE).await)
        })
        .await
    }
}

fn normalize_config(cfg: SourcesConfig) -> SourcesConfig {
    let mut stremio_addons = Vec::new();
    for raw in cfg.stremio_addons {
        if let Ok(norm) = normalize_stremio_addon_url(&raw)
            && !stremio_addons.iter().any(|u| u == &norm)
        {
            stremio_addons.push(norm);
        }
    }
    SourcesConfig { stremio_addons }
}

/// Collects results from `set`. Once at least one task produces non-empty
/// results, remaining stragglers share a bounded `grace` window so one hung
/// provider never stalls the Details screen.
async fn collect_with_straggler_grace(
    mut set: tokio::task::JoinSet<SourceResults>,
    grace: Duration,
) -> SourceResults {
    let mut all = SourceResults::default();
    let mut deadline: Option<tokio::time::Instant> = None;

    while !set.is_empty() {
        let next = match deadline {
            Some(until) => match tokio::time::timeout_at(until, set.join_next()).await {
                Ok(item) => item,
                Err(_) => {
                    set.abort_all();
                    break;
                }
            },
            None => set.join_next().await,
        };
        let Some(joined) = next else {
            break;
        };
        if let Ok(batch) = joined {
            if !batch.sources.is_empty() && deadline.is_none() {
                deadline = Some(tokio::time::Instant::now() + grace);
            }
            all.sources.extend(batch.sources);
            all.web_only_addons.extend(batch.web_only_addons);
            all.cooling_down_hosts.extend(batch.cooling_down_hosts);
        }
    }
    all.sources = merge_and_sort(all.sources);
    for labels in [&mut all.web_only_addons, &mut all.cooling_down_hosts] {
        labels.sort();
        labels.dedup();
    }
    all
}

fn normalize_imdb(raw: &str) -> Result<String, SourcesError> {
    let trimmed = raw.trim();
    if trimmed.strip_prefix("tt").is_some_and(|digits| {
        !digits.is_empty() && digits.len() <= 16 && digits.bytes().all(|b| b.is_ascii_digit())
    }) {
        Ok(trimmed.to_owned())
    } else {
        Err(SourcesError::InvalidQuery(format!(
            "invalid IMDb ID: {raw}"
        )))
    }
}

/// Builds a magnet URI from a hex info hash and display title. Peers are found
/// through DHT unless the addon supplied trackers.
pub fn build_magnet(info_hash: &str, display_name: &str) -> String {
    build_magnet_with_trackers(info_hash, display_name, &[])
}

/// Builds a magnet URI that lists the addon-supplied `trackers`.
fn build_magnet_with_trackers(info_hash: &str, display_name: &str, trackers: &[String]) -> String {
    let mut magnet = String::with_capacity(
        "magnet:?xt=urn:btih:".len() + info_hash.len() + 4 + display_name.len(),
    );
    magnet.push_str("magnet:?xt=urn:btih:");
    for b in info_hash.bytes() {
        magnet.push(b.to_ascii_lowercase() as char);
    }
    magnet.push_str("&dn=");
    for chunk in url::form_urlencoded::byte_serialize(display_name.as_bytes()) {
        magnet.push_str(chunk);
    }
    let mut seen: Vec<&str> = Vec::with_capacity(trackers.len());
    for tr in trackers {
        if seen.iter().any(|t| t.eq_ignore_ascii_case(tr)) {
            continue;
        }
        seen.push(tr);
        magnet.push_str("&tr=");
        for chunk in url::form_urlencoded::byte_serialize(tr.as_bytes()) {
            magnet.push_str(chunk);
        }
    }
    magnet
}

/// Extracts the normalized lowercase 40-char hex info hash from a magnet URI.
pub fn extract_info_hash(magnet: &str) -> Option<String> {
    let lower = magnet.to_ascii_lowercase();
    let idx = lower.find("xt=urn:btih:")?;
    let rest = &magnet[idx + "xt=urn:btih:".len()..];
    let raw = rest.split('&').next()?.trim();
    if raw.len() == 40 && raw.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(raw.to_ascii_lowercase());
    }
    if raw.len() == 32 {
        return base32_to_hex(raw);
    }
    if !raw.is_empty() {
        Some(raw.to_ascii_lowercase())
    } else {
        None
    }
}

fn base32_to_hex(value: &str) -> Option<String> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut bits = Vec::with_capacity(value.len() * 5);
    for b in value.bytes() {
        let upper = b.to_ascii_uppercase();
        let pos = ALPHABET.iter().position(|&c| c == upper)?;
        for shift in (0..5).rev() {
            bits.push((pos >> shift) & 1);
        }
    }
    let mut hex = String::with_capacity(bits.len() / 4);
    for chunk in bits.chunks_exact(4) {
        let nibble = (chunk[0] << 3) | (chunk[1] << 2) | (chunk[2] << 1) | chunk[3];
        if let Some(ch) = char::from_digit(nibble as u32, 16) {
            hex.push(ch);
        }
    }
    Some(hex)
}

/// Deduplicates sources by `(info_hash, file_index)` (merging seed/peer counts
/// and metadata) and sorts by swarm health (`seeds + peers`, then `seeds`, then quality).
pub fn merge_and_sort(sources: Vec<TorrentSource>) -> Vec<TorrentSource> {
    let mut by_key: HashMap<String, TorrentSource> = HashMap::new();
    let mut order = Vec::new();

    for (idx, src) in sources.into_iter().enumerate() {
        let key = extract_info_hash(&src.magnet)
            .map(|h| match src.file_index {
                Some(fi) => format!("{h}:{fi}"),
                None => h,
            })
            .unwrap_or_else(|| format!("raw:{idx}:{}", src.magnet));

        if let Some(existing) = by_key.get_mut(&key) {
            existing.seeds = existing.seeds.max(src.seeds);
            existing.peers = existing.peers.max(src.peers);
            if existing.size_bytes.is_none() {
                existing.size_bytes = src.size_bytes;
            }
            if existing.file_index.is_none() {
                existing.file_index = src.file_index;
            }
            if existing.file_hint.is_none() {
                existing.file_hint = src.file_hint;
            }
            if existing.language.is_none() {
                existing.language = src.language;
            }
            if existing.title.as_deref().unwrap_or("").len()
                < src.title.as_deref().unwrap_or("").len()
            {
                existing.title = src.title;
            }
            if existing.quality.height < src.quality.height {
                existing.quality = src.quality;
            }
        } else {
            order.push(key.clone());
            by_key.insert(key, src);
        }
    }

    let mut merged: Vec<TorrentSource> = order
        .into_iter()
        .filter_map(|k| by_key.remove(&k))
        .collect();

    merged.sort_by(|a, b| {
        let a_swarm = a.seeds.saturating_add(a.peers);
        let b_swarm = b.seeds.saturating_add(b.peers);
        b_swarm
            .cmp(&a_swarm)
            .then_with(|| b.seeds.cmp(&a.seeds))
            .then_with(|| b.quality.height.cmp(&a.quality.height))
    });
    merged
}

// ---------------------------------------------------------------------------
// Stremio Addon Manifest Inspector
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct StremioManifestWire {
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    resources: Vec<serde_json::Value>,
    #[serde(default)]
    catalogs: Vec<serde_json::Value>,
}

/// Parses a Stremio addon `/manifest.json` payload into [`StremioManifestInfo`].
pub fn parse_stremio_manifest(
    bytes: &[u8],
    base_url: &str,
) -> Result<StremioManifestInfo, SourcesError> {
    let wire: StremioManifestWire = serde_json::from_slice(bytes)?;
    let mut has_stream = false;
    let mut has_subtitles = false;
    let mut has_catalog = !wire.catalogs.is_empty();

    for res in &wire.resources {
        let name = res
            .as_str()
            .or_else(|| res.get("name").and_then(serde_json::Value::as_str))
            .unwrap_or("");
        match name {
            "stream" => has_stream = true,
            "subtitles" => has_subtitles = true,
            "catalog" | "meta" => has_catalog = true,
            _ => {}
        }
    }

    let name = if wire.name.trim().is_empty() {
        label_for_url(base_url)
    } else {
        wire.name.trim().to_owned()
    };

    Ok(StremioManifestInfo {
        name,
        version: wire.version.filter(|s| !s.trim().is_empty()),
        description: wire.description.filter(|s| !s.trim().is_empty()),
        base_url: base_url.to_owned(),
        has_stream,
        has_subtitles,
        has_catalog,
    })
}

/// Fetches and validates a Stremio addon's `/manifest.json`.
pub async fn inspect_stremio_addon(
    http: &reqwest::Client,
    raw_url: &str,
) -> Result<StremioManifestInfo, SourcesError> {
    let base_url = normalize_stremio_addon_url(raw_url)?;
    let manifest_url = format!("{base_url}/manifest.json");
    let resp = http
        .get(&manifest_url)
        .timeout(MANIFEST_TIMEOUT)
        .send()
        .await?
        .error_for_status()?;
    let bytes = read_bounded_bytes(resp, MAX_MANIFEST_BODY_BYTES).await?;
    parse_stremio_manifest(&bytes, &base_url)
}

// ---------------------------------------------------------------------------
// Protocol 1: Generic Stremio Stream Addon (/stream/{movie|series}/{id}.json)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct StremioStreamsResponse {
    #[serde(default)]
    streams: Vec<StremioStreamEntry>,
}

#[derive(Debug, Deserialize)]
struct StremioStreamEntry {
    #[serde(default)]
    name: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    description: String,
    #[serde(rename = "infoHash")]
    info_hash: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(rename = "fileIdx")]
    file_idx: Option<usize>,
    #[serde(default)]
    sources: Vec<String>,
    #[serde(rename = "behaviorHints")]
    behavior_hints: Option<StremioBehaviorHints>,
}

#[derive(Debug, Deserialize)]
struct StremioBehaviorHints {
    filename: Option<String>,
    #[serde(rename = "videoSize")]
    video_size: Option<u64>,
}

// Distinct static callsites let the diagnostic layer throttle each cause
// separately. Never put a request, provider label or response in an event.
fn warn_lookup_status(status: u16) {
    match status {
        400 => tracing::warn!(target: "phoenix_diag::sources.lookup::http_400", "bad request"),
        401 => tracing::warn!(target: "phoenix_diag::sources.lookup::http_401", "unauthorized"),
        403 => tracing::warn!(target: "phoenix_diag::sources.lookup::http_403", "forbidden"),
        404 => tracing::warn!(target: "phoenix_diag::sources.lookup::http_404", "route missing"),
        429 => tracing::warn!(target: "phoenix_diag::sources.lookup::http_429", "rate limited"),
        503 => {
            tracing::warn!(target: "phoenix_diag::sources.lookup::http_503", "service unavailable")
        }
        _ if status < 500 => {
            tracing::warn!(target: "phoenix_diag::sources.lookup::http_4xx", "request rejected")
        }
        _ => tracing::warn!(target: "phoenix_diag::sources.lookup::http_5xx", "server error"),
    }
}

fn warn_lookup_failure(error: &SourcesError) {
    match error {
        SourcesError::Http(e) if e.is_timeout() => {
            tracing::warn!(target: "phoenix_diag::sources.lookup::timeout", "request timed out")
        }
        SourcesError::Http(e) if e.is_connect() => {
            tracing::warn!(target: "phoenix_diag::sources.lookup::connect_failed", "connection failed")
        }
        SourcesError::Http(e) => match e.status() {
            Some(status) => warn_lookup_status(status.as_u16()),
            None => {
                tracing::warn!(target: "phoenix_diag::sources.lookup::network", "network error")
            }
        },
        SourcesError::Parse(_) => {
            tracing::warn!(target: "phoenix_diag::sources.lookup::invalid_json", "invalid stream response")
        }
        SourcesError::InvalidQuery(reason) if reason == "addon response exceeds size limit" => {
            tracing::warn!(target: "phoenix_diag::sources.lookup::response_too_large", "response too large")
        }
        SourcesError::InvalidQuery(_) => {
            tracing::warn!(target: "phoenix_diag::sources.lookup::invalid_input", "invalid request")
        }
        SourcesError::CoolingDown => {} // Already reported when the cooldown started.
    }
}

async fn send_with_cooldown(
    http: &reqwest::Client,
    cooldown: &HostCooldown,
    url: &str,
) -> Result<Vec<u8>, SourcesError> {
    let host = HostCooldown::host_key(url);
    if let Some(ref h) = host
        && cooldown.remaining_secs(h).is_some()
    {
        return Err(SourcesError::CoolingDown);
    }
    let resp = http.get(url).send().await?;
    let status = resp.status();
    if let Some(ref h) = host {
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok());
        if cooldown
            .record_http_status(h, status, retry_after)
            .is_some()
        {
            warn_lookup_status(status.as_u16());
            return Err(SourcesError::CoolingDown);
        }
    }
    let resp = resp.error_for_status()?;
    read_bounded_bytes(resp, MAX_ADDON_BODY_BYTES).await
}

/// Parses a Stremio stream addon JSON response into normalized [`TorrentSource`]s.
pub fn parse_stremio_streams_json(
    json: &str,
    provider_label: &str,
) -> Result<Vec<TorrentSource>, SourcesError> {
    parse_stremio_streams_bytes(json.as_bytes(), provider_label).map(|p| p.sources)
}

/// One addon's answer: its torrents, and how many web links were skipped.
#[derive(Debug, Default)]
struct ParsedStreams {
    sources: Vec<TorrentSource>,
    /// Streams with an `http(s)://` url and no torrent (debrid or HTTP links).
    web_links: usize,
}

impl ParsedStreams {
    /// Web links only: the addon answered, but with nothing this app plays.
    fn is_web_only(&self) -> bool {
        self.sources.is_empty() && self.web_links > 0
    }
}

fn parse_stremio_streams_bytes(
    bytes: &[u8],
    provider_label: &str,
) -> Result<ParsedStreams, SourcesError> {
    let parsed: StremioStreamsResponse = serde_json::from_slice(bytes)?;
    let mut out = Vec::with_capacity(parsed.streams.len());
    let mut web_links = 0;

    for s in parsed.streams {
        let hash = s
            .info_hash
            .as_deref()
            .map(str::trim)
            .filter(|h| h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(str::to_ascii_lowercase)
            .or_else(|| {
                s.url
                    .as_deref()
                    .filter(|u| u.trim_start().to_ascii_lowercase().starts_with("magnet:"))
                    .and_then(extract_info_hash)
            });
        let Some(hash) = hash else {
            let url = s.url.as_deref().unwrap_or("").trim_start();
            if url
                .get(..7)
                .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
                || url
                    .get(..8)
                    .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
            {
                web_links += 1;
            }
            continue;
        };

        // Stremio v3 addons populate either `title` or `description`.
        let text_block = if !s.title.trim().is_empty() {
            s.title.as_str()
        } else {
            s.description.as_str()
        };
        let lines: Vec<&str> = text_block
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let release_title = lines
            .first()
            .copied()
            .or_else(|| {
                s.behavior_hints
                    .as_ref()
                    .and_then(|b| b.filename.as_deref())
                    .filter(|f| !f.trim().is_empty())
            })
            .unwrap_or("Stream")
            .to_owned();

        let seeds = lines
            .iter()
            .find_map(|l| parse_stremio_seeds(l))
            .unwrap_or(0);
        // `videoSize` is the one file that gets played and downloaded; the
        // size in the title is often the whole torrent, which for a season
        // pack is many times one episode (and would wrongly fail the
        // free-space check).
        let size_bytes = s
            .behavior_hints
            .as_ref()
            .and_then(|b| b.video_size)
            .filter(|&n| n > 0)
            .or_else(|| lines.iter().find_map(|l| parse_stremio_size(l)));
        let indexer = lines.iter().find_map(|l| parse_stremio_indexer(l));
        let provider = match indexer {
            Some(idx) => format!("{provider_label} · {idx}"),
            None => provider_label.to_owned(),
        };
        let lang_line = lines.last().copied().unwrap_or("");
        let quality = parse_quality_from_text(&format!("{} {}", s.name, release_title));
        let language = detect_language(lang_line, &release_title);
        let file_hint = s
            .behavior_hints
            .and_then(|b| b.filename)
            .filter(|f| !f.trim().is_empty());

        let extra_trackers: Vec<String> = s
            .sources
            .into_iter()
            .filter_map(|entry| {
                entry
                    .strip_prefix("tracker:")
                    .map(str::trim)
                    .map(str::to_owned)
            })
            .filter(|t| {
                t.starts_with("udp://") || t.starts_with("http://") || t.starts_with("https://")
            })
            .collect();

        out.push(TorrentSource {
            magnet: build_magnet_with_trackers(&hash, &release_title, &extra_trackers),
            quality,
            language: Some(language),
            seeds,
            peers: 0,
            size_bytes,
            title: Some(release_title),
            provider: Some(provider),
            file_hint,
            file_index: s.file_idx,
        });
    }
    Ok(ParsedStreams {
        sources: out,
        web_links,
    })
}

fn parse_stremio_seeds(line: &str) -> Option<u32> {
    for marker in ['👤', '👥'] {
        if let Some((_, after)) = line.split_once(marker) {
            let trimmed = after.trim_start();
            let len = trimmed.bytes().take_while(u8::is_ascii_digit).count();
            if len > 0 {
                return trimmed[..len].parse().ok();
            }
        }
    }
    let lower = line.to_ascii_lowercase();
    for prefix in ["seeds:", "seeders:"] {
        if let Some(idx) = lower.find(prefix) {
            let after = line[idx + prefix.len()..].trim_start();
            let len = after.bytes().take_while(u8::is_ascii_digit).count();
            if len > 0 {
                return after[..len].parse().ok();
            }
        }
    }
    None
}

fn parse_stremio_size(line: &str) -> Option<u64> {
    for marker in ['💾', '📦'] {
        if let Some((_, after)) = line.split_once(marker) {
            let mut tokens = after.split_whitespace();
            let num: f64 = tokens.next()?.parse().ok()?;
            let unit = tokens.next()?.to_ascii_uppercase();
            let mult: f64 = match unit.as_str() {
                "TB" | "TIB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
                "GB" | "GIB" => 1024.0 * 1024.0 * 1024.0,
                "MB" | "MIB" => 1024.0 * 1024.0,
                "KB" | "KIB" => 1024.0,
                _ => 1.0,
            };
            if num.is_finite() && num > 0.0 {
                return Some((num * mult) as u64);
            }
        }
    }
    None
}

fn parse_stremio_indexer(line: &str) -> Option<String> {
    for marker in ['⚙', '🔍'] {
        if let Some((_, after)) = line.split_once(marker) {
            let cleaned = after.trim_start_matches('\u{fe0f}').trim();
            if !cleaned.is_empty() {
                return Some(cleaned.to_owned());
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Quality & language heuristics
// ---------------------------------------------------------------------------

fn parse_quality_from_text(text: &str) -> Quality {
    let lower = text.to_ascii_lowercase();
    // Short markers must be whole words: "uhd" inside another word is not a marker.
    let has_word = |list: &[&str]| {
        lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| !w.is_empty() && list.contains(&w))
    };
    if lower.contains("2160p") || has_word(&["4k", "uhd"]) {
        Quality {
            height: 2160,
            label: "2160p".into(),
        }
    } else if lower.contains("1080p") || has_word(&["fhd"]) {
        Quality {
            height: 1080,
            label: "1080p".into(),
        }
    } else if lower.contains("720p") {
        Quality {
            height: 720,
            label: "720p".into(),
        }
    } else if lower.contains("480p") || has_word(&["sd"]) {
        Quality {
            height: 480,
            label: "480p".into(),
        }
    } else {
        Quality {
            height: 720,
            label: "HD".into(),
        }
    }
}

fn detect_language(lang_line: &str, title: &str) -> String {
    if lang_line.contains("🇬🇧") || lang_line.contains("🇺🇸") {
        return "en".into();
    }
    if lang_line.contains("🇪🇸") || lang_line.contains("🇲🇽") {
        return "es".into();
    }
    if lang_line.contains("🇫🇷") {
        return "fr".into();
    }
    if lang_line.contains("🇩🇪") {
        return "de".into();
    }
    if lang_line.contains("🇮🇹") {
        return "it".into();
    }
    if lang_line.contains("🇵🇹") || lang_line.contains("🇧🇷") {
        return "pt".into();
    }
    if lang_line.contains("🇷🇺") {
        return "ru".into();
    }
    if lang_line.contains("🇯🇵") {
        return "ja".into();
    }
    let lower = title.to_ascii_lowercase();
    if lower.contains("spanish") || lower.contains("castellano") || lower.contains("latino") {
        return "es".into();
    }
    if lower.contains("french") || lower.contains("vff") || lower.contains("truefrench") {
        return "fr".into();
    }
    if lower.contains("german") || lower.contains("deutsch") {
        return "de".into();
    }
    if lower.contains("italian") || lower.contains(".ita.") {
        return "it".into();
    }
    if lower.contains("russian") || lower.contains(".rus.") {
        return "ru".into();
    }
    "en".into()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn unrelated_edits_preserve_cache_but_changed_providers_isolate_late_results()
    -> Result<(), Box<dyn std::error::Error>> {
        let config = |name: &str| SourcesConfig {
            stremio_addons: vec![format!("https://{name}.example.test")],
        };
        let agg = SourceAggregator::with_config(config("a"))?;
        let a = agg.current_config();
        agg.configure(config("a"));
        assert!(Arc::ptr_eq(&a, &agg.current_config()));
        agg.configure(config("b"));
        let b = agg.current_config();
        a.cache
            .lock()
            .map_err(|_| "cache lock poisoned")?
            .entries
            .insert(
                "test".into(),
                (Instant::now(), Arc::new(SourceResults::default())),
            );
        a.cooldown
            .record_http_status("test", reqwest::StatusCode::TOO_MANY_REQUESTS, None);
        assert!(
            b.cache
                .lock()
                .map_err(|_| "cache lock poisoned")?
                .entries
                .is_empty()
        );
        assert!(agg.cooling_down_hosts().is_empty());
        Ok(())
    }

    #[test]
    fn clean_core_starts_with_zero_configured_providers() {
        let agg = SourceAggregator::new().unwrap();
        assert!(!agg.has_configured_providers());
        agg.configure(SourcesConfig {
            stremio_addons: vec![
                "stremio://addon.example.test/manifest.json".into(),
                "https://addon.example.test/".into(),
                "not a url".into(),
            ],
        });
        assert!(agg.has_configured_providers());
        assert_eq!(
            agg.current_config().config.stremio_addons,
            vec!["https://addon.example.test".to_owned()]
        );
    }

    #[test]
    fn normalizes_stremio_addon_urls() {
        assert_eq!(
            normalize_stremio_addon_url("stremio://addon.example.test/manifest.json").unwrap(),
            "https://addon.example.test"
        );
        assert_eq!(
            normalize_stremio_addon_url("https://addon.example.test/opts/manifest.json/").unwrap(),
            "https://addon.example.test/opts"
        );
        assert_eq!(
            normalize_stremio_addon_url("http://127.0.0.1:7000/manifest.json").unwrap(),
            "http://127.0.0.1:7000"
        );
        assert!(normalize_stremio_addon_url("https://user:pass@addon.example.test").is_err());
        assert!(normalize_stremio_addon_url("https://addon.example.test?a=1").is_err());
        assert!(normalize_stremio_addon_url("file:///etc/passwd").is_err());
        // Typed without a scheme (a TV remote, a phone keyboard): https is assumed.
        assert_eq!(
            normalize_stremio_addon_url("addon.example.test/opts/manifest.json").unwrap(),
            "https://addon.example.test/opts"
        );
        assert!(normalize_stremio_addon_url("addon example").is_err());
    }

    #[test]
    fn parses_stremio_manifest_resources_strings_and_objects() {
        let manifest = br#"{
            "name": "Example Stream Addon",
            "version": "1.2.0",
            "description": "Test addon",
            "resources": ["stream", {"name": "subtitles", "types": ["movie"]}],
            "catalogs": [{"type": "movie", "id": "top"}]
        }"#;
        let info = parse_stremio_manifest(manifest, "https://addon.example.test").unwrap();
        assert_eq!(info.name, "Example Stream Addon");
        assert_eq!(info.version.as_deref(), Some("1.2.0"));
        assert!(info.has_stream);
        assert!(info.has_subtitles);
        assert!(info.has_catalog);
    }

    #[test]
    fn rejects_invalid_imdb_ids_and_non_hex_hashes() {
        assert_eq!(normalize_imdb("tt1727587").unwrap(), "tt1727587");
        assert!(normalize_imdb("tt../../evil").is_err());
        assert!(normalize_imdb("tt123?q=1").is_err());

        let bad_stremio = r#"{"streams":[{"name":"1080p","title":"Movie\n👤 50","infoHash":"not-a-valid-hex-hash-with-40-characters!"}]}"#;
        assert!(
            parse_stremio_streams_json(bad_stremio, "Addon")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn quality_markers_match_whole_words_only() {
        assert_eq!(
            parse_quality_from_text("Sintel.2010.Studio.Cut").label,
            "HD"
        );
        assert_eq!(parse_quality_from_text("Duhdrop.Live.2023").label, "HD");
        assert_eq!(parse_quality_from_text("Sintel 2010 SD").height, 480);
        assert_eq!(parse_quality_from_text("Sintel.2010.480p").height, 480);
        assert_eq!(parse_quality_from_text("Movie.2025.4K.HDR").height, 2160);
        assert_eq!(parse_quality_from_text("Movie.2025.1080p.WEB").height, 1080);
    }

    #[test]
    fn parses_stremio_v3_description_and_trackers() {
        let json = r#"{
            "streams": [{
                "name": "Example 1080p",
                "description": "Sintel.2010.1080p.OpenMovie\n👥 142 📦 2.1 GB 🔍 Archive",
                "infoHash": "0123456789abcdef0123456789abcdef01234567",
                "fileIdx": 1,
                "sources": ["tracker:udp://custom.tracker.test:1337/announce"],
                "behaviorHints": {"filename": "Sintel.2010.1080p.mkv", "videoSize": 2254857830}
            }]
        }"#;
        let list = parse_stremio_streams_json(json, "addon.example.test").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].seeds, 142);
        assert_eq!(list[0].quality.height, 1080);
        assert_eq!(list[0].file_index, Some(1));
        assert_eq!(list[0].file_hint.as_deref(), Some("Sintel.2010.1080p.mkv"));
        assert_eq!(
            list[0].provider.as_deref(),
            Some("addon.example.test · Archive")
        );
        assert!(list[0].magnet.contains("custom.tracker.test"));
        // Only addon-supplied trackers are added; nothing is hardcoded.
        assert_eq!(list[0].magnet.matches("&tr=").count(), 1);
    }

    #[test]
    fn size_is_the_played_file_not_the_whole_pack() {
        let json = r#"{
            "streams": [{
                "name": "Example 1080p",
                "description": "Open.Series.S01.1080p\n👥 30 📦 24.0 GB 🔍 Archive",
                "infoHash": "a111111111111111111111111111111111111111",
                "fileIdx": 3,
                "behaviorHints": {"filename": "Open.Series.S01E04.1080p.mkv", "videoSize": 1500000000}
            }, {
                "name": "Example 720p",
                "description": "Sintel.2010.720p\n👥 9 📦 700 MB",
                "infoHash": "0123456789abcdef0123456789abcdef01234567"
            }]
        }"#;
        let list = parse_stremio_streams_json(json, "addon.example.test").unwrap();
        let pack = list.iter().find(|s| s.file_index == Some(3)).unwrap();
        assert_eq!(pack.size_bytes, Some(1_500_000_000));
        // Without `videoSize` the title size is still used.
        let single = list.iter().find(|s| s.file_index.is_none()).unwrap();
        assert!(single.size_bytes.is_some_and(|n| n > 600_000_000));
    }

    #[test]
    fn parses_captured_stremio_movie_and_series_fixtures() {
        let raw_movie = include_str!("../tests/fixtures/stremio_streams_movie.json");
        let list = parse_stremio_streams_json(raw_movie, "stream.example.test").unwrap();
        assert!(!list.is_empty());
        assert!(
            list.iter()
                .all(|s| s.magnet.starts_with("magnet:?xt=urn:btih:"))
        );
        assert!(list.iter().any(|s| s.seeds > 0));
        assert!(list.iter().any(|s| s.size_bytes.is_some()));

        let raw_series = include_str!("../tests/fixtures/stremio_streams_series.json");
        let ep_list = parse_stremio_streams_json(raw_series, "stream.example.test").unwrap();
        assert!(!ep_list.is_empty());
        assert!(ep_list.iter().any(|s| s.file_index.is_some()));
        assert!(ep_list.iter().any(|s| s.file_hint.is_some()));
    }

    #[test]
    fn merges_deduplicates_by_info_hash_and_sorts_by_peers() {
        let hash = "0123456789abcdef0123456789abcdef01234567";
        let a = TorrentSource {
            magnet: build_magnet(hash, "Movie.1080p"),
            quality: Quality {
                height: 1080,
                label: "1080p".into(),
            },
            language: Some("en".into()),
            seeds: 120,
            peers: 0,
            size_bytes: Some(4_000_000_000),
            title: Some("Movie.1080p".into()),
            provider: Some("Addon A".into()),
            file_hint: None,
            file_index: Some(0),
        };
        let b = TorrentSource {
            magnet: format!("magnet:?xt=urn:btih:{}", hash.to_uppercase()),
            quality: Quality {
                height: 1080,
                label: "1080p".into(),
            },
            language: None,
            seeds: 150,
            peers: 40,
            size_bytes: None,
            title: Some("Sintel.2010.1080p.OpenMovie.AAC".into()),
            provider: Some("Addon B".into()),
            file_hint: None,
            file_index: Some(0),
        };
        let c = TorrentSource {
            magnet: build_magnet("1111111111111111111111111111111111111111", "Movie.2160p"),
            quality: Quality {
                height: 2160,
                label: "2160p".into(),
            },
            language: Some("en".into()),
            seeds: 600,
            peers: 200,
            size_bytes: Some(20_000_000_000),
            title: Some("Movie.2160p".into()),
            provider: Some("Addon C".into()),
            file_hint: None,
            file_index: None,
        };
        let merged = merge_and_sort(vec![a, b, c]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].seeds, 600);
        assert_eq!(merged[1].seeds, 150);
        assert_eq!(merged[1].peers, 40);
        assert_eq!(merged[1].size_bytes, Some(4_000_000_000));
        assert_eq!(
            merged[1].title.as_deref(),
            Some("Sintel.2010.1080p.OpenMovie.AAC")
        );
    }

    #[test]
    fn host_cooldown_records_429_and_clamps_retry_after() {
        let cd = HostCooldown::default();
        assert!(
            cd.record_http_status(
                "addon.test",
                reqwest::StatusCode::TOO_MANY_REQUESTS,
                Some("10")
            ) == Some(Duration::from_secs(MIN_COOLDOWN_SECS))
        );
        assert!(cd.remaining_secs("addon.test").is_some());
        assert_eq!(cd.snapshot().len(), 1);
        cd.clear();
        assert!(cd.remaining_secs("addon.test").is_none());
    }

    #[tokio::test]
    async fn fast_provider_does_not_wait_for_hung_straggler() {
        let mk = |hash: &str| TorrentSource {
            magnet: build_magnet(hash, "Movie"),
            quality: Quality {
                height: 1080,
                label: "1080p".into(),
            },
            language: Some("en".into()),
            seeds: 100,
            peers: 10,
            size_bytes: None,
            title: Some("Movie".into()),
            provider: Some("Addon".into()),
            file_hint: None,
            file_index: None,
        };
        let mut set = tokio::task::JoinSet::new();
        set.spawn(async move {
            SourceResults {
                sources: vec![mk("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")],
                ..Default::default()
            }
        });
        set.spawn(async move {
            tokio::time::sleep(Duration::from_secs(10)).await;
            SourceResults {
                sources: vec![mk("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")],
                ..Default::default()
            }
        });
        let started = Instant::now();
        let res = collect_with_straggler_grace(set, Duration::from_millis(40)).await;
        assert_eq!(res.sources.len(), 1);
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn counts_skipped_web_links_and_flags_web_only_answers() {
        let web_only = br#"{"streams":[
            {"name":"1080p","title":"Sintel.2010.1080p","url":"https://cdn.example.test/a.mkv"},
            {"name":"720p","title":"Sintel.2010.720p","url":"HTTP://cdn.example.test/b.mkv"},
            {"name":"Trailer","externalUrl":"https://video.example.test/watch"}
        ]}"#;
        let parsed = parse_stremio_streams_bytes(web_only, "addon.example.test").unwrap();
        assert!(parsed.sources.is_empty());
        assert_eq!(parsed.web_links, 2);
        assert!(parsed.is_web_only());

        let mixed = br#"{"streams":[
            {"name":"1080p","title":"Sintel.2010.1080p","url":"https://cdn.example.test/a.mkv"},
            {"name":"1080p","title":"Sintel.2010.1080p","infoHash":"0123456789abcdef0123456789abcdef01234567"},
            {"name":"720p","title":"Sintel.2010.720p","url":"magnet:?xt=urn:btih:a111111111111111111111111111111111111111"}
        ]}"#;
        let parsed = parse_stremio_streams_bytes(mixed, "addon.example.test").unwrap();
        assert_eq!(parsed.sources.len(), 2);
        assert_eq!(parsed.web_links, 1);
        assert!(!parsed.is_web_only());

        let empty =
            parse_stremio_streams_bytes(br#"{"streams":[]}"#, "addon.example.test").unwrap();
        assert!(!empty.is_web_only());
    }

    /// A loopback addon with web-only, throttled, malformed and torrent replies.
    async fn serve_web_or_torrent_addon() -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut conn, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        match conn.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let request = String::from_utf8_lossy(&buf);
                    let status = if request.contains("tt1000003") {
                        "429 Too Many Requests"
                    } else {
                        "200 OK"
                    };
                    let body = if request.contains("tt1000004") {
                        "invalid"
                    } else if request.contains("tt1000001") {
                        r#"{"streams":[{"name":"1080p","title":"Sintel.2010.1080p","url":"https://cdn.example.test/a.mkv"}]}"#
                    } else {
                        r#"{"streams":[{"name":"1080p","title":"Sintel.2010.1080p","infoHash":"0123456789abcdef0123456789abcdef01234567"}]}"#
                    };
                    let reply = format!(
                        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = conn.write_all(reply.as_bytes()).await;
                    let _ = conn.shutdown().await;
                });
            }
        });
        base
    }

    #[tokio::test]
    async fn aggregator_names_addons_that_sent_only_web_links() {
        let base = serve_web_or_torrent_addon().await;
        let agg = SourceAggregator::with_config(SourcesConfig {
            stremio_addons: vec![format!("{base}/manifest.json")],
        })
        .unwrap();
        let (movie, episode, second) = tokio::join!(
            agg.movie_sources("tt1000001"),
            agg.episode_sources("tt1000002", 1, 2),
            agg.movie_sources("tt1000001"),
        );
        let movie = movie.unwrap();
        assert!(movie.sources.is_empty());
        assert_eq!(movie.web_only_addons, ["127.0.0.1"]);
        assert_eq!(second.unwrap().web_only_addons, movie.web_only_addons);
        let episode = episode.unwrap();
        assert_eq!(episode.sources.len(), 1);
        assert!(episode.web_only_addons.is_empty());
        assert!(
            agg.movie_sources("tt1000004")
                .await
                .unwrap()
                .web_only_addons
                .is_empty()
        );

        // A later failure cannot inherit an earlier successful answer.
        let web = agg.movie_sources("tt1000001").await.unwrap();
        let limited = agg.movie_sources("tt1000003").await.unwrap();
        let skipped = agg.episode_sources("tt1000001", 1, 1).await.unwrap();
        for result in [limited, skipped] {
            assert!(result.web_only_addons.is_empty());
            assert_eq!(result.cooling_down_hosts, ["127.0.0.1"]);
        }
        assert_eq!(web.web_only_addons, ["127.0.0.1"]);
        assert!(web.cooling_down_hosts.is_empty());
        let cached = agg.episode_sources("tt1000002", 1, 2).await.unwrap();
        assert_eq!(cached.sources.len(), 1);
        assert!(cached.cooling_down_hosts.is_empty());
    }
}
