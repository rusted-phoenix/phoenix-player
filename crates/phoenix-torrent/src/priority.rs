//! Bandwidth priority while the player buffers (ADR 0053).
//!
//! The app names what it plays ([`Keep`]) and holds that for [`PRIORITY_HOLD`]; every
//! other running torrent is slowed down through its own librqbit limiter until the hold
//! runs out or is released. Nothing is paused or saved, so user pauses, the VPN kill
//! switch and the saved session are untouched, and the user's own (session-wide) limits
//! still apply on top.

use librqbit::dht::Id20;
use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Download speed (bytes/s) of a torrent that gives way. librqbit asks for 16 KiB
/// blocks and its limiter refuses a block bigger than one second's budget, so this
/// must stay above 16 KiB.
pub const YIELD_DOWNLOAD_BPS: u32 = 64 * 1024;

/// Upload speed (bytes/s) of a torrent that gives way (also above one 16 KiB block).
pub const YIELD_UPLOAD_BPS: u32 = 32 * 1024;

/// How long one [`crate::TorrentEngine::hold_priority`] call lasts.
pub const PRIORITY_HOLD: Duration = Duration::from_secs(5);

/// The torrents that keep their full speed: by engine id (open streams) or by
/// info-hash (a torrent still being added).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Keep {
    pub torrents: HashSet<usize>,
    pub hashes: HashSet<Id20>,
}

impl Keep {
    fn contains(&self, id: usize, hash: &Id20) -> bool {
        self.torrents.contains(&id) || self.hashes.contains(hash)
    }

    pub fn is_empty(&self) -> bool {
        self.torrents.is_empty() && self.hashes.is_empty()
    }
}

/// What to change now.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    /// Running torrents to slow down (again: a resumed torrent lost its limit).
    pub throttle: Vec<usize>,
    /// Torrents slowed down before that get their speed back.
    pub restore: Vec<usize>,
}

#[derive(Default)]
struct Inner {
    keep: Option<(Keep, Instant)>,
    throttled: HashSet<usize>,
}

/// Which torrents are held and which ones this engine slowed down.
#[derive(Default)]
pub(crate) struct Priority {
    inner: Mutex<Inner>,
}

impl Priority {
    /// Keeps `keep` at full speed until `now + PRIORITY_HOLD`.
    pub fn hold(&self, keep: Keep, now: Instant) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.keep = Some((keep, now + PRIORITY_HOLD));
        }
    }

    /// Ends the hold; the next [`Self::plan`] restores every slowed-down torrent.
    pub fn release(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.keep = None;
        }
    }

    /// Given the torrents running now (engine id and info-hash), says which to slow
    /// down and which to give their speed back, and remembers the slowed ones.
    pub fn plan(&self, running: &[(usize, Id20)], now: Instant) -> Plan {
        let Ok(mut inner) = self.inner.lock() else {
            return Plan::default();
        };
        if inner.keep.as_ref().is_some_and(|(_, until)| *until <= now) {
            inner.keep = None;
        }
        let throttle: Vec<usize> = match &inner.keep {
            Some((keep, _)) => running
                .iter()
                .filter(|(id, hash)| !keep.contains(*id, hash))
                .map(|(id, _)| *id)
                .collect(),
            None => Vec::new(),
        };
        let now_throttled: HashSet<usize> = throttle.iter().copied().collect();
        let mut restore: Vec<usize> = inner
            .throttled
            .difference(&now_throttled)
            .copied()
            .collect();
        restore.sort_unstable();
        inner.throttled = now_throttled;
        Plan { throttle, restore }
    }

    /// Whether anything is slowed down or held (the watcher has work to do).
    pub fn busy(&self) -> bool {
        self.inner
            .lock()
            .is_ok_and(|inner| inner.keep.is_some() || !inner.throttled.is_empty())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn hash(b: u8) -> Id20 {
        Id20::new([b; 20])
    }

    fn keep(ids: &[usize], hashes: &[Id20]) -> Keep {
        Keep {
            torrents: ids.iter().copied().collect(),
            hashes: hashes.iter().copied().collect(),
        }
    }

    #[test]
    fn everything_but_what_plays_gives_way() {
        let p = Priority::default();
        let t0 = Instant::now();
        let running = [(1, hash(1)), (2, hash(2)), (3, hash(3))];
        // Stream 1 is open; torrent 3 is the backup, still known only by its hash.
        p.hold(keep(&[1], &[hash(3)]), t0);
        assert_eq!(
            p.plan(&running, t0),
            Plan {
                throttle: vec![2],
                restore: vec![]
            }
        );
        assert!(p.busy());
    }

    #[test]
    fn a_hold_runs_out_unless_renewed_and_then_speeds_come_back() {
        let p = Priority::default();
        let t0 = Instant::now();
        let running = [(1, hash(1)), (2, hash(2))];
        p.hold(keep(&[1], &[]), t0);
        assert_eq!(p.plan(&running, t0).throttle, vec![2]);
        // Renewed within the hold: still slowed down (and set again, in case it resumed).
        p.hold(keep(&[1], &[]), t0 + Duration::from_secs(4));
        assert_eq!(
            p.plan(&running, t0 + Duration::from_secs(8)).throttle,
            vec![2]
        );
        // Not renewed: the hold ends and torrent 2 gets its speed back once.
        let after = t0 + Duration::from_secs(4) + PRIORITY_HOLD;
        assert_eq!(
            p.plan(&running, after),
            Plan {
                throttle: vec![],
                restore: vec![2]
            }
        );
        assert_eq!(p.plan(&running, after), Plan::default());
        assert!(!p.busy());
    }

    #[test]
    fn release_restores_at_once_and_a_newly_kept_torrent_is_restored_too() {
        let p = Priority::default();
        let t0 = Instant::now();
        let running = [(1, hash(1)), (2, hash(2)), (3, hash(3))];
        p.hold(keep(&[1], &[]), t0);
        assert_eq!(p.plan(&running, t0).throttle, vec![2, 3]);
        // The user switched to torrent 3: it is kept now and gets its speed back.
        p.hold(keep(&[3], &[]), t0);
        assert_eq!(
            p.plan(&running, t0),
            Plan {
                throttle: vec![1, 2],
                restore: vec![3]
            }
        );
        p.release();
        assert_eq!(
            p.plan(&running, t0),
            Plan {
                throttle: vec![],
                restore: vec![1, 2]
            }
        );
    }
}
