//! Video quality labels ("480p", "1080p", "2160p", "3D") with ordering.

use serde::{Deserialize, Serialize};
use std::fmt;

/// A torrent's video quality as advertised by the catalog.
///
/// Ordered by vertical resolution, so `max()` picks the best one.
/// Unknown labels sort lowest and keep their original text.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Quality {
    /// Vertical resolution in pixels (0 when unknown, e.g. "3D").
    pub height: u32,
    /// Label as shown to users ("1080p").
    pub label: String,
}

impl Quality {
    /// Parses labels like `"1080p"`, `"2160p"`, `"4k"`, `"720"`.
    ///
    /// Returns `None` for labels that are not a quality at all
    /// (the API sends a bogus `"0"` key next to real ones).
    pub fn parse(label: &str) -> Option<Self> {
        let trimmed = label.trim();
        if trimmed.is_empty() || trimmed == "0" {
            return None;
        }
        let lower = trimmed.to_ascii_lowercase();
        let height = if lower == "4k" || lower == "uhd" {
            2160
        } else {
            lower
                .trim_end_matches('p')
                .parse::<u32>()
                .unwrap_or_default()
        };
        Some(Self {
            height,
            label: trimmed.to_owned(),
        })
    }
}

impl PartialOrd for Quality {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Quality {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.height
            .cmp(&other.height)
            .then_with(|| self.label.cmp(&other.label))
    }
}

impl fmt::Display for Quality {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_labels() {
        assert_eq!(Quality::parse("1080p").map(|q| q.height), Some(1080));
        assert_eq!(Quality::parse("2160p").map(|q| q.height), Some(2160));
        assert_eq!(Quality::parse("4K").map(|q| q.height), Some(2160));
        assert_eq!(Quality::parse("3D").map(|q| q.height), Some(0));
    }

    #[test]
    fn rejects_bogus_zero_key() {
        assert_eq!(Quality::parse("0"), None);
        assert_eq!(Quality::parse(""), None);
    }

    #[test]
    fn orders_by_height() {
        let mut v: Vec<Quality> = ["720p", "2160p", "480p", "1080p"]
            .iter()
            .filter_map(|l| Quality::parse(l))
            .collect();
        v.sort();
        let labels: Vec<_> = v.iter().map(|q| q.label.as_str()).collect();
        assert_eq!(labels, ["480p", "720p", "1080p", "2160p"]);
    }
}
