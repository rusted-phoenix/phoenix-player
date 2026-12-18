//! Bandwidth priority (ADR 0053) on a real engine: while one stream is held, every
//! other running torrent is slowed down through its own limiter, again after it is
//! paused and resumed, and gets its speed back on release. Offline: synthetic files.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{CreateTorrentOptions, create_torrent};
use phoenix_core::FileHint;
use phoenix_torrent::{
    EngineConfig, RqbitEngine, StreamHandle, TorrentEngine, TorrentInput, YIELD_DOWNLOAD_BPS,
    YIELD_UPLOAD_BPS,
};
use std::path::{Path, PathBuf};
use std::time::Duration;

const FILE_SIZE: usize = 2 * 1024 * 1024 + 77;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("phoenix-priority-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A synthetic video in `dir`, different per `seed`; returns its `.torrent` bytes.
async fn seeded(dir: &Path, name: &str, seed: u8) -> Vec<u8> {
    let data: Vec<u8> = (0..FILE_SIZE).map(|i| (i % 251) as u8 ^ seed).collect();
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

async fn open(engine: &RqbitEngine, torrent: Vec<u8>) -> StreamHandle {
    engine
        .start_stream_input(
            &TorrentInput::TorrentBytes(torrent),
            &FileHint::default(),
            None,
            false,
        )
        .await
        .unwrap()
}

async fn wait_for_limits(engine: &RqbitEngine, id: &str, want: (Option<u32>, Option<u32>)) {
    for _ in 0..40 {
        if engine.torrent_speed_limits(id) == Some(want) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!(
        "limits of {id}: wanted {want:?}, got {:?}",
        engine.torrent_speed_limits(id)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn other_torrents_give_way_while_a_stream_is_held() {
    let dir = temp_dir("hold");
    let a = seeded(&dir, "Sintel.Test.mkv", 0).await;
    let b = seeded(&dir, "Big.Buck.Bunny.Test.mkv", 7).await;
    let mut cfg = EngineConfig::new(&dir);
    cfg.enable_upnp = false;
    cfg.listen_port_range = None;
    let engine = RqbitEngine::start(cfg).await.unwrap();
    let playing = open(&engine, a).await;
    let other = open(&engine, b).await;
    let full = (None, None);
    let slow = (Some(YIELD_DOWNLOAD_BPS), Some(YIELD_UPLOAD_BPS));
    wait_for_limits(&engine, &playing.id, full).await;
    wait_for_limits(&engine, &other.id, full).await;

    assert!(
        engine
            .hold_priority(std::slice::from_ref(&playing.id), &[])
            .unwrap()
    );
    assert_eq!(engine.torrent_speed_limits(&other.id), Some(slow));
    assert_eq!(engine.torrent_speed_limits(&playing.id), Some(full));

    // Resumed (user, kill switch): a fresh live state, slowed down again by the watcher.
    let other_torrent: usize = other.id.split('/').next().unwrap().parse().unwrap();
    engine.pause_torrent(other_torrent).await.unwrap();
    engine.resume_torrent(other_torrent).await.unwrap();
    engine
        .hold_priority(std::slice::from_ref(&playing.id), &[])
        .unwrap();
    wait_for_limits(&engine, &other.id, slow).await;

    engine.release_priority();
    assert_eq!(engine.torrent_speed_limits(&other.id), Some(full));

    // Something it can't read: nothing is slowed down.
    engine
        .hold_priority(std::slice::from_ref(&playing.id), &[])
        .unwrap();
    assert_eq!(engine.torrent_speed_limits(&other.id), Some(slow));
    assert!(
        !engine
            .hold_priority(
                std::slice::from_ref(&playing.id),
                &["not a magnet".to_owned()]
            )
            .unwrap()
    );
    assert_eq!(engine.torrent_speed_limits(&other.id), Some(full));

    engine.shutdown().await;
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hold_that_is_not_renewed_runs_out() {
    let dir = temp_dir("expire");
    let a = seeded(&dir, "Sintel.Test.mkv", 0).await;
    let b = seeded(&dir, "Big.Buck.Bunny.Test.mkv", 7).await;
    let mut cfg = EngineConfig::new(&dir);
    cfg.enable_upnp = false;
    cfg.listen_port_range = None;
    let engine = RqbitEngine::start(cfg).await.unwrap();
    let playing = open(&engine, a).await;
    let other = open(&engine, b).await;
    wait_for_limits(&engine, &other.id, (None, None)).await;
    engine
        .hold_priority(std::slice::from_ref(&playing.id), &[])
        .unwrap();
    assert_eq!(
        engine.torrent_speed_limits(&other.id),
        Some((Some(YIELD_DOWNLOAD_BPS), Some(YIELD_UPLOAD_BPS)))
    );
    // A player that stopped calling (closed, crashed) leaves nothing slowed down.
    tokio::time::sleep(phoenix_torrent::PRIORITY_HOLD).await;
    wait_for_limits(&engine, &other.id, (None, None)).await;

    engine.shutdown().await;
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}
