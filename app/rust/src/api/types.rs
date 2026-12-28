//! Bridge-friendly copies of the core types (plain fields, `i64` sizes so
//! Dart gets `int`, not `BigInt`).

use phoenix_catalog::{KnownReleases, Verdict};
use phoenix_core as core;

/// Which list a browse page shows.
#[derive(Debug, Clone, Copy)]
pub enum SortBy {
    /// Most popular right now.
    Popular,
    /// Newest releases. Cinemeta: one year at a time (`year`, see `list_years`);
    /// TMDB: newest first, any genre and year or decade.
    Newest,
    /// The catalog's curated picks; "Top rated" with TMDB.
    Featured,
    /// Oldest first (TMDB; Cinemeta serves Popular).
    Oldest,
}

/// A catalog genre and how many titles it contains.
#[derive(Debug, Clone)]
pub struct GenreItem {
    pub key: String,
    pub title: String,
    pub count: i64,
}

impl From<phoenix_catalog::Genre> for GenreItem {
    fn from(g: phoenix_catalog::Genre) -> Self {
        Self {
            key: g.key,
            title: g.title,
            count: i64::try_from(g.count).unwrap_or(i64::MAX),
        }
    }
}

/// A movie's collection for its page ("Dune" and its films in release order).
#[derive(Debug, Clone)]
pub struct MovieCollectionItem {
    /// Name without " Collection" ("Dune"), as TMDB has it.
    pub name: String,
    /// All its movies, the one asked about included.
    pub movies: Vec<MovieItem>,
}

/// An entry of the browse Studio menu (TMDB mode); pass `key` as `studio`.
#[derive(Debug, Clone)]
pub struct StudioItem {
    pub key: String,
    /// Brand name (not translated).
    pub name: String,
}

impl From<phoenix_catalog::Studio> for StudioItem {
    fn from(s: phoenix_catalog::Studio) -> Self {
        Self {
            key: s.key,
            name: s.name,
        }
    }
}

impl From<SortBy> for phoenix_catalog::Sort {
    fn from(s: SortBy) -> Self {
        use phoenix_catalog::Sort;
        match s {
            SortBy::Popular => Sort::Popular,
            SortBy::Newest => Sort::Newest,
            SortBy::Featured => Sort::Featured,
            SortBy::Oldest => Sort::Oldest,
        }
    }
}

/// One page of a movie list.
#[derive(Debug, Clone)]
pub struct MoviePage {
    pub items: Vec<MovieItem>,
    /// Page to ask for next; `None` at the end of the list.
    pub next_page: Option<u32>,
}

/// One page of a series list.
#[flutter_rust_bridge::frb]
#[derive(Debug, Clone)]
pub struct ShowPage {
    pub items: Vec<ShowItem>,
    /// Page to ask for next; `None` at the end of the list.
    pub next_page: Option<u32>,
    /// Number of anime series hidden while building this page.
    #[frb(default = 0)]
    pub filtered_out: u32,
    /// Number of raw upstream pages scanned to assemble this page.
    #[frb(default = 1)]
    pub scanned_pages: u32,
    /// Distinct raw upstream IDs (visible and hidden) observed across the
    /// scanned pages when series discovery filtering is active.
    pub raw_ids: Option<Vec<String>>,
}

/// One torrent for a movie/episode.
#[derive(Debug, Clone)]
pub struct SourceItem {
    pub magnet: String,
    pub quality: String,
    pub height: u32,
    pub language: Option<String>,
    pub seeds: u32,
    pub peers: u32,
    pub size_bytes: Option<i64>,
    pub title: Option<String>,
    pub provider: Option<String>,
    pub file_hint: Option<String>,
    pub file_index: Option<u32>,
}

impl From<&core::TorrentSource> for SourceItem {
    fn from(t: &core::TorrentSource) -> Self {
        Self {
            magnet: t.magnet.clone(),
            quality: t.quality.label.clone(),
            height: t.quality.height,
            language: t.language.clone(),
            seeds: t.seeds,
            peers: t.peers,
            size_bytes: t.size_bytes.and_then(|b| i64::try_from(b).ok()),
            title: t.title.clone(),
            provider: t.provider.clone(),
            file_hint: t.file_hint.clone(),
            file_index: t.file_index.and_then(|i| u32::try_from(i).ok()),
        }
    }
}

