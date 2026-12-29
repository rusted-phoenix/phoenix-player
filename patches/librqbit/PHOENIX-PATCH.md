# librqbit 9.1.0, patched for Phoenix Player

Upstream: crates.io `librqbit` 9.1.0 (Apache-2.0). Used through `[patch.crates-io]`.
Every change is marked `PHOENIX PATCH` in the source.

## Finished torrents try known peers again

Problem: a finished torrent that keeps running (Settings, "Keep sharing downloaded files")
reaches each peer once. Every peer that disconnects from a finished torrent becomes
`NotNeeded` and is never tried again, and the peer table only takes addresses it hasn't
seen, so trackers and DHT handing back the same addresses change nothing.

Change: `SessionOptions::seed_peer_retry_interval` (passed down as
`ManagedTorrentOptions::seed_peer_retry_interval`). While a torrent is finished, every
interval it queues again the peers it gave up on (state `NotNeeded`, a dialable address,
not a known seed): `task_seed_peer_retry` and `requeue_known_peers_while_seeding` in
`src/torrent_state/live/mod.rs`. Peers that had the whole torrent are remembered
(`Peer::known_seed`) and skipped. `None` keeps upstream behaviour; the app uses 5 minutes
(`phoenix-torrent`, `EngineConfig::seed_retry_interval`).

(8.1.1 also needed a grace period before dropping a peer that hadn't asked for pieces yet;
9.x drops only peers that have the whole torrent, so that part is gone.)

## HTTPS on Android

Problem: reqwest 0.13 checks certificates with `rustls-platform-verifier`, which on
Android needs setup from Java code (`init_with_env` plus its Kotlin component) before
the first handshake; without it every HTTPS tracker request panics in its task.

Change: on Android only, the session's HTTP client trusts Mozilla's root list
(`webpki-root-certs`, `ClientBuilder::tls_certs_only`) in `src/session.rs`.

## Per-torrent speed limits reachable

Problem: each running torrent has its own `Limits` (checked on every block next to the
session's), but the field is private, so the app can't slow down one torrent while
another one plays.

Change: `TorrentStateLive::ratelimits()` returns it, in `src/torrent_state/live/mod.rs`.
A torrent that is paused and resumed gets a new live state with the limits from its
options again.

## Blocks in the order a player needs them

Problem: a piece belonged to one peer, so the video waited for whoever got its next piece.
Only the 32 MiB after a reader came first, then the first gaps of the file, even behind the
reader. A jump cancelled nothing, and every peer had up to 128 blocks queued however slow it
was. Peers with nothing to do slept up to 5 seconds.

Change: `src/piece_tracker.rs` schedules single blocks. Several peers share the pieces a
reader needs next, placed by when each peer will deliver (`src/pace.rs`). Late blocks are
asked from a second peer. A jump takes back what it made useless. A piece that fails its
hash is compared block by block, and the peers that sent bad blocks are dropped.
`ManagedTorrent::stream_from` opens a reader at a position with a `Demand` (how much it
wants around it), `FileStream::set_demand` changes it. `ManagedTorrent::peek_unverified`
reads what has arrived before its piece is complete, to guess what to fetch next. How it
works: `src/torrent_state/live/STATE.md`.

`peer_max_request_window` also applies to peers that announce a longer queue (`reqq`); its
default for them is 512 instead of 128.

Tests: `src/piece_tracker_tests.rs`, against simulated swarms. They aren't part of the
workspace's tests; from this folder:

```
cp ../../Cargo.lock .
cargo test --target-dir ../../target --lib --config 'patch.crates-io.librqbit-utp.path="../librqbit-utp"' --config 'patch.crates-io.librqbit-dualstack-sockets.path="../librqbit-dualstack-sockets"' -- piece_tracker pace streaming chunk_tracker dial_slots dead_addresses
```

`tools/check.ps1` and CI run them. The same against real connections:
`crates/phoenix-torrent/tests/playback_swarm.rs`.

## Peers that answer don't wait for those that don't

Problem: at most 128 peers are called at once, and a call without an answer kept its place
for 10 seconds. Trackers hand out hundreds of addresses nobody answers at, often many ports
of the same few machines. When those came first, a torrent did nothing for exactly
10 seconds: first while its details were fetched from a magnet link, then again when the
download started.

Change: `src/dial_slots.rs` decides who is called next, for both. Machines without a call go
first, more ports of the same machine after them. A call without an answer (up to the
handshake) makes room after 2 seconds when a new address waits; while details are fetched it
is tried again later, during the download the usual retry applies. There are never more
calls and connections at once than before. The peers seen while fetching the details are
passed on in a useful order: first the one that sent them, at the end those without an
answer.

Tests: in `src/dial_slots.rs`, and `src/tests/e2e_dead_peers.rs` with two real sessions and
200 addresses that never answer.

## A download goes on soon after the network was gone

Problem: a peer that breaks off is tried again after 10 to 20 seconds, then after one or two
minutes, then after 6 to 12, then after an hour. When the network was gone for a few
minutes, every peer had failed two or three times, so the download stood still for minutes
after the network was back.

Change: `SessionOptions::lost_peer_retry_interval` (passed down as
`ManagedTorrentOptions::lost_peer_retry_interval`). While no peer is connected, the 20 that
sent the most are tried every interval, less often in a long outage (at most six times the
interval). Once one is connected again, so is the network, and all others that had sent
something follow at once: `task_lost_peer_retry` and `requeue_lost_peers` in
`src/torrent_state/live/mod.rs`. Peers that sent bad blocks are left out. `None` keeps
upstream behaviour; the app uses 10 seconds (`phoenix-torrent`,
`EngineConfig::lost_peer_retry_interval`).

Test: `crates/phoenix-torrent/tests/outage.rs` (two sessions with a connection between them
that can be cut).

## Left out of the copy

`webui/` (only for the `webui` feature, which we don't enable), `Cargo.lock`,
`Cargo.toml.orig`, `examples/ubuntu.rs` and `resources/*.torrent` with the tests at the
end of `src/session.rs` that read them. Placeholders replace the real magnet in the
`src/lib.rs` doc example, the real info-hash in the ignored DHT test of
`src/dht_utils.rs` and a site URL in a doc comment of `src/session.rs`: real torrents,
hashes and indexer sites don't go into this repo.

## Tests

`crates/phoenix-torrent/tests/seeding.rs` (two sessions on loopback). The retry test fails
without the patch. To update: copy the new upstream crate over this folder, drop the files
above, and apply the `PHOENIX PATCH` hunks again.
