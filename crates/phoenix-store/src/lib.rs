//! Local persistent store for Phoenix Player.
//!
//! Keeps user settings, favorites, watched history, and playback resume
//! positions behind the [`AppStore`] trait, plus disk cache inspection and
//! cleanup helpers.

mod addons;
mod recommendations;

pub use addons::{AddonLists, AddonVault};
pub use recommendations::{
    CrossKind, HistoryAction, Level, MAX_ACTIONS, MAX_PINS_PER_KIND, PreferenceError,
    RECOMMENDATION_SCHEMA, RecommendationPreferences, Shift, Weights,
};

use phoenix_core::{Day, Release, ReleaseSource};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Cap on persisted completions per movie or episode (`replays = plays - 1`).
pub const MAX_PLAY_COUNT: u16 = 20;
/// Cap on distinct movie/episode keys tracked in [`StoreData::play_counts`].
const MAX_PLAY_COUNT_ENTRIES: usize = 10_000;
/// Recent playback completion sessions remembered in memory for idempotency.
const MAX_PLAY_SESSIONS: usize = 256;
/// Shortest media duration (seconds) eligible for credible completion tracking.
const MIN_COMPLETION_DURATION_SECS: u64 = 10;
/// Minimum percentage of media runtime that must actually elapse while playing
/// before a completion counts (prevents seek-to-end or reopen-at-credits replays).
const MIN_REPLAY_WATCHED_PCT: u64 = 35;

/// Errors produced by persistence or cache filesystem operations.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// Reading or writing storage files failed.
    #[error("storage i/o error: {0}")]
    Io(#[from] std::io::Error),
    /// Serializing or deserializing JSON state failed.
    #[error("storage json error: {0}")]
    Json(#[from] serde_json::Error),
    /// Internal lock was poisoned.
    #[error("storage lock poisoned")]
    Lock,
    /// Recommendation preferences were refused (nothing was written).
    #[error(transparent)]
    Preferences(#[from] PreferenceError),
    /// The [`AddonVault`] couldn't read or save the addon addresses.
    #[error("addon addresses: {0}")]
    Addons(String),
}

/// Default keyless Stremio subtitle addon enabled out of the box (removable in Settings).
pub const DEFAULT_SUBTITLE_ADDON: &str = "https://opensubtitles-v3.strem.io";

fn default_subtitle_addons() -> Vec<String> {
    vec![DEFAULT_SUBTITLE_ADDON.into()]
}

/// Persisted application settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoredSettings {
    /// Preferred maximum video height (`720`, `1080`, `2160`).
    pub default_quality_height: u32,
    /// Start player in fullscreen mode.
    pub start_fullscreen: bool,
    /// Download the next episode as soon as the current one is fully downloaded
    /// (the player then offers it at the end; it never autoplays).
    pub download_next_episode: bool,
    /// Keep downloaded torrent files after closing the player.
    pub keep_cache_after_playback: bool,
    /// Preferred UI / metadata / subtitle language label.
    pub language: String,
    /// Download rate cap in KiB/s (`0` = unlimited).
    pub download_limit_kbps: u32,
    /// Upload rate cap in KiB/s (`0` = unlimited).
    pub upload_limit_kbps: u32,
    /// Allow seeding/uploading while streaming.
    pub seeding_enabled: bool,
    /// Keep sharing finished downloads and kept films after the player closes and
    /// after a restart (only with [`Self::seeding_enabled`]). Off by default.
    pub share_downloads: bool,
    /// Optional user-chosen directory for torrent cache files (applied on startup).
    pub custom_cache_dir: Option<String>,
    /// Compatibility video mode: on desktops libmpv's software (CPU pixel-buffer)
    /// path instead of the GPU texture, on Android the decoder's direct output.
    /// `None` = the user never chose: the app's device default (on for Android
    /// TV, off elsewhere). Stored as `video_compatibility_mode`; the older
    /// `software_video_rendering` key is read once on open (see [`JsonFileStore::open`]).
    #[serde(rename = "video_compatibility_mode")]
    pub software_video_rendering: Option<bool>,
    /// Optional preferred subtitle language code (`"en"`, `"es"`, `"ka"`, …);
    /// `None` disables automatic subtitle selection.
    pub default_subtitle_language: Option<String>,
    /// Subtitle font scale percentage (`75`, `100`, `125`, `150`).
    pub subtitle_scale_pct: u32,
    /// Subtitle text color as `#RRGGBB` (e.g. `"#FFFFFF"`, `"#F5D76E"`).
    pub subtitle_color: String,
    /// Subtitle background style (`"outline"`, `"box"`, `"none"`).
    pub subtitle_background: String,
    /// HDMI/optical surround audio passthrough (`audio-spdif` in libmpv).
    pub audio_passthrough: bool,
    /// Dialogue boost in the built-in player (0 off, 1 low, 2 medium, 3 high).
    pub dialogue_boost: u8,
    /// Last desktop window X position in logical pixels.
    pub window_x: Option<i32>,
    /// Last desktop window Y position in logical pixels.
    pub window_y: Option<i32>,
    /// Last desktop window width in logical pixels.
    pub window_width: Option<u32>,
    /// Last desktop window height in logical pixels.
    pub window_height: Option<u32>,
    /// Whether the desktop window was maximized when last closed.
    pub window_maximized: bool,
    /// User-configured Stremio stream addon base URLs (empty by default).
    pub stream_addons: Vec<String>,
    /// Stremio subtitle addon base URLs (defaults to `opensubtitles-v3.strem.io`).
    #[serde(default = "default_subtitle_addons")]
    pub subtitle_addons: Vec<String>,
    /// Custom Stremio catalog addon URL from 1.x. No longer used (2.0 picks
    /// the metadata source in [`Self::metadata_source`]); kept so older state
    /// files and source bundles still load.
    pub custom_catalog_addon: Option<String>,
    /// Where titles, posters and ratings come from.
    pub metadata_source: MetadataSource,
    /// VPN kill switch: network interface to watch (`None` = off). While it is down
    /// every torrent is paused.
    pub kill_switch_interface: Option<String>,
    /// App interface language code (`"en"`, `"de"`, …); `None` follows the OS locale.
    pub ui_language: Option<String>,
    /// Ask GitHub Releases for a newer version when the app starts.
    pub check_for_updates: bool,
}

/// Where titles, posters and ratings come from ([`StoredSettings::metadata_source`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MetadataSource {
    /// TMDB with the token built into the app (falls back to Cinemeta when
    /// the build has none). An unknown stored value reads as this.
    #[default]
    Tmdb,
    /// TMDB with the user's own token (kept in the OS keychain).
    TmdbOwnToken,
    /// The Stremio catalog (Cinemeta) with Wikidata themes.
    Cinemeta,
}

impl<'de> Deserialize<'de> for MetadataSource {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // A value from a newer version (or garbage) reads as the default
        // instead of failing the whole settings file.
        Ok(match String::deserialize(d)?.as_str() {
            "tmdb_own_token" => Self::TmdbOwnToken,
            "cinemeta" => Self::Cinemeta,
            _ => Self::Tmdb,
        })
    }
}

impl Default for StoredSettings {
    fn default() -> Self {
        Self {
            default_quality_height: 1080,
            start_fullscreen: false,
            download_next_episode: true,
            keep_cache_after_playback: false,
            language: "English".into(),
            download_limit_kbps: 0,
            upload_limit_kbps: 0,
            seeding_enabled: true,
            share_downloads: false,
            custom_cache_dir: None,
            software_video_rendering: None,
            default_subtitle_language: None,
            subtitle_scale_pct: 100,
            subtitle_color: "#FFFFFF".into(),
            subtitle_background: "outline".into(),
            audio_passthrough: false,
            dialogue_boost: 0,
            window_x: None,
            window_y: None,
            window_width: None,
            window_height: None,
            window_maximized: false,
            stream_addons: Vec::new(),
            subtitle_addons: default_subtitle_addons(),
            custom_catalog_addon: None,
            metadata_source: MetadataSource::default(),
            kill_switch_interface: None,
            ui_language: None,
            check_for_updates: true,
        }
    }
}

/// Media category stored in Favorites / Watched / Continue Watching.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    /// Feature film.
    Movie,
    /// TV series.
    Show,
}

/// What the last finished sync with an account saw on both sides, per list,
/// so the next sync can tell a title added on one side from one removed on the
/// other (see `phoenix_trakt::plan_list`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncedSets {
    /// Account the sets belong to (another account starts over).
    pub account: String,
    /// Bookmarked titles (IMDb ids).
    pub favorites: BTreeSet<String>,
    /// Bookmarked titles that were on the watchlist or accepted for it, with
    /// the date (`added_at`) each had here. One that is here and not in
    /// `favorites` has left the watchlist since, which Trakt does by itself once
    /// a title is watched: it is not removed here, nor sent again while it is
    /// watched.
    pub watchlisted: BTreeMap<String, i64>,
    /// Watched movies (IMDb ids).
    pub movies: BTreeSet<String>,
    /// Shows marked watched as a whole (IMDb ids).
    pub shows: BTreeSet<String>,
    /// Watched episodes (`tt…:S01E02` keys).
    pub episodes: BTreeSet<String>,
    /// What Trakt could not match when it was sent, and when that was (Unix
    /// seconds): list and title or episode (`history:tt…:S01E02`).
    pub refused: BTreeMap<String, i64>,
    /// The newest date in Trakt's lists then (Unix seconds, Trakt's clock).
    /// What has a newer one was added since, also when it is in one of the sets
    /// above and no longer here.
    pub newest: Option<i64>,
    /// What the user changed here since, by [`change_key`]. The sets above
    /// can't tell a title that was removed and added again from one that never
    /// changed, nor one that Trakt got from this device meanwhile from one
    /// another device added.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub changed: BTreeMap<String, LocalChange>,
}

/// The last change of a favorite or watch here ([`SyncedSets::changed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalChange {
    /// It was added; otherwise it was removed.
    pub added: bool,
    /// When (Unix seconds).
    pub at: i64,
    /// When the account's service said yes to it (Unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told: Option<i64>,
    /// When it last said yes to a change before this one, which its lists may
    /// not show yet either.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told_before: Option<i64>,
}

/// The list of favorites in a [`change_key`].
pub const WATCHLIST: &str = "watchlist";
/// The list of watched titles and episodes in a [`change_key`].
pub const HISTORY: &str = "history";

/// Key of one synced item in `list` ([`WATCHLIST`] or [`HISTORY`]): a title or
/// an episode (`history:tt…:S01E02`).
pub fn change_key(list: &str, imdb_id: &str, ep: Option<(u32, u32)>) -> String {
    match ep {
        Some((s, e)) => format!("{list}:{}", episode_watched_key(imdb_id, s, e)),
        None => format!("{list}:{}", imdb_id.trim()),
    }
}

/// Lightweight persisted snapshot of a movie or show for offline Library rendering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredMedia {
    /// IMDb identifier (`tt...`).
    pub imdb_id: String,
    /// Movie or show.
    pub kind: MediaKind,
    /// Display title.
    pub title: String,
    /// Release year if known.
    pub year: Option<u16>,
    /// Number of seasons (shows only).
    pub num_seasons: u32,
    /// Rating out of 10.
    pub rating: Option<f32>,
    /// Poster image URL.
    pub poster: Option<String>,
    /// Fanart image URL.
    pub fanart: Option<String>,
    /// Unix timestamp (seconds) when added.
    pub added_at: i64,
    /// When a movie comes out, as the catalog last said. Titles saved by an
    /// older version have none.
    #[serde(default, skip_serializing_if = "is_unknown")]
    pub release: Release,
    /// Who gave the day in `release`.
    #[serde(default, skip_serializing_if = "has_no_source")]
    pub release_from: ReleaseSource,
}

/// When a saved movie comes out, by what is known now.
#[derive(Debug, Clone, PartialEq)]
pub struct ReleaseNews {
    /// IMDb identifier (`tt...`).
    pub imdb_id: String,
    /// Release year if known.
    pub year: Option<u16>,
    /// Its day and status.
    pub release: Release,
    /// See [`StoredMedia::release_from`].
    pub from: ReleaseSource,
}

/// The saved movies to ask the catalog about next, at most `limit`: the ones
/// whose release [is unsettled](StoredMedia::release_is_unsettled), in the
/// order of their ids from the one after `after`, then from the start. So each
/// gets its turn however many there are and stay unsettled.
pub fn next_unsettled_releases(
    saved: impl IntoIterator<Item = StoredMedia>,
    after: Option<&str>,
    limit: usize,
    today: Day,
) -> Vec<String> {
    let open: BTreeSet<String> = saved
        .into_iter()
        .filter(|m| m.release_is_unsettled(today))
        .map(|m| m.imdb_id)
        .collect();
    let (before, next): (Vec<String>, Vec<String>) = open
        .into_iter()
        .partition(|id| after.is_some_and(|after| id.as_str() <= after));
    next.into_iter().chain(before).take(limit).collect()
}

fn is_unknown(release: &Release) -> bool {
    *release == Release::default()
}

fn has_no_source(from: &ReleaseSource) -> bool {
    *from == ReleaseSource::Unknown
}

/// How long after its release day a saved movie may still turn out to have
/// been put off. Pages ask again for as long.
const PUT_OFF_DAYS: i32 = 90;

impl StoredMedia {
    /// Whether it is worth asking the catalog again when this movie comes out:
    /// it isn't out yet, not for long, or it is new and has no date.
    pub fn release_is_unsettled(&self, today: Day) -> bool {
        if self.kind != MediaKind::Movie {
            return false;
        }
        let recent = Day::from_number(today.number() - PUT_OFF_DAYS);
        match self.release.date {
            Some(date) => date > recent,
            None => self.year.is_none_or(|y| i64::from(y) >= recent.ymd().0),
        }
    }
}

/// Saved playback resume position scoped to a specific torrent
/// (`{imdb_id}#{info_hash}` or `{imdb_id}:S01E02#{info_hash}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchProgress {
    /// Unique key (`"{imdb_id}#{info_hash}"` for movies,
    /// `"{imdb_id}:S{season:02}E{episode:02}#{info_hash}"` for episodes).
    pub key: String,
    /// Parent movie or show snapshot so Continue Watching can render & navigate immediately.
    pub media: StoredMedia,
    /// Season number for episode entries.
    pub season: Option<u32>,
    /// Episode number for episode entries.
    pub episode: Option<u32>,
    /// Lowercase 40-char hex BitTorrent info-hash this progress belongs to.
    #[serde(default)]
    pub info_hash: Option<String>,
    /// Magnet URI for direct one-click resume of this exact torrent.
    #[serde(default)]
    pub magnet: Option<String>,
    /// Explicit torrent file index (for multi-file packs).
    #[serde(default)]
    pub file_index: Option<u32>,
    /// Short human-readable source label (e.g. `"1080p · 3.7 GB"`).
    #[serde(default)]
    pub source_label: Option<String>,
    /// Playback position in seconds.
    pub position_secs: u64,
    /// Total media duration in seconds.
    pub duration_secs: u64,
    /// Unix timestamp (seconds) of the last update.
    pub updated_at: i64,
}

impl WatchProgress {
    /// Base title/episode scope without any `#info_hash` suffix.
    pub fn media_scope_prefix(&self) -> String {
        match (self.season, self.episode) {
            (Some(s), Some(e)) => format!("{}:S{s:02}E{e:02}", self.media.imdb_id),
            _ => self.media.imdb_id.clone(),
        }
    }

    /// Fraction watched in `0.0..=1.0`.
    pub fn fraction(&self) -> f64 {
        if self.duration_secs == 0 {
            return 0.0;
        }
        (self.position_secs as f64 / self.duration_secs as f64).clamp(0.0, 1.0)
    }

    /// True if playback is effectively finished (`>= 90%`).
    pub fn is_completed(&self) -> bool {
        self.duration_secs > 0 && self.fraction() >= 0.90
    }
}

/// Minimum playback position (in seconds) before an item is recorded in Continue Watching.
/// Keeps accidental instant cancels during buffering (`0–1s`) out of Continue Watching
/// while capturing short sessions (including quick open-and-close in external players).
pub const MIN_RESUME_SECS: u64 = 2;

/// Canonical per-episode watched key (`"{show_imdb_id}:S{season:02}E{episode:02}"`).
pub fn episode_watched_key(show_imdb_id: &str, season: u32, episode: u32) -> String {
    format!("{}:S{season:02}E{episode:02}", show_imdb_id.trim())
}

/// Parses an episode watched key (`"tt12345:S01E02"`) into `(show_imdb_id, season, episode)`.
pub fn parse_episode_watched_key(key: &str) -> Option<(String, u32, u32)> {
    let (imdb, rest) = key.split_once(":S")?;
    let (s_str, e_str) = rest.split_once('E')?;
    let season: u32 = s_str.parse().ok()?;
    let episode: u32 = e_str.parse().ok()?;
    if imdb.trim().is_empty() {
        return None;
    }
    Some((imdb.trim().to_owned(), season, episode))
}

