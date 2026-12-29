//! Client for metadata catalogs that speak the Stremio catalog protocol
//! (Cinemeta by default, or a user-chosen catalog addon).
//!
//! ```no_run
//! # async fn demo() -> Result<(), phoenix_catalog::CatalogError> {
//! use phoenix_catalog::{CatalogClient, ListQuery};
//! let client = CatalogClient::new()?;
//! let movies = client.movies(&ListQuery::default()).await?;
//! println!("{}", movies.items[0].title);
//! # Ok(()) }
//! ```
//!
//! API quirks are documented in `docs/API_NOTES.md`.

mod bundle;
mod cache;
mod cinemeta;
mod clock;
mod concepts;
mod discover;
mod facts;
pub mod matching;
mod net;
pub mod new_episodes;
pub mod plot;
mod releases;
mod similar;
#[cfg(test)]
mod similar_eval;
mod themes;
mod titles;
mod tmdb;
mod wikidata;

pub use cache::without_cache;
pub use cinemeta::{DEFAULT_CATALOG_BASE, MAX_DAY_LOOKUPS};
pub use clock::{Clock, set_utc_offset};
pub use discover::{DiscoverSource, LocalFacts, ProfiledTitle, Title};
pub use matching::{
    NormalizedTitle, PairMatch, ThemeWeights, match_titles, normalize_key, shared_keys,
};
pub use releases::{KnownReleases, Verdict, release_news};
pub use similar::{
    Evidence, MAKER_LIKENESS, SERIES_LIKENESS, SimilarPreferences, TitleProfile, fame,
    franchise_stem, genre_similarity, genre_similarity_sets, genre_weight, likeness,
    same_franchise,
};
pub use themes::{has_caption, is_strong_subject, subjects_version};
pub use titles::{Fit, FoundTitle, FoundTitles, ListedTitle, fold_title, matching_titles};
pub use tmdb::{RetrievalSignals, SubjectFacts, Theme};

use cache::{HostCooldown, ResponseCache};
use phoenix_core::{ContentKind, Movie, Show, ShowSummary};
use releases::MovieId;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use url::Url;

/// How long in-memory catalog responses stay cached by default.
const CACHE_TTL: Duration = Duration::from_secs(30 * 60);
/// Upper bound on cached JSON responses per `CatalogClient`.
const CACHE_MAX_ENTRIES: usize = 512;
/// Upper bound on any single catalog/metadata HTTP response body (stops gzip-bomb OOM).
pub(crate) const MAX_HTTP_BODY_BYTES: usize = 16 * 1024 * 1024;
/// Maximum concurrent metadata hydration requests (keeps upstream traffic polite).
const HYDRATE_CONCURRENCY: usize = 6;
/// Favourites [`CatalogClient::local_taste_titles`] searches for, and how many
/// titles it finds.
const LOCAL_ANCHORS: usize = 20;
const LOCAL_TITLES: usize = 40;
/// Maximum consecutive raw catalog pages scanned in one browse request when
/// series filtering empties pages (caps upstream cost per user action).
pub(crate) const MAX_BROWSE_SCAN_PAGES: u32 = 3;

/// How long a TMDB show page waits for the Stremio catalog's episode list
/// before it uses TMDB's own: a catalog that hangs instead of answering would
/// otherwise hold every show page for the full request timeout.
const CATALOG_EPISODES_BUDGET: Duration = Duration::from_secs(6);

/// Validates a canonical IMDb identifier (`tt` followed by 1–16 ASCII digits) before
/// interpolating it into upstream URL paths.
pub(crate) fn is_valid_imdb_id(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.strip_prefix("tt").is_some_and(|digits| {
        !digits.is_empty() && digits.len() <= 16 && digits.bytes().all(|b| b.is_ascii_digit())
    })
}

/// Reads an HTTP response body up to `max_bytes`, failing if the payload exceeds the cap.
pub(crate) async fn read_bounded_bytes(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<Arc<[u8]>, CatalogError> {
    if response
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return Err(CatalogError::Upstream(format!(
            "response exceeds {} MiB limit",
            max_bytes / (1024 * 1024)
        )));
    }
    let mut buf = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(CatalogError::Upstream(format!(
                "response exceeds {} MiB limit",
                max_bytes / (1024 * 1024)
            )));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(Arc::from(buf))
}

/// Validates and normalizes a Stremio catalog addon URL (accepts `https://...`,
/// `http://...`, `stremio://...` or a bare `host/path`, which gets `https://`;
/// strips trailing `/manifest.json` and `/`).
pub fn normalize_stremio_base_url(raw: &str) -> Result<String, CatalogError> {
    let with_scheme = phoenix_core::assume_https(raw);
    let trimmed = with_scheme.as_ref();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(CatalogError::InvalidUrl(raw.to_owned()));
    }
    // `get`, not `[..10]`: byte 10 may fall inside a non-ASCII character.
    let normalized = match trimmed.get(..10) {
        Some(scheme) if scheme.eq_ignore_ascii_case("stremio://") => {
            format!("https://{}", &trimmed[10..])
        }
        _ => trimmed.to_owned(),
    };
    let parsed = Url::parse(&normalized).map_err(|_| CatalogError::InvalidUrl(raw.to_owned()))?;
    if !matches!(parsed.scheme(), "https" | "http")
        || parsed.host().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(CatalogError::InvalidUrl(raw.to_owned()));
    }
    let mut s = parsed.as_str().trim_end_matches('/').to_owned();
    if let Some(stripped) = s.strip_suffix("/manifest.json") {
        s = stripped.trim_end_matches('/').to_owned();
    }
    Ok(s)
}

/// Errors from the catalog client.
#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    /// A catalog URL couldn't be parsed or isn't allowed.
    #[error("invalid catalog url {0:?}")]
    InvalidUrl(String),
    /// The upstream catalog failed or sent an oversized response.
    #[error("catalog request failed: {0}")]
    Upstream(String),
    /// The item doesn't exist.
    #[error("not found")]
    NotFound,
    /// The response wasn't the JSON we expected.
    #[error("unexpected response: {0}")]
    Parse(#[from] serde_json::Error),
    /// Building the HTTP client failed.
    #[error("http client: {0}")]
    Http(#[from] reqwest::Error),
    /// The metadata source rejected the access token.
    #[error("metadata source rejected the access token")]
    Unauthorized,
}

impl CatalogError {
    /// The source answered, but has no usable entry for the title. Asking
    /// again soon won't help, unlike after a network failure.
    pub fn is_missing_title(&self) -> bool {
        match self {
            Self::NotFound => true,
            Self::Http(e) => e.status() == Some(reqwest::StatusCode::NOT_FOUND),
            _ => false,
        }
    }

    /// The source answered something that can't be read. Usually over by the
    /// next time, so such an answer is never kept.
    pub fn is_unreadable(&self) -> bool {
        matches!(self, Self::Parse(_))
    }

    /// The source couldn't be asked: no network, it is down, or it wants a pause.
    pub fn is_no_answer(&self) -> bool {
        use reqwest::StatusCode;
        match self {
            Self::Upstream(_) => true,
            Self::Http(e) => e.status().is_none_or(|s| {
                s.is_server_error()
                    || matches!(s, StatusCode::TOO_MANY_REQUESTS | StatusCode::FORBIDDEN)
            }),
            _ => false,
        }
    }
}

/// A title from the user's own history, for the TMDB Home rows (ADR 0055).
#[derive(Debug, Clone, PartialEq)]
pub struct TasteTitle {
    /// IMDb id.
    pub imdb_id: String,
    /// Movie or series.
    pub kind: ContentKind,
    /// Watched to the end (marked watched, or nearly all played).
    pub finished: bool,
    /// How much it says about the user's taste (0 = nothing: "Not interested").
    pub weight: f32,
    /// Last activity, unix seconds.
    pub last_activity: i64,
}

/// An entry of the browse Studio menu (TMDB mode).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Studio {
    /// Key to pass in [`ListQuery::studio`].
    pub key: String,
    /// Brand name.
    pub name: String,
}

/// The collection a movie belongs to, for its page ("Dune": Dune, Dune:
/// Part Two, Dune: Part Three).
#[derive(Debug, Clone, PartialEq)]
pub struct MovieCollection {
    /// Its name without " Collection" ("Dune").
    pub name: String,
    /// All its movies, the one asked about included, in release order.
    pub movies: Vec<Movie>,
}

/// A TMDB provider for `token`, or `None` for an empty token.
fn make_tmdb(
    http: &reqwest::Client,
    disk_cache_dir: Option<PathBuf>,
    base: Option<&str>,
    token: &str,
    clock: &Clock,
) -> Option<Arc<tmdb::TmdbProvider>> {
    let token = phoenix_tmdb::TmdbToken::new(token)?;
    let mut provider = match base {
        Some(base) => tmdb::TmdbProvider::with_base(token, http.clone(), disk_cache_dir, base),
        None => tmdb::TmdbProvider::new(token, http.clone(), disk_cache_dir),
    };
    provider.clock = clock.clone();
    Some(Arc::new(provider))
}

/// Where titles, posters and ratings come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetadataProvider {
    /// TMDB (built-in access token).
    Tmdb,
    /// The default Stremio catalog (Cinemeta) with Wikidata themes.
    Cinemeta,
    /// A catalog addon the user chose in Sources & Addons.
    CustomCatalog,
}

/// Which list a browse page shows.
///
/// A Stremio catalog addon serves fixed lists, not arbitrary sort orders; these
/// are the three list catalogs the default catalog offers per type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sort {
    /// Most popular right now (`top`).
    #[default]
    Popular,
    /// Newest releases (`year`), one year at a time: the catalog requires a
    /// year as this list's `genre` (see [`CatalogClient::years`]); without one
    /// the newest year is used. It can't be filtered by genre.
    Newest,
    /// The catalog's curated picks (`imdbRating`); "Top rated" with TMDB.
    Featured,
    /// Oldest first (TMDB only; Cinemeta serves [`Self::Popular`]).
    Oldest,
}

/// One page of a catalog list.
#[derive(Debug, Clone, PartialEq)]
pub struct Page<T> {
    /// The titles on this page.
    pub items: Vec<T>,
    /// [`ListQuery::page`] for the next page; `None` at the end of the list.
    pub next_page: Option<u32>,
    /// Number of titles skipped by discovery filtering while building this page.
    pub filtered_out: u32,
    /// Number of raw upstream pages scanned to assemble this page.
    pub scanned_pages: u32,
    /// Distinct raw upstream IDs (visible and hidden) observed across the
    /// scanned pages when series discovery filtering is active.
    pub raw_ids: Vec<String>,
}

/// Parameters for list/search calls.
#[derive(Debug, Clone)]
pub struct ListQuery {
    /// 1-based page number.
    pub page: u32,
    /// Items per page (the API default is 50).
    pub limit: u32,
    /// Which list.
    pub sort: Sort,
    /// `true` = descending (the API's `order=-1`).
    pub descending: bool,
    /// Genre key from [`CatalogClient::genres`], `None` = all.
    pub genre: Option<String>,
    /// Year or decade from [`CatalogClient::years`] (`"2024"`, `"2010s"`),
    /// `None` = all years (Cinemeta's Newest: its newest year).
    pub year: Option<String>,
    /// Studio key from [`CatalogClient::studios`]; TMDB only.
    pub studio: Option<String>,
    /// Theme key from [`CatalogClient::themes`]; TMDB only.
    pub theme: Option<String>,
    /// Search text.
    pub keywords: Option<String>,
    /// UI language ("en").
    pub locale: String,
    /// Wanted audio language ("en").
    pub content_locale: String,
    /// Include titles that have no torrents in `content_locale`.
    pub show_all_languages: bool,
    /// Hide likely anime series in series discovery lists (ignored for movies
    /// and explicit keyword searches).
    pub hide_anime: bool,
    /// Maximum raw upstream pages a filtered series browse call may scan
    /// (`0` defaults to [`MAX_BROWSE_SCAN_PAGES`], clamped to `1..=MAX_BROWSE_SCAN_PAGES`).
    pub max_scan_pages: u32,
}

