//! PHOENIX PATCH: the block scheduler against simulated swarms, in virtual time.

use super::*;
use crate::{bitv::BitV as _, type_aliases::BF};
use std::{
    collections::{BTreeMap, VecDeque},
    net::{IpAddr, Ipv4Addr},
};

const KIB: f64 = 1024.0;
const MIB: u64 = 1024 * 1024;

fn addr(id: usize) -> PeerHandle {
    let id = u8::try_from(id + 1).unwrap();
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, id)), 6881)
}

fn bits(pieces: u32, on: impl Fn(u32) -> bool) -> BF {
    let bytes = pieces.div_ceil(8) as usize;
    let mut bf = BF::from_boxed_slice(vec![0u8; bytes].into_boxed_slice());
    for i in 0..pieces {
        bf.set(i as usize, on(i));
    }
    bf
}

fn one_file(lengths: &Lengths) -> FileInfos {
    vec![FileInfo {
        relative_filename: "film.mkv".into(),
        offset_in_torrent: 0,
        len: lengths.total_length(),
        piece_range: 0..lengths.total_pieces(),
        attrs: Default::default(),
    }]
}

fn tracker(size: u64, piece: u64, files: Option<FileInfos>) -> (PieceTracker, FileInfos) {
    let lengths = Lengths::new(size, u32::try_from(piece).unwrap()).unwrap();
    let files = files.unwrap_or_else(|| one_file(&lengths));
    let pieces = lengths.total_pieces();
    let chunks = ChunkTracker::new(
        bits(pieces, |_| false).into_dyn(),
        bits(pieces, |_| true),
        lengths,
        &files,
    )
    .unwrap();
    (PieceTracker::new(chunks), files)
}

/// What a simulated peer is like.
#[derive(Clone, Copy)]
struct Habits {
    /// KiB/s.
    rate: f64,
    /// Seconds one way.
    delay: f64,
    silent_after: u64,
    /// Serves for the first number of seconds, chokes for the second, over and over.
    chokes: Option<(f64, f64)>,
    every_nth: u32,
    corrupt_every: u64,
    /// How much the time for a block varies: 0 = not at all.
    jitter: f64,
}

fn good(rate: f64) -> Habits {
    Habits {
        rate,
        delay: 0.04,
        silent_after: u64::MAX,
        chokes: None,
        every_nth: 1,
        corrupt_every: u64::MAX,
        jitter: 0.0,
    }
}

