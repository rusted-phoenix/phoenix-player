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
async fn a_chromecast_gets_a_growing_playlist_of_copied_video() {
    let tools = tools().expect("FFmpeg not found; run tools/fetch-ffmpeg.ps1");
    let file = sample(&tools).await;
    let work = file.with_file_name("hls-work");
    let tc = Transcoder::new(tools.clone()).with_work_dir(work.clone());
    let source = file.to_string_lossy().into_owned();
    let info = tc.probe(&source).await.unwrap();
    let http = reqwest::Client::new();
    let host = "127.0.0.1".parse().unwrap();

    // A Google TV Chromecast: HEVC copied into fragmented MP4 segments, as a growing
    // playlist from the start asked for (copied video can't be cut anywhere else).
    // Re-encoded video is a whole-film playlist instead (next test).
    {
        let (profile, level, codec, ext) = (
            DeviceProfile::chromecast(Some("Chromecast with Google TV")),
            Level::Remux,
            "hevc",
            "mp4",
        );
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

/// Where the first stream of the media file at `path` starts, in seconds.
async fn start_time(tools: &FfmpegTools, path: &Path) -> f64 {
    let out = tokio::process::Command::new(&tools.ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=start_time",
        ])
        .args(["-of", "csv=p=0"])
        .arg(path)
        .output()
        .await
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

#[tokio::test]
#[ignore = "runs the bundled FFmpeg (tools/fetch-ffmpeg.ps1) for a few seconds"]
async fn a_converted_film_is_one_playlist_the_device_seeks_in() {
    let tools = tools().expect("FFmpeg not found; run tools/fetch-ffmpeg.ps1");
    let file = sample(&tools).await;
    let work = file.with_file_name("film-work");
    let tc = Transcoder::new(tools.clone()).with_work_dir(work.clone());
    let source = file.to_string_lossy().into_owned();
    let info = tc.probe(&source).await.unwrap();
    let http = reqwest::Client::new();
    let host = "127.0.0.1".parse().unwrap();

    let p = plan(
        Level::Full,
        Some(&info),
        &DeviceProfile::chromecast(Some("Chromecast")),
    )
    .unwrap();
    assert!(p.whole_film());
    let job = tc.register(source.clone(), p, None).await.unwrap();
    // Resuming at 12 s: the playlist is still the whole 20 s film.
    let url = tc.stream_url(job, 12, host).await.unwrap();
    let playlist = http.get(&url).send().await.unwrap().text().await.unwrap();
    assert!(playlist.contains("#EXT-X-PLAYLIST-TYPE:VOD"), "{playlist}");
    assert!(playlist.contains("#EXT-X-ENDLIST"), "{playlist}");
    assert_eq!(playlist.matches("#EXTINF").count(), 5, "{playlist}");
    let base = url.rsplit_once('/').unwrap().0.to_owned();

    // Starts at 12 s (segment 3), seeks back to the start, then on to the end: every
    // segment carries the film's own time (+ MPEG-TS's 1.4 s), whichever run made it.
    for n in [3_u64, 0, 1, 4, 2] {
        let got = http
            .get(format!("{base}/seg{n:05}.ts"))
            .send()
            .await
            .unwrap();
        assert_eq!(got.status(), 200, "segment {n}");
        let out = file.with_file_name(format!("film-seg{n}.ts"));
        std::fs::write(&out, got.bytes().await.unwrap()).unwrap();
        let start = start_time(&tools, &out).await;
        let expected = (n * 4) as f64 + 1.4;
        assert!(
            (start - expected).abs() < 0.3,
            "segment {n} starts at {start}"
        );
    }
    // Past the end.
    let past = http
        .get(format!("{base}/seg00005.ts"))
        .send()
        .await
        .unwrap();
    assert_eq!(past.status(), 404);

    tc.release(job);
    assert_eq!(http.get(&url).send().await.unwrap().status(), 404);
    let mut left = 1;
    for _ in 0..40 {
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

/// Makes a 12 s 1440p H.264 10-bit HDR (PQ) + AC3 MKV, which no Chromecast plays as
/// it is, in a temp folder.
async fn hdr_sample(tools: &FfmpegTools) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("phoenix-transcode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("hdr.mkv");
    let ok = tokio::process::Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", "testsrc2=s=2560x1440:r=24:d=12"])
        .args(["-f", "lavfi", "-i", "sine=f=440:d=12"])
        .args(["-c:v", "libx264", "-preset", "ultrafast"])
        .args(["-pix_fmt", "yuv420p10le", "-color_primaries", "bt2020"])
        .args(["-color_trc", "smpte2084", "-colorspace", "bt2020nc"])
        .args(["-c:a", "ac3"])
        .arg(&out)
        .status()
        .await
        .unwrap()
        .success();
    assert!(ok, "could not make the HDR sample");
    out
}

/// One stream entry of ffprobe's report on `path`.
async fn probe_entry(tools: &FfmpegTools, path: &Path, stream: &str, entry: &str) -> String {
    let out = tokio::process::Command::new(&tools.ffprobe)
        .args(["-v", "error", "-select_streams", stream])
        .args([
            "-show_entries",
            &format!("stream={entry}"),
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .await
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

#[tokio::test]
#[ignore = "runs the bundled FFmpeg with this machine's graphics card for a minute"]
async fn a_4k_hdr_conversion_is_one_playlist_of_mp4_segments_on_the_film_clock() {
    let tools = tools().expect("FFmpeg not found; run tools/fetch-ffmpeg.ps1");
    let file = hdr_sample(&tools).await;
    let work = file.with_file_name("hdr-work");
    let tc = Transcoder::new(tools.clone()).with_work_dir(work);
    if !tc.hevc_output().await {
        println!("this machine's encoder writes no HEVC Main 10; nothing to test");
        return;
    }
    let source = file.to_string_lossy().into_owned();
    let info = tc.probe(&source).await.unwrap();
    let gtv = DeviceProfile::chromecast(Some("Chromecast with Google TV")).with_hevc_output(true);
    let p = plan(Level::Remux, Some(&info), &gtv).unwrap();
    assert_eq!(p.video, VideoAction::EncodeHevc);
    assert!(p.whole_film() && p.hls_fmp4());
    let job = tc.register(source.clone(), p, None).await.unwrap();
    let http = reqwest::Client::new();
    // Resuming at 8 s (segment 2), then back to the start.
    let url = tc
        .stream_url(job, 8, "127.0.0.1".parse().unwrap())
        .await
        .unwrap();
    let playlist = http.get(&url).send().await.unwrap().text().await.unwrap();
    assert!(
        playlist.contains("#EXT-X-MAP:URI=\"init.mp4\""),
        "{playlist}"
    );
    assert_eq!(playlist.matches(".m4s").count(), 3, "{playlist}");
    let base = url.rsplit_once('/').unwrap().0.to_owned();
    let get = |name: String| {
        let http = http.clone();
        async move {
            let got = http.get(name).send().await.unwrap();
            assert_eq!(got.status(), 200);
            got.bytes().await.unwrap().to_vec()
        }
    };
    let init = get(format!("{base}/init.mp4")).await;
    for n in [2_u64, 0, 1] {
        let seg = get(format!("{base}/seg{n:05}.m4s")).await;
        let out = file.with_file_name(format!("hdr-seg{n}.mp4"));
        std::fs::write(&out, [init.as_slice(), seg.as_slice()].concat()).unwrap();
        let start = start_time(&tools, &out).await;
        let expected = (n * 4) as f64;
        assert!(
            (start - expected).abs() < 0.2,
            "segment {n} starts at {start}"
        );
        let video = probe_entry(&tools, &out, "v:0", "codec_name,profile,height").await;
        assert!(video.starts_with("hevc,Main 10,1440"), "{video}");
        let colour = probe_entry(&tools, &out, "v:0", "color_transfer,color_primaries").await;
        assert_eq!(colour, "smpte2084,bt2020");
        let audio_start: f64 = probe_entry(&tools, &out, "a:0", "start_time")
            .await
            .parse()
            .unwrap();
        assert!(
            (audio_start - expected).abs() < 0.2,
            "segment {n} audio starts at {audio_start}"
        );
    }

    // An HLS player (ffmpeg's) through the whole film: one clock, no jumps.
    let out = tokio::process::Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-loglevel", "warning", "-i", &url])
        .args(["-f", "null", "-"])
        .output()
        .await
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{log}");
    assert!(
        !log.contains("Non-monoton") && !log.contains("discontinuity"),
        "{log}"
    );
    tc.release(job);
}

/// Seconds a segment of the conversion at `url`'s folder takes to arrive.
async fn time_segment(http: &reqwest::Client, base: &str, n: u64) -> f64 {
    let at = std::time::Instant::now();
    let got = http
        .get(format!("{base}/seg{n:05}.ts"))
        .send()
        .await
        .unwrap();
    assert_eq!(got.status(), 200, "segment {n}");
    assert!(
        got.bytes().await.unwrap().len() > 10_000,
        "segment {n} is empty"
    );
    at.elapsed().as_secs_f64()
}

/// `$env:PHOENIX_TEST_FILE = "<a long film>"` (re-encoded for an H.264-only
/// Chromecast): resume at 19:00, play on, seek back to the start and near the end,
/// printing how long each segment takes.
#[tokio::test]
#[ignore = "converts PHOENIX_TEST_FILE with the bundled FFmpeg"]
async fn a_real_film_is_served_from_wherever_the_device_seeks() {
    let Ok(file) = std::env::var("PHOENIX_TEST_FILE") else {
        return;
    };
    let tools = tools().expect("FFmpeg not found; run tools/fetch-ffmpeg.ps1");
    let tc = Transcoder::new(tools);
    let info = tc.probe(&file).await.unwrap();
    let p = plan(
        Level::Full,
        Some(&info),
        &DeviceProfile::chromecast(Some("Chromecast")),
    )
    .unwrap();
    assert!(p.whole_film());
    let last = p.segment_count() - 1;
    let job = tc.register(file, p, None).await.unwrap();
    let url = tc
        .stream_url(job, 1140, "127.0.0.1".parse().unwrap())
        .await
        .unwrap();
    let http = reqwest::Client::new();
    let at = std::time::Instant::now();
    let playlist = http.get(&url).send().await.unwrap().text().await.unwrap();
    println!(
        "playlist: {:.2} s, {} segments",
        at.elapsed().as_secs_f64(),
        last + 1
    );
    let base = url.rsplit_once('/').unwrap().0.to_owned();
    assert!(playlist.contains(&format!("seg{last:05}.ts")));
    for (what, n) in [
        ("resume at 19:00", 285),
        ("next", 286),
        ("next", 287),
        ("seek back to 0:00", 0),
        ("next", 1),
        ("seek +8 s", 3),
        ("seek near the end", last - 2),
        ("last segment", last),
    ] {
        println!(
            "{what:<32} seg {n:>5}: {:.2} s",
            time_segment(&http, &base, n).await
        );
    }

    // An HLS player (ffmpeg's) from 18:52: segments 283-284 from a new run, 285-287
    // from the first one, then on. The film's clock runs straight through.
    let out = tokio::process::Command::new(&tc.tools().ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "warning",
            "-ss",
            "1132",
            "-i",
            &url,
        ])
        .args(["-t", "30", "-f", "null", "-"])
        .output()
        .await
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    println!("player log: {}", log.trim());
    assert!(out.status.success());
    assert!(
        !log.contains("Non-monoton") && !log.contains("discontinuity"),
        "{log}"
    );
    tc.release(job);
}