impl ListQuery {
    pub(crate) fn scan_budget(&self) -> u32 {
        let budget = if self.max_scan_pages == 0 {
            MAX_BROWSE_SCAN_PAGES
        } else {
            self.max_scan_pages
        };
        budget.clamp(1, MAX_BROWSE_SCAN_PAGES)
    }
}

impl Default for ListQuery {
    fn default() -> Self {
        Self {
            page: 1,
            limit: 50,
            sort: Sort::default(),
            descending: true,
            genre: None,
            year: None,
            studio: None,
            theme: None,
            keywords: None,
            locale: "en".into(),
            content_locale: "en".into(),
            show_all_languages: false,
            hide_anime: false,
            max_scan_pages: MAX_BROWSE_SCAN_PAGES,
        }
    }
}

/// A genre and how many titles it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Genre {
    /// Key to pass in [`ListQuery::genre`].
    pub key: String,
    /// Display name.
    pub title: String,
    /// Number of titles.
    pub count: u64,
}

/// Which catalog section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// `movies/…`
    Movies,
    /// `shows/…`
    Shows,
}

/// Titles of the list on this device that a search page may add.
const LISTED_TAKE: usize = 20;

/// What a query searches for; `None` for a browse page.
fn search_text(query: &ListQuery) -> Option<&str> {
    let text = query.keywords.as_deref()?.trim();
    (!text.is_empty()).then_some(text)
}

fn page_size(query: &ListQuery) -> usize {
    usize::try_from(query.limit).unwrap_or(usize::MAX).max(1)
}

/// A search has one page.
fn only_page<T>(items: Vec<T>) -> Page<T> {
    Page {
        items,
        next_page: None,
        filtered_out: 0,
        scanned_pages: 1,
        raw_ids: Vec::new(),
    }
}

/// Catalog API client. Cheap to clone? No: share it behind an `Arc`.
#[derive(Debug)]
pub struct CatalogClient {
    http: reqwest::Client,
    cache: Arc<ResponseCache>,
    cooldown: Arc<HostCooldown>,
    /// Tells which movies are not out yet.
    clock: Clock,
    stremio_base: RwLock<String>,
    /// Wikidata themes per title ("More Like This"), memory + disk.
    facets: Arc<wikidata::FacetStore>,
    /// What the Stremio catalog has said about when movies come out (TMDB
    /// keeps its own, see [`Self::releases`]).
    releases: KnownReleases,
    /// Built "More Like This" pools (movies).
    movie_pools: cinemeta::PoolCache<Movie>,
    /// Built "More Like This" pools (shows).
    show_pools: cinemeta::PoolCache<ShowSummary>,
    /// TMDB, when a token was given.
    tmdb: RwLock<Option<Arc<tmdb::TmdbProvider>>>,
    /// What new TMDB providers are built with ([`Self::set_tmdb_token`]).
    disk_cache_dir: Option<PathBuf>,
    /// TMDB API base for tests (`None` = the real API).
    tmdb_base: Option<String>,
    /// A custom catalog addon is set (it wins over TMDB).
    custom: AtomicBool,
    /// Bumped whenever the provider changes (screens reload their lists).
    generation: AtomicU64,
    /// The switch away from a rejected TMDB token was made.
    fell_back: AtomicBool,
    /// The titles the search answers from while someone types.
    titles: Arc<titles::TitleLists>,
}

impl CatalogClient {
    /// Client backed by the default public Stremio metadata catalog (`v3-cinemeta.strem.io`).
    pub fn new() -> Result<Self, CatalogError> {
        Self::with_options(None, None)
    }

    /// Client with an optional custom Stremio catalog base URL and optional
    /// persistent disk cache directory.
    pub fn with_options(
        catalog_base_url: Option<&str>,
        disk_cache_dir: Option<PathBuf>,
    ) -> Result<Self, CatalogError> {
        Self::with_tmdb(catalog_base_url, disk_cache_dir, None)
    }

    /// Client that uses TMDB when `tmdb_token` (a TMDB API Read Access Token)
    /// is given and no custom catalog addon is set; otherwise the Stremio
    /// catalog as [`Self::with_options`].
    pub fn with_tmdb(
        catalog_base_url: Option<&str>,
        disk_cache_dir: Option<PathBuf>,
        tmdb_token: Option<&str>,
    ) -> Result<Self, CatalogError> {
        Self::build(catalog_base_url, disk_cache_dir, tmdb_token, None)
    }

    /// Test-only constructor pointing the TMDB provider at a local canned HTTP
    /// server (used by offline end-to-end retrieval replay tests).
    #[doc(hidden)]
    pub fn with_tmdb_base(
        tmdb_token: &str,
        tmdb_base: &str,
        disk_cache_dir: Option<PathBuf>,
        audience_candidates: bool,
    ) -> Result<Self, CatalogError> {
        let mut client = Self::build(None, disk_cache_dir, Some(tmdb_token), Some(tmdb_base))?;
        // Before the client is shared this is the sole owner of its provider.
        if let Ok(Some(provider)) = client.tmdb.get_mut()
            && let Some(provider) = Arc::get_mut(provider)
        {
            provider.audience_candidates = audience_candidates;
        }
        Ok(client)
    }

    fn build(
        catalog_base_url: Option<&str>,
        disk_cache_dir: Option<PathBuf>,
        tmdb_token: Option<&str>,
        tmdb_base: Option<&str>,
    ) -> Result<Self, CatalogError> {
        let custom = catalog_base_url
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        let stremio_base = match catalog_base_url.map(str::trim).filter(|s| !s.is_empty()) {
            Some(url) => normalize_stremio_base_url(url)?,
            None => DEFAULT_CATALOG_BASE.to_owned(),
        };
        let http = net::client_builder().build()?;
        let facets = Arc::new(wikidata::FacetStore::new(
            disk_cache_dir.as_deref(),
            bundle::Bundle::get(),
        ));
        let clock = Clock::default();
        let tmdb = tmdb_token
            .and_then(|token| make_tmdb(&http, disk_cache_dir.clone(), tmdb_base, token, &clock));
        Ok(Self {
            clock,
            http,
            cache: Arc::new(ResponseCache::with_disk_dir(
                CACHE_TTL,
                CACHE_MAX_ENTRIES,
                disk_cache_dir.clone(),
            )),
            cooldown: Arc::new(HostCooldown::default()),
            stremio_base: RwLock::new(stremio_base),
            facets,
            releases: KnownReleases::default(),
            movie_pools: cinemeta::PoolCache::default(),
            show_pools: cinemeta::PoolCache::default(),
            tmdb: RwLock::new(tmdb),
            titles: Arc::new(titles::TitleLists::new(disk_cache_dir.as_deref())),
            disk_cache_dir,
            tmdb_base: tmdb_base.map(str::to_owned),
            custom: AtomicBool::new(custom),
            generation: AtomicU64::new(0),
            fell_back: AtomicBool::new(false),
        })
    }

    /// The clock that decides which movies are not out yet.
    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    /// Where metadata comes from right now.
    pub fn provider(&self) -> MetadataProvider {
        if self.custom.load(Ordering::Acquire) {
            MetadataProvider::CustomCatalog
        } else if self.active_tmdb().is_some() {
            MetadataProvider::Tmdb
        } else {
            MetadataProvider::Cinemeta
        }
    }

    /// Changes whenever [`Self::provider`] changes, so lists can be reloaded.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Whether TMDB rejected the built-in token in this run.
    pub fn tmdb_rejected(&self) -> bool {
        self.current_tmdb().is_some_and(|t| t.is_rejected())
    }

