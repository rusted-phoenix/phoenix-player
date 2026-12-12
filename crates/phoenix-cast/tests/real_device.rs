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

/// Loads what the Chromecast at `addr` plays once more, behind the app's back: the TV
/// gets a new media session and the app's id goes stale (as when the TV starts the video
/// anew by itself). Returns the (old, new) media session ids.
#[allow(clippy::unwrap_used, clippy::expect_used)]
fn reload_on_the_tv(addr: &str) -> (i32, i32) {
    use rust_cast::channels::media::{LoadOptions, Media, PlayerState, StreamType};
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (host, port) = addr.rsplit_once(':').unwrap();
    let device =
        rust_cast::CastDevice::connect_without_host_verification(host, port.parse().unwrap())
            .expect("connect");
    device.connection.connect("receiver-0").unwrap();
    let app = device
        .receiver
        .get_status()
        .unwrap()
        .applications
        .into_iter()
        .next()
        .expect("an app runs on the TV");
    device
        .connection
        .connect(app.transport_id.as_str())
        .unwrap();
    let entry = device
        .media
        .get_status(app.transport_id.as_str(), None)
        .unwrap()
        .entries
        .into_iter()
        .find(|e| e.player_state != PlayerState::Idle)
        .expect("a live media session");
    let old = entry.media_session_id;
    let playing = entry.media.expect("media");
    let media = Media {
        content_id: playing.content_id,
        content_type: playing.content_type,
        stream_type: StreamType::Buffered,
        duration: playing.duration,
        metadata: None,
    };
    let fmp4 = std::env::var("PHOENIX_TEST_FMP4")
        .is_ok()
        .then(|| "fmp4".to_owned());
    let options = LoadOptions {
        current_time: f64::from(entry.current_time.unwrap_or(0.0)),
        hls_segment_format: fmp4.clone(),
        hls_video_segment_format: fmp4,
        ..LoadOptions::default()
    };
    let status = device
        .media
        .load_with_opts(
            app.transport_id.as_str(),
            app.session_id.as_str(),
            &media,
            options,
        )
        .expect("reload on the TV");
    let new = status
        .entries
        .iter()
        .map(|e| e.media_session_id)
        .max()
        .unwrap();
    (old, new)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "casts PHOENIX_TEST_FILE to the Chromecast in PHOENIX_TEST_DEVICE for ~1.5 minutes"]
#[allow(clippy::unwrap_used, clippy::expect_used)]
async fn a_media_session_the_tv_replaced_is_followed() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "phoenix_cast=debug".into()),
        )
        .try_init();
    let spec = std::env::var("PHOENIX_TEST_DEVICE").expect("PHOENIX_TEST_DEVICE");
    let mut parts = spec.splitn(3, '|');
    let _kind = parts.next();
    let address = parts.next().unwrap().to_owned();
    let device = CastDevice {
        id: "test".into(),
        name: "Test device".into(),
        kind: CastDeviceKind::Chromecast,
        address: address.clone(),
        model: parts.next().map(str::to_owned),
    };
    let manager = PhoenixCastManager::new().unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/ffmpeg/windows-x64");
    let tools = FfmpegTools::in_dir(&repo)
        .or_else(FfmpegTools::locate)
        .expect("FFmpeg");
    manager.set_converter(Some(Arc::new(Transcoder::new(tools))));
    let media = CastMedia {
        url: "http://127.0.0.1:9/original".into(),
        source_url: Some(std::env::var("PHOENIX_TEST_FILE").expect("PHOENIX_TEST_FILE")),
        title: "Phoenix test".into(),
        content_type: "video/x-matroska".into(),
        start_position_secs: Some(60),
        ..CastMedia::default()
    };
    println!(
        "started: {:?}",
        manager.play(&device, &media).await.expect("play")
    );
    let watch = |label: &'static str, secs: u64| {
        let manager = manager.clone();
        async move {
            for second in 0..secs {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let s = manager.active_session();
                println!(
                    "{label} {second:>2}s {:?}",
                    s.map(|s| (s.playing, s.position_secs))
                );
            }
        }
    };
    // Until the TV plays.
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if manager
            .active_session()
            .and_then(|s| s.position_secs)
            .unwrap_or(0)
            > 62
        {
            break;
        }
    }
    watch("playing", 5).await;

    let (old, new) = tokio::task::spawn_blocking(move || reload_on_the_tv(&address))
        .await
        .unwrap();
    println!("TV media session replaced: {old} -> {new}");
    // PHOENIX_TEST_PAUSE_AT_ONCE: pause before a status poll sees the new session.
    if std::env::var("PHOENIX_TEST_PAUSE_AT_ONCE").is_err() {
        watch("after the TV's reload", 10).await;
    }

    manager
        .pause()
        .await
        .expect("pause with a stale media session id");
    println!("paused");
    watch("paused", 5).await;
    manager.resume().await.expect("resume");
    println!("resumed");
    watch("resumed", 6).await;
    manager.seek(400.0).await.expect("seek");
    println!("seeked to 400");
    watch("after seek", 15).await;
    manager.stop().await.unwrap();
}

