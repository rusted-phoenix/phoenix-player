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
