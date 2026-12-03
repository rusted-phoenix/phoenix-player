//! Opt-in live check of the VPN kill switch and bitrate read-ahead against a real swarm.
//!
//! ```powershell
//! $env:PHOENIX_TEST_MAGNET = "<magnet of a legal, well-seeded single-file video>"
//! cargo test -p phoenix-torrent --test engine_live -- --ignored --nocapture
//! ```
//!
//! The kill switch is exercised with an interface name that doesn't exist, so the
//! machine's real network adapters are never touched.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use phoenix_core::FileHint;
use phoenix_torrent::{
    EngineConfig, RqbitEngine, StreamState, TorrentEngine, TorrentError, list_network_interfaces,
};
use std::time::{Duration, Instant};

async fn wait_for(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(
            start.elapsed() < Duration::from_secs(secs),
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    println!("ok: {what} after {:.1}s", start.elapsed().as_secs_f64());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "downloads from a live swarm; set PHOENIX_TEST_MAGNET"]
async fn kill_switch_and_readahead_live() {
    let magnet = std::env::var("PHOENIX_TEST_MAGNET").expect("set PHOENIX_TEST_MAGNET");
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,phoenix_torrent=debug".into()),
        )
        .try_init();
    let ifaces = list_network_interfaces();
    for i in &ifaces {
        println!("iface {:?} up={} {:?}", i.name, i.is_up, i.addresses);
    }
    assert!(ifaces.iter().any(|i| i.is_up), "no interface is up");

    let dir = std::env::temp_dir().join(format!("phoenix-engine-live-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let engine = RqbitEngine::start(EngineConfig::new(&dir)).await.unwrap();
    let hint = FileHint::default();

    // Kill switch on a missing interface refuses new streams before anything is added.
    engine.set_kill_switch(Some("phoenix-no-such-interface".into()));
    let refused = engine.start_stream(&magnet, &hint, None).await;
    assert!(
        matches!(refused, Err(TorrentError::KillSwitch(_))),
        "{refused:?}"
    );
    engine.set_kill_switch(None);

    let h = engine.start_stream(&magnet, &hint, None).await.unwrap();
    println!("streaming {} ({} bytes)", h.file.path, h.file.size);
    // Pretend the video is short so its bitrate is high and read-ahead opens shadows.
    engine.set_stream_duration(&h.id, 30.0);

    // Read 8 MiB from a third into the file through the HTTP server (activates read-ahead).
    let start = h.file.size / 3;
    let client = reqwest::Client::new();
    let resp = client
        .get(&h.url)
        .header("Range", format!("bytes={start}-"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 206);
    let mut resp = resp;
    let mut got = 0usize;
    let t = Instant::now();
    while got < 8 * 1024 * 1024 {
        let chunk = tokio::time::timeout(Duration::from_secs(120), resp.chunk())
            .await
            .expect("stream stalled")
            .unwrap()
            .expect("body ended early");
        got += chunk.len();
    }
    println!(
        "ok: read {got} bytes at offset {start} in {:.1}s",
        t.elapsed().as_secs_f64()
    );
    let before = engine.stats(&h.id).unwrap().file_downloaded;

    // Interface "goes down": everything pauses and new streams are refused.
    engine.set_kill_switch(Some("phoenix-no-such-interface".into()));
    wait_for("kill switch trip + pause", 10, || {
        engine.kill_switch_status().tripped
            && engine.stats(&h.id).unwrap().state == StreamState::Paused
    })
    .await;
    assert!(matches!(
        engine.start_stream(&magnet, &hint, None).await,
        Err(TorrentError::KillSwitch(_))
    ));

    // "Back up": the torrent it paused resumes and keeps downloading.
    engine.set_kill_switch(None);
    wait_for("kill switch reset + resume", 10, || {
        !engine.kill_switch_status().tripped
            && engine.stats(&h.id).unwrap().state == StreamState::Live
    })
    .await;
    drop(resp);
    wait_for("download continues", 120, || {
        engine.stats(&h.id).unwrap().file_downloaded > before
    })
    .await;

    engine.stop_stream(&h.id, true).await.unwrap();
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file that doesn't fit is refused right after its metadata arrives, before
/// any data is written, with the sizes the app shows.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "fetches metadata from a live swarm; set PHOENIX_TEST_MAGNET"]
async fn refuses_a_file_that_does_not_fit_live() {
    let magnet = std::env::var("PHOENIX_TEST_MAGNET").expect("set PHOENIX_TEST_MAGNET");
    let dir = std::env::temp_dir().join(format!("phoenix-engine-space-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut config = EngineConfig::new(&dir);
    // A reserve bigger than any drive: nothing fits.
    config.storage_reserve_bytes = u64::MAX / 4;
    let engine = RqbitEngine::start(config).await.unwrap();
    let space = engine.storage_space();
    assert!(space.free_bytes.is_some_and(|f| f > 0), "{space:?}");
    for free_space in [false, true] {
        let refused = engine
            .start_stream_input(
                &phoenix_torrent::TorrentInput::Magnet(magnet.clone()),
                &FileHint::default(),
                None,
                free_space,
            )
            .await;
        match refused {
            Err(TorrentError::NotEnoughSpace { needed, available }) => {
                println!(
                    "ok: refused (free_space={free_space}), needed {needed}, available {available}"
                );
                assert!(needed > 0);
                assert_eq!(available, 0);
            }
            other => panic!("expected NotEnoughSpace, got {other:?}"),
        }
    }
    assert!(engine.list_managed().is_empty(), "nothing was added");
    engine.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
