//! Choosing which file inside a torrent to play.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// Extensions libmpv can play that we treat as "the video".
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "mov", "wmv", "webm", "ts", "m2ts", "mpg", "mpeg", "flv", "ogv",
];

/// A file inside a torrent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// Index of the file in the torrent (what the engine streams by).
    pub index: usize,
    /// Path inside the torrent, `/`-separated.
    pub path: String,
    /// Size in bytes.
    pub size: u64,
}

/// What we know about the file we want.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHint {
    /// Path from the catalog (season packs carry it), any separator style.
    pub path: Option<String>,
    /// `(season, episode)` for show episodes.
    pub season_episode: Option<(u32, u32)>,
}

/// True when the path has a playable video extension.
pub fn is_video_file(path: &str) -> bool {
    path.rsplit_once('.')
        .map(|(_, ext)| VIDEO_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

fn normalize(path: &str) -> String {
    path.replace('\\', "/").trim_matches('/').to_lowercase()
}

/// True for sample clips and bundled trailers: a `sample`/`trailer` word in the file name
/// or a `Sample`/`Samples`/`Trailers` folder. Title words don't count, so files of
/// *Trailer Park Boys* or *The Sample* are not treated as extras.
fn is_sample(path: &str) -> bool {
    let normalized = normalize(path);
    let mut parts: Vec<&str> = normalized.split('/').collect();
    let Some(name) = parts.pop() else {
        return false;
    };
    if parts.iter().any(|dir| {
        matches!(
            *dir,
            "sample" | "samples" | "trailer" | "trailers" | "extras"
        )
    }) {
        return true;
    }
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let words: Vec<&str> = stem
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    // "movie-sample.mkv", "sample-movie.mkv", "Movie.2025.Trailer.mkv": the marker is the
    // last word (or a leading "sample"). A word anywhere else is part of the title.
    words
        .last()
        .is_some_and(|w| matches!(*w, "sample" | "trailer"))
        || words.first().is_some_and(|w| *w == "sample")
}

// S01E04, s1.e4, S01 E04
static SXXEYY: LazyLock<Regex> = LazyLock::new(|| {
    // The pattern is a constant and covered by tests.
    #[allow(clippy::expect_used)]
    Regex::new(r"(?i)(?:^|[^\p{L}\d])s(\d{1,2})[ ._-]?e(\d{1,3})(?:$|\D)").expect("valid regex")
});
// 1x04
static NXNN: LazyLock<Regex> = LazyLock::new(|| {
    #[allow(clippy::expect_used)]
    Regex::new(r"(?i)(?:^|[^\p{L}\d])(\d{1,2})x(\d{2,3})(?:$|[^\p{L}\d])").expect("valid regex")
});

fn matches_episode(path: &str, season: u32, episode: u32) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    [&*SXXEYY, &*NXNN].iter().any(|re| {
        re.captures_iter(name).any(|c| {
            let s = c.get(1).and_then(|m| m.as_str().parse::<u32>().ok());
            let e = c.get(2).and_then(|m| m.as_str().parse::<u32>().ok());
            s == Some(season) && e == Some(episode)
        })
    })
}

/// Picks the file to stream from a torrent's file list.
///
/// Order of preference:
/// 1. the catalog's exact path hint (case/separator-insensitive, or same file name),
/// 2. a video file whose name matches the wanted season/episode,
/// 3. the largest non-sample video file,
/// 4. the largest video file.
///
/// Returns the file's torrent index, or `None` when there is no video file
/// or a numbered pack needs an explicit choice.
pub fn pick_video_file(files: &[FileEntry], hint: &FileHint) -> Option<usize> {
    let videos: Vec<&FileEntry> = files.iter().filter(|f| is_video_file(&f.path)).collect();
    if videos.is_empty() {
        return None;
    }

    if let Some(wanted) = hint.path.as_deref().map(normalize) {
        if let Some(f) = videos.iter().find(|f| normalize(&f.path) == wanted) {
            return Some(f.index);
        }
        // The catalog path may include (or omit) the torrent's root folder.
        let wanted_name = wanted.rsplit('/').next().unwrap_or(&wanted);
        if let Some(f) = videos
            .iter()
            .find(|f| normalize(&f.path).rsplit('/').next() == Some(wanted_name))
        {
            return Some(f.index);
        }
    }

    if let Some((season, episode)) = hint.season_episode {
        let matching: Vec<&&FileEntry> = videos
            .iter()
            .filter(|f| matches_episode(&f.path, season, episode))
            .collect();
        if let Some(f) = matching
            .iter()
            .filter(|f| !is_sample(&f.path))
            .max_by_key(|f| f.size)
            .or_else(|| matching.iter().max_by_key(|f| f.size))
        {
            return Some(f.index);
        }
        // Don't silently play a different episode from a numbered pack.
        if videos
            .iter()
            .filter(|file| {
                let name = file.path.rsplit(['/', '\\']).next().unwrap_or_default();
                SXXEYY.is_match(name) || NXNN.is_match(name)
            })
            .nth(1)
            .is_some()
        {
            return None;
        }
    }

    videos
        .iter()
        .filter(|f| !is_sample(&f.path))
        .max_by_key(|f| f.size)
        .or_else(|| videos.iter().max_by_key(|f| f.size))
        .map(|f| f.index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(index: usize, path: &str, size: u64) -> FileEntry {
        FileEntry {
            index,
            path: path.into(),
            size,
        }
    }

    #[test]
    fn largest_video_ignoring_samples_and_extras() {
        let files = [
            f(0, "Movie/sample.mkv", 900),
            f(1, "Movie/Movie.2025.1080p.mkv", 800),
            f(2, "Movie/poster.jpg", 5000),
            f(3, "Movie/Movie.srt", 10),
        ];
        assert_eq!(pick_video_file(&files, &FileHint::default()), Some(1));
    }

    #[test]
    fn exact_hint_path_wins() {
        let files = [
            f(0, "Pack/The Pitt - 1x03 - 9 00 A.M..mkv", 3000),
            f(1, "Pack/The Pitt - 1x04 - 10 00 A.M..mkv", 2000),
        ];
        let hint = FileHint {
            path: Some("Pack\\The Pitt - 1x04 - 10 00 A.M..mkv".into()),
            season_episode: None,
        };
        assert_eq!(pick_video_file(&files, &hint), Some(1));
    }

    #[test]
    fn hint_matches_by_file_name_when_root_differs() {
        let files = [
            f(0, "Other Root/ep1.mkv", 3000),
            f(1, "Other Root/ep2.mkv", 2000),
        ];
        let hint = FileHint {
            path: Some("Original Root/ep2.mkv".into()),
            season_episode: None,
        };
        assert_eq!(pick_video_file(&files, &hint), Some(1));
    }

    #[test]
    fn underscore_separates_episode_tags() {
        for name in ["Demo_S01E02.mkv", "Demo_1x02_HD.mkv"] {
            let files = [f(0, "Demo_S01E01.mkv", 300), f(1, name, 200)];
            let hint = FileHint {
                path: None,
                season_episode: Some((1, 2)),
            };
            assert_eq!(pick_video_file(&files, &hint), Some(1));
        }
    }

    #[test]
    fn missing_episode_needs_a_choice_in_a_numbered_pack() {
        let files = [f(0, "Demo_S01E20.mkv", 300), f(1, "Demo_1x03.mkv", 200)];
        let hint = FileHint {
            path: None,
            season_episode: Some((1, 2)),
        };
        assert_eq!(pick_video_file(&files, &hint), None);
        assert_eq!(pick_video_file(&files, &FileHint::default()), Some(0));
    }

    #[test]
    fn season_episode_patterns() {
        let files = [
            f(0, "Show.S02E01.1080p.mkv", 100),
            f(1, "Show.S02E10.1080p.mkv", 100),
            f(2, "Show.S02E11.1080p.mkv", 999),
        ];
        let hint = FileHint {
            path: None,
            season_episode: Some((2, 10)),
        };
        assert_eq!(pick_video_file(&files, &hint), Some(1));

        let files = [
            f(0, "Show - 1x04 - Title.mkv", 1),
            f(1, "Show - 1x05.mkv", 2),
        ];
        let hint = FileHint {
            path: None,
            season_episode: Some((1, 4)),
        };
        assert_eq!(pick_video_file(&files, &hint), Some(0));
    }

    #[test]
    fn episode_4_does_not_match_episode_40() {
        assert!(!matches_episode("Show.S01E40.mkv", 1, 4));
        assert!(matches_episode("Show.S01E04.mkv", 1, 4));
        assert!(matches_episode("show.s1e4.mkv", 1, 4));
    }

    #[test]
    fn title_words_are_not_sample_markers() {
        // Every file of this show contains "trailer"; the wanted episode must still win
        // over the larger S01E01.
        let files = [
            f(0, "Trailer.Park.Boys.S01/Trailer.Park.Boys.S01E01.mkv", 900),
            f(1, "Trailer.Park.Boys.S01/Trailer.Park.Boys.S01E04.mkv", 500),
            f(
                2,
                "Trailer.Park.Boys.S01/Sample/trailer.park.boys.s01e04.sample.mkv",
                5,
            ),
        ];
        let hint = FileHint {
            path: None,
            season_episode: Some((1, 4)),
        };
        assert_eq!(pick_video_file(&files, &hint), Some(1));

        assert!(!is_sample("The.Sample.2020.1080p.mkv"));
        assert!(!is_sample("Samples Collection/Movie.2020.mkv"));
        assert!(is_sample("Movie/Sample/movie.mkv"));
        assert!(is_sample("Movie/movie-sample.mkv"));
        assert!(is_sample("Movie/sample-movie.mkv"));
        assert!(is_sample("Movie/Movie.2025.Trailer.mp4"));
    }

    #[test]
    fn no_video_is_none() {
        assert_eq!(
            pick_video_file(&[f(0, "readme.txt", 1)], &FileHint::default()),
            None
        );
    }
}
