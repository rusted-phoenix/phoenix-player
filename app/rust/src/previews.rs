//! Open Settings → Recommendations previews (kept out of `api/` so the
//! bridge generator doesn't export them).

use phoenix_recommend::PreviewSnapshot;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Open previews kept at once (older ones are dropped first).
const MAX_PREVIEWS: usize = 4;
/// A preview nobody closed is dropped after this long.
pub(crate) const PREVIEW_TTL: Duration = Duration::from_secs(30 * 60);

struct OpenPreview {
    opened: Instant,
    /// Catalog generation it was built in; a switch expires it.
    generation: u64,
    snapshot: Arc<PreviewSnapshot>,
}

#[derive(Default)]
struct Previews {
    next: i64,
    open: HashMap<i64, OpenPreview>,
}

static PREVIEWS: LazyLock<Mutex<Previews>> = LazyLock::new(|| Mutex::new(Previews::default()));

/// Drops every open preview (Reset recommendations, metadata source switch).
pub(crate) fn clear() {
    if let Ok(mut p) = PREVIEWS.lock() {
        p.open.clear();
    }
}

/// Registers a snapshot and returns its handle.
pub(crate) fn open(generation: u64, snapshot: Arc<PreviewSnapshot>) -> i64 {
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
            generation,
            snapshot,
        },
    );
    handle
}

/// The snapshot behind `handle`, unless it expired or the catalog changed.
pub(crate) fn get(handle: i64, generation: u64) -> Option<Arc<PreviewSnapshot>> {
    let p = PREVIEWS.lock().ok()?;
    let o = p.open.get(&handle)?;
    (o.opened.elapsed() < PREVIEW_TTL && o.generation == generation)
        .then(|| Arc::clone(&o.snapshot))
}

/// Closes `handle` (no-op when already closed).
pub(crate) fn close(handle: i64) {
    if let Ok(mut p) = PREVIEWS.lock() {
        p.open.remove(&handle);
    }
}
