//! Automatic subtitle timing (ADR 0050): where speech is in a stretch of audio, and the
//! subtitle delay and speed that put the cues on it.
//!
//! The player shows a cue at `cue × speed + delay` (mpv `sub-speed`, `sub-delay`). The fit
//! tries a few frame-rate speeds and every delay near "no change", scores each by how much
//! cue time falls on speech, and only answers with a new timing when it is clearly better.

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

    fn at(self, cue_time: f64) -> f64 {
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
const SPEEDS: [f64; 7] = [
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
const MIN_ONSET_LEAD: f64 = 0.08;
const PEAK_SECS: f64 = 2.0;
/// Timings that put this share of cue time on speech, less than the best, still compete.
const SCORE_SLACK: f64 = 0.03;
/// How long before the words a subtitle appears.
const LEAD_SECS: f64 = 0.1;
/// A found delay this close to the current one (same speed) counts as "already in sync".
const SAME_SECS: f64 = 0.25;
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
        let start = (position - secs / 2.0).clamp(a, b - secs);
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

/// Finds the subtitle timing that puts `cues` on the speech in `speech` (frames of
/// [`FRAME_SECS`], the first at `window_start` seconds of the video), compared with the
/// player's `current` timing.
pub fn fit_timing(
    speech: &[bool],
    window_start: f64,
    cues: &[Cue],
    current: Timing,
) -> SyncOutcome {
    let frames = speech.len();
    if (frames as f64) * FRAME_SECS < MIN_AUDIO_SECS {
        return SyncOutcome::NotEnoughData;
    }
    let mut prefix = Vec::with_capacity(frames + 1);
    prefix.push(0u32);
    for &s in speech {
        let last = prefix.last().copied().unwrap_or(0);
        prefix.push(last + u32::from(s));
    }
    let chance = f64::from(prefix[frames]) / frames as f64;
    if chance < 0.05 {
        return SyncOutcome::NotEnoughData;
    }
    let scorer = Scorer {
        prefix: &prefix,
        window_start,
        cues,
        min_frames: (MIN_CUE_SECS / FRAME_SECS) as u32,
    };
    let Some(before) = scorer.score(current) else {
        return SyncOutcome::NotEnoughData;
    };
    let mut candidates: Vec<Candidate> = Vec::new();
    for speed in SPEEDS {
        let steps = (SEARCH_SECS / COARSE_SECS) as i32;
        // (delay, share of cue time on speech, cue-start fit) every 0.1 s.
        let coarse: Vec<(f64, f64, f64)> = (-steps..=steps)
            .filter_map(|k| {
                let timing = Timing {
                    delay: f64::from(k) * COARSE_SECS,
                    speed,
                };
                scorer
                    .score(timing)
                    .map(|s| (timing.delay, s, scorer.onset(timing)))
            })
            .collect();
        let top = coarse.iter().map(|c| c.1).fold(f64::NEG_INFINITY, f64::max);
        // Cues outlast their words and a soundtrack is loud throughout, so many delays
        // put about as much cue time on "speech": of those, the one where cues start as
        // speech starts (subtitles appear with the words, then linger).
        let best_of = |options: &mut dyn Iterator<Item = (f64, f64, f64)>| {
            options
                .filter(|c| c.1 >= top - SCORE_SLACK)
                .max_by(|a, b| a.2.total_cmp(&b.2))
        };
        let Some((rough, _, _)) = best_of(&mut coarse.iter().copied()) else {
            continue;
        };
        let mut fine = (-20..=20).filter_map(|k| {
            let timing = Timing {
                delay: rough + f64::from(k) * FRAME_SECS,
                speed,
            };
            scorer
                .score(timing)
                .map(|s| (timing.delay, s, scorer.onset(timing)))
        });
        let Some((delay, score, onset)) = best_of(&mut fine) else {
            continue;
        };
        // The best cue-start fit of this speed with a clearly different delay.
        let away = coarse
            .iter()
            .filter(|c| (c.0 - delay).abs() > PEAK_SECS)
            .map(|c| c.2)
            .fold(f64::NEG_INFINITY, f64::max);
        candidates.push(Candidate {
            timing: Timing { delay, speed },
            score,
            onset,
            away,
        });
    }
    // In a film, music and effects are loud too: the share of cue time on "speech" is
    // much the same for every timing. Where cues start as speech starts is what stands
    // out, and also tells close speeds (25/24 against 25/23.976) apart.
    let top = candidates
        .iter()
        .map(|c| c.score)
        .fold(f64::NEG_INFINITY, f64::max);
    let Some(best) = candidates
        .iter()
        .filter(|c| c.score >= top - SCORE_SLACK)
        .max_by(|a, b| a.onset.total_cmp(&b.onset))
    else {
        return SyncOutcome::NotEnoughData;
    };
    let window_end = window_start + frames as f64 * FRAME_SECS;
    // Another speed that puts the window's cues somewhere else is a rival; a close speed
    // that shows them at about the same times is the same answer.
    let rival = candidates
        .iter()
        .filter(|c| c.timing.speed != best.timing.speed)
        .filter(|c| {
            [window_start, window_end]
                .iter()
                .any(|&v| (c.timing.cue_at(v) - best.timing.cue_at(v)).abs() > PEAK_SECS)
        })
        .map(|c| c.onset)
        .fold(best.away, f64::max);
    if best.onset < MIN_ONSET || best.onset - rival < MIN_ONSET_LEAD {
        return SyncOutcome::NoBetterFit;
    }
    // Subtitles appear a moment before the words.
    let timing = Timing {
        delay: best.timing.delay - LEAD_SECS,
        speed: best.timing.speed,
    };
    let middle = window_start + frames as f64 * FRAME_SECS / 2.0;
    let same_speed = (timing.speed - current.speed).abs() < 1e-6;
    if same_speed && (timing.at(middle) - current.at(middle)).abs() < SAME_SECS {
        return SyncOutcome::AlreadyInSync;
    }
    if best.onset - scorer.onset(current) < MIN_ONSET_LEAD {
        return SyncOutcome::NoBetterFit;
    }
    SyncOutcome::Improved {
        timing,
        score: best.score,
        before,
    }
}

/// The best timing found for one speed.
struct Candidate {
    timing: Timing,
    /// Share of cue time on speech.
    score: f64,
    /// How well cue starts meet speech starts ([`Scorer::onset`]).
    onset: f64,
    /// The best onset of this speed with a delay more than [`PEAK_SECS`] away.
    away: f64,
}

struct Scorer<'a> {
    prefix: &'a [u32],
    window_start: f64,
    cues: &'a [Cue],
    min_frames: u32,
}

impl Scorer<'_> {
    /// Share of the cue time inside the audio that falls on speech; `None` when too
    /// little cue time lands inside the audio.
    fn score(&self, timing: Timing) -> Option<f64> {
        let frames = self.prefix.len() - 1;
        let frame_of = |t: f64| {
            let f = ((timing.at(t) - self.window_start) / FRAME_SECS).round();
            f.clamp(0.0, frames as f64) as usize
        };
        let (mut total, mut on_speech) = (0u32, 0u32);
        for cue in self.cues {
            let (a, b) = (frame_of(cue.start), frame_of(cue.end));
            if b > a {
                total += (b - a) as u32;
                on_speech += self.prefix[b] - self.prefix[a];
            }
        }
        (total >= self.min_frames).then(|| f64::from(on_speech) / f64::from(total))
    }

    /// How well cue starts sit on speech starts: speech just after each start, minus
    /// speech just before it (−1 to 1).
    fn onset(&self, timing: Timing) -> f64 {
        let frames = self.prefix.len() - 1;
        let speech =
            |a: usize, b: usize| f64::from(self.prefix[b.min(frames)] - self.prefix[a.min(frames)]);
        let (mut sum, mut n) = (0.0, 0usize);
        for cue in self.cues {
            let f = ((timing.at(cue.start) - self.window_start) / FRAME_SECS).round();
            if f < ONSET_FRAMES as f64 || f + ONSET_FRAMES as f64 > frames as f64 {
                continue;
            }
            let f = f as usize;
            sum += speech(f, f + ONSET_FRAMES) - speech(f - ONSET_FRAMES, f);
            n += 1;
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
