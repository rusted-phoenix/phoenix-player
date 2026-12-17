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
    assert_eq!(
        (main.index, main.codec.as_str(), main.channels),
        (1, "ac3", 1)
    );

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

/// The program the test helpers run for `tool`. Where FFmpeg is linked into the app
/// (`tool` is a bare name, nothing to run), `PHOENIX_TEST_PROGRAMS` names a folder
/// holding `ffmpeg` and `ffprobe` programs for the helpers.
fn program(tool: &Path) -> PathBuf {
    match std::env::var_os("PHOENIX_TEST_PROGRAMS") {
        Some(dir) if tool.parent().is_none_or(|p| p.as_os_str().is_empty()) => {
            Path::new(&dir).join(tool)
        }
        _ => tool.to_path_buf(),
    }
}

/// Makes a 20 s HEVC 10-bit + AC3 MKV (test pattern) in a temp folder.
/// `PHOENIX_TEST_SAMPLE` names one made elsewhere instead (Android's FFmpeg has no HEVC
/// or AC3 encoder).
async fn sample(tools: &FfmpegTools) -> PathBuf {
    if let Some(made) = std::env::var_os("PHOENIX_TEST_SAMPLE") {
        return PathBuf::from(made);
    }
    let dir = std::env::temp_dir().join(format!("phoenix-transcode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("sample.mkv");
    let ok = tokio::process::Command::new(program(&tools.ffmpeg))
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
        // The stream's clock starts at 0 (plus the 1.4 s MPEG-TS adds).
        let at = start_time(&tools, &out).await;
        assert!((at - 1.4).abs() < 0.1, "starts at {at}");

        // A DLNA time seek 5 s into that stream: converted from 0:15 of the film, on
        // the stream's clock, and said so.
        let seeked = http
            .get(&url)
            .header("TimeSeekRange.dlna.org", "npt=0:00:05.000-")
            .send()
            .await
            .unwrap();
        assert_eq!(seeked.status(), 200);
        let answer = seeked.headers()["timeseekrange.dlna.org"].to_str().unwrap();
        assert!(answer.starts_with("npt=5.000-10.0"), "{answer}");
        let features = seeked.headers()["contentfeatures.dlna.org"]
            .to_str()
            .unwrap();
        assert!(features.starts_with("DLNA.ORG_OP=10;"), "{features}");
        let bytes = seeked.bytes().await.unwrap();
        std::fs::write(&out, &bytes).unwrap();
        let at = start_time(&tools, &out).await;
        assert!((at - 6.4).abs() < 0.1, "starts at {at}");
        let audio: f64 = probe_entry(&tools, &out, "a:0", "start_time")
            .await
            .parse()
            .unwrap();
        assert!((audio - at).abs() < 0.1, "audio starts at {audio}");
        let late = http
            .get(&url)
            .header("TimeSeekRange.dlna.org", "npt=11-")
            .send()
            .await
            .unwrap();
        assert_eq!(late.status(), 416);
        assert_eq!(tc.time_seeks(job).map(|(n, _)| n), Some(1));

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
    let mut info = tc.probe(&source).await.unwrap();
    // Without the file's key frames (no index), copied video keeps a growing playlist.
    info.keyframes = None;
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
    let out = tokio::process::Command::new(program(&tools.ffprobe))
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

/// Loudness (RMS, dBFS) of the first 1024 audio samples of `path`: the samples' own
/// sound, or about -100 for the silent frame an AAC encoder starts with.
async fn first_audio_frame_db(tools: &FfmpegTools, path: &Path) -> f64 {
    let out = tokio::process::Command::new(program(&tools.ffmpeg))
        .args(["-hide_banner", "-nostats", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-af"])
        .arg("atrim=end_sample=1024,astats=measure_overall=RMS_level:measure_perchannel=none")
        .args(["-f", "null", "-"])
        .output()
        .await
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    log.lines()
        .find_map(|l| l.split("RMS level dB:").nth(1))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(f64::NEG_INFINITY)
}

/// Audio packet times (seconds) of `path`, in file order.
async fn audio_packet_times(tools: &FfmpegTools, path: &Path) -> Vec<f64> {
    let out = tokio::process::Command::new(program(&tools.ffprobe))
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "packet=pts_time",
        ])
        .args(["-of", "csv=p=0"])
        .arg(path)
        .output()
        .await
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .collect()
}

/// ffmpeg complained about timestamps going backwards ("Non-monotonic DTS" from the
/// tool, "non monotonically increasing dts" from a muxer) or a jump.
fn timestamp_trouble(log: &str) -> bool {
    let log = log.to_lowercase();
    log.contains("monoton") || log.contains("discontinuity")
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
    // segment carries the film's own time (+ 2.4 s), whichever run made it.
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
        let expected = (n * 4) as f64 + 2.4;
        assert!(
            (start - expected).abs() < 0.3,
            "segment {n} starts at {start}"
        );
    }
    // The first segment of each run (3, then 0) opens with the film's sound, not the
    // AAC encoder's silent start-up frame (the sample is a steady tone).
    for n in [3_u64, 0] {
        let db =
            first_audio_frame_db(&tools, &file.with_file_name(format!("film-seg{n}.ts"))).await;
        assert!(db > -40.0, "segment {n} opens with {db} dB");
    }
    // Played on from segment 2 (the run from 0) into 3 (the run from 3): the sound runs
    // straight through, no frame repeated.
    let joined = file.with_file_name("film-join.ts");
    let bytes = [
        std::fs::read(file.with_file_name("film-seg2.ts")).unwrap(),
        std::fs::read(file.with_file_name("film-seg3.ts")).unwrap(),
    ]
    .concat();
    std::fs::write(&joined, bytes).unwrap();
    let times = audio_packet_times(&tools, &joined).await;
    assert!(times.len() > 100, "{times:?}");
    assert!(
        times.windows(2).all(|w| w[1] > w[0]),
        "audio goes back where the runs meet: {times:?}"
    );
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
    let ok = tokio::process::Command::new(program(&tools.ffmpeg))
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
    let out = tokio::process::Command::new(program(&tools.ffprobe))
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
        let expected = (n * 4) as f64 + 1.4;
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
        // Segments 2 and 0 start runs: they open with sound, not the encoder's silence.
        if n != 1 {
            let db = first_audio_frame_db(&tools, &out).await;
            assert!(db > -40.0, "segment {n} opens with {db} dB");
        }
    }

    // An HLS player (ffmpeg's) through the whole film: one clock, no jumps.
    let out = tokio::process::Command::new(program(&tools.ffmpeg))
        .args(["-hide_banner", "-loglevel", "warning", "-i", &url])
        .args(["-f", "null", "-"])
        .output()
        .await
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{log}");
    assert!(!timestamp_trouble(&log), "{log}");
    tc.release(job);
}

/// Makes a 20 s MKV of `codec` video (key frames every 55 frames, so at uneven times,
/// with B-frames) + AC3 in a temp folder.
async fn copy_sample(tools: &FfmpegTools, codec: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("phoenix-transcode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join(format!("copy-{codec}.mkv"));
    let mut cmd = tokio::process::Command::new(program(&tools.ffmpeg));
    cmd.args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", "testsrc2=s=1280x720:r=24:d=20"])
        .args(["-f", "lavfi", "-i", "sine=f=440:d=20"]);
    if codec == "hevc" {
        cmd.args(["-c:v", "libx265", "-pix_fmt", "yuv420p10le"])
            .args([
                "-x265-params",
                "keyint=55:min-keyint=55:scenecut=0:log-level=error",
            ]);
    } else {
        cmd.args([
            "-c:v",
            "libx264",
            "-g",
            "55",
            "-keyint_min",
            "55",
            "-sc_threshold",
            "0",
        ]);
    }
    let ok = cmd
        .args(["-c:a", "ac3"])
        .arg(&out)
        .status()
        .await
        .unwrap()
        .success();
    assert!(ok, "could not make the {codec} sample");
    out
}

#[tokio::test]
#[ignore = "runs the bundled FFmpeg (tools/fetch-ffmpeg.ps1) for a few seconds"]
async fn copied_video_is_one_playlist_cut_at_the_film_s_own_key_frames() {
    let tools = tools().expect("FFmpeg not found; run tools/fetch-ffmpeg.ps1");
    let http = reqwest::Client::new();
    // H.264 for an older Chromecast (MPEG-TS), HEVC for a Google TV (fragmented MP4).
    for (codec, model) in [
        ("h264", "Chromecast"),
        ("hevc", "Chromecast with Google TV"),
    ] {
        let file = copy_sample(&tools, codec).await;
        let tc = Transcoder::new(tools.clone()).with_work_dir(file.with_file_name("copy-work"));
        let source = file.to_string_lossy().into_owned();
        let info = tc.probe(&source).await.unwrap();
        assert!(
            info.keyframes.as_ref().is_some_and(|k| k.len() >= 8),
            "{codec}"
        );
        let p = plan(
            Level::Remux,
            Some(&info),
            &DeviceProfile::chromecast(Some(model)),
        )
        .unwrap();
        assert_eq!(p.video, VideoAction::Copy);
        assert!(p.whole_film() && p.copies_key_frames(), "{codec}");
        let fmp4 = p.hls_fmp4();
        assert_eq!(fmp4, codec == "hevc");
        let count = p.segment_count();
        assert_eq!(count, 5, "{codec}: {:?}", p.cuts);
        // Segment 0 starts with the film, at its first frame.
        let first_frame = info.keyframes.as_ref().map_or(0.0, |k| k[0]);
        let starts: Vec<f64> = (0..count)
            .map(|n| p.segment_start(n).max(first_frame))
            .collect();
        let job = tc.register(source.clone(), p, None).await.unwrap();
        // Resuming at 10 s: segment 2 (9.17 s on).
        let url = tc
            .stream_url(job, 10, "127.0.0.1".parse().unwrap())
            .await
            .unwrap();
        let playlist = http.get(&url).send().await.unwrap().text().await.unwrap();
        assert!(playlist.contains("#EXTINF:4.583,"), "{playlist}");
        let base = url.rsplit_once('/').unwrap().0.to_owned();
        let init = if fmp4 {
            let got = http.get(format!("{base}/init.mp4")).send().await.unwrap();
            assert_eq!(got.status(), 200);
            got.bytes().await.unwrap().to_vec()
        } else {
            Vec::new()
        };
        let ext = if fmp4 { "m4s" } else { "ts" };
        for n in [2_u64, 3, 0, 1, 4] {
            let got = http
                .get(format!("{base}/seg{n:05}.{ext}"))
                .send()
                .await
                .unwrap();
            assert_eq!(got.status(), 200, "{codec} segment {n}");
            let out = file.with_file_name(format!(
                "copy-{codec}-{n}.{}",
                if fmp4 { "mp4" } else { "ts" }
            ));
            std::fs::write(
                &out,
                [init.as_slice(), &got.bytes().await.unwrap()].concat(),
            )
            .unwrap();
            // 1.4 s later, as MPEG-TS has it (whole-film MPEG-TS: a second more).
            let expected = starts[n as usize] + if fmp4 { 1.4 } else { 2.4 };
            let start = start_time(&tools, &out).await;
            assert!(
                (start - expected).abs() < 0.05,
                "{codec} segment {n} starts at {start}, not {expected}"
            );
            let audio: f64 = probe_entry(&tools, &out, "a:0", "start_time")
                .await
                .parse()
                .unwrap();
            // Audio frames don't line up with key frames; a run's audio starts where it
            // seeked, just past its first key frame.
            assert!(
                audio > expected - 0.25 && audio < expected + 0.25,
                "{codec} segment {n} audio starts at {audio}, not {expected}"
            );
        }

        // An HLS player (ffmpeg's) through the whole film: one clock, no jumps.
        let out = tokio::process::Command::new(program(&tools.ffmpeg))
            .args(["-hide_banner", "-loglevel", "warning", "-i", &url])
            .args(["-f", "null", "-"])
            .output()
            .await
            .unwrap();
        let log = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{log}");
        // Copied video: ffmpeg guesses each run's decode times (Matroska stores none),
        // so where runs meet two video frames can share one (stream 0; see the
        // real-film test). Everything else, the sound too, runs on one clock.
        let not_video: String = log
            .lines()
            .filter(|l| !l.contains("in stream 0"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!timestamp_trouble(&not_video), "{codec}: {log}");
        tc.release(job);
    }
}

/// Seconds a segment of the conversion at `url`'s folder takes to arrive.
async fn time_segment(http: &reqwest::Client, base: &str, n: u64, ext: &str) -> f64 {
    let at = std::time::Instant::now();
    let got = http
        .get(format!("{base}/seg{n:05}.{ext}"))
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

/// `$env:PHOENIX_TEST_FILE = "<a long film>"`, cast to the Chromecast model in
/// `PHOENIX_TEST_MODEL` (default an H.264-only one, so usually re-encoded; a
/// "Chromecast with Google TV" gets HEVC copied): resume at 19:00 (or
/// `PHOENIX_TEST_RESUME=<secs>`, for short clips), play on, seek back to the start and
/// near the end, printing how long each segment takes. A torrent that isn't complete has
/// holes when read as a file: `PHOENIX_TEST_UPTO=<secs>` keeps the test before them.
#[tokio::test]
#[ignore = "converts PHOENIX_TEST_FILE with the bundled FFmpeg"]
async fn a_real_film_is_served_from_wherever_the_device_seeks() {
    let Ok(file) = std::env::var("PHOENIX_TEST_FILE") else {
        return;
    };
    let tools = tools().expect("FFmpeg not found; run tools/fetch-ffmpeg.ps1");
    let tc = Transcoder::new(tools);
    let info = tc.probe(&file).await.unwrap();
    let model = std::env::var("PHOENIX_TEST_MODEL").unwrap_or_else(|_| "Chromecast".into());
    let profile = DeviceProfile::chromecast(Some(&model)).with_hevc_output(tc.hevc_output().await);
    let p = plan(first_level(Some(&info), &profile), Some(&info), &profile).unwrap();
    println!("{model}: video {:?}, audio {:?}", p.video, p.audio);
    let n = p.segment_count();
    println!(
        "last segments start at {:?}, film ends at {:?}",
        (n.saturating_sub(4)..n)
            .map(|i| p.segment_start(i))
            .collect::<Vec<_>>(),
        p.duration_secs
    );
    assert!(p.whole_film());
    let last = p.segment_count() - 1;
    let ext = if p.hls_fmp4() { "m4s" } else { "ts" };
    let copied = p.copies_key_frames();
    let end = std::env::var("PHOENIX_TEST_UPTO")
        .ok()
        .and_then(|s| s.parse::<f64>().ok())
        .map_or(last, |upto| p.segment_at(upto));
    let resume_secs = std::env::var("PHOENIX_TEST_RESUME")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(1140);
    let resume = (0..=last)
        .rev()
        .find(|&n| p.segment_start(n) <= resume_secs as f64)
        .unwrap();
    let job = tc.register(file, p, None).await.unwrap();
    let url = tc
        .stream_url(job, resume_secs, "127.0.0.1".parse().unwrap())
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
    assert!(playlist.contains(&format!("seg{last:05}.{ext}")));
    if ext == "m4s" {
        let at = std::time::Instant::now();
        let init = http.get(format!("{base}/init.mp4")).send().await.unwrap();
        assert_eq!(init.status(), 200);
        println!("init segment: {:.2} s", at.elapsed().as_secs_f64());
    }
    for (what, n) in [
        ("resume", resume),
        ("next", resume + 1),
        ("next", resume + 2),
        ("seek back to 0:00", 0),
        ("next", 1),
        ("seek +8 s", 3),
        ("seek near the end", end.saturating_sub(2)),
        ("last segment", end),
    ] {
        println!(
            "{what:<32} seg {n:>5}: {:.2} s",
            time_segment(&http, &base, n, ext).await
        );
    }

    // An HLS player (ffmpeg's) from 8 s before the resume point (18:52: segments
    // 283-284 from a new run, 285-287 from the first one), then on. The film's clock
    // runs straight through.
    let from = resume_secs.saturating_sub(8).to_string();
    let out = tokio::process::Command::new(program(&tc.tools().ffmpeg))
        .args([
            "-hide_banner",
            "-loglevel",
            "warning",
            "-ss",
            &from,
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
    // Copied video: ffmpeg guesses each run's decode times (Matroska has none), a few
    // frames apart between runs; where runs meet at a key frame, players start over
    // from it. Shown times line up.
    assert!(
        if copied {
            !log.to_lowercase().contains("monoton")
        } else {
            !timestamp_trouble(&log)
        },
        "{log}"
    );
    tc.release(job);
}

/// `$env:PHOENIX_TEST_FILE = "<a Matroska film>"`: the key frames read from the file's
/// index match the key frames ffprobe finds in the first minute and around 19:00.
#[tokio::test]
#[ignore = "reads PHOENIX_TEST_FILE"]
async fn a_real_matroska_film_tells_its_key_frames() {
    let Ok(file) = std::env::var("PHOENIX_TEST_FILE") else {
        return;
    };
    let tools = tools().expect("FFmpeg not found; run tools/fetch-ffmpeg.ps1");
    let tc = Transcoder::new(tools.clone());
    let at = std::time::Instant::now();
    let info = tc.probe(&file).await.unwrap();
    let keys = info.keyframes.expect("no key frame index");
    println!(
        "{} key frames in {:.2} s (probe included)",
        keys.len(),
        at.elapsed().as_secs_f64()
    );
    for interval in ["0%+60", "1130%+40"] {
        let out = tokio::process::Command::new(program(&tools.ffprobe))
            .args(["-v", "error", "-read_intervals", interval])
            .args([
                "-select_streams",
                "v:0",
                "-show_entries",
                "packet=pts_time,flags",
            ])
            .args(["-of", "csv=p=0"])
            .arg(&file)
            .output()
            .await
            .unwrap();
        let found: Vec<f64> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| l.contains('K'))
            .filter_map(|l| l.split(',').next()?.parse().ok())
            .collect();
        assert!(!found.is_empty());
        for k in &found {
            assert!(
                keys.iter().any(|x| (x - k).abs() < 0.002),
                "key frame {k} not in the index"
            );
        }
        // And nothing else (cue points of subtitle tracks aren't video key frames).
        let (from, len) = interval.split_once("%+").unwrap();
        let (from, len): (f64, f64) = (from.parse().unwrap(), len.parse().unwrap());
        for x in keys
            .iter()
            .filter(|&&x| x >= from + 1.0 && x < from + len - 1.0)
        {
            assert!(
                found.iter().any(|k| (x - k).abs() < 0.002),
                "{x} in the index is no key frame"
            );
        }
    }
}

/// Subtitle sync's decoder (ADR 0050) takes the centre channel of a 5.1 file: dialogue
/// bursts there come through, the steady tone on the front left / right does not.
#[tokio::test]
async fn speech_audio_comes_from_the_centre_channel_at_the_asked_time() {
    let Some(tools) = tools() else {
        eprintln!("no FFmpeg: skipped");
        return;
    };
    let dir = std::env::temp_dir().join(format!("phoenix-speech-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("dialogue51.mkv");
    // FL FR: a steady tone. FC: 300 Hz bursts during the first 1.5 s of every 3 s.
    let tone = "0.3*sin(2*PI*1000*t)";
    let voice = r"if(lt(mod(t\,3)\,1.5)\,0.5*sin(2*PI*300*t)\,0)"; // commas escaped for the filter
    let source = format!("aevalsrc=exprs={tone}|{tone}|{voice}|0|0|0:c=5.1:s=48000:d=40");
    let made = tokio::process::Command::new(program(&tools.ffmpeg))
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &source,
        ])
        .args(["-c:a", "flac"])
        .arg(&file)
        .status()
        .await
        .unwrap();
    assert!(made.success());

    let request = |centre| phoenix_transcode::SpeechRequest {
        path: &file,
        stream: None,
        start_secs: 10.5,
        secs: 12.0,
        centre,
    };
    let both = phoenix_transcode::decode_speech(&tools, &request(true))
        .await
        .unwrap();
    // Two channels: the centre, then the whole mix.
    assert_eq!(phoenix_transcode::speech_channels(&request(true)), 2);
    let pcm: Vec<i16> = both.iter().step_by(2).copied().collect();
    let mix_too: Vec<i16> = both.iter().skip(1).step_by(2).copied().collect();
    let rate = phoenix_transcode::SPEECH_RATE as usize;
    assert!(
        (pcm.len() as i64 - 12 * rate as i64).abs() < rate as i64 / 10,
        "{} samples",
        pcm.len()
    );
    // RMS of each half second, by the time in the file it came from.
    let rms = |from: usize| {
        let block = &pcm[from..from + rate / 2];
        (block.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / block.len() as f64).sqrt()
    };
    for k in 0..23 {
        let file_time = 10.5 + k as f64 * 0.5;
        let phase = file_time % 3.0;
        let loud = rms(k * rate / 2) > 2000.0;
        // Blocks across a burst's edge are not judged.
        let burst = phase + 0.5 <= 1.5 + 1e-9;
        let quiet = phase >= 1.5 - 1e-9 && phase + 0.5 <= 3.0 + 1e-9;
        if burst {
            assert!(loud, "burst at {file_time} s should be heard");
        } else if quiet {
            assert!(!loud, "the tone on left / right leaked in at {file_time} s");
        }
    }
    // Without the centre choice the tone is everywhere.
    let mixed = phoenix_transcode::decode_speech(&tools, &request(false))
        .await
        .unwrap();
    let quiet_part = &mixed[2 * rate..2 * rate + rate / 2]; // file 12.5–13 s: no burst
    let level = (quiet_part
        .iter()
        .map(|&s| f64::from(s).powi(2))
        .sum::<f64>()
        / quiet_part.len() as f64)
        .sqrt();
    assert!(level > 500.0, "downmix keeps the side channels ({level})");
    // The mix that comes with the centre is the same downmix.
    let quiet_too = &mix_too[2 * rate..2 * rate + rate / 2];
    let level_too = (quiet_too.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>()
        / quiet_too.len() as f64)
        .sqrt();
    assert!(
        (level_too - level).abs() < level * 0.2,
        "mix with the centre {level_too}, alone {level}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_stretch_read_in_parts_keeps_every_sound_at_its_time() {
    let Some(tools) = tools() else {
        eprintln!("no FFmpeg: skipped");
        return;
    };
    let dir = std::env::temp_dir().join(format!("phoenix-speech-parts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("bursts51.mka");
    // FC: a 300 Hz burst for 1 s every 7 s; FL/FR: quiet noise. 200 s of AC-3 5.1.
    let voice = r"if(lt(mod(t\,7)\,1)\,0.5*sin(2*PI*300*t)\,0)";
    let hiss = "0.01*random(0)";
    let source = format!("aevalsrc=exprs={hiss}|{hiss}|{voice}|0|0|0:c=5.1:s=48000:d=200");
    let made = tokio::process::Command::new(program(&tools.ffmpeg))
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &source,
        ])
        .args(["-c:a", "ac3"])
        .arg(&file)
        .status()
        .await
        .unwrap();
    assert!(made.success());

    let (start, secs) = (10.0, 180.0);
    let takes = phoenix_transcode::decode_speech_window(&tools, &file, None, 6, start, secs)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(takes.len(), 2, "centre and mix");
    let rate = phoenix_transcode::SPEECH_RATE as usize;
    for take in &takes {
        assert_eq!(
            take.len(),
            180 * rate,
            "exactly the stretch, however many parts"
        );
    }
    // Every burst onset in the centre take is where the file has it (to 20 ms).
    let centre = &takes[0];
    let loud = |i: usize| {
        let block = &centre[i..i + rate / 100];
        (block.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / block.len() as f64).sqrt()
            > 2000.0
    };
    let mut onsets = Vec::new();
    let mut was = false;
    for i in (0..centre.len() - rate / 100).step_by(rate / 100) {
        let now = loud(i);
        if now && !was {
            onsets.push(i as f64 / rate as f64 + start);
        }
        was = now;
    }
    assert!(onsets.len() >= 25, "{} bursts", onsets.len());
    for t in onsets {
        let off = (t / 7.0).round() * 7.0 - t;
        assert!(
            off.abs() < 0.03,
            "burst at {t:.3} s, {off:+.3} s off its time"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
