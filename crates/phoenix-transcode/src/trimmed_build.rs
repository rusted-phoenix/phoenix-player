//! Test helper: what the trimmed FFmpeg built for phones (`tools/ffmpeg-common.sh`, used by
//! the Android programs and the iOS in-app FFmpeg) leaves out of a set of `ffmpeg`
//! arguments. Desktops run full FFmpeg builds, so a filter missing there only fails on a
//! phone, with "No such filter" and nothing else to see.

/// The component lists the phone builds are configured with.
const SCRIPT: &str = include_str!("../../../tools/ffmpeg-common.sh");

/// The names in the script's `NAME=( … )` list.
fn list(name: &str) -> Vec<&'static str> {
    // At a line start: `MUXERS=(` is also the end of `DEMUXERS=(`.
    let start = format!("\n{name}=(");
    let Some(at) = SCRIPT.find(&start) else {
        panic!("{name} not found in tools/ffmpeg-common.sh");
    };
    let rest = &SCRIPT[at + start.len()..];
    let Some(end) = rest.find(')') else {
        panic!("{name} list not closed in tools/ffmpeg-common.sh");
    };
    rest[..end].split_whitespace().collect()
}

/// The filter names in a filter graph (`[in]a=x,b;[y]c[out]` → a, b, c). Labels in
/// brackets and quoted option values (`'min(1920,iw)'`) are skipped.
fn graph_filters(graph: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut name = String::new();
    // Past the filter's name, into its options.
    let mut in_options = false;
    let (mut in_label, mut in_quote) = (false, false);
    for ch in graph.chars() {
        match ch {
            '\'' => in_quote = !in_quote,
            _ if in_quote => {}
            '[' => in_label = true,
            ']' => in_label = false,
            _ if in_label => {}
            ',' | ';' => {
                names.push(std::mem::take(&mut name));
                in_options = false;
            }
            '=' => in_options = true,
            _ if !in_options => name.push(ch),
            _ => {}
        }
    }
    names.push(name);
    names
        .into_iter()
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .collect()
}

/// The configure name of the muxer `-f format` picks: raw PCM formats (`s16le`, `u8`,
/// `f32be`) are `pcm_…` there.
fn muxer_component(format: &str) -> String {
    let width = format
        .get(1..)
        .unwrap_or_default()
        .trim_end_matches("le")
        .trim_end_matches("be");
    let pcm = format.starts_with(['s', 'u', 'f']) && width.parse::<u8>().is_ok();
    if pcm || matches!(format, "alaw" | "mulaw") {
        format!("pcm_{format}")
    } else {
        format.to_owned()
    }
}

/// The filters, output formats, bitstream filters and audio encoders `args` use that the
/// phone builds leave out, as `kind name`.
pub(crate) fn missing(args: &[String]) -> Vec<String> {
    let (filters, muxers, bsfs, encoders) = (
        list("FILTERS"),
        list("MUXERS"),
        list("BSFS"),
        list("ENCODERS"),
    );
    let mut missing = Vec::new();
    let mut check = |kind: &str, name: &str, have: &[&str]| {
        if !have.contains(&name) {
            missing.push(format!("{kind} {name}"));
        }
    };
    for pair in args.windows(2) {
        let (flag, value) = (pair[0].as_str(), pair[1].as_str());
        match flag {
            "-vf" | "-af" | "-filter_complex" => {
                for f in graph_filters(value) {
                    check("filter", &f, &filters);
                }
            }
            // lavfi is the test-source input device, enabled on its own.
            "-f" if value != "lavfi" => check("muxer", &muxer_component(value), &muxers),
            _ if flag.starts_with("-bsf") => {
                for b in graph_filters(value) {
                    check("bsf", &b, &bsfs);
                }
            }
            "-c:a" if value != "copy" => check("encoder", value, &encoders),
            _ => {}
        }
    }
    missing
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_lists_and_the_names_in_a_graph() {
        assert!(list("FILTERS").contains(&"aresample"));
        assert!(list("MUXERS").contains(&"mpegts"));
        assert_eq!(
            graph_filters("[0:2]asetnsamples=n=4096:p=0,asplit=2[x][y];[x]pan=mono|c0=FC[c]"),
            ["asetnsamples", "asplit", "pan"]
        );
        assert_eq!(
            graph_filters("scale=w='min(1920,iw)':h='min(1080,ih)',format=nv12"),
            ["scale", "format"]
        );
        let args: Vec<String> = ["-af", "aresample,nosuchfilter=1", "-f", "nosuchformat"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        assert_eq!(
            missing(&args),
            ["filter nosuchfilter", "muxer nosuchformat"]
        );
        // `-f s16le` is the `pcm_s16le` muxer in FFmpeg's configure (the first fix
        // listed `s16le`, which configure ignores).
        assert_eq!(muxer_component("s16le"), "pcm_s16le");
        assert_eq!(muxer_component("u8"), "pcm_u8");
        assert_eq!(muxer_component("mpegts"), "mpegts");
        assert_eq!(muxer_component("hls"), "hls");
    }
}