/// Older profiles, online subtitle languages and subtitle Off use plain strings.
/// Embedded tracks also retain their title and one-based position within their kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SeriesTrack {
    /// Language tag or "off".
    Language(String),
    /// Never store a file-specific mpv track ID.
    Embedded {
        /// Language tag if present.
        language: Option<String>,
        /// Embedded track name, never a local subtitle filename.
        title: Option<String>,
        /// Position in the embedded audio or subtitle list, starting at one.
        number: u32,
    },
}

/// Explicit audio and subtitle choices, merged independently per series.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeriesTracks {
    /// Preferred audio track or global defaults when absent.
    pub audio: Option<SeriesTrack>,
    /// Preferred subtitle track or global defaults when absent.
    pub subtitles: Option<SeriesTrack>,
}

/// Storage backend trait so JSON persistence can later be swapped for SQLite or sync.
pub trait AppStore: Send + Sync {
    /// Returns current settings.
    fn load_settings(&self) -> StoredSettings;
    /// Persists updated settings.
    fn save_settings(&self, settings: StoredSettings) -> Result<(), StoreError>;

    /// Looks up track overrides by series ID.
    fn series_tracks(&self, id: &str) -> SeriesTracks;
    /// Update only the tracks explicitly selected in the player.
    fn remember_tracks(&self, id: &str, choices: SeriesTracks) -> Result<(), StoreError>;

    /// Saved recommendation preferences: defaults when none were saved, or
    /// when the saved block is unreadable or from a newer app version.
    fn recommendation_preferences(&self) -> RecommendationPreferences;
    /// False when the saved preferences come from a newer app version (they
    /// are then kept as they are and can't be changed here).
    fn recommendation_preferences_writable(&self) -> bool;
    /// Validates `prefs` and saves it when the saved revision is still
    /// `expected_revision`, as one atomic write of the preferences only.
    /// Returns what was saved (its revision bumped); on any error nothing
    /// changes ([`PreferenceError::Conflict`], [`PreferenceError::NewerSchema`]
    /// or a validation error inside [`StoreError::Preferences`]).
    fn apply_recommendation_preferences(
        &self,
        expected_revision: u64,
        prefs: RecommendationPreferences,
    ) -> Result<RecommendationPreferences, StoreError>;

    /// Local-only IMDb IDs excluded from recommendations.
    fn hidden_recommendations(&self) -> Vec<String>;
    /// Distinct days shown and opened in the last two weeks, per recommended title.
    fn pick_activity(&self, day: i64) -> Vec<(String, u32, u32)>;
    /// Merge one batch of visible cards and explicit opens, at most once per UTC day.
    fn record_picks(&self, day: i64, shown: &[String], opened: &[String])
    -> Result<(), StoreError>;
    /// Forget implicit recommendation feedback while preserving explicit exclusions.
    fn clear_pick_activity(&self) -> Result<(), StoreError>;
    /// Sets a reversible recommendation exclusion independently of Trakt and library lists.
    fn set_recommendation_hidden(&self, id: &str, hidden: bool) -> Result<(), StoreError>;
    /// Local-only IMDb IDs of shows kept out of the Home "New episodes" row.
    fn new_episodes_hidden(&self) -> Vec<String>;
    /// Keeps a show out of (or back in) the "New episodes" row; independent of
    /// favorites, watched history, recommendations and Trakt.
    fn set_new_episodes_hidden(&self, id: &str, hidden: bool) -> Result<(), StoreError>;
    /// Returns all favorited titles, newest first.
    fn list_favorites(&self) -> Vec<StoredMedia>;
    /// Toggles favorite status; returns `true` if now favorited.
    fn toggle_favorite(&self, item: StoredMedia) -> Result<bool, StoreError>;
    /// Makes a title a favorite or takes it off the list. Unlike
    /// [`Self::toggle_favorite`] it does what was meant also when a sync changed
    /// the list a moment ago. Returns whether anything changed.
    fn set_favorite(&self, item: StoredMedia, favorite: bool) -> Result<bool, StoreError>;

    /// Returns all watched titles, newest first.
    fn list_watched(&self) -> Vec<StoredMedia>;
    /// Toggles watched status; returns `true` if now watched.
    fn toggle_watched(&self, item: StoredMedia) -> Result<bool, StoreError>;
    /// Marks a title watched or un-marks it (a show with all its episodes),
    /// whatever it was before. Returns whether anything changed.
    fn set_watched(&self, item: StoredMedia, watched: bool) -> Result<bool, StoreError>;
    /// Marks a title as watched (idempotent).
    fn mark_watched(&self, item: StoredMedia) -> Result<(), StoreError>;
    /// Adds favorites that are not present yet (e.g. a Trakt watchlist import);
    /// existing entries are untouched. Returns how many were added.
    fn add_favorites(&self, items: Vec<StoredMedia>) -> Result<usize, StoreError>;
    /// Adds watched titles that are not present yet (e.g. Trakt history import);
    /// existing entries are untouched. Returns how many were added.
    fn add_watched(&self, items: Vec<StoredMedia>) -> Result<usize, StoreError>;

    /// Returns sorted watched-episode keys (`"tt12345:S01E02"`), optionally filtered
    /// to one `show_imdb_id`.
    fn list_watched_episodes(&self, show_imdb_id: Option<&str>) -> Vec<String>;
    /// Toggles watched status for a single episode; returns `true` if now watched.
    fn toggle_episode_watched(
        &self,
        show_imdb_id: &str,
        season: u32,
        episode: u32,
    ) -> Result<bool, StoreError>;
    /// Marks or unmarks a batch of `(season, episode)` pairs for one show.
    fn set_episodes_watched(
        &self,
        show_imdb_id: &str,
        episodes: &[(u32, u32)],
        watched: bool,
    ) -> Result<(), StoreError>;
    /// Inserts watched-episode keys not yet present (e.g. Trakt watched-shows import);
    /// returns how many were added.
    fn add_watched_episodes(&self, keys: Vec<String>) -> Result<usize, StoreError>;
    /// Import episodes with their original dates, leaving unknown dates unset.
    fn import_episodes(&self, keys: Vec<(String, Option<i64>)>) -> Result<usize, StoreError>;
    /// Marks every `aired` `(season, episode)` of a show watched, but only while
    /// the show itself is marked watched (it may have been un-marked while its
    /// episode list was loading). Returns how many episodes were added.
    fn fill_watched_show_episodes(
        &self,
        show_imdb_id: &str,
        aired: &[(u32, u32)],
    ) -> Result<usize, StoreError>;
    /// Keeps a show's own watched mark in step with its episodes after they
    /// changed: marks `show` watched once every `aired` episode is, and takes the
    /// mark away (episodes kept) when one of them isn't. Nothing changes when
    /// `aired` is empty. Returns `Some(now_watched)` when the mark changed.
    fn sync_show_watched(
        &self,
        show: StoredMedia,
        aired: &[(u32, u32)],
    ) -> Result<Option<bool>, StoreError>;

    /// Returns saved playback progress for `key` (`imdb_id` or `imdb_id:SxxEyy`).
    fn get_progress(&self, key: &str) -> Option<WatchProgress>;
    /// Saves playback progress. Automatically marks watched and clears from
    /// Continue Watching if `>= 90%` complete.
    fn save_progress(&self, progress: WatchProgress) -> Result<(), StoreError>;
    /// Removes a saved resume entry.
    fn clear_progress(&self, key: &str) -> Result<(), StoreError>;
    /// Returns active in-progress titles (most recently watched first).
    fn list_continue_watching(&self) -> Vec<WatchProgress>;
    /// Returns every saved progress entry, including finished ones (newest first);
    /// the recommender reads how far each title was watched.
    fn list_all_progress(&self) -> Vec<WatchProgress>;

    /// Returns per-episode watch timestamps (Unix seconds) for watched episodes.
    fn list_watched_episode_dates(&self) -> BTreeMap<String, i64>;
    /// Verified total completions (`>= 1`) per movie IMDb id or watched-episode key.
    fn list_play_counts(&self) -> BTreeMap<String, u16>;
    /// Records one credible playback completion for `scope_key` (movie IMDb id
    /// or `tt...:S01E02` episode key) under an idempotent `session_key`.
    /// Returns `true` when the counter advanced; returns `false` for repeated
    /// calls in the same session or non-credible viewing (e.g. seek-to-end).
    /// Call it with whatever was viewed before saving progress marks the title
    /// watched: a session known by then doesn't take that for an earlier viewing.
    fn record_playback_completion(
        &self,
        scope_key: &str,
        session_key: &str,
        watched_secs: u64,
        duration_secs: u64,
    ) -> Result<bool, StoreError>;
    /// Folds verified external play counts (e.g. Trakt) with conservative `max`
    /// for items currently watched; never adds local and synced totals.
    /// Returns how many entries changed.
    fn merge_play_counts(&self, counts: &[(String, u16)]) -> Result<usize, StoreError>;
    /// Updates watch timestamps for watched episodes whose dates changed
    /// (e.g. date-only Trakt updates); returns how many changed.
    fn redate_watched_episodes(&self, dates: &[(String, i64)]) -> Result<usize, StoreError>;
    /// Monotonic counter bumped whenever history, dates, play counts, or
    /// recommendation exclusions change (not bumped on ordinary progress ticks).
    fn history_revision(&self) -> u64;
    /// Zero-allocation check for whether any positive signal (favorite, watched
    /// title/episode, or `>= 10%` playback progress) exists.
    fn has_recommendation_history(&self) -> bool;

    /// Removes these favorites (IMDb ids); returns how many were there.
    fn remove_favorites(&self, imdb_ids: &[String]) -> Result<usize, StoreError>;
    /// Removes these watched titles (IMDb ids), episodes untouched; returns how
    /// many were there.
    fn remove_watched(&self, imdb_ids: &[String]) -> Result<usize, StoreError>;
    /// Removes these watched-episode keys; returns how many were there.
    fn remove_watched_episodes(&self, keys: &[String]) -> Result<usize, StoreError>;
    /// Updates when saved movies come out (missing ids skipped); returns how
    /// many changed. That a list said the same once more is saved, too, but
    /// isn't a change.
    fn set_releases(&self, news: &[ReleaseNews]) -> Result<usize, StoreError>;
    /// The saved movie whose release was asked for last
    /// ([`next_unsettled_releases`]).
    fn last_release_check(&self) -> Option<String>;
    /// Notes the saved movie whose release was asked for last.
    fn set_last_release_check(&self, imdb_id: &str) -> Result<(), StoreError>;
    /// Sets when favorites were added (`(imdb_id, unix_secs)`, missing ids
    /// skipped); returns how many changed.
    fn redate_favorites(&self, dates: &[(String, i64)]) -> Result<usize, StoreError>;
    /// Sets when watched titles were watched (`(imdb_id, unix_secs)`, missing ids
    /// skipped); returns how many changed.
    fn redate_watched(&self, dates: &[(String, i64)]) -> Result<usize, StoreError>;
    /// What the last account sync saw on both sides, if one finished.
    fn synced_sets(&self) -> Option<SyncedSets>;
    /// Saves (or with `None` forgets) what an account sync saw on both sides.
    fn set_synced_sets(&self, sets: Option<SyncedSets>) -> Result<(), StoreError> {
        self.update_synced_sets(&mut |_| sets.clone())
    }
    /// Puts what `update` makes of the present sets in their place. Nothing
    /// changes the library meanwhile, so no [`SyncedSets::changed`] gets lost.
    fn update_synced_sets(
        &self,
        update: &mut dyn FnMut(Option<SyncedSets>) -> Option<SyncedSets>,
    ) -> Result<(), StoreError>;
}

/// Removes `ids` from `map`; returns how many were there.
fn remove_ids(map: &mut BTreeMap<String, StoredMedia>, ids: &[String]) -> usize {
    ids.iter()
        .filter(|id| map.remove(id.as_str()).is_some())
        .count()
}

/// Sets `added_at` of the entries in `dates` that differ; returns how many changed.
fn redate(map: &mut BTreeMap<String, StoredMedia>, dates: &[(String, i64)]) -> usize {
    let mut changed = 0;
    for (id, at) in dates {
        if let Some(m) = map.get_mut(id.as_str())
            && m.added_at != *at
        {
            m.added_at = *at;
            changed += 1;
        }
    }
    changed
}

/// Inserts `items` whose IMDb id is not in `map` yet; returns how many were added.
fn insert_missing(
    map: &mut BTreeMap<String, StoredMedia>,
    items: Vec<StoredMedia>,
    now: i64,
) -> usize {
    let mut added = 0;
    for mut item in items {
        if map.contains_key(&item.imdb_id) {
            continue;
        }
        if item.added_at == 0 {
            item.added_at = now;
        }
        map.insert(item.imdb_id.clone(), item);
        added += 1;
    }
    added
}

/// A bit per day. No viewing timestamps, routes, genres or titles stored here.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PickDays {
    day: i64,
    shown: u16,
    opened: u16,
}

impl PickDays {
    fn recent(&self, day: i64) -> (u16, u16) {
        let age = day.saturating_sub(self.day);
        if !(0..14).contains(&age) {
            return (0, 0);
        }
        ((self.shown << age) & 0x3fff, (self.opened << age) & 0x3fff)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct StoreData {
    settings: StoredSettings,
    /// The addon addresses are in the [`AddonVault`]; the lists in the file only
    /// stand in for them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    addons_moved: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    series_tracks: BTreeMap<String, SeriesTracks>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    hidden_recommendations: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    new_episodes_hidden: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pick_days: BTreeMap<String, PickDays>,
    favorites: BTreeMap<String, StoredMedia>,
    watched: BTreeMap<String, StoredMedia>,
    watched_episodes: BTreeSet<String>,
    watched_episode_dates: BTreeMap<String, i64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    play_counts: BTreeMap<String, u16>,
    progress: BTreeMap<String, WatchProgress>,
    synced_sets: Option<SyncedSets>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_release_check: Option<String>,
    #[serde(skip_serializing_if = "recommendations::Block::is_default")]
    recommendations: recommendations::Block,
}

impl StoreData {
    /// Remembers a change by the user for the next account sync. There is
    /// nothing to remember before the first one, which only adds.
    fn note_change(&mut self, list: &str, id: &str, added: bool) {
        let Some(sets) = &mut self.synced_sets else {
            return;
        };
        let key = format!("{list}:{}", id.trim());
        let last = sets.changed.get(&key);
        // Told already: a film the player reported before it was saved here.
        if added && last.is_some_and(|c| c.added) {
            return;
        }
        let change = LocalChange {
            added,
            at: now_unix(),
            told: None,
            told_before: last.and_then(|c| c.told.or(c.told_before)),
        };
        sets.changed.insert(key, change);
    }

    /// The user makes a title a favorite or takes it off; whether that changed anything.
    fn set_favorite(&mut self, mut item: StoredMedia, favorite: bool) -> bool {
        let id = item.imdb_id.clone();
        if self.favorites.contains_key(&id) == favorite {
            return false;
        }
        if favorite {
            if item.added_at == 0 {
                item.added_at = now_unix();
            }
            self.favorites.insert(id.clone(), item);
        } else {
            self.favorites.remove(&id);
        }
        self.note_change(WATCHLIST, &id, favorite);
        true
    }

    /// The user marks a title watched or un-marks it; whether that changed anything.
    fn set_watched(&mut self, mut item: StoredMedia, watched: bool) -> bool {
        let id = item.imdb_id.clone();
        if watched {
            if self.watched.contains_key(&id) {
                return false;
            }
            if item.added_at == 0 {
                item.added_at = now_unix();
            }
            self.watched.insert(id.clone(), item);
        } else {
            let old = self.watched.remove(&id);
            let was_marked = old.is_some();
            self.play_counts.remove(&id);
            // Un-marking a whole show un-marks its episodes too, like Trakt
            // (which removes the show's whole history); otherwise a sync would
            // send those episodes back and mark the show watched again.
            let mut gone = Vec::new();
            if old.map_or(item.kind, |o| o.kind) == MediaKind::Show {
                let prefix = format!("{}:", id.trim());
                let of_show = |k: &&String| k.starts_with(&prefix);
                gone = self
                    .watched_episodes
                    .iter()
                    .filter(of_show)
                    .cloned()
                    .collect();
                for key in &gone {
                    self.note_change(HISTORY, key, false);
                }
                self.watched_episodes.retain(|k| !k.starts_with(&prefix));
                self.watched_episode_dates
                    .retain(|k, _| !k.starts_with(&prefix));
                self.play_counts.retain(|k, _| !k.starts_with(&prefix));
            }
            if !was_marked && gone.is_empty() {
                return false;
            }
        }
        self.note_change(HISTORY, &id, watched);
        true
    }

    /// Forgets that the user added what a sync has just removed here.
    fn forget_added(&mut self, list: &str, ids: &[String]) {
        if let Some(sets) = &mut self.synced_sets {
            for id in ids {
                let key = format!("{list}:{}", id.trim());
                if sets.changed.get(&key).is_some_and(|c| c.added) {
                    sets.changed.remove(&key);
                }
            }
        }
    }

    /// The kind of a title the library knows (favorites, watched, progress,
    /// watched episodes), if any.
    fn library_kind(&self, id: &str) -> Option<MediaKind> {
        if let Some(m) = self.favorites.get(id).or_else(|| self.watched.get(id)) {
            return Some(m.kind);
        }
        if let Some(p) = self.progress.values().find(|p| p.media.imdb_id == id) {
            return Some(p.media.kind);
        }
        self.watched_episodes
            .iter()
            .any(|k| parse_episode_watched_key(k).is_some_and(|(show, _, _)| show == id))
            .then_some(MediaKind::Show)
    }
}

#[derive(Debug)]
struct PlaySession {
    scope: String,
    key: String,
    // Progress can mark the title watched between a failed write and its retry, or before
    // enough was viewed. Only a watch that predates the first attempt counts as a prior
    // viewing.
    previously_watched: bool,
    committed: bool,
}

/// JSON-file backed [`AppStore`] with atomic temp-file writes.
///
/// Writers stage changes under the I/O lock. Readers continue seeing the
/// last committed snapshot until the atomic rename has succeeded.
#[derive(Debug)]
pub struct JsonFileStore {
    path: PathBuf,
    state: RwLock<StoreData>,
    io_lock: Mutex<()>,
    play_sessions: Mutex<VecDeque<PlaySession>>,
    history_revision: AtomicU64,
    /// Where the addon addresses are saved; `None` keeps them in the file.
    vault: Option<Arc<dyn AddonVault>>,
}

/// Extra attempts at replacing the store file on Windows (15, 30, … ms apart,
/// at most 150 ms in all) while another program briefly holds it.
const RENAME_RETRIES: u64 = 4;

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Where an unreadable store file is copied before it is reset
/// (`phoenix_state.json` → `phoenix_state.corrupt-<unix>.json`).
fn corrupt_backup_path(path: &Path, now: i64) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "store".into());
    path.with_file_name(format!("{stem}.corrupt-{now}.json"))
}