    /// Uses TMDB with `token` (a TMDB API Read Access Token) from now on, or
    /// the Stremio catalog with `None`. Lists reload ([`Self::generation`]
    /// changes) and a token rejected earlier gets a fresh start.
    pub fn set_tmdb_token(&self, token: Option<&str>) {
        let next = token.and_then(|token| {
            make_tmdb(
                &self.http,
                self.disk_cache_dir.clone(),
                self.tmdb_base.as_deref(),
                token,
                &self.clock,
            )
        });
        if let Some(next) = &next {
            next.releases.take_saved(&self.releases);
        }
        if let Ok(mut slot) = self.tmdb.write() {
            *slot = next;
        }
        self.fell_back.store(false, Ordering::Release);
        self.cache.clear_memory();
        self.movie_pools.clear();
        self.show_pools.clear();
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Asks TMDB whether `token` is accepted, without using it. `Ok(false)`:
    /// rejected; `Err`: TMDB could not be asked (network).
    pub async fn check_tmdb_token(&self, token: &str) -> Result<bool, CatalogError> {
        let base = self.tmdb_base.as_deref();
        match make_tmdb(&self.http, None, base, token, &self.clock) {
            Some(t) => t.verify().await,
            None => Ok(false),
        }
    }

    /// The TMDB provider set up, rejected or not.
    fn current_tmdb(&self) -> Option<Arc<tmdb::TmdbProvider>> {
        self.tmdb.read().ok().and_then(|t| t.clone())
    }

    /// Checks the TMDB token (when TMDB is in use) and switches to the
    /// Stremio catalog for the rest of the run if TMDB rejects it. A network
    /// failure changes nothing. Returns the provider afterwards.
    pub async fn verify_tmdb(&self) -> MetadataProvider {
        if let Some(t) = self.active_tmdb() {
            match t.verify().await {
                Ok(true) => {}
                Ok(false) => self.fall_back(),
                Err(e) => {
                    tracing::warn!(target: "phoenix_diag::catalog.tmdb::unavailable", "TMDB check failed: {e}")
                }
            }
        }
        self.provider()
    }

    /// TMDB, when it is the active provider.
    fn active_tmdb(&self) -> Option<Arc<tmdb::TmdbProvider>> {
        if self.custom.load(Ordering::Acquire) {
            return None;
        }
        self.current_tmdb().filter(|t| !t.is_rejected())
    }

    /// TMDB rejected the token: use the Stremio catalog from now on (once).
    fn fall_back(&self) {
        if !self.fell_back.swap(true, Ordering::AcqRel) {
            self.cache.clear_memory();
            self.movie_pools.clear();
            self.show_pools.clear();
            if let Some(t) = self.current_tmdb() {
                t.clear_memory();
            }
            self.generation.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// `Some(result)` to return from TMDB, or `None` to answer from the
    /// Stremio catalog because TMDB just rejected the token.
    fn tmdb_answer<T>(&self, t: &tmdb::TmdbProvider, result: T) -> Option<T> {
        if t.is_rejected() {
            self.fall_back();
            None
        } else {
            Some(result)
        }
    }

    /// How many requests got no answer so far ([`CatalogError::is_no_answer`]). Lists
    /// leave out what couldn't be loaded; when this moves while one comes back empty,
    /// there may well be something to show, and asking again soon can help.
    pub fn unanswered(&self) -> u64 {
        let tmdb = self.active_tmdb().map_or(0, |t| t.unanswered());
        self.cooldown.unanswered() + tmdb
    }

    /// Updates the active Stremio catalog base URL live (e.g. after saving
    /// Settings → Sources & Addons). Returns `true` if the canonical URL changed
    /// (clearing RAM caches while preserving URL-scoped disk cache files and
    /// per-host cooldowns).
    pub fn configure(&self, catalog_base_url: Option<&str>) -> Result<bool, CatalogError> {
        let stremio_base = match catalog_base_url.map(str::trim).filter(|s| !s.is_empty()) {
            Some(url) => normalize_stremio_base_url(url)?,
            None => DEFAULT_CATALOG_BASE.to_owned(),
        };
        let custom = catalog_base_url
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        let before = self.provider();
        self.custom.store(custom, Ordering::Release);
        if self.provider() != before {
            self.generation.fetch_add(1, Ordering::AcqRel);
        }
        let changed = self
            .stremio_base
            .read()
            .map(|cur| *cur != stremio_base)
            .unwrap_or(true);
        if !changed {
            return Ok(false);
        }
        if let Ok(mut cur) = self.stremio_base.write() {
            *cur = stremio_base;
        }
        self.cache.clear_memory();
        self.releases.clear();
        self.movie_pools.clear();
        self.show_pools.clear();
        Ok(true)
    }

    /// What the catalog in use has said so far about when movies come out.
    /// Copies learn along with it.
    pub fn releases(&self) -> KnownReleases {
        self.active_tmdb()
            .map_or_else(|| self.releases.clone(), |t| t.releases.clone())
    }

    /// Takes note of when a movie in the user's library was last said to come
    /// out ([`KnownReleases::note_saved`]), for whatever catalog is used.
    pub fn note_saved(
        &self,
        imdb_id: &str,
        release: (phoenix_core::Release, Option<u16>),
        from: phoenix_core::ReleaseSource,
    ) {
        let today = self.clock.today();
        let tmdb = self.current_tmdb();
        for record in tmdb.iter().map(|t| &t.releases).chain([&self.releases]) {
            record.note_saved(imdb_id, release, from, today);
        }
    }

    /// Takes note of the releases in a list of the Stremio catalog, then gives
    /// each movie what is known by now.
    fn settle_listed<'a>(&self, movies: impl Iterator<Item = &'a mut Movie>) {
        let today = self.clock.today();
        let mut movies: Vec<_> = movies.collect();
        for m in &movies {
            let id = MovieId::Imdb(&m.imdb_id);
            self.releases.note_list(id, m.release, m.year, today);
        }
        for movie in &mut movies {
            self.releases.settle(movie);
        }
    }

    /// [`Self::settle_listed`] of the movies in `pool`.
    fn settle_pool(&self, pool: &mut [ProfiledTitle]) {
        self.settle_listed(pool.iter_mut().filter_map(|p| match &mut p.title {
            Title::Movie(movie) => Some(movie),
            Title::Show(_) => None,
        }));
    }

    /// The same for the full details of a movie.
    fn settle_details(&self, movie: &mut Movie) {
        let id = MovieId::Imdb(&movie.imdb_id);
        let today = self.clock.today();
        self.releases
            .note_details(id, movie.release, movie.year, today);
        self.releases.settle(movie);
    }

    /// [`Self::settle_details`] of a title with its details, if it is a movie.
    fn settle_profiled(&self, mut title: ProfiledTitle) -> ProfiledTitle {
        if let Title::Movie(movie) = &mut title.title {
            self.settle_details(movie);
        }
        title
    }

    fn stremio_base(&self) -> String {
        self.stremio_base
            .read()
            .map(|b| b.clone())
            .unwrap_or_else(|_| DEFAULT_CATALOG_BASE.to_owned())
    }

    /// The titles on this device that fit `text`, best first, at most `limit`
    /// of each kind. Asks nobody. Empty until [`Self::load_titles`] has been at
    /// work, and with a custom catalog addon. Reads a file the first time: not
    /// for async code.
    pub fn search_titles(&self, text: &str, limit: usize) -> FoundTitles {
        match self.title_source() {
            Some(source) => self.titles.search(source, text, limit),
            None => FoundTitles::default(),
        }
    }

    fn title_source(&self) -> Option<titles::Source> {
        match self.provider() {
            MetadataProvider::Tmdb => Some(titles::Source::Tmdb),
            MetadataProvider::Cinemeta => Some(titles::Source::Cinemeta),
            MetadataProvider::CustomCatalog => None,
        }
    }

    /// Loads or renews what [`Self::search_titles`] searches, a few requests a
    /// second. A run that was cut short goes on where it stopped. Ends early
    /// when the metadata source changes.
    pub async fn load_titles(&self) -> Result<(), CatalogError> {
        let generation = self.generation();
        let wanted = || self.generation() == generation;
        let now = tmdb::now();
        if let Some(t) = self.active_tmdb() {
            let r = self
                .titles
                .load_tmdb(&t, now, titles::Pace::default(), wanted)
                .await;
            return self.tmdb_answer(&t, r).unwrap_or(Ok(()));
        }
        if self.provider() == MetadataProvider::CustomCatalog {
            return Ok(());
        }
        self.titles
            .load_cinemeta(
                &self.http,
                &self.cooldown,
                titles::CINEMETA_FEED,
                now,
                wanted,
            )
            .await
    }

    /// What the search page adds to the answer of the internet.
    async fn listed(&self, kind: ContentKind, text: &str) -> Vec<FoundTitle> {
        let Some(source) = self.title_source() else {
            return Vec::new();
        };
        let (titles, text) = (Arc::clone(&self.titles), text.to_owned());
        tokio::task::spawn_blocking(move || titles.search(source, &text, LISTED_TAKE).of(kind))
            .await
            .unwrap_or_default()
    }

    /// Asks the metadata source for movies that fit `text`, people's names
    /// included: at most `take`, best first. For when nothing on this device
    /// fits.
    pub async fn find_movies(&self, text: &str, take: usize) -> Result<Vec<Movie>, CatalogError> {
        self.find(phoenix_tmdb::Kind::Movie, text, take, Self::movies)
            .await
    }

    /// The same for series.
    pub async fn find_shows(
        &self,
        text: &str,
        take: usize,
    ) -> Result<Vec<ShowSummary>, CatalogError> {
        self.find(phoenix_tmdb::Kind::Tv, text, take, Self::shows)
            .await
    }

    async fn find<T: tmdb::map::FromDetails>(
        &self,
        kind: phoenix_tmdb::Kind,
        text: &str,
        take: usize,
        ask_catalog: impl AsyncFn(&Self, &ListQuery) -> Result<Page<T>, CatalogError>,
    ) -> Result<Vec<T>, CatalogError> {
        if let Some(t) = self.active_tmdb() {
            let r = t.find(kind, text, Vec::new(), take).await;
            if let Some(r) = self.tmdb_answer(&t, r) {
                return r;
            }
        }
        let query = ListQuery {
            keywords: Some(text.to_owned()),
            limit: u32::try_from(take).unwrap_or(u32::MAX),
            ..ListQuery::default()
        };
        Ok(ask_catalog(self, &query).await?.items)
    }

    /// The movie with this TMDB id, for a found title without an IMDb id.
    pub async fn movie_by_tmdb_id(&self, id: u64) -> Result<Movie, CatalogError> {
        self.by_tmdb_id(phoenix_tmdb::Kind::Movie, id).await
    }

    /// The show with this TMDB id, for a found title without an IMDb id.
    pub async fn show_by_tmdb_id(&self, id: u64) -> Result<ShowSummary, CatalogError> {
        self.by_tmdb_id(phoenix_tmdb::Kind::Tv, id).await
    }

    async fn by_tmdb_id<T: tmdb::map::FromDetails>(
        &self,
        kind: phoenix_tmdb::Kind,
        id: u64,
    ) -> Result<T, CatalogError> {
        let t = self.active_tmdb().ok_or(CatalogError::NotFound)?;
        let details = t.details(kind, id).await;
        self.tmdb_answer(&t, details)
            .ok_or(CatalogError::Unauthorized)?
            .and_then(|d| T::from_details(&d).ok_or(CatalogError::NotFound))
    }

    /// Lets [`Self::load_titles`] wait while a video plays.
    pub fn pause_titles(&self, paused: bool) {
        self.titles.pause(paused);
    }

    /// One page of movies from the configured Stremio catalog.
    pub async fn movies(&self, query: &ListQuery) -> Result<Page<Movie>, CatalogError> {
        let mut listed = match search_text(query) {
            Some(text) => self.listed(ContentKind::Movie, text).await,
            None => Vec::new(),
        };
        if let Some(t) = self.active_tmdb() {
            let kind = phoenix_tmdb::Kind::Movie;
            let r = match search_text(query) {
                Some(text) => t
                    .find(kind, text, listed, page_size(query))
                    .await
                    .map(only_page),
                None => t.list::<Movie>(kind, query).await,
            };
            if let Some(r) = self.tmdb_answer(&t, r) {
                return r;
            }
            listed = Vec::new();
        }
        let base = self.stremio_base();
        let mut page =
            cinemeta::fetch_movies(&self.http, &self.cache, &self.cooldown, &base, query).await?;
        let known = page
            .items
            .iter()
            .map(|m| (m.imdb_id.clone(), m.title.clone()));
        let more = titles::missing(search_text(query), known.collect(), listed);
        page.items
            .extend(more.into_iter().filter_map(cinemeta::listed_movie));
        self.settle_listed(page.items.iter_mut());
        Ok(page)
    }

    /// A single movie with its full metadata by IMDb id.
    pub async fn movie(&self, imdb_id: &str) -> Result<Movie, CatalogError> {
        let imdb_id = imdb_id.trim();
        if !is_valid_imdb_id(imdb_id) {
            return Err(CatalogError::NotFound);
        }
        if let Some(t) = self.active_tmdb() {
            let r = t.movie(imdb_id).await;
            if let Some(r) = self.tmdb_answer(&t, r) {
                return r;
            }
        }
        let base = self.stremio_base();
        let mut movie =
            cinemeta::fetch_movie(&self.http, &self.cache, &self.cooldown, &base, imdb_id).await?;
        self.settle_details(&mut movie);
        Ok(movie)
    }

    /// One page of shows from the configured Stremio catalog.
    pub async fn shows(&self, query: &ListQuery) -> Result<Page<ShowSummary>, CatalogError> {
        let mut listed = match search_text(query) {
            Some(text) => self.listed(ContentKind::Show, text).await,
            None => Vec::new(),
        };
        if let Some(t) = self.active_tmdb() {
            let kind = phoenix_tmdb::Kind::Tv;
            let r = match search_text(query) {
                Some(text) => t
                    .find(kind, text, listed, page_size(query))
                    .await
                    .map(only_page),
                None => t.list_shows(query).await,
            };
            if let Some(r) = self.tmdb_answer(&t, r) {
                return r;
            }
            listed = Vec::new();
        }
        let base = self.stremio_base();
        let mut page =
            cinemeta::fetch_shows(&self.http, &self.cache, &self.cooldown, &base, query).await?;
        let known = page
            .items
            .iter()
            .map(|s| (s.imdb_id.clone(), s.title.clone()));
        let more = titles::missing(search_text(query), known.collect(), listed);
        page.items
            .extend(more.into_iter().filter_map(cinemeta::listed_show));
        Ok(page)
    }

    /// A show with all episodes.
    pub async fn show(&self, imdb_id: &str) -> Result<Show, CatalogError> {
        let imdb_id = imdb_id.trim();
        if !is_valid_imdb_id(imdb_id) {
            return Err(CatalogError::NotFound);
        }
        let base = self.stremio_base();
        if let Some(t) = self.active_tmdb() {
            // Episodes come from the Stremio catalog: stream addons and the
            // watch history number episodes as it does (IMDb order), and TMDB
            // sometimes merges two-part episodes. TMDB supplies the rest.
            let listed = async {
                tokio::time::timeout(
                    CATALOG_EPISODES_BUDGET,
                    cinemeta::fetch_show(&self.http, &self.cache, &self.cooldown, &base, imdb_id),
                )
                .await
                .unwrap_or_else(|_| {
                    Err(CatalogError::Upstream("catalog episodes: timed out".into()))
                })
            };
            let (details, listed) = tokio::join!(t.show_with(imdb_id, false), listed);
            if let Some(details) = self.tmdb_answer(&t, details) {
                return match (details, listed) {
                    (Ok(show), Ok(listed)) if !listed.episodes.is_empty() => Ok(Show {
                        episodes: listed.episodes,
                        ..show
                    }),
                    (Ok(_), _) => {
                        tracing::warn!(
                            target: "phoenix_diag::catalog::unavailable",
                            "episode list unavailable; using TMDB's numbering"
                        );
                        let r = t.show(imdb_id).await;
                        self.tmdb_answer(&t, r)
                            .unwrap_or(Err(CatalogError::Unauthorized))
                    }
                    // TMDB doesn't know the show: the Stremio catalog's answer.
                    (Err(_), listed @ Ok(_)) => listed,
                    (Err(e), Err(_)) => Err(e),
                };
            }
        }
        cinemeta::fetch_show(&self.http, &self.cache, &self.cooldown, &base, imdb_id).await
    }

    /// The show as the Stremio catalog lists it (Cinemeta or the user's catalog
    /// addon): episodes in the numbering stream addons use, with no TMDB
    /// request. Disk-cached like [`Self::show`]'s episode list.
    pub async fn catalog_show(&self, imdb_id: &str) -> Result<Show, CatalogError> {
        let imdb_id = imdb_id.trim();
        if !is_valid_imdb_id(imdb_id) {
            return Err(CatalogError::NotFound);
        }
        let base = self.stremio_base();
        cinemeta::fetch_show(&self.http, &self.cache, &self.cooldown, &base, imdb_id).await
    }

    /// "More Like This" movies for `imdb_id`, best first (at most `limit`).
    ///
    /// Content-based: candidates come from every genre of the movie, its
    /// director's and lead actors' filmographies, its franchise and the
    /// best-known titles sharing its themes (Wikidata, `themes.rs`), scored on
    /// genre overlap, themes, shared people, year, rating and popularity
    /// (weights in `similar.rs`). IMDb ids in `exclude` (e.g. watched titles)
    /// are left out. Empty when nothing qualifies.
    pub async fn similar_movies(
        &self,
        imdb_id: &str,
        exclude: &HashSet<String>,
        limit: usize,
    ) -> Result<Vec<Movie>, CatalogError> {
        self.similar_movies_for(imdb_id, exclude, limit, &SimilarPreferences::default())
            .await
    }

    /// Ranks similar movies using local preferences without changing catalog requests.
    pub async fn similar_movies_for(
        &self,
        imdb_id: &str,
        exclude: &HashSet<String>,
        limit: usize,
        preferences: &SimilarPreferences,
    ) -> Result<Vec<Movie>, CatalogError> {
        self.similar(
            imdb_id,
            "movie",
            exclude,
            limit,
            Some(preferences),
            false,
            cinemeta::meta_to_movie,
        )
        .await
    }

    /// "More Like This" shows for `imdb_id`, best first (at most `limit`);
    /// same algorithm as [`Self::similar_movies`] with creators in place of directors.
    pub async fn similar_shows(
        &self,
        imdb_id: &str,
        exclude: &HashSet<String>,
        limit: usize,
    ) -> Result<Vec<ShowSummary>, CatalogError> {
        self.similar_shows_for(imdb_id, exclude, limit, &SimilarPreferences::default())
            .await
    }

    /// Ranks similar shows using local preferences without changing catalog requests.
    pub async fn similar_shows_for(
        &self,
        imdb_id: &str,
        exclude: &HashSet<String>,
        limit: usize,
        preferences: &SimilarPreferences,
    ) -> Result<Vec<ShowSummary>, CatalogError> {
        self.similar(
            imdb_id,
            "series",
            exclude,
            limit,
            Some(preferences),
            preferences.hide_anime,
            cinemeta::meta_to_show_summary,
        )
        .await
    }

    /// [`Self::similar_movies`] for a title taken from the user's history (a
    /// "Because you watched" rail nobody opened): uses only the themes this
    /// device already knows, so Wikidata never learns what the user watched.
    pub async fn similar_movies_from_history(
        &self,
        imdb_id: &str,
        exclude: &HashSet<String>,
        limit: usize,
    ) -> Result<Vec<Movie>, CatalogError> {
        self.similar(
            imdb_id,
            "movie",
            exclude,
            limit,
            None,
            false,
            cinemeta::meta_to_movie,
        )
        .await
    }

    /// [`Self::similar_shows`] for a title taken from the user's history; see
    /// [`Self::similar_movies_from_history`].
    pub async fn similar_shows_from_history(
        &self,
        imdb_id: &str,
        exclude: &HashSet<String>,
        limit: usize,
    ) -> Result<Vec<ShowSummary>, CatalogError> {
        self.similar_shows_from_history_for(imdb_id, exclude, limit, false)
            .await
    }

    /// [`Self::similar_shows_from_history`] honoring `hide_anime` before final
    /// truncation while keeping history privacy (`local_only: true`).
    pub async fn similar_shows_from_history_for(
        &self,
        imdb_id: &str,
        exclude: &HashSet<String>,
        limit: usize,
        hide_anime: bool,
    ) -> Result<Vec<ShowSummary>, CatalogError> {
        self.similar(
            imdb_id,
            "series",
            exclude,
            limit,
            None,
            hide_anime,
            cinemeta::meta_to_show_summary,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn similar<T: cinemeta::DiscoveryEligible + Clone + Send + Sync + 'static>(
        &self,
        imdb_id: &str,
        kind: &'static str,
        exclude: &HashSet<String>,
        limit: usize,
        preferences: Option<&SimilarPreferences>,
        hide_anime: bool,
        convert: fn(cinemeta::CinemetaMeta) -> Option<T>,
    ) -> Result<Vec<T>, CatalogError>
    where
        Self: PoolsFor<T>,
    {
        let imdb_id = imdb_id.trim();
        if !is_valid_imdb_id(imdb_id) {
            return Err(CatalogError::NotFound);
        }
        if let Some(t) = self.active_tmdb() {
            let content = if kind == "movie" {
                ContentKind::Movie
            } else {
                ContentKind::Show
            };
            let r = <Self as PoolsFor<T>>::tmdb_similar(
                &t,
                content,
                imdb_id,
                exclude,
                limit,
                preferences,
                hide_anime,
            )
            .await;
            if let Some(r) = self.tmdb_answer(&t, r) {
                return r;
            }
        }
        let base = self.stremio_base();
        let ctx = cinemeta::SimilarCtx {
            http: &self.http,
            cache: &self.cache,
            cooldown: &self.cooldown,
            facets: &self.facets,
            pools: self.pools(),
            local_only: preferences.is_none(),
            preferences,
            hide_anime,
            today: self.clock.today(),
            releases: &self.releases,
        };
        cinemeta::similar_titles(&ctx, &base, kind, imdb_id, exclude, limit, convert).await
    }

    /// Whether the details of a listed title could still say that it isn't out
    /// on `today`. With TMDB every title comes from its details.
    pub fn day_is_open(&self, title: &Title, today: phoenix_core::Day) -> bool {
        matches!(title, Title::Movie(m) if m.release.is_open(m.year, today))
            && self.provider() != MetadataProvider::Tmdb
    }

    /// What this device already knows about each of `ids` beyond its Cinemeta
    /// details. Asks no one, so it is safe for personal features: Wikidata
    /// never learns the user's history or picks. Empty with TMDB, whose
    /// profiles have it all from the start.
    pub async fn local_facts(
        &self,
        ids: &[String],
    ) -> std::collections::HashMap<String, LocalFacts> {
        if self.active_tmdb().is_some() {
            return std::collections::HashMap::new();
        }
        let known = wikidata::known_facts(&self.facets, ids).await;
        ids.iter()
            .map(|id| {
                let facts = known.get(id);
                let editions = facts.and_then(|f| f.editions);
                let local = LocalFacts {
                    themes: facts.map_or_else(HashSet::new, |f| themes::profile_keys(&f.facets)),
                    popularity: facts::as_votes(editions.unwrap_or(facts::LITTLE_KNOWN)),
                };
                (id.clone(), local)
            })
            .collect()
    }

    /// The best-known titles most like the ones a viewer likes (IMDb ids,
    /// favourites first), without `seen`: [`Self::taste_titles`] for Cinemeta.
    /// Searches only the facts that come with the app, so nobody learns what
    /// the viewer likes. Empty with TMDB.
    pub async fn local_taste_titles(
        &self,
        kind: ContentKind,
        liked: &[String],
        seen: &HashSet<String>,
    ) -> Vec<String> {
        let Some(bundle) = self.facets.bundle() else {
            return Vec::new();
        };
        if self.active_tmdb().is_some() {
            return Vec::new();
        }
        let mut known = wikidata::known_facts(&self.facets, liked).await;
        let liked: Vec<_> = liked
            .iter()
            .filter_map(|id| known.remove(id))
            .filter(|f| !f.facets.is_empty())
            .take(LOCAL_ANCHORS)
            .collect();
        bundle.like_favourites(&liked, kind == ContentKind::Show, seen, LOCAL_TITLES)
    }

    /// Titles that share the most distinctive subjects with the ones a viewer
    /// likes (`anchors`, each with its own kind, favourites first; a series can
    /// lead to movies and the other way round) or are about the `subjects`
    /// that stand out in the whole library (theme keys, 0 to 1), without `seen`.
    /// What `signals` has switched off doesn't choose between them.
    /// TMDB only, which is asked for the subjects; [`Self::local_taste_titles`]
    /// does this for Cinemeta.
    pub async fn taste_titles(
        &self,
        kind: ContentKind,
        anchors: &[(ContentKind, String)],
        subjects: &[(String, f32)],
        seen: &std::collections::HashSet<String>,
        signals: RetrievalSignals,
    ) -> Vec<ProfiledTitle> {
        match self.active_tmdb() {
            Some(t) => t.taste_titles(kind, anchors, subjects, seen, signals).await,
            None => Vec::new(),
        }
    }

    /// How telling each of these themes is, 0 to 1: a rare subject says more
    /// about a taste than a common one. Counted by TMDB, or with Cinemeta among
    /// the titles in the facts that come with the app. Looks nothing up.
    pub fn theme_weights<'a>(
        &self,
        kind: ContentKind,
        keys: impl Iterator<Item = &'a String>,
    ) -> ThemeWeights {
        if let Some(t) = self.active_tmdb() {
            return t.theme_weights(tmdb::kind_of(kind), keys).into();
        }
        self.facets.bundle().map_or_else(Default::default, |b| {
            b.theme_weights(kind == ContentKind::Show, keys)
        })
    }

    /// How much people in general watch titles about each of these themes, to
    /// see which ones stand out in a library. Only comparable with each other
    /// and only for themes already counted ([`Self::count_subject`], or the
    /// facts that come with the app). Looks nothing up.
    pub fn theme_fame<'a>(
        &self,
        kind: ContentKind,
        keys: impl Iterator<Item = &'a String>,
    ) -> std::collections::HashMap<String, f32> {
        if let Some(t) = self.active_tmdb() {
            return t.theme_fame(tmdb::kind_of(kind), keys);
        }
        self.facets.bundle().map_or_else(Default::default, |b| {
            b.theme_fame(kind == ContentKind::Show, keys)
        })
    }

    /// Asks TMDB how many titles are about a theme, unless that is known.
    /// `example` is a title (IMDb id) that has it.
    pub async fn count_subject(
        &self,
        kind: ContentKind,
        key: &str,
        example: &str,
    ) -> Result<(), CatalogError> {
        match self.active_tmdb() {
            Some(t) => t.count_subject(tmdb::kind_of(kind), key, example).await,
            None => Ok(()),
        }
    }

    /// Whether [`Self::count_subject`] has nothing to ask, as always with
    /// Cinemeta.
    pub fn subject_counted(&self, kind: ContentKind, key: &str) -> bool {
        self.active_tmdb()
            .is_none_or(|t| t.subject_counted(tmdb::kind_of(kind), key))
    }

    /// What [`Self::count_subject`] found for these themes, to be saved.
    pub fn subject_facts<'a>(
        &self,
        kind: ContentKind,
        keys: impl Iterator<Item = &'a String>,
    ) -> Vec<SubjectFacts> {
        self.active_tmdb()
            .map_or_else(Vec::new, |t| t.subject_facts(tmdb::kind_of(kind), keys))
    }

