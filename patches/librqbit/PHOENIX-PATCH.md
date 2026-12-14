# librqbit 8.1.1, patched for Phoenix Player

Upstream: crates.io `librqbit` 8.1.1 (Apache-2.0). Used through `[patch.crates-io]`.
Every change is marked `PHOENIX PATCH` in the source.

Problem: a finished torrent that keeps running (Settings, "Keep sharing downloaded files")
uploaded almost nothing; the app showed `0/4396 peers` and 0 B/s up for hours.

Change: a connected peer gets `PEER_INTEREST_GRACE` (15 s) to say it wants pieces
(`task_peer_chunk_requester` in `src/torrent_state/live/mod.rs`). Upstream checked right
after the peer's first message and dropped it when it hadn't asked yet. A peer we connect
to asks only after it has seen our bitfield, a round trip later, so on the internet almost
every outgoing connection of a finished torrent was dropped before any upload. A peer with
the whole torrent is still dropped at once and remembered as a seed (`Peer::known_seed`).

Change: `SessionOptions::seed_peer_retry_interval` (passed down as
`ManagedTorrentOptions::seed_peer_retry_interval`). While a torrent is finished, every
interval it queues again the peers it gave up on (state `NotNeeded`, a dialable address,
not a known seed): `task_seed_peer_retry` and `requeue_known_peers_while_seeding`.
Upstream marks every peer that disconnects from a finished torrent `NotNeeded` and never
tries it again, and the peer table only takes addresses it hasn't seen, so trackers and
DHT handing back the same addresses changed nothing. `None` keeps upstream behaviour;
the app uses 5 minutes (`phoenix-torrent`, `EngineConfig::seed_retry_interval`).

Left out of the copy: `webui/` (only for the `webui` feature, which we don't enable),
`examples/ubuntu.rs` and `resources/*.torrent` with the test in `src/session.rs` that read
them (real torrents and magnets don't go into this repo).

Tests: `crates/phoenix-torrent/tests/seeding.rs` (two sessions on loopback; the first goes
through a relay that adds 150 ms each way). Both fail with the upstream crate.