impl SourceItem {
    pub(crate) fn to_core(&self) -> core::TorrentSource {
        core::TorrentSource {
            magnet: self.magnet.clone(),
            quality: core::Quality {
                height: self.height,
                label: self.quality.clone(),
            },
            language: self.language.clone(),
            seeds: self.seeds,
            peers: self.peers,
            size_bytes: self.size_bytes.and_then(|b| u64::try_from(b).ok()),
            title: self.title.clone(),
            provider: self.provider.clone(),
            file_hint: self.file_hint.clone(),
            file_index: self.file_index.map(|i| i as usize),
        }
    }
}

/// When a movie comes out, by everything known when this was asked.
#[flutter_rust_bridge::frb]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseItem {
    /// `YYYY-MM-DD`, if the catalog has a day.
    pub date: Option<String>,
    /// The catalog says it is still being made.
    pub in_the_making: bool,
    /// The first day it counts as out, in days since 1970-01-01: it is
    /// upcoming before that. The largest number: some day not known yet.
    pub out_from: i32,
    /// Of two answers about a movie, the one with the higher number knows more:
    /// it counts, whatever the other says. 0: not known which came first.
    #[frb(default = 0)]
    pub revision: u32,
}

/// A movie that comes out at another time than the app was told before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovieReleaseNews {
    pub imdb_id: String,
    pub release: ReleaseItem,
}

/// What [`super::catalog::wait_release_news`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseNewsItem {
    /// Pass it on to wait for what comes after this.
    pub seen: u32,
    pub movies: Vec<MovieReleaseNews>,
}

impl MovieReleaseNews {
    pub(crate) fn new((imdb_id, verdict): (String, Verdict)) -> Self {
        let release = ReleaseItem::new(verdict).unwrap_or(ReleaseItem {
            date: None,
            in_the_making: false,
            // Nothing says it isn't out any more.
            out_from: 0,
            revision: verdict.revision,
        });
        Self { imdb_id, release }
    }
}

impl ReleaseItem {
    fn new(verdict: Verdict) -> Option<Self> {
        let release = verdict.release;
        let out_from = release.out_from(verdict.year)?;
        Some(Self {
            date: release.date.map(|d| d.to_string()),
            in_the_making: release.in_the_making,
            out_from: out_from.number(),
            revision: verdict.revision,
        })
    }

    /// What is worth keeping: the facts, not what followed from them.
    fn facts(self) -> core::Release {
        core::Release {
            date: self.date.as_deref().and_then(core::Day::parse),
            in_the_making: self.in_the_making,
        }
    }
}

/// A movie.
#[derive(Debug, Clone)]
pub struct MovieItem {
    pub imdb_id: String,
    pub title: String,
    pub year: Option<u16>,
    pub release: Option<ReleaseItem>,
    pub synopsis: String,
    pub runtime_minutes: Option<u32>,
    pub genres: Vec<String>,
    pub rating: Option<f32>,
    pub certification: Option<String>,
    pub trailer: Option<String>,
    pub directors: Vec<String>,
    pub cast: Vec<String>,
    pub poster: Option<String>,
    pub fanart: Option<String>,
    pub sources: Vec<SourceItem>,
}

impl MovieItem {
    /// `m` as the app gets it, with everything `releases` knows by now about
    /// when it comes out.
    pub(crate) fn new(m: core::Movie, releases: &KnownReleases) -> Self {
        let verdict = releases.tell(&m.imdb_id, m.release, m.year);
        Self {
            sources: m.torrents.iter().map(SourceItem::from).collect(),
            release: ReleaseItem::new(verdict),
            imdb_id: m.imdb_id,
            title: m.title,
            year: verdict.year,
            synopsis: m.synopsis,
            runtime_minutes: m.runtime_minutes,
            genres: m.genres,
            rating: m.rating,
            certification: m.certification,
            trailer: m.trailer,
            directors: m.directors,
            cast: m.cast,
            poster: m.images.poster,
            fanart: m.images.fanart,
        }
    }
}