    /// The active source's own id of a title this run has seen, to save with
    /// the user's library. `None` with Cinemeta, which lists by IMDb id.
    pub fn source_id(&self, kind: ContentKind, imdb_id: &str) -> Option<u64> {
        self.active_tmdb()?.known_id(tmdb::kind_of(kind), imdb_id)
    }

    /// Takes back the saved [`Self::source_id`]s of the whole library (in place
    /// of earlier ones), so [`Self::taste_titles`] leaves those titles out from
    /// the start. Never used to look a title up.
    pub fn set_library_ids(&self, ids: impl IntoIterator<Item = (ContentKind, String, u64)>) {
        if let Some(t) = self.active_tmdb() {
            t.set_library_ids(
                ids.into_iter()
                    .map(|(kind, imdb, id)| ((tmdb::kind_of(kind), imdb), id))
                    .collect(),
            );
        }
    }

    /// Takes back saved [`Self::subject_facts`].
    pub fn learn_subjects(&self, facts: &[SubjectFacts]) {
        if let Some(t) = self.active_tmdb() {
            t.learn_subjects(facts);
        }
    }

    /// Looks up, in the background, the themes of titles the user is looking
    /// at (a browse page, a rail), so opening one of them shows "More Like
    /// This" without waiting for Wikidata. Remembered titles cost nothing;
    /// must be called inside a Tokio runtime.
    pub fn prefetch_themes(&self, imdb_ids: &[String], kind: ContentKind) {
        // TMDB titles are listed with their keywords already.
        if self.active_tmdb().is_some() {
            return;
        }
        let ids: Vec<String> = imdb_ids
            .iter()
            .map(|id| id.trim())
            .filter(|id| is_valid_imdb_id(id))
            .map(str::to_owned)
            .collect();
        if ids.is_empty() {
            return;
        }
        let ctx = wikidata::Ctx {
            http: self.http.clone(),
            cache: Arc::clone(&self.cache),
            cooldown: Arc::clone(&self.cooldown),
            store: Arc::clone(&self.facets),
        };
        let kind = match kind {
            ContentKind::Movie => "movie",
            ContentKind::Show => "series",
        };
        wikidata::prefetch(ctx, ids, kind);
    }

