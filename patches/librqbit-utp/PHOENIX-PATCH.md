# librqbit-utp 0.7.0, patched for Phoenix Player

Upstream: crates.io `librqbit-utp` 0.7.0 (Apache-2.0), the uTP transport of librqbit 9.
Used through `[patch.crates-io]`. Every change is marked `PHOENIX PATCH` in the source.

Problem: on Windows, a UDP `send_to` that gets an ICMP reply back (a peer with nothing on
its port, very common when dialing peers) makes the next `recv_from` on the same socket
fail with `WSAECONNRESET` (os error 10054); `WSAENETRESET` (10052) and `WSAEMSGSIZE`
(10040) behave the same. The socket keeps working, but the uTP dispatcher stopped on any
receive error, so after the first unreachable peer the app had no uTP at all
("error accepting uTP: dispatcher dead"). librqbit's DHT already skips these errors.

Change: `Dispatcher::run_once` in `src/socket.rs` skips those per-datagram errors on
Windows (`is_datagram_error`).

Test: `phoenix_windows_udp_tests` at the end of `src/socket.rs` (a SYN to a closed port,
then a real connection must still work; fails without the patch on Windows). It is not
part of the workspace tests; run it with
`cargo test --manifest-path patches/librqbit-utp/Cargo.toml --lib phoenix_windows_udp_tests`.

Also: `src/congestion/cubic.rs` no longer imports the `std::f64` module, so `f64::INFINITY`
is the associated constant; the deprecated module constant warned on every build.
