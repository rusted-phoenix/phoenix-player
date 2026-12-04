//! Subtitle text formats shared by the stream servers (casting sends both).

/// WebVTT to SubRip, for TVs that only read SRT: numbered cues, `,` before the
/// milliseconds, cue settings, `NOTE`/`STYLE`/`REGION` blocks and tags like `<c>` dropped.
pub fn vtt_to_srt(vtt: &str) -> String {
    let text = vtt
        .strip_prefix('\u{feff}')
        .unwrap_or(vtt)
        .replace("\r\n", "\n");
    let mut out = String::with_capacity(text.len());
    let mut n = 0u32;
    for block in text.split("\n\n") {
        let lines: Vec<&str> = block.lines().collect();
        let Some(at) = lines.iter().position(|l| l.contains("-->")) else {
            continue;
        };
        let Some((start, rest)) = lines[at].split_once("-->") else {
            continue;
        };
        let end = rest.split_whitespace().next().unwrap_or_default();
        let (Some(start), Some(end)) = (srt_time(start.trim()), srt_time(end)) else {
            continue;
        };
        let body: Vec<String> = lines[at + 1..]
            .iter()
            .map(|l| strip_vtt_tags(l))
            .filter(|l| !l.trim().is_empty())
            .collect();
        if body.is_empty() {
            continue;
        }
        n += 1;
        out.push_str(&format!("{n}\n{start} --> {end}\n{}\n\n", body.join("\n")));
    }
    out
}

/// Subtitle file bytes as text: UTF-8 (BOM or not), UTF-16 with a BOM, else Windows-1252
/// (most older SRT files; a superset of Latin-1).
pub fn decode_subtitle_bytes(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    let utf16 = |rest: &[u8], le: bool| {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| {
                if le {
                    u16::from_le_bytes([c[0], c[1]])
                } else {
                    u16::from_be_bytes([c[0], c[1]])
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        return utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xfe, 0xff]) {
        return utf16(rest, false);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    bytes.iter().map(|&b| windows_1252(b)).collect()
}

/// One Windows-1252 byte as a char (0x80..=0x9F differ from Latin-1).
fn windows_1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9f => HIGH[usize::from(b - 0x80)],
        _ => char::from(b),
    }
}

/// `HH:MM:SS.mmm` / `MM:SS.mmm` to `HH:MM:SS,mmm`.
fn srt_time(ts: &str) -> Option<String> {
    let (clock, ms) = ts.split_once('.')?;
    let parts: Vec<&str> = clock.split(':').collect();
    let (h, m, s) = match parts.as_slice() {
        [h, m, s] => (
            h.parse::<u32>().ok()?,
            m.parse::<u32>().ok()?,
            s.parse::<u32>().ok()?,
        ),
        [m, s] => (0, m.parse::<u32>().ok()?, s.parse::<u32>().ok()?),
        _ => return None,
    };
    let ms: u32 = ms.parse().ok()?;
    Some(format!("{h:02}:{m:02}:{s:02},{ms:03}"))
}

/// Drops WebVTT-only tags (`<c.yellow>`, `<v Bob>`, `<00:01.000>`), keeps `<i>`, `<b>`, `<u>`.
fn strip_vtt_tags(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('>') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let tag = &rest[open..=open + close];
        let name = tag.trim_start_matches(['<', '/']).trim_end_matches('>');
        if matches!(name, "i" | "b" | "u") {
            out.push_str(tag);
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webvtt_becomes_numbered_srt() {
        let vtt = "\u{feff}WEBVTT\r\n\r\nNOTE made up\r\n\r\n1\r\n00:00:05.000 --> 00:00:07.500 align:start\r\n\
                   <v Bob><i>Hello</i> there</v>\r\n\r\n10:02.250 --> 10:04.000\r\n<c.yellow>Second</c>\r\nline";
        assert_eq!(
            vtt_to_srt(vtt),
            "1\n00:00:05,000 --> 00:00:07,500\n<i>Hello</i> there\n\n\
             2\n00:10:02,250 --> 00:10:04,000\nSecond\nline\n\n"
        );
    }

    #[test]
    fn subtitle_files_in_any_common_encoding_become_text() {
        assert_eq!(decode_subtitle_bytes("Grüße".as_bytes()), "Grüße");
        assert_eq!(decode_subtitle_bytes(b"\xef\xbb\xbfHi"), "Hi");
        // Windows-1252: é (Latin-1 range) and the curly quote and euro sign (0x80..0x9F).
        assert_eq!(
            decode_subtitle_bytes(b"caf\xe9 \x93ok\x94 5\x80"),
            "café “ok” 5€"
        );
        assert_eq!(decode_subtitle_bytes(b"\xff\xfeH\x00i\x00"), "Hi");
        assert_eq!(decode_subtitle_bytes(b"\xfe\xff\x00H\x00i"), "Hi");
    }

    #[test]
    fn empty_or_broken_cues_are_skipped() {
        assert_eq!(
            vtt_to_srt("WEBVTT\n\n00:00:01.000 --> 00:00:02.000\n\n"),
            ""
        );
        assert_eq!(vtt_to_srt("WEBVTT\n\nnot --> a time\nx"), "");
    }
}
