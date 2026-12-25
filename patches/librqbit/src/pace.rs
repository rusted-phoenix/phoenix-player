//! PHOENIX PATCH: how fast one peer delivers, measured block by block.
//!
//! From its latency and speed follow how many blocks to have queued at the peer and when
//! the next one it is asked for will arrive, which decides where in the file that block
//! should be (see [`crate::piece_tracker`]). No I/O; the time is passed in.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use librqbit_core::{constants::CHUNK_SIZE, lengths::ValidPieceIndex};

/// Seconds of blocks queued at a peer, on top of its latency, while something streams.
/// Longer hides hiccups, shorter follows a seek and a change of speed faster.
const QUEUE_SECS: f64 = 1.0;
/// The same while nothing streams: longer, as nobody waits, but not so long that a slow
/// peer is busy for a minute when somebody does.
const BULK_QUEUE_SECS: f64 = 4.0;
/// Blocks asked from a peer of unknown speed while nothing streams.
const FIRST_BULK_BLOCKS: usize = 32;
/// [`QUEUE_SECS`] for a peer whose queue can't be changed any more.
const FIXED_QUEUE_SECS: f64 = 0.5;
/// A cancelled block that comes this long after the peer could know was sent nonetheless.
const CANCEL_GRACE_SECS: f64 = 0.05;
/// Blocks asked from all peers together while nothing is known about them...
const FIRST_BLOCKS: usize = 64;
/// ...and from each. It grows by two per block that comes.
const FIRST_BLOCKS_EACH: std::ops::RangeInclusive<usize> = 4..=16;
/// Blocks that have to arrive before the measured speed counts.
const KNOWN_AFTER: u32 = 3;
/// Speed is averaged over about this many seconds of delivering.
const MEMORY_SECS: f64 = 2.0;
/// Seconds until a block from a peer of unknown speed counts as due.
const UNKNOWN_DUE_SECS: f64 = 0.5;
/// Latency assumed until the first block arrives.
const UNKNOWN_LATENCY_SECS: f64 = 0.2;
/// A block this many seconds past its time (or as long again as it should have taken) is
/// not waited for.
const LOST_AFTER_SECS: f64 = 0.5;
/// Shortest time a block is taken to need, so that one lucky arrival proves little.
const FASTEST_BLOCK_SECS: f64 = 0.0005;

/// Bytes of a full block.
const BLOCK: f64 = CHUNK_SIZE as f64;

/// A block a peer was asked for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Asked {
    pub piece: ValidPieceIndex,
    pub chunk: u32,
    pub at: Instant,
    /// Seconds it should take, as estimated when it was asked for.
    takes: f64,
}

/// A block we cancelled. Many peers honour that, some send it nonetheless.
#[derive(Debug, Clone, Copy)]
struct Cancelled {
    asked: Asked,
    at: Instant,
}

/// When a block is expected.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Expected {
    /// In this many seconds.
    In(f64),
    /// It should have been here long ago.
    Lost,
}

/// One peer's speed, latency and outstanding blocks.
#[derive(Debug)]
pub(crate) struct Pace {
    /// Shortest time from asking to arrival seen, in seconds.
    latency: Option<f64>,
    /// Bytes that arrived in `busy` seconds of delivering.
    bytes: f64,
    busy: f64,
    last_arrival: Option<Instant>,
    arrived: u32,
    /// Blocks asked for and not here yet, oldest first.
    pub asked: VecDeque<Asked>,
    /// Cancelled blocks that may be on their way still, oldest first.
    cancelled: VecDeque<Cancelled>,
    /// Whether it went on to send blocks after they were cancelled.
    pub ignores_cancels: bool,
    /// The block that arrived from it and is being written.
    pub landing: Option<(ValidPieceIndex, u32)>,
    /// The piece this peer fills alone while nothing streams.
    pub bulk: Option<ValidPieceIndex>,
    /// It answers nothing until it unchokes us.
    pub choked: bool,
    /// Most requests it accepts at a time.
    pub window: usize,
    /// Blocks that may still come though we no longer wait for them.
    pub excused: u32,
    /// Which connection of this address it is.
    pub connection: u64,
    /// When a late block was last put before others it was asked for.
    pub jumped: Option<Instant>,
    /// Of the pieces a reader needs next, those the peer doesn't have.
    pub lacks: Vec<u32>,
}

impl Pace {
    pub fn new(window: usize, connection: u64) -> Self {
        Self {
            latency: None,
            bytes: 0.0,
            busy: 0.0,
            last_arrival: None,
            arrived: 0,
            asked: VecDeque::new(),
            cancelled: VecDeque::new(),
            ignores_cancels: false,
            landing: None,
            bulk: None,
            choked: true,
            window,
            excused: 0,
            connection,
            jumped: None,
            lacks: Vec::new(),
        }
    }

