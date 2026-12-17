//! Automatic subtitle timing (ADR 0050): where speech is in a stretch of audio, and the
//! subtitle delay and speed that put the cues on it.
//!
//! The player shows a cue at `cue × speed + delay` (mpv `sub-speed`, `sub-delay`). The fit
//! tries a few frame-rate speeds and every delay near "no change", scores each by how much
//! cue time falls on speech and how well cue starts meet speech starts, and only answers
//! with a new timing when it is clearly better. [`sync_to_audio`] runs it over a few
//! stretches of the video, the way the player does.

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// After this long, [`sync_to_audio`] tries no further stretch: a slow device reading a
/// heavy audio format (TrueHD on a TV) answers with what it has.
pub const SYNC_BUDGET: Duration = Duration::from_secs(30);

/// Length of one audio frame of the speech detector, in seconds.
pub const FRAME_SECS: f64 = 0.01;

/// One subtitle cue's display time, in seconds of the subtitle file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cue {
    /// When it appears.
    pub start: f64,
    /// When it disappears.
    pub end: f64,
}

/// A subtitle timing: shown at `cue × speed + delay`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timing {
    /// Seconds added (mpv `sub-delay`).
    pub delay: f64,
    /// Factor on the cue times (mpv `sub-speed`).
    pub speed: f64,
}

impl Timing {
    /// The file's own timing.
    pub const AS_IS: Self = Self {
        delay: 0.0,
        speed: 1.0,
    };

    /// Where in the video a cue time is shown.
    pub fn at(self, cue_time: f64) -> f64 {
        cue_time * self.speed + self.delay
    }

    /// The cue time shown at `video_time`.
    fn cue_at(self, video_time: f64) -> f64 {
        (video_time - self.delay) / self.speed
    }
}

/// What the fit found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SyncOutcome {
    /// A clearly better timing.
    Improved {
        /// The timing to apply.
        timing: Timing,
        /// Share of cue time on speech with it (0 to 1).
        score: f64,
        /// The same share with the timing the player has now.
        before: f64,
    },
    /// The current timing is already the best one.
    AlreadyInSync,
    /// Nothing fits clearly better (music, little dialogue, a different cut).
    NoBetterFit,
    /// Too little speech or too few cues in the audio to judge.
    NotEnoughData,
}

/// Speeds tried: as is, and the common frame-rate mix-ups (PAL 25 fps, 24 fps, 23.976 fps).
pub const SPEEDS: [f64; 7] = [
    1.0,
    25.0 / 23.976,
    23.976 / 25.0,
    24.0 / 23.976,
    23.976 / 24.0,
    25.0 / 24.0,
    24.0 / 25.0,
];
/// How far from the file's own timing a delay is searched. A frame-rate mix-up is right at
/// the film's start and drifts from there, so every speed is searched around delay 0.
const SEARCH_SECS: f64 = 60.0;
/// Coarse search step; the best delay is searched again in [`FRAME_SECS`] steps.
const COARSE_SECS: f64 = 0.1;
/// Least audio and least cue time (inside the audio) worth judging.
const MIN_AUDIO_SECS: f64 = 120.0;
const MIN_CUE_SECS: f64 = 30.0;
/// A fit is trusted when its cue starts meet speech starts this well ([`Scorer::onset`])…
const MIN_ONSET: f64 = 0.15;
/// …this much better than any timing that shows the cues more than [`PEAK_SECS`] off,
/// and this much better than the current timing.
const MIN_ONSET_LEAD: f64 = 0.10;
const PEAK_SECS: f64 = 2.0;
/// …from at least this many cue starts inside the audio (a few can fit by chance)…
const MIN_ONSET_CUES: usize = 15;
/// …and this many for a new speed that no second stretch could confirm.
const UNCONFIRMED_CUES: usize = 40;
/// Close speeds whose cue-start fits differ by no more than this are a tie.
const TIE: f64 = 0.03;
/// How long before the words a subtitle appears.
const LEAD_SECS: f64 = 0.1;
/// A found delay this close to the current one (same speed) counts as "already in sync".
const SAME_SECS: f64 = 0.15;
/// How long after a cue appears its words are expected to start, in frames.
const ONSET_FRAMES: usize = 30;

/// Most audio worth decoding for one sync.
pub const MAX_WINDOW_SECS: f64 = 600.0;
/// Kept off each end of a downloaded stretch: bytes map to time only roughly.
const EDGE_SECS: f64 = 20.0;

/// The stretch of the video to listen to, `(start, secs)`: up to [`MAX_WINDOW_SECS`]
/// around `position`, inside the parts that are fully downloaded. `full` cuts the file
/// into equal slices (bytes, taken as equal time); `None` when no downloaded stretch is
/// long enough.
pub fn pick_audio_window(full: &[bool], duration: f64, position: f64) -> Option<(f64, f64)> {
    if full.is_empty() || duration.is_nan() || duration <= 0.0 {
        return None;
    }
    let slice = duration / full.len() as f64;
    let mut best: Option<(f64, f64, f64)> = None; // (distance to position, start, secs)
    let mut i = 0;
    while i < full.len() {
        if !full[i] {
            i += 1;
            continue;
        }
        let first = i;
        while i < full.len() && full[i] {
            i += 1;
        }
        // The file's own start and end need no margin.
        let a = if first == 0 {
            0.0
        } else {
            first as f64 * slice + EDGE_SECS
        };
        let b = if i == full.len() {
            duration
        } else {
            i as f64 * slice - EDGE_SECS
        };
        if b - a < MIN_AUDIO_SECS {
            continue;
        }
        let secs = (b - a).min(MAX_WINDOW_SECS);
        // max/min, not clamp: `b - secs` can round to just below `a`.
        let start = (position - secs / 2.0).min(b - secs).max(a);
        let distance = (start + secs / 2.0 - position).abs();
        if best.is_none_or(|(d, _, s)| distance < d - 1.0 || (distance < d + 1.0 && secs > s)) {
            best = Some((distance, start, secs));
        }
    }
    best.map(|(_, start, secs)| (start, secs))
}

/// Stretches to listen to, best first: around `position` ([`pick_audio_window`]), then
/// around a quarter, half and three quarters of the video, leaving out any that mostly
/// overlap an earlier one; at most `max`. A loud scene can drown the dialogue, and one
/// timing holds for the whole file, so another part of the film can decide instead.
pub fn pick_audio_windows(
    full: &[bool],
    duration: f64,
    position: f64,
    max: usize,
) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for target in [position, duration * 0.25, duration * 0.5, duration * 0.75] {
        if out.len() >= max {
            break;
        }
        let Some((start, secs)) = pick_audio_window(full, duration, target) else {
            continue;
        };
        let overlaps = out.iter().any(|&(s, l)| {
            let shared = (start + secs).min(s + l) - start.max(s);
            shared > 0.5 * secs.min(l)
        });
        if !overlaps {
            out.push((start, secs));
        }
    }
    out
}

