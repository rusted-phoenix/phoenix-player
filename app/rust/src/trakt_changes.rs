//! What was changed here in this app run and how far Trakt knows of it, by
//! [`phoenix_store::change_key`]. A sync works from lists that are seconds old, and Trakt's
//! can lag by much more: it must not send what is on its way already, nor undo
//! what was changed since it began.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex as StdMutex};
use std::time::{Duration, Instant};

/// How long a change Trakt was told of keeps a sync from sending or importing
/// that item again. Trakt's watched lists can lag behind its history by tens of
/// minutes; without this a sync in that window sends the item again (another
/// play on Trakt) or brings back one that was just removed.
pub(crate) const TOLD_WINDOW: Duration = Duration::from_secs(3 * 3600);

/// How far Trakt knows of a change.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Known {
    /// The title is playing: Trakt marks it watched itself when it is left
    /// near its end.
    Playing,
    /// It is being told, or waits for that.
    OnItsWay,
    /// It said yes.
    Told(Instant),
    /// It wasn't told, or not successfully. The next sync does that.
    Not,
}

struct Change {
    /// Counts up, so that the answer to an older change of the same item isn't
    /// taken for one to this.
    id: u64,
    /// When it was made here.
    made: Instant,
    known: Known,
}

#[derive(Default)]
struct Changes {
    last_id: u64,
    by_user: HashMap<String, Change>,
    /// What syncs added to Trakt's history, and when.
    by_sync: HashMap<String, Instant>,
    /// Whose Trakt lists all of this is about.
    account: String,
}

static CHANGES: LazyLock<StdMutex<Changes>> = LazyLock::new(StdMutex::default);

fn changes() -> std::sync::MutexGuard<'static, Changes> {
    // Every change to the maps is a single one, so a panic leaves them whole.
    CHANGES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Changes {
    /// The last change of this item by the user: its own, or that of its show.
    fn newest(&self, key: &str) -> Option<&Change> {
        let both = [key, title_of(key)];
        let both = both.iter().filter_map(|key| self.by_user.get(*key));
        both.max_by_key(|c| c.id)
    }

    fn note(&mut self, keys: impl IntoIterator<Item = String>, known: Known) -> u64 {
        self.last_id += 1;
        let (id, made) = (self.last_id, Instant::now());
        self.by_user.retain(|_, c| match c.known {
            Known::Playing | Known::OnItsWay => true,
            Known::Told(_) | Known::Not => c.made.elapsed() < TOLD_WINDOW,
        });
        for key in keys {
            self.by_user.insert(key, Change { id, made, known });
        }
        id
    }
}

/// A change by the user that Trakt is about to be told of. Dropped, it counts
/// as not told.
pub(crate) struct OnItsWay {
    id: u64,
    keys: Vec<String>,
}

impl OnItsWay {
    /// Notes that the user changes `keys` now. Do it before the library changes:
    /// a sync that already sees the change then also knows that it is on its way.
    pub(crate) fn begin(keys: Vec<String>) -> Self {
        let id = changes().note(keys.iter().cloned(), Known::OnItsWay);
        Self { id, keys }
    }

    /// Trakt said yes. Returns what it was told, also of what was changed again
    /// since.
    pub(crate) fn told(mut self) -> Told {
        self.settle(Known::Told(Instant::now()));
        Told {
            id: self.id,
            keys: std::mem::take(&mut self.keys),
        }
    }

    fn settle(&mut self, known: Known) {
        let mut changes = changes();
        for key in &self.keys {
            if let Some(change) = changes.by_user.get_mut(key) {
                if change.id == self.id {
                    change.known = known;
                }
            }
        }
    }
}

/// What Trakt has just been told.
pub(crate) struct Told {
    id: u64,
    pub(crate) keys: Vec<String>,
}

impl Told {
    /// What a sync is about to tell it. Take it before looking whether the user
    /// has changed one of them.
    pub(crate) fn by_sync(keys: Vec<String>) -> Self {
        let id = changes().last_id;
        Self { id, keys }
    }

