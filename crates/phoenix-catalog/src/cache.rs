//! Bounded in-memory + optional persistent disk TTL response cache with
//! single-flight request coalescing and per-host HTTP cooldown tracking.
//!
//! Concurrent callers requesting the same URL share a single in-flight HTTP
//! request; subsequent callers within the TTL receive a cheap `Arc<[u8]>` clone
//! from RAM or a persisted file in the optional disk cache directory.
//! Transient errors are never cached so failover and retries work immediately.
//! Neither is an answer its reader can't make sense of: whoever asks brings the
//! parser, and only what it accepts is kept. A file it refuses is deleted.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::watch;

/// Maximum age any file is kept on disk during startup pruning (7 days).
const MAX_DISK_FILE_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
/// Maximum number of cached response files kept in the disk cache directory.
const MAX_DISK_FILES: usize = 600;
/// Maximum total bytes kept in the disk cache directory (~24 MiB).
const MAX_DISK_BYTES: u64 = 24 * 1024 * 1024;
/// Maximum single cached file size accepted back from disk.
const MAX_DISK_ENTRY_BYTES: u64 = crate::MAX_HTTP_BODY_BYTES as u64;

static PART_SEQ: AtomicU64 = AtomicU64::new(1);

tokio::task_local! {
    static KEEP_NOTHING: ();
}

/// Runs catalog lookups that may use cached answers but don't store new ones,
/// so a long background sweep can't push out what the screens need.
pub async fn without_cache<F: Future>(lookups: F) -> F::Output {
    KEEP_NOTHING.scope((), lookups).await
}

fn keeps_nothing() -> bool {
    KEEP_NOTHING.try_with(|()| ()).is_ok()
}

type InFlightTx = watch::Sender<Option<Option<Arc<[u8]>>>>;
type InFlightRx = watch::Receiver<Option<Option<Arc<[u8]>>>>;

#[derive(Debug)]
struct CacheInner {
    entries: HashMap<String, (Instant, Duration, Arc<[u8]>)>,
    in_flight: HashMap<String, InFlightTx>,
}

enum Lookup {
    Hit(Arc<[u8]>),
    Wait(InFlightRx),
    Leader(InFlightTx),
}

/// Ensures an in-flight entry is always removed and waiters are woken up,
/// even if the leader future is dropped/cancelled mid-request.
struct InFlightGuard<'a> {
    inner: &'a Mutex<CacheInner>,
    key: String,
    tx: Option<InFlightTx>,
}

/// Inserts into the memory cache, first dropping expired entries and then the
/// oldest quarter when it is full.
fn insert_bounded(
    g: &mut CacheInner,
    key: String,
    ttl: Duration,
    bytes: Arc<[u8]>,
    max_entries: usize,
) {
    if g.entries.len() >= max_entries {
        g.entries
            .retain(|_, (at, entry_ttl, _)| at.elapsed() < *entry_ttl);
    }
    if g.entries.len() >= max_entries {
        // Evict the oldest quarter so we amortize eviction cost.
        let drop_n = (max_entries / 4).max(1);
        let mut ages: Vec<(Instant, String)> = g
            .entries
            .iter()
            .map(|(k, (at, _, _))| (*at, k.clone()))
            .collect();
        ages.sort_unstable_by_key(|(at, _)| *at);
        for (_, k) in ages.into_iter().take(drop_n) {
            g.entries.remove(&k);
        }
    }
    g.entries.insert(key, (Instant::now(), ttl, bytes));
}

