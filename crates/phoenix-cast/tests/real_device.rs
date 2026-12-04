//! Casts a file to a real Chromecast or DLNA TV and prints what it reports.
//!
//! ```powershell
//! $env:PHOENIX_TEST_DEVICE = "chromecast|192.168.1.50:8009|Chromecast"
//! $env:PHOENIX_TEST_FILE = "C:\path\to\video.mkv"
//! cargo test -p phoenix-cast --test real_device -- --ignored --nocapture
//! ```
//! Needs FFmpeg (`tools\fetch-ffmpeg.ps1`) for files the device can't play. The file is
//! converted from 102 s (`PHOENIX_TEST_START`) as the app would; `PHOENIX_TEST_SEEK=<secs>` seeks after 30 s.
//! `PHOENIX_TEST_CAST_URL` (+ `PHOENIX_TEST_CAST_TYPE`) casts a URL as it is instead.

use phoenix_cast::{CastController, CastDevice, CastDeviceKind, CastMedia, PhoenixCastManager};
use phoenix_transcode::{FfmpegTools, Transcoder};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "casts to the device in PHOENIX_TEST_DEVICE for a minute"]
#[allow(clippy::unwrap_used, clippy::expect_used)]
async fn casts_a_file_and_reports_what_the_device_does() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "phoenix_cast=debug,phoenix_transcode=debug".into()),
        )
        .try_init();
    let spec = std::env::var("PHOENIX_TEST_DEVICE").expect("PHOENIX_TEST_DEVICE");
    let file = std::env::var("PHOENIX_TEST_FILE").unwrap_or_default();
    let mut parts = spec.splitn(3, '|');
    let kind = match parts.next().unwrap() {
        "dlna" => CastDeviceKind::Dlna,
        _ => CastDeviceKind::Chromecast,
    };
    let address = parts.next().unwrap().to_owned();
    let model = parts.next().map(str::to_owned);
    let device = CastDevice {
        id: "test".into(),
        name: "Test device".into(),
        kind,
        address,
        model,
    };

    let manager = PhoenixCastManager::new().unwrap();
    // PHOENIX_TEST_CAST_URL: cast that URL as it is (PHOENIX_TEST_CAST_TYPE), no conversion.
    if let Ok(url) = std::env::var("PHOENIX_TEST_CAST_URL") {
        let media = CastMedia {
            url,
            title: "Phoenix test".into(),
            content_type: std::env::var("PHOENIX_TEST_CAST_TYPE")
                .unwrap_or_else(|_| "video/mp4".into()),
            ..CastMedia::default()
        };
        println!(
            "started: {:?}",
            manager.play(&device, &media).await.expect("play")
        );
        for second in 0..40 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            println!("{second:>2}s {:?}", manager.active_session());
        }
        manager.stop().await.unwrap();
        return;
    }
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/ffmpeg/windows-x64");
    let tools = FfmpegTools::in_dir(&repo)
        .or_else(FfmpegTools::locate)
        .expect("FFmpeg");
    manager.set_converter(Some(Arc::new(Transcoder::new(tools))));
    let media = CastMedia {
        // Only a conversion is reachable: the original is a local file.
        url: "http://127.0.0.1:9/original".into(),
        source_url: Some(file),
        title: "Phoenix test".into(),
        content_type: "video/x-matroska".into(),
        start_position_secs: Some(
            std::env::var("PHOENIX_TEST_START")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(102),
        ),
        ..CastMedia::default()
    };
    let started = manager.play(&device, &media).await.expect("play");
    println!("started: {started:?}");
    // PHOENIX_TEST_SEEK: after 30 s, seek there (seconds into the film) and watch on.
    let seek: Option<f32> = std::env::var("PHOENIX_TEST_SEEK")
        .ok()
        .and_then(|s| s.parse().ok());
    let watch = if seek.is_some() { 70 } else { 45 };
    for second in 0..watch {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if second == 30
            && let Some(to) = seek
        {
            println!("seeking to {to}");
            manager.seek(to).await.expect("seek");
        }
        let s = manager.active_session();
        println!("{second:>2}s {:?}", s.map(|s| (s.playing, s.position_secs)));
    }
    manager.stop().await.unwrap();
}
