//! PHOENIX PATCH: trackers hand out many addresses nobody answers at. They must not keep
//! the peers that do answer waiting.

use std::{
    net::{Ipv4Addr, SocketAddr, TcpListener},
    path::Path,
    sync::Arc,
    time::Duration,
};

use tempfile::TempDir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

use super::test_util::{TestPeerMetadata, create_default_random_dir_with_torrents};
use crate::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, CreateTorrentOptions, PeerConnectionOptions,
    Session, SessionOptions, create_torrent, listen::ListenerOptions, spawn_utils::BlockingSpawner,
};

/// More than can be tried at once.
const DEAD: usize = 200;
/// Far less than the 10 s an address gets to answer.
const SOON: Duration = Duration::from_secs(6);

/// Addresses that take a connection and never say anything.
fn dead_addresses() -> Vec<TcpListener> {
    (0..DEAD)
        .map(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap())
        .collect()
}

async fn session(dir: &Path, port: Option<u16>) -> Arc<Session> {
    Session::new_with_opts(
        dir.into(),
        SessionOptions {
            dht: None,
            persistence: None,
            peer_id: Some(TestPeerMetadata::good().as_peer_id()),
            listen: port.map(|port| ListenerOptions {
                listen_addr: (Ipv4Addr::LOCALHOST, port).into(),
                ..Default::default()
            }),
            ..Default::default()
        },
    )
    .await
    .unwrap()
}

/// A peer that says hello after `wait`, then stays connected and has nothing.
async fn slow_peer(info_hash: [u8; 20], wait: Duration) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut hello = [0u8; 68];
        socket.read_exact(&mut hello).await.unwrap();
        tokio::time::sleep(wait).await;
        let mut reply = b"\x13BitTorrent protocol\0\0\0\0\0\0\0\0".to_vec();
        reply.extend(info_hash);
        reply.extend(b"-XX0000-000000000000");
        socket.write_all(&reply).await.unwrap();
        tokio::time::sleep(Duration::from_secs(60)).await;
    });
    addr
}

/// Passes everything on to `peer`, but says nothing to the first call.
async fn deaf_at_first(peer: SocketAddr) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _first = listener.accept().await.unwrap();
        loop {
            let (mut from, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut to = tokio::net::TcpStream::connect(peer).await.unwrap();
                let _ = tokio::io::copy_bidirectional(&mut from, &mut to).await;
            });
        }
    });
    addr
}

struct Swarm {
    info_hash: [u8; 20],
    torrent: bytes::Bytes,
    magnet: String,
    film: Vec<u8>,
    /// The dead addresses, then the one that has the film.
    addresses: Vec<SocketAddr>,
    _dead: Vec<TcpListener>,
    _seeder: Arc<Session>,
    _files: TempDir,
}

