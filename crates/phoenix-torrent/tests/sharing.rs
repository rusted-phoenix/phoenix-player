//! Finished torrents upload only when sharing is on: with it off, a finished
//! background download is paused and nothing finished starts again after a
//! restart; with it on, finished torrents stay running after the player closes
//! and after a restart. Offline: the torrents are made here from synthetic files.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{CreateTorrentOptions, create_torrent};
use phoenix_core::FileHint;
use phoenix_torrent::{EngineConfig, RqbitEngine, StreamState, TorrentEngine, TorrentInput};
use std::path::{Path, PathBuf};
use std::time::Duration;

const FILE_SIZE: usize = 2 * 1024 * 1024 + 77;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("phoenix-share-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes a synthetic video named `name` into `dir` and returns its `.torrent` bytes.
async fn file_on_disk(dir: &Path, name: &str, salt: u8) -> Vec<u8> {
    let data: Vec<u8> = (0..FILE_SIZE).map(|i| (i % 241) as u8 ^ salt).collect();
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

fn config(dir: &Path, share: bool) -> EngineConfig {
    let mut cfg = EngineConfig::new(dir);
    cfg.enable_upnp = false;
    cfg.listen_port_range = None;
    cfg.metadata_timeout = Duration::from_secs(3);
    cfg.keep_restored_streams = true;
    cfg.share_finished = share;
    cfg
}

async fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..120 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    panic!("timed out waiting for {what}");
}

fn state_of(engine: &RqbitEngine, name: &str) -> Option<StreamState> {
    engine
        .list_managed()
        .into_iter()
        .find(|t| t.name == name)
        .map(|t| t.state)
}

#[tokio::test(flavor = "multi_thread")]
async fn finished_download_is_paused_when_not_sharing() {
    let dir = temp_dir("off");
    let torrent = file_on_disk(&dir, "Big.Buck.Bunny.mkv", 0).await;

    let engine = RqbitEngine::start(config(&dir, false)).await.unwrap();
    engine
        .queue_download_input(
            &TorrentInput::TorrentBytes(torrent),
            &FileHint::default(),
            None,
        )
        .await
        .unwrap();
    // The file is already complete, so the download finishes at once; before, it
    // stayed running (uploading) until the app quit.
    wait_until("the finished download is paused", || {
        state_of(&engine, "Big.Buck.Bunny.mkv") == Some(StreamState::Paused)
    })
    .await;
    let t = &engine.list_managed()[0];
    assert_eq!(t.downloaded_bytes, FILE_SIZE as u64, "still on disk");

    // Turning sharing on starts it again; off pauses it again.
    engine.set_sharing(true).await;
    wait_until("sharing starts it", || {
        state_of(&engine, "Big.Buck.Bunny.mkv") == Some(StreamState::Live)
    })
    .await;
    engine.set_sharing(false).await;
    assert_eq!(
        state_of(&engine, "Big.Buck.Bunny.mkv"),
        Some(StreamState::Paused)
    );

    engine.shutdown().await;
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_torrents_keep_running_after_close_and_restart() {
    let dir = temp_dir("on");
    let stream = file_on_disk(&dir, "Sintel.Test.mkv", 0).await;
    let download = file_on_disk(&dir, "Tears.Of.Steel.mkv", 0x5a).await;

    let engine = RqbitEngine::start(config(&dir, true)).await.unwrap();
    let h = engine
        .start_stream_input(
            &TorrentInput::TorrentBytes(stream),
            &FileHint::default(),
            None,
            false,
        )
        .await
        .unwrap();
    engine
        .queue_download_input(
            &TorrentInput::TorrentBytes(download),
            &FileHint::default(),
            None,
        )
        .await
        .unwrap();
    wait_until("the stream is complete", || {
        engine.stats(&h.id).unwrap().file_downloaded == FILE_SIZE as u64
    })
    .await;
    // Closing the player with downloaded files kept: a finished, shared stream runs on.
    engine.stop_stream(&h.id, false).await.unwrap();
    assert_eq!(
        state_of(&engine, "Sintel.Test.mkv"),
        Some(StreamState::Live)
    );
    // Longer than the idle check: nothing pauses them while sharing.
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(
        state_of(&engine, "Sintel.Test.mkv"),
        Some(StreamState::Live)
    );
    assert_eq!(
        state_of(&engine, "Tears.Of.Steel.mkv"),
        Some(StreamState::Live)
    );
    engine.shutdown().await;
    drop(engine);

    // Restart with sharing on: both are shared again once checked.
    let engine = RqbitEngine::start(config(&dir, true)).await.unwrap();
    wait_until("both shared again after the restart", || {
        state_of(&engine, "Sintel.Test.mkv") == Some(StreamState::Live)
            && state_of(&engine, "Tears.Of.Steel.mkv") == Some(StreamState::Live)
    })
    .await;
    engine.shutdown().await;
    drop(engine);

    // Restart with sharing off: both stay paused (still on disk, still listed).
    let engine = RqbitEngine::start(config(&dir, false)).await.unwrap();
    wait_until("the restore check", || {
        let m = engine.list_managed();
        m.len() == 2 && m.iter().all(|t| t.downloaded_bytes == FILE_SIZE as u64)
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(
        engine
            .list_managed()
            .iter()
            .all(|t| t.state == StreamState::Paused),
        "{:?}",
        engine.list_managed()
    );
    engine.shutdown().await;
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unfinished_stream_is_paused_on_close_even_when_sharing() {
    // Only the torrent's metadata: the file is not on disk, and no peers exist.
    let src = temp_dir("partial-src");
    let torrent = file_on_disk(&src, "Elephants.Dream.mkv", 3).await;
    let dir = temp_dir("partial");

    let engine = RqbitEngine::start(config(&dir, true)).await.unwrap();
    let h = engine
        .start_stream_input(
            &TorrentInput::TorrentBytes(torrent),
            &FileHint::default(),
            None,
            false,
        )
        .await
        .unwrap();
    engine.stop_stream(&h.id, false).await.unwrap();
    assert_eq!(
        state_of(&engine, "Elephants.Dream.mkv"),
        Some(StreamState::Paused),
        "sharing never keeps downloading the rest of a film"
    );
    engine.shutdown().await;
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&src);
}
