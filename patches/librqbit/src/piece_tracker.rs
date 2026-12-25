//! Decides which peer is asked for which block.
//!
//! PHOENIX PATCH: upstream gives every peer a whole piece. Here peers share a piece block
//! by block, so what a viewer waits for comes at the speed of the whole swarm, and:
//!
//! - While something streams, blocks are asked for in play order from each reader
//!   ([`Focus::lanes`]). A peer that needs longer to deliver than the others gets a block
//!   further on, so that blocks arrive in about the order they are played.
//! - A block a reader needs next that is late is asked from a faster peer as well.
//! - A seek takes back what was asked for elsewhere. Blocks already here stay.
//! - While nothing streams, each peer fills a piece of its own (as upstream).
//! - A piece that fails its hash check is fetched again from one peer alone; comparing the
//!   two finds out who sent the bad block.
//!
//! No I/O and no clock: the time is passed in, so the tests simulate swarms.
//!
//! A piece is in one state at any time: have, being hashed, started (some blocks asked for
//! or here), or untouched (and then queued in [`ChunkTracker`] if it is selected).

use std::{
    collections::{HashMap, HashSet},
    net::SocketAddr,
    ops::Range,
    time::{Duration, Instant},
};

use librqbit_core::{
    constants::CHUNK_SIZE,
    lengths::{ChunkInfo, Lengths, ValidPieceIndex},
};

use crate::{
    chunk_tracker::ChunkTracker,
    file_info::FileInfo,
    pace::{Asked, Expected, Pace},
    type_aliases::{FileInfos, FilePriorities, PeerHandle},
};

/// How old the list of late blocks may get before it is made anew.
const LATE_LIST_AGE: Duration = Duration::from_millis(50);
/// The same for the list of all late blocks, near a reader or not.
const ALL_LATE_LIST_AGE: Duration = Duration::from_millis(250);
/// A block has to come this much sooner from another peer to be asked for twice.
const RESCUE_GAIN_SECS: f64 = 0.05;
/// The same for the last blocks of a download, that nobody waits for.
const LAST_BLOCKS_GAIN_SECS: f64 = 1.0;
/// How often a peer's queue is rearranged for late blocks.
const JUMP_EVERY: Duration = Duration::from_millis(100);
/// So many of the pieces a reader needs next are checked for peers that don't have them.
const LOOK_AHEAD: usize = 64;
/// The next block of all isn't left to a faster peer for longer than this.
const LEFT_LONG_ENOUGH: Duration = Duration::from_millis(500);
/// How many late blocks are looked at for one that a peer can help with.
const RESCUE_LOOK: usize = 32;
/// Stands for a block that isn't expected any more.
const LOST_SECS: f64 = 60.0;
/// How long the blocks in doubt of a failed piece are kept for the fastest peer.
const RETRY_WAIT: Duration = Duration::from_secs(1);
/// After this long a block of a failed piece may come from the same peer again.
const ANYONE_AFTER: Duration = Duration::from_secs(5);
/// How much faster a peer must be to take over a piece another one fetches alone.
const TAKE_OVER: f64 = 3.0;

/// What the readers need, as ranges of pieces.
#[derive(Debug, Default, Clone)]
pub(crate) struct Focus {
    /// Pieces needed next: late blocks in them are asked from a second peer.
    pub urgent: Vec<Range<u32>>,
    /// Everything worth fetching for the readers, most wanted first.
    pub lanes: Vec<Range<u32>>,
    /// How many of `lanes` are near a reader: a seek takes back requests outside them.
    pub near: usize,
    /// A reader has been waiting for a while.
    pub starving: bool,
}

impl Focus {
    fn streaming(&self) -> bool {
        !self.lanes.is_empty()
    }

    /// Sorts pieces by how soon a reader needs them.
    fn rank(&self, piece: ValidPieceIndex) -> (usize, u32) {
        let at = self.urgent.iter().position(|r| r.contains(&piece.get()));
        (at.unwrap_or(usize::MAX), piece.get())
    }
}

/// A peer that can be asked for more blocks.
pub(crate) struct AcquireRequest<'a, H: Fn(ValidPieceIndex) -> bool> {
    pub peer: PeerHandle,
    pub now: Instant,
    /// Most blocks to hand out.
    pub max: usize,
    pub focus: &'a Focus,
    /// File download priority ordering.
    pub file_priorities: &'a FilePriorities,
    pub file_infos: &'a FileInfos,
    /// Whether the peer has the given piece.
    pub peer_has_piece: H,
}

/// What to send after [`PieceTracker::acquire`].
#[derive(Debug, Default)]
pub(crate) struct Acquired {
    /// Blocks to request from the peer.
    pub request: Vec<ChunkInfo>,
    /// Requests to cancel at other peers.
    pub cancel: Vec<(PeerHandle, ChunkInfo)>,
    /// Peers whose late blocks this peer was asked for.
    pub rescued_from: Vec<PeerHandle>,
}

/// What to do with a block that arrived.
#[derive(Debug, PartialEq)]
pub(crate) enum Received {
    /// Write it, then call [`PieceTracker::written`]. The others no longer need to send it.
    Write { cancel: Vec<PeerHandle> },
    /// It is here already.
    Useless,
    /// The peer was never asked for it.
    NotAsked,
}

/// A piece whose blocks are all written.
#[derive(Debug)]
pub(crate) struct Filled {
    pub took: Duration,
    /// Who sent each block.
    pub senders: Vec<PeerHandle>,
}

/// One failed try to fetch a piece: who sent each block and a fingerprint of it.
#[derive(Debug, Clone)]
pub(crate) struct Attempt {
    pub senders: Vec<PeerHandle>,
    pub prints: Vec<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockState {
    Missing,
    /// It arrived and is being written.
    Landed,
    Here,
}

#[derive(Debug, Clone)]
struct Block {
    state: BlockState,
    /// Peers asked for it; once it arrived, the one it came from.
    peers: Vec<PeerHandle>,
}

impl Block {
    fn is_free(&self) -> bool {
        self.state == BlockState::Missing && self.peers.is_empty()
    }
}

/// A piece some blocks of which were asked for or are here.
#[derive(Debug)]
struct Started {
    since: Instant,
    blocks: Vec<Block>,
    /// Blocks nobody was asked for.
    free: usize,
    /// Blocks not written yet.
    left: usize,
    /// The peer filling it alone while nothing streams.
    owner: Option<PeerHandle>,
}

impl Started {
    fn new(blocks: usize, now: Instant) -> Self {
        let block = Block {
            state: BlockState::Missing,
            peers: Vec::new(),
        };
        Self {
            since: now,
            blocks: vec![block; blocks],
            free: blocks,
            left: blocks,
            owner: None,
        }
    }

    fn nth_free(&self, n: usize) -> Option<u32> {
        self.free_blocks().nth(n)
    }

    fn free_blocks(&self) -> impl Iterator<Item = u32> + '_ {
        (0u32..)
            .zip(&self.blocks)
            .filter(|(_, b)| b.is_free())
            .map(|(at, _)| at)
    }