/// Writes a new file that is about to replace the library.
fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    // Without this a power cut just after the rename can leave the new name with nothing in
    // it: NTFS only keeps its own records in order, not the contents. The file systems of the
    // other platforms write the contents first, and a flush can stall a slow TV.
    if cfg!(windows) {
        file.sync_all()?;
    }
    Ok(())
}

impl JsonFileStore {
    /// Opens or creates the JSON store at `path`.
    ///
    /// A file that is not valid store JSON is copied to
    /// `<stem>.corrupt-<unix>.json` and the store starts from defaults; a file that
    /// exists but can't be read is an error.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, StoreError> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let data = if path.exists() {
            // A read error (file locked by another process, permissions) is returned instead
            // of starting empty: the next save would overwrite the user's real data.
            let raw = std::fs::read(&path)?;
            match serde_json::from_slice::<StoreData>(&raw) {
                Ok(mut data) => {
                    // Migrate legacy `enable_stremio_subtitles: true` with empty `subtitle_addons`
                    // into the unified `subtitle_addons` list.
                    if data.settings.subtitle_addons.is_empty()
                        && serde_json::from_slice::<serde_json::Value>(&raw)
                            .ok()
                            .and_then(|v| {
                                v.get("settings")?
                                    .get("enable_stremio_subtitles")?
                                    .as_bool()
                            })
                            == Some(true)
                    {
                        data.settings
                            .subtitle_addons
                            .push(DEFAULT_SUBTITLE_ADDON.into());
                    }
                    // Legacy `software_video_rendering` (a plain bool, always saved): only
                    // `true` was a choice; `false` was the old default and now means "not
                    // chosen", so Android TVs get their own default (on).
                    if data.settings.software_video_rendering.is_none()
                        && serde_json::from_slice::<serde_json::Value>(&raw)
                            .ok()
                            .and_then(|v| {
                                v.get("settings")?
                                    .get("software_video_rendering")?
                                    .as_bool()
                            })
                            == Some(true)
                    {
                        data.settings.software_video_rendering = Some(true);
                    }
                    data
                }
                Err(e) => {
                    // Keep the unreadable file next to the store before the next save
                    // replaces it, so favorites / watched / resume points can be recovered.
                    let backup = corrupt_backup_path(&path, now_unix());
                    let kept = std::fs::copy(&path, &backup).is_ok();
                    tracing::warn!(
                        error = %e,
                        path = %path.display(),
                        backup = %backup.display(),
                        kept,
                        "corrupt store json; resetting defaults"
                    );
                    StoreData::default()
                }
            }
        } else {
            StoreData::default()
        };
        Ok(Self {
            path,
            state: RwLock::new(data),
            io_lock: Mutex::new(()),
            play_sessions: Mutex::new(VecDeque::new()),
            history_revision: AtomicU64::new(0),
            vault: None,
        })
    }

    fn persist_bytes(&self, bytes: &[u8]) -> Result<(), StoreError> {
        let stem = self
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "phoenix_state".into());
        let tmp = self
            .path
            .with_file_name(format!("{stem}.{}.tmp", std::process::id()));
        if let Err(e) = write_whole(&tmp, bytes) {
            if e.kind() == std::io::ErrorKind::NotFound
                && let Some(parent) = self.path.parent()
            {
                std::fs::create_dir_all(parent)?;
                write_whole(&tmp, bytes)?;
            } else {
                return Err(e.into());
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        // On Windows a virus scanner or the search indexer may hold the file for a
        // moment right after the last save; the rename then fails although nothing
        // is wrong. Try a few more times before reporting the save as failed.
        let mut tries = 0u64;
        loop {
            match std::fs::rename(&tmp, &self.path) {
                Ok(()) => return Ok(()),
                Err(_) if cfg!(windows) && tries < RENAME_RETRIES => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(15 * tries));
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(e.into());
                }
            }
        }
    }

    /// Publish a new snapshot only after a successful save. Failed operations
    /// remain retryable even when the next call supplies exactly the same value.
    fn write_and_persist<R>(
        &self,
        mutate: impl FnOnce(&mut StoreData) -> (R, bool),
    ) -> Result<R, StoreError> {
        let _io = self.io_lock.lock().map_err(|_| StoreError::Lock)?;
        let mut next = self.state.read().map_err(|_| StoreError::Lock)?.clone();
        let (result, dirty) = mutate(&mut next);
        if dirty {
            self.persist_bytes(&addons::file_bytes(&mut next)?)?;
            *self.state.write().map_err(|_| StoreError::Lock)? = next;
        }
        Ok(result)
    }

    /// Same as [`Self::write_and_persist`], bumping [`Self::history_revision`]
    /// whenever the mutation actually persisted a change.
    fn write_history<R>(
        &self,
        mutate: impl FnOnce(&mut StoreData) -> (R, bool),
    ) -> Result<R, StoreError> {
        let _io = self.io_lock.lock().map_err(|_| StoreError::Lock)?;
        let mut next = self.state.read().map_err(|_| StoreError::Lock)?.clone();
        let (result, dirty) = mutate(&mut next);
        if dirty {
            self.persist_bytes(&addons::file_bytes(&mut next)?)?;
            *self.state.write().map_err(|_| StoreError::Lock)? = next;
            self.history_revision.fetch_add(1, Ordering::AcqRel);
        }
        Ok(result)
    }
}

impl AppStore for JsonFileStore {
    fn series_tracks(&self, id: &str) -> SeriesTracks {
        self.state
            .read()
            .ok()
            .and_then(|s| s.series_tracks.get(id).cloned())
            .unwrap_or_default()
    }

    fn remember_tracks(&self, id: &str, choices: SeriesTracks) -> Result<(), StoreError> {
        if id.trim().is_empty() || choices == SeriesTracks::default() {
            return Ok(());
        }
        self.write_and_persist(|g| {
            let tracks = g.series_tracks.entry(id.to_owned()).or_default();
            let before = tracks.clone();
            if choices.audio.is_some() {
                tracks.audio = choices.audio;
            }
            if choices.subtitles.is_some() {
                tracks.subtitles = choices.subtitles;
            }
            ((), *tracks != before)
        })
    }

    fn load_settings(&self) -> StoredSettings {
        self.state
            .read()
            .map(|g| g.settings.clone())
            .unwrap_or_default()
    }

    fn save_settings(&self, settings: StoredSettings) -> Result<(), StoreError> {
        self.save_settings_apart(settings)
    }

    fn recommendation_preferences(&self) -> RecommendationPreferences {
        self.state
            .read()
            .map(|g| g.recommendations.effective())
            .unwrap_or_default()
    }

    fn recommendation_preferences_writable(&self) -> bool {
        self.state
            .read()
            .is_ok_and(|g| !matches!(g.recommendations, recommendations::Block::Newer(_)))
    }

    fn apply_recommendation_preferences(
        &self,
        expected_revision: u64,
        prefs: RecommendationPreferences,
    ) -> Result<RecommendationPreferences, StoreError> {
        use recommendations::Block;
        self.write_and_persist(|g| {
            let current = match &g.recommendations {
                Block::Known(p) => p.revision,
                Block::Unreadable(_) => 0,
                Block::Newer(_) => return (Err(PreferenceError::NewerSchema), false),
            };
            if current != expected_revision {
                return (Err(PreferenceError::Conflict { current }), false);
            }
            if let Err(e) = prefs.validate(|id| g.library_kind(id)) {
                return (Err(e), false);
            }
            let saved = RecommendationPreferences {
                revision: current.saturating_add(1),
                ..prefs
            };
            g.recommendations = Block::Known(saved.clone());
            (Ok(saved), true)
        })?
        .map_err(StoreError::from)
    }

    fn hidden_recommendations(&self) -> Vec<String> {
        self.state
            .read()
            .map(|g| g.hidden_recommendations.iter().cloned().collect())
            .unwrap_or_default()
    }

    fn pick_activity(&self, day: i64) -> Vec<(String, u32, u32)> {
        let Ok(state) = self.state.read() else {
            return Vec::new();
        };
        state
            .pick_days
            .iter()
            .filter_map(|(id, days)| {
                let (shown, opened) = days.recent(day);
                (shown != 0).then(|| (id.clone(), shown.count_ones(), opened.count_ones()))
            })
            .collect()
    }

    fn clear_pick_activity(&self) -> Result<(), StoreError> {
        self.write_and_persist(|g| {
            let changed = !g.pick_days.is_empty();
            g.pick_days.clear();
            ((), changed)
        })
    }

    fn record_picks(
        &self,
        day: i64,
        shown: &[String],
        opened: &[String],
    ) -> Result<(), StoreError> {
        self.write_and_persist(|g| {
            let before = g.pick_days.len();
            g.pick_days.retain(|_, v| v.recent(day).0 != 0);
            let mut changed = before != g.pick_days.len();
            for (ids, open) in [(shown, false), (opened, true)] {
                for id in ids
                    .iter()
                    .filter(|id| !id.is_empty() && id.len() <= 64)
                    .take(60)
                {
                    let days = g.pick_days.entry(id.clone()).or_default();
                    let (seen, clicks) = days.recent(day);
                    changed |= seen & 1 == 0 || (open && clicks & 1 == 0);
                    *days = PickDays {
                        day,
                        shown: seen | 1,
                        opened: clicks | u16::from(open),
                    };
                }
            }
            if g.pick_days.len() > 512 {
                let mut oldest: Vec<_> = g
                    .pick_days
                    .iter()
                    .map(|(k, v)| (v.day, k.clone()))
                    .collect();
                oldest.sort_unstable();
                for (_, id) in oldest.into_iter().take(g.pick_days.len() - 512) {
                    g.pick_days.remove(&id);
                }
            }
            ((), changed)
        })
    }

    fn set_recommendation_hidden(&self, id: &str, hidden: bool) -> Result<(), StoreError> {
        self.write_history(|g| {
            let changed = if hidden {
                g.hidden_recommendations.insert(id.to_owned())
            } else {
                g.hidden_recommendations.remove(id)
            };
            ((), changed)
        })
    }

    fn new_episodes_hidden(&self) -> Vec<String> {
        self.state
            .read()
            .map(|g| g.new_episodes_hidden.iter().cloned().collect())
            .unwrap_or_default()
    }

    fn set_new_episodes_hidden(&self, id: &str, hidden: bool) -> Result<(), StoreError> {
        self.write_and_persist(|g| {
            let changed = if hidden {
                g.new_episodes_hidden.insert(id.to_owned())
            } else {
                g.new_episodes_hidden.remove(id)
            };
            ((), changed)
        })
    }

    fn list_favorites(&self) -> Vec<StoredMedia> {
        let Ok(g) = self.state.read() else {
            return Vec::new();
        };
        let mut items: Vec<_> = g.favorites.values().cloned().collect();
        items.sort_by_key(|a| std::cmp::Reverse(a.added_at));
        items
    }

    fn toggle_favorite(&self, item: StoredMedia) -> Result<bool, StoreError> {
        self.write_history(|g| {
            let favorite = !g.favorites.contains_key(&item.imdb_id);
            (favorite, g.set_favorite(item, favorite))
        })
    }

    fn set_favorite(&self, item: StoredMedia, favorite: bool) -> Result<bool, StoreError> {
        self.write_history(|g| {
            let changed = g.set_favorite(item, favorite);
            (changed, changed)
        })
    }

    fn list_watched(&self) -> Vec<StoredMedia> {
        let Ok(g) = self.state.read() else {
            return Vec::new();
        };
        let mut items: Vec<_> = g.watched.values().cloned().collect();
        items.sort_by_key(|a| std::cmp::Reverse(a.added_at));
        items
    }

    fn toggle_watched(&self, item: StoredMedia) -> Result<bool, StoreError> {
        self.write_history(|g| {
            let watched = !g.watched.contains_key(&item.imdb_id);
            (watched, g.set_watched(item, watched))
        })
    }

    fn set_watched(&self, item: StoredMedia, watched: bool) -> Result<bool, StoreError> {
        self.write_history(|g| {
            let changed = g.set_watched(item, watched);
            (changed, changed)
        })
    }

    fn mark_watched(&self, mut item: StoredMedia) -> Result<(), StoreError> {
        self.write_history(|g| {
            if item.added_at == 0 {
                item.added_at = now_unix();
            }
            let id = item.imdb_id.clone();
            if g.watched.insert(id.clone(), item).is_none() {
                g.note_change(HISTORY, &id, true);
            }
            ((), true)
        })
    }

    fn add_favorites(&self, items: Vec<StoredMedia>) -> Result<usize, StoreError> {
        if items.is_empty() {
            return Ok(0);
        }
        self.write_history(|g| {
            let ts = now_unix();
            let added = insert_missing(&mut g.favorites, items, ts);
            (added, added > 0)
        })
    }

    fn add_watched(&self, items: Vec<StoredMedia>) -> Result<usize, StoreError> {
        if items.is_empty() {
            return Ok(0);
        }
        self.write_history(|g| {
            let ts = now_unix();
            let added = insert_missing(&mut g.watched, items, ts);
            (added, added > 0)
        })
    }

    fn list_watched_episodes(&self, show_imdb_id: Option<&str>) -> Vec<String> {
        let Ok(g) = self.state.read() else {
            return Vec::new();
        };
        match show_imdb_id {
            Some(id) => {
                // Keys sort by show id, so one show's episodes are a contiguous range.
                let prefix = format!("{}:", id.trim());
                g.watched_episodes
                    .range::<str, _>((
                        std::ops::Bound::Included(prefix.as_str()),
                        std::ops::Bound::Unbounded,
                    ))
                    .take_while(|k| k.starts_with(&prefix))
                    .cloned()
                    .collect()
            }
            None => g.watched_episodes.iter().cloned().collect(),
        }
    }

    fn toggle_episode_watched(
        &self,
        show_imdb_id: &str,
        season: u32,
        episode: u32,
    ) -> Result<bool, StoreError> {
        self.write_history(|g| {
            let key = episode_watched_key(show_imdb_id, season, episode);
            let now_watched = if g.watched_episodes.remove(&key) {
                g.watched_episode_dates.remove(&key);
                g.play_counts.remove(&key);
                false
            } else {
                let ts = now_unix();
                g.watched_episodes.insert(key.clone());
                g.watched_episode_dates.insert(key.clone(), ts);
                true
            };
            g.note_change(HISTORY, &key, now_watched);
            (now_watched, true)
        })
    }

    fn set_episodes_watched(
        &self,
        show_imdb_id: &str,
        episodes: &[(u32, u32)],
        watched: bool,
    ) -> Result<(), StoreError> {
        self.write_history(|g| {
            let ts = now_unix();
            let mut changed = false;
            for &(s, e) in episodes {
                let key = episode_watched_key(show_imdb_id, s, e);
                if watched {
                    if g.watched_episodes.insert(key.clone()) {
                        g.note_change(HISTORY, &key, true);
                        g.watched_episode_dates.insert(key, ts);
                        changed = true;
                    }
                } else {
                    g.watched_episode_dates.remove(&key);
                    g.play_counts.remove(&key);
                    if g.watched_episodes.remove(&key) {
                        g.note_change(HISTORY, &key, false);
                        changed = true;
                    }
                }
            }
            ((), changed)
        })
    }

