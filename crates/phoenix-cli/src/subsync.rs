//! `sync-subs` and `sync-bench`: automatic subtitle sync run on a video file, the way the
//! player runs it, and a bench that damages a well-timed subtitle in many ways and checks
//! that sync repairs each one (ADR 0050).

use anyhow::{Context, Result, bail};
use phoenix_subtitles::sync::{
    self, Cue, SPEEDS, SyncOutcome, SyncRun, Timing, pick_audio_windows, sync_to_audio,
};
use phoenix_transcode::{FfmpegTools, SPEECH_RATE, Transcoder, decode_speech_window};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Downloaded-part resolution, as in the player.
const SLICES: usize = 1000;
/// Stretches tried, as in the player.
const WINDOWS: usize = 3;
/// A repaired subtitle may show its lines this far from where the reference shows them.
const TOLERANCE_SECS: f64 = 0.25;

/// What the bench needs to know about the video.
struct Video {
    path: PathBuf,
    duration: f64,
    stream: Option<u32>,
    channels: u32,
}

async fn open(path: &Path, audio: Option<u32>) -> Result<(FfmpegTools, Video)> {
    let tools = FfmpegTools::locate().context("FFmpeg not found (set PHOENIX_FFMPEG_DIR)")?;
    let info = Transcoder::new(tools.clone())
        .probe(&path.to_string_lossy())
        .await?;
    let duration = info.duration_secs.context("unknown video length")?;
    let track = match audio {
        Some(i) => info.audio.iter().find(|a| a.index as u32 == i),
        None => info.main_audio(),
    }
    .context("no such audio stream")?;
    println!(
        "video   : {:.0} s, audio stream {} {} {} ch",
        duration, track.index, track.codec, track.channels
    );
    Ok((
        tools,
        Video {
            path: path.to_path_buf(),
            duration,
            stream: Some(track.index as u32),
            channels: track.channels,
        },
    ))
}

fn read_cues(path: &Path) -> Result<Vec<Cue>> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(sync::parse_cues(&sync::subtitle_text(&bytes)))
}

/// Which [`SLICES`] of the file hold data: a part not downloaded yet is zeros on disk.
fn on_disk(path: &Path) -> Result<Vec<bool>> {
    use std::io::Read;
    let len = std::fs::metadata(path)?.len();
    let mut file = std::fs::File::open(path)?;
    let mut flags = vec![true; SLICES];
    let mut buf = vec![0u8; 256 * 1024];
    let mut at = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if buf[..n].iter().all(|&b| b == 0) {
            let first = (at * SLICES as u64 / len.max(1)) as usize;
            let last = ((at + n as u64 - 1) * SLICES as u64 / len.max(1)) as usize;
            for f in flags.iter_mut().take(last.min(SLICES - 1) + 1).skip(first) {
                *f = false;
            }
        }
        at += n as u64;
    }
    Ok(flags)
}

/// Downloaded parts as [`SLICES`] flags from `"a-b,c-d"` in seconds (all when `None`).
fn downloaded(ranges: &[(f64, f64)], duration: f64) -> Vec<bool> {
    (0..SLICES)
        .map(|i| {
            let (a, b) = (
                i as f64 * duration / SLICES as f64,
                (i + 1) as f64 * duration / SLICES as f64,
            );
            ranges.iter().any(|&(x, y)| x <= a && b <= y)
        })
        .collect()
}

fn parse_ranges(text: Option<&str>, duration: f64) -> Result<Vec<(f64, f64)>> {
    let Some(text) = text else {
        return Ok(vec![(0.0, duration)]);
    };
    text.split(',')
        .map(|part| {
            let (a, b) = part
                .split_once('-')
                .context("ranges look like 0-600,1200-1800")?;
            Ok((a.trim().parse()?, b.trim().parse()?))
        })
        .collect()
}