async fn swarm(port: u16) -> Swarm {
    let files = create_default_random_dir_with_torrents(1, 64 * 1024, Some("test_dead_peers"));
    let torrent = create_torrent(
        files.path(),
        CreateTorrentOptions {
            piece_length: Some(16 * 1024),
            ..Default::default()
        },
        &BlockingSpawner::new(1),
    )
    .await
    .unwrap();
    let seeder = session(files.path(), Some(port)).await;
    seeder
        .add_torrent(
            AddTorrent::from_bytes(torrent.as_bytes().unwrap()),
            Some(AddTorrentOptions {
                output_folder: Some(files.path().to_str().unwrap().to_owned()),
                overwrite: true,
                ..Default::default()
            }),
        )
        .await
        .unwrap()
        .into_handle()
        .unwrap()
        .wait_until_completed()
        .await
        .unwrap();
    let dead = dead_addresses();
    let mut addresses: Vec<_> = dead.iter().map(|l| l.local_addr().unwrap()).collect();
    addresses.push(seeder.listen_addr().unwrap());
    Swarm {
        info_hash: torrent.info_hash().0,
        torrent: torrent.as_bytes().unwrap(),
        magnet: format!("magnet:?xt=urn:btih:{}", torrent.info_hash().as_string()),
        film: std::fs::read(files.path().join("0.data")).unwrap(),
        addresses,
        _dead: dead,
        _seeder: seeder,
        _files: files,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn dead_addresses_do_not_hold_up_the_details() {
    let swarm = swarm(16011).await;
    let dir = TempDir::with_prefix("test_dead_peers_details").unwrap();
    let client = session(dir.path(), None).await;
    let added = timeout(
        SOON,
        client.add_torrent(
            AddTorrent::from_url(&swarm.magnet),
            Some(AddTorrentOptions {
                list_only: true,
                initial_peers: Some(swarm.addresses.clone()),
                ..Default::default()
            }),
        ),
    )
    .await
    .expect("the peer that answers waited for the ones that don't")
    .unwrap();
    let AddTorrentResponse::ListOnly(list) = added else {
        panic!("only the details were asked for")
    };
    // The download starts with these: first the one that answered.
    assert_eq!(list.seen_peers.first(), swarm.addresses.last());
    assert_eq!(list.seen_peers.len(), swarm.addresses.len());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_made_room_for_dead_addresses_is_called_again() {
    let swarm = swarm(16014).await;
    let dir = TempDir::with_prefix("test_dead_peers_again").unwrap();
    let client = session(dir.path(), None).await;
    let mut addresses = vec![deaf_at_first(*swarm.addresses.last().unwrap()).await];
    addresses.extend(&swarm.addresses[..DEAD]);
    let details = client.add_torrent(
        AddTorrent::from_url(&swarm.magnet),
        Some(AddTorrentOptions {
            list_only: true,
            initial_peers: Some(addresses),
            // The places of the dead ones are free again after this.
            peer_opts: Some(PeerConnectionOptions {
                read_write_timeout: Some(Duration::from_secs(3)),
                ..Default::default()
            }),
            ..Default::default()
        }),
    );
    timeout(Duration::from_secs(8), details)
        .await
        .expect("it was never called again")
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn dead_addresses_do_not_hold_up_the_download() {
    let swarm = swarm(16012).await;
    let dir = TempDir::with_prefix("test_dead_peers_download").unwrap();
    let client = session(dir.path(), None).await;
    let download = client
        .add_torrent(
            AddTorrent::from_bytes(swarm.torrent.clone()),
            Some(AddTorrentOptions {
                initial_peers: Some(swarm.addresses.clone()),
                ..Default::default()
            }),
        )
        .await
        .unwrap()
        .into_handle()
        .unwrap();
    download.wait_until_initialized().await.unwrap();
    let mut film = Vec::new();
    timeout(SOON, async {
        let mut stream = download.stream(0).await.unwrap();
        stream.read_to_end(&mut film).await.unwrap();
    })
    .await
    .expect("the peer that answers waited for the ones that don't");
    assert!(film == swarm.film, "the film arrived as it was");
}

#[tokio::test(flavor = "multi_thread")]
async fn dead_addresses_make_room_next_to_a_peer_that_answered_late() {
    let swarm = swarm(16013).await;
    let dir = TempDir::with_prefix("test_dead_peers_late").unwrap();
    let client = session(dir.path(), None).await;
    let late = slow_peer(swarm.info_hash, Duration::from_millis(2500)).await;
    let download = client
        .add_torrent(
            AddTorrent::from_bytes(swarm.torrent.clone()),
            Some(AddTorrentOptions {
                initial_peers: Some(vec![late, swarm.addresses[0]]),
                peer_limit: Some(2),
                ..Default::default()
            }),
        )
        .await
        .unwrap()
        .into_handle()
        .unwrap();
    download.wait_until_initialized().await.unwrap();
    let live = download.live().unwrap();
    timeout(SOON, async {
        while live.stats_snapshot().peer_stats.live == 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();

    // Now the one that has the film is found.
    live.add_peer_if_not_seen(*swarm.addresses.last().unwrap())
        .unwrap();
    let mut film = Vec::new();
    timeout(Duration::from_secs(3), async {
        let mut stream = download.stream(0).await.unwrap();
        stream.read_to_end(&mut film).await.unwrap();
    })
    .await
    .expect("the dead address kept its place");
    assert!(film == swarm.film);
}