    /// One discovery listing with ranking metadata (best effort: a failing
    /// source yields an empty list).
    pub async fn discover(&self, kind: ContentKind, source: &DiscoverSource) -> Vec<ProfiledTitle> {
        if let Some(t) = self.active_tmdb() {
            let r = t.discover(kind, source).await;
            if let Some(r) = self.tmdb_answer(&t, r) {
                return r;
            }
        }
        let base = self.stremio_base();
        let mut titles =
            discover::discover(&self.http, &self.cache, &self.cooldown, &base, kind, source).await;
        self.settle_pool(&mut titles);
        titles
    }

    /// Full metadata (genres, credits, rating, popularity, release date) for one title.
    pub async fn profiled_title(
        &self,
        kind: ContentKind,
        imdb_id: &str,
    ) -> Result<ProfiledTitle, CatalogError> {
        let imdb_id = imdb_id.trim();
        if !is_valid_imdb_id(imdb_id) {
            return Err(CatalogError::NotFound);
        }
        if let Some(t) = self.active_tmdb() {
            let r = t.profiled_title(kind, imdb_id).await;
            if let Some(r) = self.tmdb_answer(&t, r) {
                return r;
            }
        }
        let base = self.stremio_base();
        discover::profiled_title(
            &self.http,
            &self.cache,
            &self.cooldown,
            &base,
            kind,
            imdb_id,
        )
        .await
        .map(|title| self.settle_profiled(title))
    }

    /// Cache-only read of a title's full metadata (memory and disk cache; never
    /// touches the network or host cooldowns).
    pub async fn cached_profiled_title(
        &self,
        kind: ContentKind,
        imdb_id: &str,
    ) -> Option<ProfiledTitle> {
        let imdb_id = imdb_id.trim();
        if !is_valid_imdb_id(imdb_id) {
            return None;
        }
        if let Some(t) = self.active_tmdb() {
            return t.cached_profiled_title(kind, imdb_id).await;
        }
        let base = self.stremio_base();
        discover::cached_profiled_title(&self.cache, &base, kind, imdb_id)
            .await
            .map(|title| self.settle_profiled(title))
    }

    /// Full metadata for many titles (at most 6 requests in flight); titles
    /// that fail are skipped, order follows `ids`.
    pub async fn profiled_titles(&self, kind: ContentKind, ids: &[String]) -> Vec<ProfiledTitle> {
        self.profiled_titles_until(kind, ids, None).await
    }

    /// Like [Self::profiled_titles], returning completed profiles at the
    /// optional deadline. Callers must not negative-cache the missing IDs.
    pub async fn profiled_titles_until(
        &self,
        kind: ContentKind,
        ids: &[String],
        deadline: Option<tokio::time::Instant>,
    ) -> Vec<ProfiledTitle> {
        if let Some(t) = self.active_tmdb() {
            let r = t.profiled_titles(kind, ids, deadline).await;
            if let Some(r) = self.tmdb_answer(&t, r) {
                return r;
            }
        }
        let base = self.stremio_base();
        discover::profiled_titles(
            &self.http,
            &self.cache,
            &self.cooldown,
            &base,
            kind,
            ids,
            deadline,
        )
        .await
        .into_iter()
        .map(|title| self.settle_profiled(title))
        .collect()
    }

    /// The collection a movie belongs to, with all its parts (TMDB only;
    /// `None` in Legacy mode and for a movie without one).
    pub async fn movie_collection(
        &self,
        imdb_id: &str,
    ) -> Result<Option<MovieCollection>, CatalogError> {
        let Some(t) = self.active_tmdb() else {
            return Ok(None);
        };
        match t.movie_collection(imdb_id).await {
            Err(CatalogError::NotFound) => Ok(None),
            other => other,
        }
    }

    /// Home "Hidden gems" (TMDB only; empty in Legacy mode). Titles in
    /// `history` and `exclude` are never shown.
    pub async fn hidden_gems(
        &self,
        history: &[TasteTitle],
        exclude: &HashSet<String>,
        now_unix: i64,
        limit: usize,
    ) -> Vec<Movie> {
        let Some(t) = self.active_tmdb() else {
            return Vec::new();
        };
        let r = t.hidden_gems(history, exclude, now_unix, limit).await;
        self.tmdb_answer(&t, r).unwrap_or_default()
    }

    /// Qualified Home "Hidden gems" candidates with full profiles for ranking
    /// by `phoenix-recommend` (TMDB only; empty with zero requests in Legacy).
    pub async fn hidden_gem_candidates(
        &self,
        top_genres: &[String],
        exclude: &HashSet<String>,
        now_unix: i64,
        limit: usize,
    ) -> Vec<(TitleProfile, Movie)> {
        let Some(t) = self.active_tmdb() else {
            return Vec::new();
        };
        let r = t
            .hidden_gem_candidates(top_genres, exclude, now_unix, limit)
            .await;
        self.tmdb_answer(&t, r).unwrap_or_default()
    }

    /// Cached IMDb IDs from TMDB's `/recommendations` page for `imdb_id`
    /// (strictly cache-only, zero network requests; always empty in Legacy).
    pub async fn cached_tmdb_recommendations(
        &self,
        kind: ContentKind,
        imdb_id: &str,
    ) -> Vec<String> {
        let Some(t) = self.active_tmdb() else {
            return Vec::new();
        };
        t.cached_recommendation_titles(kind, imdb_id).await
    }

    /// Home "New Releases": popular titles released in the last ~5 months
    /// (never upcoming ones), freshest hits first. `now_unix` = current time.
    pub async fn new_releases(&self, kind: ContentKind, now_unix: i64, limit: usize) -> Vec<Title> {
        if let Some(t) = self.active_tmdb() {
            let r = t.new_releases(kind, now_unix, limit).await;
            if let Some(r) = self.tmdb_answer(&t, r) {
                return r;
            }
        }
        let base = self.stremio_base();
        let year = discover::year_of(now_unix);
        let mut sources = vec![
            DiscoverSource::Popular {
                genre: None,
                page: 1,
            },
            DiscoverSource::Popular {
                genre: None,
                page: 2,
            },
            DiscoverSource::Popular {
                genre: None,
                page: 3,
            },
            DiscoverSource::NewIn { year, page: 1 },
            DiscoverSource::NewIn { year, page: 2 },
        ];
        // Early in the year, last year's releases are still "new".
        let last_year_cutoff = now_unix - discover::NEW_RELEASE_WINDOW_DAYS * 86_400;
        if discover::year_of(last_year_cutoff) < year {
            sources.push(DiscoverSource::NewIn {
                year: year.saturating_sub(1),
                page: 1,
            });
        }
        let mut set = tokio::task::JoinSet::new();
        for src in sources {
            let http = self.http.clone();
            let cache = Arc::clone(&self.cache);
            let cooldown = Arc::clone(&self.cooldown);
            let base = base.clone();
            set.spawn(async move {
                discover::discover(&http, &cache, &cooldown, &base, kind, &src).await
            });
        }
        let mut pool = Vec::new();
        while let Some(joined) = set.join_next().await {
            if let Ok(items) = joined {
                pool.extend(items);
            }
        }
        self.settle_pool(&mut pool);
        discover::rank_new_releases(pool, now_unix, limit)
    }

    /// Home "Top Rated on IMDb": well-voted classics ordered by real IMDb rating.
    ///
    /// Draws from cached Stremio catalog pages (`Popular` + `Featured`), so it
    /// needs no `/meta` hydration requests.
    pub async fn top_rated_movies(&self, now_unix: i64, limit: usize) -> Vec<Movie> {
        if let Some(t) = self.active_tmdb() {
            let r = t.top_rated_movies(now_unix, limit).await;
            if let Some(r) = self.tmdb_answer(&t, r) {
                return r;
            }
        }
        let base = self.stremio_base();
        let mut pool = Vec::new();
        {
            let this_year = discover::year_of(now_unix);
            let sources = [
                DiscoverSource::Popular {
                    genre: None,
                    page: 1,
                },
                DiscoverSource::Popular {
                    genre: None,
                    page: 2,
                },
                DiscoverSource::Popular {
                    genre: None,
                    page: 3,
                },
                DiscoverSource::Popular {
                    genre: None,
                    page: 4,
                },
                DiscoverSource::Featured { page: 1 },
                DiscoverSource::Featured { page: 2 },
            ];
            let mut set = tokio::task::JoinSet::new();
            for src in sources {
                let http = self.http.clone();
                let cache = Arc::clone(&self.cache);
                let cooldown = Arc::clone(&self.cooldown);
                let base = base.clone();
                set.spawn(async move {
                    discover::discover(&http, &cache, &cooldown, &base, ContentKind::Movie, &src)
                        .await
                });
            }
            while let Some(joined) = set.join_next().await {
                if let Ok(items) = joined {
                    pool.extend(
                        items
                            .into_iter()
                            .filter(|p| p.profile.year.is_some_and(|y| y < this_year)),
                    );
                }
            }
        }
        self.settle_pool(&mut pool);
        discover::rank_top_rated(pool, limit)
            .into_iter()
            .filter_map(|t| match t {
                Title::Movie(m) => Some(m),
                Title::Show(_) => None,
            })
            .collect()
    }