    fn add_watched_episodes(&self, keys: Vec<String>) -> Result<usize, StoreError> {
        let ts = now_unix();
        self.import_episodes(keys.into_iter().map(|k| (k, Some(ts))).collect())
    }

    fn import_episodes(&self, keys: Vec<(String, Option<i64>)>) -> Result<usize, StoreError> {
        if keys.is_empty() {
            return Ok(0);
        }
        self.write_history(|g| {
            let mut added = 0;
            for (k, at) in keys {
                if g.watched_episodes.insert(k.clone()) {
                    if let Some(ts) = at {
                        g.watched_episode_dates.insert(k, ts);
                    }
                    added += 1;
                }
            }
            (added, added > 0)
        })
    }

    fn fill_watched_show_episodes(
        &self,
        show_imdb_id: &str,
        aired: &[(u32, u32)],
    ) -> Result<usize, StoreError> {
        self.write_history(|g| {
            if !g
                .watched
                .get(show_imdb_id.trim())
                .is_some_and(|m| m.kind == MediaKind::Show)
            {
                return (0, false);
            }
            let ts = now_unix();
            let mut added = 0;
            for &(s, e) in aired {
                let key = episode_watched_key(show_imdb_id, s, e);
                if g.watched_episodes.insert(key.clone()) {
                    g.note_change(HISTORY, &key, true);
                    g.watched_episode_dates.insert(key, ts);
                    added += 1;
                }
            }
            (added, added > 0)
        })
    }

    fn sync_show_watched(
        &self,
        mut show: StoredMedia,
        aired: &[(u32, u32)],
    ) -> Result<Option<bool>, StoreError> {
        self.write_history(|g| {
            if aired.is_empty() {
                return (None, false);
            }
            let id = show.imdb_id.trim().to_owned();
            let all_watched = aired
                .iter()
                .all(|&(s, e)| g.watched_episodes.contains(&episode_watched_key(&id, s, e)));
            let marked = g.watched.contains_key(&id);
            match (all_watched, marked) {
                (true, false) => {
                    show.kind = MediaKind::Show;
                    show.imdb_id.clone_from(&id);
                    show.added_at = now_unix();
                    g.note_change(HISTORY, &id, true);
                    g.watched.insert(id, show);
                    (Some(true), true)
                }
                (false, true) => {
                    // The user took back an episode, which is noted, not the show.
                    g.forget_added(HISTORY, std::slice::from_ref(&id));
                    g.watched.remove(&id);
                    (Some(false), true)
                }
                _ => (None, false),
            }
        })
    }

    fn get_progress(&self, key: &str) -> Option<WatchProgress> {
        self.state
            .read()
            .ok()
            .and_then(|g| g.progress.get(key).cloned())
    }

    fn save_progress(&self, mut progress: WatchProgress) -> Result<(), StoreError> {
        let completed_changed = self.write_and_persist(|g| {
            if progress.updated_at == 0 {
                progress.updated_at = now_unix();
            }
            if progress.is_completed() {
                let scope = progress.media_scope_prefix();
                let scoped_prefix = format!("{scope}#");
                let before = g.progress.len();
                g.progress.retain(|k, _| {
                    k != &progress.key && k != &scope && !k.starts_with(&scoped_prefix)
                });
                // The player saves every few seconds until it closes: once the title is
                // marked watched and its resume points are gone, later saves change nothing
                // (and must not re-stamp the watch date), so they skip the disk.
                let removed = g.progress.len() != before;
                let changed = if progress.media.kind == MediaKind::Movie {
                    if removed || !g.watched.contains_key(&progress.media.imdb_id) {
                        let mut m = progress.media;
                        m.added_at = progress.updated_at;
                        let id = m.imdb_id.clone();
                        if g.watched.insert(id.clone(), m).is_none() {
                            g.note_change(HISTORY, &id, true);
                        }
                        true
                    } else {
                        false
                    }
                } else if let (Some(s), Some(e)) = (progress.season, progress.episode) {
                    let ep_key = episode_watched_key(&progress.media.imdb_id, s, e);
                    let newly = g.watched_episodes.insert(ep_key.clone());
                    if newly {
                        g.note_change(HISTORY, &ep_key, true);
                    }
                    if newly || removed {
                        g.watched_episode_dates.insert(ep_key, progress.updated_at);
                    }
                    newly || removed
                } else {
                    removed
                };
                (changed, changed)
            } else if progress.position_secs >= MIN_RESUME_SECS {
                // Remove any legacy non-torrent-scoped key for this same title/episode
                // once a specific torrent progress is saved.
                let legacy_removed = progress.info_hash.is_some()
                    && g.progress.remove(&progress.media_scope_prefix()).is_some();
                // A paused player re-saves the same position: nothing to write.
                let old_bucket = g.progress.get(&progress.key).map(|old| {
                    old.position_secs
                        .saturating_mul(10)
                        .checked_div(old.duration_secs)
                        .unwrap_or(0)
                });
                let new_bucket = progress
                    .position_secs
                    .saturating_mul(10)
                    .checked_div(progress.duration_secs)
                    .unwrap_or(0);
                let unchanged = !legacy_removed
                    && g.progress.get(&progress.key).is_some_and(|old| {
                        let mut same = progress.clone();
                        same.updated_at = old.updated_at;
                        *old == same
                    });
                if unchanged {
                    return (false, false);
                }
                let rev_changed = old_bucket != Some(new_bucket);
                g.progress.insert(progress.key.clone(), progress);
                (rev_changed, true)
            } else {
                // Under MIN_RESUME_SECS and not completed: nothing changed, skip disk I/O.
                (false, false)
            }
        })?;
        if completed_changed {
            self.history_revision.fetch_add(1, Ordering::AcqRel);
        }
        Ok(())
    }

    fn clear_progress(&self, key: &str) -> Result<(), StoreError> {
        self.write_history(|g| {
            let removed = g.progress.remove(key).is_some();
            ((), removed)
        })
    }

    fn list_continue_watching(&self) -> Vec<WatchProgress> {
        let Ok(g) = self.state.read() else {
            return Vec::new();
        };
        let mut items: Vec<_> = g
            .progress
            .values()
            .filter(|p| !p.is_completed() && p.position_secs >= MIN_RESUME_SECS)
            .cloned()
            .collect();
        items.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
        items
    }

    fn list_all_progress(&self) -> Vec<WatchProgress> {
        let Ok(g) = self.state.read() else {
            return Vec::new();
        };
        let mut items: Vec<_> = g.progress.values().cloned().collect();
        items.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
        items
    }

    fn list_watched_episode_dates(&self) -> BTreeMap<String, i64> {
        let Ok(g) = self.state.read() else {
            return BTreeMap::new();
        };
        g.watched_episode_dates.clone()
    }

    fn list_play_counts(&self) -> BTreeMap<String, u16> {
        let Ok(g) = self.state.read() else {
            return BTreeMap::new();
        };
        g.play_counts.clone()
    }

    fn record_playback_completion(
        &self,
        scope_key: &str,
        session_key: &str,
        watched_secs: u64,
        duration_secs: u64,
    ) -> Result<bool, StoreError> {
        let scope = scope_key.trim();
        let session = session_key.trim();
        if scope.is_empty()
            || scope.len() > 64
            || !scope.starts_with("tt")
            || session.is_empty()
            || session.len() > 128
            || duration_secs < MIN_COMPLETION_DURATION_SECS
        {
            return Ok(false);
        }
        let credible = watched_secs.saturating_mul(100)
            >= duration_secs.saturating_mul(MIN_REPLAY_WATCHED_PCT);
        let _io = self.io_lock.lock().map_err(|_| StoreError::Lock)?;
        let mut sessions = self.play_sessions.lock().map_err(|_| StoreError::Lock)?;
        let previous = sessions
            .iter_mut()
            .find(|s| s.scope == scope && s.key == session);
        if previous.as_ref().is_some_and(|s| s.committed) {
            return Ok(false);
        }
        let mut next = self.state.read().map_err(|_| StoreError::Lock)?.clone();
        let already_watched = if scope.contains(':') {
            next.watched_episodes.contains(scope)
        } else {
            next.watched
                .get(scope)
                .is_some_and(|m| m.kind == MediaKind::Movie)
        };
        let attempt = if let Some(previous) = previous {
            previous
        } else {
            if sessions.len() >= MAX_PLAY_SESSIONS {
                sessions.pop_front();
            }
            sessions.push_back(PlaySession {
                scope: scope.to_owned(),
                key: session.to_owned(),
                previously_watched: already_watched,
                committed: false,
            });
            sessions.back_mut().ok_or(StoreError::Lock)?
        };
        if !credible {
            return Ok(false);
        }
        let current = next.play_counts.get(scope).copied().unwrap_or(0);
        let baseline = if attempt.previously_watched && already_watched {
            current.max(1)
        } else {
            current
        };
        let updated = baseline.saturating_add(1).min(MAX_PLAY_COUNT);
        let can_store =
            next.play_counts.contains_key(scope) || next.play_counts.len() < MAX_PLAY_COUNT_ENTRIES;
        if can_store && updated > current {
            next.play_counts.insert(scope.to_owned(), updated);
            self.persist_bytes(&addons::file_bytes(&mut next)?)?;
            *self.state.write().map_err(|_| StoreError::Lock)? = next;
            self.history_revision.fetch_add(1, Ordering::AcqRel);
        }
        attempt.committed = true;
        Ok(can_store && updated > current)
    }

    fn merge_play_counts(&self, counts: &[(String, u16)]) -> Result<usize, StoreError> {
        if counts.is_empty() {
            return Ok(0);
        }
        self.write_history(|g| {
            let mut changed = 0;
            for (raw_key, raw_plays) in counts {
                let key = raw_key.trim();
                let plays = (*raw_plays).min(MAX_PLAY_COUNT);
                if plays == 0 || key.is_empty() || key.len() > 64 || !key.starts_with("tt") {
                    continue;
                }
                let is_watched = if key.contains(':') {
                    g.watched_episodes.contains(key)
                } else {
                    g.watched
                        .get(key)
                        .is_some_and(|m| m.kind == MediaKind::Movie)
                };
                if !is_watched {
                    continue;
                }
                let existing = g.play_counts.get(key).copied().unwrap_or(0);
                if plays > existing
                    && (existing > 0 || g.play_counts.len() < MAX_PLAY_COUNT_ENTRIES)
                {
                    g.play_counts.insert(key.to_owned(), plays);
                    changed += 1;
                }
            }
            (changed, changed > 0)
        })
    }

    fn redate_watched_episodes(&self, dates: &[(String, i64)]) -> Result<usize, StoreError> {
        if dates.is_empty() {
            return Ok(0);
        }
        self.write_history(|g| {
            let mut changed = 0;
            for (key, at) in dates {
                if g.watched_episodes.contains(key) && g.watched_episode_dates.get(key) != Some(at)
                {
                    g.watched_episode_dates.insert(key.clone(), *at);
                    changed += 1;
                }
            }
            (changed, changed > 0)
        })
    }

    fn history_revision(&self) -> u64 {
        self.history_revision.load(Ordering::Acquire)
    }

    fn has_recommendation_history(&self) -> bool {
        let Ok(g) = self.state.read() else {
            return false;
        };
        !g.favorites.is_empty()
            || !g.watched.is_empty()
            || g.progress.values().any(|p| p.fraction() >= 0.10)
            || g.watched_episodes
                .iter()
                .any(|k| parse_episode_watched_key(k).is_some())
    }

    fn remove_favorites(&self, imdb_ids: &[String]) -> Result<usize, StoreError> {
        if imdb_ids.is_empty() {
            return Ok(0);
        }
        self.write_history(|g| {
            let n = remove_ids(&mut g.favorites, imdb_ids);
            g.forget_added(WATCHLIST, imdb_ids);
            (n, n > 0)
        })
    }

    fn remove_watched(&self, imdb_ids: &[String]) -> Result<usize, StoreError> {
        if imdb_ids.is_empty() {
            return Ok(0);
        }
        self.write_history(|g| {
            let n = remove_ids(&mut g.watched, imdb_ids);
            for id in imdb_ids {
                g.play_counts.remove(id);
            }
            g.forget_added(HISTORY, imdb_ids);
            (n, n > 0)
        })
    }

    fn remove_watched_episodes(&self, keys: &[String]) -> Result<usize, StoreError> {
        if keys.is_empty() {
            return Ok(0);
        }
        self.write_history(|g| {
            let mut n = 0;
            for k in keys {
                if g.watched_episodes.remove(k) {
                    g.watched_episode_dates.remove(k);
                    g.play_counts.remove(k);
                    n += 1;
                }
            }
            g.forget_added(HISTORY, keys);
            (n, n > 0)
        })
    }

    fn set_releases(&self, news: &[ReleaseNews]) -> Result<usize, StoreError> {
        if news.is_empty() {
            return Ok(0);
        }
        self.write_and_persist(|g| {
            let (mut changed, mut touched) = (0, false);
            for new in news {
                let id = &new.imdb_id;
                let saved = [g.favorites.get_mut(id), g.watched.get_mut(id)];
                let playing = g.progress.values_mut().map(|p| &mut p.media);
                let playing = playing.filter(|m| m.imdb_id == *id);
                for m in saved.into_iter().flatten().chain(playing) {
                    let (release, year) =
                        Release::updated((m.release, m.year), (new.release, new.year));
                    // Without a day in the news, the one it had stays what it was.
                    let from = match new.release.day(new.year) {
                        Some(_) => new.from,
                        None if release == m.release => m.release_from,
                        None => ReleaseSource::Unknown,
                    };
                    let old = (m.release, m.year, m.release_from);
                    if old != (release, year, from) {
                        (m.release, m.year, m.release_from) = (release, year, from);
                        let list = |from| matches!(from, ReleaseSource::List(_));
                        let again = (old.0, old.1) == (release, year) && list(old.2) && list(from);
                        changed += usize::from(!again);
                        touched = true;
                    }
                }
            }
            (changed, touched)
        })
    }

    fn last_release_check(&self) -> Option<String> {
        self.state.read().ok()?.last_release_check.clone()
    }

    fn set_last_release_check(&self, imdb_id: &str) -> Result<(), StoreError> {
        self.write_and_persist(|g| {
            let new = g.last_release_check.as_deref() != Some(imdb_id);
            g.last_release_check = Some(imdb_id.to_owned());
            ((), new)
        })
    }

    fn redate_favorites(&self, dates: &[(String, i64)]) -> Result<usize, StoreError> {
        if dates.is_empty() {
            return Ok(0);
        }
        self.write_history(|g| {
            let n = redate(&mut g.favorites, dates);
            (n, n > 0)
        })
    }

    fn redate_watched(&self, dates: &[(String, i64)]) -> Result<usize, StoreError> {
        if dates.is_empty() {
            return Ok(0);
        }
        self.write_history(|g| {
            let n = redate(&mut g.watched, dates);
            (n, n > 0)
        })
    }

    fn synced_sets(&self) -> Option<SyncedSets> {
        self.state.read().ok()?.synced_sets.clone()
    }

    fn update_synced_sets(
        &self,
        update: &mut dyn FnMut(Option<SyncedSets>) -> Option<SyncedSets>,
    ) -> Result<(), StoreError> {
        self.write_and_persist(|g| {
            let sets = update(g.synced_sets.clone());
            if g.synced_sets == sets {
                return ((), false);
            }
            g.synced_sets = sets;
            ((), true)
        })
    }
}

/// Returns `false` for dangerous wipe targets (filesystem roots, user home dirs,
/// or OS system directories) so Clear Cache can never delete critical user data.
pub fn is_safe_cache_dir(dir: &Path) -> bool {
    let resolved = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if resolved.parent().is_none() {
        return false;
    }
    let norm = |p: &Path| -> String {
        let s = p.to_string_lossy();
        let trimmed = s.strip_prefix(r"\\?\").unwrap_or(&s);
        let stripped = trimmed.trim_end_matches(['/', '\\']);
        if cfg!(windows) {
            stripped.to_ascii_lowercase()
        } else {
            stripped.to_owned()
        }
    };
    let target = norm(&resolved);
    if target.is_empty() {
        return false;
    }
    for env_key in [
        "HOME",
        "USERPROFILE",
        "WINDIR",
        "SystemRoot",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
    ] {
        if let Some(val) = std::env::var_os(env_key) {
            let env_path = PathBuf::from(val);
            let env_resolved = std::fs::canonicalize(&env_path).unwrap_or(env_path);
            if norm(&env_resolved) == target {
                return false;
            }
        }
    }
    #[cfg(unix)]
    {
        if matches!(
            target.as_str(),
            "/" | "/home"
                | "/Users"
                | "/etc"
                | "/usr"
                | "/var"
                | "/bin"
                | "/System"
                | "/Applications"
        ) {
            return false;
        }
    }
    true
}

/// Computes total disk usage in bytes under `dir` (returns `0` if absent).
/// Never follows symlinks to prevent directory-escape walks or symlink cycles.
pub fn dir_size_bytes(dir: &Path) -> u64 {
    if !dir.exists() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            total = total.saturating_add(dir_size_bytes(&entry.path()));
        } else if let Ok(meta) = entry.metadata() {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

/// Removes all files and subdirectories inside `dir` (keeping `dir` itself)
/// without walking the directory tree to compute sizes or following symlinks.
pub fn remove_dir_contents(dir: &Path) -> Result<(), StoreError> {
    remove_dir_contents_except(dir, &[])
}

/// Like [`remove_dir_contents`], but leaves the entries named in `keep` (direct
/// children of `dir`, e.g. the torrent engine's saved session folder).
pub fn remove_dir_contents_except(dir: &Path, keep: &[&str]) -> Result<(), StoreError> {
    if !dir.exists() {
        return Ok(());
    }
    if !is_safe_cache_dir(dir) {
        return Err(StoreError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("refusing to wipe unsafe cache directory: {}", dir.display()),
        )));
    }
    let mut first_err: Option<std::io::Error> = None;
    for entry in std::fs::read_dir(dir)? {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                first_err.get_or_insert(e);
                continue;
            }
        };
        if keep
            .iter()
            .any(|k| entry.file_name() == std::ffi::OsStr::new(k))
        {
            continue;
        }
        let path = entry.path();
        let res = match entry.file_type() {
            Ok(ft) if ft.is_symlink() => {
                // Remove only the link itself; never recurse into symlink/junction targets.
                std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir(&path))
            }
            Ok(ft) if ft.is_dir() => std::fs::remove_dir_all(&path),
            Ok(_) => std::fs::remove_file(&path),
            Err(e) => Err(e),
        };
        if let Err(e) = res {
            first_err.get_or_insert(e);
        }
    }
    if let Some(err) = first_err {
        return Err(err.into());
    }
    Ok(())
}