/// Decoded stretches by (start, length) bits; `None` when too little audio was there.
type Decoded = HashMap<(u64, u64), Option<Arc<Vec<Vec<i16>>>>>;
/// Seconds downloaded for a playback position and video length.
type DownloadState = fn(f64, f64) -> Vec<(f64, f64)>;

/// Audio of each stretch, decoded once.
#[derive(Clone)]
struct AudioCache {
    tools: FfmpegTools,
    video: Arc<Video>,
    decoded: Arc<Mutex<Decoded>>,
    /// Seconds spent decoding each new stretch.
    decode_times: Arc<Mutex<Vec<f64>>>,
}

impl AudioCache {
    async fn read(&self, start: f64, secs: f64) -> Result<Option<Vec<Vec<i16>>>> {
        let key = (start.to_bits(), secs.to_bits());
        let known = self.decoded.lock().ok().and_then(|d| d.get(&key).cloned());
        if let Some(found) = known {
            return Ok(found.map(|pcm| pcm.to_vec()));
        }
        let began = Instant::now();
        let pcm = decode_speech_window(
            &self.tools,
            &self.video.path,
            self.video.stream,
            self.video.channels,
            start,
            secs,
        )
        .await?;
        if let Ok(mut times) = self.decode_times.lock() {
            times.push(began.elapsed().as_secs_f64());
        }
        if let Ok(mut d) = self.decoded.lock() {
            d.insert(key, pcm.clone().map(Arc::new));
        }
        Ok(pcm)
    }
}

async fn run_once(
    cache: &AudioCache,
    cues: Arc<[Cue]>,
    full: &[bool],
    position: f64,
    current: Timing,
) -> Result<SyncRun> {
    let windows = pick_audio_windows(full, cache.video.duration, position, WINDOWS);
    sync_to_audio(cues, &windows, current, SPEECH_RATE, |start, secs| {
        let cache = cache.clone();
        async move { cache.read(start, secs).await }
    })
    .await
}

/// `sync-subs`: one sync, printed with what each stretch said.
pub async fn sync_subs(
    video: &Path,
    subtitle: &Path,
    position: f64,
    audio: Option<u32>,
    current: Timing,
    have: Option<&str>,
) -> Result<()> {
    let (tools, info) = open(video, audio).await?;
    let ranges = parse_ranges(have, info.duration)?;
    let disk = on_disk(video)?;
    let full: Vec<bool> = downloaded(&ranges, info.duration)
        .iter()
        .zip(&disk)
        .map(|(a, b)| *a && *b)
        .collect();
    let cues: Arc<[Cue]> = read_cues(subtitle)?.into();
    println!("cues    : {}", cues.len());
    let cache = AudioCache {
        tools,
        video: Arc::new(info),
        decoded: Arc::default(),
        decode_times: Arc::default(),
    };
    let began = Instant::now();
    let run = run_once(&cache, cues, &full, position, current).await?;
    for t in &run.tries {
        println!(
            "window  : {:>6.0} s +{:.0} s  decode {:.2} s  fit {:.2} s{}  {:?}",
            t.start,
            t.secs,
            t.decode_secs,
            t.fit_secs,
            if t.joint {
                " (with the one before)"
            } else {
                ""
            },
            t.outcome
        );
    }
    println!("result  : {:?}", run.outcome);
    println!("took    : {:.2} s", began.elapsed().as_secs_f64());
    Ok(())
}

/// How one bench case ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Verdict {
    /// Repaired (or rightly left alone).
    Right,
    /// Gave up: no new timing.
    Missed,
    /// Right around the playback position, off elsewhere in the film.
    Drifts,
    /// Answered with a timing that is off.
    Wrong,
}

/// The timing the subtitle ends up with after `run`.
fn result_timing(run: &SyncRun, current: Timing) -> Option<Timing> {
    match run.outcome {
        Some(SyncOutcome::Improved { timing, .. }) => Some(timing),
        Some(SyncOutcome::AlreadyInSync) => Some(current),
        _ => None,
    }
}

