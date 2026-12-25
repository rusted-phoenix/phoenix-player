//! Open Settings → Recommendations previews and revision-cached local history
//! index (kept out of `api/` so the bridge generator doesn't export them).

use phoenix_core::ContentKind;
use phoenix_recommend::{HistoryEntry, PreviewSnapshot};
use phoenix_store::MediaKind;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Open previews kept at once (older ones are dropped first).
const MAX_PREVIEWS: usize = 4;
/// A preview nobody closed is dropped after this long.
pub(crate) const PREVIEW_TTL: Duration = Duration::from_secs(30 * 60);

/// State fingerprint that invalidates open preview handles whenever catalog
/// provider, watch history, hidden recommendations, or reset epoch changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct PreviewStateVersion {
    pub catalog_generation: u64,
    pub history_revision: u64,
    pub hidden_hash: u64,
    pub reset_epoch: u64,
}

static RESET_EPOCH: AtomicU64 = AtomicU64::new(0);

/// Tests that fill or clear the state in this module take turns: there is one
/// of it per process.
#[cfg(test)]
pub(crate) static TEST_TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Computes an order-independent FNV-64 hash over the hidden recommendation IDs.
pub(crate) fn hash_ids<'a>(ids: impl IntoIterator<Item = &'a str>) -> u64 {
    let mut acc = 0u64;
    let mut count = 0u64;
    for id in ids {
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        for b in id.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        acc = acc.wrapping_add(h);
        count = count.wrapping_add(1);
    }
    acc ^ count.wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

/// Current reset epoch for preview invalidation.
pub(crate) fn reset_epoch() -> u64 {
    RESET_EPOCH.load(Ordering::Acquire)
}

struct OpenPreview {
    opened: Instant,
    /// Full state version it was built in; any change expires it.
    version: PreviewStateVersion,
    snapshot: Arc<PreviewSnapshot>,
}

#[derive(Default)]
struct Previews {
    next: i64,
    open: HashMap<i64, OpenPreview>,
}

static PREVIEWS: LazyLock<Mutex<Previews>> = LazyLock::new(|| Mutex::new(Previews::default()));

/// Drops every open preview and advances the reset epoch (Forget seen picks,
/// metadata source switch, Trakt disconnect).
pub(crate) fn clear() {
    RESET_EPOCH.fetch_add(1, Ordering::AcqRel);
    if let Ok(mut p) = PREVIEWS.lock() {
        p.open.clear();
    }
    if let Ok(mut hc) = HISTORY_CACHE.lock() {
        *hc = None;
    }
}

/// Registers a snapshot and returns its handle.
pub(crate) fn open(version: PreviewStateVersion, snapshot: Arc<PreviewSnapshot>) -> i64 {
    let Ok(mut p) = PREVIEWS.lock() else {
        return 0;
    };
    p.open.retain(|_, o| o.opened.elapsed() < PREVIEW_TTL);
    while p.open.len() >= MAX_PREVIEWS {
        let Some(oldest) = p.open.iter().min_by_key(|(_, o)| o.opened).map(|(h, _)| *h) else {
            break;
        };
        p.open.remove(&oldest);
    }
    p.next += 1;
    let handle = p.next;
    p.open.insert(
        handle,
        OpenPreview {
            opened: Instant::now(),
            version,
            snapshot,
        },
    );
    handle
}

/// The snapshot behind `handle`, unless it expired or state changed.
pub(crate) fn get(handle: i64, version: PreviewStateVersion) -> Option<Arc<PreviewSnapshot>> {
    let p = PREVIEWS.lock().ok()?;
    let o = p.open.get(&handle)?;
    (o.opened.elapsed() < PREVIEW_TTL && o.version == version).then(|| Arc::clone(&o.snapshot))
}

/// Closes `handle` (no-op when already closed).
pub(crate) fn close(handle: i64) {
    if let Ok(mut p) = PREVIEWS.lock() {
        p.open.remove(&handle);
    }
}

/// One pre-normalized library history row cached by `(history_revision, hidden_hash)`
/// so Settings rebuilds, searches and pagination never rescan the store.
#[derive(Debug, Clone)]
pub(crate) struct CachedHistoryRow {
    pub imdb_id: String,
    pub imdb_id_lower: String,
    pub title: String,
    pub title_lower: String,
    pub is_show: bool,
    pub origin: &'static str,
    pub activity_at: Option<i64>,
    pub hidden: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct CachedHistoryIndex {
    pub history_revision: u64,
    pub hidden_hash: u64,
    /// Sorted by `(activity_at desc, imdb_id asc)` once per history revision.
    pub rows: Arc<Vec<CachedHistoryRow>>,
    /// Fast O(1) kind lookup for pin-limit validation and summary counts.
    pub kinds: Arc<HashMap<String, MediaKind>>,
}

static HISTORY_CACHE: LazyLock<Mutex<Option<CachedHistoryIndex>>> =
    LazyLock::new(|| Mutex::new(None));

/// Returns the cached history index for `(history_revision, hidden_hash)`,
/// building it once on cache miss via `build_entries`.
pub(crate) fn cached_history_index(
    history_revision: u64,
    hidden_ids: &[String],
    build_entries: impl FnOnce() -> Vec<HistoryEntry>,
) -> CachedHistoryIndex {
    let hidden_hash = hash_ids(hidden_ids.iter().map(String::as_str));
    if let Ok(guard) = HISTORY_CACHE.lock() {
        if let Some(cached) = guard.as_ref() {
            if cached.history_revision == history_revision && cached.hidden_hash == hidden_hash {
                return cached.clone();
            }
        }
    }
    let hidden: HashSet<&str> = hidden_ids.iter().map(String::as_str).collect();
    let entries = build_entries();
    let mut rows: Vec<CachedHistoryRow> = Vec::with_capacity(entries.len());
    let mut kinds: HashMap<String, MediaKind> = HashMap::with_capacity(entries.len());
    for e in entries {
        let is_show = e.kind == ContentKind::Show;
        kinds.insert(
            e.imdb_id.clone(),
            if is_show {
                MediaKind::Show
            } else {
                MediaKind::Movie
            },
        );
        let origin = if e.signals.favorite {
            "favorite"
        } else if e.signals.watched {
            "watched"
        } else if e.signals.episodes_watched > 0 {
            "episodes"
        } else {
            "in_progress"
        };
        let activity_at = if e.signals.last_activity > 0 {
            Some(e.signals.last_activity)
        } else {
            None
        };
        let imdb_id_lower = e.imdb_id.to_lowercase();
        let title_lower = e.title.to_lowercase();
        let is_hidden = hidden.contains(e.imdb_id.as_str());
        rows.push(CachedHistoryRow {
            imdb_id: e.imdb_id,
            imdb_id_lower,
            title: e.title,
            title_lower,
            is_show,
            origin,
            activity_at,
            hidden: is_hidden,
        });
    }
    rows.sort_unstable_by(|a, b| {
        match (b.activity_at, a.activity_at) {
            (Some(tb), Some(ta)) => tb.cmp(&ta),
            (Some(_), None) => std::cmp::Ordering::Greater,
            (None, Some(_)) => std::cmp::Ordering::Less,
            (None, None) => std::cmp::Ordering::Equal,
        }
        .then_with(|| a.imdb_id.cmp(&b.imdb_id))
    });
    let index = CachedHistoryIndex {
        history_revision,
        hidden_hash,
        rows: Arc::new(rows),
        kinds: Arc::new(kinds),
    };
    if let Ok(mut guard) = HISTORY_CACHE.lock() {
        *guard = Some(index.clone());
    }
    index
}