/// A show in a list.
#[derive(Debug, Clone)]
pub struct ShowItem {
    pub imdb_id: String,
    pub title: String,
    pub year: Option<u16>,
    pub num_seasons: u32,
    pub rating: Option<f32>,
    pub poster: Option<String>,
    pub fanart: Option<String>,
    /// Plot summary, when the list carries one.
    pub synopsis: Option<String>,
}

impl From<core::ShowSummary> for ShowItem {
    fn from(s: core::ShowSummary) -> Self {
        Self {
            imdb_id: s.imdb_id,
            title: s.title,
            year: s.year,
            num_seasons: s.num_seasons,
            rating: s.rating,
            poster: s.images.poster,
            fanart: s.images.fanart,
            synopsis: s.synopsis,
        }
    }
}

/// One episode.
#[derive(Debug, Clone)]
pub struct EpisodeItem {
    pub season: u32,
    pub episode: u32,
    pub title: String,
    pub overview: String,
    pub first_aired: Option<i64>,
    /// Episode still image URL (16:9), if the catalog has one.
    pub thumbnail: Option<String>,
    pub sources: Vec<SourceItem>,
}

/// A show with episodes.
#[derive(Debug, Clone)]
pub struct ShowDetail {
    pub show: ShowItem,
    pub synopsis: String,
    pub genres: Vec<String>,
    pub status: Option<String>,
    pub network: Option<String>,
    pub creators: Vec<String>,
    pub cast: Vec<String>,
    pub episodes: Vec<EpisodeItem>,
}

impl From<core::Show> for ShowDetail {
    fn from(s: core::Show) -> Self {
        Self {
            show: s.summary.into(),
            synopsis: s.synopsis,
            genres: s.genres,
            status: s.status,
            network: s.network,
            creators: s.creators,
            cast: s.cast,
            episodes: s
                .episodes
                .into_iter()
                .map(|e| EpisodeItem {
                    sources: e.torrents.iter().map(SourceItem::from).collect(),
                    season: e.season,
                    episode: e.episode,
                    title: e.title,
                    overview: e.overview,
                    first_aired: e.first_aired,
                    thumbnail: e.thumbnail,
                })
                .collect(),
        }
    }
}

/// A started stream.
#[derive(Debug, Clone)]
pub struct StreamInfo {
    /// Pass to `stream_progress` / `stop_stream`.
    pub id: String,
    /// Local http URL for the player.
    pub url: String,
    pub file_name: String,
    pub file_size: i64,
    pub torrent_name: Option<String>,
}

/// Torrent progress for the player overlay.
#[derive(Debug, Clone)]
pub struct StreamProgress {
    /// "initializing" | "live" | "paused" | "error"
    pub state: String,
    pub downloaded: i64,
    pub size: i64,
    pub download_bps: f64,
    pub upload_bps: f64,
    pub peers_live: u32,
    pub peers_seen: u32,
    pub error: Option<String>,
}

