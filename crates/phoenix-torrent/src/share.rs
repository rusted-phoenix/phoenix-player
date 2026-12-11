//! Sharing finished torrents ("Keep sharing downloaded files", off by default).
//!
//! Off: a torrent uploads only while it downloads or while a player has it open.
//! Once finished and not watched it is paused, so it reaches no peers; also a
//! background download that finishes while the app runs.
//! On: finished torrents stay running after the player closes and after a restart,
//! so they keep uploading (within the upload limit, and paused by the kill switch).
//! A torrent that isn't finished is never kept running just to share it, since that
//! would download the rest of it too.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How often finished torrents nobody watches are checked (sharing off).
pub(crate) const IDLE_CHECK: Duration = Duration::from_secs(5);

/// Whether finished torrents are shared, and which torrents a player has open.
#[derive(Debug, Default)]
pub(crate) struct Sharing {
    on: AtomicBool,
    /// Open streams per torrent id (a season pack can have two: current + next).
    open: Mutex<HashMap<usize, usize>>,
}

impl Sharing {
    /// Starts with sharing `on` and no open streams.
    pub(crate) fn new(on: bool) -> Self {
        Self {
            on: AtomicBool::new(on),
            open: Mutex::default(),
        }
    }

    /// Whether finished torrents are shared.
    pub(crate) fn is_on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    /// Sets sharing; returns whether that changed it.
    pub(crate) fn set(&self, on: bool) -> bool {
        self.on.swap(on, Ordering::Relaxed) != on
    }

    /// A player opened a stream of `torrent`.
    pub(crate) fn opened(&self, torrent: usize) {
        if let Ok(mut open) = self.open.lock() {
            *open.entry(torrent).or_default() += 1;
        }
    }

    /// A player closed a stream of `torrent`; returns how many are still open.
    pub(crate) fn closed(&self, torrent: usize) -> usize {
        let Ok(mut open) = self.open.lock() else {
            return 0;
        };
        let Some(n) = open.get_mut(&torrent) else {
            return 0;
        };
        *n = n.saturating_sub(1);
        let left = *n;
        if left == 0 {
            open.remove(&torrent);
        }
        left
    }

    /// Whether a player has a stream of `torrent` open.
    pub(crate) fn is_open(&self, torrent: usize) -> bool {
        self.open
            .lock()
            .is_ok_and(|open| open.get(&torrent).is_some_and(|n| *n > 0))
    }

    /// Forgets `torrent` (deleted).
    pub(crate) fn forget(&self, torrent: usize) {
        if let Ok(mut open) = self.open.lock() {
            open.remove(&torrent);
        }
    }

    /// Forgets every torrent (cache cleared).
    pub(crate) fn forget_all(&self) {
        if let Ok(mut open) = self.open.lock() {
            open.clear();
        }
    }
}

/// Whether a running torrent nobody watches should be paused now.
pub(crate) fn pause_when_idle(running: bool, finished: bool, open: bool, sharing: bool) -> bool {
    running && finished && !open && !sharing
}

/// Whether a torrent whose last stream just closed (files kept) keeps running.
pub(crate) fn keep_running_after_close(finished: bool, sharing: bool) -> bool {
    finished && sharing
}

/// Whether a torrent restored from the last run starts again: an unfinished
/// background download continues; a finished torrent (download or kept stream)
/// is shared again only with sharing on. Only what was running at shutdown
/// starts again, so a torrent the user paused stays paused.
pub(crate) fn resume_restored(
    was_running: bool,
    is_download: bool,
    finished: bool,
    sharing: bool,
) -> bool {
    was_running && if finished { sharing } else { is_download }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_finished_torrents_pause_only_when_not_sharing() {
        // A background download that just finished, nobody watching.
        assert!(pause_when_idle(true, true, false, false));
        assert!(!pause_when_idle(true, true, false, true));
        // Being watched: it keeps running (uploading while streaming is its own setting).
        assert!(!pause_when_idle(true, true, true, false));
        // Still downloading, or already paused: left alone.
        assert!(!pause_when_idle(true, false, false, false));
        assert!(!pause_when_idle(false, true, false, false));
    }

    #[test]
    fn closing_the_player_keeps_only_finished_torrents_running_when_sharing() {
        assert!(keep_running_after_close(true, true));
        assert!(!keep_running_after_close(true, false));
        // Never keep downloading the rest of a film just to share it.
        assert!(!keep_running_after_close(false, true));
    }

    #[test]
    fn restored_torrents_start_again_by_kind_and_sharing() {
        // Unfinished download that was running: continues either way.
        assert!(resume_restored(true, true, false, false));
        assert!(resume_restored(true, true, false, true));
        // Finished download: shared again only with sharing on.
        assert!(!resume_restored(true, true, true, false));
        assert!(resume_restored(true, true, true, true));
        // Kept stream: never downloads on by itself, shared when finished and sharing.
        assert!(!resume_restored(true, false, false, true));
        assert!(resume_restored(true, false, true, true));
        // Paused at shutdown (by the user, or not shared): stays paused.
        assert!(!resume_restored(false, true, false, true));
        assert!(!resume_restored(false, false, true, true));
    }

    #[test]
    fn open_streams_are_counted_per_torrent() {
        let s = Sharing::new(false);
        s.opened(3);
        s.opened(3);
        assert!(s.is_open(3));
        assert_eq!(s.closed(3), 1);
        assert!(s.is_open(3));
        assert_eq!(s.closed(3), 0);
        assert!(!s.is_open(3));
        // A close without an open (or twice) never underflows.
        assert_eq!(s.closed(3), 0);
        s.opened(4);
        s.forget(4);
        assert!(!s.is_open(4));
    }

    #[test]
    fn set_reports_only_changes() {
        let s = Sharing::new(false);
        assert!(!s.set(false));
        assert!(s.set(true));
        assert!(s.is_on());
        assert!(!s.set(true));
    }
}
