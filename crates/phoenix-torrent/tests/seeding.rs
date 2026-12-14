//! A finished torrent keeps seeding: a peer it connects to gets time to ask for pieces
//! (librqbit 9 no longer drops it at once), and peers the seeder knows are tried again
//! while it shares (patched librqbit, `patches/librqbit`). Two sessions on loopback, no DHT, no trackers:
//! the torrents are made here from synthetic files.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, CreateTorrentOptions, ListenerMode,
    ListenerOptions, ManagedTorrent, Session, SessionOptions, create_torrent,
};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const FILE_SIZE: usize = 3 * 1024 * 1024 + 11;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("phoenix-seed-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes a synthetic video named `name` into `dir` and returns its `.torrent` bytes.
async fn file_on_disk(dir: &Path, name: &str, salt: u8) -> Vec<u8> {
    let data: Vec<u8> = (0..FILE_SIZE).map(|i| (i % 239) as u8 ^ salt).collect();
    let path = dir.join(name);
    std::fs::write(&path, &data).unwrap();
    let made = create_torrent(
        &path,
        CreateTorrentOptions::default(),
        &BlockingSpawner::new(1),
    )
    .await
    .unwrap();
    made.as_bytes().unwrap().to_vec()
}

/// A loopback TCP port nothing listens on right now.
fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// A session with no DHT, no UPnP and no local discovery; it accepts peers over TCP on
/// loopback port `listen` when given.
async fn session(dir: &Path, listen: Option<u16>, retry: Option<Duration>) -> Arc<Session> {
    Session::new_with_opts(
        dir.to_path_buf(),
        SessionOptions {
            dht: None,
            disable_local_service_discovery: true,
            listen: listen.map(|p| ListenerOptions {
                mode: ListenerMode::TcpOnly,
                listen_addr: (Ipv4Addr::LOCALHOST, p).into(),
                enable_upnp_port_forwarding: false,
                ipv4_only: true,
                ..Default::default()
            }),
            seed_peer_retry_interval: retry,
            ..Default::default()
        },
    )
    .await
    .unwrap()
}

async fn add(
    session: &Arc<Session>,
    torrent: &[u8],
    dir: &Path,
    peers: Vec<SocketAddr>,
) -> Arc<ManagedTorrent> {
    let response = session
        .add_torrent(
            AddTorrent::from_bytes(torrent.to_vec()),
            Some(AddTorrentOptions {
                overwrite: true,
                output_folder: Some(dir.to_string_lossy().into_owned()),
                initial_peers: Some(peers),
                ..Default::default()
            }),
        )
        .await
        .unwrap();
    match response {
        AddTorrentResponse::Added(_, h) | AddTorrentResponse::AlreadyManaged(_, h) => h,
        AddTorrentResponse::ListOnly(_) => unreachable!("not list-only"),
    }
}

async fn wait_until(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    for _ in 0..secs * 4 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    panic!("timed out waiting for {what}");
}

fn local(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

/// Copies `from` to `to`, each read arriving `delay` later (a link with that latency).
async fn delayed_copy(
    mut from: tokio::net::tcp::OwnedReadHalf,
    mut to: tokio::net::tcp::OwnedWriteHalf,
    delay: Duration,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(tokio::time::Instant, Vec<u8>)>();
    tokio::spawn(async move {
        while let Some((due, bytes)) = rx.recv().await {
            tokio::time::sleep_until(due).await;
            if to.write_all(&bytes).await.is_err() {
                return;
            }
        }
        let _ = to.shutdown().await;
    });
    let mut buf = vec![0u8; 64 * 1024];
    while let Ok(n) = from.read(&mut buf).await {
        if n == 0
            || tx
                .send((tokio::time::Instant::now() + delay, buf[..n].to_vec()))
                .is_err()
        {
            return;
        }
    }
}

/// A relay to `target` on loopback that adds `delay` each way, like a peer on the
/// internet; on loopback without it, a peer says what it wants before the seeder looks.
async fn latency_relay(target: SocketAddr, delay: Duration) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((inbound, _)) = listener.accept().await {
            let Ok(outbound) = tokio::net::TcpStream::connect(target).await else {
                continue;
            };
            let (in_r, in_w) = inbound.into_split();
            let (out_r, out_w) = outbound.into_split();
            tokio::spawn(delayed_copy(in_r, out_w, delay));
            tokio::spawn(delayed_copy(out_r, in_w, delay));
        }
    });
    addr
}