/// Persisted user settings.
#[derive(Debug, Clone)]
pub struct StoredSettingsItem {
    pub default_quality_height: u32,
    pub start_fullscreen: bool,
    /// Download the next episode once the current one is fully downloaded.
    pub download_next_episode: bool,
    pub keep_cache_after_playback: bool,
    pub language: String,
    pub download_limit_kbps: u32,
    pub upload_limit_kbps: u32,
    pub seeding_enabled: bool,
    /// Keep sharing finished downloads and kept films (needs `seeding_enabled`).
    pub share_downloads: bool,
    pub custom_cache_dir: Option<String>,
    /// Compatibility video mode (desktop: S/W rendering; Android: the decoder's
    /// direct output). `None` = never chosen: the app's device default.
    pub software_video_rendering: Option<bool>,
    /// Preferred subtitle language code (`None` = off).
    pub default_subtitle_language: Option<String>,
    /// Subtitle scale percentage (`75`, `100`, `125`, `150`).
    pub subtitle_scale_pct: u32,
    /// Subtitle color hex (`#FFFFFF`, `#F5D76E`, …).
    pub subtitle_color: String,
    /// Subtitle background style (`"outline"`, `"box"`, `"none"`).
    pub subtitle_background: String,
    /// HDMI/optical surround passthrough (`audio-spdif`).
    pub audio_passthrough: bool,
    /// Dialogue boost (0 off, 1 low, 2 medium, 3 high).
    pub dialogue_boost: u8,
    /// Last desktop window X position.
    pub window_x: Option<i32>,
    /// Last desktop window Y position.
    pub window_y: Option<i32>,
    /// Last desktop window width.
    pub window_width: Option<u32>,
    /// Last desktop window height.
    pub window_height: Option<u32>,
    /// Whether the desktop window was maximized.
    pub window_maximized: bool,
    /// User-configured Stremio stream addon base URLs.
    pub stream_addons: Vec<String>,
    /// Stremio subtitle addon base URLs (defaults to `opensubtitles-v3.strem.io`).
    pub subtitle_addons: Vec<String>,
    /// Where titles, posters and ratings come from.
    pub metadata_source: MetadataSourceChoice,
    /// VPN kill switch interface name (`None` = off).
    pub kill_switch_interface: Option<String>,
    /// App interface language code (`None` = follow the OS locale).
    pub ui_language: Option<String>,
    /// Check GitHub Releases for a newer version on start.
    pub check_for_updates: bool,
}

/// A network interface the VPN kill switch can watch.
#[derive(Debug, Clone)]
pub struct NetInterfaceItem {
    pub name: String,
    pub addresses: Vec<String>,
    pub is_up: bool,
}

/// VPN kill switch state.
#[derive(Debug, Clone)]
pub struct KillSwitchStatusItem {
    /// Watched interface (`None` = off).
    pub watched_interface: Option<String>,
    /// The interface is down; torrents are held paused.
    pub tripped: bool,
}

/// Room on the drive that holds the torrent cache.
#[derive(Debug, Clone)]
pub struct StorageSpaceItem {
    /// Free bytes on that drive; `-1` when the system can't tell.
    pub free_bytes: i64,
    /// Bytes held by earlier streams of this session, which a new stream may
    /// delete to make room when downloaded files aren't kept.
    pub reclaimable_bytes: i64,
    /// Bytes always kept free.
    pub reserve_bytes: i64,
}

/// Metadata parsed from a Stremio addon `/manifest.json`.
#[derive(Debug, Clone)]
pub struct StremioAddonInfoItem {
    pub name: String,
    pub version: Option<String>,
    pub description: Option<String>,
    pub base_url: String,
    pub has_stream: bool,
    pub has_subtitles: bool,
    pub has_catalog: bool,
}

/// Summary returned after importing a JSON sources bundle (raw JSON or URL).
#[derive(Debug, Clone)]
pub struct SourcesImportSummary {
    pub stream_addons_added: u32,
    pub subtitle_addons_added: u32,
    pub catalog_updated: bool,
    pub message: String,
}

/// Size of the on-device error log, for Settings.
#[derive(Debug, Clone)]
pub struct ErrorLogStatusItem {
    /// Entries in the log (current and previous file), errors and warnings.
    pub entries: u32,
    /// Entries that are errors (the count Settings shows).
    pub errors: u32,
}

/// Streams and provider hints from a single movie or episode lookup.
#[derive(Debug, Clone)]
pub struct SourceResultsItem {
    pub sources: Vec<SourceItem>,
    pub cooling_down_hosts: Vec<String>,
    pub web_only_addons: Vec<String>,
}

impl From<phoenix_sources::SourceResults> for SourceResultsItem {
    fn from(result: phoenix_sources::SourceResults) -> Self {
        Self {
            sources: result.sources.iter().map(SourceItem::from).collect(),
            cooling_down_hosts: result.cooling_down_hosts,
            web_only_addons: result.web_only_addons,
        }
    }
}

/// Where titles, posters and ratings come from (Settings → Sources & addons).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetadataSourceChoice {
    /// TMDB with the token built into the app.
    Tmdb,
    /// TMDB with the user's own token.
    TmdbOwnToken,
    /// The Stremio catalog (Cinemeta).
    Cinemeta,
}