/// One stretch of audio tried by [`sync_to_audio`].
#[derive(Debug, Clone, PartialEq)]
pub struct WindowTry {
    /// Where it starts, seconds of video.
    pub start: f64,
    /// How long it is, seconds.
    pub secs: f64,
    /// What the fit found there; `None` when too little audio could be read.
    pub outcome: Option<SyncOutcome>,
    /// Time spent reading the audio, seconds.
    pub decode_secs: f64,
    /// Time spent finding speech and fitting, seconds.
    pub fit_secs: f64,
    /// Fitted together with the stretch before it, to confirm that one's answer.
    pub joint: bool,
}

/// What [`sync_to_audio`] found.
#[derive(Debug, Clone, PartialEq)]
pub struct SyncRun {
    /// The answer: the first new or confirmed timing, else "no better fit" if any stretch
    /// was judged, else "not enough data"; `None` when no stretch had audio to read.
    pub outcome: Option<SyncOutcome>,
    /// Every stretch tried, in order.
    pub tries: Vec<WindowTry>,
}

/// Fits `cues` to the audio of `windows` in turn (from [`pick_audio_windows`]) and stops
/// at the first clear answer. `audio(start, secs)` reads that stretch as mono samples at
/// `rate`, one or more takes best first (a surround track's centre channel, then its whole
/// mix), or `None` when too little of it is there.
pub async fn sync_to_audio<A, F, E>(
    cues: Arc<[Cue]>,
    windows: &[(f64, f64)],
    current: Timing,
    rate: u32,
    audio: A,
) -> Result<SyncRun, E>
where
    A: FnMut(f64, f64) -> F,
    F: Future<Output = Result<Option<Vec<Vec<i16>>>, E>>,
    E: From<tokio::task::JoinError>,
{
    sync_within(SYNC_BUDGET, cues, windows, current, rate, audio).await
}

/// [`sync_to_audio`] that starts no new stretch once `budget` is spent (but still lets
/// one confirm an answer).
async fn sync_within<A, F, E>(
    budget: Duration,
    cues: Arc<[Cue]>,
    windows: &[(f64, f64)],
    current: Timing,
    rate: u32,
    mut audio: A,
) -> Result<SyncRun, E>
where
    A: FnMut(f64, f64) -> F,
    F: Future<Output = Result<Option<Vec<Vec<i16>>>, E>>,
    E: From<tokio::task::JoinError>,
{
    let mut run = SyncRun {
        outcome: None,
        tries: Vec::new(),
    };
    // An answer another stretch should confirm, with the speech it came from.
    let mut pending: Option<(Arc<[bool]>, f64, Fit)> = None;
    let since = Instant::now();
    for &(start, secs) in windows {
        if pending.is_none() && since.elapsed() > budget {
            break;
        }
        let began = Instant::now();
        let pcm = audio(start, secs).await?;
        let decode_secs = began.elapsed().as_secs_f64();
        let Some(pcm) = pcm else {
            run.tries.push(WindowTry {
                start,
                secs,
                outcome: None,
                decode_secs,
                fit_secs: 0.0,
                joint: false,
            });
            continue;
        };
        let began = Instant::now();
        let cues = Arc::clone(&cues);
        let earlier = pending.as_ref().map(|(s, at, _)| (Arc::clone(s), *at));
        let (speech, fit) = tokio::task::spawn_blocking(move || {
            let mut last = None;
            for take in pcm {
                let speech: Arc<[bool]> = speech_frames(&take, rate).into();
                let here = Segment {
                    speech: &speech,
                    start,
                };
                let fit = match &earlier {
                    Some((before, at)) => fit_segments(
                        &[
                            Segment {
                                speech: before,
                                start: *at,
                            },
                            here,
                        ],
                        &cues,
                        current,
                    ),
                    None => fit_segments(&[here], &cues, current),
                };
                let answered = matches!(
                    fit.outcome,
                    SyncOutcome::Improved { .. } | SyncOutcome::AlreadyInSync
                );
                // A take that judged beats one with too little speech to judge.
                let judged = fit.outcome != SyncOutcome::NotEnoughData;
                if answered || last.is_none() || judged {
                    last = Some((speech, fit));
                }
                if answered {
                    break;
                }
            }
            last
        })
        .await?
        .unzip();
        let (Some(speech), Some(fit)) = (speech, fit) else {
            continue;
        };
        run.tries.push(WindowTry {
            start,
            secs,
            outcome: Some(fit.outcome),
            decode_secs,
            fit_secs: began.elapsed().as_secs_f64(),
            joint: pending.is_some(),
        });
        if let Some((_, _, first)) = pending.take() {
            // Both stretches together decide; if they are not clear together (a loud
            // second stretch), the first one's answer stands if it can alone.
            run.outcome = Some(match fit.outcome {
                SyncOutcome::Improved { .. } | SyncOutcome::AlreadyInSync => fit.outcome,
                _ => unconfirmed(first, current),
            });
            return Ok(run);
        }
        match fit.outcome {
            SyncOutcome::Improved { .. } | SyncOutcome::AlreadyInSync => {
                run.outcome = Some(fit.outcome);
                if fit.settled {
                    return Ok(run);
                }
                pending = Some((speech, start, fit));
            }
            SyncOutcome::NoBetterFit => run.outcome = Some(fit.outcome),
            SyncOutcome::NotEnoughData => {
                if run.outcome.is_none() {
                    run.outcome = Some(fit.outcome);
                }
            }
        }
    }
    // No other stretch to confirm with: the answer stands if it can alone.
    if let Some((_, _, first)) = pending {
        run.outcome = Some(unconfirmed(first, current));
    }
    Ok(run)
}

/// An answer no second stretch confirmed: kept when it keeps the current speed (close
/// speeds then agree around here), or rests on enough cues.
fn unconfirmed(fit: Fit, current: Timing) -> SyncOutcome {
    let new_speed = matches!(
        fit.outcome,
        SyncOutcome::Improved { timing, .. } if (timing.speed - current.speed).abs() > 1e-6
    );
    if !new_speed || fit.cues >= UNCONFIRMED_CUES {
        fit.outcome
    } else {
        SyncOutcome::NoBetterFit
    }
}