    /// The browse year menu for a section, newest first. Cinemeta: the years
    /// its Newest list offers (empty without one). TMDB: the last ten years,
    /// then decades (`"2010s"`), for every sort.
    pub async fn years(&self, section: Section) -> Result<Vec<String>, CatalogError> {
        if self.active_tmdb().is_some() {
            return Ok(tmdb::years_now());
        }
        let base = self.stremio_base();
        let kind = match section {
            Section::Movies => "movie",
            Section::Shows => "series",
        };
        cinemeta::fetch_years(&self.http, &self.cache, &self.cooldown, &base, kind).await
    }

    /// The Studio menu for a section (TMDB only; empty with Cinemeta).
    #[must_use]
    pub fn studios(&self, section: Section) -> Vec<Studio> {
        if self.active_tmdb().is_none() {
            return Vec::new();
        }
        tmdb::studio_list(match section {
            Section::Movies => phoenix_tmdb::Kind::Movie,
            Section::Shows => phoenix_tmdb::Kind::Tv,
        })
    }

    /// The themes to browse by, by key (TMDB only; empty with Cinemeta).
    #[must_use]
    pub fn themes(&self) -> Vec<Theme> {
        if self.active_tmdb().is_none() {
            return Vec::new();
        }
        tmdb::theme_list()
    }

    /// Genres for a section.
    pub async fn genres(
        &self,
        section: Section,
        _content_locale: &str,
    ) -> Result<Vec<Genre>, CatalogError> {
        if self.active_tmdb().is_some() {
            return Ok(tmdb::genre_list(section));
        }
        Ok(cinemeta::default_genres(section))
    }
}

/// The "More Like This" pool cache for one result type.
trait PoolsFor<T> {
    fn pools(&self) -> &cinemeta::PoolCache<T>;

    /// "More Like This" of this result type on TMDB.
    #[allow(clippy::too_many_arguments)]
    async fn tmdb_similar(
        t: &Arc<tmdb::TmdbProvider>,
        kind: ContentKind,
        imdb_id: &str,
        exclude: &HashSet<String>,
        limit: usize,
        preferences: Option<&SimilarPreferences>,
        hide_anime: bool,
    ) -> Result<Vec<T>, CatalogError>;
}

impl PoolsFor<Movie> for CatalogClient {
    fn pools(&self) -> &cinemeta::PoolCache<Movie> {
        &self.movie_pools
    }

    async fn tmdb_similar(
        t: &Arc<tmdb::TmdbProvider>,
        kind: ContentKind,
        imdb_id: &str,
        exclude: &HashSet<String>,
        limit: usize,
        preferences: Option<&SimilarPreferences>,
        _hide_anime: bool,
    ) -> Result<Vec<Movie>, CatalogError> {
        t.similar_with_hide(
            kind,
            imdb_id,
            exclude,
            limit,
            preferences,
            false,
            &t.movie_pools,
        )
        .await
    }
}

impl PoolsFor<ShowSummary> for CatalogClient {
    fn pools(&self) -> &cinemeta::PoolCache<ShowSummary> {
        &self.show_pools
    }