impl From<phoenix_store::MetadataSource> for MetadataSourceChoice {
    fn from(s: phoenix_store::MetadataSource) -> Self {
        match s {
            phoenix_store::MetadataSource::Tmdb => Self::Tmdb,
            phoenix_store::MetadataSource::TmdbOwnToken => Self::TmdbOwnToken,
            phoenix_store::MetadataSource::Cinemeta => Self::Cinemeta,
        }
    }
}

impl From<MetadataSourceChoice> for phoenix_store::MetadataSource {
    fn from(s: MetadataSourceChoice) -> Self {
        match s {
            MetadataSourceChoice::Tmdb => Self::Tmdb,
            MetadataSourceChoice::TmdbOwnToken => Self::TmdbOwnToken,
            MetadataSourceChoice::Cinemeta => Self::Cinemeta,
        }
    }
}

impl From<phoenix_store::StoredSettings> for StoredSettingsItem {
    fn from(s: phoenix_store::StoredSettings) -> Self {
        Self {
            default_quality_height: s.default_quality_height,
            start_fullscreen: s.start_fullscreen,
            download_next_episode: s.download_next_episode,
            keep_cache_after_playback: s.keep_cache_after_playback,
            language: s.language,
            download_limit_kbps: s.download_limit_kbps,
            upload_limit_kbps: s.upload_limit_kbps,
            seeding_enabled: s.seeding_enabled,
            share_downloads: s.share_downloads,
            custom_cache_dir: s.custom_cache_dir,
            software_video_rendering: s.software_video_rendering,
            default_subtitle_language: s.default_subtitle_language,
            subtitle_scale_pct: s.subtitle_scale_pct,
            subtitle_color: s.subtitle_color,
            subtitle_background: s.subtitle_background,
            audio_passthrough: s.audio_passthrough,
            dialogue_boost: s.dialogue_boost,
            window_x: s.window_x,
            window_y: s.window_y,
            window_width: s.window_width,
            window_height: s.window_height,
            window_maximized: s.window_maximized,
            stream_addons: s.stream_addons,
            subtitle_addons: s.subtitle_addons,
            metadata_source: s.metadata_source.into(),
            kill_switch_interface: s.kill_switch_interface,
            ui_language: s.ui_language,
            check_for_updates: s.check_for_updates,
        }
    }
}

impl From<StoredSettingsItem> for phoenix_store::StoredSettings {
    fn from(s: StoredSettingsItem) -> Self {
        Self {
            default_quality_height: s.default_quality_height,
            start_fullscreen: s.start_fullscreen,
            download_next_episode: s.download_next_episode,
            keep_cache_after_playback: s.keep_cache_after_playback,
            language: s.language,
            download_limit_kbps: s.download_limit_kbps,
            upload_limit_kbps: s.upload_limit_kbps,
            seeding_enabled: s.seeding_enabled,
            share_downloads: s.share_downloads,
            custom_cache_dir: s.custom_cache_dir,
            software_video_rendering: s.software_video_rendering,
            default_subtitle_language: s.default_subtitle_language,
            subtitle_scale_pct: s.subtitle_scale_pct,
            subtitle_color: s.subtitle_color,
            subtitle_background: s.subtitle_background,
            audio_passthrough: s.audio_passthrough,
            dialogue_boost: s.dialogue_boost,
            window_x: s.window_x,
            window_y: s.window_y,
            window_width: s.window_width,
            window_height: s.window_height,
            window_maximized: s.window_maximized,
            stream_addons: s.stream_addons,
            subtitle_addons: s.subtitle_addons,
            // 1.x custom catalog addons are no longer used.
            custom_catalog_addon: None,
            metadata_source: s.metadata_source.into(),
            kill_switch_interface: s.kill_switch_interface,
            ui_language: s.ui_language,
            check_for_updates: s.check_for_updates,
        }
    }
}