impl InFlightGuard<'_> {
    /// Ends the request and hands `value` to everyone waiting for it. It is
    /// kept for `ttl`; without one only those waiting get to see it.
    fn finish(mut self, value: Option<Arc<[u8]>>, ttl: Option<Duration>, max_entries: usize) {
        if let Ok(mut g) = self.inner.lock() {
            g.in_flight.remove(&self.key);
            if let Some(ref bytes) = value
                && let Some(ttl) = ttl
                && !keeps_nothing()
            {
                insert_bounded(
                    &mut g,
                    self.key.clone(),
                    ttl,
                    Arc::clone(bytes),
                    max_entries,
                );
            }
        }
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Some(value));
        }
    }
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            if let Ok(mut g) = self.inner.lock() {
                g.in_flight.remove(&self.key);
            }
            let _ = tx.send(Some(None));
        }
    }
}

/// Stable 128-bit hex key derived from two independent FNV-1a passes.
fn disk_cache_filename(key: &str) -> String {
    let h1 = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    let h2 = key
        .bytes()
        .rev()
        .fold(0x8422_2325_cbf2_9ce4_u64 ^ (key.len() as u64), |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    format!("{h1:016x}{h2:016x}.cache")
}

fn read_disk_entry(dir: &Path, key: &str, ttl: Duration) -> Option<(Arc<[u8]>, Duration)> {
    let path = dir.join(disk_cache_filename(key));
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_DISK_ENTRY_BYTES {
        return None;
    }
    let modified = meta.modified().ok()?;
    let age = modified.elapsed().ok()?;
    if age >= ttl {
        return None;
    }
    let remaining = ttl.saturating_sub(age);
    if remaining.is_zero() {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_DISK_ENTRY_BYTES {
        return None;
    }
    Some((Arc::from(bytes), remaining))
}

fn write_disk_entry(dir: &Path, key: &str, bytes: &[u8]) {
    if bytes.is_empty() || bytes.len() as u64 > MAX_DISK_ENTRY_BYTES {
        return;
    }
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let final_path = dir.join(disk_cache_filename(key));
    let seq = PART_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = dir.join(format!(
        "{}.{}.{seq}.part",
        disk_cache_filename(key),
        std::process::id()
    ));
    if std::fs::write(&tmp_path, bytes).is_ok() {
        if std::fs::rename(&tmp_path, &final_path).is_err() {
            let _ = std::fs::remove_file(&tmp_path);
        }
    } else {
        let _ = std::fs::remove_file(&tmp_path);
    }
}

/// Deletes the file of `key`, whose content nobody can read.
async fn drop_disk_entry(dir: PathBuf, key: String) {
    let _ = tokio::task::spawn_blocking(move || {
        std::fs::remove_file(dir.join(disk_cache_filename(&key)))
    })
    .await;
}

/// Removes expired, oversized, or excess cache files from `dir` (best
/// effort), keeping at most `max_files` files and `max_bytes` bytes.
pub(crate) fn prune_disk_cache_within(dir: &Path, max_files: usize, max_bytes: u64) {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    let mut kept: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut total_bytes: u64 = 0;

    for entry in read_dir.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        if !ft.is_file() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        // Clean stale temp files left by an interrupted process.
        if name_str.ends_with(".part") {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        if !name_str.ends_with(".cache") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let expired = modified
            .elapsed()
            .map_or(true, |age| age > MAX_DISK_FILE_AGE);
        if expired || meta.len() > MAX_DISK_ENTRY_BYTES {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        total_bytes = total_bytes.saturating_add(meta.len());
        kept.push((modified, meta.len(), path));
    }

    if kept.len() > max_files || total_bytes > max_bytes {
        // Oldest first so we trim stale entries first.
        kept.sort_unstable_by_key(|(mtime, _, _)| *mtime);
        let mut count = kept.len();
        for (_, size, path) in kept {
            if count <= max_files && total_bytes <= max_bytes {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                count = count.saturating_sub(1);
                total_bytes = total_bytes.saturating_sub(size);
            }
        }
    }
}

/// Thread-safe, bounded TTL byte cache with single-flight coalescing and
/// optional persistent disk backing.
#[derive(Debug)]
pub(crate) struct ResponseCache {
    inner: Mutex<CacheInner>,
    /// Default TTL for [`Self::get_or_fetch`]; production callers pass an explicit TTL.
    #[cfg_attr(not(test), allow(dead_code))]
    ttl: Duration,
    max_entries: usize,
    disk_dir: Option<PathBuf>,
}

impl ResponseCache {
    #[cfg(test)]
    pub(crate) fn new(ttl: Duration, max_entries: usize) -> Self {
        Self::with_disk_dir(ttl, max_entries, None)
    }

    pub(crate) fn with_disk_dir(
        ttl: Duration,
        max_entries: usize,
        disk_dir: Option<PathBuf>,
    ) -> Self {
        Self::with_disk_limits(ttl, max_entries, disk_dir, MAX_DISK_FILES, MAX_DISK_BYTES)
    }

    /// A cache whose disk folder is pruned to `max_files` / `max_bytes` at start.
    pub(crate) fn with_disk_limits(
        ttl: Duration,
        max_entries: usize,
        disk_dir: Option<PathBuf>,
        max_files: usize,
        max_bytes: u64,
    ) -> Self {
        if let Some(ref dir) = disk_dir {
            prune_disk_cache_within(dir, max_files, max_bytes);
        }
        Self {
            inner: Mutex::new(CacheInner {
                entries: HashMap::new(),
                in_flight: HashMap::new(),
            }),
            ttl,
            max_entries: max_entries.max(1),
            disk_dir,
        }
    }

    /// Clears in-memory cached entries while preserving URL-scoped files on disk.
    ///
    /// Switching or resetting catalog endpoints drops active RAM state cleanly
    /// without nuking persisted disk entries for other endpoints (e.g. Cinemeta),
    /// so returning to a previously visited URL reuses still-fresh disk entries
    /// and only refetches expired or missing ones.
    pub(crate) fn clear_memory(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.entries.clear();
        }
    }

    fn lookup(&self, key: &str, ttl: Duration) -> Option<Lookup> {
        let mut g = self.inner.lock().ok()?;
        if let Some((at, entry_ttl, bytes)) = g.entries.get(key) {
            if at.elapsed() < (*entry_ttl).min(ttl) {
                return Some(Lookup::Hit(Arc::clone(bytes)));
            }
            g.entries.remove(key);
        }
        if let Some(tx) = g.in_flight.get(key) {
            return Some(Lookup::Wait(tx.subscribe()));
        }
        let (tx, _rx) = watch::channel(None);
        g.in_flight.insert(key.to_owned(), tx.clone());
        Some(Lookup::Leader(tx))
    }

    /// The cached answer for `key` within `ttl` (memory, then disk) as `parse`
    /// reads it, without fetching anything and without waiting for a fetch in
    /// flight. A disk hit is kept in memory, so the next peek costs no file read.
    pub(crate) async fn peek<T, E>(
        &self,
        key: &str,
        ttl: Duration,
        parse: impl Fn(&[u8]) -> Result<T, E>,
    ) -> Option<T> {
        let in_memory = self.inner.lock().ok().and_then(|g| {
            let (at, entry_ttl, bytes) = g.entries.get(key)?;
            (at.elapsed() < (*entry_ttl).min(ttl)).then(|| Arc::clone(bytes))
        });
        if let Some(bytes) = in_memory {
            return parse(&bytes).ok();
        }
        let dir = self.disk_dir.clone()?;
        let k = key.to_owned();
        let (bytes, remaining) = tokio::task::spawn_blocking({
            let dir = dir.clone();
            move || read_disk_entry(&dir, &k, ttl)
        })
        .await
        .ok()
        .flatten()?;
        let Ok(parsed) = parse(&bytes) else {
            drop_disk_entry(dir, key.to_owned()).await;
            return None;
        };
        if let Ok(mut g) = self.inner.lock() {
            insert_bounded(
                &mut g,
                key.to_owned(),
                remaining,
                Arc::clone(&bytes),
                self.max_entries,
            );
        }
        Some(parsed)
    }

    /// Returns cached bytes for `key` using the cache's default TTL.
    #[cfg(test)]
    pub(crate) async fn get_or_fetch<E, F, Fut>(&self, key: &str, fetch: F) -> Result<Arc<[u8]>, E>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Arc<[u8]>, E>>,
    {
        self.get_or_fetch_with_ttl(key, self.ttl, fetch).await
    }

    /// [`Self::get_or_fetch_parsed`] for tests that only care about bytes.
    #[cfg(test)]
    pub(crate) async fn get_or_fetch_with_ttl<E, F, Fut>(
        &self,
        key: &str,
        ttl: Duration,
        fetch: F,
    ) -> Result<Arc<[u8]>, E>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Arc<[u8]>, E>>,
    {
        self.get_or_fetch_parsed(key, ttl, |b| Ok(Arc::from(b)), fetch)
            .await
    }

    /// The answer for `key` as `parse` reads it: from memory, then the optional
    /// disk cache, if not older than `ttl`; else from an identical fetch in
    /// flight, or `fetch` runs once and everyone waiting shares its result.
    ///
    /// An answer `parse` refuses is an error for all of them and is not kept, so
    /// the next call asks again.
    pub(crate) async fn get_or_fetch_parsed<T, E, F, Fut>(
        &self,
        key: &str,
        ttl: Duration,
        parse: impl Fn(&[u8]) -> Result<T, E>,
        fetch: F,
    ) -> Result<T, E>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Arc<[u8]>, E>>,
    {
        match self.lookup(key, ttl) {
            Some(Lookup::Hit(bytes)) => parse(&bytes),
            Some(Lookup::Wait(mut rx)) => {
                loop {
                    if let Some(outcome) = rx.borrow().clone() {
                        if let Some(bytes) = outcome {
                            return parse(&bytes);
                        }
                        break;
                    }
                    if rx.changed().await.is_err() {
                        break;
                    }
                }
                // Leader failed or was cancelled; run our own attempt directly.
                parse(&fetch().await?)
            }
            Some(Lookup::Leader(tx)) => {
                let guard = InFlightGuard {
                    inner: &self.inner,
                    key: key.to_owned(),
                    tx: Some(tx),
                };
                if let Some(ref dir) = self.disk_dir {
                    let disk_hit = tokio::task::spawn_blocking({
                        let (dir, k) = (dir.clone(), key.to_owned());
                        move || read_disk_entry(&dir, &k, ttl)
                    })
                    .await
                    .ok()
                    .flatten();
                    if let Some((bytes, remaining_ttl)) = disk_hit {
                        if let Ok(parsed) = parse(&bytes) {
                            guard.finish(Some(bytes), Some(remaining_ttl), self.max_entries);
                            return Ok(parsed);
                        }
                        drop_disk_entry(dir.clone(), key.to_owned()).await;
                    }
                }
                match fetch().await {
                    Ok(bytes) => {
                        let parsed = parse(&bytes);
                        if parsed.is_ok()
                            && let Some(ref dir) = self.disk_dir
                            && !keeps_nothing()
                        {
                            let dir = dir.clone();
                            let k = key.to_owned();
                            let to_write = Arc::clone(&bytes);
                            tokio::task::spawn_blocking(move || {
                                write_disk_entry(&dir, &k, &to_write);
                            });
                        }
                        let keep = parsed.is_ok().then_some(ttl);
                        guard.finish(Some(bytes), keep, self.max_entries);
                        parsed
                    }
                    Err(e) => {
                        guard.finish(None, None, self.max_entries);
                        Err(e)
                    }
                }
            }
            None => parse(&fetch().await?),
        }
    }
}

/// Default cooldown when an upstream returns `429`, `403`, or `503` without a
/// `Retry-After` header (3 minutes).
const DEFAULT_COOLDOWN_SECS: u64 = 180;
/// The same after `429` from an API with a limit per second.
const PER_SECOND_COOLDOWN_SECS: u64 = 5;
/// Lower bound for `Retry-After` clamping (30 seconds).
const MIN_COOLDOWN_SECS: u64 = 30;
/// Upper bound for `Retry-After` clamping (10 minutes).
const MAX_COOLDOWN_SECS: u64 = 600;

/// Per-host circuit breaker / cooldown table for HTTP `429`, `403`, and `503`.
#[derive(Debug, Default)]
pub(crate) struct HostCooldown {
    until: Mutex<HashMap<String, Instant>>,
    per_second: bool,
    /// Requests without a usable answer so far, see [`crate::CatalogClient::unanswered`].
    unanswered: AtomicU64,
}

impl HostCooldown {
    /// For an API that limits requests per second: after `429` it is asked
    /// again within seconds, not minutes.
    pub(crate) fn per_second() -> Self {
        Self {
            per_second: true,
            ..Self::default()
        }
    }

    /// Counts a request that got no usable answer.
    pub(crate) fn note_unanswered(&self) {
        self.unanswered.fetch_add(1, Ordering::Relaxed);
    }

    /// How many there were.
    pub(crate) fn unanswered(&self) -> u64 {
        self.unanswered.load(Ordering::Relaxed)
    }

    /// Extracts a lowercase host key from an HTTP(S) URL.
    pub(crate) fn host_key(url: &str) -> Option<String> {
        url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
    }

    /// Returns remaining cooldown seconds if `host` is currently cooling down.
    pub(crate) fn remaining_secs(&self, host: &str) -> Option<u64> {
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

    /// Records a rate-limit or edge-block response (`429`, `403`, `503`) for
    /// `host`, honoring a numeric `Retry-After` header when present.
    pub(crate) fn record_http_status(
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
        let brief = self.per_second && status == reqwest::StatusCode::TOO_MANY_REQUESTS;
        let (default, min) = if brief {
            (PER_SECOND_COOLDOWN_SECS, 1)
        } else {
            (DEFAULT_COOLDOWN_SECS, MIN_COOLDOWN_SECS)
        };
        let secs = retry_after
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map_or(default, |s| s.clamp(min, MAX_COOLDOWN_SECS));
        let dur = Duration::from_secs(secs);
        if let Ok(mut g) = self.until.lock() {
            g.insert(host.to_ascii_lowercase(), Instant::now() + dur);
        }
        Some(dur)
    }

    /// Clears all active cooldowns.
    #[cfg(test)]
    pub(crate) fn clear(&self) {
        if let Ok(mut g) = self.until.lock() {
            g.clear();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-catalog-cache-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn coalesces_concurrent_requests_and_caches_hits() {
        let cache = Arc::new(ResponseCache::new(Duration::from_secs(60), 32));
        let calls = Arc::new(AtomicUsize::new(0));

        let mut set = tokio::task::JoinSet::new();
        for _ in 0..8 {
            let cache = Arc::clone(&cache);
            let calls = Arc::clone(&calls);
            set.spawn(async move {
                cache
                    .get_or_fetch("url-a", || async move {
                        calls.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(Duration::from_millis(25)).await;
                        Ok::<_, ()>(Arc::<[u8]>::from(&b"hello"[..]))
                    })
                    .await
                    .unwrap()
            });
        }
        while let Some(res) = set.join_next().await {
            assert_eq!(res.unwrap().as_ref(), b"hello");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Subsequent call hits the cache without running `fetch`.
        let hit = cache
            .get_or_fetch("url-a", || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok::<_, ()>(Arc::<[u8]>::from(&b"other"[..]))
            })
            .await
            .unwrap();
        assert_eq!(hit.as_ref(), b"hello");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn respects_max_entries_bound() {
        let cache = ResponseCache::new(Duration::from_secs(60), 4);
        for i in 0..10 {
            let key = format!("k{i}");
            let val = Arc::<[u8]>::from(key.as_bytes());
            let _ = cache
                .get_or_fetch(&key, || async move { Ok::<_, ()>(val) })
                .await;
        }
        let len = cache.inner.lock().unwrap().entries.len();
        assert!(len <= 4, "cache grew past bound: {len}");
    }

    #[allow(clippy::unnecessary_wraps)] // a parser that takes everything
    fn bytes(b: &[u8]) -> Result<Vec<u8>, ()> {
        Ok(b.to_vec())
    }

    /// Reads a number; anything else is malformed.
    fn number(b: &[u8]) -> Result<u32, String> {
        let text = std::str::from_utf8(b).map_err(|e| e.to_string())?;
        text.parse().map_err(|_| format!("not a number: {text}"))
    }

    /// Asks `cache` for a number the source answers with `answer`; also whether
    /// the source was asked.
    async fn ask(cache: &ResponseCache, answer: &'static str) -> (Result<u32, String>, bool) {
        let mut asked = false;
        let fetch = || {
            asked = true;
            async move { Ok(Arc::from(answer.as_bytes())) }
        };
        let ttl = Duration::from_secs(3600);
        let got = cache.get_or_fetch_parsed("k", ttl, number, fetch).await;
        (got, asked)
    }

    /// Waits until the file of "k" holds `content` (written in the background).
    async fn on_disk(dir: &Path, content: &str) -> bool {
        for _ in 0..200 {
            let file = std::fs::read(dir.join(disk_cache_filename("k")));
            if file.is_ok_and(|b| b == content.as_bytes()) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        false
    }

    #[tokio::test]
    async fn an_unreadable_answer_is_kept_neither_in_memory_nor_on_disk() {
        let dir = unique_temp_dir("unreadable");
        let open = || ResponseCache::with_disk_dir(Duration::ZERO, 16, Some(dir.clone()));
        let cache = open();
        assert!(ask(&cache, "{\"results\":[").await.0.is_err());
        // Neither this run nor the next one takes it for an answer.
        assert!(!dir.join(disk_cache_filename("k")).exists());
        let ttl = Duration::from_secs(3600);
        assert_eq!(cache.peek("k", ttl, number).await, None);
        assert_eq!(ask(&open(), "7").await, (Ok(7), true));
        // The good answer is kept in both.
        assert!(on_disk(&dir, "7").await);
        assert_eq!(ask(&cache, "8").await, (Ok(7), false));
        assert_eq!(ask(&open(), "8").await, (Ok(7), false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Older versions kept such answers for up to a week.
    #[tokio::test]
    async fn an_unreadable_file_of_an_older_version_is_deleted_and_asked_for_again() {
        let dir = unique_temp_dir("old-unreadable");
        let open = || ResponseCache::with_disk_dir(Duration::ZERO, 16, Some(dir.clone()));
        let file = dir.join(disk_cache_filename("k"));
        let other = dir.join(disk_cache_filename("other"));
        write_disk_entry(&dir, "other", b"1");
        write_disk_entry(&dir, "k", b"<html>");
        // Only reading: gone, and not in the way of the next question.
        let cache = open();
        let ttl = Duration::from_secs(3600);
        assert_eq!(cache.peek("k", ttl, number).await, None);
        assert!(!file.exists());
        assert_eq!(ask(&cache, "7").await, (Ok(7), true));
        assert!(on_disk(&dir, "7").await);
        // Asking: replaced in one go, even if the source is down at first.
        write_disk_entry(&dir, "k", b"<html>");
        let cache = open();
        assert!(ask(&cache, "still broken").await.0.is_err());
        assert!(!file.exists());
        assert_eq!(ask(&cache, "9").await, (Ok(9), true));
        assert!(on_disk(&dir, "9").await);
        assert!(other.exists(), "nothing else is thrown away");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn everyone_waiting_for_an_unreadable_answer_shares_that_one_request() {
        let cache = Arc::new(ResponseCache::new(Duration::ZERO, 16));
        let asked = Arc::new(AtomicU64::new(0));
        let mut set = tokio::task::JoinSet::new();
        for _ in 0..8 {
            let (cache, asked) = (Arc::clone(&cache), Arc::clone(&asked));
            set.spawn(async move {
                let ttl = Duration::from_secs(3600);
                let fetch = || async {
                    asked.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    Ok(Arc::from(&b"oops"[..]))
                };
                cache.get_or_fetch_parsed("k", ttl, number, fetch).await
            });
        }
        while let Some(got) = set.join_next().await {
            assert!(got.unwrap().is_err());
        }
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert_eq!(ask(&cache, "7").await, (Ok(7), true));
    }

    #[tokio::test]
    async fn peek_reads_memory_and_disk_but_never_fetches() {
        let dir = unique_temp_dir("peek");
        let cache = ResponseCache::with_disk_dir(Duration::from_secs(60), 16, Some(dir.clone()));
        let ttl = Duration::from_secs(3600);
        assert!(cache.peek("k", ttl, bytes).await.is_none());
        cache
            .get_or_fetch_with_ttl("k", ttl, || async {
                Ok::<_, ()>(Arc::<[u8]>::from(&b"v"[..]))
            })
            .await
            .unwrap();
        assert_eq!(
            cache.peek("k", ttl, bytes).await.as_deref(),
            Some(&b"v"[..])
        );
        for _ in 0..40 {
            if dir.join(disk_cache_filename("k")).is_file() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let fresh = ResponseCache::with_disk_dir(Duration::from_secs(60), 16, Some(dir.clone()));
        assert_eq!(
            fresh.peek("k", ttl, bytes).await.as_deref(),
            Some(&b"v"[..])
        );
        // Kept in memory now: found even with the file gone.
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            fresh.peek("k", ttl, bytes).await.as_deref(),
            Some(&b"v"[..])
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn disk_cache_persists_across_cache_instances() {
        let dir = unique_temp_dir("persist");
        let first = ResponseCache::with_disk_dir(Duration::from_secs(60), 16, Some(dir.clone()));
        let v1 = first
            .get_or_fetch_with_ttl(
                "meta:movie:tt0111161",
                Duration::from_secs(3600),
                || async {
                    Ok::<_, ()>(Arc::<[u8]>::from(
                        &b"{\"meta\":{\"name\":\"Shawshank\"}}"[..],
                    ))
                },
            )
            .await
            .unwrap();
        assert!(v1.starts_with(b"{\"meta\""));

        // Wait briefly for the background disk write to complete.
        for _ in 0..40 {
            if dir
                .join(disk_cache_filename("meta:movie:tt0111161"))
                .is_file()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        let second = ResponseCache::with_disk_dir(Duration::from_secs(60), 16, Some(dir.clone()));
        let network_calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = Arc::clone(&network_calls);
        let v2 = second
            .get_or_fetch_with_ttl(
                "meta:movie:tt0111161",
                Duration::from_secs(3600),
                || async move {
                    calls_ref.fetch_add(1, Ordering::SeqCst);
                    Ok::<_, ()>(Arc::<[u8]>::from(&b"should-not-fetch"[..]))
                },
            )
            .await
            .unwrap();
        assert_eq!(v2.as_ref(), v1.as_ref());
        assert_eq!(network_calls.load(Ordering::SeqCst), 0);

        // Zero TTL forces a fresh fetch despite disk file existing.
        let calls_ref2 = Arc::clone(&network_calls);
        let v3 = second
            .get_or_fetch_with_ttl("meta:movie:tt0111161", Duration::ZERO, || async move {
                calls_ref2.fetch_add(1, Ordering::SeqCst);
                Ok::<_, ()>(Arc::<[u8]>::from(&b"fresh"[..]))
            })
            .await
            .unwrap();
        assert_eq!(v3.as_ref(), b"fresh");
        assert_eq!(network_calls.load(Ordering::SeqCst), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn clear_memory_drops_ram_but_preserves_per_url_disk_cache() {
        let dir = unique_temp_dir("clear-memory");
        let cache = ResponseCache::with_disk_dir(Duration::from_secs(60), 16, Some(dir.clone()));
        let key_a = "https://cinemeta.example.test/catalog/movie/top.json";
        let key_b = "https://custom.example.test/catalog/movie/top.json";

        let _ = cache
            .get_or_fetch_with_ttl(key_a, Duration::from_secs(3600), || async {
                Ok::<_, ()>(Arc::<[u8]>::from(&b"cinemeta-list"[..]))
            })
            .await
            .unwrap();
        let _ = cache
            .get_or_fetch_with_ttl(key_b, Duration::from_secs(3600), || async {
                Ok::<_, ()>(Arc::<[u8]>::from(&b"custom-list"[..]))
            })
            .await
            .unwrap();

        for key in [key_a, key_b] {
            for _ in 0..40 {
                if dir.join(disk_cache_filename(key)).is_file() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(dir.join(disk_cache_filename(key)).is_file());
        }

        // Clearing RAM drops active in-memory entries while keeping disk files intact.
        cache.clear_memory();
        assert!(cache.inner.lock().unwrap().entries.is_empty());

        let network_calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = Arc::clone(&network_calls);
        let reloaded_a = cache
            .get_or_fetch_with_ttl(key_a, Duration::from_secs(3600), || async move {
                calls_ref.fetch_add(1, Ordering::SeqCst);
                Ok::<_, ()>(Arc::<[u8]>::from(&b"unexpected-fetch"[..]))
            })
            .await
            .unwrap();
        assert_eq!(reloaded_a.as_ref(), b"cinemeta-list");
        assert_eq!(network_calls.load(Ordering::SeqCst), 0);

        // Re-warmed RAM entry keeps remaining TTL <= original TTL.
        let (_, entry_ttl, _) = cache.inner.lock().unwrap().entries[key_a].clone();
        assert!(entry_ttl <= Duration::from_secs(3600));
        assert!(!entry_ttl.is_zero());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn host_cooldown_honors_status_and_clamps_retry_after() {
        let cd = HostCooldown::default();
        assert!(cd.remaining_secs("example.test").is_none());
        assert!(
            cd.record_http_status("example.test", reqwest::StatusCode::NOT_FOUND, None)
                .is_none()
        );
        let dur = cd
            .record_http_status(
                "example.test",
                reqwest::StatusCode::TOO_MANY_REQUESTS,
                Some("5"),
            )
            .unwrap();
        assert_eq!(dur, Duration::from_secs(MIN_COOLDOWN_SECS));
        assert!(cd.remaining_secs("example.test").is_some());

        let dur2 = cd
            .record_http_status(
                "example.test",
                reqwest::StatusCode::SERVICE_UNAVAILABLE,
                Some("99999"),
            )
            .unwrap();
        assert_eq!(dur2, Duration::from_secs(MAX_COOLDOWN_SECS));

        cd.clear();
        assert!(cd.remaining_secs("example.test").is_none());
    }

    #[test]
    fn too_many_requests_pause_a_per_second_limit_only_briefly() {
        let cd = HostCooldown::per_second();
        let too_many = reqwest::StatusCode::TOO_MANY_REQUESTS;
        let pause = |after| cd.record_http_status("api.example.test", too_many, after);
        assert_eq!(pause(None), Some(Duration::from_secs(5)));
        assert_eq!(pause(Some("1")), Some(Duration::from_secs(1)));
        assert_eq!(pause(Some("120")), Some(Duration::from_secs(120)));
        // Being blocked or down is no matter of seconds.
        assert_eq!(
            cd.record_http_status("api.example.test", reqwest::StatusCode::FORBIDDEN, None),
            Some(Duration::from_secs(DEFAULT_COOLDOWN_SECS))
        );
    }
}