/// Repeatable random numbers in 0..1.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// A swarm as found in the wild: many slow peers, few fast ones, all distances, uneven.
fn wild(n: usize, seed: u64) -> Vec<Habits> {
    let mut d = Dice(seed * 7919 + 1);
    (0..n)
        .map(|_| Habits {
            rate: (20.0 / (1.0 - d.roll()).powf(1.1)).min(6000.0),
            delay: 0.01 + 0.14 * d.roll() * d.roll(),
            chokes: (d.roll() < 0.3).then(|| (3.0 + 20.0 * d.roll(), 5.0 + 20.0 * d.roll())),
            silent_after: if d.roll() < 0.05 { 60 } else { u64::MAX },
            jitter: 1.5,
            ..good(0.0)
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
enum Event {
    /// Requests and cancels reach the peer.
    Asked(usize, u32, u32),
    Cancelled(usize, u32, u32),
    /// The peer's link is free for the next block.
    Next(usize),
    Arrives(usize, u32, u32, bool),
    Choke(usize, bool),
    /// We look whether there is something to ask the peer for.
    Look(usize),
}

struct SimPeer {
    habits: Habits,
    queue: VecDeque<(u32, u32)>,
    busy: bool,
    choking: bool,
    sent: u64,
}

/// A swarm, a reader and the scheduler between them.
struct Sim {
    t0: Instant,
    now: f64,
    seq: u64,
    events: BTreeMap<(u64, u64), Event>,
    peers: Vec<SimPeer>,
    tracker: PieceTracker,
    files: FileInfos,
    priorities: FilePriorities,
    lengths: Lengths,
    /// Where the reader is, in bytes; `None` while nothing streams.
    reader: Option<u64>,
    /// Bytes per second the reader takes once it has them; it reads this far ahead.
    video: f64,
    waiting_since: Option<f64>,
    /// Seconds of video read ahead of what is on screen.
    buffered: f64,
    /// Second, peer, piece of every block that was of use.
    landed: Vec<(f64, usize, u32)>,
    bad: HashMap<u32, Vec<bool>>,
    sent_blocks: u64,
    taken_blocks: u64,
    banned: Vec<usize>,
    dice: Dice,
    done_at: BTreeMap<u32, f64>,
}

impl Sim {
    fn new(size: u64, piece: u64, video_kib: f64, peers: &[Habits]) -> Self {
        Self::with_files(size, piece, video_kib, peers, None)
    }

    fn with_files(
        size: u64,
        piece: u64,
        video_kib: f64,
        peers: &[Habits],
        files: Option<FileInfos>,
    ) -> Self {
        let (mut tracker, files) = tracker(size, piece, files);
        let lengths = tracker.lengths;
        for i in 0..peers.len() {
            tracker.add_peer(addr(i), 500);
        }
        let mut sim = Self {
            t0: Instant::now(),
            now: 0.0,
            seq: 0,
            events: BTreeMap::new(),
            peers: peers
                .iter()
                .map(|h| SimPeer {
                    habits: *h,
                    queue: VecDeque::new(),
                    busy: false,
                    choking: true,
                    sent: 0,
                })
                .collect(),
            tracker,
            priorities: (0..files.len()).collect(),
            files,
            lengths,
            reader: None,
            video: video_kib * KIB,
            waiting_since: None,
            buffered: 0.0,
            landed: Vec::new(),
            bad: HashMap::new(),
            sent_blocks: 0,
            taken_blocks: 0,
            banned: Vec::new(),
            dice: Dice(4711),
            done_at: BTreeMap::new(),
        };
        for i in 0..peers.len() {
            sim.at(peers[i].delay, Event::Choke(i, false));
        }
        sim
    }

    fn at(&mut self, secs: f64, event: Event) {
        self.seq += 1;
        let micros = ((self.now + secs) * 1e6) as u64;
        self.events.insert((micros, self.seq), event);
    }

    fn clock(&self) -> Instant {
        self.t0 + Duration::from_secs_f64(self.now)
    }

    fn have(&self, piece: u32) -> bool {
        let piece = self.lengths.validate_piece_index(piece).unwrap();
        self.tracker.chunks.is_piece_have(piece)
    }

    fn focus(&self) -> Focus {
        let Some(pos) = self.reader else {
            return Focus::default();
        };
        let pl = u64::from(self.lengths.default_piece_length());
        let last = self.lengths.total_pieces();
        let piece = |byte: u64| u32::try_from(byte / pl).unwrap().min(last);
        let ahead = |secs: f64, least: u32| {
            (piece(pos + (self.video * secs) as u64) + 1)
                .max(piece(pos) + least)
                .min(last)
        };
        let window = ahead(45.0, 4);
        Focus {
            urgent: if self.buffered < 20.0 {
                vec![piece(pos)..ahead(10.0, 2)]
            } else {
                Vec::new()
            },
            lanes: vec![piece(pos)..window, window..last, 0..piece(pos)],
            near: 1,
            starving: self.waiting_since.is_some_and(|w| self.now - w > 1.0),
        }
    }

    fn cancel(&mut self, cancels: Vec<(PeerHandle, ChunkInfo)>) {
        for (peer, c) in cancels {
            let i = (0..self.peers.len()).find(|i| addr(*i) == peer).unwrap();
            let delay = self.peers[i].habits.delay;
            self.at(
                delay,
                Event::Cancelled(i, c.piece_index.get(), c.chunk_index),
            );
            self.at(0.0, Event::Look(i));
        }
    }

    fn look(&mut self, i: usize) {
        let focus = self.focus();
        let now = self.clock();
        let nth = self.peers[i].habits.every_nth;
        let has = |p: ValidPieceIndex| (p.get() + i as u32).is_multiple_of(nth);
        self.tracker.look_ahead(addr(i), &focus, has);
        let max = self.tracker.room(addr(i), self.reader.is_some(), now);
        if max == 0 {
            return;
        }
        let got = self.tracker.acquire(&AcquireRequest {
            peer: addr(i),
            now,
            max,
            focus: &focus,
            file_priorities: &self.priorities,
            file_infos: &self.files,
            peer_has_piece: has,
        });
        let delay = self.peers[i].habits.delay;
        self.cancel(got.cancel);
        for c in &got.request {
            self.at(delay, Event::Asked(i, c.piece_index.get(), c.chunk_index));
        }
    }

    fn send_next(&mut self, i: usize) {
        let peer = &mut self.peers[i];
        if peer.choking {
            peer.busy = false;
            return;
        }
        let Some((piece, chunk)) = peer.queue.pop_front() else {
            peer.busy = false;
            return;
        };
        peer.busy = true;
        if peer.sent >= peer.habits.silent_after {
            return;
        }
        peer.sent += 1;
        // Mostly a bit quicker than on average, now and then much slower.
        let uneven = 1.0 + peer.habits.jitter * (self.dice.roll().powi(3) * 4.0 - 1.0) / 2.0;
        let secs = 16.0 / peer.habits.rate * uneven.max(0.1);
        let ok = !peer.sent.is_multiple_of(peer.habits.corrupt_every);
        let delay = peer.habits.delay;
        self.sent_blocks += 1;
        self.at(secs + delay, Event::Arrives(i, piece, chunk, ok));
        self.at(secs, Event::Next(i));
    }

    fn arrives(&mut self, i: usize, piece: u32, chunk: u32, ok: bool) {
        if self.banned.contains(&i) {
            return;
        }
        let index = self.lengths.validate_piece_index(piece).unwrap();
        let info = self.tracker.chunk_info(index, chunk).unwrap();
        let now = self.clock();
        match self.tracker.received(addr(i), &info, now) {
            Received::Write { cancel } => {
                self.taken_blocks += 1;
                self.landed.push((self.now, i, piece));
                let blocks = self.lengths.chunks_per_piece(index) as usize;
                self.bad.entry(piece).or_insert_with(|| vec![false; blocks])[chunk as usize] = !ok;
                self.cancel(cancel.into_iter().map(|p| (p, info)).collect());
                if let Some(filled) = self.tracker.written(addr(i), &info, now) {
                    self.check(index, filled);
                }
            }
            Received::Useless => {}
            Received::NotAsked => panic!("peer {i} sent a block it wasn't asked for"),
        }
        self.look(i);
    }

    fn check(&mut self, piece: ValidPieceIndex, filled: Filled) {
        let bad = self.bad.remove(&piece.get()).unwrap();
        let prints: Vec<u64> = bad.iter().map(|b| u64::from(*b)).collect();
        assert_eq!(filled.senders.len(), bad.len());
        let mut guilty = Vec::new();
        if bad.contains(&true) {
            let attempt = Attempt {
                senders: filled.senders,
                prints,
            };
            guilty.extend(self.tracker.hash_failed(piece, attempt, self.clock()));
        } else {
            for a in self.tracker.hash_ok(piece) {
                for (sender, print) in a.senders.iter().zip(&a.prints) {
                    if *print != 0 {
                        guilty.push(*sender);
                    }
                }
            }
            self.done_at.insert(piece.get(), self.now);
        }
        for peer in guilty {
            let i = (0..self.peers.len()).find(|i| addr(*i) == peer).unwrap();
            if !self.banned.contains(&i) {
                self.banned.push(i);
                let cancels = self.tracker.ban(peer, self.clock());
                self.cancel(cancels);
            }
        }
    }

    /// Opens or moves the reader.
    fn seek(&mut self, to: u64) {
        self.reader = Some(to);
        self.waiting_since = Some(self.now);
        self.buffered = 0.0;
        let focus = self.focus();
        let cancels = self.tracker.refocus(&focus, self.clock());
        self.cancel(cancels);
        for i in 0..self.peers.len() {
            self.look(i);
        }
    }

    /// Runs until `until` says so or `limit` seconds have passed; returns the seconds.
    fn run(&mut self, limit: f64, until: impl Fn(&Self) -> bool) -> f64 {
        let start = self.now;
        let mut idle_look = self.now;
        while self.now - start < limit && !until(self) {
            if self.now >= idle_look {
                idle_look = self.now + 0.25;
                for i in 0..self.peers.len() {
                    self.look(i);
                }
            }
            let next = self.events.first_key_value().map(|(k, _)| k.0 as f64 / 1e6);
            if next.is_none_or(|n| n > idle_look) {
                self.now = idle_look;
                continue;
            }
            let ((at, _), event) = self.events.pop_first().unwrap();
            self.now = self.now.max(at as f64 / 1e6);
            match event {
                Event::Asked(i, piece, chunk) => {
                    if !self.peers[i].choking {
                        self.peers[i].queue.push_back((piece, chunk));
                        if !self.peers[i].busy {
                            self.send_next(i);
                        }
                    }
                }
                Event::Cancelled(i, piece, chunk) => {
                    self.peers[i].queue.retain(|q| *q != (piece, chunk));
                }
                Event::Next(i) => self.send_next(i),
                Event::Arrives(i, piece, chunk, ok) => self.arrives(i, piece, chunk, ok),
                Event::Look(i) => self.look(i),
                Event::Choke(i, choked) => self.choke(i, choked),
            }
        }
        self.now - start
    }

    fn choke(&mut self, i: usize, choked: bool) {
        self.peers[i].choking = choked;
        if choked {
            self.peers[i].queue.clear();
        }
        if let Some((serve, pause)) = self.peers[i].habits.chokes {
            let after = if choked { pause } else { serve };
            self.at(after, Event::Choke(i, !choked));
        }
        if self.tracker.set_choked(addr(i), choked) {
            for i in 0..self.peers.len() {
                self.look(i);
            }
        }
        self.look(i);
    }

    /// Whether `secs` of video after `pos` are here.
    fn ready(&self, pos: u64, secs: f64) -> bool {
        let pl = u64::from(self.lengths.default_piece_length());
        let end = (pos + (self.video * secs) as u64).min(self.lengths.total_length() - 1);
        (pos / pl..=end / pl).all(|p| self.have(p as u32))
    }

    /// Plays from `pos` for `secs` seconds, reading up to 60 s ahead: returns the seconds
    /// it took to start and how long it stalled.
    fn play(&mut self, pos: u64, secs: f64) -> (f64, f64) {
        self.seek(pos);
        let start = self.run(60.0, |s| s.ready(pos, 2.0));
        let began = self.now;
        let (mut stalled, mut played) = (0.0, 0.0);
        while played < secs && self.now - began < secs + 60.0 {
            let before = self.now;
            self.run(0.1, |_| false);
            let step = self.now - before;
            let at = pos + (played * self.video) as u64;
            if self.ready(at, 0.1) {
                played += step;
            } else {
                stalled += step;
            }
            // The player's buffer moves the read position along.
            let pl = u64::from(self.lengths.default_piece_length());
            let limit = (at + (60.0 * self.video) as u64).min(self.lengths.total_length() - 1);
            let mut read = self.reader.unwrap();
            while read < limit && self.have((read / pl) as u32) {
                read = ((read / pl + 1) * pl).min(limit);
            }
            if self.reader != Some(read) {
                self.waiting_since = Some(self.now);
            }
            self.reader = Some(read);
            self.buffered = read.saturating_sub(at) as f64 / self.video;
            if read == limit {
                self.waiting_since = None;
            }
        }
        (start, stalled)
    }

    fn wasted(&self) -> f64 {
        1.0 - self.taken_blocks as f64 / self.sent_blocks.max(1) as f64
    }

    fn total_rate(&self) -> f64 {
        self.peers.iter().map(|p| p.habits.rate * KIB).sum()
    }

    /// Seconds the whole swarm needs for what has to be here before `secs` of video play.
    fn ideal(&self, pos: u64, secs: f64) -> f64 {
        let pl = u64::from(self.lengths.default_piece_length());
        let end = pos + (self.video * secs) as u64;
        ((end / pl - pos / pl + 1) * pl) as f64 / self.total_rate()
    }
}

fn many(n: usize, h: Habits) -> Vec<Habits> {
    vec![h; n]
}

fn mixed() -> Vec<Habits> {
    [
        many(8, good(150.0)),
        many(8, good(400.0)),
        many(4, good(1500.0)),
    ]
    .concat()
}

fn scenes() -> Vec<(&'static str, u64, u64, f64, Vec<Habits>)> {
    let far = |rate| Habits {
        delay: 0.15,
        ..good(rate)
    };
    let silent = Habits {
        silent_after: 40,
        ..good(800.0)
    };
    let choking = Habits {
        chokes: Some((4.0, 8.0)),
        ..good(800.0)
    };
    let third = Habits {
        every_nth: 3,
        ..good(500.0)
    };
    vec![
        ("mixed", 1024, 4, 900.0, mixed()),
        ("equal", 1024, 4, 900.0, many(20, good(500.0))),
        ("4k", 4096, 16, 5000.0, mixed()),
        (
            "slow",
            1024,
            2,
            700.0,
            [
                many(6, good(60.0)),
                many(3, good(150.0)),
                many(1, good(300.0)),
            ]
            .concat(),
        ),
        ("far", 1024, 4, 900.0, many(3, far(4000.0))),
        (
            "seedbox",
            2048,
            4,
            1500.0,
            [many(15, good(50.0)), many(1, good(15000.0))].concat(),
        ),
        (
            "flaky",
            1024,
            4,
            900.0,
            [
                many(5, silent),
                many(5, choking),
                many(6, good(400.0)),
                many(2, good(1500.0)),
            ]
            .concat(),
        ),
        ("wild20", 2048, 4, 900.0, wild(20, 3)),
        ("wild60", 2048, 4, 900.0, wild(60, 1)),
        ("wild60b", 4096, 8, 3000.0, wild(60, 2)),
        ("wild120", 8192, 8, 5000.0, wild(120, 5)),
        (
            "partial",
            1024,
            4,
            900.0,
            [many(12, third), many(6, good(300.0))].concat(),
        ),
    ]
}

#[test]
#[ignore = "prints a table to tune with"]
fn sim_table() {
    println!(
        "{:<9} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>6}",
        "swarm", "ideal", "start", "stall", "ideal", "seek", "stall", "waste"
    );
    let only = std::env::var("SIM").unwrap_or_default();
    let chosen = scenes()
        .into_iter()
        .filter(|s| only.is_empty() || s.0 == only);
    let running: Vec<_> = chosen
        .map(|scene| std::thread::spawn(move || sim_row(scene)))
        .collect();
    for row in running {
        println!("{}", row.join().unwrap());
    }
}

fn sim_row((name, size, piece, video, peers): (&str, u64, u64, f64, Vec<Habits>)) -> String {
    let mut sim = Sim::new(size * MIB, piece * MIB, video, &peers);
    let ideal = sim.ideal(0, 2.0);
    let (start, stall) = sim.play(0, 20.0);
    if std::env::var("SIM").is_ok() {
        let blocks = sim.lengths.default_chunks_per_piece() as usize;
        let first: Vec<_> = sim.landed.iter().filter(|l| l.2 == 0).collect();
        for part in [1, 25, 50, 75, 90, 95, 98, 99, 100] {
            let (at, peer, _) = first[(blocks * part / 100).max(1) - 1];
            let h = sim.peers[*peer].habits;
            println!(
                "  {part:>3}% at {at:.2} s from peer {peer} ({:.0} KiB/s, {:.0} ms)",
                h.rate,
                h.delay * 1e3
            );
        }
    }
    let pos = size * MIB / 2 + 12345;
    let ideal2 = sim.ideal(pos, 2.0);
    let (seek, stall2) = sim.play(pos, 20.0);
    format!(
        "{name:<9} {ideal:>7.2} {start:>7.2} {stall:>7.2} {ideal2:>7.2} {seek:>7.2} {stall2:>7.2} {:>5.1}%",
        sim.wasted() * 100.0
    )
}

impl PieceTracker {
    /// Everything the scheduler keeps about blocks agrees with itself.
    fn assert_consistent(&self) {
        let mut asked = 0;
        for (peer, pace) in &self.peers {
            for a in &pace.asked {
                let block = &self.started[&a.piece].blocks[a.chunk as usize];
                assert_eq!(block.state, BlockState::Missing, "{a:?} is not missing");
                assert!(block.peers.contains(peer), "{a:?} isn't known as asked");
                asked += 1;
            }
        }
        let mut known = 0;
        for info in self.lengths.iter_piece_infos() {
            let piece = info.piece_index;
            let have = self.chunks.is_piece_have(piece);
            let open = self.open.next(piece.get()..piece.get() + 1).is_some();
            let Some(s) = self.started.get(&piece) else {
                let busy = have || self.checking.contains(&piece);
                assert_eq!(open, !busy, "piece {piece}");
                continue;
            };
            assert!(!have && !self.checking.contains(&piece));
            assert_eq!(s.free, s.blocks.iter().filter(|b| b.is_free()).count());
            let here = s.blocks.iter().filter(|b| b.state == BlockState::Here);
            assert_eq!(s.left, s.blocks.len() - here.count());
            assert_eq!(open, s.free > 0, "piece {piece}");
            let missing = s.blocks.iter().filter(|b| b.state == BlockState::Missing);
            known += missing.map(|b| b.peers.len()).sum::<usize>();
        }
        assert_eq!(asked, known, "requests and blocks disagree");
    }
}

impl Sim {
    fn finished(&self) -> bool {
        self.tracker.chunks.is_finished()
    }

    /// Runs until everything is here and returns the seconds.
    fn download(&mut self, limit: f64) -> f64 {
        for i in 0..self.peers.len() {
            self.look(i);
        }
        let took = self.run(limit, Self::finished);
        self.tracker.assert_consistent();
        assert!(self.finished(), "not finished after {limit} s");
        took
    }
}

/// Starting and seeking come close to what the swarm can deliver at all.
#[test]
fn start_and_seek_take_little_longer_than_the_swarm_needs() {
    let running: Vec<_> = scenes()
        .into_iter()
        .map(|(name, size, piece, video, peers)| {
            std::thread::spawn(move || {
                let mut sim = Sim::new(size * MIB, piece * MIB, video, &peers);
                for pos in [0, size * MIB / 2 + 12345] {
                    let ideal = sim.ideal(pos, 2.0);
                    let (start, stalled) = sim.play(pos, 10.0);
                    sim.tracker.assert_consistent();
                    // Round trips, unknown speeds and chokes cost something.
                    let most = ideal * 2.0 + 1.0;
                    assert!(start < most, "{name}: {start:.2} s, at best {ideal:.2} s");
                    // The swarm of 20 is barely as fast as the video.
                    if name != "wild20" {
                        assert!(stalled < 0.2, "{name}: stalled for {stalled:.1} s");
                    }
                    assert!(sim.wasted() < 0.15, "{name}: {:.2} wasted", sim.wasted());
                }
            })
        })
        .collect();
    for r in running {
        r.join().unwrap();
    }
}

/// While nothing streams, all peers are busy until the end.
#[test]
fn a_background_download_uses_the_whole_swarm() {
    for (name, size, peers) in [
        ("mixed", 256, mixed()),
        ("equal", 64, many(10, good(500.0))),
    ] {
        let mut sim = Sim::new(size * MIB, 4 * MIB, 900.0, &peers);
        let ideal = (size * MIB) as f64 / sim.total_rate();
        let took = sim.download(600.0);
        println!(
            "{name}: {took:.1} s, at best {ideal:.1} s, {:.3} wasted",
            sim.wasted()
        );
        assert!(
            took < ideal * 1.05 + 3.0,
            "{name}: {took:.1} s, at best {ideal:.1} s"
        );
        // Only the last blocks are asked from two peers.
        let twice = (sim.sent_blocks - sim.taken_blocks) * 16 / 1024;
        assert!(twice < 6, "{name}: {twice} MiB came twice");
    }
}

/// After the last block of the film, what lies before the start point is fetched too.
#[test]
fn a_stream_from_the_middle_ends_with_the_whole_file() {
    let mut sim = Sim::new(128 * MIB, 2 * MIB, 300.0, &mixed());
    sim.play(100 * MIB, 5.0);
    let first_behind = sim
        .done_at
        .range(..40)
        .map(|(_, at)| *at)
        .fold(f64::MAX, f64::min);
    let last_ahead = sim
        .done_at
        .range(50..)
        .map(|(_, at)| *at)
        .fold(0.0, f64::max);
    assert!(sim.have(63), "the end isn't here");
    assert!(
        first_behind > last_ahead * 0.8,
        "{first_behind} {last_ahead}"
    );
    sim.download(120.0);
}

/// Dragging the seek bar leaves nothing behind and the last place wins.
#[test]
fn a_storm_of_seeks_loses_nothing() {
    let mut sim = Sim::new(512 * MIB, 4 * MIB, 900.0, &mixed());
    let mut dice = Dice(99);
    for _ in 0..60 {
        let to = (dice.roll() * 500.0 * MIB as f64) as u64;
        sim.seek(to);
        sim.run(0.12, |_| false);
        sim.tracker.assert_consistent();
    }
    let to = 200 * MIB + 5;
    sim.seek(to);
    let took = sim.run(20.0, |s| s.ready(to, 2.0));
    assert!(took < 1.5, "{took:.2} s after the last seek");
    sim.reader = None;
    sim.download(200.0);
}

/// Peers that send broken blocks are found and dropped, nobody else is, and playback goes on.
#[test]
fn peers_that_send_bad_blocks_are_found() {
    for bad in [vec![17], vec![3, 17], vec![0, 9, 18, 19]] {
        let mut peers = mixed();
        for i in &bad {
            peers[*i].corrupt_every = 50;
        }
        let mut sim = Sim::new(256 * MIB, 4 * MIB, 900.0, &peers);
        let (start, stalled) = sim.play(0, 20.0);
        println!("{bad:?}: started after {start:.2} s, stalled {stalled:.2} s");
        assert!(start + stalled < 6.0, "{start:.2} + {stalled:.2} s");
        sim.reader = None;
        sim.download(300.0);
        assert!(
            sim.banned.iter().all(|i| bad.contains(i)),
            "{:?}",
            sim.banned
        );
        // The fast ones sent enough bad blocks to be found out.
        assert!(sim.banned.contains(bad.last().unwrap()), "{:?}", sim.banned);
    }
}

fn whole(
    tracker: &mut PieceTracker,
    piece: u32,
    by: impl Fn(u32) -> usize,
    now: Instant,
) -> Filled {
    let piece = tracker.lengths.validate_piece_index(piece).unwrap();
    let mut filled = None;
    for chunk in 0..tracker.lengths.chunks_per_piece(piece) {
        let kept = tracker
            .started
            .get(&piece)
            .is_some_and(|s| s.blocks[chunk as usize].state == BlockState::Here);
        if kept {
            continue;
        }
        let mut out = Acquired::default();
        assert!(tracker.claim(addr(by(chunk)), piece, chunk, now, &mut out));
        let info = out.request[0];
        let got = tracker.received(addr(by(chunk)), &info, now);
        assert!(matches!(got, Received::Write { .. }));
        filled = tracker.written(addr(by(chunk)), &info, now);
        if filled.is_some() {
            break;
        }
    }
    filled.unwrap()
}

/// The torrent itself is bad: everyone sends the same, nobody is blamed, and the piece isn't
/// downloaded over and over without a pause.
#[test]
fn a_piece_that_is_bad_everywhere_blames_nobody() {
    let (mut t, _) = tracker(8 * MIB, MIB, None);
    let start = Instant::now();
    for i in 0..4 {
        t.add_peer(addr(i), 100);
        t.set_choked(addr(i), false);
    }
    let index = t.lengths.validate_piece_index(3).unwrap();
    let same = |f: Filled| Attempt {
        prints: vec![7; f.senders.len()],
        senders: f.senders,
    };
    let mut now = start;
    for round in 1..4u64 {
        let first = whole(&mut t, 3, |c| c as usize % 2, now);
        assert_eq!(t.hash_failed(index, same(first), now), None);
        // The second copies come from others at once.
        assert!(t.free_block_for(addr(2), index, 0, now).is_some());
        assert_eq!(t.free_block_for(addr(0), index, 0, now), Some(1));
        let second = whole(&mut t, 3, |c| 1 - c as usize % 2, now);
        assert_eq!(t.hash_failed(index, same(second), now), None);
        t.assert_consistent();
        let wait = Duration::from_secs(1 << round);
        let soon = now + wait - Duration::from_millis(10);
        assert_eq!(
            t.free_block_for(addr(2), index, 0, soon),
            None,
            "round {round}"
        );
        now += wait;
        assert!(t.free_block_for(addr(2), index, 0, now).is_some());
    }
}

/// Only blocks that differ between two copies are fetched a third time, from one peer, and
/// the good piece tells who sent the bad one.
#[test]
fn only_blocks_in_doubt_are_fetched_a_third_time() {
    let (mut t, _) = tracker(8 * MIB, MIB, None);
    let now = Instant::now();
    for i in 0..4 {
        t.add_peer(addr(i), 100);
        t.set_choked(addr(i), false);
    }
    let index = t.lengths.validate_piece_index(3).unwrap();
    let attempt = |f: Filled, bad: &[u32]| Attempt {
        prints: (0..f.senders.len() as u32)
            .map(|c| if bad.contains(&c) { 666 } else { u64::from(c) })
            .collect(),
        senders: f.senders,
    };
    let first = whole(&mut t, 3, |c| c as usize % 2, now);
    t.hash_failed(index, attempt(first, &[6]), now);
    let second = whole(&mut t, 3, |c| 1 - c as usize % 2, now);
    t.hash_failed(index, attempt(second, &[9]), now);
    t.assert_consistent();
    assert_eq!(t.started[&index].left, 2);
    assert_eq!(t.free_block_for(addr(3), index, 0, now), Some(6));
    assert_eq!(t.free_block_for(addr(3), index, 1, now), Some(9));
    let third = whole(&mut t, 3, |_| 3, now);
    assert_eq!(third.senders.iter().filter(|s| **s == addr(3)).count(), 2);
    assert_eq!(t.hash_ok(index).len(), 2);
    t.assert_consistent();
}

/// Pausing gives back what isn't finished.
#[test]
fn pausing_queues_unfinished_pieces_again() {
    let mut sim = Sim::new(64 * MIB, 2 * MIB, 900.0, &mixed());
    sim.seek(0);
    sim.run(0.8, |_| false);
    assert!(!sim.tracker.started.is_empty());
    let Sim { tracker, .. } = sim;
    let have = |c: &ChunkTracker| {
        (0..32)
            .filter(|p| c.get_have_pieces().as_slice()[*p])
            .count()
    };
    let before = have(tracker.chunks());
    let chunks = tracker.into_chunks();
    assert!(before > 0 && have(&chunks) == before);
    let files = one_file(chunks.get_lengths());
    assert_eq!(
        chunks.iter_queued_pieces(&vec![0], &files).count(),
        32 - before
    );
}

/// A peer that sends cancelled blocks nonetheless is planned with, one that stops isn't
/// mistaken for one.
#[test]
fn ignored_cancels_are_noticed() {
    let lengths = Lengths::new(64 * MIB, MIB as u32).unwrap();
    let piece = lengths.validate_piece_index(0).unwrap();
    for ignores in [true, false] {
        let mut now = Instant::now();
        let mut pace = Pace::new(100, 1);
        for chunk in 0..20 {
            pace.ask(piece, chunk, now);
        }
        for chunk in 0..5 {
            now += Duration::from_millis(100);
            assert!(pace.arrived(piece, chunk, CHUNK_SIZE, now));
        }
        for chunk in 5..20 {
            assert!(pace.cancel(piece, chunk, now));
        }
        pace.ask(piece, 30, now);
        let hoped = pace.eta(now).unwrap();
        now += Duration::from_millis(200);
        if ignores {
            assert!(!pace.arrived(piece, 5, CHUNK_SIZE, now));
            assert!(pace.ignores_cancels);
            assert_eq!(pace.queued(), 1 + 14);
            assert!(pace.eta(now).unwrap() > 5.0 * hoped);
        } else {
            assert!(pace.arrived(piece, 30, CHUNK_SIZE, now));
            assert!(!pace.ignores_cancels);
            assert_eq!(pace.queued(), 0);
        }
    }
}

/// Peers come and go: their blocks stay, what they were asked for goes to others.
#[test]
fn leaving_peers_leave_no_holes() {
    let mut sim = Sim::new(128 * MIB, 4 * MIB, 900.0, &mixed());
    sim.seek(0);
    sim.run(1.0, |_| false);
    let landed = sim.landed.len();
    for i in 0..10 {
        // Connections are numbered from 1.
        assert!(!sim.tracker.peer_gone(addr(i), 9999), "not this connection");
        sim.tracker.peer_gone(addr(i), i as u64 + 1);
        sim.peers[i].choking = true;
        sim.peers[i].queue.clear();
        sim.events.retain(|_, e| {
            !matches!(e, Event::Asked(p, ..) | Event::Arrives(p, ..) | Event::Choke(p, _) if *p == i)
        });
        sim.tracker.assert_consistent();
    }
    assert!(landed > 0);
    sim.download(200.0);
}

/// Nothing is fetched of a file nobody selected, unless a stream wants it.
#[test]
fn files_not_selected_stay_out() {
    let file = |first: u32, pieces: u32| FileInfo {
        relative_filename: format!("{first}.mkv").into(),
        offset_in_torrent: u64::from(first) * MIB,
        len: u64::from(pieces) * MIB,
        piece_range: first..first + pieces,
        attrs: Default::default(),
    };
    let files = vec![file(0, 32), file(32, 32)];
    let mut sim = Sim::with_files(64 * MIB, MIB, 900.0, &mixed(), Some(files.clone()));
    sim.tracker
        .update_only_files(&files, &HashSet::from([1]))
        .unwrap();
    sim.download(60.0);
    assert!((0..32).all(|p| !sim.have(p)) && (32..64).all(|p| sim.have(p)));
    // Selecting the other one while its first piece is on its way keeps those blocks.
    sim.seek(0);
    sim.run(0.15, |_| false);
    assert!(!sim.tracker.started.is_empty());
    sim.tracker
        .update_only_files(&files, &HashSet::from([0, 1]))
        .unwrap();
    sim.tracker.assert_consistent();
    sim.reader = None;
    sim.download(60.0);
}

/// A film opened while its torrent already downloads in the background starts as fast.
#[test]
fn opening_during_a_background_download_takes_everything_over() {
    for before in [0.2, 0.7, 3.0] {
        for (name, size, piece, video, peers) in scenes().into_iter().take(8) {
            let mut sim = Sim::new(size * MIB, piece * MIB, video, &peers);
            for i in 0..peers.len() {
                sim.look(i);
            }
            sim.run(before, |_| false);
            let pos = size * MIB / 3;
            let ideal = sim.ideal(pos, 2.0);
            sim.seek(pos);
            let took = sim.run(30.0, |s| s.ready(pos, 2.0));
            sim.tracker.assert_consistent();
            assert!(
                took < ideal * 2.0 + 1.3,
                "{name} opened after {before} s: {took:.2} s, at best {ideal:.2} s"
            );
        }
    }
}

/// Compares settings: mean seconds beyond the ideal over many random swarms.
#[test]
#[ignore = "tuning: prints means over many random swarms"]
fn tune() {
    let mut running = Vec::new();
    for peers in [15usize, 30, 60, 120] {
        for seed in 11..21u64 {
            running.push(std::thread::spawn(move || {
                let piece = [2, 4, 8][seed as usize % 3];
                let peers = wild(peers, seed);
                let mut sim = Sim::new(4096 * MIB, piece * MIB, 900.0, &peers);
                let mut late = [0.0; 3];
                for (at, late) in late.iter_mut().enumerate() {
                    let pos = at as u64 * 1300 * MIB + 77;
                    let ideal = sim.ideal(pos, 2.0);
                    sim.seek(pos);
                    let took = sim.run(40.0, |s| s.ready(pos, 2.0));
                    *late = took / ideal.max(0.3);
                    sim.run(4.0, |_| false);
                }
                (late, sim.wasted())
            }));
        }
    }
    let rows: Vec<_> = running.into_iter().map(|r| r.join().unwrap()).collect();
    let n = rows.len() as f64;
    let mean = |f: &dyn Fn(&([f64; 3], f64)) -> f64| rows.iter().map(f).sum::<f64>() / n;
    let mut starts: Vec<f64> = rows.iter().map(|r| r.0[0]).collect();
    starts.sort_by(f64::total_cmp);
    println!(
        "start x{:.2} (worst tenth x{:.2})  seek x{:.2}  seek x{:.2}  waste {:.1}%",
        mean(&|r| r.0[0]),
        starts[rows.len() * 9 / 10],
        mean(&|r| r.0[1]),
        mean(&|r| r.0[2]),
        mean(&|r| r.1) * 100.0
    );
}

/// How long the scheduler thinks, for a 60 GiB film and 120 peers.
#[test]
#[ignore = "benchmark: run it with --release"]
fn cost_of_asking() {
    for (what, piece, reader) in [
        ("16 MiB pieces, streaming", 16, Some(20 << 30)),
        ("4 MiB pieces, streaming", 4, Some(20 << 30)),
        ("4 MiB pieces, background", 4, None),
    ] {
        let (mut t, files) = tracker(60 << 30, piece * MIB, None);
        let first = reader.map_or(0, |r: u64| (r / (piece * MIB)) as u32);
        let near = (400 / piece) as u32;
        let focus = match reader {
            Some(_) => Focus {
                urgent: vec![first..first + near / 4],
                lanes: vec![
                    first..first + near,
                    first..first,
                    first + near..t.lengths.total_pieces(),
                    0..first,
                ],
                near: 1,
                starving: false,
            },
            None => Focus::default(),
        };
        let mut now = Instant::now();
        for i in 0..120 {
            t.add_peer(addr(i), 500);
            t.set_choked(addr(i), false);
        }
        let (mut useful, mut idle) = (Vec::new(), Vec::new());
        let mut asked: VecDeque<(usize, ChunkInfo)> = VecDeque::new();
        for round in 0..400 {
            now += Duration::from_millis(5);
            for i in 0..120 {
                // Every other peer has nothing we need.
                let has = |_: ValidPieceIndex| i % 2 == 0;
                if i % 2 == 1 && round % 50 != i / 2 % 50 {
                    continue;
                }
                let began = std::time::Instant::now();
                t.look_ahead(addr(i), &focus, has);
                let max = t.room(addr(i), reader.is_some(), now);
                if max > 0 {
                    let got = t.acquire(&AcquireRequest {
                        peer: addr(i),
                        now,
                        max,
                        focus: &focus,
                        file_priorities: &vec![0],
                        file_infos: &files,
                        peer_has_piece: has,
                    });
                    let spent = began.elapsed().as_secs_f64() * 1e6;
                    if i % 2 == 1 {
                        idle.push(spent);
                    } else if !got.request.is_empty() {
                        useful.push(spent / got.request.len() as f64);
                    }
                    asked.extend(got.request.into_iter().map(|c| (i, c)));
                }
            }
            for _ in 0..asked.len().min(200) {
                let Some((i, c)) = asked.pop_front() else {
                    break;
                };
                if let Received::Write { .. } = t.received(addr(i), &c, now)
                    && t.written(addr(i), &c, now).is_some()
                {
                    t.hash_ok(c.piece_index);
                }
            }
        }
        let show = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            let at = |q: f64| v[((v.len() - 1) as f64 * q) as usize];
            let mean = v.iter().sum::<f64>() / v.len() as f64;
            format!("mean {mean:.1} µs, worst hundredth {:.1} µs", at(0.99))
        };
        println!("{what}:");
        println!("  a block asked for: {}", show(&mut useful));
        println!("  a peer with nothing: {}", show(&mut idle));
    }
}