    fn untouched(&self) -> bool {
        self.free == self.blocks.len()
    }
}

/// A piece that failed its hash check with blocks of several peers.
///
/// To find the bad blocks without asking anyone for the whole piece, each block is fetched
/// again from another peer: where both copies are the same, the block is good. The few that
/// differ then come from one more peer. Peers at one address count as one: they may be the
/// same liar.
#[derive(Debug)]
struct Failed {
    attempts: Vec<Attempt>,
    since: Instant,
    /// Not fetched again before that.
    wait: Duration,
    /// Tries that ended with no block left to doubt: the piece itself is bad at the peers.
    hopeless: u32,
    /// The peer that sends all blocks the copies differ in.
    owner: Option<PeerHandle>,
    /// Peers that did so in vain.
    owners: Vec<PeerHandle>,
    /// Blocks that came again since the last try: that copy is no longer on disk.
    replaced: HashSet<u32>,
}

impl Failed {
    /// Whether the blocks in doubt come from one peer now.
    fn from_one(&self) -> bool {
        self.attempts.len() > 1
    }

    /// Whether two addresses sent the block as it is on disk.
    fn is_confirmed(&self, chunk: usize) -> bool {
        let copies = || {
            let copy = |a: &Attempt| Some((*a.senders.get(chunk)?, *a.prints.get(chunk)?));
            self.attempts.iter().rev().filter_map(copy)
        };
        copies().next().is_some_and(|(sender, print)| {
            copies().any(|(other, same)| ban_key(other) != ban_key(sender) && same == print)
        })
    }

    /// Whether the peer, or another one at its address, sent the block in the last try.
    fn sent_by(&self, peer: PeerHandle, chunk: u32) -> bool {
        self.attempts
            .last()
            .and_then(|a| a.senders.get(chunk as usize))
            .is_some_and(|sender| ban_key(*sender) == ban_key(peer))
    }

    /// Whether the blocks in doubt came from the peer's address already.
    fn was_owner(&self, peer: PeerHandle) -> bool {
        self.owners.iter().any(|o| ban_key(*o) == ban_key(peer))
    }
}

/// A block that will come later than another peer could send it.
#[derive(Debug, Clone, Copy)]
struct Late {
    piece: ValidPieceIndex,
    chunk: u32,
    /// Seconds from when the list was made until it is expected.
    secs: f64,
    /// Peers that will still send it.
    copies: usize,
    /// The peer to take it back from: it hasn't started on it yet.
    take_from: Option<PeerHandle>,
    slowest: PeerHandle,
}

#[derive(Default)]
struct LateList {
    made: Option<Instant>,
    blocks: Vec<Late>,
}

impl LateList {
    /// Seconds since the list was made.
    fn age(&self, now: Instant) -> f64 {
        self.made
            .map_or(0.0, |m| now.saturating_duration_since(m).as_secs_f64())
    }

    /// Whether it has to be made anew.
    fn is_old(&self, limit: Duration, now: Instant) -> bool {
        self.made
            .is_none_or(|m| now.saturating_duration_since(m) >= limit)
    }

    /// Another peer sends the block at `index` in `eta` seconds.
    fn take_over(&mut self, index: usize, eta: f64, now: Instant) -> Late {
        let age = self.age(now);
        let late = &mut self.blocks[index];
        late.secs = eta + age;
        late.copies += 1;
        *late
    }
}

/// A set of pieces that quickly finds the next one in a range.
struct PieceSet(Vec<u64>);

impl PieceSet {
    fn new(pieces: u32) -> Self {
        Self(vec![0; pieces.div_ceil(64) as usize])
    }

    fn set(&mut self, piece: ValidPieceIndex, on: bool) {
        let bit = 1u64 << (piece.get() % 64);
        if let Some(word) = self.0.get_mut((piece.get() / 64) as usize) {
            if on {
                *word |= bit;
            } else {
                *word &= !bit;
            }
        }
    }

    fn next(&self, range: Range<u32>) -> Option<u32> {
        let mut at = range.start;
        while at < range.end {
            let word = self.0.get((at / 64) as usize)? >> (at % 64);
            if word != 0 {
                let found = at + word.trailing_zeros();
                return (found < range.end).then_some(found);
            }
            at = (at / 64 + 1) * 64;
        }
        None
    }
}

/// Coordinates which pieces and blocks are here, on their way and still to ask for.
pub struct PieceTracker {
    chunks: ChunkTracker,
    lengths: Lengths,
    started: HashMap<ValidPieceIndex, Started>,
    /// Pieces whose blocks are all here and that are being hashed.
    checking: HashSet<ValidPieceIndex>,
    /// Pieces with a block nobody was asked for.
    open: PieceSet,
    peers: HashMap<PeerHandle, Pace>,
    connections: u64,
    /// Late blocks a reader needs next.
    late: LateList,
    /// All late blocks.
    all_late: LateList,
    failed: HashMap<ValidPieceIndex, Failed>,
    banned: HashSet<SocketAddr>,
    /// The first block in play order nobody was asked for, and since when that is so.
    front: Option<(ValidPieceIndex, u32, Instant)>,
}

/// Another peer that may deliver blocks before the one that is asked now.
struct Rival {
    eta: f64,
    rate: f64,
    lacks: Vec<u32>,
}

/// Bans cover an address with any port. Peers on this computer differ by port only.
fn ban_key(peer: PeerHandle) -> SocketAddr {
    if peer.ip().is_loopback() {
        peer
    } else {
        SocketAddr::new(peer.ip(), 0)
    }
}

impl PieceTracker {
    pub fn new(chunks: ChunkTracker) -> Self {
        let lengths = *chunks.get_lengths();
        let mut open = PieceSet::new(lengths.total_pieces());
        for info in lengths.iter_piece_infos() {
            open.set(info.piece_index, !chunks.is_piece_have(info.piece_index));
        }
        Self {
            chunks,
            lengths,
            started: HashMap::new(),
            checking: HashSet::new(),
            open,
            peers: HashMap::new(),
            connections: 0,
            late: LateList::default(),
            all_late: LateList::default(),
            failed: HashMap::new(),
            banned: HashSet::new(),
            front: None,
        }
    }

    /// Read-only access to the underlying ChunkTracker.
    pub fn chunks(&self) -> &ChunkTracker {
        &self.chunks
    }

    /// Gives back the ChunkTracker with every unfinished piece queued again (on pause).
    pub fn into_chunks(mut self) -> ChunkTracker {
        for piece in self.started.into_keys().chain(self.checking) {
            self.chunks.requeue(piece);
        }
        self.chunks
    }

    // === PEERS ===

    /// A peer connected. Returns the number of this connection, for [`Self::peer_gone`].
    pub fn add_peer(&mut self, peer: PeerHandle, window: usize) -> u64 {
        if let Some(old) = self.peers.get(&peer).map(|p| p.connection) {
            self.peer_gone(peer, old);
        }
        self.connections += 1;
        self.peers
            .insert(peer, Pace::new(window.max(1), self.connections));
        self.connections
    }

