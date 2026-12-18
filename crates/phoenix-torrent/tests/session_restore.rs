//! Torrents survive an engine restart: a file that is on disk opens again
//! from its magnet without asking peers for metadata, and nothing resumes by itself.
//! Offline: the torrent is made here from a synthetic file.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{CreateTorrentOptions, create_torrent};
use phoenix_core::FileHint;
use phoenix_torrent::{EngineConfig, RqbitEngine, StreamState, TorrentEngine, TorrentInput};
use std::path::{Path, PathBuf};
use std::time::Duration;

const FILE_NAME: &str = "Sintel.Test.mkv";
const FILE_SIZE: usize = 3 * 1024 * 1024 + 123;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("phoenix-restore-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes a synthetic video into `dir` and returns its `.torrent` bytes and magnet.
async fn seeded_file(dir: &Path) -> (Vec<u8>, String) {
    let data: Vec<u8> = (0..FILE_SIZE).map(|i| (i % 251) as u8).collect();
    let path = dir.join(FILE_NAME);
    std::fs::write(&path, &data).unwrap();
    let made = create_torrent(
        &path,
        CreateTorrentOptions::default(),
        &BlockingSpawner::new(1),
    )
    .await
    .unwrap();
    let magnet = format!("magnet:?xt=urn:btih:{}", made.info_hash().as_string());
    (made.as_bytes().unwrap().to_vec(), magnet)
}

fn config(dir: &Path, keep_streams: bool) -> EngineConfig {
    let mut cfg = EngineConfig::new(dir);
    cfg.enable_upnp = false;
    cfg.listen_port_range = None;
    // Without the saved session a bare magnet would wait for peers: fail fast instead.
    cfg.metadata_timeout = Duration::from_secs(3);
    cfg.keep_restored_streams = keep_streams;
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

#[tokio::test(flavor = "multi_thread")]
async fn downloaded_file_opens_from_its_magnet_after_a_restart() {
    let dir = temp_dir("kept");
    let (torrent, magnet) = seeded_file(&dir).await;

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
    wait_until("the file is complete", || {
        engine.stats(&h.id).unwrap().file_downloaded == FILE_SIZE as u64
    })
    .await;
    // Closing the player with "keep downloaded files" on.
    engine.stop_stream(&h.id, false).await.unwrap();
    engine.shutdown().await;
    drop(engine);

    let engine = RqbitEngine::start(config(&dir, true)).await.unwrap();
    let managed = engine.list_managed();
    assert_eq!(managed.len(), 1, "the torrent is back after the restart");
    wait_until("the restore check", || {
        engine.list_managed()[0].state == StreamState::Paused
    })
    .await;
    assert_eq!(
        engine.list_managed()[0].downloaded_bytes,
        FILE_SIZE as u64,
        "counted as on disk (Cached badge)"
    );

    // Continue Watching only has the magnet: it opens at once, no metadata from peers.
    let h = tokio::time::timeout(
        Duration::from_secs(10),
        engine.start_stream(&magnet, &FileHint::default(), None),
    )
    .await
    .expect("opening a downloaded file must not wait")
    .unwrap();
    assert_eq!(h.file.size, FILE_SIZE as u64);
    let stats = engine.stats(&h.id).unwrap();
    assert_eq!(stats.file_downloaded, FILE_SIZE as u64);

    let body = reqwest::Client::new()
        .get(&h.url)
        .header("Range", "bytes=1000-1009")
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    let expected: Vec<u8> = (1000..1010).map(|i| (i % 251) as u8).collect();
    assert_eq!(body.as_ref(), expected.as_slice());

    engine.shutdown().await;
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn damaged_queue_never_turns_downloads_into_disposable_streams() {
    let dir = temp_dir("damaged-queue");
    let (torrent, _) = seeded_file(&dir).await;
    let engine = RqbitEngine::start(config(&dir, false)).await.unwrap();
    engine
        .queue_download_input(
            &TorrentInput::TorrentBytes(torrent),
            &FileHint::default(),
            None,
        )
        .await
        .unwrap();
    engine.shutdown().await;
    drop(engine);
    let path = dir.join(".phoenix-session/downloads.json");
    for damage in ["truncated", "missing", "unreadable"] {
        match damage {
            "truncated" => std::fs::write(&path, "[").unwrap(),
            "missing" => std::fs::remove_file(&path).unwrap(),
            _ => std::fs::create_dir(&path).unwrap(),
        }
        let engine = RqbitEngine::start(config(&dir, false)).await.unwrap();
        assert!(dir.join(FILE_NAME).exists());
        assert_eq!(engine.list_managed().len(), 1);
        assert_eq!(engine.storage_space().reclaimable_bytes, 0);
        match damage {
            "truncated" => assert_eq!(std::fs::read_to_string(&path).unwrap(), "["),
            "missing" => assert!(!path.exists()),
            _ => assert!(path.is_dir()),
        }
        engine.shutdown().await;
        drop(engine);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn each_player_reference_closes_once_even_for_a_shared_torrent() {
    let dir = temp_dir("balanced");
    let (torrent, _) = seeded_file(&dir).await;
    let engine = RqbitEngine::start(config(&dir, false)).await.unwrap();
    let input = TorrentInput::TorrentBytes(torrent);
    let hint = FileHint::default();
    let current = engine
        .start_stream_input(&input, &hint, None, false)
        .await
        .unwrap();
    let next = engine
        .start_stream_input(&input, &hint, None, false)
        .await
        .unwrap();
    engine.stop_stream(&current.id, true).await.unwrap();
    assert!(engine.stats(&next.id).is_ok());
    engine.stop_stream(&next.id, true).await.unwrap();
    assert!(engine.list_managed().is_empty());
    assert!(!dir.join(FILE_NAME).exists());
    engine.shutdown().await;
    drop(engine);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn streams_go_at_restart_when_files_are_not_kept_but_downloads_stay() {
    let dir = temp_dir("not-kept");
    let stream_dir = dir.join("stream");
    let download_dir = dir.join("download");
    std::fs::create_dir_all(&stream_dir).unwrap();
    std::fs::create_dir_all(&download_dir).unwrap();
    // Two different torrents (different content) in the same download folder.
    let (stream_torrent, _) = seeded_file(&stream_dir).await;
    std::fs::rename(stream_dir.join(FILE_NAME), dir.join(FILE_NAME)).unwrap();
    let data: Vec<u8> = (0..FILE_SIZE).map(|i| (i % 13) as u8).collect();
    let other = download_dir.join("Big.Buck.Bunny.mkv");
    std::fs::write(&other, &data).unwrap();
    let made = create_torrent(
        &other,
        CreateTorrentOptions::default(),
        &BlockingSpawner::new(1),
    )
    .await
    .unwrap();
    std::fs::rename(&other, dir.join("Big.Buck.Bunny.mkv")).unwrap();
    let download_torrent = made.as_bytes().unwrap().to_vec();

    let engine = RqbitEngine::start(config(&dir, false)).await.unwrap();
    let s = engine
        .start_stream_input(
            &TorrentInput::TorrentBytes(stream_torrent),
            &FileHint::default(),
            None,
            false,
        )
        .await
        .unwrap();
    engine
        .queue_download_input(
            &TorrentInput::TorrentBytes(download_torrent),
            &FileHint::default(),
            None,
        )
        .await
        .unwrap();
    wait_until("the stream is checked", || {
        engine.stats(&s.id).unwrap().file_downloaded == FILE_SIZE as u64
    })
    .await;
    // The app closes while the stream is open (crash, or quit mid-film).
    engine.shutdown().await;
    drop(engine);

    let engine = RqbitEngine::start(config(&dir, false)).await.unwrap();
    let managed = engine.list_managed();
    assert_eq!(managed.len(), 1, "only the download is back: {managed:?}");
    assert_eq!(managed[0].name, "Big.Buck.Bunny.mkv");
    assert!(
        !dir.join(FILE_NAME).exists(),
        "the stream's file was deleted"
    );
    assert!(dir.join("Big.Buck.Bunny.mkv").exists());

    // Still a download: closing a player on it never deletes it.
    let id = format!("{}/0", managed[0].torrent_id);
    engine.stop_stream(&id, true).await.unwrap();
    assert_eq!(engine.list_managed().len(), 1);

    engine.shutdown().await;
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_left_open_is_deleted_at_restart_even_when_files_are_kept() {
    let dir = temp_dir("backup");
    let (torrent, _) = seeded_file(&dir).await;
    let engine = RqbitEngine::start(config(&dir, true)).await.unwrap();
    let b = engine
        .start_stream_input(
            &TorrentInput::TorrentBytes(torrent.clone()),
            &FileHint::default(),
            None,
            false,
        )
        .await
        .unwrap();
    wait_until("the backup is checked", || {
        engine.stats(&b.id).unwrap().file_downloaded == FILE_SIZE as u64
    })
    .await;
    engine.mark_backup(&b.id, true).unwrap();
    // The app closes while the backup is still waiting to be used.
    engine.shutdown().await;
    drop(engine);

    let engine = RqbitEngine::start(config(&dir, true)).await.unwrap();
    assert!(engine.list_managed().is_empty(), "the backup is gone");
    assert!(!dir.join(FILE_NAME).exists(), "with its file");
    engine.shutdown().await;
    drop(engine);

    // A backup the player took (mark cleared) is an ordinary kept stream.
    let (torrent, _) = seeded_file(&dir).await;
    let engine = RqbitEngine::start(config(&dir, true)).await.unwrap();
    let b = engine
        .start_stream_input(
            &TorrentInput::TorrentBytes(torrent),
            &FileHint::default(),
            None,
            false,
        )
        .await
        .unwrap();
    engine.mark_backup(&b.id, true).unwrap();
    engine.mark_backup(&b.id, false).unwrap();
    engine.shutdown().await;
    drop(engine);

    let engine = RqbitEngine::start(config(&dir, true)).await.unwrap();
    assert_eq!(engine.list_managed().len(), 1, "a taken backup is kept");
    assert!(dir.join(FILE_NAME).exists());
    engine.shutdown().await;
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}