/// Closes whatever app runs on the Chromecast at `addr`, as Back/Home on the TV remote does.
#[allow(clippy::unwrap_used, clippy::expect_used)]
fn close_the_app_on_the_tv(addr: &str) {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (host, port) = addr.rsplit_once(':').unwrap();
    let device =
        rust_cast::CastDevice::connect_without_host_verification(host, port.parse().unwrap())
            .expect("connect");
    device.connection.connect("receiver-0").unwrap();
    let app = device
        .receiver
        .get_status()
        .unwrap()
        .applications
        .into_iter()
        .next()
        .expect("an app runs on the TV");
    device
        .receiver
        .stop_app(app.session_id.as_str())
        .expect("close the app");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "casts PHOENIX_TEST_FILE to the Chromecast in PHOENIX_TEST_DEVICE for ~1.5 minutes"]
#[allow(clippy::unwrap_used, clippy::expect_used)]
async fn play_after_the_tv_closed_the_cast_starts_it_there_again() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "phoenix_cast=debug".into()),
        )
        .try_init();
    let spec = std::env::var("PHOENIX_TEST_DEVICE").expect("PHOENIX_TEST_DEVICE");
    let mut parts = spec.splitn(3, '|');
    let _kind = parts.next();
    let address = parts.next().unwrap().to_owned();
    let device = CastDevice {
        id: "test".into(),
        name: "Test device".into(),
        kind: CastDeviceKind::Chromecast,
        address: address.clone(),
        model: parts.next().map(str::to_owned),
    };
    let manager = PhoenixCastManager::new().unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/ffmpeg/windows-x64");
    let tools = FfmpegTools::in_dir(&repo)
        .or_else(FfmpegTools::locate)
        .expect("FFmpeg");
    manager.set_converter(Some(Arc::new(Transcoder::new(tools))));
    let media = CastMedia {
        url: "http://127.0.0.1:9/original".into(),
        source_url: Some(std::env::var("PHOENIX_TEST_FILE").expect("PHOENIX_TEST_FILE")),
        title: "Phoenix test".into(),
        content_type: "video/x-matroska".into(),
        start_position_secs: Some(60),
        ..CastMedia::default()
    };
    manager.play(&device, &media).await.expect("play");
    let state = |m: &PhoenixCastManager| m.active_session().map(|s| (s.playing, s.position_secs));
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if state(&manager).and_then(|s| s.1).unwrap_or(0) > 66 {
            break;
        }
    }
    println!("playing: {:?}", state(&manager));

    tokio::task::spawn_blocking(move || close_the_app_on_the_tv(&address))
        .await
        .unwrap();
    println!("closed the cast app on the TV");
    tokio::time::sleep(Duration::from_secs(5)).await;
    let closed = state(&manager);
    println!("after closing: {closed:?}");
    assert_eq!(
        closed.map(|s| s.0),
        Some(false),
        "the app should see the TV stopped"
    );

    let t = std::time::Instant::now();
    manager.pause().await.expect("pause with nothing on the TV");
    println!("pause took {:?}", t.elapsed());
    let t = std::time::Instant::now();
    manager
        .resume()
        .await
        .expect("play starts it on the TV again");
    println!("play took {:?}", t.elapsed());
    for second in 0..25 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        println!("again {second:>2}s {:?}", state(&manager));
    }
    let again = state(&manager);
    assert_eq!(again.map(|s| s.0), Some(true));
    assert!(again.and_then(|s| s.1).unwrap_or(0) > closed.and_then(|s| s.1).unwrap_or(0));
    manager.stop().await.unwrap();
}