    async fn tmdb_similar(
        t: &Arc<tmdb::TmdbProvider>,
        kind: ContentKind,
        imdb_id: &str,
        exclude: &HashSet<String>,
        limit: usize,
        preferences: Option<&SimilarPreferences>,
        hide_anime: bool,
    ) -> Result<Vec<ShowSummary>, CatalogError> {
        t.similar_with_hide(
            kind,
            imdb_id,
            exclude,
            limit,
            preferences,
            hide_anime,
            &t.show_pools,
        )
        .await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod provider_tests {
    use super::*;
    use crate::tmdb::test_server::{Canned, start};

    #[test]
    fn custom_addon_wins_over_token() {
        let c = CatalogClient::with_tmdb(Some("https://catalog.example.test"), None, Some("eyJx"))
            .unwrap();
        assert_eq!(c.provider(), MetadataProvider::CustomCatalog);
        c.configure(None).unwrap();
        assert_eq!(c.provider(), MetadataProvider::Tmdb);
        assert_eq!(c.generation(), 1);
        c.configure(Some("https://catalog.example.test")).unwrap();
        assert_eq!(c.provider(), MetadataProvider::CustomCatalog);
        assert_eq!(c.generation(), 2);
    }

    #[test]
    fn no_token_is_cinemeta() {
        for token in [None, Some(""), Some("   ")] {
            let c = CatalogClient::with_tmdb(None, None, token).unwrap();
            assert_eq!(c.provider(), MetadataProvider::Cinemeta);
            assert!(!c.tmdb_rejected());
        }
    }

    #[tokio::test]
    async fn unauthorized_switches_backend_once() {
        let canned = Arc::new(Canned {
            routes: vec![(
                "/3/".into(),
                401,
                r#"{"status_code":7,"success":false}"#.into(),
            )],
            ..Canned::default()
        });
        let base = start(Arc::clone(&canned)).await;
        let c = CatalogClient::build(None, None, Some("eyJx"), Some(&base)).unwrap();
        // The Stremio catalog answers from the same fake server (404 → empty).
        if let Ok(mut b) = c.stremio_base.write() {
            *b = base.trim_end_matches("/3").to_owned();
        }
        assert_eq!(c.provider(), MetadataProvider::Tmdb);
        let src = DiscoverSource::Popular {
            genre: None,
            page: 1,
        };
        assert!(c.discover(ContentKind::Movie, &src).await.is_empty());
        assert_eq!(c.provider(), MetadataProvider::Cinemeta);
        assert!(c.tmdb_rejected());
        assert_eq!(c.generation(), 1);
        let asked = canned.asked.lock().unwrap().clone();
        assert!(
            asked.iter().any(|a| a.starts_with("/catalog/")),
            "{asked:?}"
        );
        // Later calls go straight to the Stremio catalog; no second switch.
        c.discover(ContentKind::Movie, &src).await;
        assert_eq!(c.verify_tmdb().await, MetadataProvider::Cinemeta);
        assert_eq!(c.generation(), 1);
    }

    /// A client on TMDB whose Stremio catalog is the same fake server.
    async fn tmdb_and_catalog(routes: Vec<(&str, u16, String)>) -> CatalogClient {
        let canned = Arc::new(Canned {
            routes: routes
                .into_iter()
                .map(|(p, s, b)| (p.to_owned(), s, b))
                .collect(),
            ..Canned::default()
        });
        let base = start(Arc::clone(&canned)).await;
        let c = CatalogClient::build(None, None, Some("eyJx"), Some(&base)).unwrap();
        if let Ok(mut b) = c.stremio_base.write() {
            *b = base.trim_end_matches("/3").to_owned();
        }
        c
    }

    /// A client with a title list on disk, for TMDB or the Stremio catalog.
    async fn with_titles(
        name: &str,
        token: Option<&str>,
        file: &str,
        rows: &str,
        routes: Vec<(&str, String)>,
    ) -> (CatalogClient, PathBuf) {
        let dir = std::env::temp_dir().join(format!("phoenix-find-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("titles")).unwrap();
        let kept = format!(
            r#"{{"version":1,"parts":[{{"name":"a","shows":false,"loaded":1,"rows":[{rows}]}}]}}"#
        );
        std::fs::write(dir.join("titles").join(file), kept).unwrap();
        let canned = Arc::new(Canned {
            routes: routes
                .into_iter()
                .map(|(p, b)| (p.to_owned(), 200, b))
                .collect(),
            ..Canned::default()
        });
        let base = start(canned).await;
        let c = CatalogClient::build(None, Some(dir.clone()), token, Some(&base)).unwrap();
        if let Ok(mut b) = c.stremio_base.write() {
            *b = base.trim_end_matches("/3").to_owned();
        }
        (c, dir)
    }

    fn search_for(text: &str) -> ListQuery {
        ListQuery {
            keywords: Some(text.into()),
            ..ListQuery::default()
        }
    }

    fn movie_titles(movies: &[Movie]) -> Vec<&str> {
        movies.iter().map(|m| m.title.as_str()).collect()
    }

    #[tokio::test]
    async fn a_search_on_tmdb_adds_the_titles_on_the_device() {
        let details = |id: u32, title: &str| {
            format!(r#"{{"id":{id},"imdb_id":"tt000000{id}","title":"{title}"}}"#)
        };
        let nothing = || r#"{"page":1,"results":[]}"#.to_owned();
        let one = r#"{"page":1,"results":[{"id":1,"title":"Sintel","vote_count":900}]}"#;
        let (c, dir) = with_titles(
            "tmdb",
            Some("eyJx"),
            "tmdb.json",
            r#"{"d":1,"t":"Sintel","f":3.0},{"d":2,"t":"Sintel Returns","f":2.0},{"d":4,"t":"Nothing There","f":1.0}"#,
            vec![
                ("/3/search/", nothing()),
                ("~/3/search/movie query=sintel", one.into()),
                ("/3/movie/1", details(1, "Sintel")),
                ("/3/movie/2", details(2, "Sintel Returns")),
            ],
        )
        .await;
        let page = c.movies(&search_for("sintel")).await.unwrap();
        assert_eq!(movie_titles(&page.items), ["Sintel", "Sintel Returns"]);
        assert_eq!(page.next_page, None);
        // TMDB knows no typos.
        let page = c.movies(&search_for("sintle retruns")).await.unwrap();
        assert_eq!(movie_titles(&page.items), ["Sintel Returns"]);
        assert!(c.find_movies("sintle", 4).await.unwrap().is_empty());
        assert_eq!(
            movie_titles(&c.find_movies("sintel", 4).await.unwrap()),
            ["Sintel"]
        );

        let found = c.search_titles("sint", 4);
        assert_eq!(found.movies.len(), 2);
        let id = found.movies[0].title.tmdb_id.unwrap();
        assert_eq!(c.movie_by_tmdb_id(id).await.unwrap().imdb_id, "tt0000001");
        assert!(c.movie_by_tmdb_id(4).await.unwrap_err().is_missing_title());

        // Other titles once the source changes, and no themes.
        assert!(!c.themes().is_empty());
        c.set_tmdb_token(None);
        assert!(c.search_titles("sint", 4).movies.is_empty());
        assert!(c.themes().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn titles_whose_details_fail_are_an_error_not_an_empty_answer() {
        let rows =
            r#"{"page":1,"total_pages":3,"results":[{"id":1,"title":"Sintel","vote_count":900}]}"#;
        let c = tmdb_and_catalog(vec![
            ("/3/search/person", 200, r#"{"page":1,"results":[]}"#.into()),
            ("/3/search/movie", 200, rows.into()),
            ("/3/discover/movie", 200, rows.into()),
            ("/3/movie/1", 503, String::new()),
        ])
        .await;
        assert!(c.find_movies("sintel", 4).await.is_err(), "while typing");
        assert!(
            c.movies(&search_for("sintel")).await.is_err(),
            "search page"
        );
        assert!(c.movies(&ListQuery::default()).await.is_err(), "browse");
    }

    #[tokio::test]
    async fn titles_without_an_imdb_id_are_an_empty_answer() {
        let rows = r#"{"page":1,"results":[{"id":1,"title":"Sintel"},{"id":2,"title":"Gone"}]}"#;
        let c = tmdb_and_catalog(vec![
            ("/3/search/person", 200, r#"{"page":1,"results":[]}"#.into()),
            ("/3/search/movie", 200, rows.into()),
            ("/3/movie/1", 200, r#"{"id":1,"title":"Sintel"}"#.into()),
            ("/3/movie/2", 404, String::new()),
        ])
        .await;
        assert!(c.find_movies("sintel", 4).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_search_on_cinemeta_adds_the_titles_on_the_device() {
        let metas = r#"{"metas":[{"id":"tt0000001","type":"movie","name":"Sintel"}]}"#;
        let (c, dir) = with_titles(
            "cinemeta",
            None,
            "cinemeta.json",
            r#"{"i":"tt0000001","t":"Sintel","f":3.0},{"i":"tt0000002","t":"Sintel Returns","y":2024,"f":2.0},{"i":"tt0000003","t":"Sintem","f":1.0}"#,
            vec![
                ("~/catalog/movie search=sintel", metas.into()),
                ("/catalog/", r#"{"metas":[]}"#.into()),
            ],
        )
        .await;
        let page = c.movies(&search_for("sintel")).await.unwrap();
        assert_eq!(movie_titles(&page.items), ["Sintel", "Sintel Returns"]);
        assert_eq!(page.items[1].year, Some(2024));
        let typo = c.movies(&search_for("sintle")).await.unwrap();
        assert_eq!(
            movie_titles(&typo.items),
            ["Sintel", "Sintel Returns", "Sintem"]
        );
        // A browse page stays as it is.
        assert!(
            c.movies(&ListQuery::default())
                .await
                .unwrap()
                .items
                .is_empty()
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_theme_without_titles_of_a_kind_is_an_empty_page() {
        let c = tmdb_and_catalog(vec![
            (
                "~/discover/movie with_keywords=15097",
                200,
                r#"{"page":1,"results":[{"id":1,"title":"Jaws"}]}"#.into(),
            ),
            (
                "/3/movie/1",
                200,
                r#"{"id":1,"imdb_id":"tt0000001","title":"Jaws"}"#.into(),
            ),
        ])
        .await;
        let shark = ListQuery {
            theme: Some("shark".into()),
            ..ListQuery::default()
        };
        assert_eq!(
            movie_titles(&c.movies(&shark).await.unwrap().items),
            ["Jaws"]
        );
        assert!(c.shows(&shark).await.unwrap().items.is_empty());
    }

    fn tmdb_breaking_bad() -> Vec<(&'static str, u16, String)> {
        let find = r#"{"movie_results":[],"tv_results":[{"id":1396}]}"#.to_owned();
        // TMDB numbers this season differently from the catalog on purpose.
        let tv = r#"{"id":1396,"name":"Breaking Bad (TMDB)","external_ids":{"imdb_id":"tt0903747"},
            "seasons":[{"season_number":1,"episode_count":1}],"vote_average":8.9,"vote_count":15000}"#
            .to_owned();
        let season = r#"{"id":1396,"season/1":{"season_number":1,"episodes":[
            {"episode_number":1,"season_number":1,"name":"Merged Pilot"}]}}"#
            .to_owned();
        vec![
            ("/3/find/tt0903747", 200, find),
            (
                "/3/tv/1396?language=en-US&append_to_response=season",
                200,
                season,
            ),
            ("/3/tv/1396", 200, tv),
        ]
    }

    #[tokio::test]
    async fn tmdb_show_takes_episodes_from_the_catalog() {
        let mut routes = tmdb_breaking_bad();
        routes.push((
            "/meta/series/tt0903747.json",
            200,
            include_str!("../tests/fixtures/cinemeta_show.json").to_owned(),
        ));
        let c = tmdb_and_catalog(routes).await;
        let show = c.show("tt0903747").await.unwrap();
        assert_eq!(
            show.summary.title, "Breaking Bad (TMDB)",
            "details from TMDB"
        );
        assert_eq!(show.summary.rating, Some(8.9), "TMDB's score");
        assert_eq!(show.episodes.len(), 6, "the catalog's episode list");
        assert_eq!(show.episodes[0].title, "Pilot");
        assert!(show.episodes.iter().all(|e| e.title != "Merged Pilot"));
    }

    #[tokio::test]
    async fn tmdb_show_uses_tmdb_episodes_when_the_catalog_fails() {
        let c = tmdb_and_catalog(tmdb_breaking_bad()).await;
        let show = c.show("tt0903747").await.unwrap();
        assert_eq!(show.summary.title, "Breaking Bad (TMDB)");
        let titles: Vec<&str> = show.episodes.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["Merged Pilot"]);
        assert_eq!(c.provider(), MetadataProvider::Tmdb, "no switch");
    }

    #[tokio::test]
    async fn tmdb_show_does_not_wait_for_a_hanging_catalog() {
        let c = tmdb_and_catalog(tmdb_breaking_bad()).await;
        // A catalog host that accepts the connection and never answers.
        let hang = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = hang.local_addr().unwrap();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((sock, _)) = hang.accept().await {
                held.push(sock);
            }
        });
        if let Ok(mut b) = c.stremio_base.write() {
            *b = format!("http://{addr}");
        }
        let started = std::time::Instant::now();
        let show = c.show("tt0903747").await.unwrap();
        let waited = started.elapsed();
        assert!(
            // The request timeout is 20 s; the page must not wait for it.
            waited < Duration::from_secs(10),
            "waited {waited:?}"
        );
        let titles: Vec<&str> = show.episodes.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["Merged Pilot"], "TMDB's episodes after the budget");
    }

    #[tokio::test]
    async fn legacy_more_like_this_waits_for_the_release_day() {
        let day = |text: &str| phoenix_core::Day::parse(text).unwrap();
        let meta = |id: u8, more: &str| {
            format!(r#"{{"imdb_id":"tt000000{id}","name":"Film {id}","type":"movie"{more}}}"#)
        };
        let drama = r#","genres":["Drama"],"imdbRating":"7.5","director":["Ann Maker"]"#;
        let on = |date: &str| format!(r#"{drama},"released":"{date}T00:00:00.000Z""#);
        let one = |id: u8, more: &str| format!(r#"{{"meta":{}}}"#, meta(id, more));
        let list = |rows: &[String]| format!(r#"{{"metas":[{}]}}"#, rows.join(","));
        let canned = Arc::new(Canned {
            routes: [
                ("/meta/movie/tt0000001.json", one(1, drama)),
                ("/meta/movie/tt0000004.json", one(4, &on("2027-01-01"))),
                ("/meta/movie/tt0000005.json", one(5, &on("2026-12-26"))),
                (
                    "/catalog/movie/top/genre=Drama.json",
                    list(&[
                        meta(2, &on("2026-12-24")),
                        meta(3, &on("2026-12-26")),
                        // No date at all: nothing says that it isn't out.
                        meta(6, drama),
                    ]),
                ),
                // A search tells the year at most.
                (
                    "/catalog/movie/top/search=Ann",
                    list(&[meta(4, r#","releaseInfo":"2027""#), meta(5, "")]),
                ),
            ]
            .into_iter()
            .map(|(path, body)| (path.to_owned(), 200, body))
            .collect(),
            ..Canned::default()
        });
        let base = start(Arc::clone(&canned)).await;
        let c = CatalogClient::build(None, None, None, None).unwrap();
        if let Ok(mut b) = c.stremio_base.write() {
            *b = base.trim_end_matches("/3").to_owned();
        }
        for id in 1..7 {
            c.facets.remember_nothing_for_test(&format!("tt000000{id}"));
        }
        let row = async |today: &str| -> Vec<String> {
            c.clock().set(day(today));
            let picks = c.similar_movies("tt0000001", &HashSet::new(), 10).await;
            let mut ids: Vec<_> = picks.unwrap().into_iter().map(|m| m.imdb_id).collect();
            ids.sort();
            ids
        };
        assert_eq!(row("2026-12-24").await, ["tt0000002", "tt0000006"]);
        let asked = std::mem::take(&mut *canned.asked.lock().unwrap());
        assert!(!asked.iter().any(|a| a.contains("tt0000004")), "{asked:?}");
        let ready = ["tt0000002", "tt0000003", "tt0000005", "tt0000006"];
        assert_eq!(row("2026-12-26").await, ready);
        assert_eq!(row("2027-01-01").await.len(), 5);
    }

    #[tokio::test]
    async fn legacy_more_like_this_asks_again_soon_for_what_failed() {
        let meta = |id: u8, more: &str| {
            format!(r#""imdb_id":"tt000000{id}","name":"Film {id}","type":"movie"{more}"#)
        };
        let drama = r#","genres":["Drama"],"imdbRating":"7.5","director":["Ann Maker"]"#;
        let one = |id: u8| format!(r#"{{"meta":{{{}}}}}"#, meta(id, drama));
        let list = |row: String| format!(r#"{{"metas":[{{{row}}}]}}"#);
        let sources = ["/catalog/movie/top/genre=", "/meta/movie/tt0000003"];
        // An error, broken JSON and JSON that is something else.
        let answers = [None, Some(r#"{"metas":["#), Some(r#""busy""#)];
        for (n, (broken, garbled)) in sources
            .into_iter()
            .flat_map(|s| answers.map(|a| (s, a)))
            .enumerate()
        {
            let canned = Arc::new(Canned {
                garbled,
                routes: [
                    ("/meta/movie/tt0000001.json", one(1)),
                    ("/meta/movie/tt0000003.json", one(3)),
                    ("/catalog/movie/top/genre=Drama.json", list(meta(2, drama))),
                    // Searches bring only names, so this one is looked up.
                    ("/catalog/movie/top/search=Ann", list(meta(3, ""))),
                ]
                .into_iter()
                .map(|(path, body)| (path.to_owned(), 200, body))
                .collect(),
                ..Canned::default()
            });
            let base = start(Arc::clone(&canned)).await;
            let dir = format!("phoenix-legacy-garbled-{}-{n}", std::process::id());
            let dir = std::env::temp_dir().join(dir);
            let _ = std::fs::remove_dir_all(&dir);
            let open = || {
                let c = CatalogClient::build(None, Some(dir.clone()), None, None).unwrap();
                if let Ok(mut b) = c.stremio_base.write() {
                    *b = base.trim_end_matches("/3").to_owned();
                }
                // Wikidata has nothing about any of them.
                for id in 1..4 {
                    c.facets.remember_nothing_for_test(&format!("tt000000{id}"));
                }
                c
            };
            let c = open();
            let row_of = async |c: &CatalogClient| -> Vec<String> {
                let picks = c.similar_movies("tt0000001", &HashSet::new(), 10).await;
                let mut ids: Vec<_> = picks.unwrap().into_iter().map(|m| m.imdb_id).collect();
                ids.sort();
                ids
            };
            let row = async || row_of(&c).await;
            let broken_with = format!("{broken} {garbled:?}");
            let asked = || std::mem::take(&mut *canned.asked.lock().unwrap()).len();
            *canned.broken.lock().unwrap() = Some(broken.to_owned());
            assert_eq!(row().await.len(), 1, "{broken_with}");
            *canned.broken.lock().unwrap() = None;
            asked();
            assert_eq!(row().await.len(), 1, "{broken_with}");
            assert_eq!(asked(), 0, "{broken_with}");
            c.movie_pools.age(cinemeta::PARTIAL_TTL);
            assert_eq!(row().await, ["tt0000002", "tt0000003"], "{broken_with}");
            assert!(asked() > 0, "{broken_with}");
            // Complete now. Lists the catalog doesn't have (404) are no failure.
            c.movie_pools.age(cinemeta::PARTIAL_TTL);
            assert_eq!(row().await.len(), 2, "{broken_with}");
            assert_eq!(asked(), 0, "{broken_with}");
            // And nothing unreadable waits on disk for the next start.
            assert_eq!(row_of(&open()).await.len(), 2, "{broken_with}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[tokio::test]
    async fn switching_tokens_changes_provider_and_reloads() {
        let ok = r#"{"success":true,"status_code":1}"#.to_owned();
        let c = tmdb_and_catalog(vec![("/3/authentication", 200, ok)]).await;
        assert_eq!(c.provider(), MetadataProvider::Tmdb);
        c.set_tmdb_token(None);
        assert_eq!(c.provider(), MetadataProvider::Cinemeta);
        assert_eq!(c.generation(), 1);
        c.set_tmdb_token(Some("eyJown"));
        assert_eq!(c.provider(), MetadataProvider::Tmdb);
        assert_eq!(c.generation(), 2);
        c.set_tmdb_token(Some("   "));
        assert_eq!(
            c.provider(),
            MetadataProvider::Cinemeta,
            "an empty token is no token"
        );
    }

    #[tokio::test]
    async fn a_new_token_gets_a_fresh_start_after_a_rejection() {
        let rejected = r#"{"status_code":7,"success":false}"#.to_owned();
        let c = tmdb_and_catalog(vec![("/3/authentication", 401, rejected)]).await;
        assert_eq!(c.verify_tmdb().await, MetadataProvider::Cinemeta);
        assert!(c.tmdb_rejected());
        c.set_tmdb_token(Some("eyJother"));
        assert!(!c.tmdb_rejected());
        assert_eq!(c.provider(), MetadataProvider::Tmdb);
    }

    #[tokio::test]
    async fn checking_a_token_leaves_the_provider_alone() {
        let rejected = r#"{"status_code":7,"success":false}"#.to_owned();
        let c = tmdb_and_catalog(vec![("/3/authentication", 401, rejected)]).await;
        assert!(!c.check_tmdb_token("eyJbad").await.unwrap());
        assert!(!c.check_tmdb_token("").await.unwrap());
        assert_eq!(
            c.provider(),
            MetadataProvider::Tmdb,
            "the active token is untouched"
        );
        assert!(!c.tmdb_rejected());
        assert_eq!(c.generation(), 0);
    }

    #[tokio::test]
    async fn network_failure_does_not_switch() {
        // Nothing listens on port 9 of localhost.
        let c =
            CatalogClient::build(None, None, Some("eyJx"), Some("http://127.0.0.1:9/3")).unwrap();
        assert_eq!(c.verify_tmdb().await, MetadataProvider::Tmdb);
        assert_eq!(c.generation(), 0);
        assert!(!c.tmdb_rejected());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn defaults_to_cinemeta() {
        let client = CatalogClient::new().unwrap();
        assert_eq!(client.stremio_base(), DEFAULT_CATALOG_BASE);
    }

    #[test]
    fn normalizes_stremio_urls_and_rejects_bad_inputs() {
        assert_eq!(
            normalize_stremio_base_url("stremio://catalog.example.test/manifest.json").unwrap(),
            "https://catalog.example.test"
        );
        assert_eq!(
            normalize_stremio_base_url("https://catalog.example.test").unwrap(),
            normalize_stremio_base_url("https://catalog.example.test/").unwrap()
        );
        assert_eq!(
            normalize_stremio_base_url("https://catalog.example.test///").unwrap(),
            normalize_stremio_base_url("HTTPS://CATALOG.EXAMPLE.TEST:443/manifest.json/").unwrap()
        );
        assert_eq!(
            normalize_stremio_base_url("https://catalog.example.test/sub/manifest.json/").unwrap(),
            "https://catalog.example.test/sub"
        );
        assert_eq!(
            normalize_stremio_base_url("http://127.0.0.1:7000/manifest.json").unwrap(),
            "http://127.0.0.1:7000"
        );
        assert!(normalize_stremio_base_url("ftp://example.test").is_err());
        assert!(normalize_stremio_base_url("https://user:pass@example.test").is_err());
        assert!(normalize_stremio_base_url("https://example.test/a b").is_err());
        assert_eq!(
            normalize_stremio_base_url("  catalog.example.test/manifest.json ").unwrap(),
            "https://catalog.example.test"
        );
        // A non-ASCII letter across byte 10 ("https://xä…") must not panic.
        assert_eq!(
            normalize_stremio_base_url("xä.example.test").unwrap(),
            "https://xn--x-0fa.example.test"
        );
    }

    #[test]
    fn configure_updates_catalog_live_and_ignores_equivalent_urls() {
        let client = CatalogClient::new().unwrap();
        assert!(
            client
                .configure(Some("stremio://custom-catalog.example.test/manifest.json"))
                .unwrap()
        );
        assert_eq!(client.stremio_base(), "https://custom-catalog.example.test");
        // Re-applying an equivalent URL with different trailing slashes is a no-op.
        assert!(
            !client
                .configure(Some("https://custom-catalog.example.test///"))
                .unwrap()
        );
        assert!(client.configure(None).unwrap());
        assert_eq!(client.stremio_base(), DEFAULT_CATALOG_BASE);
        assert!(!client.configure(Some("  ")).unwrap());
    }

    #[tokio::test]
    async fn configure_preserves_disk_cache_and_host_cooldowns_on_switch() {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-catalog-switch-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let client = CatalogClient::with_options(None, Some(dir.clone())).unwrap();
        let cinemeta_key = format!("{DEFAULT_CATALOG_BASE}/catalog/movie/top.json");
        let _ = client
            .cache
            .get_or_fetch_with_ttl(&cinemeta_key, Duration::from_secs(3600), || async {
                Ok::<_, ()>(Arc::<[u8]>::from(&b"{\"metas\":[]}"[..]))
            })
            .await
            .unwrap();

        // Wait briefly for the background disk write to flush.
        for _ in 0..40 {
            let has_cache = std::fs::read_dir(&dir)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().ends_with(".cache"));
            if has_cache {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        // Record a 429 cooldown on Cinemeta before switching.
        client.cooldown.record_http_status(
            "v3-cinemeta.strem.io",
            reqwest::StatusCode::TOO_MANY_REQUESTS,
            Some("120"),
        );

        // Switch to a custom catalog and back to default Cinemeta.
        assert!(
            client
                .configure(Some("https://custom.example.test/"))
                .unwrap()
        );
        assert!(
            client
                .cooldown
                .remaining_secs("v3-cinemeta.strem.io")
                .is_some()
        );
        assert!(
            client
                .cooldown
                .remaining_secs("custom.example.test")
                .is_none()
        );

        assert!(client.configure(None).unwrap());

        // Resetting back to Cinemeta reads straight from disk with 0 network fetches.
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = Arc::clone(&calls);
        let bytes = client
            .cache
            .get_or_fetch_with_ttl(&cinemeta_key, Duration::from_secs(3600), || async move {
                calls_ref.fetch_add(1, Ordering::SeqCst);
                Ok::<_, ()>(Arc::<[u8]>::from(&b"should-not-fetch"[..]))
            })
            .await
            .unwrap();
        assert_eq!(bytes.as_ref(), b"{\"metas\":[]}");
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn local_facts_need_no_one() {
        let client = CatalogClient::with_options(None, None).unwrap();
        client.facets.remember_for_test("tt99999991", "Q2137852");
        let ids = ["tt99999991".to_owned(), "tt99999992".to_owned()];
        let known = client.local_facts(&ids).await;
        assert_eq!(known[&ids[0]].themes, HashSet::from(["vampire".to_owned()]));
        assert!(known[&ids[1]].themes.is_empty(), "nothing known");
        assert!(known[&ids[1]].popularity < 100.0);
    }

    #[tokio::test]
    async fn favourites_find_titles_like_them_without_asking_anyone() {
        let client = CatalogClient::with_options(None, None).unwrap();
        // Dracula (1931), and something nobody knows.
        let liked = ["tt0021814".to_owned(), "tt99999991".to_owned()];
        let mut seen = HashSet::from([liked[0].clone()]);
        let kind = ContentKind::Movie;
        let first = client.local_taste_titles(kind, &liked, &seen).await;
        assert_eq!(first.len(), LOCAL_TITLES);
        assert!(!first.contains(&liked[0]), "{first:?}");
        let known = client.local_facts(&first).await;
        let vampires = known.values().filter(|f| f.themes.contains("vampire"));
        assert!(vampires.count() >= LOCAL_TITLES / 2);
        // What was seen makes room for others.
        seen.extend(first[..5].iter().cloned());
        let next = client.local_taste_titles(kind, &liked, &seen).await;
        assert_eq!(next.len(), LOCAL_TITLES);
        assert!(next.iter().all(|id| !seen.contains(id)));
        // Films lead to series too.
        let kind = ContentKind::Show;
        let series = client.local_taste_titles(kind, &liked, &seen).await;
        assert!(!series.is_empty());
        assert!(series.iter().all(|id| !first.contains(id)));
    }

    #[tokio::test]
    async fn history_rails_never_ask_wikidata() {
        use std::sync::atomic::Ordering;
        let client = CatalogClient::with_options(None, None).unwrap();
        // Both hosts "rate-limited": every request fails at once, nothing is sent.
        for host in [
            cache::HostCooldown::host_key(DEFAULT_CATALOG_BASE),
            wikidata::host(),
        ]
        .into_iter()
        .flatten()
        {
            client.cooldown.record_http_status(
                &host,
                reqwest::StatusCode::TOO_MANY_REQUESTS,
                Some("600"),
            );
        }
        let before = wikidata::REQUESTS.load(Ordering::SeqCst);
        let none = HashSet::new();
        // Titles that aren't among the facts that come with the app.
        let _ = client
            .similar_movies_from_history("tt9110148", &none, 10)
            .await;
        let _ = client
            .similar_shows_from_history("tt9903747", &none, 10)
            .await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(wikidata::REQUESTS.load(Ordering::SeqCst), before);

        // The rail of a title the user opened does ask about it.
        let _ = client.similar_movies("tt9110148", &none, 10).await;
        let mut asked = false;
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            if wikidata::REQUESTS.load(Ordering::SeqCst) > before {
                asked = true;
                break;
            }
        }
        assert!(asked);
    }

    #[tokio::test]
    async fn cached_profiled_title_reads_cache_only_without_network() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let hits = Arc::new(AtomicUsize::new(0));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        let hits_bg = Arc::clone(&hits);
        let bg = tokio::spawn(async move {
            while let Ok((mut s, _)) = server.accept().await {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf).await;
                hits_bg.fetch_add(1, Ordering::SeqCst);
                let body = r#"{"meta":{"id":"tt0000777","name":"Cached Film","type":"movie","genres":["Drama"]}}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
            }
        });
        let client = CatalogClient::with_options(Some(&format!("http://{addr}")), None).unwrap();
        // Miss returns None with zero HTTP requests.
        assert!(
            client
                .cached_profiled_title(ContentKind::Movie, "tt0000777")
                .await
                .is_none()
        );
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        // Fetch once, then cache-only read hits without another request.
        let fetched = client
            .profiled_title(ContentKind::Movie, "tt0000777")
            .await
            .unwrap();
        assert_eq!(fetched.profile.title, "Cached Film");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let peeked = client
            .cached_profiled_title(ContentKind::Movie, "tt0000777")
            .await
            .unwrap();
        assert_eq!(peeked.profile.imdb_id, "tt0000777");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        bg.abort();
    }
}

#[doc(hidden)]
/// Parsers exposed for fixture tests only.
pub mod testing {
    use super::*;

    /// Parses a Cinemeta `catalog/movie/top.json` body.
    pub fn parse_cinemeta_movies(body: &str) -> Result<Vec<Movie>, CatalogError> {
        cinemeta::parse_movies_json(body)
    }

    /// Ranking profiles (see `similar.rs`) of a Cinemeta catalog body.
    pub fn parse_cinemeta_profiles(body: &str) -> Result<Vec<TitleProfile>, CatalogError> {
        cinemeta::parse_profiles_json(body)
    }

    /// Parses a Cinemeta `meta/series/{imdb}.json` body.
    pub fn parse_cinemeta_show(body: &str) -> Result<Show, CatalogError> {
        cinemeta::parse_show_json(body)
    }
}
