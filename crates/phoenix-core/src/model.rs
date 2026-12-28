//! Catalog domain model: movies, shows, episodes and their torrent sources.

use crate::quality::Quality;
use crate::release::{Day, Release};
use serde::{Deserialize, Serialize};

/// What kind of catalog entry something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ContentKind {
    /// A feature film.
    Movie,
    /// A TV series.
    Show,
}

/// Artwork URLs (always `https://`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Images {
    /// Portrait poster.
    pub poster: Option<String>,
    /// Wide background art.
    pub fanart: Option<String>,
}

/// One downloadable torrent for a movie or an episode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TorrentSource {
    /// Magnet URI (already HTML-unescaped).
    pub magnet: String,
    /// Advertised quality.
    pub quality: Quality,
    /// Audio/content language code, if known ("en").
    pub language: Option<String>,
    /// Seeders reported by the catalog (may be stale).
    pub seeds: u32,
    /// Leechers reported by the catalog.
    pub peers: u32,
    /// Total size in bytes, when known.
    pub size_bytes: Option<u64>,
    /// Release name ("Movie.2025.1080p.WEB.h264-GROUP").
    pub title: Option<String>,
    /// Index site the torrent came from.
    pub provider: Option<String>,
    /// Path of the wanted file inside a multi-file torrent (season packs).
    pub file_hint: Option<String>,
    /// Exact zero-based file index inside a multi-file torrent when known (e.g. Stremio stream `fileIdx`).
    #[serde(default)]
    pub file_index: Option<usize>,
}

/// A movie with everything needed for the details screen and playback.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Movie {
    /// IMDb id ("tt1234567"), the primary key.
    pub imdb_id: String,
    /// TMDB id, when known.
    pub tmdb_id: Option<u64>,
    /// Display title.
    pub title: String,
    /// Release year.
    pub year: Option<u16>,
    /// When it comes out, as far as the catalog knows.
    #[serde(default)]
    pub release: Release,
    /// Plot summary.
    pub synopsis: String,
    /// Runtime in minutes.
    pub runtime_minutes: Option<u32>,
    /// Genre keys ("action", "science fiction").
    pub genres: Vec<String>,
    /// Rating on a 0–10 scale.
    pub rating: Option<f32>,
    /// Age certification ("PG-13").
    pub certification: Option<String>,
    /// Trailer URL (YouTube).
    pub trailer: Option<String>,
    /// Directors, when provided by the catalog.
    #[serde(default)]
    pub directors: Vec<String>,
    /// Top-billed cast members, when provided by the catalog.
    #[serde(default)]
    pub cast: Vec<String>,
    /// Artwork.
    pub images: Images,
    /// Torrents, any language/quality.
    pub torrents: Vec<TorrentSource>,
}

impl Movie {
    /// The first day it counts as out ([`Release::out_from`]).
    #[must_use]
    pub fn out_from(&self) -> Option<Day> {
        self.release.out_from(self.year)
    }

    /// The exact day it comes out, if the catalog knows it.
    #[must_use]
    pub fn release_day(&self) -> Option<Day> {
        self.release.day(self.year)
    }

    /// Whether it isn't out yet on `today`.
    #[must_use]
    pub fn is_upcoming(&self, today: Day) -> bool {
        self.release.is_upcoming(self.year, today)
    }
}

/// A show as listed in the browse grid (no episodes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShowSummary {
    /// IMDb id.
    pub imdb_id: String,
    /// Display title.
    pub title: String,
    /// First-air year.
    pub year: Option<u16>,
    /// Number of seasons.
    pub num_seasons: u32,
    /// Rating on a 0–10 scale.
    pub rating: Option<f32>,
    /// Plot summary, when the list carries one.
    #[serde(default)]
    pub synopsis: Option<String>,
    /// Artwork.
    pub images: Images,
    /// Whether the active metadata source marks this series as likely anime.
    /// Used only by discovery/recommendation filtering; never hides direct access.
    #[serde(default)]
    pub likely_anime: bool,
}

impl ShowSummary {
    /// Whether discovery and recommendation lists may show this series when
    /// `hide_anime` is enabled.
    #[must_use]
    pub fn eligible_for_discovery(&self, hide_anime: bool) -> bool {
        !(hide_anime && self.likely_anime)
    }
}