/// Removes all files and subdirectories inside `dir` (keeping `dir` itself),
/// returning the number of bytes actually freed. Attempts every entry even if
/// one file is locked, returning the first I/O error only if anything remains stuck.
pub fn clear_dir_contents(dir: &Path) -> Result<u64, StoreError> {
    if !dir.exists() {
        return Ok(0);
    }
    let before = dir_size_bytes(dir);
    remove_dir_contents(dir)?;
    let after = dir_size_bytes(dir);
    Ok(before.saturating_sub(after))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let unique = format!(
            "phoenix-store-test-{}-{}-{}",
            name,
            std::process::id(),
            now_unix()
        );
        std::env::temp_dir().join(unique)
    }

    fn sample_movie(id: &str) -> StoredMedia {
        StoredMedia {
            imdb_id: id.into(),
            kind: MediaKind::Movie,
            title: "The Dark Knight".into(),
            year: Some(2008),
            num_seasons: 0,
            rating: Some(8.5),
            poster: None,
            fanart: None,
            added_at: 100,
            release: Release::default(),
            release_from: ReleaseSource::default(),
        }
    }

    #[test]
    fn a_file_that_is_no_text_is_backed_up_too_and_does_not_stop_the_app() {
        let dir = temp_path("no-text");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        // Cut off in the middle of a letter, and other bytes that are no text.
        for damaged in [
            &b"{\"watched\":{\"tt1\":{\"title\":\"Am\xc3"[..],
            b"\xff\xfe\x00\x81",
        ] {
            std::fs::write(&path, damaged).unwrap();
            let store = JsonFileStore::open(&path).unwrap();
            assert!(store.list_watched().is_empty());
            let kept = std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .find(|p| p.to_string_lossy().contains(".corrupt-"))
                .unwrap();
            assert_eq!(std::fs::read(&kept).unwrap(), damaged);
            std::fs::remove_file(kept).unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_store_is_backed_up_before_reset() {
        let dir = temp_path("corrupt");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        let original = b"{\"favorites\": {\"tt1\": {\"imdb_id\": \"tt1\"  TRUNCATED";
        std::fs::write(&path, original).unwrap();

        let store = JsonFileStore::open(&path).unwrap();
        assert!(store.list_favorites().is_empty());
        // The next save replaces the corrupt file; the backup must still hold the old bytes.
        store.toggle_favorite(sample_movie("tt9")).unwrap();

        let backups: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("state.corrupt-"))
            })
            .collect();
        assert_eq!(backups.len(), 1, "expected one corrupt backup");
        assert_eq!(std::fs::read(&backups[0]).unwrap(), original);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pick_days_are_local_idempotent_bounded_and_expire_individually() {
        let file = temp_path("exposure").join("state.json");
        let store = JsonFileStore::open(&file).unwrap();
        let ids = ["tt1".into()];
        store.record_picks(100, &ids, &[]).unwrap();
        store.record_picks(100, &ids, &ids).unwrap();
        store.record_picks(101, &ids, &[]).unwrap();
        let store = JsonFileStore::open(&file).unwrap();
        assert_eq!(store.pick_activity(101), [("tt1".into(), 2, 1)]);
        assert_eq!(store.pick_activity(114), [("tt1".into(), 1, 0)]);
        assert!(store.pick_activity(115).is_empty());
        assert!(!store.has_recommendation_history());
        for day in 115..125 {
            let batch: Vec<_> = (0..60).map(|i| format!("tt{day}{i}")).collect();
            store.record_picks(day, &batch, &[]).unwrap();
        }
        assert_eq!(store.pick_activity(124).len(), 512);
        store.set_recommendation_hidden("tt1", true).unwrap();
        store.clear_pick_activity().unwrap();
        assert!(store.pick_activity(124).is_empty());
        assert_eq!(store.hidden_recommendations(), ids);
    }

    #[test]
    fn new_episodes_hidden_round_trips_and_is_independent() {
        let file = temp_path("new-episodes-hidden").join("state.json");
        let store = JsonFileStore::open(&file).unwrap();
        store.set_new_episodes_hidden("tt0000001", true).unwrap();
        assert_eq!(store.new_episodes_hidden(), ["tt0000001"]);
        assert!(store.hidden_recommendations().is_empty());
        let reopened = JsonFileStore::open(&file).unwrap();
        assert_eq!(reopened.new_episodes_hidden(), ["tt0000001"]);
        reopened
            .set_new_episodes_hidden("tt0000001", false)
            .unwrap();
        assert!(reopened.new_episodes_hidden().is_empty());
        assert!(
            JsonFileStore::open(&file)
                .unwrap()
                .new_episodes_hidden()
                .is_empty()
        );
    }

    #[test]
    fn local_feedback_is_reversible_and_independent_of_sync() {
        let file = temp_path("feedback").join("state.json");
        let store = JsonFileStore::open(&file).unwrap();
        store.toggle_favorite(sample_movie("tt1")).unwrap();
        store.set_recommendation_hidden("tt1", true).unwrap();
        let store = JsonFileStore::open(&file).unwrap();
        assert_eq!(store.hidden_recommendations(), ["tt1"]);
        assert_eq!(store.list_favorites().len(), 1);
        assert!(store.list_watched().is_empty());
        store.set_recommendation_hidden("tt1", false).unwrap();
        assert!(
            JsonFileStore::open(&file)
                .unwrap()
                .hidden_recommendations()
                .is_empty()
        );
    }

    #[test]
    fn add_favorites_and_watched_only_insert_missing() {
        let dir = temp_path("imports");
        let store = JsonFileStore::open(dir.join("state.json")).unwrap();
        let mut existing = sample_movie("tt0000001");
        existing.added_at = 42;
        store.toggle_favorite(existing.clone()).unwrap();
        let added = store
            .add_favorites(vec![sample_movie("tt0000001"), sample_movie("tt0000002")])
            .unwrap();
        assert_eq!(added, 1);
        let favs = store.list_favorites();
        assert_eq!(favs.len(), 2);
        // The pre-existing entry keeps its original timestamp.
        assert!(
            favs.iter()
                .any(|m| m.imdb_id == "tt0000001" && m.added_at == 42)
        );
        assert_eq!(
            store.add_watched(vec![sample_movie("tt0000003")]).unwrap(),
            1
        );
        assert_eq!(
            store.add_watched(vec![sample_movie("tt0000003")]).unwrap(),
            0
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn older_settings_leave_dialogue_boost_off() {
        let settings: StoredSettings =
            serde_json::from_str(r#"{"audio_passthrough":true}"#).unwrap();
        assert!(settings.audio_passthrough);
        assert_eq!(settings.dialogue_boost, 0);
    }

    #[test]
    fn legacy_series_languages_and_off_still_load() {
        let data: StoreData =
            serde_json::from_str(r#"{"series_tracks":{"show":{"audio":"deu","subtitles":"off"}}}"#)
                .unwrap();
        assert_eq!(
            data.series_tracks["show"],
            SeriesTracks {
                audio: Some(SeriesTrack::Language("deu".into())),
                subtitles: Some(SeriesTrack::Language("off".into())),
            }
        );
    }

    #[test]
    fn series_tracks_merge_and_survive_reopen() {
        let file = temp_path("tracks").join("state.json");
        let store = JsonFileStore::open(&file).unwrap();
        let audio = Some(SeriesTrack::Embedded {
            language: None,
            title: None,
            number: 2,
        });
        let subtitles = Some(SeriesTrack::Embedded {
            language: None,
            title: Some("Full".into()),
            number: 3,
        });
        store
            .remember_tracks(
                "show",
                SeriesTracks {
                    audio: audio.clone(),
                    subtitles: None,
                },
            )
            .unwrap();
        store
            .remember_tracks(
                "show",
                SeriesTracks {
                    audio: None,
                    subtitles: subtitles.clone(),
                },
            )
            .unwrap();
        let reopened = JsonFileStore::open(&file).unwrap();
        assert_eq!(
            reopened.series_tracks("show"),
            SeriesTracks { audio, subtitles }
        );
        assert_eq!(reopened.series_tracks("other"), SeriesTracks::default());
    }

    #[test]
    fn settings_and_favorites_persist_across_reopen() {
        let dir = temp_path("persist");
        let file = dir.join("state.json");

        {
            let store = JsonFileStore::open(&file).unwrap();
            let s = StoredSettings {
                default_quality_height: 2160,
                start_fullscreen: true,
                download_next_episode: false,
                keep_cache_after_playback: true,
                language: "Spanish".into(),
                download_limit_kbps: 5120,
                upload_limit_kbps: 512,
                seeding_enabled: false,
                share_downloads: true,
                custom_cache_dir: Some("D:\\Temp\\PhoenixCache".into()),
                software_video_rendering: Some(true),
                default_subtitle_language: Some("en".into()),
                subtitle_scale_pct: 125,
                subtitle_color: "#F5D76E".into(),
                subtitle_background: "box".into(),
                audio_passthrough: true,
                dialogue_boost: 2,
                window_x: Some(120),
                window_y: Some(80),
                window_width: Some(1440),
                window_height: Some(900),
                window_maximized: true,
                stream_addons: vec!["https://stream.example.test".into()],
                subtitle_addons: vec!["https://subs.example.test".into()],
                custom_catalog_addon: Some("https://catalog.example.test".into()),
                metadata_source: MetadataSource::Cinemeta,
                kill_switch_interface: Some("wg0".into()),
                ui_language: Some("de".into()),
                check_for_updates: false,
            };
            store.save_settings(s.clone()).unwrap();
            assert!(store.toggle_favorite(sample_movie("tt0468569")).unwrap());
            assert_eq!(store.list_favorites().len(), 1);
        }

        let reopened = JsonFileStore::open(&file).unwrap();
        let loaded = reopened.load_settings();
        assert_eq!(loaded.default_quality_height, 2160);
        assert!(loaded.start_fullscreen);
        assert_eq!(loaded.software_video_rendering, Some(true));
        assert_eq!(loaded.default_subtitle_language.as_deref(), Some("en"));
        assert_eq!(loaded.subtitle_scale_pct, 125);
        assert_eq!(loaded.stream_addons, vec!["https://stream.example.test"]);
        assert_eq!(loaded.subtitle_addons, vec!["https://subs.example.test"]);
        assert_eq!(
            loaded.custom_catalog_addon.as_deref(),
            Some("https://catalog.example.test")
        );
        assert_eq!(loaded.metadata_source, MetadataSource::Cinemeta);
        assert_eq!(loaded.kill_switch_interface.as_deref(), Some("wg0"));
        assert_eq!(loaded.ui_language.as_deref(), Some("de"));
        assert!(!loaded.check_for_updates);
        assert_eq!(loaded.subtitle_color, "#F5D76E");
        assert_eq!(loaded.subtitle_background, "box");
        assert!(loaded.audio_passthrough);
        assert_eq!(loaded.dialogue_boost, 2);
        assert!(loaded.share_downloads);
        assert_eq!(loaded.window_width, Some(1440));
        assert!(loaded.window_maximized);
        assert_eq!(loaded.language, "Spanish");
        assert_eq!(reopened.list_favorites().len(), 1);
        assert!(!reopened.toggle_favorite(sample_movie("tt0468569")).unwrap());
        assert!(reopened.list_favorites().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn progress_completes_at_90_percent_and_marks_movie_watched() {
        let dir = temp_path("progress");
        let file = dir.join("state.json");
        let store = JsonFileStore::open(&file).unwrap();

        let hash_a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let hash_b = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

        // Torrent #1 and Torrent #2 maintain independent resume timestamps.
        store
            .save_progress(WatchProgress {
                key: format!("tt0468569#{hash_a}"),
                media: sample_movie("tt0468569"),
                season: None,
                episode: None,
                info_hash: Some(hash_a.into()),
                magnet: Some(format!("magnet:?xt=urn:btih:{hash_a}")),
                file_index: Some(0),
                source_label: Some("1080p · 3.2 GB".into()),
                position_secs: 1800,
                duration_secs: 9000,
                updated_at: 200,
            })
            .unwrap();
        store
            .save_progress(WatchProgress {
                key: format!("tt0468569#{hash_b}"),
                media: sample_movie("tt0468569"),
                season: None,
                episode: None,
                info_hash: Some(hash_b.into()),
                magnet: Some(format!("magnet:?xt=urn:btih:{hash_b}")),
                file_index: None,
                source_label: Some("2160p · 18.0 GB".into()),
                position_secs: 600,
                duration_secs: 9000,
                updated_at: 250,
            })
            .unwrap();
        assert_eq!(store.list_continue_watching().len(), 2);
        assert_eq!(
            store
                .get_progress(&format!("tt0468569#{hash_a}"))
                .unwrap()
                .position_secs,
            1800
        );
        assert_eq!(
            store
                .get_progress(&format!("tt0468569#{hash_b}"))
                .unwrap()
                .position_secs,
            600
        );
        assert!(store.list_watched().is_empty());

        // Reaching 92% on Torrent #1 clears all torrents of that movie and marks watched.
        store
            .save_progress(WatchProgress {
                key: format!("tt0468569#{hash_a}"),
                media: sample_movie("tt0468569"),
                season: None,
                episode: None,
                info_hash: Some(hash_a.into()),
                magnet: Some(format!("magnet:?xt=urn:btih:{hash_a}")),
                file_index: Some(0),
                source_label: Some("1080p · 3.2 GB".into()),
                position_secs: 8300,
                duration_secs: 9000,
                updated_at: 300,
            })
            .unwrap();
        assert!(store.list_continue_watching().is_empty());
        assert_eq!(store.list_watched().len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dir_size_and_clear_work() {
        let dir = temp_path("cache");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.bin"), vec![1u8; 1024]).unwrap();
        std::fs::write(dir.join("sub/b.bin"), vec![2u8; 2048]).unwrap();

        assert_eq!(dir_size_bytes(&dir), 3072);
        let freed = clear_dir_contents(&dir).unwrap();
        assert_eq!(freed, 3072);
        assert_eq!(dir_size_bytes(&dir), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn show_mark_follows_its_episodes_both_ways() {
        let dir = temp_path("show-sync");
        let store = JsonFileStore::open(dir.join("state.json")).unwrap();
        let mut show = sample_movie("tt0000007");
        show.kind = MediaKind::Show;
        let aired = [(1, 1), (1, 2), (2, 1)];

        // Filling does nothing while the show isn't marked watched.
        assert_eq!(
            store
                .fill_watched_show_episodes("tt0000007", &aired)
                .unwrap(),
            0
        );
        assert!(store.list_watched_episodes(Some("tt0000007")).is_empty());

        // Marked watched: every aired episode follows.
        assert!(store.toggle_watched(show.clone()).unwrap());
        store
            .set_episodes_watched("tt0000007", &[(1, 1)], true)
            .unwrap();
        assert_eq!(
            store
                .fill_watched_show_episodes("tt0000007", &aired)
                .unwrap(),
            2
        );
        assert_eq!(store.list_watched_episodes(Some("tt0000007")).len(), 3);
        assert_eq!(store.sync_show_watched(show.clone(), &aired).unwrap(), None);

        // One episode un-marked: the show loses its mark, the others stay.
        store.toggle_episode_watched("tt0000007", 2, 1).unwrap();
        assert_eq!(
            store.sync_show_watched(show.clone(), &aired).unwrap(),
            Some(false)
        );
        assert!(store.list_watched().is_empty());
        assert_eq!(store.list_watched_episodes(Some("tt0000007")).len(), 2);

        // Watched again to the last aired episode: the show is marked again.
        store.toggle_episode_watched("tt0000007", 2, 1).unwrap();
        let mut bare = show.clone();
        bare.added_at = 0;
        assert_eq!(store.sync_show_watched(bare, &aired).unwrap(), Some(true));
        let watched = store.list_watched();
        assert_eq!(watched.len(), 1);
        assert_eq!(watched[0].kind, MediaKind::Show);
        assert!(watched[0].added_at > 0);

        // No episode list: nothing to compare with, nothing changes.
        assert_eq!(store.sync_show_watched(show, &[]).unwrap(), None);
        assert_eq!(store.list_watched().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_button_does_what_it_says_whatever_a_sync_did_before() {
        let dir = temp_path("set-not-flip");
        let store = JsonFileStore::open(dir.join("state.json")).unwrap();
        store.set_synced_sets(Some(SyncedSets::default())).unwrap();
        let film = sample_movie("tt1");
        let mut show = sample_movie("tt2");
        show.kind = MediaKind::Show;
        let noted = || store.synced_sets().unwrap().changed.len();

        // A sync has just brought them; the screen still shows them unmarked.
        let brought = |mut m: StoredMedia| {
            m.added_at = 700;
            vec![m]
        };
        store.add_favorites(brought(film.clone())).unwrap();
        store.add_watched(brought(film.clone())).unwrap();
        store.add_watched(brought(show.clone())).unwrap();
        assert!(!store.set_favorite(film.clone(), true).unwrap());
        assert!(!store.set_watched(film.clone(), true).unwrap());
        assert!(!store.set_watched(show.clone(), true).unwrap());
        assert_eq!(store.list_favorites()[0].added_at, 700);
        assert_eq!(store.list_watched().len(), 2);
        assert!(store.list_watched().iter().all(|m| m.added_at == 700));
        assert_eq!(noted(), 0, "no change by the user");

        assert!(store.set_favorite(film.clone(), false).unwrap());
        assert!(!store.set_favorite(film.clone(), false).unwrap());
        assert!(store.set_watched(film.clone(), false).unwrap());
        assert!(!store.set_watched(film, false).unwrap());
        assert_eq!(noted(), 2);

        // The mark of the show went with one episode; the others go now.
        store
            .set_episodes_watched("tt2", &[(1, 1), (1, 2)], true)
            .unwrap();
        store.remove_watched(&["tt2".into()]).unwrap();
        store.set_episodes_watched("tt2", &[(1, 1)], true).unwrap();
        assert!(store.set_watched(show.clone(), false).unwrap());
        assert!(store.list_watched_episodes(Some("tt2")).is_empty());
        assert!(!store.set_watched(show, false).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unmarking_a_watched_show_unmarks_its_episodes_only() {
        let dir = temp_path("unwatch-show");
        let store = JsonFileStore::open(dir.join("state.json")).unwrap();
        let mut show = sample_movie("tt7631058");
        show.kind = MediaKind::Show;
        store
            .set_episodes_watched("tt7631058", &[(1, 1), (1, 2)], true)
            .unwrap();
        // Another show whose id starts the same way keeps its episodes.
        store
            .set_episodes_watched("tt76310580", &[(1, 1)], true)
            .unwrap();
        assert!(store.toggle_watched(show.clone()).unwrap());
        assert_eq!(store.list_watched_episodes(Some("tt7631058")).len(), 2);
        assert!(!store.toggle_watched(show).unwrap());
        assert!(store.list_watched_episodes(Some("tt7631058")).is_empty());
        assert!(
            !store
                .list_watched_episode_dates()
                .keys()
                .any(|k| k.starts_with("tt7631058:"))
        );
        assert_eq!(store.list_watched_episodes(Some("tt76310580")).len(), 1);

        // Un-marking a movie touches no episodes.
        store.set_episodes_watched("tt1", &[(1, 1)], true).unwrap();
        let movie = sample_movie("tt1");
        assert!(store.toggle_watched(movie.clone()).unwrap());
        assert!(!store.toggle_watched(movie).unwrap());
        assert_eq!(store.list_watched_episodes(Some("tt1")).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watched_episodes_toggle_bulk_import_and_complete_at_90_percent() {
        let dir = temp_path("watched-eps");
        let file = dir.join("state.json");
        {
            let store = JsonFileStore::open(&file).unwrap();
            assert!(store.toggle_episode_watched("tt7631058", 1, 1).unwrap());
            assert_eq!(
                store.list_watched_episodes(Some("tt7631058")),
                vec!["tt7631058:S01E01"]
            );
            assert!(!store.toggle_episode_watched("tt7631058", 1, 1).unwrap());
            assert!(store.list_watched_episodes(Some("tt7631058")).is_empty());

            store
                .set_episodes_watched("tt7631058", &[(1, 1), (1, 2), (1, 3)], true)
                .unwrap();
            assert_eq!(store.list_watched_episodes(Some("tt7631058")).len(), 3);
            assert_eq!(
                store
                    .add_watched_episodes(vec![
                        "tt7631058:S01E02".into(),
                        "tt7631058:S02E01".into()
                    ])
                    .unwrap(),
                1
            );

            // Episode completion at >= 90% auto-marks that episode watched.
            let mut show = sample_movie("tt7631058");
            show.kind = MediaKind::Show;
            store
                .save_progress(WatchProgress {
                    key: "tt7631058:S02E02#abc".into(),
                    media: show,
                    season: Some(2),
                    episode: Some(2),
                    info_hash: Some("abc".into()),
                    magnet: None,
                    file_index: None,
                    source_label: None,
                    position_secs: 2800,
                    duration_secs: 3000,
                    updated_at: 500,
                })
                .unwrap();
        }

        let reopened = JsonFileStore::open(&file).unwrap();
        let all = reopened.list_watched_episodes(Some("tt7631058"));
        assert!(all.contains(&"tt7631058:S02E02".to_owned()));
        assert_eq!(
            parse_episode_watched_key("tt7631058:S02E02"),
            Some(("tt7631058".into(), 2, 2))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn episode_import_preserves_unknown_and_historical_dates()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_path("dates-import");
        let path = dir.join("state.json");
        let store = JsonFileStore::open(&path)?;
        store.import_episodes(vec![
            ("tt1:S01E01".into(), Some(1234)),
            ("tt1:S01E02".into(), None),
        ])?;
        let reopened = JsonFileStore::open(path)?;
        assert_eq!(
            reopened.list_watched_episode_dates(),
            BTreeMap::from([("tt1:S01E01".into(), 1234)])
        );
        assert_eq!(reopened.list_watched_episodes(None).len(), 2);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn recommendation_preferences_apply_persist_and_conflict()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_path("rec-prefs");
        let file = dir.join("state.json");
        let store = JsonFileStore::open(&file)?;
        store.add_favorites(vec![sample_movie("tt1")])?;
        // Old state: no block, defaults, revision 0, nothing written for it.
        assert_eq!(
            store.recommendation_preferences(),
            RecommendationPreferences::default()
        );
        assert!(!std::fs::read_to_string(&file)?.contains("recommendations"));

        let mut draft = store.recommendation_preferences();
        draft.shared.cast = Level::OFF;
        draft.actions.insert("tt1".into(), HistoryAction::Pin);
        let saved = store.apply_recommendation_preferences(0, draft.clone())?;
        assert_eq!(saved.revision, 1);
        // A stale editor can't overwrite it.
        let err = store
            .apply_recommendation_preferences(0, draft)
            .unwrap_err();
        assert!(matches!(
            err,
            StoreError::Preferences(PreferenceError::Conflict { current: 1 })
        ));
        // Unrelated saves keep the preferences.
        let mut settings = store.load_settings();
        settings.start_fullscreen = !settings.start_fullscreen;
        store.save_settings(settings)?;
        store.add_favorites(vec![sample_movie("tt2")])?;
        let reopened = JsonFileStore::open(&file)?;
        assert_eq!(reopened.recommendation_preferences(), saved);
        assert_eq!(reopened.list_favorites().len(), 2);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn hide_anime_upgrades_to_true_and_persists_false_across_restart()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_path("rec-hide-anime");
        let file = dir.join("state.json");
        // Upgraded library: existing state file with v1 recommendations block lacking hide_anime.
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            &file,
            r#"{"recommendations":{"schema":1,"revision":2,"shared":{"themes":3,"genres":2,"makers":2,"cast":2,"era":2,"rating":2,"familiarity":0,"recency":0}}}"#,
        )?;
        let store = JsonFileStore::open(&file)?;
        let loaded = store.recommendation_preferences();
        assert!(
            loaded.hide_anime,
            "upgraded library must default hide_anime on"
        );
        assert_eq!(loaded.revision, 2);

        // Save explicit false and verify it survives restart.
        let mut off = loaded;
        off.hide_anime = false;
        let saved = store.apply_recommendation_preferences(2, off)?;
        assert!(!saved.hide_anime);
        assert_eq!(saved.revision, 3);

        let reopened = JsonFileStore::open(&file)?;
        assert!(!reopened.recommendation_preferences().hide_anime);
        assert_eq!(reopened.recommendation_preferences().revision, 3);

        // Restore default true and verify restart again.
        let restored =
            reopened.apply_recommendation_preferences(3, RecommendationPreferences::default())?;
        assert!(restored.hide_anime);
        assert_eq!(restored.revision, 4);
        let reopened2 = JsonFileStore::open(&file)?;
        assert!(reopened2.recommendation_preferences().hide_anime);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn invalid_preferences_write_nothing() -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_path("rec-invalid");
        let file = dir.join("state.json");
        let store = JsonFileStore::open(&file)?;
        let mut draft = RecommendationPreferences::default();
        draft.shared.themes = Level::OFF;
        draft.shared.genres = Level::OFF;
        draft.shared.makers = Level::OFF;
        draft.shared.cast = Level::OFF;
        let err = store
            .apply_recommendation_preferences(0, draft)
            .unwrap_err();
        assert!(matches!(
            err,
            StoreError::Preferences(PreferenceError::NoContentSignal(MediaKind::Movie))
        ));
        assert_eq!(store.recommendation_preferences().revision, 0);
        assert!(!file.exists() || !std::fs::read_to_string(&file)?.contains("recommendations"));
        // Pins are counted per library kind.
        let shows: Vec<String> = (0..=MAX_PINS_PER_KIND)
            .map(|i| episode_watched_key(&format!("tt20{i}"), 1, 1))
            .collect();
        store.add_watched_episodes(shows)?;
        let mut pins = RecommendationPreferences::default();
        for i in 0..=MAX_PINS_PER_KIND {
            pins.actions.insert(format!("tt20{i}"), HistoryAction::Pin);
        }
        let err = store.apply_recommendation_preferences(0, pins).unwrap_err();
        assert!(matches!(
            err,
            StoreError::Preferences(PreferenceError::TooManyPins(MediaKind::Show))
        ));
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn a_bad_or_newer_preferences_block_never_costs_the_library()
    -> Result<(), Box<dyn std::error::Error>> {
        for (name, block, writable) in [
            ("bad", r#"{"schema":1,"shared":{"genres":42}}"#, true),
            ("newer", r#"{"schema":9,"revision":4,"other":[1]}"#, false),
        ] {
            let dir = temp_path(&format!("rec-{name}"));
            let file = dir.join("state.json");
            let store = JsonFileStore::open(&file)?;
            store.add_favorites(vec![sample_movie("tt1")])?;
            drop(store);
            let mut json: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&file)?)?;
            json["recommendations"] = serde_json::from_str(block)?;
            std::fs::write(&file, serde_json::to_vec(&json)?)?;

            let store = JsonFileStore::open(&file)?;
            assert_eq!(store.list_favorites().len(), 1, "{name}: library kept");
            assert_eq!(
                store.recommendation_preferences(),
                RecommendationPreferences::default()
            );
            // An unrelated save keeps the block exactly as it was.
            store.add_favorites(vec![sample_movie("tt2")])?;
            let on_disk: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&file)?)?;
            assert_eq!(
                on_disk["recommendations"],
                serde_json::from_str::<serde_json::Value>(block)?
            );
            assert_eq!(
                store.recommendation_preferences_writable(),
                writable,
                "{name}"
            );
            let result =
                store.apply_recommendation_preferences(0, RecommendationPreferences::default());
            assert_eq!(result.is_ok(), writable, "{name}: {result:?}");
            if !writable {
                assert!(matches!(
                    result,
                    Err(StoreError::Preferences(PreferenceError::NewerSchema))
                ));
            }
            let _ = std::fs::remove_dir_all(dir);
        }
        Ok(())
    }

    #[test]
    fn a_failed_preferences_write_keeps_the_old_ones() -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_path("rec-failed");
        let file = dir.join("state.json");
        let store = JsonFileStore::open(&file)?;
        let mut draft = RecommendationPreferences::default();
        draft.shared.era = Level::OFF;
        let first = store.apply_recommendation_preferences(0, draft.clone())?;
        std::fs::remove_file(&file)?;
        std::fs::create_dir(&file)?;
        draft.shared.era = Level::new(4).ok_or("level")?;
        assert!(
            store
                .apply_recommendation_preferences(1, draft.clone())
                .is_err()
        );
        assert_eq!(store.recommendation_preferences(), first, "not published");
        std::fs::remove_dir(&file)?;
        let second = store.apply_recommendation_preferences(1, draft)?;
        assert_eq!(second.revision, 2, "retry after the failure works");
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn failed_rename_does_not_publish_or_suppress_retry() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = temp_path("failed-save");
        let file = dir.join("state.json");
        let store = JsonFileStore::open(&file)?;
        let mut settings = store.load_settings();
        settings.keep_cache_after_playback = true;
        std::fs::create_dir(&file)?;
        assert!(store.save_settings(settings.clone()).is_err());
        assert!(!store.load_settings().keep_cache_after_playback);
        let tmp_left = std::fs::read_dir(&dir)?
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().ends_with(".tmp"));
        assert!(!tmp_left, "a failed save leaves its temp file behind");
        std::fs::remove_dir(&file)?;
        store.save_settings(settings.clone())?;
        assert_eq!(JsonFileStore::open(file)?.load_settings(), settings);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    /// Another program holding the store file for a moment (a virus scanner) must
    /// not make the save fail, and a failed save leaves no temp file behind.
    #[cfg(windows)]
    #[test]
    fn save_waits_out_a_brief_lock_on_windows() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = temp_path("brief-lock");
        let file = dir.join("state.json");
        let store = JsonFileStore::open(&file)?;
        store.add_favorites(vec![sample_movie("tt1")])?;
        // No sharing at all: a rename over the file fails while this is open.
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)?;
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(40));
            drop(held);
        });
        store.add_favorites(vec![sample_movie("tt2")])?;
        release.join().map_err(|_| "lock thread panicked")?;
        assert_eq!(JsonFileStore::open(&file)?.list_favorites().len(), 2);
        let leftovers = std::fs::read_dir(&dir)?
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(leftovers, 0);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn noop_writes_skip_disk_persistence() {
        let dir = temp_path("noop-writes");
        let file = dir.join("state.json");
        let store = JsonFileStore::open(&file).unwrap();
        // No writes yet: file does not exist.
        assert!(!file.exists());

        // Saving identical default settings skips disk I/O.
        store.save_settings(StoredSettings::default()).unwrap();
        assert!(!file.exists());

        // Clearing a non-existent progress key skips disk I/O.
        store.clear_progress("tt-missing").unwrap();
        assert!(!file.exists());

        // Saving progress under MIN_RESUME_SECS (and not completed) skips disk I/O.
        store
            .save_progress(WatchProgress {
                key: "tt1#abc".into(),
                media: sample_movie("tt1"),
                season: None,
                episode: None,
                info_hash: Some("abc".into()),
                magnet: None,
                file_index: None,
                source_label: None,
                position_secs: 1,
                duration_secs: 3600,
                updated_at: 100,
            })
            .unwrap();
        assert!(!file.exists());

        // A real change persists normally.
        let s = StoredSettings {
            default_quality_height: 2160,
            ..Default::default()
        };
        store.save_settings(s).unwrap();
        assert!(file.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn repeated_progress_saves_skip_disk_once_nothing_changes() {
        let dir = temp_path("repeat-progress");
        let file = dir.join("state.json");
        let store = JsonFileStore::open(&file).unwrap();
        let at = |pos: u64| WatchProgress {
            key: "tt1#abc".into(),
            media: sample_movie("tt1"),
            season: None,
            episode: None,
            info_hash: Some("abc".into()),
            magnet: None,
            file_index: None,
            source_label: None,
            position_secs: pos,
            duration_secs: 3600,
            updated_at: 0,
        };

        // Paused player: the same position again writes nothing.
        store.save_progress(at(600)).unwrap();
        assert!(file.exists());
        std::fs::remove_file(&file).unwrap();
        store.save_progress(at(600)).unwrap();
        assert!(
            !file.exists(),
            "unchanged position must not rewrite the store"
        );
        store.save_progress(at(605)).unwrap();
        assert!(file.exists(), "a new position is saved");

        // Completion marks the movie watched once; later saves past 90 % write nothing
        // and keep the first watch date.
        store.save_progress(at(3300)).unwrap();
        let first_watched_at = store.list_watched()[0].added_at;
        assert!(store.get_progress("tt1#abc").is_none());
        std::fs::remove_file(&file).unwrap();
        store.save_progress(at(3305)).unwrap();
        store.save_progress(at(3310)).unwrap();
        assert!(
            !file.exists(),
            "repeat completions must not rewrite the store"
        );
        assert_eq!(store.list_watched()[0].added_at, first_watched_at);

        // Same for an episode.
        let ep = |pos: u64| WatchProgress {
            key: "tt9:S01E02#abc".into(),
            media: StoredMedia {
                kind: MediaKind::Show,
                ..sample_movie("tt9")
            },
            season: Some(1),
            episode: Some(2),
            ..at(pos)
        };
        store.save_progress(ep(3300)).unwrap();
        assert!(file.exists());
        std::fs::remove_file(&file).unwrap();
        store.save_progress(ep(3310)).unwrap();
        assert!(
            !file.exists(),
            "repeat episode completions must not rewrite the store"
        );
        assert_eq!(store.list_watched_episodes(Some("tt9")), vec!["tt9:S01E02"]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn safe_cache_dir_rejects_roots_and_home_directory() {
        #[cfg(windows)]
        assert!(!is_safe_cache_dir(Path::new(r"C:\")));
        #[cfg(unix)]
        assert!(!is_safe_cache_dir(Path::new("/")));

        if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            let home_path = PathBuf::from(home);
            assert!(!is_safe_cache_dir(&home_path));
            assert!(remove_dir_contents(&home_path).is_err());
        }
        let normal = std::env::temp_dir().join("phoenix-safe-cache-test");
        assert!(is_safe_cache_dir(&normal));
    }

    #[test]
    fn metadata_source_reads_old_new_and_unknown_values() {
        let old: StoredSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(
            old.metadata_source,
            MetadataSource::Tmdb,
            "1.x files get TMDB"
        );
        let own: StoredSettings =
            serde_json::from_str(r#"{"metadata_source":"tmdb_own_token"}"#).unwrap();
        assert_eq!(own.metadata_source, MetadataSource::TmdbOwnToken);
        let cine: StoredSettings =
            serde_json::from_str(r#"{"metadata_source":"cinemeta"}"#).unwrap();
        assert_eq!(cine.metadata_source, MetadataSource::Cinemeta);
        let later: StoredSettings =
            serde_json::from_str(r#"{"metadata_source":"something_newer"}"#).unwrap();
        assert_eq!(later.metadata_source, MetadataSource::Tmdb);
        let json = serde_json::to_string(&own).unwrap();
        assert!(json.contains(r#""metadata_source":"tmdb_own_token""#));
    }

    #[test]
    fn remove_dir_contents_except_keeps_named_entries() {
        let dir = std::env::temp_dir().join(format!("phoenix-keep-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".session")).unwrap();
        std::fs::write(dir.join(".session").join("session.json"), b"{}").unwrap();
        std::fs::create_dir_all(dir.join("Movie")).unwrap();
        std::fs::write(dir.join("Movie").join("movie.mkv"), b"data").unwrap();
        std::fs::write(dir.join("loose.mp4"), b"data").unwrap();

        remove_dir_contents_except(&dir, &[".session"]).unwrap();

        assert!(dir.join(".session").join("session.json").exists());
        assert!(!dir.join("Movie").exists());
        assert!(!dir.join("loose.mp4").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_settings_json_deserializes_with_clean_source_defaults() {
        let legacy = r#"{"default_quality_height":720,"language":"English"}"#;
        let parsed: StoredSettings = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.default_quality_height, 720);
        assert!(parsed.stream_addons.is_empty());
        assert_eq!(parsed.subtitle_addons, vec![DEFAULT_SUBTITLE_ADDON]);
        assert!(parsed.custom_catalog_addon.is_none());
        assert_eq!(parsed.metadata_source, MetadataSource::Tmdb);
        assert!(parsed.kill_switch_interface.is_none());
        assert!(parsed.ui_language.is_none());
        assert!(
            parsed.check_for_updates,
            "update check is on for existing users"
        );
        assert!(
            !parsed.share_downloads,
            "existing users don't start sharing finished downloads"
        );

        // State files from older versions carried source kinds that were removed;
        // they must still load (the extra keys are ignored and dropped on save).
        let older = r#"{"stream_addons":["https://stream.example.test"],"catalog_mirrors":["https://old.example.test/"],"json_endpoints":["https://old.example.test/api"]}"#;
        let parsed_older: StoredSettings = serde_json::from_str(older).unwrap();
        assert_eq!(
            parsed_older.stream_addons,
            vec!["https://stream.example.test"]
        );

        // Explicit empty subtitle_addons stays empty (user removed the default).
        let removed = r#"{"subtitle_addons":[]}"#;
        let parsed_removed: StoredSettings = serde_json::from_str(removed).unwrap();
        assert!(parsed_removed.subtitle_addons.is_empty());

        // Legacy `enable_stremio_subtitles: true` with empty `subtitle_addons` migrates on open.
        let dir = temp_path("migrate-sub-addon");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("state.json");
        std::fs::write(
            &file,
            r#"{"settings":{"subtitle_addons":[],"enable_stremio_subtitles":true}}"#,
        )
        .unwrap();
        let reopened = JsonFileStore::open(&file).unwrap();
        assert_eq!(
            reopened.load_settings().subtitle_addons,
            vec![DEFAULT_SUBTITLE_ADDON]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_compatibility_mode_keeps_only_a_real_choice() {
        let dir = temp_path("migrate-video-compat");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("state.json");
        let open_with = |json: &str| {
            std::fs::write(&file, json).unwrap();
            JsonFileStore::open(&file)
                .unwrap()
                .load_settings()
                .software_video_rendering
        };
        // Turned on by the user: stays on.
        assert_eq!(
            open_with(r#"{"settings":{"software_video_rendering":true}}"#),
            Some(true)
        );
        // The old default `false` was never a choice: the device default applies.
        assert_eq!(
            open_with(r#"{"settings":{"software_video_rendering":false}}"#),
            None
        );
        assert_eq!(open_with(r#"{"settings":{}}"#), None);
        // The new key wins and round-trips both ways.
        assert_eq!(
            open_with(
                r#"{"settings":{"video_compatibility_mode":false,"software_video_rendering":true}}"#
            ),
            Some(false)
        );
        let store = JsonFileStore::open(&file).unwrap();
        let mut s = store.load_settings();
        s.software_video_rendering = Some(true);
        store.save_settings(s).unwrap();
        let raw = std::fs::read_to_string(&file).unwrap();
        assert!(
            raw.contains("\"video_compatibility_mode\": true")
                || raw.contains("\"video_compatibility_mode\":true")
        );
        assert!(!raw.contains("software_video_rendering"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_title_views_load_and_are_dropped_on_the_next_save() {
        let dir = temp_path("legacy-views");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("state.json");
        std::fs::write(
            &file,
            r#"{"favorites":{},"title_views":{"tt0000001":{"count":3,"last_at":5}}}"#,
        )
        .unwrap();
        let store = JsonFileStore::open(&file).unwrap();
        store.toggle_favorite(sample_movie("tt0000002")).unwrap();
        let raw = std::fs::read_to_string(&file).unwrap();
        assert!(!raw.contains("title_views"));
        assert!(!raw.contains('\n'), "state file is written as compact JSON");
        assert_eq!(
            JsonFileStore::open(&file).unwrap().list_favorites().len(),
            1
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn watched_episode_dates_track_and_clear_with_toggles_and_reload() {
        let dir = temp_path("ep-dates");
        let file = dir.join("state.json");
        let store = JsonFileStore::open(&file).unwrap();

        assert!(store.toggle_episode_watched("tt1111111", 1, 1).unwrap());
        store
            .set_episodes_watched("tt1111111", &[(1, 2), (1, 3)], true)
            .unwrap();
        let dates = store.list_watched_episode_dates();
        assert_eq!(dates.len(), 3);
        assert!(dates["tt1111111:S01E01"] > 0);
        assert!(dates["tt1111111:S01E02"] > 0);

        // Un-watching removes the timestamp too.
        assert!(!store.toggle_episode_watched("tt1111111", 1, 1).unwrap());
        let reopened = JsonFileStore::open(&file).unwrap();
        let dates = reopened.list_watched_episode_dates();
        assert_eq!(dates.len(), 2);
        assert!(!dates.contains_key("tt1111111:S01E01"));
        assert!(dates.contains_key("tt1111111:S01E02"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_recommendation_reset_cutoff_is_ignored_and_dropped_on_the_next_save() {
        // Older versions stored a reset cutoff that hid all earlier history
        // (e.g. a whole Trakt import) from the recommender. It means nothing now.
        let dir = temp_path("rec-legacy-reset");
        let file = dir.join("state.json");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            &file,
            r#"{"watched":{"tt0000002":{"imdb_id":"tt0000002","kind":"movie","title":"Sintel",
                "year":2010,"num_seasons":0,"added_at":100}},
               "watched_episodes":["tt0000003:S01E01"],
               "watched_episode_dates":{"tt0000003:S01E01":100},
               "recommendations_reset_at":9999999999}"#,
        )
        .unwrap();
        let store = JsonFileStore::open(&file).unwrap();
        assert!(store.has_recommendation_history());

        store.toggle_episode_watched("tt0000003", 1, 2).unwrap();
        let raw = std::fs::read_to_string(&file).unwrap();
        assert!(!raw.contains("recommendations_reset_at"));
        assert_eq!(store.list_watched().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_removals_redates_and_synced_sets_persist() {
        let dir = temp_path("sync-sets");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        let store = JsonFileStore::open(&path).unwrap();
        store
            .add_watched(vec![sample_movie("tt1"), sample_movie("tt2")])
            .unwrap();
        store.add_favorites(vec![sample_movie("tt3")]).unwrap();
        store
            .add_watched_episodes(vec!["tt9:S01E01".into(), "tt9:S01E02".into()])
            .unwrap();

        // Trakt's dates replace the import time, so every device sorts alike.
        let n = store
            .redate_watched(&[("tt2".into(), 500), ("tt1".into(), 100), ("tt7".into(), 9)])
            .unwrap();
        assert_eq!(n, 1, "tt1 already had 100, tt7 isn't here");
        let order: Vec<_> = store
            .list_watched()
            .into_iter()
            .map(|m| m.imdb_id)
            .collect();
        assert_eq!(order, ["tt2", "tt1"]);
        assert_eq!(store.redate_favorites(&[("tt3".into(), 7)]).unwrap(), 1);
        assert_eq!(store.list_favorites()[0].added_at, 7);

        assert_eq!(
            store.remove_watched(&["tt1".into(), "tt8".into()]).unwrap(),
            1
        );
        assert_eq!(store.remove_favorites(&["tt3".into()]).unwrap(), 1);
        assert_eq!(
            store
                .remove_watched_episodes(&["tt9:S01E02".into(), "tt9:S09E09".into()])
                .unwrap(),
            1
        );
        assert!(
            !store
                .list_watched_episode_dates()
                .contains_key("tt9:S01E02")
        );

        let sets = SyncedSets {
            account: "someone".into(),
            watchlisted: [("tt3".to_owned(), 7)].into(),
            newest: Some(70),
            movies: ["tt2".to_owned()].into(),
            episodes: ["tt9:S01E01".to_owned()].into(),
            refused: [("history:tt9:S02E01".to_owned(), 77)].into(),
            ..SyncedSets::default()
        };
        store.set_synced_sets(Some(sets.clone())).unwrap();
        drop(store);
        let store = JsonFileStore::open(&path).unwrap();
        assert_eq!(store.synced_sets(), Some(sets));
        assert_eq!(
            store
                .list_watched()
                .into_iter()
                .map(|m| m.imdb_id)
                .collect::<Vec<_>>(),
            ["tt2"]
        );
        assert!(store.list_favorites().is_empty());
        assert_eq!(store.list_watched_episodes(None), ["tt9:S01E01"]);
        store.set_synced_sets(None).unwrap();
        assert_eq!(store.synced_sets(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn changes_since_the_last_sync_are_kept() {
        let dir = temp_path("sync-changes");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        let store = JsonFileStore::open(&path).unwrap();
        let changes = |store: &JsonFileStore| -> Vec<(String, bool)> {
            let changed = store.synced_sets().unwrap_or_default().changed;
            changed.into_iter().map(|(k, c)| (k, c.added)).collect()
        };
        let is = |key: &str, added: bool| (key.to_owned(), added);
        store.toggle_favorite(sample_movie("tt1")).unwrap();
        assert_eq!(changes(&store), [], "the first sync adds everything anyway");

        store.set_synced_sets(Some(SyncedSets::default())).unwrap();
        store.toggle_favorite(sample_movie("tt1")).unwrap();
        store.toggle_watched(sample_movie("tt1")).unwrap();
        store.mark_watched(sample_movie("tt2")).unwrap();
        store.mark_watched(sample_movie("tt2")).unwrap();
        store.toggle_episode_watched("tt9", 1, 1).unwrap();
        store
            .set_episodes_watched("tt9", &[(1, 1), (1, 2)], true)
            .unwrap();
        store
            .set_episodes_watched("tt9", &[(1, 1), (1, 3)], false)
            .unwrap();
        let noted = [
            is("history:tt1", true),
            is("history:tt2", true),
            is("history:tt9:S01E01", false),
            is("history:tt9:S01E02", true),
            is("watchlist:tt1", false),
        ];
        assert_eq!(changes(&store), noted);
        drop(store);
        let store = JsonFileStore::open(&path).unwrap();
        assert_eq!(changes(&store), noted, "also after a restart");

        // What a sync does here is no change by the user, and settles what was.
        store.add_favorites(vec![sample_movie("tt5")]).unwrap();
        store.remove_watched(&["tt1".into()]).unwrap();
        store
            .remove_watched_episodes(&["tt9:S01E02".into()])
            .unwrap();
        let left = [
            is("history:tt2", true),
            is("history:tt9:S01E01", false),
            is("watchlist:tt1", false),
        ];
        assert_eq!(changes(&store), left);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_show_unmarked_as_a_whole_notes_its_episodes_too() {
        let store = JsonFileStore::open(temp_path("sync-show").join("state.json")).unwrap();
        store.set_synced_sets(Some(SyncedSets::default())).unwrap();
        let mut show = sample_movie("tt9");
        show.kind = MediaKind::Show;
        store.toggle_watched(show.clone()).unwrap();
        store
            .fill_watched_show_episodes("tt9", &[(1, 1), (1, 2)])
            .unwrap();
        store.toggle_watched(show).unwrap();
        let changed = store.synced_sets().unwrap().changed;
        let removed: Vec<_> = changed.iter().filter(|(_, c)| !c.added).collect();
        let keys: Vec<_> = removed.iter().map(|(key, _)| key.as_str()).collect();
        let episodes = ["history:tt9:S01E01", "history:tt9:S01E02"];
        assert_eq!(keys, [&["history:tt9"], &episodes[..]].concat());
    }

    #[test]
    fn a_change_remembers_that_an_older_one_was_told() {
        let store = JsonFileStore::open(temp_path("sync-told").join("state.json")).unwrap();
        store.set_synced_sets(Some(SyncedSets::default())).unwrap();
        let change = |store: &JsonFileStore| {
            let sets = store.synced_sets().unwrap();
            let change = sets.changed["watchlist:tt1"];
            (change.added, change.told, change.told_before)
        };
        store.toggle_favorite(sample_movie("tt1")).unwrap();
        assert_eq!(change(&store), (true, None, None));
        store
            .update_synced_sets(&mut |sets| {
                let mut sets = sets?;
                sets.changed.get_mut("watchlist:tt1")?.told = Some(70);
                Some(sets)
            })
            .unwrap();
        store.toggle_favorite(sample_movie("tt1")).unwrap();
        assert_eq!(change(&store), (false, None, Some(70)));
        store.toggle_favorite(sample_movie("tt1")).unwrap();
        assert_eq!(change(&store), (true, None, Some(70)));
    }

    #[test]
    fn has_recommendation_history_matches_signals() {
        let dir = temp_path("rec-has-history");
        let store = JsonFileStore::open(dir.join("state.json")).unwrap();
        assert!(!store.has_recommendation_history());

        // Brief < 10% playback does not trigger recommendations.
        store
            .save_progress(WatchProgress {
                key: "tt0000001#abc".into(),
                media: sample_movie("tt0000001"),
                season: None,
                episode: None,
                info_hash: Some("abc".into()),
                magnet: None,
                file_index: None,
                source_label: None,
                position_secs: 50,
                duration_secs: 1000,
                updated_at: 0,
            })
            .unwrap();
        assert!(!store.has_recommendation_history());

        // Crossing 10% turns it on.
        store
            .save_progress(WatchProgress {
                key: "tt0000001#abc".into(),
                media: sample_movie("tt0000001"),
                season: None,
                episode: None,
                info_hash: Some("abc".into()),
                magnet: None,
                file_index: None,
                source_label: None,
                position_secs: 150,
                duration_secs: 1000,
                updated_at: 0,
            })
            .unwrap();
        assert!(store.has_recommendation_history());

        // So does a watched episode on its own.
        let other = JsonFileStore::open(dir.join("other.json")).unwrap();
        assert!(!other.has_recommendation_history());
        other.toggle_episode_watched("tt0000009", 1, 1).unwrap();
        assert!(other.has_recommendation_history());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn playback_completions_are_idempotent_credible_and_cleaned_on_removal() {
        let dir = temp_path("play-counts");
        let path = dir.join("state.json");
        let store = JsonFileStore::open(&path).unwrap();
        let rev0 = store.history_revision();

        // Seek-to-end / reopen-at-credits (< 35% watched) does not count.
        assert!(
            !store
                .record_playback_completion("tt0000101", "sess-seek", 30, 3600)
                .unwrap()
        );
        assert!(store.list_play_counts().is_empty());
        assert_eq!(store.history_revision(), rev0);

        // First credible watch of an unwatched movie sets count = 1 (0 replays).
        assert!(
            store
                .record_playback_completion("tt0000101", "sess-1", 3200, 3600)
                .unwrap()
        );
        assert_eq!(store.list_play_counts().get("tt0000101"), Some(&1));
        assert!(store.history_revision() > rev0);

        // Repeated ticks or source switch using the same session key are idempotent.
        assert!(
            !store
                .record_playback_completion("tt0000101", "sess-1", 3400, 3600)
                .unwrap()
        );
        assert_eq!(store.list_play_counts().get("tt0000101"), Some(&1));

        // Saving completed progress or manual mark_watched never adds a second play.
        store.mark_watched(sample_movie("tt0000101")).unwrap();
        assert_eq!(store.list_play_counts().get("tt0000101"), Some(&1));

        // A distinct credible replay increments to 2.
        assert!(
            store
                .record_playback_completion("tt0000101", "sess-2", 2000, 3600)
                .unwrap()
        );
        assert_eq!(store.list_play_counts().get("tt0000101"), Some(&2));

        // A movie previously marked watched (no play_counts yet) increments from 1 -> 2 on replay.
        store.mark_watched(sample_movie("tt0000102")).unwrap();
        assert!(
            store
                .record_playback_completion("tt0000102", "sess-3", 2500, 3600)
                .unwrap()
        );
        assert_eq!(store.list_play_counts().get("tt0000102"), Some(&2));

        // Two different episodes count separately; unmarking one cleans only that key.
        store.toggle_episode_watched("tt0000200", 1, 1).unwrap();
        store.toggle_episode_watched("tt0000200", 1, 2).unwrap();
        assert!(
            store
                .record_playback_completion("tt0000200:S01E01", "ep-1", 1800, 2400)
                .unwrap()
        );
        assert_eq!(store.list_play_counts().get("tt0000200:S01E01"), Some(&2));
        assert_eq!(store.list_play_counts().get("tt0000200:S01E02"), None);
        store.toggle_episode_watched("tt0000200", 1, 1).unwrap();
        assert_eq!(store.list_play_counts().get("tt0000200:S01E01"), None);

        // Persists across restart.
        drop(store);
        let store = JsonFileStore::open(&path).unwrap();
        assert_eq!(store.list_play_counts().get("tt0000101"), Some(&2));

        // Unwatching the movie removes its play count.
        store.toggle_watched(sample_movie("tt0000101")).unwrap();
        assert_eq!(store.list_play_counts().get("tt0000101"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn completion_retry_does_not_count_its_own_progress_as_a_previous_watch() {
        let dir = temp_path("completion-retry");
        let store = JsonFileStore::open(dir.join("state.json")).unwrap();
        let tmp = dir.join(format!("state.{}.tmp", std::process::id()));
        for (id, episode, prior) in [
            ("tt0000001", false, false),
            ("tt0000002", true, false),
            ("tt0000003", false, true),
            ("tt0000004", true, true),
        ] {
            let mut media = sample_movie(id);
            let key = if episode {
                media.kind = MediaKind::Show;
                if prior {
                    store.toggle_episode_watched(id, 1, 2).unwrap();
                }
                episode_watched_key(id, 1, 2)
            } else {
                if prior {
                    store.mark_watched(media.clone()).unwrap();
                }
                id.to_owned()
            };
            // A directory occupying just the temp filename forces a real failed write.
            std::fs::create_dir(&tmp).unwrap();
            assert!(
                store
                    .record_playback_completion(&key, "a", 80, 100)
                    .is_err()
            );
            std::fs::remove_dir(&tmp).unwrap();
            store
                .save_progress(WatchProgress {
                    key: key.clone(),
                    media,
                    season: episode.then_some(1),
                    episode: episode.then_some(2),
                    info_hash: None,
                    magnet: None,
                    file_index: None,
                    source_label: None,
                    position_secs: 95,
                    duration_secs: 100,
                    updated_at: 123,
                })
                .unwrap();
            assert!(
                store
                    .record_playback_completion(&key, "a", 80, 100)
                    .unwrap()
            );
            assert!(
                !store
                    .record_playback_completion(&key, "a", 81, 100)
                    .unwrap()
            );
            assert_eq!(store.list_play_counts()[&key], 1 + u16::from(prior));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The viewer jumps far ahead: the title is marked watched at 90 % although too little
    /// was viewed to count, and counts further on. That is one viewing, not a second one.
    #[test]
    fn a_viewing_that_marked_the_title_watched_before_it_counted_counts_once() {
        let dir = temp_path("early-watched");
        let store = JsonFileStore::open(dir.join("state.json")).unwrap();
        for (id, prior) in [("tt0000001", false), ("tt0000002", true)] {
            if prior {
                store.mark_watched(sample_movie(id)).unwrap();
            }
            let viewed = |session, secs| {
                store
                    .record_playback_completion(id, session, secs, 100)
                    .unwrap()
            };
            assert!(!viewed("a", 30), "too little");
            assert_eq!(store.list_play_counts().get(id), None);
            store
                .save_progress(WatchProgress {
                    key: id.to_owned(),
                    media: sample_movie(id),
                    season: None,
                    episode: None,
                    info_hash: None,
                    magnet: None,
                    file_index: None,
                    source_label: None,
                    position_secs: 91,
                    duration_secs: 100,
                    updated_at: 123,
                })
                .unwrap();
            assert!(viewed("a", 36));
            assert_eq!(store.list_play_counts()[id], 1 + u16::from(prior));
            assert!(viewed("b", 80), "the next viewing counts on its own");
            assert_eq!(store.list_play_counts()[id], 2 + u16::from(prior));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn merge_play_counts_uses_conservative_max_and_redate_episodes_bumps_revision() {
        let dir = temp_path("merge-plays");
        let store = JsonFileStore::open(dir.join("state.json")).unwrap();
        store.mark_watched(sample_movie("tt0000301")).unwrap();
        store.toggle_episode_watched("tt0000400", 1, 1).unwrap();

        // Conservative max: local 2 vs remote 1 keeps 2; remote 4 raises to 4; reimport is idempotent.
        store
            .record_playback_completion("tt0000301", "s1", 2000, 3600)
            .unwrap();
        assert_eq!(store.list_play_counts().get("tt0000301"), Some(&2));
        assert_eq!(
            store
                .merge_play_counts(&[
                    ("tt0000301".into(), 1),
                    ("tt0000999".into(), 5), // unwatched: ignored
                    ("tt0000400:S01E01".into(), 3),
                ])
                .unwrap(),
            1
        );
        assert_eq!(store.list_play_counts().get("tt0000301"), Some(&2));
        assert_eq!(store.list_play_counts().get("tt0000999"), None);
        assert_eq!(store.list_play_counts().get("tt0000400:S01E01"), Some(&3));
        assert_eq!(
            store
                .merge_play_counts(&[("tt0000301".into(), 4), ("tt0000400:S01E01".into(), 3)])
                .unwrap(),
            1
        );
        assert_eq!(store.list_play_counts().get("tt0000301"), Some(&4));
        // Reimport changes nothing.
        assert_eq!(
            store.merge_play_counts(&[("tt0000301".into(), 4)]).unwrap(),
            0
        );

        // Date-only episode update bumps history_revision.
        let rev = store.history_revision();
        assert_eq!(
            store
                .redate_watched_episodes(&[("tt0000400:S01E01".into(), 1_750_000_000)])
                .unwrap(),
            1
        );
        assert!(store.history_revision() > rev);
        assert_eq!(
            store.list_watched_episode_dates().get("tt0000400:S01E01"),
            Some(&1_750_000_000)
        );

        // Progress bucket transitions and clear_progress advance history_revision
        // so Settings history caches and preview handles never go stale, while
        // small playback ticks inside the same 10% bucket do not churn it.
        let mut p = WatchProgress {
            key: "tt0000501".into(),
            media: StoredMedia {
                imdb_id: "tt0000501".into(),
                kind: MediaKind::Movie,
                title: "Progress Film".into(),
                year: Some(2023),
                num_seasons: 0,
                rating: None,
                poster: None,
                fanart: None,
                added_at: 0,
                release: Release::default(),
                release_from: ReleaseSource::default(),
            },
            season: None,
            episode: None,
            file_index: None,
            position_secs: 600,
            duration_secs: 3600,
            info_hash: None,
            magnet: None,
            source_label: None,
            updated_at: 1_750_000_100,
        };
        let rev_before_prog = store.history_revision();
        store.save_progress(p.clone()).unwrap();
        let rev_after_start = store.history_revision();
        assert!(rev_after_start > rev_before_prog);
        p.position_secs = 650;
        p.updated_at = 1_750_000_150;
        store.save_progress(p.clone()).unwrap();
        assert_eq!(store.history_revision(), rev_after_start);
        p.position_secs = 900;
        p.updated_at = 1_750_000_200;
        store.save_progress(p).unwrap();
        let rev_after_bucket2 = store.history_revision();
        assert!(rev_after_bucket2 > rev_after_start);
        store.clear_progress("tt0000501").unwrap();
        assert!(store.history_revision() > rev_after_bucket2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saved_movies_keep_when_they_come_out() {
        let dir = temp_path("releases");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        // Saved by a version that knew nothing about it.
        std::fs::write(
            &path,
            r#"{"favorites":{"tt0000001":{"imdb_id":"tt0000001","kind":"movie","title":"Sintel",
            "year":2026,"num_seasons":0,"rating":null,"poster":null,"fanart":null,"added_at":5}}}"#,
        )
        .unwrap();
        let store = JsonFileStore::open(&path).unwrap();
        let old = store.list_favorites().remove(0);
        assert_eq!(
            (old.title.as_str(), old.release),
            ("Sintel", Release::default())
        );

        let date = Day::parse("2027-02-05");
        let release = Release {
            date,
            in_the_making: false,
        };
        let revision = store.history_revision();
        let news = |id: &str, year, release, from| ReleaseNews {
            imdb_id: id.to_owned(),
            year,
            release,
            from,
        };
        let list = ReleaseSource::List;
        let lists = [
            news("tt0000001", Some(2027), release, list(100)),
            news("tt0000009", None, release, list(100)),
        ];
        assert_eq!(store.set_releases(&lists).unwrap(), 1);
        assert_eq!(store.set_releases(&lists).unwrap(), 0, "nothing new");
        let from = || {
            let saved = JsonFileStore::open(&path).unwrap();
            saved.list_favorites().remove(0).release_from
        };
        assert_eq!(from(), list(100), "that was only a list");
        let again = [news("tt0000001", Some(2027), release, list(200))];
        assert_eq!(store.set_releases(&again).unwrap(), 0, "nothing new");
        assert_eq!(from(), list(200), "but said again");
        let page = [news(
            "tt0000001",
            Some(2027),
            release,
            ReleaseSource::Details,
        )];
        assert_eq!(store.set_releases(&page).unwrap(), 1, "now the page agrees");
        let unknown = ReleaseSource::Unknown;
        let nothing = [news("tt0000001", Some(2026), Release::default(), unknown)];
        assert_eq!(store.set_releases(&nothing).unwrap(), 0, "it stays known");
        assert_eq!(from(), ReleaseSource::Details, "and where from");
        // No reason to work out the recommendations again.
        assert_eq!(store.history_revision(), revision);
        let saved = JsonFileStore::open(&path)
            .unwrap()
            .list_favorites()
            .remove(0);
        assert_eq!((saved.year, saved.release), (Some(2027), release));
        assert_eq!(saved.added_at, 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Answers that say less leave a saved movie as it is, also over a restart.
    #[test]
    fn saved_release_dates_only_change_for_better_ones() {
        let dir = temp_path("release-evidence");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        let day = |text: &str| Release {
            date: Day::parse(text),
            in_the_making: false,
        };
        let (nothing, status) = (
            Release::default(),
            Release {
                date: None,
                in_the_making: true,
            },
        );
        for (saved, answer, kept) in [
            // No day, or only a status or year.
            (("2027-03-05", 2027), (nothing, None), ("2027-03-05", 2027)),
            (
                ("2027-03-05", 2027),
                (status, Some(2026)),
                ("2027-03-05", 2027),
            ),
            (("", 2027), (nothing, Some(2026)), ("", 2027)),
            (("", 2027), (nothing, None), ("", 2027)),
            // A day, later or earlier.
            (
                ("2026-12-18", 2026),
                (day("2027-03-05"), Some(2027)),
                ("2027-03-05", 2027),
            ),
            (
                ("2027-03-05", 2027),
                (day("2026-12-11"), Some(2026)),
                ("2026-12-11", 2026),
            ),
            (
                ("", 2027),
                (day("2026-12-11"), Some(2026)),
                ("2026-12-11", 2026),
            ),
        ] {
            let store = JsonFileStore::open(&path).unwrap();
            let id = "tt0000001";
            store.remove_favorites(&[id.to_owned()]).unwrap();
            store
                .add_favorites(vec![StoredMedia {
                    year: Some(saved.1),
                    release: day(saved.0),
                    ..sample_movie(id)
                }])
                .unwrap();
            store
                .set_releases(&[ReleaseNews {
                    imdb_id: id.to_owned(),
                    year: answer.1,
                    release: answer.0,
                    from: ReleaseSource::Details,
                }])
                .unwrap();
            let m = JsonFileStore::open(&path)
                .unwrap()
                .list_favorites()
                .remove(0);
            assert_eq!(
                (m.release, m.year),
                (day(kept.0), Some(kept.1)),
                "{saved:?}, {answer:?}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_unsettled_movie_gets_its_turn() {
        let dir = temp_path("release-turns");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        let today = Day::parse("2026-12-24").unwrap();
        // None of a hundred is settled by asking, and one is long out.
        let mut saved: Vec<StoredMedia> = (0..100)
            .map(|i| StoredMedia {
                year: Some(2027),
                ..sample_movie(&format!("tt{:07}", 500 - i))
            })
            .collect();
        saved.push(StoredMedia {
            year: Some(1999),
            ..sample_movie("tt0000001")
        });
        let mut asked: Vec<String> = Vec::new();
        for start in 0..3 {
            // Each time the app starts again.
            let store = JsonFileStore::open(&path).unwrap();
            let after = store.last_release_check();
            let next = next_unsettled_releases(saved.clone(), after.as_deref(), 40, today);
            assert_eq!(next.len(), 40, "start {start}");
            store.set_last_release_check(next.last().unwrap()).unwrap();
            asked.extend(next);
        }
        let all: BTreeSet<&String> = asked.iter().collect();
        assert_eq!(all.len(), 100, "all within three starts");
        assert!(!asked.contains(&"tt0000001".to_owned()));
        // A few are all asked every time, whatever came last.
        let few = next_unsettled_releases(saved[..3].to_vec(), Some("tt0000499"), 40, today);
        assert_eq!(few, ["tt0000500", "tt0000498", "tt0000499"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_movies_that_may_still_move_are_checked_again() {
        let checked_on = |today: &str, year: Option<u16>, date: &str| {
            let release = Release {
                date: Day::parse(date),
                in_the_making: false,
            };
            let movie = StoredMedia {
                year,
                release,
                ..sample_movie("tt1")
            };
            movie.release_is_unsettled(Day::parse(today).unwrap())
        };
        let checked = |year, date| checked_on("2026-12-24", year, date);
        assert!(checked(Some(2027), "2027-05-01"), "it can be put off");
        assert!(checked(Some(2026), "2026-12-20"), "or just was");
        assert!(checked(Some(2026), "2026-11-20"), "or a while ago");
        assert!(!checked(Some(2026), "2026-09-20"));
        assert!(checked(Some(2026), ""), "new, saved without a date");
        assert!(checked(None, ""));
        assert!(!checked(Some(2025), ""));
        assert!(checked_on("2027-01-10", Some(2026), ""), "a December film");
        assert!(!checked_on("2027-04-10", Some(2026), ""));
        let show = StoredMedia {
            kind: MediaKind::Show,
            year: Some(2027),
            ..sample_movie("tt2")
        };
        assert!(!show.release_is_unsettled(Day::parse("2026-12-24").unwrap()));
    }
}