    /// The peer disconnected: what it was asked for is free again, the blocks it sent stay.
    /// Returns whether there is new work for others.
    pub fn peer_gone(&mut self, peer: PeerHandle, connection: u64) -> bool {
        if self
            .peers
            .get(&peer)
            .is_none_or(|p| p.connection != connection)
        {
            return false;
        }
        let mut released = self.release_all(peer);
        // Nothing is being written: that happens on the connection.
        if let Some((piece, chunk)) = self.peers.remove(&peer).and_then(|p| p.landing) {
            self.release(peer, piece, chunk);
            released = true;
        }
        released
    }

    /// The peer (un)choked us. A choke drops our requests, so others take them over.
    /// Returns whether there is new work for others.
    pub fn set_choked(&mut self, peer: PeerHandle, choked: bool) -> bool {
        let Some(pace) = self.peers.get_mut(&peer) else {
            return false;
        };
        pace.choked = choked;
        if !choked {
            return false;
        }
        pace.excused += u32::try_from(pace.asked.len()).unwrap_or(u32::MAX);
        self.release_all(peer)
    }

    /// How many requests the peer accepts at a time.
    pub fn set_window(&mut self, peer: PeerHandle, window: usize) {
        if let Some(pace) = self.peers.get_mut(&peer) {
            pace.window = window.max(1);
        }
    }

    pub fn is_banned(&self, peer: PeerHandle) -> bool {
        self.banned.contains(&ban_key(peer))
    }

    /// The peer sent a bad block: its address is never asked again, and what came from there
    /// of unfinished pieces is thrown away. What others sent of pieces that failed because of
    /// it counts again. Returns the requests that aren't needed any more.
    pub fn ban(&mut self, peer: PeerHandle, now: Instant) -> Vec<(PeerHandle, ChunkInfo)> {
        let banned = ban_key(peer);
        self.banned.insert(banned);
        let theirs = |p: &PeerHandle| ban_key(*p) == banned;
        // It may have more than one connection.
        let connected: Vec<PeerHandle> = self.peers.keys().copied().filter(theirs).collect();
        for peer in connected {
            self.release_all(peer);
        }
        for (piece, started) in &mut self.started {
            for block in &mut started.blocks {
                if block.state == BlockState::Here && block.peers.iter().any(theirs) {
                    block.state = BlockState::Missing;
                    block.peers.clear();
                    started.free += 1;
                    started.left += 1;
                    self.open.set(*piece, true);
                }
            }
        }
        let mut out = Acquired::default();
        let blamed: Vec<(ValidPieceIndex, Attempt)> = self
            .failed
            .iter()
            .filter(|(_, f)| !f.from_one())
            .filter_map(|(piece, f)| Some((*piece, f.attempts.last()?.clone())))
            .filter(|(_, a)| a.senders.iter().any(theirs))
            .collect();
        for (piece, attempt) in blamed {
            self.restore(piece, &attempt, now, &mut out);
        }
        out.cancel
    }

    /// The blocks of a failed try that didn't come from a banned peer are taken as good:
    /// those not fetched again since are still on disk.
    fn restore(
        &mut self,
        piece: ValidPieceIndex,
        attempt: &Attempt,
        now: Instant,
        out: &mut Acquired,
    ) {
        let blocks = self.lengths.chunks_per_piece(piece) as usize;
        if self.checking.contains(&piece) || attempt.senders.len() != blocks {
            return;
        }
        let chunks = &mut self.chunks;
        self.started.entry(piece).or_insert_with(|| {
            chunks.reserve_needed_piece(piece);
            Started::new(blocks, now)
        });
        for (chunk, sender) in (0u32..).zip(&attempt.senders) {
            let replaced = |f: &Failed| f.replaced.contains(&chunk);
            if self.is_banned(*sender) || self.failed.get(&piece).is_some_and(replaced) {
                continue;
            }
            let Some(started) = self.started.get(&piece) else {
                break;
            };
            // The last block to arrive starts the check, so one has to be missing.
            if started.left <= 1 {
                break;
            }
            let Some(block) = started.blocks.get(chunk as usize) else {
                break;
            };
            if block.state != BlockState::Missing {
                continue;
            }
            for p in block.peers.clone() {
                self.take_back(p, piece, chunk, now, out);
            }
            self.keep(piece, chunk, *sender);
        }
    }

    /// Takes the free block as it is on disk.
    fn keep(&mut self, piece: ValidPieceIndex, chunk: u32, sender: PeerHandle) {
        let Some(started) = self.started.get_mut(&piece) else {
            return;
        };
        let Some(block) = started.blocks.get_mut(chunk as usize) else {
            return;
        };
        if !block.is_free() {
            return;
        }
        block.state = BlockState::Here;
        block.peers = vec![sender];
        started.free -= 1;
        started.left -= 1;
        self.open.set(piece, started.free > 0);
    }

    /// How many blocks to ask from the peer now; 0 while enough are on their way.
    pub fn room(&self, peer: PeerHandle, streaming: bool, now: Instant) -> usize {
        let Some(pace) = self.peers.get(&peer) else {
            return 0;
        };
        if pace.choked || self.is_banned(peer) {
            return 0;
        }
        let target = if streaming {
            pace.target(self.unchoked(), now)
        } else {
            pace.bulk_target(now)
        };
        let room = target.saturating_sub(pace.queued(now));
        // In handfuls, so that a fast peer isn't refilled for every single block.
        if room >= (target / 8).max(1) { room } else { 0 }
    }

    /// Peers that answer requests.
    fn unchoked(&self) -> usize {
        self.peers.values().filter(|p| !p.choked).count()
    }

    /// Notes which of the pieces needed next the peer has, before it is asked for some.
    /// Others leave blocks to it accordingly.
    pub fn look_ahead(
        &mut self,
        peer: PeerHandle,
        focus: &Focus,
        peer_has_piece: impl Fn(ValidPieceIndex) -> bool,
    ) {
        let Some(pace) = self.peers.get_mut(&peer) else {
            return;
        };
        pace.lacks.clear();
        let mut left = LOOK_AHEAD;
        for lane in &focus.lanes {
            let mut from = lane.start;
            while left > 0
                && let Some(index) = self.open.next(from..lane.end)
            {
                from = index + 1;
                left -= 1;
                let piece = self.lengths.validate_piece_index(index);
                if !piece.is_some_and(&peer_has_piece) {
                    pace.lacks.push(index);
                }
            }
        }
    }

    /// Frees everything the peer was asked for. The block it is writing isn't: it must not
    /// come from someone else, and maybe pass the check, before that is done.
    fn release_all(&mut self, peer: PeerHandle) -> bool {
        let Some(pace) = self.peers.get_mut(&peer) else {
            return false;
        };
        let asked = std::mem::take(&mut pace.asked);
        pace.forget_cancelled();
        if let Some(piece) = pace.bulk.take()
            && let Some(started) = self.started.get_mut(&piece)
        {
            started.owner = None;
        }
        for a in &asked {
            self.release(peer, a.piece, a.chunk);
        }
        for f in self.failed.values_mut() {
            if f.owner == Some(peer) {
                f.owner = None;
            }
        }
        !asked.is_empty()
    }