    /// Bytes per second while it delivers; falls while an answer is overdue. `None` until
    /// a few blocks have arrived.
    pub fn rate(&self, now: Instant) -> Option<f64> {
        if self.arrived < KNOWN_AFTER || self.bytes == 0.0 {
            return None;
        }
        Some(self.bytes / (self.busy + self.silence(now)).max(FASTEST_BLOCK_SECS))
    }

    /// Seconds past the moment the next block could have been here.
    fn silence(&self, now: Instant) -> f64 {
        let (Some(next), Some(latency)) = (self.asked.front(), self.latency) else {
            return 0.0;
        };
        let expected = next.at + Duration::from_secs_f64(latency);
        let since = self.last_arrival.map_or(expected, |l| l.max(expected));
        now.saturating_duration_since(since).as_secs_f64()
    }

    /// Blocks it still has to send.
    pub fn queued(&self, now: Instant) -> usize {
        self.asked.len() + self.cancelled_before(None, now)
    }

    /// Cancelled blocks that come anyway before one asked for at `at` (or now).
    fn cancelled_before(&self, at: Option<Instant>, now: Instant) -> usize {
        if !self.ignores_cancels || self.went_quiet(now) {
            return 0;
        }
        self.cancelled
            .iter()
            .filter(|c| at.is_none_or(|at| c.asked.at <= at))
            .count()
    }

    /// Whether nothing came for so long that the cancelled blocks won't come any more: a peer
    /// may ignore some cancels only.
    fn went_quiet(&self, now: Instant) -> bool {
        let last = self.cancelled.back().map(|c| c.at).max(self.last_arrival);
        let block = self.rate(now).map_or(UNKNOWN_DUE_SECS, |rate| BLOCK / rate);
        let latency = self.latency.unwrap_or(UNKNOWN_LATENCY_SECS);
        last.is_some_and(|last| {
            now.saturating_duration_since(last).as_secs_f64() > latency + 2.0 * block + LOST_AFTER_SECS
        })
    }

    /// Seconds until a block asked for now would be here. `None` while the speed is unknown.
    pub fn eta(&self, now: Instant) -> Option<f64> {
        self.eta_after(self.asked.len(), now)
    }

    /// [`Self::eta`] if only `asked` blocks were asked for before it.
    pub fn eta_after(&self, asked: usize, now: Instant) -> Option<f64> {
        let block = BLOCK / self.rate(now)?;
        let queued = (asked + self.cancelled_before(None, now)) as f64 * block;
        Some(queued.max(self.latency.unwrap_or(UNKNOWN_LATENCY_SECS)) + block)
    }

    /// [`Self::eta`], or a guess on the careful side for a peer nothing is known about.
    pub fn eta_or_guess(&self, now: Instant) -> f64 {
        self.eta(now).unwrap_or(UNKNOWN_DUE_SECS)
    }

    /// When the block at `index` of [`Self::asked`] will be here.
    pub fn expected(&self, index: usize, now: Instant) -> Expected {
        let Some(a) = self.asked.get(index) else {
            return Expected::Lost;
        };
        let waited = now.saturating_duration_since(a.at).as_secs_f64();
        if waited > a.takes + a.takes.max(LOST_AFTER_SECS) {
            return Expected::Lost;
        }
        let Some(rate) = self.rate(now) else {
            return if waited > UNKNOWN_DUE_SECS {
                Expected::Lost
            } else {
                Expected::In(UNKNOWN_DUE_SECS - waited)
            };
        };
        let before = index + self.cancelled_before(Some(a.at), now);
        let in_line = (before + 1) as f64 * BLOCK / rate;
        let on_its_way = self.latency.unwrap_or(UNKNOWN_LATENCY_SECS) - waited;
        Expected::In(in_line.max(on_its_way))
    }

    /// How many blocks to have queued at this peer, one of `peers`, while something streams.
    pub fn target(&self, peers: usize, now: Instant) -> usize {
        let first = (FIRST_BLOCKS / peers.max(1))
            .clamp(*FIRST_BLOCKS_EACH.start(), *FIRST_BLOCKS_EACH.end());
        let queue = if self.ignores_cancels {
            FIXED_QUEUE_SECS
        } else {
            QUEUE_SECS
        };
        self.blocks_for(queue, first, now)
    }

    /// How many blocks to have queued at this peer while nothing streams.
    pub fn bulk_target(&self, now: Instant) -> usize {
        self.blocks_for(BULK_QUEUE_SECS, FIRST_BULK_BLOCKS, now)
    }