    /// Whether the user changed this item again after the change that this is
    /// about.
    pub(crate) fn is_outdated(&self, key: &str) -> bool {
        changes().newest(key).is_some_and(|c| c.id > self.id)
    }
}

impl Drop for OnItsWay {
    fn drop(&mut self) {
        self.settle(Known::Not);
    }
}

/// Notes that this title or episode plays, until [`stopped`] or a change.
pub(crate) fn playing(key: String) {
    let mut changes = changes();
    let on_its_way = |c: &Change| c.known == Known::OnItsWay;
    if !changes.by_user.get(&key).is_some_and(on_its_way) {
        changes.note([key], Known::Playing);
    }
}

/// Notes that this title or episode was left too early to count as watched.
pub(crate) fn stopped(key: &str) {
    if let Some(change) = changes().by_user.get_mut(key) {
        if change.known == Known::Playing {
            change.known = Known::Not;
        }
    }
}

/// Notes what a user's change also changed on Trakt.
pub(crate) fn told_too(key: String) {
    changes().note([key], Known::Told(Instant::now()));
}

/// Notes what a sync has just added to Trakt's history.
pub(crate) fn sent_by_sync(keys: impl IntoIterator<Item = String>) {
    let now = Instant::now();
    let mut changes = changes();
    changes
        .by_sync
        .retain(|_, at| now.duration_since(*at) < TOLD_WINDOW);
    changes
        .by_sync
        .extend(keys.into_iter().map(|key| (key, now)));
}

/// Everything here is about the lists of `account`: what another one was told
/// says nothing about them.
pub(crate) fn of_account(account: &str) {
    let mut changes = changes();
    if changes.account != account {
        changes.by_sync.clear();
        let told = |c: &Change| matches!(c.known, Known::Told(_));
        changes.by_user.retain(|_, c| !told(c));
        account.clone_into(&mut changes.account);
    }
}

/// What a sync leaves alone: changed by the user, and Trakt knows or is being
/// told.
pub(crate) fn recent() -> HashSet<String> {
    let known = |c: &Change| match c.known {
        Known::Playing | Known::OnItsWay => true,
        Known::Told(at) => at.elapsed() < TOLD_WINDOW,
        Known::Not => false,
    };
    let changes = changes();
    let recent = changes.by_user.iter().filter(|(_, c)| known(c));
    recent.map(|(key, _)| key.clone()).collect()
}

/// The key of an episode's show, or of the title itself: a show that is marked
/// or unmarked as a whole takes its episodes along.
pub(crate) fn title_of(key: &str) -> &str {
    let id = key.find(':').map_or(0, |list| list + 1);
    key[id..].find(':').map_or(key, |end| &key[..id + end])
}

/// Whether Trakt is being told of a change of this item right now.
pub(crate) fn on_its_way(key: &str) -> bool {
    let changes = changes();
    [key, title_of(key)]
        .iter()
        .filter_map(|key| changes.by_user.get(*key))
        .any(|c| c.known == Known::OnItsWay)
}

/// What syncs added to Trakt's history lately, which may not show it yet.
pub(crate) fn recently_sent_by_sync() -> Vec<String> {
    let changes = changes();
    let recent = changes.by_sync.iter();
    recent
        .filter(|(_, at)| at.elapsed() < TOLD_WINDOW)
        .map(|(key, _)| key.clone())
        .collect()
}

/// Whether the user changed this item after `then`.
pub(crate) fn changed_since(key: &str, then: Instant) -> bool {
    changes().newest(key).is_some_and(|c| c.made >= then)
}

/// Everything the user changed after `then`, and whether Trakt knows; what only
/// plays is no change.
pub(crate) fn all_since(then: Instant) -> Vec<(String, bool)> {
    let changes = changes();
    let since = |c: &Change| c.made >= then && c.known != Known::Playing;
    let told = |c: &Change| matches!(c.known, Known::Told(_));
    let since = changes.by_user.iter().filter(|(_, c)| since(c));
    since.map(|(key, c)| (key.clone(), told(c))).collect()
}

/// The app was closed and opened.
#[cfg(test)]
pub(crate) fn forget_all() {
    *changes() = Changes::default();
}