    /// `peer` won't send the block (any more).
    fn release(&mut self, peer: PeerHandle, piece: ValidPieceIndex, chunk: u32) {
        let Some(started) = self.started.get_mut(&piece) else {
            return;
        };
        let Some(block) = started.blocks.get_mut(chunk as usize) else {
            return;
        };
        if block.state == BlockState::Here || !block.peers.contains(&peer) {
            return;
        }
        block.peers.retain(|p| *p != peer);
        if !block.peers.is_empty() {
            return;
        }
        block.state = BlockState::Missing;
        started.free += 1;
        let untouched = started.untouched() && started.owner.is_none();
        self.open.set(piece, true);
        if untouched {
            self.started.remove(&piece);
            self.chunks.requeue(piece);
        }
    }

    /// Whether the block is on disk, verified or not.
    pub fn is_here(&self, piece: ValidPieceIndex, chunk: u32) -> bool {
        self.chunks.get_have_pieces().as_slice()[piece.get_usize()]
            || self
                .started
                .get(&piece)
                .and_then(|s| s.blocks.get(chunk as usize))
                .is_some_and(|b| b.state == BlockState::Here)
    }

    // === ASKING ===

    /// Picks blocks to ask the peer for. It must have been offered [`Self::room`].
    pub fn acquire<H: Fn(ValidPieceIndex) -> bool>(
        &mut self,
        req: &AcquireRequest<'_, H>,
    ) -> Acquired {
        let mut out = Acquired::default();
        let streaming = req.focus.streaming();
        let rivals: Vec<Rival> = if streaming {
            self.peers
                .iter()
                .filter(|(p, pace)| **p != req.peer && !pace.choked && !self.is_banned(**p))
                .filter_map(|(_, pace)| {
                    Some(Rival {
                        eta: pace.eta(req.now)?,
                        rate: pace.rate(req.now)?,
                        lacks: pace.lacks.clone(),
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut max = req.max;
        if max > 0 && !self.failed.is_empty() {
            self.replace_owner(req, &mut out);
        }
        while out.request.len() < max {
            let Some(pace) = self.peers.get(&req.peer) else {
                break;
            };
            let (eta, careful) = (pace.eta(req.now), pace.eta_or_guess(req.now));
            if streaming && self.rescue_for_reader(req, &mut max, &mut out) {
                continue;
            }
            let picked = if streaming {
                self.pick_left_too_long(req)
                    .or_else(|| self.pick_in_lanes(req, careful, &rivals))
            } else {
                None
            };
            let picked = picked.or_else(|| self.pick_elsewhere(req));
            if let Some((piece, chunk)) = picked {
                if !self.claim(req.peer, piece, chunk, req.now, &mut out) {
                    break;
                }
            } else if !self.rescue_any(req, eta, careful, &mut out) {
                break;
            }
        }
        out
    }

    /// The first free block in play order if everybody has been leaving it to someone else.
    fn pick_left_too_long<H: Fn(ValidPieceIndex) -> bool>(
        &mut self,
        req: &AcquireRequest<'_, H>,
    ) -> Option<(ValidPieceIndex, u32)> {
        let first = req.focus.lanes.iter().find_map(|lane| {
            let mut open = std::iter::successors(self.open.next(lane.clone()), |index| {
                self.open.next(index + 1..lane.end)
            });
            open.find_map(|index| {
                let piece = self.lengths.validate_piece_index(index)?;
                let wanted = !self.failed.contains_key(&piece);
                wanted.then_some(piece)
            })
        })?;
        let chunk = match self.started.get(&first) {
            Some(started) => started.nth_free(0)?,
            None => 0,
        };
        match self.front {
            Some((piece, c, since)) if (piece, c) == (first, chunk) => {
                let too_long = req.now.saturating_duration_since(since) > LEFT_LONG_ENOUGH;
                (too_long && (req.peer_has_piece)(first)).then_some((first, chunk))
            }
            _ => {
                self.front = Some((first, chunk, req.now));
                None
            }
        }
    }

    /// The free block in play order that this peer can deliver in time, `eta` seconds from
    /// now: the first one after those that faster peers will have taken care of by then.
    fn pick_in_lanes<H: Fn(ValidPieceIndex) -> bool>(
        &self,
        req: &AcquireRequest<'_, H>,
        eta: f64,
        rivals: &[Rival],
    ) -> Option<(ValidPieceIndex, u32)> {
        // Blocks each of the others can deliver before this one.
        let mut sooner: Vec<(f64, &Rival)> = rivals
            .iter()
            .map(|r| (r.rate * (eta - r.eta) / f64::from(CHUNK_SIZE), r))
            .filter(|(blocks, _)| *blocks > 0.0)
            .collect();
        let mut fallback = None;
        for lane in &req.focus.lanes {
            let mut from = lane.start;
            while let Some(index) = self.open.next(from..lane.end) {
                from = index + 1;
                let Some(piece) = self.lengths.validate_piece_index(index) else {
                    break;
                };
                let has_it = (req.peer_has_piece)(piece);
                if !has_it && sooner.is_empty() {
                    continue;
                }
                let theirs: f64 = sooner
                    .iter()
                    .filter(|(_, r)| !r.lacks.contains(&index))
                    .map(|(blocks, _)| blocks)
                    .sum();
                let started = self.started.get(&piece);
                let free = started
                    .map_or_else(|| self.lengths.chunks_per_piece(piece) as usize, |s| s.free);
                let skip = theirs as usize;
                if has_it {
                    if self.failed.contains_key(&piece) {
                        // Few and urgent: whoever may send them does.
                        if let Some(chunk) = self.free_block_for(req.peer, piece, skip, req.now) {
                            return Some((piece, chunk));
                        }
                    } else {
                        let nth = |n: usize| match started {
                            Some(s) => s.nth_free(n),
                            None => u32::try_from(n).ok(),
                        };
                        if skip < free {
                            return Some((piece, nth(skip)?));
                        }
                        fallback = Some((piece, nth(free.saturating_sub(1))?));
                    }
                }
                // Their time goes into this piece.
                let share = 1.0 - (free as f64 / theirs.max(1.0)).min(1.0);
                // Whoever has none left no longer matters: a peer with nothing to offer looks
                // through the whole film here.
                sooner.retain_mut(|(blocks, r)| {
                    if !r.lacks.contains(&index) {
                        *blocks *= share;
                    }
                    *blocks > 0.0
                });
            }
        }
        fallback
    }

    /// A free block no reader needs: the peer's own piece first, then what others left
    /// behind, then the next queued piece, then a share of another peer's piece.
    fn pick_elsewhere<H: Fn(ValidPieceIndex) -> bool>(
        &mut self,
        req: &AcquireRequest<'_, H>,
    ) -> Option<(ValidPieceIndex, u32)> {
        let own = self.peers.get(&req.peer)?.bulk;
        if let Some(piece) = own
            && let Some(started) = self.started.get(&piece)
            && started.owner == Some(req.peer)
            && started.free > 0
            && let Some(chunk) = self.free_block_for(req.peer, piece, 0, req.now)
        {
            return Some((piece, chunk));
        }
        let can = |piece: ValidPieceIndex| {
            (req.peer_has_piece)(piece)
                && (!self.failed.contains_key(&piece)
                    || self.free_block_for(req.peer, piece, 0, req.now).is_some())
        };
        let selected = self.chunks.get_selected_pieces();
        let left_behind = self
            .started
            .iter()
            .filter(|(p, s)| s.free > 0 && s.owner.is_none() && selected[p.get_usize()] && can(**p))
            .map(|(p, _)| *p)
            .min_by_key(|p| p.get());
        let own = left_behind.or_else(|| {
            self.chunks
                .iter_queued_pieces(req.file_priorities, req.file_infos)
                .find(|p| can(*p))
        });
        if let Some(piece) = own {
            let chunk = self.free_block_for(req.peer, piece, 0, req.now)?;
            let blocks = self.lengths.chunks_per_piece(piece) as usize;
            self.chunks.reserve_needed_piece(piece);
            self.started
                .entry(piece)
                .or_insert_with(|| Started::new(blocks, req.now))
                .owner = Some(req.peer);
            if let Some(pace) = self.peers.get_mut(&req.peer) {
                pace.bulk = Some(piece);
            }
            return Some((piece, chunk));
        }
        let (piece, _) = self
            .started
            .iter()
            .filter(|(p, s)| s.free > 0 && selected[p.get_usize()] && can(**p))
            .max_by_key(|(_, s)| s.free)?;
        Some((*piece, self.free_block_for(req.peer, *piece, 0, req.now)?))
    }

    /// A free block of the piece that the peer may be asked for: the one after `skip` others
    /// or the last one.
    fn free_block_for(
        &self,
        peer: PeerHandle,
        piece: ValidPieceIndex,
        skip: usize,
        now: Instant,
    ) -> Option<u32> {
        let Some(failed) = self.failed.get(&piece) else {
            return match self.started.get(&piece) {
                Some(started) => started.free_blocks().take(skip + 1).last(),
                None => Some(0),
            };
        };
        if !self.may_ask(failed, peer, piece, now) {
            return None;
        }
        let new_owner = failed.from_one() && failed.owner != Some(peer);
        let blocks = self.lengths.chunks_per_piece(piece);
        (0..blocks)
            .filter(|chunk| {
                let block = self
                    .started
                    .get(&piece)
                    .and_then(|s| s.blocks.get(*chunk as usize));
                // A new owner is asked for all blocks in doubt once more.
                let free = block.is_none_or(Block::is_free)
                    || new_owner && !failed.is_confirmed(*chunk as usize);
                free && self.may_send(failed, peer, *chunk, now)
            })
            .take(skip + 1)
            .last()
    }

    /// Whether the peer's copy of a block of a failed piece would tell something new.
    fn may_send(&self, failed: &Failed, peer: PeerHandle, chunk: u32, now: Instant) -> bool {
        failed.from_one()
            || !failed.sent_by(peer, chunk)
            || now.saturating_duration_since(failed.since) > failed.wait + ANYONE_AFTER
    }

    /// Asks the peer for a block a reader needs next that would come later from the peers it
    /// was asked from. It goes before blocks this peer was asked for that can wait: those
    /// are taken back (`max` grows by them) and asked for again behind it.
    fn rescue_for_reader<H: Fn(ValidPieceIndex) -> bool>(
        &mut self,
        req: &AcquireRequest<'_, H>,
        max: &mut usize,
        out: &mut Acquired,
    ) -> bool {
        self.refresh_late(req.focus, req.now);
        let Some(pace) = self.peers.get(&req.peer) else {
            return false;
        };
        let on_the_wire = pace.on_the_wire(req.now);
        // With a speed limit every request is paid for: nothing is asked for again.
        let may_jump = req.max > 1
            && !pace.ignores_cancels
            && pace
                .jumped
                .is_none_or(|j| req.now.saturating_duration_since(j) > JUMP_EVERY);
        let kept = |piece| {
            let rank = req.focus.rank(piece);
            let waits = |(index, a): &(usize, &Asked)| {
                may_jump && *index >= on_the_wire && req.focus.rank(a.piece) > rank
            };
            let queued = pace.asked.iter().enumerate();
            let can_wait: Vec<(ValidPieceIndex, u32)> = queued
                .filter(waits)
                .map(|(_, a)| (a.piece, a.chunk))
                .collect();
            (pace.asked.len() - can_wait.len(), can_wait)
        };
        let most = if req.focus.starving { 3 } else { 2 };
        let found = self
            .rescuable(&self.late, req, most)
            .take(RESCUE_LOOK)
            .find_map(|(at, secs)| {
                let (before, can_wait) = kept(self.late.blocks[at].piece);
                // A peer nothing is known about only gets what is lost otherwise.
                let lost = self.late.blocks[at].copies == 0;
                let guess = || lost.then(|| pace.eta_or_guess(req.now));
                let eta = pace.eta_after(before, req.now).or_else(guess)?;
                (secs > eta * 1.25 + RESCUE_GAIN_SECS).then_some((at, eta, can_wait))
            });
        let Some((at, eta, can_wait)) = found else {
            return false;
        };
        if !can_wait.is_empty() {
            *max += can_wait.len();
            for (piece, chunk) in can_wait {
                self.take_back(req.peer, piece, chunk, req.now, out);
            }
            if let Some(pace) = self.peers.get_mut(&req.peer) {
                pace.jumped = Some(req.now);
            }
        }
        let late = self.late.take_over(at, eta, req.now);
        self.rescue(req, late, out)
    }

    /// Asks the peer for any block that would come later from the peers it was asked from,
    /// when there is nothing else left to ask for.
    fn rescue_any<H: Fn(ValidPieceIndex) -> bool>(
        &mut self,
        req: &AcquireRequest<'_, H>,
        eta: Option<f64>,
        careful: f64,
        out: &mut Acquired,
    ) -> bool {
        self.refresh_all_late(req.now);
        let found = self.rescuable(&self.all_late, req, 2).find(|(at, secs)| {
            // As above.
            let known = eta.is_some() || self.all_late.blocks[*at].copies == 0;
            known && *secs > careful * 2.0 + LAST_BLOCKS_GAIN_SECS
        });
        match found.map(|(at, _)| at) {
            Some(at) => {
                let late = self.all_late.take_over(at, careful, req.now);
                self.rescue(req, late, out)
            }
            None => false,
        }
    }

    /// The late blocks this peer could be asked for, with the seconds until they come.
    fn rescuable<'a, H: Fn(ValidPieceIndex) -> bool>(
        &'a self,
        list: &'a LateList,
        req: &'a AcquireRequest<'_, H>,
        most: usize,
    ) -> impl Iterator<Item = (usize, f64)> + 'a {
        let age = list.age(req.now);
        list.blocks
            .iter()
            .enumerate()
            .filter(move |(_, l)| {
                l.copies < most
                    && (req.peer_has_piece)(l.piece)
                    && self.failed.get(&l.piece).is_none_or(|f| {
                        !f.from_one() && self.may_send(f, req.peer, l.chunk, req.now)
                    })
                    && self
                        .started
                        .get(&l.piece)
                        .and_then(|s| s.blocks.get(l.chunk as usize))
                        .is_some_and(|b| {
                            b.state == BlockState::Missing
                                && !b.peers.is_empty()
                                && !b.peers.contains(&req.peer)
                        })
            })
            .map(move |(at, l)| (at, l.secs - age))
    }

    fn rescue<H: Fn(ValidPieceIndex) -> bool>(
        &mut self,
        req: &AcquireRequest<'_, H>,
        late: Late,
        out: &mut Acquired,
    ) -> bool {
        if !self.claim(req.peer, late.piece, late.chunk, req.now, out) {
            return false;
        }
        out.rescued_from.push(late.slowest);
        if let Some(from) = late.take_from {
            self.take_back(from, late.piece, late.chunk, req.now, out);
        }
        true
    }

    fn refresh_late(&mut self, focus: &Focus, now: Instant) {
        if !self.late.is_old(LATE_LIST_AGE, now) {
            return;
        }
        let urgent = |piece: ValidPieceIndex| focus.urgent.iter().any(|r| r.contains(&piece.get()));
        let mut blocks = self.late_blocks(urgent, now);
        // The piece needed first, and in it the block that would come last.
        blocks.sort_by(|a, b| {
            focus
                .rank(a.piece)
                .cmp(&focus.rank(b.piece))
                .then(b.secs.total_cmp(&a.secs))
                .then(a.chunk.cmp(&b.chunk))
        });
        self.late = LateList {
            made: Some(now),
            blocks,
        };
    }

    fn refresh_all_late(&mut self, now: Instant) {
        if !self.all_late.is_old(ALL_LATE_LIST_AGE, now) {
            return;
        }
        let mut blocks = self.late_blocks(|_| true, now);
        // The others are never asked for twice.
        blocks.retain(|l| l.secs > LAST_BLOCKS_GAIN_SECS);
        blocks.sort_by(|a, b| {
            let first = (a.piece.get(), a.chunk).cmp(&(b.piece.get(), b.chunk));
            b.secs.total_cmp(&a.secs).then(first)
        });
        self.all_late = LateList {
            made: Some(now),
            blocks,
        };
    }

    /// Blocks on their way that are `wanted`, and when they come.
    fn late_blocks(&self, wanted: impl Fn(ValidPieceIndex) -> bool, now: Instant) -> Vec<Late> {
        let mut found: HashMap<(ValidPieceIndex, u32), Late> = HashMap::new();
        for (peer, pace) in &self.peers {
            let on_the_wire = pace.on_the_wire(now);
            for (index, a) in pace.asked.iter().enumerate() {
                if !wanted(a.piece) {
                    continue;
                }
                let expected = pace.expected(index, now);
                let late = found.entry((a.piece, a.chunk)).or_insert(Late {
                    piece: a.piece,
                    chunk: a.chunk,
                    secs: LOST_SECS,
                    copies: 0,
                    take_from: None,
                    slowest: *peer,
                });
                if let Expected::In(secs) = expected {
                    if late.copies == 0 || secs < late.secs {
                        late.secs = secs;
                    }
                    late.copies += 1;
                    if index > on_the_wire && !pace.ignores_cancels && pace.rate(now).is_some() {
                        late.take_from = Some(*peer);
                    }
                }
            }
        }
        found.into_values().collect()
    }

    /// Whether the peer may be asked for blocks of a piece that failed its check.
    fn may_ask(
        &self,
        failed: &Failed,
        peer: PeerHandle,
        piece: ValidPieceIndex,
        now: Instant,
    ) -> bool {
        let waited = now.saturating_duration_since(failed.since);
        if waited < failed.wait {
            return false;
        }
        if !failed.from_one() {
            return true;
        }
        let rate = |p: &PeerHandle| self.peers.get(p).and_then(|p| p.rate(now)).unwrap_or(0.0);
        let new = |p: &PeerHandle| !failed.was_owner(*p);
        match failed.owner {
            Some(owner) if owner == peer => true,
            Some(owner) => {
                let silent = self.is_overdue(owner, piece, now);
                let faster = rate(&peer) > TAKE_OVER * rate(&owner);
                let writing = |s: &Started| s.blocks.iter().any(|b| b.state == BlockState::Landed);
                (new(&peer) && (silent || faster) || silent && waited > failed.wait + ANYONE_AFTER)
                    && !self.started.get(&piece).is_some_and(writing)
            }
            None if waited > failed.wait + ANYONE_AFTER => true,
            None => {
                let mut others = self.peers.iter().filter(|(p, pace)| new(p) && !pace.choked);
                new(&peer)
                    && (waited > failed.wait + RETRY_WAIT
                        || others.all(|(p, _)| rate(p) <= 2.0 * rate(&peer)))
            }
        }
    }

    /// Whether blocks of the piece should have come from the peer long ago. If a jump took
    /// them back, whatever else it was asked for tells whether it is still there.
    fn is_overdue(&self, peer: PeerHandle, piece: ValidPieceIndex, now: Instant) -> bool {
        self.peers.get(&peer).is_none_or(|pace| {
            let of_it = |(index, a): (usize, &Asked)| (a.piece == piece).then_some(index);
            let first = pace.asked.iter().enumerate().find_map(of_it).unwrap_or(0);
            !pace.asked.is_empty() && pace.expected(first, now) == Expected::Lost
        })
    }

    /// The blocks in doubt of a failed piece are all asked from one peer, so none of them is
    /// free and nobody else comes across the piece. If that peer is silent or slow, this one
    /// takes them over.
    fn replace_owner<H: Fn(ValidPieceIndex) -> bool>(
        &mut self,
        req: &AcquireRequest<'_, H>,
        out: &mut Acquired,
    ) -> bool {
        let selected = self.chunks.get_selected_pieces();
        let found = self.failed.iter().find_map(|(piece, f)| {
            let index = piece.get();
            let wanted = selected[piece.get_usize()]
                || req.focus.lanes.iter().any(|lane| lane.contains(&index));
            let started = self.started.get(piece)?;
            (f.owner.is_some_and(|owner| owner != req.peer)
                && started.free == 0
                && wanted
                && (req.peer_has_piece)(*piece)
                && self.may_ask(f, req.peer, *piece, req.now))
            .then_some(())?;
            let missing = |(_, b): &(u32, &Block)| b.state == BlockState::Missing;
            let (chunk, _) = (0u32..).zip(&started.blocks).find(missing)?;
            Some((*piece, chunk))
        });
        let Some((piece, chunk)) = found else {
            return false;
        };
        self.claim(req.peer, piece, chunk, req.now, out)
    }

    /// Notes that the peer is asked for the block.
    fn claim(
        &mut self,
        peer: PeerHandle,
        piece: ValidPieceIndex,
        chunk: u32,
        now: Instant,
        out: &mut Acquired,
    ) -> bool {
        if self
            .failed
            .get(&piece)
            .is_some_and(|f| f.from_one() && f.owner != Some(peer))
        {
            // From here on this peer alone: what others sent of the rest doesn't count.
            self.reset_doubted(piece, now, out);
            if let Some(f) = self.failed.get_mut(&piece) {
                f.owners.extend(f.owner.replace(peer));
            }
        }
        let (Some(info), Some(pace)) = (self.chunk_info(piece, chunk), self.peers.get_mut(&peer))
        else {
            return false;
        };
        let blocks = self.lengths.chunks_per_piece(piece) as usize;
        let chunks = &mut self.chunks;
        let started = self.started.entry(piece).or_insert_with(|| {
            chunks.reserve_needed_piece(piece);
            Started::new(blocks, now)
        });
        let Some(block) = started.blocks.get_mut(chunk as usize) else {
            return false;
        };
        if block.state != BlockState::Missing || block.peers.contains(&peer) {
            return false;
        }
        if block.peers.is_empty() {
            started.free -= 1;
            if started.free == 0 {
                self.open.set(piece, false);
            }
        }
        block.peers.push(peer);
        pace.ask(piece, chunk, now);
        out.request.push(info);
        true
    }

    fn chunk_info(&self, piece: ValidPieceIndex, chunk: u32) -> Option<ChunkInfo> {
        Some(ChunkInfo {
            piece_index: piece,
            chunk_index: chunk,
            absolute_index: self.lengths.default_chunks_per_piece() * piece.get() + chunk,
            size: self.lengths.chunk_size(piece, chunk)?,
            offset: self.lengths.chunk_offset_in_piece(piece, chunk)?,
        })
    }

    /// Cancels the block at `from`.
    fn take_back(
        &mut self,
        from: PeerHandle,
        piece: ValidPieceIndex,
        chunk: u32,
        now: Instant,
        out: &mut Acquired,
    ) {
        let Some(pace) = self.peers.get_mut(&from) else {
            return;
        };
        if !pace.cancel(piece, chunk, now) {
            return;
        }
        self.release(from, piece, chunk);
        if let Some(info) = self.chunk_info(piece, chunk) {
            out.cancel.push((from, info));
        }
    }

    /// Forgets the blocks of a failed piece that aren't confirmed, and all that are on their
    /// way from others.
    fn reset_doubted(&mut self, piece: ValidPieceIndex, now: Instant, out: &mut Acquired) {
        let (Some(started), Some(failed)) = (self.started.get(&piece), self.failed.get(&piece))
        else {
            return;
        };
        let doubted: Vec<u32> = (0u32..)
            .zip(&started.blocks)
            .filter(|(chunk, b)| {
                b.state == BlockState::Missing || !failed.is_confirmed(*chunk as usize)
            })
            .map(|(chunk, _)| chunk)
            .collect();
        for chunk in doubted {
            let Some(block) = self
                .started
                .get_mut(&piece)
                .and_then(|s| s.blocks.get_mut(chunk as usize))
            else {
                continue;
            };
            if block.state == BlockState::Here {
                block.state = BlockState::Missing;
                block.peers.clear();
                if let Some(started) = self.started.get_mut(&piece) {
                    started.free += 1;
                    started.left += 1;
                }
                self.open.set(piece, true);
            } else {
                for peer in block.peers.clone() {
                    self.take_back(peer, piece, chunk, now, out);
                }
            }
        }
    }

    /// A reader moved: takes back what peers can't send soon, and requests for places no
    /// reader is near from as many peers as it takes to fetch what the readers need.
    pub fn refocus(&mut self, focus: &Focus, now: Instant) -> Vec<(PeerHandle, ChunkInfo)> {
        let mut out = Acquired::default();
        if !focus.streaming() {
            return out.cancel;
        }
        let mut fastest: Vec<(f64, PeerHandle)> = self
            .peers
            .iter()
            .filter(|(_, p)| !p.choked && !p.ignores_cancels)
            .map(|(peer, p)| (p.rate(now).unwrap_or(f64::MAX), *peer))
            .collect();
        fastest.sort_by(|a, b| b.0.total_cmp(&a.0));
        let peers = self.unchoked();
        let target = |pace: &Pace| pace.target(peers, now).max(pace.on_the_wire(now));
        for (_, peer) in &fastest {
            let Some(pace) = self.peers.get(peer) else {
                continue;
            };
            let too_much = pace.asked.iter().skip(target(pace));
            let blocks: Vec<_> = too_much.map(|a| (a.piece, a.chunk)).collect();
            for (piece, chunk) in blocks {
                self.take_back(*peer, piece, chunk, now, &mut out);
            }
        }
        let near = &focus.lanes[..focus.near.min(focus.lanes.len())];
        let mut needed: usize = near.iter().map(|lane| self.free_blocks_in(lane)).sum();
        for (_, peer) in fastest {
            if needed == 0 {
                break;
            }
            let Some(pace) = self.peers.get(&peer) else {
                continue;
            };
            needed = needed.saturating_sub(target(pace));
            let elsewhere = pace
                .asked
                .iter()
                .skip(pace.on_the_wire(now))
                .filter(|a| !near.iter().any(|r| r.contains(&a.piece.get())));
            let blocks: Vec<_> = elsewhere.map(|a| (a.piece, a.chunk)).collect();
            for (piece, chunk) in blocks {
                self.take_back(peer, piece, chunk, now, &mut out);
            }
        }
        out.cancel
    }

    /// Blocks of these pieces nobody was asked for.
    fn free_blocks_in(&self, pieces: &Range<u32>) -> usize {
        std::iter::successors(self.open.next(pieces.clone()), |index| {
            self.open.next(index + 1..pieces.end)
        })
        .filter_map(|index| self.lengths.validate_piece_index(index))
        .map(|piece| {
            self.started
                .get(&piece)
                .map_or_else(|| self.lengths.chunks_per_piece(piece) as usize, |s| s.free)
        })
        .sum()
    }

    // === RECEIVING ===

    /// A block arrived from the peer.
    pub fn received(&mut self, peer: PeerHandle, chunk: &ChunkInfo, now: Instant) -> Received {
        let received = self.take_in(peer, chunk, now);
        if received == Received::Useless {
            // It is no longer waited for from this peer.
            self.release(peer, chunk.piece_index, chunk.chunk_index);
        }
        received
    }

    fn take_in(&mut self, peer: PeerHandle, chunk: &ChunkInfo, now: Instant) -> Received {
        let piece = chunk.piece_index;
        let Some(pace) = self.peers.get_mut(&peer) else {
            return Received::NotAsked;
        };
        let mut useless = false;
        if !pace.arrived(piece, chunk.chunk_index, chunk.size, now) {
            // Cancelled too late; which blocks is not kept, only how many.
            if pace.excused == 0 {
                return Received::NotAsked;
            }
            pace.excused -= 1;
            // Whose copy it is matters there.
            useless = self.failed.contains_key(&piece);
        }
        if useless
            || self.is_banned(peer)
            || self.chunks.is_piece_have(piece)
            || self.checking.contains(&piece)
        {
            return Received::Useless;
        }
        if !self.started.contains_key(&piece) {
            if !self.chunks.get_selected_pieces()[piece.get_usize()] {
                return Received::Useless;
            }
            let blocks = self.lengths.chunks_per_piece(piece) as usize;
            self.chunks.reserve_needed_piece(piece);
            self.started.insert(piece, Started::new(blocks, now));
        }
        let Some(started) = self.started.get_mut(&piece) else {
            return Received::Useless;
        };
        let Some(block) = started.blocks.get_mut(chunk.chunk_index as usize) else {
            return Received::Useless;
        };
        if block.state != BlockState::Missing {
            return Received::Useless;
        }
        if block.peers.is_empty() {
            started.free -= 1;
            if started.free == 0 {
                self.open.set(piece, false);
            }
        }
        block.state = BlockState::Landed;
        let mut cancel = std::mem::replace(&mut block.peers, vec![peer]);
        cancel.retain(|p| *p != peer);
        for p in &cancel {
            if let Some(pace) = self.peers.get_mut(p) {
                pace.cancel(piece, chunk.chunk_index, now);
            }
        }
        if let Some(pace) = self.peers.get_mut(&peer) {
            pace.landing = Some((piece, chunk.chunk_index));
        }
        if let Some(failed) = self.failed.get_mut(&piece) {
            failed.replaced.insert(chunk.chunk_index);
        }
        Received::Write { cancel }
    }

    /// The block [`Self::received`] let through is on disk. If it was the last one of its
    /// piece, the piece has to be hashed now, then [`Self::hash_ok`] or
    /// [`Self::hash_failed`] called.
    pub fn written(&mut self, peer: PeerHandle, chunk: &ChunkInfo, now: Instant) -> Option<Filled> {
        if let Some(pace) = self.peers.get_mut(&peer) {
            pace.landing = None;
        }
        let piece = chunk.piece_index;
        if self.is_banned(peer) {
            // Found out in the meantime.
            self.release(peer, piece, chunk.chunk_index);
            return None;
        }
        let started = self.started.get_mut(&piece)?;
        let block = started.blocks.get_mut(chunk.chunk_index as usize)?;
        if block.state != BlockState::Landed || !block.peers.contains(&peer) {
            return None;
        }
        block.state = BlockState::Here;
        started.left -= 1;
        if started.left > 0 {
            return None;
        }
        let started = self.started.remove(&piece)?;
        self.checking.insert(piece);
        if let Some(pace) = started.owner.and_then(|o| self.peers.get_mut(&o))
            && pace.bulk == Some(piece)
        {
            pace.bulk = None;
        }
        Some(Filled {
            took: now.saturating_duration_since(started.since),
            senders: started
                .blocks
                .into_iter()
                .filter_map(|b| b.peers.into_iter().next())
                .collect(),
        })
    }

    /// The piece passed its hash check. Returns the failed tries before it, to compare with.
    pub fn hash_ok(&mut self, piece: ValidPieceIndex) -> Vec<Attempt> {
        self.checking.remove(&piece);
        self.open.set(piece, false);
        self.chunks.mark_piece_downloaded(piece);
        self.failed
            .remove(&piece)
            .map(|f| f.attempts)
            .unwrap_or_default()
    }

    /// The piece failed its hash check. Returns the peer to blame if all of it came from
    /// one address; otherwise blocks are fetched again to find out, see [`Failed`].
    pub fn hash_failed(
        &mut self,
        piece: ValidPieceIndex,
        attempt: Attempt,
        now: Instant,
    ) -> Option<PeerHandle> {
        self.checking.remove(&piece);
        self.open.set(piece, true);
        self.chunks.requeue(piece);
        let first = attempt.senders.first().copied();
        let same = |p: &PeerHandle| attempt.senders.iter().all(|s| ban_key(*s) == ban_key(*p));
        let alone = first.filter(same);
        if alone.is_some() {
            self.failed.remove(&piece);
            return alone;
        }
        let known_bad = attempt.senders.iter().any(|p| self.is_banned(*p));
        let failed = self.failed.entry(piece).or_insert_with(|| Failed {
            attempts: Vec::new(),
            since: now,
            wait: Duration::ZERO,
            hopeless: 0,
            owner: None,
            owners: Vec::new(),
            replaced: HashSet::new(),
        });
        failed.since = now;
        failed.replaced.clear();
        failed.wait = Duration::ZERO;
        failed.owners.extend(failed.owner.take());
        if known_bad {
            // Its blocks are to blame, the others are kept.
            failed.attempts = vec![attempt.clone()];
            let mut out = Acquired::default();
            self.restore(piece, &attempt, now, &mut out);
            return None;
        }
        failed.attempts.push(attempt.clone());
        let keep: Vec<(u32, PeerHandle)> = (0u32..)
            .zip(attempt.senders)
            .filter(|(chunk, _)| failed.is_confirmed(*chunk as usize))
            .collect();
        let blocks = self.lengths.chunks_per_piece(piece) as usize;
        if keep.len() == blocks {
            // Everyone sends the same bad piece.
            failed.attempts.clear();
            failed.owners.clear();
            failed.hopeless += 1;
            failed.wait = Duration::from_secs(1 << failed.hopeless.min(6));
        } else if !keep.is_empty() {
            self.chunks.reserve_needed_piece(piece);
            self.started.insert(piece, Started::new(blocks, now));
            for (chunk, sender) in keep {
                self.keep(piece, chunk, sender);
            }
        }
        None
    }

    /// The piece couldn't be checked, as reading it back failed: it is fetched again.
    pub fn check_aborted(&mut self, piece: ValidPieceIndex) {
        if self.checking.remove(&piece) {
            self.open.set(piece, true);
            self.chunks.requeue(piece);
            if let Some(failed) = self.failed.get_mut(&piece) {
                failed.owner = None;
            }
        }
    }

    // === FILES ===

    /// Update which files are selected for download.
    pub fn update_only_files(
        &mut self,
        file_infos: &FileInfos,
        new_only_files: &HashSet<usize>,
    ) -> anyhow::Result<crate::chunk_tracker::HaveNeededSelected> {
        let res = self.chunks.update_only_files(file_infos, new_only_files);
        // What is on its way or being hashed is not queued.
        for piece in self.started.keys().chain(&self.checking) {
            self.chunks.reserve_needed_piece(*piece);
        }
        res
    }

    /// Update per-file have bytes when a piece completes. Returns remaining bytes for the file.
    pub fn update_file_have_on_piece_completed(
        &mut self,
        piece_id: ValidPieceIndex,
        file_id: usize,
        file_info: &FileInfo,
    ) -> u64 {
        self.chunks
            .update_file_have_on_piece_completed(piece_id, file_id, file_info)
    }

    /// Flush the have pieces bitfield to disk.
    pub fn flush_have_pieces(&mut self, flush_async: bool) -> anyhow::Result<()> {
        self.chunks.get_have_pieces_mut().flush(flush_async)
    }
}

#[cfg(test)]
#[path = "piece_tracker_tests.rs"]
mod tests;