/// Persisted movie or show snapshot (Favorites / Watched / Continue Watching).
#[derive(Debug, Clone)]
pub struct StoredMediaItem {
    pub imdb_id: String,
    /// `true` for movie, `false` for show.
    pub is_movie: bool,
    pub title: String,
    pub year: Option<u16>,
    pub num_seasons: u32,
    pub rating: Option<f32>,
    pub poster: Option<String>,
    pub fanart: Option<String>,
    pub added_at: i64,
    /// When a movie comes out (`None` for shows).
    pub release: Option<ReleaseItem>,
}

impl StoredMediaItem {
    /// `m` as the app gets it, see [`MovieItem::new`].
    pub(crate) fn new(m: phoenix_store::StoredMedia, releases: &KnownReleases) -> Self {
        let is_movie = m.kind == phoenix_store::MediaKind::Movie;
        let verdict = is_movie.then(|| releases.tell(&m.imdb_id, m.release, m.year));
        Self {
            release: verdict.and_then(ReleaseItem::new),
            imdb_id: m.imdb_id,
            is_movie,
            title: m.title,
            year: verdict.map_or(m.year, |v| v.year),
            num_seasons: m.num_seasons,
            rating: m.rating,
            poster: m.poster,
            fanart: m.fanart,
            added_at: m.added_at,
        }
    }
}

impl From<StoredMediaItem> for phoenix_store::StoredMedia {
    fn from(m: StoredMediaItem) -> Self {
        Self {
            release: m.release.map(ReleaseItem::facts).unwrap_or_default(),
            // Only the record of all answers knows: see `store::settle`.
            release_from: phoenix_core::ReleaseSource::default(),
            imdb_id: m.imdb_id,
            kind: if m.is_movie {
                phoenix_store::MediaKind::Movie
            } else {
                phoenix_store::MediaKind::Show
            },
            title: m.title,
            year: m.year,
            num_seasons: m.num_seasons,
            rating: m.rating,
            poster: m.poster,
            fanart: m.fanart,
            added_at: m.added_at,
        }
    }
}

/// Saved playback resume progress for a specific torrent of a movie or episode.
#[derive(Debug, Clone)]
pub struct WatchProgressItem {
    pub key: String,
    pub media: StoredMediaItem,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub info_hash: Option<String>,
    pub magnet: Option<String>,
    pub file_index: Option<u32>,
    pub source_label: Option<String>,
    pub position_secs: i64,
    pub duration_secs: i64,
    pub updated_at: i64,
}

impl WatchProgressItem {
    /// `p` as the app gets it, see [`MovieItem::new`].
    pub(crate) fn new(p: phoenix_store::WatchProgress, releases: &KnownReleases) -> Self {
        Self {
            key: p.key,
            media: StoredMediaItem::new(p.media, releases),
            season: p.season,
            episode: p.episode,
            info_hash: p.info_hash,
            magnet: p.magnet,
            file_index: p.file_index,
            source_label: p.source_label,
            position_secs: i64::try_from(p.position_secs).unwrap_or(i64::MAX),
            duration_secs: i64::try_from(p.duration_secs).unwrap_or(i64::MAX),
            updated_at: p.updated_at,
        }
    }
}

impl From<WatchProgressItem> for phoenix_store::WatchProgress {
    fn from(p: WatchProgressItem) -> Self {
        Self {
            key: p.key,
            media: p.media.into(),
            season: p.season,
            episode: p.episode,
            info_hash: p.info_hash,
            magnet: p.magnet,
            file_index: p.file_index,
            source_label: p.source_label,
            position_secs: u64::try_from(p.position_secs).unwrap_or(0),
            duration_secs: u64::try_from(p.duration_secs).unwrap_or(0),
            updated_at: p.updated_at,
        }
    }
}

/// Torrent cache disk usage statistics.
#[derive(Debug, Clone)]
pub struct CacheStatsItem {
    pub path: String,
    pub size_bytes: i64,
}

/// One downloadable external subtitle track (from OpenSubtitles).
#[derive(Debug, Clone)]
pub struct SubtitleItem {
    pub id: String,
    pub lang_code: String,
    pub language_name: String,
    pub url: String,
    pub filename: Option<String>,
    pub release_name: Option<String>,
    /// `"opensubtitles-v3"` (keyless default) or `"opensubtitles-com"` (signed-in).
    pub source: String,
}

