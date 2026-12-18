//! The seek bar's piece map comes from the real piece bitfield: a file whose middle is
//! damaged on disk (so those pieces fail their hash check, and no peer can supply them)
//! shows a gap exactly there. Offline: the torrent is made here from a synthetic file.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{CreateTorrentOptions, create_torrent};
use phoenix_core::FileHint;
use phoenix_torrent::{EngineConfig, RqbitEngine, TorrentEngine, TorrentInput};
use std::path::{Path, PathBuf};
use std::time::Duration;

const FILE_NAME: &str = "Tears.of.Steel.Test.mkv";
const PIECE: u32 = 64 * 1024;
const FILE_SIZE: usize = 40 * PIECE as usize + 777;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("phoenix-pieces-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes a synthetic video, makes its torrent, then zeroes bytes `damage` of the file.
async fn damaged_file(dir: &Path, damage: std::ops::Range<usize>) -> Vec<u8> {
    let mut data: Vec<u8> = (0..FILE_SIZE).map(|i| (i % 241) as u8 | 1).collect();
    let path = dir.join(FILE_NAME);
    std::fs::write(&path, &data).unwrap();
    let made = create_torrent(
        &path,
        CreateTorrentOptions {
            piece_length: Some(PIECE),
            ..Default::default()
        },
        &BlockingSpawner::new(1),
    )
    .await
    .unwrap();
    data[damage].fill(0);
    std::fs::write(&path, &data).unwrap();
    made.as_bytes().unwrap().to_vec()
}

fn config(dir: &Path) -> EngineConfig {
    let mut cfg = EngineConfig::new(dir);
    cfg.enable_upnp = false;
    cfg.listen_port_range = None;
    cfg
}

async fn pieces_after_check(engine: &RqbitEngine, id: &str, slices: usize) -> Vec<u8> {
    for _ in 0..120 {
        if let Some(p) = engine.file_pieces(id, slices).unwrap()
            && p.first() == Some(&255)
        {
            return p;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    panic!("timed out waiting for the piece check");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_middle_shows_as_a_gap_and_the_rest_as_downloaded() {
    let dir = temp_dir("gap");
    // 10 slices of about four pieces; damage slices 4 and 5 exactly.
    let tenth = FILE_SIZE / 10;
    let torrent = damaged_file(&dir, 4 * tenth..6 * tenth).await;

    let engine = RqbitEngine::start(config(&dir)).await.unwrap();
    let h = engine
        .start_stream_input(
            &TorrentInput::TorrentBytes(torrent),
            &FileHint::default(),
            None,
            false,
        )
        .await
        .unwrap();
    let pieces = pieces_after_check(&engine, &h.id, 10).await;

    assert_eq!(pieces.len(), 10);
    assert_eq!(&pieces[..3], &[255, 255, 255], "{pieces:?}");
    assert_eq!(&pieces[4..6], &[0, 0], "{pieces:?}");
    assert_eq!(&pieces[7..], &[255, 255, 255], "{pieces:?}");
    // The slices at the damage's edges share a broken piece: partly there.
    assert!(pieces[3] > 0 && pieces[3] < 255, "{pieces:?}");
    assert!(pieces[6] > 0 && pieces[6] < 255, "{pieces:?}");

    // Agrees with the byte count the progress badge shows.
    let stats = engine.stats(&h.id).unwrap();
    let missing = (FILE_SIZE as u64 - stats.file_downloaded) as f64 / FILE_SIZE as f64;
    let shown = pieces.iter().map(|&v| 255.0 - f64::from(v)).sum::<f64>() / (255.0 * 10.0);
    assert!(
        (missing - shown).abs() < 0.01,
        "missing {missing}, shown {shown}"
    );

    assert!(
        engine.file_pieces("9999/0", 10).is_err(),
        "unknown stream is an error"
    );

    // Subtitle sync reads the downloaded parts from this file: the one the torrent writes.
    let path = engine.file_path(&h.id).unwrap().expect("path once open");
    assert_eq!(
        path.canonicalize().unwrap(),
        dir.join(FILE_NAME).canonicalize().unwrap()
    );
    assert!(engine.file_path("9999/0").is_err());

    engine.shutdown().await;
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A backup source counts as ready only when the parts a player reads first are really
/// there (ADR 0052): here the damaged middle can't be fetched (no peers), the rest is on disk.
#[tokio::test(flavor = "multi_thread")]
async fn warming_reads_what_is_there_and_gives_up_on_missing_pieces() {
    let dir = temp_dir("warm");
    let tenth = FILE_SIZE as u64 / 10;
    let torrent = damaged_file(&dir, 4 * tenth as usize..6 * tenth as usize).await;

    let engine = RqbitEngine::start(config(&dir)).await.unwrap();
    let h = engine
        .start_stream_input(
            &TorrentInput::TorrentBytes(torrent),
            &FileHint::default(),
            None,
            false,
        )
        .await
        .unwrap();
    pieces_after_check(&engine, &h.id, 10).await;

    let wait = Duration::from_secs(5);
    let size = FILE_SIZE as u64;
    let edges = [0..tenth, size - tenth..size];
    assert!(engine.warm_stream(&h.id, &edges, wait).await.unwrap());
    let middle = [0..tenth, 5 * tenth..5 * tenth + 1000];
    let started = std::time::Instant::now();
    assert!(
        !engine
            .warm_stream(&h.id, &middle, Duration::from_secs(1))
            .await
            .unwrap()
    );
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "gives up at the timeout"
    );
    assert!(engine.warm_stream("9999/0", &edges, wait).await.is_err());

    engine.shutdown().await;
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}