/// A show with its episodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Show {
    /// Summary fields.
    pub summary: ShowSummary,
    /// Plot summary.
    pub synopsis: String,
    /// Genre keys.
    pub genres: Vec<String>,
    /// "Returning Series", "Ended", …
    pub status: Option<String>,
    /// Broadcaster.
    pub network: Option<String>,
    /// Creators / directors, when provided by the catalog.
    #[serde(default)]
    pub creators: Vec<String>,
    /// Top-billed cast members, when provided by the catalog.
    #[serde(default)]
    pub cast: Vec<String>,
    /// Episodes sorted by (season, episode).
    pub episodes: Vec<Episode>,
}

impl Show {
    /// `(season, episode)` of every regular episode out by `now_unix`: specials
    /// (season 0) and episodes that haven't aired yet are left out; one without
    /// an air date counts as out, as on the details screens. "Watched every
    /// episode" means these.
    #[must_use]
    pub fn aired_episodes(&self, now_unix: i64) -> Vec<(u32, u32)> {
        self.episodes
            .iter()
            .filter(|e| e.season > 0 && e.first_aired.is_none_or(|t| t <= now_unix))
            .map(|e| (e.season, e.episode))
            .collect()
    }
}

/// One episode of a show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Episode {
    /// Season number (1-based; 0 = specials).
    pub season: u32,
    /// Episode number within the season.
    pub episode: u32,
    /// Episode title.
    pub title: String,
    /// Plot summary.
    pub overview: String,
    /// First air date (unix seconds).
    pub first_aired: Option<i64>,
    /// Episode still image URL (16:9), when the catalog has one.
    #[serde(default)]
    pub thumbnail: Option<String>,
    /// Torrents for this episode (may be season packs, see `file_hint`).
    pub torrents: Vec<TorrentSource>,
}

/// Seeders needed for a swarm to count as healthy in [`best_source`].
pub const HEALTHY_SEEDS: u32 = 10;

/// Seeders needed for a swarm to count as strongly seeded (instant playback).
pub const STRONG_SEEDS: u32 = 30;

/// File size above which a release is treated as a heavy remux needing more
/// seeders to qualify for the top instant-play tier (`20 GiB`).
pub const HEAVY_REMUX_BYTES: u64 = 20 * 1024 * 1024 * 1024;

/// Seeders required for a heavy remux (`> HEAVY_REMUX_BYTES`) to earn the top
/// instant-play tier in [`best_source`].
pub const HEAVY_REMUX_STRONG_SEEDS: u32 = 100;