impl From<phoenix_subtitles::SubtitleTrack> for SubtitleItem {
    fn from(t: phoenix_subtitles::SubtitleTrack) -> Self {
        Self {
            id: t.id,
            lang_code: t.lang_code,
            language_name: t.language_name,
            url: t.url,
            filename: t.filename,
            release_name: t.release_name,
            source: t.source,
        }
    }
}

/// One file inside a torrent (for multi-file picker & Downloads view).
#[derive(Debug, Clone)]
pub struct TorrentFileItem {
    pub index: u32,
    pub path: String,
    pub size: i64,
}

impl From<core::FileEntry> for TorrentFileItem {
    fn from(f: core::FileEntry) -> Self {
        Self {
            index: u32::try_from(f.index).unwrap_or(u32::MAX),
            path: f.path,
            size: i64::try_from(f.size).unwrap_or(i64::MAX),
        }
    }
}

/// Metadata preview of a magnet link or `.torrent` file.
#[derive(Debug, Clone)]
pub struct TorrentListingItem {
    pub name: Option<String>,
    pub files: Vec<TorrentFileItem>,
}

/// Summary of an active/paused torrent in Downloads.
#[derive(Debug, Clone)]
pub struct ManagedTorrentItem {
    pub torrent_id: u32,
    pub info_hash: String,
    pub name: String,
    pub state: String,
    pub downloaded_bytes: i64,
    pub total_bytes: i64,
    pub download_bps: f64,
    pub upload_bps: f64,
    pub peers_live: u32,
    pub peers_seen: u32,
    pub error: Option<String>,
    pub files: Vec<TorrentFileItem>,
}

/// A discovered cast device (DLNA TV, Chromecast, or local VLC/mpv player).
#[derive(Debug, Clone)]
pub struct CastDeviceItem {
    pub id: String,
    pub name: String,
    /// `"dlna"` | `"chromecast"` | `"external"`
    pub kind: String,
    pub address: String,
    pub model: Option<String>,
}

impl From<phoenix_cast::CastDevice> for CastDeviceItem {
    fn from(d: phoenix_cast::CastDevice) -> Self {
        Self {
            id: d.id,
            name: d.name,
            kind: match d.kind {
                phoenix_cast::CastDeviceKind::Dlna => "dlna",
                phoenix_cast::CastDeviceKind::Chromecast => "chromecast",
                phoenix_cast::CastDeviceKind::ExternalPlayer => "external",
            }
            .into(),
            address: d.address,
            model: d.model,
        }
    }
}

impl From<CastDeviceItem> for phoenix_cast::CastDevice {
    fn from(d: CastDeviceItem) -> Self {
        Self {
            id: d.id,
            name: d.name,
            kind: match d.kind.as_str() {
                "dlna" => phoenix_cast::CastDeviceKind::Dlna,
                "chromecast" => phoenix_cast::CastDeviceKind::Chromecast,
                _ => phoenix_cast::CastDeviceKind::ExternalPlayer,
            },
            address: d.address,
            model: d.model,
        }
    }
}

/// Active casting session snapshot.
#[derive(Debug, Clone)]
pub struct CastSessionItem {
    pub device: CastDeviceItem,
    pub media_url: String,
    pub title: String,
    pub playing: bool,
    /// Best-known playback position in seconds (tracked live for external players).
    pub position_secs: Option<i64>,
    /// Best-known total media duration in seconds (tracked live for external players).
    pub duration_secs: Option<i64>,
    /// The TV gets a converted copy: a seek reloads it for a few seconds.
    pub converting: bool,
}

impl From<phoenix_cast::CastSessionInfo> for CastSessionItem {
    fn from(s: phoenix_cast::CastSessionInfo) -> Self {
        Self {
            device: s.device.into(),
            media_url: s.media_url,
            title: s.title,
            playing: s.playing,
            position_secs: s.position_secs.and_then(|v| i64::try_from(v).ok()),
            duration_secs: s.duration_secs.and_then(|v| i64::try_from(v).ok()),
            converting: s.converting,
        }
    }
}
