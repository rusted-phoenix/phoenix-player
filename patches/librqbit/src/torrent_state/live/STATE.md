# Live Torrent State Architecture

This document describes the shared state used during live torrent downloading and the invariants that are maintained.

PHOENIX PATCH: requests are scheduled block by block (16 KiB) instead of piece by piece.

## Key Data Structures

### 1. `PieceTracker` (in `piece_tracker.rs`)

Decides which block is asked from which peer. No I/O, and the time is passed in, so
`piece_tracker_tests.rs` runs it against simulated swarms. Lives in `TorrentStateLocked`.

| Field | Description |
|-------|-------------|
| `chunks` | The `ChunkTracker`: what is on disk and verified, what is still queued |
| `started` | Pieces with blocks asked for or here. Each block is `Missing` (and knows who was asked for it), `Landed` (being written) or `Here` |
| `checking` | Pieces whose blocks are all written and that are being hashed |
| `open` | Pieces with a block nobody was asked for |
| `peers` | One `Pace` per connection |
| `failed` | Pieces that failed their hash: the copies seen so far and who sent each block |
| `banned` | Addresses that sent a bad block |

### 2. `Pace` (in `pace.rs`)

What is known about one peer: its speed and latency, the blocks it was asked for in order,
and from that when it will deliver the next one (`eta`) and how many requests to keep
queued there (`target`).

### 3. `ChunkTracker` (in `chunk_tracker.rs`)

`have` (verified pieces) and `queue_pieces` (needed, not started). Wrapped by `PieceTracker`.

### 4. `TorrentStreams` (in `torrent_state/streaming.rs`)

The open readers. `focus()` turns their positions into a `Focus`: ranges of pieces in the
order they are wanted.

## Piece State Invariant

A piece is in exactly ONE of these states:

```
have[piece] = true                    → COMPLETED (verified)
checking.contains(piece)              → being hashed
started.contains(piece)               → some blocks asked for or here
queue_pieces[piece] = true            → QUEUED (needed, nothing asked for)
none of the above                     → NOT_NEEDED (file not selected)
```

A block of a started piece is free (nobody was asked) or in the `asked` list of exactly the
peers it names. `assert_consistent()` in the tests checks all of this.

## Flows

**Requesting** (`PeerHandler::request_blocks`): `room()` says how many blocks the peer may be
asked for, `acquire()` picks them:
1. blocks near a reader, each peer as far ahead as others will have got by the time its
   block arrives: fast peers what is needed now, slow ones what is needed later;
2. late blocks near a reader that this peer would deliver much sooner (the other one gets
   a `Cancel` when the block is here);
3. the rest onwards from the reader, then what lies before it, then other files.

Without a reader a peer fills whole pieces alone.

**A block arrives**: `received()` → written to disk → `written()`. The last one returns
`Filled`, the piece is hashed, then `hash_ok()` or `hash_failed()`, or `check_aborted()` if
it couldn't be read back. A block that is being written (`Landed`) is given to nobody else
before `written()`, whatever happens to its peer: a late write would spoil a verified piece.

**A bad piece**: every block is fetched again from another peer. Blocks that agree are
good; those that differ come once more from a third peer. The good piece tells who sent the
bad blocks: `ban()`. If the third peer is silent, another one takes over (`replace_owner()`).
A ban covers every connection of the address.

**A reader opens or jumps** (`on_readers_changed`): `refocus()` takes back what peers can't
send soon and requests for places nobody watches, and everybody looks for work again.

**A peer chokes us or leaves**: `release_all()` frees its requests at once. Blocks it sent
stay.

**Pause**: `into_chunks()` queues unfinished pieces again.

## Architectural Notes

### Order of messages

Requests and cancels are sent under the state lock (`TorrentStateLocked::links`), so a peer
gets them in the order they were decided in.

### Lock Ordering

To avoid deadlocks, locks must be acquired in a consistent order:

1. `peers` lock (via `with_live_mut` / `with_peer_mut`) - DashMap per-peer locks
2. `TorrentStateLive` lock (via `lock_write` / `lock_read`) - global torrent state

**Critical Rule: Never access other peers while holding a peer lock.**

The `peers` field is a `DashMap<PeerHandle, Peer>` which uses sharded locking. When you hold
a lock on one peer's shard via `with_live_mut` or `with_peer_mut`, you must NOT:
- Call `with_peer`, `with_live_mut`, `with_peer_mut` on a different peer
- Iterate over the peers DashMap
- Call any method that internally accesses other peers (e.g., `on_rescue`)

This is because:
1. Thread A holds write lock on shard S1 (peer X)
2. Thread A tries to access peer Y which is in shard S2
3. Thread B holds/waits for shard S2 and wants shard S1
4. Deadlock!

**Example of what NOT to do:**
```rust
// BAD - accessing other peers inside with_live_mut
self.peers.with_live_mut(self.addr, "example", |live| {
    // ... do something ...
    self.peers.on_rescue(other_peer, self.addr);  // DEADLOCK RISK!
});
```

**Correct pattern:**
```rust
// GOOD - collect info inside closure, process outside
let rescued_from = self.peers.with_live_mut(self.addr, "example", |live| {
    // ... return data needed for on_rescue ...
    Some(other_peer)
});
if let Some(from_peer) = rescued_from {
    self.peers.on_rescue(from_peer, self.addr);  // Safe - no peer lock held
}
```

Care must be taken when modifying state transition logic to maintain this ordering.