/// Picks the source to play by default so playback starts seamlessly.
///
/// Prefers sources within `max_height`, ranking by swarm health tier first
/// (`>= 30` seeds > `>= 10` seeds > `>= 1` seed > `0` seeds), then highest
/// resolution inside that tier, then total peers (`seeds + peers`), then seeds.
/// Oversized remuxes (`> 20 GiB`) need at least `100` seeds to enter the top
/// instant-play tier so one-click Watch Now favors fast-starting P2P encodes
/// over high-bitrate swarms that stall; giant releases remain selectable in
/// the full source list. If every source exceeds `max_height`, picks the
/// healthiest lowest-resolution option. Returns `None` for an empty slice.
pub fn best_source(sources: &[TorrentSource], max_height: u32) -> Option<&TorrentSource> {
    let fits: Vec<&TorrentSource> = sources
        .iter()
        .filter(|s| s.quality.height <= max_height)
        .collect();
    let pool: Vec<&TorrentSource> = if fits.is_empty() {
        let min = sources.iter().map(|s| s.quality.height).min()?;
        sources.iter().filter(|s| s.quality.height == min).collect()
    } else {
        fits
    };
    let health = |seeds: u32, peers: u32, size_bytes: Option<u64>| {
        let swarm = seeds.saturating_add(peers);
        let heavy_remux = size_bytes.is_some_and(|b| b > HEAVY_REMUX_BYTES);
        if (seeds >= STRONG_SEEDS || (seeds >= HEALTHY_SEEDS && swarm >= 50))
            && (!heavy_remux || seeds >= HEAVY_REMUX_STRONG_SEEDS)
        {
            3
        } else if seeds >= HEALTHY_SEEDS {
            2
        } else if seeds > 0 {
            1
        } else {
            0
        }
    };
    pool.into_iter().max_by_key(|s| {
        (
            health(s.seeds, s.peers, s.size_bytes),
            s.quality.height,
            s.seeds.saturating_add(s.peers),
            s.seeds,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aired_episodes_skip_specials_and_future_episodes() {
        let ep = |season, episode, first_aired| Episode {
            season,
            episode,
            title: String::new(),
            overview: String::new(),
            first_aired,
            thumbnail: None,
            torrents: Vec::new(),
        };
        let show = Show {
            summary: ShowSummary {
                imdb_id: "tt0000001".into(),
                title: "Sintel".into(),
                year: Some(2010),
                num_seasons: 2,
                rating: None,
                synopsis: None,
                images: Images::default(),
                likely_anime: false,
            },
            synopsis: String::new(),
            genres: Vec::new(),
            status: None,
            network: None,
            creators: Vec::new(),
            cast: Vec::new(),
            episodes: vec![
                ep(0, 1, Some(10)),
                ep(1, 1, Some(10)),
                ep(1, 2, None),
                ep(2, 1, Some(100)),
                ep(2, 2, Some(101)),
            ],
        };
        assert_eq!(show.aired_episodes(100), vec![(1, 1), (1, 2), (2, 1)]);
    }

    fn src(q: &str, seeds: u32) -> TorrentSource {
        TorrentSource {
            magnet: format!("magnet:?xt=urn:btih:{q}{seeds}"),
            quality: Quality::parse(q).unwrap_or(Quality {
                height: 0,
                label: q.into(),
            }),
            language: None,
            seeds,
            peers: 0,
            size_bytes: None,
            title: None,
            provider: None,
            file_hint: None,
            file_index: None,
        }
    }

    #[test]
    fn picks_highest_quality_under_cap() {
        let v = [src("720p", 50), src("1080p", 60), src("2160p", 120)];
        assert_eq!(best_source(&v, 1080).map(|s| s.quality.height), Some(1080));
    }

    #[test]
    fn prefers_seeded_over_dead_higher_quality() {
        let v = [src("720p", 10), src("1080p", 0)];
        assert_eq!(best_source(&v, 1080).map(|s| s.quality.height), Some(720));
    }

    #[test]
    fn prefers_healthy_swarm_over_barely_seeded_higher_quality() {
        let v = [src("1080p", 3), src("720p", 400)];
        assert_eq!(best_source(&v, 1080).map(|s| s.quality.height), Some(720));
        // Strong 720p (400 seeds) also beats weakly seeded 1080p (12 seeds) for seamless playback.
        let v = [src("1080p", 12), src("720p", 400)];
        assert_eq!(best_source(&v, 1080).map(|s| s.quality.height), Some(720));
        // Once 1080p is also strongly seeded (>= 30), 1080p wins.
        let v = [src("1080p", 45), src("720p", 400)];
        assert_eq!(best_source(&v, 1080).map(|s| s.quality.height), Some(1080));
    }

    #[test]
    fn falls_back_to_lowest_when_all_above_cap() {
        let v = [src("2160p", 3), src("1080p", 1)];
        assert_eq!(best_source(&v, 720).map(|s| s.quality.height), Some(1080));
    }

    #[test]
    fn prefers_fast_p2p_encode_over_heavy_low_seed_remux() {
        let mut remux_4k = src("2160p", 35);
        remux_4k.size_bytes = Some(45 * 1024 * 1024 * 1024);
        let mut web_1080 = src("1080p", 300);
        web_1080.size_bytes = Some(3 * 1024 * 1024 * 1024);
        assert_eq!(
            best_source(&[remux_4k.clone(), web_1080.clone()], 2160).map(|s| s.quality.height),
            Some(1080)
        );

        // Normal-sized 4K encode (<= 20 GiB) with >= 30 seeds still wins at 2160p cap.
        let mut web_4k = src("2160p", 45);
        web_4k.size_bytes = Some(10 * 1024 * 1024 * 1024);
        assert_eq!(
            best_source(&[web_4k, web_1080.clone()], 2160).map(|s| s.quality.height),
            Some(2160)
        );

        // Strongly seeded remux (>= 100 seeds) also wins at 2160p cap.
        let mut hot_remux = remux_4k;
        hot_remux.seeds = 140;
        assert_eq!(
            best_source(&[hot_remux, web_1080], 2160).map(|s| s.quality.height),
            Some(2160)
        );
    }

    #[test]
    fn empty_is_none() {
        assert!(best_source(&[], 1080).is_none());
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn old_serialized_show_summary_defaults_likely_anime_false() {
        let json = r#"{
            "imdb_id": "tt0000001",
            "title": "Legacy Show",
            "year": 2020,
            "num_seasons": 1,
            "rating": 8.0,
            "images": { "poster": null, "fanart": null }
        }"#;
        let summary: ShowSummary = serde_json::from_str(json).unwrap();
        assert!(!summary.likely_anime);
        assert!(summary.eligible_for_discovery(true));
        assert!(summary.eligible_for_discovery(false));

        let anime = ShowSummary {
            likely_anime: true,
            ..summary
        };
        assert!(!anime.eligible_for_discovery(true));
        assert!(anime.eligible_for_discovery(false));
    }
}