    /// The blocks it delivers in `secs` on top of its latency; `first` before anything is
    /// known, growing with every block that comes.
    fn blocks_for(&self, secs: f64, first: usize, now: Instant) -> usize {
        let most = first + 2 * self.arrived as usize;
        let target = self.rate(now).map_or(most, |rate| {
            let secs = self.latency.unwrap_or(UNKNOWN_LATENCY_SECS) + secs;
            ((rate * secs / BLOCK).ceil() as usize).clamp(2, most)
        });
        target.min(self.window)
    }

    /// Blocks it is probably sending already, so cancelling them saves nothing.
    pub fn on_the_wire(&self, now: Instant) -> usize {
        let Some(rate) = self.rate(now) else { return 0 };
        let latency = self.latency.unwrap_or(UNKNOWN_LATENCY_SECS);
        (rate * latency / BLOCK).ceil() as usize
    }

    pub fn ask(&mut self, piece: ValidPieceIndex, chunk: u32, now: Instant) {
        let takes = self.eta_or_guess(now);
        self.asked.push_back(Asked {
            piece,
            chunk,
            at: now,
            takes,
        });
    }

    /// Drops a block from the outstanding ones without it having arrived.
    pub fn forget(&mut self, piece: ValidPieceIndex, chunk: u32) -> Option<Asked> {
        let at = self
            .asked
            .iter()
            .position(|a| a.piece == piece && a.chunk == chunk)?;
        self.asked.remove(at)
    }

    /// Takes a request back.
    pub fn cancel(&mut self, piece: ValidPieceIndex, chunk: u32, now: Instant) -> bool {
        let Some(asked) = self.forget(piece, chunk) else {
            return false;
        };
        self.excused = self.excused.saturating_add(1);
        self.cancelled.push_back(Cancelled { asked, at: now });
        if self.cancelled.len() > self.window {
            self.cancelled.pop_front();
        }
        true
    }

    /// The peer dropped all requests.
    pub fn forget_cancelled(&mut self) {
        self.cancelled.clear();
    }

    /// Learns from the block that arrived whether the peer honours cancels: they are sent
    /// in the order they were asked for. Returns the request if the block was cancelled.
    fn learn_cancels(
        &mut self,
        piece: ValidPieceIndex,
        chunk: u32,
        asked: Option<Instant>,
        now: Instant,
    ) -> Option<Asked> {
        if let Some(asked) = asked {
            let before = self.cancelled.len();
            self.cancelled.retain(|c| c.asked.at > asked);
            if self.cancelled.len() < before {
                self.ignores_cancels = false;
            }
            return None;
        }
        let at = self
            .cancelled
            .iter()
            .position(|c| c.asked.piece == piece && c.asked.chunk == chunk)?;
        let c = self.cancelled.remove(at)?;
        let knew = c.at + Duration::from_secs_f64(self.latency.unwrap_or(UNKNOWN_LATENCY_SECS));
        if now.saturating_duration_since(knew).as_secs_f64() > CANCEL_GRACE_SECS {
            self.ignores_cancels = true;
        }
        Some(c.asked)
    }

    /// A block arrived. Returns whether it was one we waited for.
    pub fn arrived(
        &mut self,
        piece: ValidPieceIndex,
        chunk: u32,
        bytes: u32,
        now: Instant,
    ) -> bool {
        let waited_for = self.forget(piece, chunk);
        let cancelled = self.learn_cancels(piece, chunk, waited_for.map(|a| a.at), now);
        let Some(asked) = waited_for.or(cancelled) else {
            // It says nothing about the speed, but the time went into it.
            self.last_arrival = Some(now);
            return false;
        };
        self.arrived = self.arrived.saturating_add(1);
        let took = now.saturating_duration_since(asked.at).as_secs_f64();
        let quickest = self.latency.is_none_or(|l| took <= l);
        let latency = if quickest {
            took
        } else {
            self.latency.unwrap_or(took)
        };
        self.latency = Some(latency);
        let before = self.last_arrival.replace(now);
        if quickest {
            // All of its time counts as latency: nothing learned about the speed.
            return waited_for.is_some();
        }
        // Time it spent on this block: since the one before, or since the request could
        // have been answered if the peer had nothing to do.
        let could_start = asked.at + Duration::from_secs_f64(latency);
        let since = before.map_or(could_start, |l| l.max(could_start));
        // Asked for too little, a peer looks endlessly fast: let that at most double it.
        let floor = if self.bytes > 0.0 {
            0.5 * self.busy * f64::from(bytes) / self.bytes
        } else {
            FASTEST_BLOCK_SECS
        };
        let spent = now.saturating_duration_since(since).as_secs_f64();
        self.busy += spent.max(floor);
        self.bytes += f64::from(bytes);
        if self.busy > MEMORY_SECS {
            self.busy /= 2.0;
            self.bytes /= 2.0;
        }
        waited_for.is_some()
    }
}