/// Largest gap over the film between where `got` and `want` show the same cue.
fn worst_gap(got: Timing, want: Timing, duration: f64) -> f64 {
    [0.0, duration]
        .iter()
        .map(|&c| (got.at(c) - want.at(c)).abs())
        .fold(0.0, f64::max)
}

/// `sync-bench`: damages `truth` (a subtitle known to fit) by many delays and frame-rate
/// mix-ups, at many playback positions and download states, and syncs each; then checks
/// that subtitles of other films are never "synced".
pub async fn bench(
    video: &Path,
    truth: &Path,
    wrong: &[PathBuf],
    audio: Option<u32>,
    quick: bool,
) -> Result<()> {
    let (tools, info) = open(video, audio).await?;
    let duration = info.duration;
    let cache = AudioCache {
        tools,
        video: Arc::new(info),
        decoded: Arc::default(),
        decode_times: Arc::default(),
    };
    let truth_cues = read_cues(truth)?;
    if truth_cues.len() < 50 {
        bail!("the reference subtitle has only {} cues", truth_cues.len());
    }
    let full = on_disk(video)?;
    let missing = full.iter().filter(|f| !**f).count();
    if missing > 0 {
        println!("not on disk: {missing} of {SLICES} parts");
    }
    let positions: Vec<f64> = [0.04, 0.2, 0.4, 0.6, 0.8, 0.96]
        .iter()
        .map(|f| f * duration)
        .collect();

    // The reference: what sync says of the subtitle as it is, at every position.
    let mut reference = Vec::new();
    for &p in &positions {
        let run = run_once(&cache, truth_cues.clone().into(), &full, p, Timing::AS_IS).await?;
        println!("as is @{:>5.0}: {:?}", p, run.outcome);
        reference.extend(result_timing(&run, Timing::AS_IS));
    }
    let Some(want) = median_timing(&reference) else {
        bail!("no stable timing for the reference subtitle");
    };
    println!("reference timing: {want:?}");

    let delays: &[f64] = if quick {
        &[-21.5, -3.2, -0.45, 0.7, 4.2, 44.0]
    } else {
        &[
            -50.0, -21.5, -7.5, -3.2, -1.1, -0.45, 0.3, 0.7, 1.6, 4.2, 12.8, 44.0,
        ]
    };
    // Download states: everything; from the start to just past the position (watched
    // from the beginning); only a stretch around the position (jumped there).
    let states: [(&str, DownloadState); 3] = [
        ("full", |_, d| vec![(0.0, d)]),
        ("head", |p, _| vec![(0.0, p + 90.0)]),
        ("near", |p, _| vec![(p - 60.0, p + 300.0)]),
    ];
    let mut tally: HashMap<(&str, Verdict), u32> = HashMap::new();
    let mut failures = Vec::new();
    let mut fit_times = Vec::new();
    let mut runs = 0u32;
    let began = Instant::now();
    for &speed in &SPEEDS {
        for &delay in std::iter::once(&0.0).chain(delays) {
            // Cues the player must show at `damage` to be right.
            let cues: Arc<[Cue]> = truth_cues
                .iter()
                .map(|c| Cue {
                    start: (c.start - delay) / speed,
                    end: (c.end - delay) / speed,
                })
                .collect();
            // Right answer: shown where the reference shows the undamaged cue.
            let target = Timing {
                delay: want.delay + want.speed * delay,
                speed: want.speed * speed,
            };
            for &p in &positions {
                for (state, ranges) in &states {
                    let have: Vec<bool> = downloaded(&ranges(p, duration), duration)
                        .iter()
                        .zip(&full)
                        .map(|(a, b)| *a && *b)
                        .collect();
                    let run = run_once(&cache, cues.clone(), &have, p, Timing::AS_IS).await?;
                    runs += 1;
                    fit_times.extend(
                        run.tries
                            .iter()
                            .filter(|t| t.outcome.is_some())
                            .map(|t| t.fit_secs),
                    );
                    let verdict = match result_timing(&run, Timing::AS_IS) {
                        Some(got) if worst_gap(got, target, duration) <= TOLERANCE_SECS => {
                            Verdict::Right
                        }
                        Some(got) if local_gap(got, target, p) <= TOLERANCE_SECS => Verdict::Drifts,
                        Some(_) => Verdict::Wrong,
                        None if run.outcome.is_none() => continue, // nothing downloaded there
                        None => Verdict::Missed,
                    };
                    *tally.entry((state, verdict)).or_default() += 1;
                    if verdict != Verdict::Right {
                        failures.push(format!(
                            "{verdict:?} {state} @{p:.0} damage {delay:+.2} s x{speed:.6}: {:?} (tries {})",
                            run.outcome,
                            run.tries.len()
                        ));
                    }
                }
            }
        }
    }
    println!(
        "\n{runs} damaged runs in {:.0} s",
        began.elapsed().as_secs_f64()
    );
    let mut keys: Vec<_> = tally.keys().copied().collect();
    keys.sort();
    for k in keys {
        println!("  {:<5} {:?}: {}", k.0, k.1, tally[&k]);
    }
    // By position and download state, then each case.
    let mut by_place: HashMap<String, u32> = HashMap::new();
    for f in &failures {
        let place: String = f.split_whitespace().take(3).collect::<Vec<_>>().join(" ");
        *by_place.entry(place).or_default() += 1;
    }
    let mut places: Vec<_> = by_place.into_iter().collect();
    places.sort();
    for (place, n) in places {
        println!("  {n:>4}  {place}");
    }
    for f in &failures {
        println!("  {f}");
    }

    // Subtitles of other films must never get a timing.
    let mut false_answers = 0;
    let mut checked = 0;
    for path in wrong {
        let Ok(cues) = read_cues(path) else { continue };
        if cues.len() < 100 {
            continue;
        }
        let cues: Arc<[Cue]> = cues.into();
        for &p in &positions {
            let run = run_once(&cache, cues.clone(), &full, p, Timing::AS_IS).await?;
            checked += 1;
            if let Some(SyncOutcome::Improved { timing, .. }) = run.outcome {
                false_answers += 1;
                println!(
                    "  FALSE {} @{p:.0}: {timing:?}",
                    path.file_name()
                        .map(|n| n.to_string_lossy())
                        .unwrap_or_default()
                );
            }
        }
    }
    if checked > 0 {
        println!("other films: {false_answers} new timings in {checked} runs (want 0)");
    }
    stats(
        "decode per stretch",
        &cache
            .decode_times
            .lock()
            .map(|t| t.clone())
            .unwrap_or_default(),
    );
    stats("fit per stretch", &fit_times);
    Ok(())
}

/// Largest gap within five minutes of the playback position `p`.
fn local_gap(got: Timing, want: Timing, p: f64) -> f64 {
    [p - 300.0, p + 300.0]
        .iter()
        .map(|&v| {
            let c = (v - want.delay) / want.speed;
            (got.at(c) - want.at(c)).abs()
        })
        .fold(0.0, f64::max)
}

fn median_timing(found: &[Timing]) -> Option<Timing> {
    let mut v = found.to_vec();
    if v.len() < 3 {
        return None;
    }
    v.sort_by(|a, b| {
        a.speed
            .total_cmp(&b.speed)
            .then(a.delay.total_cmp(&b.delay))
    });
    Some(v[v.len() / 2])
}

fn stats(name: &str, secs: &[f64]) {
    if secs.is_empty() {
        return;
    }
    let mut v = secs.to_vec();
    v.sort_by(f64::total_cmp);
    println!(
        "{name}: median {:.3} s, worst {:.3} s ({} runs)",
        v[v.len() / 2],
        v[v.len() - 1],
        v.len()
    );
}