/// A subtitle file's text: UTF-16 (with a byte-order mark, or plainly so from its zero
/// bytes) or else UTF-8. Cue times are ASCII, so a legacy 8-bit encoding only garbles
/// the words, which sync does not read.
pub fn subtitle_text(bytes: &[u8]) -> String {
    let utf16 = |little: bool, body: &[u8]| {
        let units: Vec<u16> = body
            .chunks_exact(2)
            .map(|b| {
                if little {
                    u16::from_le_bytes([b[0], b[1]])
                } else {
                    u16::from_be_bytes([b[0], b[1]])
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, body @ ..] => return utf16(true, body),
        [0xFE, 0xFF, body @ ..] => return utf16(false, body),
        _ => {}
    }
    // No mark: ASCII digits and arrows in UTF-16 put a zero byte beside each.
    let head = &bytes[..bytes.len().min(4096)];
    let zeros = |odd: bool| {
        head.iter()
            .skip(usize::from(odd))
            .step_by(2)
            .filter(|&&b| b == 0)
            .count()
    };
    let pairs = head.len() / 2;
    if pairs >= 16 && zeros(true) * 10 > pairs * 4 && zeros(false) * 10 < pairs {
        return utf16(true, bytes);
    }
    if pairs >= 16 && zeros(false) * 10 > pairs * 4 && zeros(true) * 10 < pairs {
        return utf16(false, bytes);
    }
    String::from_utf8_lossy(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)).into_owned()
}

/// Reads cue times from SubRip, WebVTT or ASS/SSA text. Cues with no spoken words
/// (only `[sound]`, `(music)`, `♪`, tags) are left out: they don't mark speech.
pub fn parse_cues(text: &str) -> Vec<Cue> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut cues = Vec::new();
    let mut lines = text
        .lines()
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .peekable();
    while let Some(line) = lines.next() {
        if let Some(rest) = line.strip_prefix("Dialogue:") {
            if let Some(cue) = ass_dialogue(rest) {
                cues.push(cue);
            }
            continue;
        }
        let Some((left, right)) = line.split_once("-->") else {
            continue;
        };
        let start = clock(left.trim());
        // WebVTT puts cue settings after the end time.
        let end = right.split_whitespace().next().and_then(clock);
        let mut words = false;
        while let Some(next) = lines.peek() {
            if next.trim().is_empty() || next.contains("-->") {
                break;
            }
            words |= has_spoken_words(next);
            lines.next();
        }
        if let (Some(start), Some(end)) = (start, end)
            && end > start
            && words
        {
            cues.push(Cue { start, end });
        }
    }
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    cues
}

/// `Layer,Start,End,Style,Name,MarginL,MarginR,MarginV,Effect,Text` (the part after `Dialogue:`).
fn ass_dialogue(rest: &str) -> Option<Cue> {
    let mut fields = rest.splitn(10, ',');
    let _layer = fields.next()?;
    let start = clock(fields.next()?.trim())?;
    let end = clock(fields.next()?.trim())?;
    let text = fields.nth(6)?;
    (end > start && has_spoken_words(text)).then_some(Cue { start, end })
}

/// `H:MM:SS.cc`, `HH:MM:SS,mmm`, `MM:SS.mmm` → seconds.
fn clock(s: &str) -> Option<f64> {
    let s = s.replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    let (h, m, sec) = match parts.as_slice() {
        [h, m, s] => (
            h.parse::<f64>().ok()?,
            m.parse::<f64>().ok()?,
            s.parse::<f64>().ok()?,
        ),
        [m, s] => (0.0, m.parse::<f64>().ok()?, s.parse::<f64>().ok()?),
        _ => return None,
    };
    let total = h * 3600.0 + m * 60.0 + sec;
    (total.is_finite() && total >= 0.0).then_some(total)
}

/// Text left after removing `<tags>`, `{\ass}` overrides, `[sounds]`, `(notes)` and `♪`
/// still has letters. Sung lines (`♪`) are not speech.
fn has_spoken_words(line: &str) -> bool {
    if line.contains(['♪', '♫']) {
        return false;
    }
    let mut depth = 0i32;
    for c in line.chars() {
        match c {
            '<' | '{' | '[' | '(' => depth += 1,
            '>' | '}' | ']' | ')' => depth = (depth - 1).max(0),
            _ if depth == 0 && c.is_alphabetic() => return true,
            _ => {}
        }
    }
    false
}

/// Which [`FRAME_SECS`] frames of mono PCM audio hold speech (an energy detector with an
/// adaptive noise floor; short pauses inside speech count as speech).
pub fn speech_frames(samples: &[i16], sample_rate: u32) -> Vec<bool> {
    let per_frame = ((f64::from(sample_rate) * FRAME_SECS) as usize).max(1);
    let energy: Vec<f64> = samples
        .chunks(per_frame)
        .map(|frame| {
            let power =
                frame.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / frame.len() as f64;
            10.0 * (power + 1.0).log10()
        })
        .collect();
    if energy.is_empty() {
        return Vec::new();
    }
    let mut sorted = energy.clone();
    sorted.sort_by(f64::total_cmp);
    let pick = |q: f64| sorted[((sorted.len() - 1) as f64 * q) as usize];
    let (floor, loud) = (pick(0.15), pick(0.95));
    if loud - floor < 6.0 {
        return vec![false; energy.len()];
    }
    let threshold = floor + (0.35 * (loud - floor)).max(6.0);
    let mut speech: Vec<bool> = energy.iter().map(|&e| e > threshold).collect();
    // Fill pauses under 250 ms, then drop blips under 80 ms.
    fill_runs(&mut speech, false, 25);
    fill_runs(&mut speech, true, 8);
    speech
}

/// Flips runs of `value` shorter than `max_len` frames that sit between two other runs.
fn fill_runs(frames: &mut [bool], value: bool, max_len: usize) {
    let mut i = 0;
    while i < frames.len() {
        if frames[i] != value {
            i += 1;
            continue;
        }
        let start = i;
        while i < frames.len() && frames[i] == value {
            i += 1;
        }
        let inner = start > 0 && i < frames.len();
        // Short speech blips are dropped even at the edges.
        if i - start < max_len && (inner || value) {
            frames[start..i].fill(!value);
        }
    }
}

/// A stretch of audio with the speech found in it ([`speech_frames`]).
#[derive(Debug, Clone, Copy)]
pub struct Segment<'a> {
    /// Speech flags, one per [`FRAME_SECS`].
    pub speech: &'a [bool],
    /// Where the first frame is, seconds of video.
    pub start: f64,
}

/// What [`fit_segments`] found, and whether it can stand on its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// The answer.
    pub outcome: SyncOutcome,
    /// `false` when another stretch of the film should confirm it: a new speed found in
    /// one stretch, or close speeds (0.1 % apart) that fit alike here but drift apart
    /// over the film.
    pub settled: bool,
    /// Cue starts the answer rests on.
    pub cues: usize,
}

