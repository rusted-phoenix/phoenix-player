//! ffprobe parsing against a captured probe, and (ignored) a real conversion through the
//! server with the bundled FFmpeg.
#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use phoenix_transcode::plan::{AudioAction, VideoAction, first_level, plan};
use phoenix_transcode::probe::parse_ffprobe_json;
use phoenix_transcode::{DeviceProfile, FfmpegTools, Level, Transcoder};
use std::path::{Path, PathBuf};

const FIXTURE: &str = include_str!("fixtures/ffprobe_mkv_hevc10_ac3.json");

#[test]
fn reads_a_captured_ffprobe_report() {
    let info = parse_ffprobe_json(FIXTURE).unwrap();
    assert_eq!(info.format_name, "matroska,webm");
    assert!((info.duration_secs.unwrap() - 20.0).abs() < 0.1);
    let video = info.video.as_ref().unwrap();
    assert_eq!((video.codec.as_str(), video.height), ("hevc", 720));
    assert!(video.is_10bit_420() && !video.is_8bit_420() && !video.is_hdr());
    assert_eq!(info.audio.len(), 2);
    let main = info.main_audio().unwrap();
    assert_eq!((main.index, main.codec.as_str()), (1, "ac3"));

    // An older Chromecast: video converted, AC3 converted.
    let cc = DeviceProfile::chromecast(Some("Chromecast"));
    assert_eq!(first_level(Some(&info), &cc), Level::Remux);
    let p = plan(Level::Remux, Some(&info), &cc).unwrap();
    assert_eq!(p.video, VideoAction::Encode { tonemap: false });
    assert_eq!(p.audio, AudioAction::Encode);
    // A DLNA TV: HEVC and AC3 copied into MPEG-TS first.
    let p = plan(Level::Remux, Some(&info), &DeviceProfile::dlna()).unwrap();
    assert_eq!((p.video, p.audio), (VideoAction::Copy, AudioAction::Copy));
}

fn tools() -> Option<FfmpegTools> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/ffmpeg/windows-x64");
    FfmpegTools::in_dir(&repo).or_else(FfmpegTools::locate)
}

/// Makes a 20 s HEVC 10-bit + AC3 MKV (test pattern) in a temp folder.
async fn sample(tools: &FfmpegTools) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("phoenix-transcode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("sample.mkv");
    let ok = tokio::process::Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", "testsrc2=s=1280x720:r=24:d=20"])
        .args(["-f", "lavfi", "-i", "sine=f=440:d=20"])
        .args([
            "-c:v",
            "libx265",
            "-pix_fmt",
            "yuv420p10le",
            "-x265-params",
            "log-level=error",
        ])
        .args(["-c:a", "ac3"])
        .arg(&out)
        .status()
        .await
        .unwrap()
        .success();
    assert!(ok, "could not make the sample");
    out
}

#[tokio::test]
#[ignore = "runs the bundled FFmpeg (tools/fetch-ffmpeg.ps1) for a few seconds"]
async fn converts_for_an_old_chromecast_and_a_dlna_tv() {
    let tools = tools().expect("FFmpeg not found; run tools/fetch-ffmpeg.ps1");
    let file = sample(&tools).await;
    let tc = Transcoder::new(tools.clone());
    let source = file.to_string_lossy().into_owned();
    let info = tc.probe(&source).await.unwrap();
    let http = reqwest::Client::new();
    let host = "127.0.0.1".parse().unwrap();

    {
        let (profile, ext) = (DeviceProfile::dlna(), "ts");
        let p = plan(Level::Full, Some(&info), &profile).unwrap();
        let vtt = "WEBVTT\n\n00:00:12.000 --> 00:00:14.000\nHello".to_owned();
        let job = tc.register(source.clone(), p, Some(vtt)).await.unwrap();
        let url = tc.stream_url(job, 10, host).await.unwrap();
        assert!(url.ends_with(&format!("/10/video.{ext}")));

        let head = http.head(&url).send().await.unwrap();
        assert_eq!(head.status(), 200);
        let bytes = http.get(&url).send().await.unwrap().bytes().await.unwrap();
        assert!(bytes.len() > 50_000, "{} bytes", bytes.len());

        // What came out: H.264 8-bit + AAC, ~10 s long (started at 10 s of 20).
        let out = file.with_extension(format!("out.{ext}"));
        std::fs::write(&out, &bytes).unwrap();
        let got = tc.probe(&out.to_string_lossy()).await.unwrap();
        let v = got.video.as_ref().unwrap();
        assert_eq!(v.codec, "h264");
        assert!(v.is_8bit_420(), "{:?}", v.pix_fmt);
        assert_eq!(got.main_audio().unwrap().codec, "aac");

        let sub = tc.subtitle_url(job, 10, host).await.unwrap();
        let sub = http.get(&sub).send().await.unwrap().text().await.unwrap();
        assert!(sub.contains("00:00:02.000 --> 00:00:04.000"), "{sub}");
        tc.release(job);
        assert_eq!(http.get(&url).send().await.unwrap().status(), 404);
    }
    println!("encoder: {:?}", tc.encoder().await.unwrap());
}

