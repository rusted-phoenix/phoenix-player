//! A stream goes on soon after the network was gone for a while (patched librqbit,
//! `patches/librqbit`). Two sessions on loopback with a relay between them that can be
//! switched off, no DHT, no trackers, a synthetic file.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, CreateTorrentOptions, ListenerMode,
    ListenerOptions, ManagedTorrent, Session, SessionOptions, create_torrent,
};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;

const FILE_SIZE: usize = 24 * 1024 * 1024;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("phoenix-outage-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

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
            lost_peer_retry_interval: retry,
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

/// A way to `peer` that carries `kib_s` while `up` and drops everything while not.
async fn relay(peer: SocketAddr, kib_s: usize, up: watch::Receiver<bool>) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (from, _) = listener.accept().await.unwrap();
            let mut up = up.clone();
            if !*up.borrow_and_update() {
                continue;
            }
            tokio::spawn(async move {
                let to = tokio::net::TcpStream::connect(peer).await.unwrap();
                let (mut from_r, mut from_w) = from.into_split();
                let (mut to_r, mut to_w) = to.into_split();
                let asks = async { tokio::io::copy(&mut from_r, &mut to_w).await.map(drop) };
                let sends = async {
                    let mut buf = vec![0u8; 16 * 1024];
                    loop {
                        let n = to_r.read(&mut buf).await?;
                        if n == 0 {
                            return Ok::<(), std::io::Error>(());
                        }
                        from_w.write_all(&buf[..n]).await?;
                        let pause = n as f64 / (kib_s * 1024) as f64;
                        tokio::time::sleep(Duration::from_secs_f64(pause)).await;
                    }
                };
                tokio::select! { _ = asks => {}, _ = sends => {}, _ = up.changed() => {} }
            });
        }
    });
    addr
}

/// How long after an outage of `outage` a stream gets data again (`patience`: not by then),
/// when lost peers are tried again every `retry`.
async fn recovery(
    name: &str,
    peers: usize,
    outage: Duration,
    patience: Duration,
    retry: Option<Duration>,
) -> Duration {
    let (seed_dir, dir) = (
        temp_dir(&format!("{name}-seed")),
        temp_dir(&format!("{name}-get")),
    );
    let data: Vec<u8> = (0..FILE_SIZE).map(|i| (i % 239) as u8).collect();
    std::fs::write(seed_dir.join("open-film.mkv"), &data).unwrap();
    let made = create_torrent(
        &seed_dir.join("open-film.mkv"),
        CreateTorrentOptions::default(),
        &BlockingSpawner::new(1),
    )
    .await
    .unwrap();
    let torrent = made.as_bytes().unwrap().to_vec();
    let port = free_port();
    let seeder = session(&seed_dir, Some(port), None).await;
    add(&seeder, &torrent, &seed_dir, vec![]).await;
    let (switch, up) = watch::channel(true);
    let mut ways = Vec::new();
    for _ in 0..peers {
        let peer = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        ways.push(relay(peer, 400, up.clone()).await);
    }
    let viewer = session(&dir, None, retry).await;
    let torrent = add(&viewer, &torrent, &dir, ways).await;
    torrent.wait_until_initialized().await.unwrap();
    let mut stream = Arc::clone(&torrent).stream(0).await.unwrap();
    let mut first = [0u8; 1024];
    stream.read_exact(&mut first).await.unwrap();
    let got = || {
        let live = torrent.stats().live;
        live.map_or(0, |l| l.snapshot.fetched_bytes)
    };
    while got() < 1024 * 1024 {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    switch.send(false).unwrap();
    tokio::time::sleep(outage).await;
    let before = got();
    assert!(before < FILE_SIZE as u64, "nothing left to load");
    switch.send(true).unwrap();
    let back = Instant::now();
    while got() == before && back.elapsed() < patience {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let took = back.elapsed();
    viewer.stop().await;
    seeder.stop().await;
    let _ = std::fs::remove_dir_all(&seed_dir);
    let _ = std::fs::remove_dir_all(&dir);
    took
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_goes_on_soon_after_the_network_is_back() {
    // Upstream waits 10 to 20 s after the first failure, then a minute or two, and so on.
    let every = Some(Duration::from_secs(1));
    let patience = Duration::from_secs(6);
    let took = recovery("soon", 4, Duration::from_secs(3), patience, every).await;
    assert!(
        took < patience,
        "no data {patience:?} after the network was back"
    );
}