/// Finds the subtitle timing that puts `cues` on the speech in `speech` (frames of
/// [`FRAME_SECS`], the first at `window_start` seconds of the video), compared with the
/// player's `current` timing.
pub fn fit_timing(
    speech: &[bool],
    window_start: f64,
    cues: &[Cue],
    current: Timing,
) -> SyncOutcome {
    fit_segments(
        &[Segment {
            speech,
            start: window_start,
        }],
        cues,
        current,
    )
    .outcome
}

/// Like [`fit_timing`], over several stretches at once: one timing has to fit them all,
/// which tells close speeds apart when the stretches are far apart.
pub fn fit_segments(segments: &[Segment<'_>], cues: &[Cue], current: Timing) -> Fit {
    let done = |outcome| Fit {
        outcome,
        settled: true,
        cues: 0,
    };
    let frames: usize = segments.iter().map(|s| s.speech.len()).sum();
    if (frames as f64) * FRAME_SECS < MIN_AUDIO_SECS {
        return done(SyncOutcome::NotEnoughData);
    }
    let speech: usize = segments
        .iter()
        .map(|s| s.speech.iter().filter(|&&x| x).count())
        .sum();
    let chance = speech as f64 / frames as f64;
    if chance < 0.05 {
        return done(SyncOutcome::NotEnoughData);
    }
    let scorer = Scorer::new(segments, cues, current);
    let Some(before) = scorer.score(current) else {
        return done(SyncOutcome::NotEnoughData);
    };

    let mut candidates: Vec<Candidate> = Vec::new();
    for speed in SPEEDS {
        let steps = (SEARCH_SECS / COARSE_SECS) as i32;
        // (delay, cue-start fit) every 0.1 s, for delays that put enough cues on the audio.
        let coarse: Vec<(f64, f64)> = (-steps..=steps)
            .filter_map(|k| {
                let timing = Timing {
                    delay: f64::from(k) * COARSE_SECS,
                    speed,
                };
                scorer
                    .covers(timing)
                    .then(|| (timing.delay, scorer.onset(timing)))
            })
            .collect();
        let Some(&(rough, _)) = coarse.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else {
            continue;
        };
        // Then to the frame around it.
        let Some((delay, onset)) = (-20..=20)
            .map(|k| {
                let delay = rough + f64::from(k) * FRAME_SECS;
                (delay, scorer.onset(Timing { delay, speed }))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
        else {
            continue;
        };
        // The best fit of this speed with a clearly different delay.
        let away = coarse
            .iter()
            .filter(|c| (c.0 - delay).abs() > PEAK_SECS)
            .map(|c| c.1)
            .fold(f64::NEG_INFINITY, f64::max);
        candidates.push(Candidate {
            timing: Timing { delay, speed },
            onset,
            away,
        });
    }
    // Music and effects are loud too, so the share of cue time on "speech" is much the
    // same for every timing; where cues start as speech starts is what stands out.
    let Some(top) = candidates
        .iter()
        .max_by(|a, b| a.onset.total_cmp(&b.onset))
        .copied()
    else {
        return done(SyncOutcome::NotEnoughData);
    };
    let edges: Vec<f64> = segments
        .iter()
        .flat_map(|s| [s.start, s.start + s.speech.len() as f64 * FRAME_SECS])
        .collect();
    // Shows the stretches' cues more than [`PEAK_SECS`] elsewhere than `top`.
    let elsewhere = |c: &Candidate| {
        edges
            .iter()
            .any(|&v| (c.timing.cue_at(v) - top.timing.cue_at(v)).abs() > PEAK_SECS)
    };
    let rival = candidates
        .iter()
        .filter(|c| c.timing.speed != top.timing.speed && elsewhere(c))
        .map(|c| c.onset)
        .fold(top.away, f64::max);
    if top.onset < MIN_ONSET
        || top.onset - rival < MIN_ONSET_LEAD
        || scorer.onset_cues(top.timing) < MIN_ONSET_CUES
    {
        return done(SyncOutcome::NoBetterFit);
    }
    // Close speeds that fit about as well here but would drift apart later in the film:
    // keep the current speed if it is one of them, else the more common mix-up, and ask
    // for another stretch to settle it.
    let (first, last) = scorer.cue_span();
    let drifts = |c: &Candidate| {
        [first, last]
            .iter()
            .any(|&t| (c.timing.at(t) - top.timing.at(t)).abs() > SAME_SECS)
    };
    let tied: Vec<Candidate> = candidates
        .iter()
        .filter(|c| !elsewhere(c) && top.onset - c.onset <= TIE)
        .copied()
        .collect();
    let ambiguous = tied.iter().any(drifts);
    let best = if ambiguous {
        tied.iter()
            .min_by_key(|c| {
                if (c.timing.speed - current.speed).abs() < 1e-6 {
                    0
                } else {
                    1 + SPEEDS
                        .iter()
                        .position(|&s| s == c.timing.speed)
                        .unwrap_or(SPEEDS.len())
                }
            })
            .copied()
            .unwrap_or(top)
    } else {
        top
    };
    let same_speed = (best.timing.speed - current.speed).abs() < 1e-6;
    let settled = !ambiguous && (same_speed || segments.len() > 1);
    let cues = scorer.onset_cues(best.timing);
    // Subtitles appear a moment before the words.
    let timing = Timing {
        delay: best.timing.delay - LEAD_SECS,
        speed: best.timing.speed,
    };
    let in_sync = same_speed
        && segments.iter().all(|s| {
            let middle = s.start + s.speech.len() as f64 * FRAME_SECS / 2.0;
            (timing.at(middle) - current.at(middle)).abs() < SAME_SECS
        });
    if in_sync {
        return Fit {
            outcome: SyncOutcome::AlreadyInSync,
            settled,
            cues,
        };
    }
    if best.onset - scorer.onset(current) < MIN_ONSET_LEAD {
        return done(SyncOutcome::NoBetterFit);
    }
    Fit {
        outcome: SyncOutcome::Improved {
            timing,
            score: scorer.score(timing).unwrap_or(before),
            before,
        },
        settled,
        cues,
    }
}

/// The best timing found for one speed.
#[derive(Debug, Clone, Copy)]
struct Candidate {
    timing: Timing,
    /// How well cue starts meet speech starts ([`Scorer::onset`]).
    onset: f64,
    /// The best onset of this speed with a delay more than [`PEAK_SECS`] away.
    away: f64,
}

/// One stretch of audio for [`Scorer`]: running speech count and the cues that can land
/// on it.
struct Track {
    prefix: Vec<u32>,
    start: f64,
    cues: Vec<Cue>,
}

struct Scorer {
    tracks: Vec<Track>,
    /// First and last cue time of the whole subtitle.
    span: (f64, f64),
    min_frames: u32,
}

impl Scorer {
    fn new(segments: &[Segment<'_>], cues: &[Cue], current: Timing) -> Self {
        // Only cues that some searched timing (or the current one) can put on a stretch;
        // the rest are skipped in every one of the thousands of tries.
        let mut timings: Vec<Timing> = SPEEDS
            .iter()
            .flat_map(|&speed| {
                [-1.0, 1.0].map(|side| Timing {
                    delay: side * (SEARCH_SECS + PEAK_SECS),
                    speed,
                })
            })
            .collect();
        timings.push(current);
        let tracks = segments
            .iter()
            .map(|s| {
                let end = s.start + s.speech.len() as f64 * FRAME_SECS;
                let lo = timings
                    .iter()
                    .map(|t| t.cue_at(s.start))
                    .fold(f64::INFINITY, f64::min)
                    - 1.0;
                let hi = timings
                    .iter()
                    .map(|t| t.cue_at(end))
                    .fold(f64::NEG_INFINITY, f64::max)
                    + 1.0;
                let mut prefix = Vec::with_capacity(s.speech.len() + 1);
                prefix.push(0u32);
                for &x in s.speech {
                    let last = prefix.last().copied().unwrap_or(0);
                    prefix.push(last + u32::from(x));
                }
                Track {
                    prefix,
                    start: s.start,
                    cues: cues
                        .iter()
                        .filter(|c| c.end >= lo && c.start <= hi)
                        .copied()
                        .collect(),
                }
            })
            .collect();
        let first = cues.iter().map(|c| c.start).fold(f64::INFINITY, f64::min);
        let last = cues.iter().map(|c| c.end).fold(f64::NEG_INFINITY, f64::max);
        Self {
            tracks,
            span: (first.min(last), last.max(first)),
            min_frames: (MIN_CUE_SECS / FRAME_SECS) as u32,
        }
    }

    fn cue_span(&self) -> (f64, f64) {
        self.span
    }

    /// Cue frames inside the audio and how many of them are on speech.
    fn coverage(&self, timing: Timing) -> (u32, u32) {
        let (mut total, mut on_speech) = (0u32, 0u32);
        for track in &self.tracks {
            let frames = track.prefix.len() - 1;
            let frame_of = |t: f64| {
                let f = ((timing.at(t) - track.start) / FRAME_SECS).round();
                f.clamp(0.0, frames as f64) as usize
            };
            for cue in &track.cues {
                let (a, b) = (frame_of(cue.start), frame_of(cue.end));
                if b > a {
                    total += (b - a) as u32;
                    on_speech += track.prefix[b] - track.prefix[a];
                }
            }
        }
        (total, on_speech)
    }

    /// Enough cue time lands inside the audio to judge `timing`.
    fn covers(&self, timing: Timing) -> bool {
        self.coverage(timing).0 >= self.min_frames
    }

    /// Share of the cue time inside the audio that falls on speech; `None` when too
    /// little cue time lands inside the audio.
    fn score(&self, timing: Timing) -> Option<f64> {
        let (total, on_speech) = self.coverage(timing);
        (total >= self.min_frames).then(|| f64::from(on_speech) / f64::from(total))
    }

    /// How many cue starts [`Scorer::onset`] judges for `timing`.
    fn onset_cues(&self, timing: Timing) -> usize {
        self.tracks
            .iter()
            .map(|track| {
                let frames = (track.prefix.len() - 1) as f64;
                track
                    .cues
                    .iter()
                    .filter(|cue| {
                        let f = ((timing.at(cue.start) - track.start) / FRAME_SECS).round();
                        f >= ONSET_FRAMES as f64 && f + ONSET_FRAMES as f64 <= frames
                    })
                    .count()
            })
            .sum()
    }

    /// How well cue starts sit on speech starts: speech just after each start, minus
    /// speech just before it (−1 to 1).
    fn onset(&self, timing: Timing) -> f64 {
        let (mut sum, mut n) = (0.0, 0usize);
        for track in &self.tracks {
            let frames = track.prefix.len() - 1;
            let speech = |a: usize, b: usize| {
                f64::from(track.prefix[b.min(frames)] - track.prefix[a.min(frames)])
            };
            for cue in &track.cues {
                let f = ((timing.at(cue.start) - track.start) / FRAME_SECS).round();
                if f < ONSET_FRAMES as f64 || f + ONSET_FRAMES as f64 > frames as f64 {
                    continue;
                }
                let f = f as usize;
                sum += speech(f, f + ONSET_FRAMES) - speech(f - ONSET_FRAMES, f);
                n += 1;
            }
        }
        if n == 0 {
            0.0
        } else {
            sum / (n * ONSET_FRAMES) as f64
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic pseudo-random numbers in [0, 1) (no `rand` in this crate).
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// A film's dialogue: cues of 1–5 s with 0.5–6 s pauses, from `from` to `to` seconds.
    fn dialogue(seed: u64, from: f64, to: f64) -> Vec<Cue> {
        let mut r = Lcg(seed);
        let mut t = from;
        let mut cues = Vec::new();
        while t < to {
            t += 0.5 + r.next() * 5.5;
            let len = 1.0 + r.next() * 4.0;
            cues.push(Cue {
                start: t,
                end: t + len,
            });
            t += len;
        }
        cues
    }

    /// Speech frames for the window `[start, start + secs)` where the actors really speak:
    /// each cue placed with `truth`; the words start just after the cue appears and end
    /// well before it goes (subtitles linger), with some
    /// pauses inside and some loud non-speech noise outside.
    fn speech_for(cues: &[Cue], truth: Timing, start: f64, secs: f64, seed: u64) -> Vec<bool> {
        let n = (secs / FRAME_SECS) as usize;
        let mut s = vec![false; n];
        let mut r = Lcg(seed);
        for cue in cues {
            let a = truth.at(cue.start) + 0.05;
            let b = truth.at(cue.end) - 0.5;
            let (fa, fb) = (
                ((a - start) / FRAME_SECS) as i64,
                ((b - start) / FRAME_SECS) as i64,
            );
            for f in fa.max(0)..fb.min(n as i64) {
                s[f as usize] = true;
            }
        }
        // Breaths inside sentences and effects between them.
        for _ in 0..(secs as usize / 3) {
            let at = (r.next() * n as f64) as usize;
            let len = 10 + (r.next() * 40.0) as usize;
            let v = r.next() < 0.5;
            s[at..(at + len).min(n)].fill(v);
        }
        s
    }

    #[test]
    fn the_window_sits_around_the_playhead_inside_downloaded_parts() {
        // A 100-minute film in 100 one-minute slices.
        let mut full = vec![true; 100];
        assert_eq!(
            pick_audio_window(&full, 6000.0, 3000.0),
            Some((2700.0, 600.0))
        );
        // Near the start it shifts right, never before 0:00.
        assert_eq!(pick_audio_window(&full, 6000.0, 60.0), Some((0.0, 600.0)));
        assert_eq!(
            pick_audio_window(&full, 6000.0, 5990.0),
            Some((5400.0, 600.0))
        );
        // Only minutes 40–46 downloaded around the playhead: 6 minutes less the margins.
        full.fill(false);
        full[40..46].fill(true);
        assert_eq!(
            pick_audio_window(&full, 6000.0, 2500.0),
            Some((2420.0, 320.0))
        );
        // Too short a stretch is not used; a longer one further away is.
        full.fill(false);
        full[50..52].fill(true);
        full[80..95].fill(true);
        assert_eq!(
            pick_audio_window(&full, 6000.0, 3060.0),
            Some((4820.0, 600.0))
        );
        // Nothing downloaded, or no length yet.
        assert_eq!(pick_audio_window(&[false; 100], 6000.0, 0.0), None);
        assert_eq!(pick_audio_window(&[true; 100], 0.0, 0.0), None);
        // A short episode, all there: all of it.
        assert_eq!(
            pick_audio_window(&[true; 10], 300.0, 100.0),
            Some((0.0, 300.0))
        );
    }

    #[test]
    fn a_part_just_long_enough_does_not_crash_on_rounding() {
        // Downloaded 150–510 s of a 5262.378 s video: b − secs came out a hair below a,
        // and `clamp` panicked.
        let d = 5262.378;
        let full: Vec<bool> = (0..1000)
            .map(|i| {
                let (a, b) = (i as f64 * d / 1000.0, (i + 1) as f64 * d / 1000.0);
                (150.0..=510.0).contains(&a) && b <= 510.0
            })
            .collect();
        let Some((start, secs)) = pick_audio_window(&full, d, 210.0) else {
            panic!("no window");
        };
        assert!(
            (start - 172.6).abs() < 0.1 && secs > 300.0,
            "{start} {secs}"
        );
        assert_eq!(pick_audio_windows(&full, d, 210.0, 3).len(), 1);
    }

    #[test]
    fn other_parts_of_the_film_are_tried_after_the_playhead() {
        let full = vec![true; 100];
        // 100 minutes, at minute 70: then minutes 25 and 50; 75 overlaps the first.
        assert_eq!(
            pick_audio_windows(&full, 6000.0, 4200.0, 3),
            vec![(3900.0, 600.0), (1200.0, 600.0), (2700.0, 600.0)]
        );
        assert_eq!(
            pick_audio_windows(&full, 6000.0, 4200.0, 1),
            vec![(3900.0, 600.0)]
        );
        // Only the first 20 minutes downloaded: all of them lie there, so one window.
        let mut start_only = vec![false; 100];
        start_only[..20].fill(true);
        assert_eq!(
            pick_audio_windows(&start_only, 6000.0, 600.0, 3),
            vec![(300.0, 600.0)]
        );
        assert!(pick_audio_windows(&[false; 100], 6000.0, 600.0, 3).is_empty());
    }

    #[test]
    fn utf16_subtitles_are_read_with_or_without_a_mark() {
        let srt = "1\r\n00:00:01,500 --> 00:00:03,000\r\nHéllo there\r\n\r\n\
                   2\r\n00:00:04,000 --> 00:00:06,250\r\nGeneral Kenobi\r\n";
        let le: Vec<u8> = srt.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let be: Vec<u8> = srt.encode_utf16().flat_map(u16::to_be_bytes).collect();
        for bytes in [
            [&[0xFF, 0xFE][..], &le].concat(),
            [&[0xFE, 0xFF][..], &be].concat(),
            le.clone(),
            be.clone(),
            [&[0xEF, 0xBB, 0xBF][..], srt.as_bytes()].concat(),
            srt.as_bytes().to_vec(),
        ] {
            let text = subtitle_text(&bytes);
            assert_eq!(text, srt);
            assert_eq!(parse_cues(&text).len(), 2);
        }
        // Latin-1 words do not hide the times.
        let latin1 = b"1\n00:00:01,000 --> 00:00:02,000\nCaf\xe9 cr\xe8me\n";
        assert_eq!(parse_cues(&subtitle_text(latin1)).len(), 1);
    }

    #[test]
    fn parses_srt_vtt_and_ass_and_skips_cues_without_words() {
        let srt = "\u{feff}1\r\n00:00:01,500 --> 00:00:03,000\r\nHello there.\r\n\r\n2\r\n00:00:04,000 --> 00:00:05,000\r\n[door slams]\r\n\r\n3\r\n00:01:02,250 --> 00:01:04,000\r\n<i>Who's there?</i>\r\n";
        assert_eq!(
            parse_cues(srt),
            vec![
                Cue {
                    start: 1.5,
                    end: 3.0
                },
                Cue {
                    start: 62.25,
                    end: 64.0
                }
            ]
        );
        let vtt = "WEBVTT\n\n00:05.000 --> 00:06.500 align:start position:10%\nYes.\n\n01:00:00.000 --> 01:00:02.000\n♪ la la ♪\n";
        assert_eq!(
            parse_cues(vtt),
            vec![Cue {
                start: 5.0,
                end: 6.5
            }]
        );
        let ass = "[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:10.00,0:00:12.50,Default,,0,0,0,,{\\i1}Run, now!{\\i0}\nDialogue: 0,0:00:13.00,0:00:14.00,Default,,0,0,0,,{\\an8}(MUSIC)\n";
        assert_eq!(
            parse_cues(ass),
            vec![Cue {
                start: 10.0,
                end: 12.5
            }]
        );
    }

    #[test]
    fn broken_times_and_empty_text_are_ignored() {
        let srt = "1\nxx:00:01,000 --> 00:00:02,000\nHi\n\n2\n00:00:05,000 --> 00:00:04,000\nBackwards\n\n3\n00:00:06,000 --> 00:00:07,000\n\n";
        assert!(parse_cues(srt).is_empty());
    }

    #[test]
    fn the_detector_finds_loud_stretches_over_quiet_noise() {
        let rate = 16_000u32;
        let mut r = Lcg(7);
        let secs = 20.0;
        let n = (secs * f64::from(rate)) as usize;
        let talking = |t: f64| {
            (2.0..5.0).contains(&t) || (9.0..9.6).contains(&t) || (14.0..18.0).contains(&t)
        };
        let samples: Vec<i16> = (0..n)
            .map(|i| {
                let t = i as f64 / f64::from(rate);
                let noise = (r.next() - 0.5) * 300.0;
                let voice = if talking(t) {
                    // A vowel-like tone that dips between syllables.
                    let syllable = (t * 4.0 * std::f64::consts::TAU).sin().abs();
                    (t * 180.0 * std::f64::consts::TAU).sin() * 8000.0 * (0.3 + 0.7 * syllable)
                } else {
                    0.0
                };
                (noise + voice) as i16
            })
            .collect();
        let frames = speech_frames(&samples, rate);
        assert_eq!(frames.len(), (secs / FRAME_SECS) as usize);
        let agree = frames
            .iter()
            .enumerate()
            .filter(|&(i, &s)| s == talking(i as f64 * FRAME_SECS))
            .count();
        assert!(
            agree as f64 / frames.len() as f64 > 0.95,
            "{agree} of {}",
            frames.len()
        );
    }

    #[test]
    fn silence_or_steady_noise_is_no_speech() {
        assert!(speech_frames(&[0; 16_000], 16_000).iter().all(|&s| !s));
        assert!(speech_frames(&[], 16_000).is_empty());
    }

    fn assert_found(outcome: SyncOutcome, truth: Timing) {
        let SyncOutcome::Improved {
            timing,
            score,
            before,
        } = outcome
        else {
            panic!("expected a new timing, got {outcome:?}");
        };
        assert!(
            (timing.speed - truth.speed).abs() < 1e-9,
            "{timing:?} vs {truth:?}"
        );
        assert!(
            (timing.delay - truth.delay).abs() < 0.1,
            "{timing:?} vs {truth:?}"
        );
        assert!(score > before);
    }

    #[test]
    fn finds_a_plain_delay() {
        let cues = dialogue(1, 0.0, 3000.0);
        let truth = Timing {
            delay: 3.27,
            speed: 1.0,
        };
        let (start, secs) = (1200.0, 600.0);
        let speech = speech_for(&cues, truth, start, secs, 2);
        assert_found(fit_timing(&speech, start, &cues, Timing::AS_IS), truth);
        // Subtitles that come too late, too.
        let truth = Timing {
            delay: -11.5,
            speed: 1.0,
        };
        let speech = speech_for(&cues, truth, start, secs, 3);
        assert_found(fit_timing(&speech, start, &cues, Timing::AS_IS), truth);
    }

    #[test]
    fn finds_a_frame_rate_mix_up_far_into_the_film() {
        // Timed for 25 fps, the video runs at 23.976: the gap grows to over 3 minutes.
        let cues = dialogue(4, 0.0, 6000.0);
        let truth = Timing {
            delay: 1.8,
            speed: 25.0 / 23.976,
        };
        let (start, secs) = (4500.0, 600.0);
        let speech = speech_for(&cues, truth, start, secs, 5);
        assert_found(fit_timing(&speech, start, &cues, Timing::AS_IS), truth);
    }

    #[test]
    fn finds_random_delays_and_speeds_across_films() {
        let mut r = Lcg(42);
        for film in 0..12u64 {
            let cues = dialogue(100 + film, 0.0, 6000.0);
            let delay = (r.next() - 0.5) * 80.0;
            // As is, or a PAL / 24 fps mix-up (the close 0.1 % speeds can't be told apart in
            // ten minutes; see the tie-break in `fit_timing`).
            let speed =
                [1.0, 25.0 / 23.976, 23.976 / 25.0, 25.0 / 24.0, 24.0 / 25.0][film as usize % 5];
            let truth = Timing {
                delay: if speed == 1.0 { delay } else { delay / 20.0 },
                speed,
            };
            let start = 300.0 + r.next() * 4500.0;
            let speech = speech_for(&cues, truth, start, 600.0, 200 + film);
            let outcome = fit_timing(&speech, start, &cues, Timing::AS_IS);
            let SyncOutcome::Improved { timing, .. } = outcome else {
                panic!("film {film}: {truth:?} not found, got {outcome:?}");
            };
            // Judge where it matters: the cues in this window land within 0.1 s.
            let mid = start + 300.0;
            let cue_mid = (mid - truth.delay) / truth.speed;
            for c in [cue_mid - 280.0, cue_mid, cue_mid + 280.0] {
                assert!(
                    (timing.at(c) - truth.at(c)).abs() < 0.1,
                    "film {film}: {timing:?} vs {truth:?}"
                );
            }
        }
    }

    /// A film's soundtrack: music and effects in stretches of 0.5–4 s until about
    /// `share` of the audio sounds like speech to the detector.
    fn add_soundtrack(speech: &mut [bool], share: f64, seed: u64) {
        let mut r = Lcg(seed);
        let n = speech.len();
        while (speech.iter().filter(|&&s| s).count() as f64) < share * n as f64 {
            let at = (r.next() * n as f64) as usize;
            let len = 50 + (r.next() * 350.0) as usize;
            speech[at..(at + len).min(n)].fill(true);
        }
    }

    #[test]
    fn a_loud_soundtrack_does_not_hide_a_frame_rate_mix_up() {
        // Found with a real film: 70 % of its audio passed for speech, so every timing put
        // about as much cue time on "speech" and a 25 fps subtitle was left as it was.
        for film in 0..4u64 {
            let cues = dialogue(300 + film, 0.0, 6000.0);
            let truth = Timing {
                delay: 2.5,
                speed: 25.0 / 23.976,
            };
            let start = 900.0 + 1000.0 * film as f64;
            let mut speech = speech_for(&cues, truth, start, 600.0, 400 + film);
            add_soundtrack(&mut speech, 0.7, 500 + film);
            assert_found(fit_timing(&speech, start, &cues, Timing::AS_IS), truth);
        }
        // With the right timing in place, the same audio says so.
        let cues = dialogue(310, 0.0, 6000.0);
        let truth = Timing {
            delay: -1.0,
            speed: 1.0,
        };
        let mut speech = speech_for(&cues, truth, 1200.0, 600.0, 410);
        add_soundtrack(&mut speech, 0.7, 510);
        assert_eq!(
            fit_timing(&speech, 1200.0, &cues, truth),
            SyncOutcome::AlreadyInSync
        );
        // Soundtrack only: no answer.
        let mut noise = vec![false; 60_000];
        add_soundtrack(&mut noise, 0.7, 520);
        assert_eq!(
            fit_timing(&noise, 1200.0, &cues, Timing::AS_IS),
            SyncOutcome::NoBetterFit
        );
    }

    #[test]
    fn close_speeds_are_settled_by_a_second_stretch_far_away() {
        // 24 against 23.976 fps: 0.1 % apart, 0.3 s over five minutes, 3.6 s over an hour.
        let cues = dialogue(41, 0.0, 6000.0);
        let truth = Timing {
            delay: 1.5,
            speed: 24.0 / 23.976,
        };
        let early = speech_for(&cues, truth, 300.0, 300.0, 42);
        let late = speech_for(&cues, truth, 4200.0, 300.0, 43);
        let first = Segment {
            speech: &early,
            start: 300.0,
        };
        let one = fit_segments(&[first], &cues, Timing::AS_IS);
        // One short stretch cannot tell, so it asks for another.
        assert!(!one.settled, "{one:?}");
        let second = Segment {
            speech: &late,
            start: 4200.0,
        };
        let both = fit_segments(&[first, second], &cues, Timing::AS_IS);
        assert!(both.settled);
        assert_found(both.outcome, truth);
    }

    const TEST_RATE: u32 = 16_000;

    /// Audio samples at [`TEST_RATE`] that the detector reads as `speech`.
    fn pcm_for(speech: &[bool], seed: u64) -> Vec<i16> {
        let mut r = Lcg(seed);
        let per = (f64::from(TEST_RATE) * FRAME_SECS) as usize;
        speech
            .iter()
            .flat_map(|&s| {
                let level = if s { 8000.0 } else { 150.0 };
                (0..per)
                    .map(|_| ((r.next() * 2.0 - 1.0) * level) as i16)
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    #[tokio::test]
    async fn a_silent_centre_channel_falls_back_to_the_mix() {
        let cues: Arc<[Cue]> = dialogue(51, 0.0, 3000.0).into();
        let truth = Timing {
            delay: -2.4,
            speed: 1.0,
        };
        let (start, secs) = (900.0, 300.0);
        let mix = pcm_for(&speech_for(&cues, truth, start, secs, 52), 53);
        let quiet_centre = pcm_for(&vec![false; (secs / FRAME_SECS) as usize], 54);
        let run = sync_to_audio(cues, &[(start, secs)], Timing::AS_IS, TEST_RATE, |_, _| {
            let takes = vec![quiet_centre.clone(), mix.clone()];
            async move { Ok::<_, tokio::task::JoinError>(Some(takes)) }
        })
        .await
        .unwrap_or_else(|e| panic!("{e}"));
        let Some(outcome) = run.outcome else {
            panic!("no outcome")
        };
        assert_found(outcome, truth);
    }

    #[tokio::test]
    async fn a_new_speed_is_confirmed_with_the_next_stretch() {
        let cues: Arc<[Cue]> = dialogue(61, 0.0, 6000.0).into();
        let truth = Timing {
            delay: 0.8,
            speed: 25.0 / 23.976,
        };
        let windows = [(1500.0, 600.0), (3000.0, 600.0), (4500.0, 600.0)];
        let audio: Vec<Vec<i16>> = windows
            .iter()
            .zip(70..)
            .map(|(&(s, l), seed)| pcm_for(&speech_for(&cues, truth, s, l, seed), seed))
            .collect();
        let run = sync_to_audio(cues, &windows, Timing::AS_IS, TEST_RATE, |start, _| {
            let i = windows.iter().position(|w| w.0 == start).unwrap_or(0);
            let take = audio[i].clone();
            async move { Ok::<_, tokio::task::JoinError>(Some(vec![take])) }
        })
        .await
        .unwrap_or_else(|e| panic!("{e}"));
        // The first stretch found it, the second confirmed it together with the first.
        assert_eq!(run.tries.len(), 2, "{:?}", run.tries);
        assert!(run.tries[1].joint);
        let Some(outcome) = run.outcome else {
            panic!("no outcome")
        };
        assert_found(outcome, truth);
    }

    #[tokio::test]
    async fn a_slow_read_stops_trying_further_stretches() {
        let cues: Arc<[Cue]> = dialogue(91, 0.0, 6000.0).into();
        // Speech that fits no timing, read slowly: after the budget no third stretch.
        let noise = pcm_for(&speech_for(&cues, Timing::AS_IS, 0.0, 300.0, 92), 93);
        let windows = [(600.0, 300.0), (2000.0, 300.0), (4000.0, 300.0)];
        let run = sync_within(
            Duration::from_millis(30),
            cues,
            &windows,
            Timing::AS_IS,
            TEST_RATE,
            |_, _| {
                let take = noise.clone();
                async move {
                    tokio::time::sleep(Duration::from_millis(40)).await;
                    Ok::<_, tokio::task::JoinError>(Some(vec![take]))
                }
            },
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(run.tries.len(), 1, "{:?}", run.tries);
        assert_eq!(run.outcome, Some(SyncOutcome::NoBetterFit));
    }

    #[test]
    fn a_timing_that_already_fits_is_left_alone() {
        let cues = dialogue(6, 0.0, 3000.0);
        let current = Timing {
            delay: 2.0,
            speed: 1.0,
        };
        let speech = speech_for(&cues, current, 600.0, 600.0, 7);
        assert_eq!(
            fit_timing(&speech, 600.0, &cues, current),
            SyncOutcome::AlreadyInSync
        );
    }

    #[test]
    fn audio_unrelated_to_the_cues_gives_no_new_timing() {
        let cues = dialogue(8, 0.0, 3000.0);
        // Speech from another film's dialogue.
        let other = dialogue(99, 0.0, 3000.0);
        let speech = speech_for(&other, Timing::AS_IS, 600.0, 600.0, 9);
        assert_eq!(
            fit_timing(&speech, 600.0, &cues, Timing::AS_IS),
            SyncOutcome::NoBetterFit
        );
    }

    #[test]
    fn too_little_audio_or_too_few_cues_is_not_judged() {
        let cues = dialogue(10, 0.0, 3000.0);
        let speech = speech_for(&cues, Timing::AS_IS, 600.0, 60.0, 11);
        assert_eq!(
            fit_timing(&speech, 600.0, &cues, Timing::AS_IS),
            SyncOutcome::NotEnoughData
        );
        let few = [Cue {
            start: 650.0,
            end: 652.0,
        }];
        let speech = speech_for(&cues, Timing::AS_IS, 600.0, 600.0, 12);
        assert_eq!(
            fit_timing(&speech, 600.0, &few, Timing::AS_IS),
            SyncOutcome::NotEnoughData
        );
        assert_eq!(
            fit_timing(&vec![false; 60_000], 600.0, &cues, Timing::AS_IS),
            SyncOutcome::NotEnoughData
        );
    }
}