/// Fetches an HLS conversion until its playlist ends; returns the init segment (if
/// any) followed by every segment, and the playlist.
async fn fetch_hls(http: &reqwest::Client, url: &str) -> (Vec<u8>, String) {
    let base = url.rsplit_once('/').unwrap().0.to_owned();
    for _ in 0..240 {
        let playlist = http.get(url).send().await.unwrap().text().await.unwrap();
        if playlist.contains("#EXT-X-ENDLIST") {
            let mut bytes = Vec::new();
            let init = playlist
                .lines()
                .find_map(|l| l.strip_prefix("#EXT-X-MAP:URI=\""))
                .map(|l| l.trim_end_matches('"').to_owned());
            let files = init.into_iter().chain(
                playlist
                    .lines()
                    .filter(|l| !l.starts_with('#') && !l.is_empty())
                    .map(str::to_owned),
            );
            for file in files {
                let got = http.get(format!("{base}/{file}")).send().await.unwrap();
                assert_eq!(got.status(), 200, "{file}");
                bytes.extend_from_slice(&got.bytes().await.unwrap());
            }
            return (bytes, playlist);
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    panic!("the playlist never ended");
}

#[tokio::test]
#[ignore = "runs the bundled FFmpeg (tools/fetch-ffmpeg.ps1) for a few seconds"]
async fn a_chromecast_gets_hls_from_the_start_it_asked_for() {
    let tools = tools().expect("FFmpeg not found; run tools/fetch-ffmpeg.ps1");
    let file = sample(&tools).await;
    let work = file.with_file_name("hls-work");
    let tc = Transcoder::new(tools.clone()).with_work_dir(work.clone());
    let source = file.to_string_lossy().into_owned();
    let info = tc.probe(&source).await.unwrap();
    let http = reqwest::Client::new();
    let host = "127.0.0.1".parse().unwrap();

    // An old Chromecast: H.264 in MPEG-TS segments. A Google TV one: HEVC copied into
    // fragmented MP4 segments.
    for (profile, level, codec, ext) in [
        (
            DeviceProfile::chromecast(Some("Chromecast")),
            Level::Full,
            "h264",
            "ts",
        ),
        (
            DeviceProfile::chromecast(Some("Chromecast with Google TV")),
            Level::Remux,
            "hevc",
            "mp4",
        ),
    ] {
        let p = plan(level, Some(&info), &profile).unwrap();
        let job = tc.register(source.clone(), p, None).await.unwrap();
        let url = tc.stream_url(job, 10, host).await.unwrap();
        assert!(url.ends_with("/10/video.m3u8"), "{url}");
        let (bytes, playlist) = fetch_hls(&http, &url).await;
        assert!(
            playlist.contains("#EXT-X-START:TIME-OFFSET=0"),
            "{playlist}"
        );
        assert!(
            playlist.contains("#EXT-X-PLAYLIST-TYPE:EVENT"),
            "{playlist}"
        );
        // Converted video is cut every 4 s at the forced key frames; a copy only where
        // the original has key frames.
        if level == Level::Full {
            assert!(playlist.matches("#EXTINF").count() >= 3, "{playlist}");
        }

        let out = file.with_extension(format!("hls.{ext}"));
        std::fs::write(&out, &bytes).unwrap();
        let got = tc.probe(&out.to_string_lossy()).await.unwrap();
        assert_eq!(got.video.as_ref().unwrap().codec, codec);
        assert_eq!(got.main_audio().unwrap().codec, "aac");
        // From 10 s of 20. A copy starts at the key frame before 10 s (here 0 s).
        let secs = got.duration_secs.unwrap();
        let expected = if level == Level::Full {
            8.0..=12.5
        } else {
            8.0..=20.5
        };
        assert!(expected.contains(&secs), "{secs} s");

        // Released: ffmpeg stops and its folder goes.
        tc.release(job);
        assert_eq!(http.get(&url).send().await.unwrap().status(), 404);
        let mut left = 1;
        for _ in 0..20 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            left = std::fs::read_dir(&work)
                .unwrap()
                .flatten()
                .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten())
                .count();
            if left == 0 {
                break;
            }
        }
        assert_eq!(left, 0, "conversion folder left behind");
    }
}

#[tokio::test]
async fn serves_the_subtitle_as_vtt_and_srt_and_tells_a_samsung_tv() {
    // No FFmpeg needed: subtitle routes and HEAD never start a conversion.
    let tools = FfmpegTools {
        ffmpeg: PathBuf::from("no-such-ffmpeg"),
        ffprobe: PathBuf::from("no-such-ffprobe"),
    };
    let tc = Transcoder::new(tools);
    let info = parse_ffprobe_json(FIXTURE).unwrap();
    let p = plan(Level::Full, Some(&info), &DeviceProfile::dlna()).unwrap();
    let vtt = "WEBVTT\n\n00:00:12.000 --> 00:00:14.000\nHello".to_owned();
    let job = tc.register("file.mkv".into(), p, Some(vtt)).await.unwrap();
    let host = "127.0.0.1".parse().unwrap();
    let http = reqwest::Client::new();

    let vtt_url = tc.subtitle_url(job, 10, host).await.unwrap();
    let srt_url = vtt_url.replace("/sub.vtt", "/sub.srt");
    let srt = http
        .get(&srt_url)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(srt, "1\n00:00:02,000 --> 00:00:04,000\nHello\n\n");

    let video = tc.stream_url(job, 10, host).await.unwrap();
    let head = http
        .head(&video)
        .header("getCaptionInfo.sec", "1")
        .send()
        .await
        .unwrap();
    assert_eq!(
        head.headers()
            .get("captioninfo.sec")
            .unwrap()
            .to_str()
            .unwrap(),
        srt_url
    );

    // Subtitle switched off: no file, no header.
    tc.set_subtitle(job, None);
    assert_eq!(http.get(&srt_url).send().await.unwrap().status(), 404);
    let head = http
        .head(&video)
        .header("getCaptionInfo.sec", "1")
        .send()
        .await
        .unwrap();
    assert!(head.headers().get("captioninfo.sec").is_none());
    tc.release(job);
}