#[tokio::test(flavor = "multi_thread")]
async fn a_finished_torrent_uploads_to_a_peer_it_connects_to() {
    let seed_dir = temp_dir("in-seed");
    let leech_dir = temp_dir("in-leech");
    let torrent = file_on_disk(&seed_dir, "Sintel.Seed.mkv", 1).await;

    // A peer with nothing yet listens behind a 150 ms link and doesn't know the seeder.
    let leech_port = free_port();
    let leecher = session(&leech_dir, Some(leech_port), None).await;
    let leeching = add(&leecher, &torrent, &leech_dir, Vec::new()).await;
    let relay = latency_relay(local(leech_port), Duration::from_millis(150)).await;

    // The finished seeder connects to it. Before the patch it dropped the peer as soon
    // as the peer's first message arrived, a round trip before the peer could say it
    // wanted pieces (it asks once it has seen what the seeder has).
    let seeder = session(&seed_dir, None, None).await;
    let seeding = add(&seeder, &torrent, &seed_dir, vec![relay]).await;
    wait_until("the peer downloads the whole file", 30, || {
        leeching.stats().finished
    })
    .await;
    assert!(seeding.stats().uploaded_bytes >= FILE_SIZE as u64);

    leecher.stop().await;
    seeder.stop().await;
    let _ = std::fs::remove_dir_all(&seed_dir);
    let _ = std::fs::remove_dir_all(&leech_dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_finished_torrent_tries_known_peers_again() {
    let seed_dir = temp_dir("out-seed");
    let leech_dir = temp_dir("out-leech");
    let torrent = file_on_disk(&seed_dir, "Tears.Of.Steel.Seed.mkv", 2).await;

    // The seeder knows the peer's address, but its first try fails: whatever answers
    // there hangs up at once. Before the patch a finished torrent never tried a peer
    // again. (Nothing listening at all is timing-dependent on Windows, where a refused
    // loopback connect takes about 2 s.)
    let leech_port = free_port();
    let rejecter = tokio::net::TcpListener::bind(local(leech_port))
        .await
        .unwrap();
    let seeder = session(&seed_dir, None, Some(Duration::from_secs(1))).await;
    let seeding = add(&seeder, &torrent, &seed_dir, vec![local(leech_port)]).await;
    seeding.wait_until_initialized().await.unwrap();
    wait_until("the seeder checks its file", 30, || {
        seeding.stats().finished
    })
    .await;
    let (conn, _) = tokio::time::timeout(Duration::from_secs(30), rejecter.accept())
        .await
        .expect("the seeder never tried the peer")
        .unwrap();
    drop(conn);
    drop(rejecter);
    // Let the seeder see the failure and give up on the peer.
    tokio::time::sleep(Duration::from_millis(500)).await;

    // Now the peer listens, but has no way to find the seeder by itself.
    let leecher = session(&leech_dir, Some(leech_port), None).await;
    let leeching = add(&leecher, &torrent, &leech_dir, Vec::new()).await;
    wait_until("the seeder reaches the peer and uploads", 30, || {
        leeching.stats().finished
    })
    .await;
    assert!(seeding.stats().uploaded_bytes >= FILE_SIZE as u64);

    leecher.stop().await;
    seeder.stop().await;
    let _ = std::fs::remove_dir_all(&seed_dir);
    let _ = std::fs::remove_dir_all(&leech_dir);
}
