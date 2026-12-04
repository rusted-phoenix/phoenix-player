//! Shifting WebVTT cues for a converted stream that starts part-way into the film.

use std::fmt::Write;

/// Moves every cue `offset_secs` earlier: a converted stream started at 10:00 plays
/// 10:00 as 0:00. Cues that end before the start are dropped, a cue running across it
/// starts at 0. Everything outside the timing lines is kept as it is.
pub fn shift_vtt(vtt: &str, offset_secs: u64) -> String {
    if offset_secs == 0 {
        return vtt.to_owned();
    }
    let offset_ms = offset_secs.saturating_mul(1000);
    let text = vtt.replace("\r\n", "\n");
    let mut out = String::with_capacity(text.len());
    for (i, block) in text.split("\n\n").enumerate() {
        let shifted = match block.lines().position(|l| l.contains("-->")) {
            None => Some(block.to_owned()),
            Some(at) => shift_block(block, at, offset_ms),
        };
        if let Some(b) = shifted {
            if i > 0 && !out.is_empty() {
                out.push_str("\n\n");
            }
            out.push_str(&b);
        }
    }
    out
}

fn shift_block(block: &str, timing_line: usize, offset_ms: u64) -> Option<String> {
    let lines: Vec<&str> = block.lines().collect();
    let timing = lines.get(timing_line)?;
    let (start, rest) = timing.split_once("-->")?;
    let rest = rest.trim_start();
    let (end, settings) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let start_ms = parse_ts(start.trim())?;
    let end_ms = parse_ts(end.trim())?;
    if end_ms <= offset_ms {
        return None;
    }
    let mut line = format!(
        "{} --> {}",
        format_ts(start_ms.saturating_sub(offset_ms)),
        format_ts(end_ms - offset_ms)
    );
    if !settings.trim().is_empty() {
        let _ = write!(line, " {}", settings.trim());
    }
    let mut out: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
    out[timing_line] = line;
    Some(out.join("\n"))
}

/// `HH:MM:SS.mmm` or `MM:SS.mmm` to milliseconds.
fn parse_ts(ts: &str) -> Option<u64> {
    let (clock, ms) = ts.split_once('.')?;
    let ms: u64 = ms.parse().ok()?;
    let parts: Vec<u64> = clock
        .split(':')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    let secs = match parts.as_slice() {
        [h, m, s] => h * 3600 + m * 60 + s,
        [m, s] => m * 60 + s,
        _ => return None,
    };
    Some(secs * 1000 + ms)
}

fn format_ts(ms: u64) -> String {
    let s = ms / 1000;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        s / 3600,
        (s % 3600) / 60,
        s % 60,
        ms % 1000
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "WEBVTT\n\n1\n00:00:05.000 --> 00:00:07.500\nBefore the start\n\n\
                          2\n00:09:59.000 --> 00:10:02.250 align:start\nAcross it\n\n\
                          3\n01:00:00.000 --> 01:00:03.000\nLater\nsecond line";

    #[test]
    fn cues_move_with_the_stream_start() {
        let out = shift_vtt(SAMPLE, 600);
        assert!(out.starts_with("WEBVTT\n\n"));
        assert!(!out.contains("Before the start"));
        assert!(out.contains("00:00:00.000 --> 00:00:02.250 align:start\nAcross it"));
        assert!(out.contains("00:50:00.000 --> 00:50:03.000\nLater\nsecond line"));
    }

    #[test]
    fn no_offset_changes_nothing() {
        assert_eq!(shift_vtt(SAMPLE, 0), SAMPLE);
    }

    #[test]
    fn short_timestamps_and_crlf_are_read() {
        let out = shift_vtt("WEBVTT\r\n\r\n10:05.000 --> 10:06.000\r\nHi", 600);
        assert!(out.contains("00:00:05.000 --> 00:00:06.000\nHi"), "{out}");
    }
}
