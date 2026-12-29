//! TMDB as the metadata source: cached requests with the token in the
//! `Authorization` header, IMDb ↔ TMDB ids, details, hydration. Lists and
//! Home rails are in `lists.rs`, "More Like This" in `similar.rs`, the mapping
//! to Phoenix types in `map.rs`.
//!
//! Everything Phoenix saves stays keyed on IMDb ids: TMDB rows are hydrated
//! (one details request each, cached) to learn theirs, and rows TMDB has no
//! IMDb id for are left out.

mod collections;
mod keywords;
mod lists;
pub(crate) mod map;
mod related_genres;
mod rows;
mod similar;
mod studios;
mod subjects;
mod theme_filters;

pub use similar::RetrievalSignals;
pub use subjects::SubjectFacts;
pub use theme_filters::Theme;

pub(crate) use lists::{genre_list, now, title_page_url};
pub(crate) use studios::studio_list;
pub(crate) use theme_filters::theme_list;

/// Years Newest can show, newest first (from this year).
pub(crate) fn years_now() -> Vec<String> {
    lists::years(lists::now())
}

use crate::bundle::Bundle;
use crate::cache::{HostCooldown, ResponseCache};
use crate::cinemeta::{self, PoolCache};
use crate::releases::{KnownReleases, MovieId};
use crate::{CatalogError, Clock, themes};
use phoenix_core::{ContentKind, Day, Movie, Show, ShowSummary};
use phoenix_tmdb::{
    self as api, Kind, ListItem, MovieDetails, TmdbError, TmdbToken, TvDetails, urls,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Semaphore;

/// Lists, discover and search pages.
pub(crate) const LIST_TTL: Duration = Duration::from_secs(30 * 60);
/// Movie details change rarely.
const MOVIE_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
/// Show details (new episodes, air dates) change more often.
const TV_TTL: Duration = Duration::from_secs(12 * 3600);
/// IMDb → TMDB lookups, person credits and collections.
const STABLE_TTL: Duration = Duration::from_secs(30 * 24 * 3600);
/// One request may take this long.
const TIMEOUT: Duration = Duration::from_secs(12);
/// Detail requests in flight at once (TMDB allows far more; stay polite).
pub(crate) const CONCURRENCY: usize = 12;
/// Responses kept in memory.
const MEMORY_ENTRIES: usize = 1024;
/// TMDB answers kept on disk (details are bigger and more numerous than
/// Cinemeta's catalog pages).
const DISK_FILES: usize = 3000;
/// Disk budget for TMDB answers.
const DISK_BYTES: u64 = 96 * 1024 * 1024;

/// A hydrated title.
#[derive(Debug, Clone)]
pub(crate) enum Details {
    /// A movie.
    Movie(Box<MovieDetails>),
    /// A show (seasons not loaded).
    Tv(Box<TvDetails>),
}

impl Details {
    /// The TMDB id.
    pub(crate) fn tmdb_id(&self) -> u64 {
        match self {
            Self::Movie(d) => d.id,
            Self::Tv(d) => d.id,
        }
    }
}

/// TMDB kind of a Phoenix content kind.
pub(crate) fn kind_of(kind: ContentKind) -> Kind {
    match kind {
        ContentKind::Movie => Kind::Movie,
        ContentKind::Show => Kind::Tv,
    }
}

/// TMDB failures as catalog errors.
fn catalog_error(e: TmdbError) -> CatalogError {
    match e {
        TmdbError::Unauthorized => CatalogError::Unauthorized,
        TmdbError::NotFound => CatalogError::NotFound,
        TmdbError::Parse(e) => CatalogError::Parse(serde::de::Error::custom(e)),
        other => CatalogError::Upstream(other.to_string()),
    }
}

/// Whether a request failed so that asking again can help. What TMDB doesn't
/// have is an answer too.
fn failed<T>(answer: &Result<T, CatalogError>) -> bool {
    answer.as_ref().is_err_and(|e| !e.is_missing_title())
}

/// The TMDB metadata provider.
pub(crate) struct TmdbProvider {
    /// The optional audience source is enabled only for controlled retrieval replays.
    pub(crate) audience_candidates: bool,
    /// Wikidata's facts that come with the app, read when first needed.
    facts: fn() -> Option<&'static Bundle>,
    /// Tells which movies are not out yet.
    pub(crate) clock: Clock,
    http: reqwest::Client,
    token: TmdbToken,
    /// API base; [`api::API_BASE`] except in tests.
    base: String,
    cache: Arc<ResponseCache>,
    cooldown: Arc<HostCooldown>,
    /// The token was rejected: every call fails fast until the app restarts.
    rejected: AtomicBool,
    /// IMDb id → TMDB kind and id (learned from details and `/find`).
    ids: Mutex<HashMap<String, (Kind, u64)>>,
    /// The same for the user's library, from its saved file. Only tells which
    /// titles to leave out of searches: one of these ids can be out of date.
    library_ids: Mutex<HashMap<(Kind, String), u64>>,
    /// Curated theme key → TMDB keyword ids seen for it.
    theme_keywords: Mutex<HashMap<String, Vec<u64>>>,
    /// Theme key → the keywords that were counted for it. They stand for it
    /// from then on, so picks don't depend on what else has been seen.
    counted_themes: Mutex<HashMap<String, Vec<u64>>>,
    /// Names of the keywords seen.
    keyword_names: Mutex<HashMap<u64, String>>,
    /// What lists and details say about when movies come out. Another list or
    /// even a movie's details can lack it.
    pub(crate) releases: KnownReleases,
    /// How many known titles have a keyword and how famous they are.
    keyword_counts: Mutex<HashMap<(Kind, u64), subjects::Counted>>,
    /// Built "More Like This" pools (movies).
    pub(crate) movie_pools: PoolCache<Movie>,
    /// Built "More Like This" pools (shows).
    pub(crate) show_pools: PoolCache<ShowSummary>,
}

impl std::fmt::Debug for TmdbProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TmdbProvider")
            .field("rejected", &self.is_rejected())
            .finish_non_exhaustive()
    }
}

impl TmdbProvider {
    /// A provider with its own response cache in `<disk_dir>/tmdb`.
    pub(crate) fn new(token: TmdbToken, http: reqwest::Client, disk_dir: Option<PathBuf>) -> Self {
        Self::with_base(token, http, disk_dir, api::API_BASE)
    }

    /// [`Self::new`] against another API base (tests).
    pub(crate) fn with_base(
        token: TmdbToken,
        http: reqwest::Client,
        disk_dir: Option<PathBuf>,
        base: &str,
    ) -> Self {
        Self {
            audience_candidates: false,
            facts: Bundle::get,
            clock: Clock::default(),
            http,
            token,
            base: base.trim_end_matches('/').to_owned(),
            cache: Arc::new(ResponseCache::with_disk_limits(
                LIST_TTL,
                MEMORY_ENTRIES,
                disk_dir.map(|d| d.join("tmdb")),
                DISK_FILES,
                DISK_BYTES,
            )),
            cooldown: Arc::new(HostCooldown::per_second()),
            rejected: AtomicBool::new(false),
            ids: Mutex::new(HashMap::new()),
            library_ids: Mutex::new(HashMap::new()),
            theme_keywords: Mutex::new(HashMap::new()),
            counted_themes: Mutex::new(HashMap::new()),
            keyword_names: Mutex::new(HashMap::new()),
            releases: KnownReleases::default(),
            keyword_counts: Mutex::new(HashMap::new()),
            movie_pools: PoolCache::default(),
            show_pools: PoolCache::default(),
        }
    }

    /// Whether TMDB rejected the token in this run.
    pub(crate) fn is_rejected(&self) -> bool {
        self.rejected.load(Ordering::Acquire)
    }

    /// Requests that got no usable answer in this run.
    pub(crate) fn unanswered(&self) -> u64 {
        self.cooldown.unanswered()
    }

    /// Clears what is kept in memory (cached answers on disk stay).
    pub(crate) fn clear_memory(&self) {
        self.cache.clear_memory();
        self.movie_pools.clear();
        self.show_pools.clear();
    }

    fn at(&self, url: &str) -> String {
        match url.strip_prefix(api::API_BASE) {
            Some(rest) if self.base != api::API_BASE => format!("{}{rest}", self.base),
            _ => url.to_owned(),
        }
    }

    fn request(&self, url: &str) -> reqwest::RequestBuilder {
        let mut auth = reqwest::header::HeaderValue::from_str(&self.token.bearer())
            .unwrap_or_else(|_| reqwest::header::HeaderValue::from_static(""));
        auth.set_sensitive(true);
        self.http
            .get(url)
            .header(reqwest::header::AUTHORIZATION, auth)
            .header(reqwest::header::ACCEPT, "application/json")
    }

    /// One answer as `parse` reads it, cached under its URL for `ttl` (the token
    /// is a header, so URLs and cache files hold no secret).
    async fn get<T>(
        &self,
        url: &str,
        ttl: Duration,
        parse: impl Fn(&[u8]) -> Result<T, TmdbError>,
    ) -> Result<T, CatalogError> {
        if self.is_rejected() {
            return Err(CatalogError::Unauthorized);
        }
        let url = self.at(url);
        let res = cinemeta::fetch_cached_request(
            &self.cache,
            &self.cooldown,
            &url,
            &url,
            ttl,
            Some(TIMEOUT),
            |body| parse(body).map_err(catalog_error),
            || self.request(&url),
        )
        .await;
        self.checked(res)
    }

    /// An answer with TMDB's refusals told apart. Notes a rejected token.
    fn checked<T>(&self, answer: Result<T, CatalogError>) -> Result<T, CatalogError> {
        match answer {
            Err(CatalogError::Http(e)) => match e.status().map(|s| s.as_u16()) {
                Some(401) => {
                    if !self.rejected.swap(true, Ordering::AcqRel) {
                        tracing::warn!(
                            target: "phoenix_diag::catalog.tmdb::http_401",
                            "TMDB rejected the access token"
                        );
                    }
                    Err(CatalogError::Unauthorized)
                }
                Some(404) => Err(CatalogError::NotFound),
                _ => Err(CatalogError::Http(e)),
            },
            other => other,
        }
    }

    /// One answer that is not cached: hundreds of them would push out what the
    /// screens use.
    pub(crate) async fn get_once<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
    ) -> Result<T, CatalogError> {
        if self.is_rejected() {
            return Err(CatalogError::Unauthorized);
        }
        let url = self.at(url);
        let body =
            cinemeta::request_bytes(&self.cooldown, &url, Some(TIMEOUT), || self.request(&url))
                .await;
        api::parse(&self.checked(body)?).map_err(catalog_error)
    }

    /// [`Self::get`] parsed as `T`.
    pub(crate) async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        ttl: Duration,
    ) -> Result<T, CatalogError> {
        self.get(url, ttl, api::parse).await
    }

    /// Checks the token once (`/authentication`, never cached). `Ok(false)`
    /// when TMDB rejected it; `Err` when TMDB couldn't be asked.
    pub(crate) async fn verify(&self) -> Result<bool, CatalogError> {
        if self.is_rejected() {
            return Ok(false);
        }
        let url = self.at(&urls::authentication());
        let resp = self
            .request(&url)
            .timeout(Duration::from_secs(6))
            .send()
            .await?;
        let status = resp.status().as_u16();
        let body = crate::read_bounded_bytes(resp, 64 * 1024).await?;
        match api::classify(status, &body) {
            None => Ok(true),
            Some(TmdbError::Unauthorized) => {
                if !self.rejected.swap(true, Ordering::AcqRel) {
                    tracing::warn!(
                        target: "phoenix_diag::catalog.tmdb::http_401",
                        "TMDB rejected the access token"
                    );
                }
                Ok(false)
            }
            Some(e) => Err(catalog_error(e)),
        }
    }

    fn remember_id(&self, imdb: &str, kind: Kind, id: u64) {
        if let Ok(mut g) = self.ids.lock() {
            if g.len() > 50_000 {
                g.clear();
            }
            g.insert(imdb.to_owned(), (kind, id));
        }
    }

    /// The TMDB id of a title this run has seen.
    pub(crate) fn known_id(&self, kind: Kind, imdb: &str) -> Option<u64> {
        let ids = self.ids.lock().ok()?;
        ids.get(imdb).filter(|(k, _)| *k == kind).map(|(_, id)| *id)
    }

    /// Replaces the ids saved with the user's library.
    pub(crate) fn set_library_ids(&self, ids: HashMap<(Kind, String), u64>) {
        if let Ok(mut g) = self.library_ids.lock() {
            *g = ids;
        }
    }

    /// The TMDB ids of the `seen` titles, as far as known without a lookup.
    fn seen_ids(&self, kind: Kind, seen: &HashSet<String>) -> HashSet<u64> {
        self.seen_titles(kind, seen).into_keys().collect()
    }

    /// The same with the IMDb id of each.
    fn seen_titles(&self, kind: Kind, seen: &HashSet<String>) -> HashMap<u64, String> {
        let (Ok(ids), Ok(library)) = (self.ids.lock(), self.library_ids.lock()) else {
            return HashMap::new();
        };
        seen.iter()
            .filter_map(|imdb| {
                let id = match ids.get(imdb) {
                    Some((k, id)) => (*k == kind).then_some(*id),
                    None => library.get(&(kind, imdb.clone())).copied(),
                };
                Some((id?, imdb.clone()))
            })
            .collect()
    }

    /// Learns which keyword ids stand for which curated themes.
    fn learn_keywords(&self, list: &[api::Keyword]) {
        let Ok(mut g) = self.theme_keywords.lock() else {
            return;
        };
        if let Ok(mut names) = self.keyword_names.lock() {
            for k in list {
                names.entry(k.id).or_insert_with(|| k.name.clone());
            }
        }
        for k in list {
            if let Some((key, _)) = themes::keyword_theme(k.id, &k.name)
                && themes::is_concept_key(&key)
            {
                let ids = g.entry(key).or_default();
                if !ids.contains(&k.id) {
                    ids.push(k.id);
                }
            }
        }
    }

    /// How telling each theme of `keys` is, 0 to 1: rare subjects most, moods
    /// and places less. Uses what this run has seen; nothing is looked up.
    pub(crate) fn theme_weights<'a>(
        &self,
        kind: Kind,
        keys: impl Iterator<Item = &'a String>,
    ) -> HashMap<String, f32> {
        let (Ok(counted), Ok(concepts), Ok(names), Ok(counts)) = (
            self.counted_themes.lock(),
            self.theme_keywords.lock(),
            self.keyword_names.lock(),
            self.keyword_counts.lock(),
        ) else {
            return HashMap::new();
        };
        let weight = |id: u64| {
            keywords::telling(
                kind,
                names.get(&id).map_or(1.0, |n| keywords::relevance(n)),
                counts.get(&(kind, id)).map(|c| c.titles),
            )
        };
        keys.map(|key| {
            let one = key
                .strip_prefix(themes::KEYWORD_PREFIX)
                .and_then(|n| n.parse().ok());
            let w = match one {
                Some(id) => weight(id),
                // A concept is as common as its most common keyword.
                None => counted
                    .get(key)
                    .filter(|ids| !ids.is_empty())
                    .or_else(|| concepts.get(key))
                    .and_then(|ids| ids.iter().map(|id| weight(*id)).min_by(f32::total_cmp))
                    .unwrap_or_else(|| keywords::telling(kind, 1.0, None)),
            };
            (key.clone(), w)
        })
        .collect()
    }

    /// The TMDB id of an IMDb id (`/find`, cached).
    pub(crate) async fn tmdb_id(&self, kind: Kind, imdb: &str) -> Result<u64, CatalogError> {
        let imdb = imdb.trim();
        if !crate::is_valid_imdb_id(imdb) {
            return Err(CatalogError::NotFound);
        }
        if let Some((k, id)) = self.ids.lock().ok().and_then(|g| g.get(imdb).copied())
            && k == kind
        {
            return Ok(id);
        }
        let found: api::FindResult = self.get_json(&urls::find_imdb(imdb), STABLE_TTL).await?;
        let rows = match kind {
            Kind::Movie => found.movie_results,
            Kind::Tv => found.tv_results,
        };
        let id = rows.first().map(|r| r.id).ok_or(CatalogError::NotFound)?;
        self.remember_id(imdb, kind, id);
        Ok(id)
    }

    /// Notes what the `rows` of a list say about when movies come out.
    fn note_days(&self, kind: Kind, rows: &[ListItem]) {
        let today = self.clock.today();
        let movies = rows
            .iter()
            .filter(|row| row.kind_or(kind) == Some(Kind::Movie));
        for row in movies {
            let (release, year) = map::row_release(row);
            self.releases
                .note_list(MovieId::Tmdb(row.id), release, year, today);
        }
    }

    /// The day some list or the details give for a movie, if any does.
    #[cfg(test)]
    fn noted_day(&self, id: u64) -> Option<Day> {
        self.releases
            .out_from(MovieId::Tmdb(id), phoenix_core::Release::default(), None)
    }

    /// The first day the movie of a list row counts as out, by everything known
    /// about it. A row without a day doesn't take back another's.
    fn announced(&self, kind: Kind, row: &ListItem) -> Option<Day> {
        if kind != Kind::Movie {
            return None;
        }
        let (release, year) = map::row_release(row);
        self.releases.out_from(MovieId::Tmdb(row.id), release, year)
    }

    /// Movie details by TMDB id. Their release day decides; only without one
    /// does what the lists say count.
    pub(crate) async fn movie_details(&self, id: u64) -> Result<MovieDetails, CatalogError> {
        let mut d: MovieDetails = self.get_json(&urls::movie_details(id), MOVIE_TTL).await?;
        let (own, year) = (map::release(&d), map::year(d.release_date.as_deref()));
        let movie = MovieId::Tmdb(id);
        if let Some(imdb) = d.imdb() {
            self.remember_id(imdb, Kind::Movie, d.id);
            self.releases.link(imdb, id);
        }
        self.releases
            .note_details(movie, own, year, self.clock.today());
        if own.day(year).is_none() {
            let (release, later) = self.releases.agreed(movie, own, year);
            if let Some(day) = release.day(later) {
                d.release_date = Some(day.to_string());
            } else if later != year {
                d.release_date = later.map(|year| year.to_string());
            }
        }
        self.learn_keywords(d.keyword_list());
        Ok(d)
    }

    /// Show details by TMDB id (no seasons).
    pub(crate) async fn tv_details(&self, id: u64) -> Result<TvDetails, CatalogError> {
        let url = urls::tv_details(id);
        let d = self.get(&url, TV_TTL, api::parse_tv).await?;
        if let Some(imdb) = d.imdb() {
            self.remember_id(imdb, Kind::Tv, d.id);
        }
        self.learn_keywords(d.keyword_list());
        Ok(d)
    }

    /// Details of either kind.
    pub(crate) async fn details(&self, kind: Kind, id: u64) -> Result<Details, CatalogError> {
        match kind {
            Kind::Movie => self
                .movie_details(id)
                .await
                .map(|d| Details::Movie(Box::new(d))),
            Kind::Tv => self.tv_details(id).await.map(|d| Details::Tv(Box::new(d))),
        }
    }

    /// Details for many `(kind, id)` (at most [`CONCURRENCY`] in flight), in
    /// order; failures are dropped. With a `deadline`, returns what finished
    /// by then. Also tells whether every title answered: one TMDB doesn't have
    /// did, a failed or unfinished request may bring it the next time.
    pub(crate) async fn hydrate(
        self: &Arc<Self>,
        items: &[(Kind, u64)],
        deadline: Option<tokio::time::Instant>,
    ) -> (Vec<Details>, bool) {
        let sem = Arc::new(Semaphore::new(CONCURRENCY));
        let mut set = tokio::task::JoinSet::new();
        for (idx, &(kind, id)) in items.iter().enumerate() {
            let this = Arc::clone(self);
            let sem = Arc::clone(&sem);
            set.spawn(async move {
                let _permit = sem.acquire_owned().await.ok();
                (idx, this.details(kind, id).await)
            });
        }
        let mut done: Vec<(usize, Details)> = Vec::new();
        let mut complete = true;
        while !set.is_empty() {
            let joined = match deadline {
                Some(end) => match tokio::time::timeout_at(end, set.join_next()).await {
                    Ok(j) => j,
                    Err(_) => {
                        complete = false;
                        set.abort_all();
                        break;
                    }
                },
                None => set.join_next().await,
            };
            match joined {
                Some(Ok((idx, Ok(d)))) => done.push((idx, d)),
                Some(Ok((_, answer))) => complete &= !failed(&answer),
                Some(Err(_)) => complete = false,
                None => {}
            }
        }
        done.sort_unstable_by_key(|(i, _)| *i);
        (done.into_iter().map(|(_, d)| d).collect(), complete)
    }

    /// A movie by IMDb id.
    pub(crate) async fn movie(&self, imdb: &str) -> Result<Movie, CatalogError> {
        let id = self.tmdb_id(Kind::Movie, imdb).await?;
        let d = self.movie_details(id).await?;
        map::movie(&d).ok_or(CatalogError::NotFound)
    }

    /// A show with every season's episodes, by IMDb id.
    pub(crate) async fn show(&self, imdb: &str) -> Result<Show, CatalogError> {
        self.show_with(imdb, true).await
    }

    /// A show by IMDb id; with `episodes` false the episode list stays empty
    /// (no season requests): the caller takes episodes from elsewhere.
    pub(crate) async fn show_with(&self, imdb: &str, episodes: bool) -> Result<Show, CatalogError> {
        let id = self.tmdb_id(Kind::Tv, imdb).await?;
        let mut d = self.tv_details(id).await?;
        if !episodes {
            return map::show(&d).ok_or(CatalogError::NotFound);
        }
        let seasons = d.season_numbers();
        let mut loaded = Vec::new();
        for url in urls::tv_seasons(id, &seasons) {
            let part = self.get(&url, TV_TTL, api::parse_tv).await?;
            loaded.extend(part.season_details);
        }
        loaded.sort_by_key(|s| s.season_number);
        d.season_details = loaded;
        map::show(&d).ok_or(CatalogError::NotFound)
    }

    /// Full ranking metadata for one title by IMDb id.
    pub(crate) async fn profiled_title(
        &self,
        kind: ContentKind,
        imdb: &str,
    ) -> Result<crate::ProfiledTitle, CatalogError> {
        let k = kind_of(kind);
        let id = self.tmdb_id(k, imdb).await?;
        let d = self.details(k, id).await?;
        map::profiled(&d).ok_or(CatalogError::NotFound)
    }

    /// Cache-only read of a title's ranking metadata by IMDb id (zero network I/O).
    pub(crate) async fn cached_profiled_title(
        &self,
        kind: ContentKind,
        imdb: &str,
    ) -> Option<crate::ProfiledTitle> {
        let imdb = imdb.trim();
        if !crate::is_valid_imdb_id(imdb) || self.is_rejected() {
            return None;
        }
        let k = kind_of(kind);
        let id = if let Some((cached_k, id)) =
            self.ids.lock().ok().and_then(|g| g.get(imdb).copied())
            && cached_k == k
        {
            id
        } else {
            let find_url = self.at(&urls::find_imdb(imdb));
            let parse = api::parse::<api::FindResult>;
            let found = self.cache.peek(&find_url, STABLE_TTL, parse).await?;
            let rows = match k {
                Kind::Movie => found.movie_results,
                Kind::Tv => found.tv_results,
            };
            let id = rows.first()?.id;
            self.remember_id(imdb, k, id);
            id
        };
        let details = match k {
            Kind::Movie => {
                let url = self.at(&urls::movie_details(id));
                let d = self.cache.peek(&url, MOVIE_TTL, api::parse).await?;
                Details::Movie(Box::new(d))
            }
            Kind::Tv => {
                let url = self.at(&urls::tv_details(id));
                let d = self.cache.peek(&url, TV_TTL, api::parse_tv).await?;
                Details::Tv(Box::new(d))
            }
        };
        map::profiled(&details)
    }

    /// Full ranking metadata for many IMDb ids (failures skipped, order kept).
    pub(crate) async fn profiled_titles(
        self: &Arc<Self>,
        kind: ContentKind,
        imdb_ids: &[String],
        deadline: Option<tokio::time::Instant>,
    ) -> Vec<crate::ProfiledTitle> {
        let sem = Arc::new(Semaphore::new(CONCURRENCY));
        let mut set = tokio::task::JoinSet::new();
        for (idx, imdb) in imdb_ids.iter().enumerate() {
            let this = Arc::clone(self);
            let sem = Arc::clone(&sem);
            let imdb = imdb.clone();
            set.spawn(async move {
                let _permit = sem.acquire_owned().await.ok();
                (idx, this.profiled_title(kind, &imdb).await)
            });
        }
        let mut done = Vec::new();
        while !set.is_empty() {
            let joined = match deadline {
                Some(end) => match tokio::time::timeout_at(end, set.join_next()).await {
                    Ok(j) => j,
                    Err(_) => {
                        set.abort_all();
                        break;
                    }
                },
                None => set.join_next().await,
            };
            if let Some(Ok((idx, Ok(p)))) = joined {
                done.push((idx, p));
            }
        }
        done.sort_unstable_by_key(|(i, _)| *i);
        done.into_iter().map(|(_, p)| p).collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod test_server {
    //! A tiny HTTP server that answers each path with canned TMDB bodies.

    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Canned answers by path prefix (`/3/movie/45745`), and every path asked.
    #[derive(Default)]
    pub(crate) struct Canned {
        pub routes: Vec<(String, u16, String)>,
        pub asked: Mutex<Vec<String>>,
        pub auth: Mutex<Vec<String>>,
        /// Answers paths with this prefix only after the wait.
        pub slow: Option<(String, std::time::Duration)>,
        /// Paths that match answer with an error for now.
        pub broken: Mutex<Option<String>>,
        /// They answer with this and 200 instead of 500.
        pub garbled: Option<&'static str>,
    }

    /// Starts the server; returns its base URL (`http://127.0.0.1:port/3`).
    pub(crate) async fn start(canned: Arc<Canned>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let canned = Arc::clone(&canned);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 16 * 1024];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    let headers: HashMap<String, String> = req
                        .lines()
                        .skip(1)
                        .filter_map(|l| l.split_once(':'))
                        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
                        .collect();
                    canned.asked.lock().unwrap().push(path.clone());
                    if let Some(a) = headers.get("authorization") {
                        canned.auth.lock().unwrap().push(a.clone());
                    }
                    // `~a b` matches a path containing every piece; else a prefix.
                    let matches = |p: &str| match p.strip_prefix('~') {
                        Some(pieces) => pieces.split(' ').all(|piece| path.contains(piece)),
                        None => path.starts_with(p),
                    };
                    let broken = canned.broken.lock().unwrap().clone();
                    let (status, body) = canned
                        .routes
                        .iter()
                        .filter(|(p, _, _)| matches(p))
                        .max_by_key(|(p, _, _)| p.len())
                        .map_or(
                            (404, r#"{"status_code":34,"success":false}"#.to_owned()),
                            |(_, s, b)| (*s, b.clone()),
                        );
                    let (status, body) = match broken {
                        Some(p) if matches(&p) => canned
                            .garbled
                            .map_or((500, String::new()), |b| (200, b.to_owned())),
                        _ => (status, body),
                    };
                    if let Some((_, wait)) = canned.slow.as_ref().filter(|(p, _)| matches(p)) {
                        tokio::time::sleep(*wait).await;
                    }
                    let resp = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        format!("http://{addr}/3")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::test_server::{Canned, start};
    use super::*;

    const MOVIE: &str = r#"{"id":45745,"imdb_id":"tt1727587","title":"Sintel","release_date":"2010-09-27",
        "genres":[{"id":16,"name":"Animation"}],"vote_average":7.1,"vote_count":900,
        "keywords":{"keywords":[{"id":12554,"name":"dragon"}]}}"#;

    async fn provider(routes: Vec<(&str, u16, &str)>) -> (Arc<TmdbProvider>, Arc<Canned>) {
        test_provider(routes, false).await
    }

    async fn test_provider(
        routes: Vec<(&str, u16, &str)>,
        audience: bool,
    ) -> (Arc<TmdbProvider>, Arc<Canned>) {
        slow_provider(routes, audience, None).await
    }

    async fn slow_provider(
        routes: Vec<(&str, u16, &str)>,
        audience: bool,
        slow: Option<(&str, Duration)>,
    ) -> (Arc<TmdbProvider>, Arc<Canned>) {
        let canned = Arc::new(Canned {
            routes: routes
                .into_iter()
                .map(|(p, s, b)| (p.to_owned(), s, b.to_owned()))
                .collect(),
            slow: slow.map(|(p, wait)| (p.to_owned(), wait)),
            ..Canned::default()
        });
        let base = start(Arc::clone(&canned)).await;
        let mut p = TmdbProvider::with_base(
            TmdbToken::new("eyJtest-token").unwrap(),
            reqwest::Client::new(),
            None,
            &base,
        );
        // The titles here are made up; their numbers aren't.
        p.facts = || None;
        if audience {
            p.audience_candidates = true;
        }
        (Arc::new(p), canned)
    }

    #[tokio::test]
    async fn more_like_this_without_any_answer_is_a_failure_not_an_empty_row() {
        let (p, _) = provider(vec![
            (
                "/3/find/tt1727587",
                200,
                r#"{"movie_results":[{"id":45745}],"tv_results":[]}"#,
            ),
            ("/3/movie/45745", 200, MOVIE),
            ("/3/", 500, ""),
        ])
        .await;
        let r = p
            .similar(
                ContentKind::Movie,
                "tt1727587",
                &HashSet::new(),
                10,
                Some(&crate::SimilarPreferences::default()),
                &p.movie_pools,
            )
            .await;
        assert!(r.is_err(), "{r:?}");
    }

    #[tokio::test]
    async fn find_maps_imdb_to_tmdb_and_sends_token_only_as_header() {
        let (p, canned) = provider(vec![
            (
                "/3/find/tt1727587",
                200,
                r#"{"movie_results":[{"id":45745}],"tv_results":[]}"#,
            ),
            ("/3/movie/45745", 200, MOVIE),
        ])
        .await;
        let m = p.movie("tt1727587").await.unwrap();
        assert_eq!((m.imdb_id.as_str(), m.tmdb_id), ("tt1727587", Some(45745)));
        // Second lookup uses the learned id, no second /find.
        p.movie("tt1727587").await.unwrap();
        let asked = canned.asked.lock().unwrap().clone();
        assert_eq!(asked.iter().filter(|a| a.starts_with("/3/find")).count(), 1);
        assert!(
            asked
                .iter()
                .all(|a| !a.contains("eyJ") && !a.contains("api_key"))
        );
        let auth = canned.auth.lock().unwrap().clone();
        assert!(!auth.is_empty() && auth.iter().all(|a| a == "Bearer eyJtest-token"));
    }

    #[tokio::test]
    async fn find_empty_is_not_found() {
        let (p, _) = provider(vec![(
            "/3/find/",
            200,
            r#"{"movie_results":[],"tv_results":[]}"#,
        )])
        .await;
        assert!(matches!(
            p.movie("tt0000001").await,
            Err(CatalogError::NotFound)
        ));
        assert!(matches!(
            p.movie("nonsense").await,
            Err(CatalogError::NotFound)
        ));
        assert!(!p.is_rejected());
    }

    #[tokio::test]
    async fn unauthorized_marks_rejected() {
        let body = r#"{"status_code":7,"status_message":"Invalid API key","success":false}"#;
        let (p, canned) = provider(vec![("/3/", 401, body)]).await;
        assert!(matches!(
            p.movie("tt1727587").await,
            Err(CatalogError::Unauthorized)
        ));
        assert!(p.is_rejected());
        // Fails fast afterwards: nothing more is asked.
        let n = canned.asked.lock().unwrap().len();
        assert!(matches!(
            p.movie("tt0903747").await,
            Err(CatalogError::Unauthorized)
        ));
        assert_eq!(canned.asked.lock().unwrap().len(), n);
        assert!(!p.verify().await.unwrap());
    }

    #[tokio::test]
    async fn verify_accepts_a_good_token_and_rejects_a_bad_one() {
        let (good, _) = provider(vec![(
            "/3/authentication",
            200,
            r#"{"success":true,"status_code":1}"#,
        )])
        .await;
        assert!(good.verify().await.unwrap());
        let (bad, _) = provider(vec![(
            "/3/authentication",
            401,
            r#"{"success":false,"status_code":7}"#,
        )])
        .await;
        assert!(!bad.verify().await.unwrap());
        assert!(bad.is_rejected());
    }

    #[tokio::test]
    async fn show_loads_seasons_in_chunks() {
        let seasons: String = (0..=22)
            .map(|n| format!(r#"{{"season_number":{n}}}"#))
            .collect::<Vec<_>>()
            .join(",");
        let tv = format!(
            r#"{{"id":7,"name":"Long","external_ids":{{"imdb_id":"tt0000007"}},"seasons":[{seasons}]}}"#
        );
        let first: String = (0..20)
            .map(|n| format!(r#""season/{n}":{{"season_number":{n},"episodes":[{{"episode_number":1,"season_number":{n},"name":"E"}}]}}"#))
            .collect::<Vec<_>>()
            .join(",");
        let rest: String = (20..=22)
            .map(|n| format!(r#""season/{n}":{{"season_number":{n},"episodes":[{{"episode_number":1,"season_number":{n},"name":"E"}}]}}"#))
            .collect::<Vec<_>>()
            .join(",");
        let first = format!(r#"{{"id":7,{first}}}"#);
        let rest = format!(r#"{{"id":7,{rest}}}"#);
        let (p, canned) = provider(vec![
            (
                "/3/find/tt0000007",
                200,
                r#"{"movie_results":[],"tv_results":[{"id":7}]}"#,
            ),
            (
                "/3/tv/7?language=en-US&append_to_response=external_ids",
                200,
                &tv,
            ),
            (
                "/3/tv/7?language=en-US&append_to_response=season%2F0%2C",
                200,
                &first,
            ),
            (
                "/3/tv/7?language=en-US&append_to_response=season%2F20",
                200,
                &rest,
            ),
        ])
        .await;
        let show = p.show("tt0000007").await.unwrap();
        assert_eq!(show.summary.num_seasons, 22);
        assert_eq!(show.episodes.len(), 23);
        assert_eq!(show.episodes.first().map(|e| e.season), Some(0));
        assert_eq!(show.episodes.last().map(|e| e.season), Some(22));
        let tv_requests = canned
            .asked
            .lock()
            .unwrap()
            .iter()
            .filter(|a| a.starts_with("/3/tv/7"))
            .count();
        assert_eq!(tv_requests, 3);
    }

    fn movie(id: u64, director: &str, keyword: &str, votes: u32) -> String {
        format!(
            r#"{{"id":{id},"imdb_id":"tt{id:07}","title":"Film {id}","release_date":"2015-01-01",
            "genres":[{{"id":18,"name":"Drama"}}],"vote_average":7.0,"vote_count":{votes},"popularity":10.0,
            "keywords":{{"keywords":[{{"id":{kid},"name":"{keyword}"}}]}},
            "credits":{{"cast":[],"crew":[{{"id":{pid},"name":"{director}","job":"Director"}}]}}}}"#,
            kid = 100 + id,
            pid = director.len()
        )
    }

    #[tokio::test]
    async fn similar_pool_ranks_shared_keywords_and_maker_first() {
        let seed = movie(1, "Ann Maker", "vampire hunter", 500);
        let close = movie(2, "Ann Maker", "vampire", 300);
        let far = movie(3, "Bob Other", "lighthouse keeper", 3000);
        let mid = movie(4, "Bob Other", "vampire", 3000);
        let rows = r#"{"page":1,"total_pages":1,"results":[{"id":3,"genre_ids":[18],"vote_count":3000},{"id":4,"genre_ids":[18],"vote_count":3000},{"id":2,"genre_ids":[18],"vote_count":300}]}"#;
        let (p, canned) = provider(vec![
            (
                "/3/find/tt0000001",
                200,
                r#"{"movie_results":[{"id":1}],"tv_results":[]}"#,
            ),
            ("/3/movie/1?", 200, &seed),
            ("/3/movie/2?", 200, &close),
            ("/3/movie/3?", 200, &far),
            ("/3/movie/4?", 200, &mid),
            ("/3/discover/movie", 200, rows),
            ("/3/person/", 200, r#"{"cast":[],"crew":[]}"#),
            (
                "/3/search/",
                200,
                r#"{"page":1,"total_pages":0,"results":[]}"#,
            ),
        ])
        .await;
        let picks: Vec<Movie> = p
            .similar(
                ContentKind::Movie,
                "tt0000001",
                &std::collections::HashSet::new(),
                3,
                Some(&crate::SimilarPreferences::default()),
                &p.movie_pools,
            )
            .await
            .unwrap();
        let ids: Vec<&str> = picks.iter().map(|m| m.imdb_id.as_str()).collect();
        assert_eq!(ids.first(), Some(&"tt0000002"), "{ids:?}");
        assert!(
            !canned
                .asked
                .lock()
                .unwrap()
                .iter()
                .any(|url| url.contains("/recommendations"))
        );
        assert!(
            !ids.contains(&"tt0000001"),
            "the seed itself is never similar"
        );
    }

    #[tokio::test]
    async fn watched_titles_are_not_looked_up_for_more_like_this() {
        let row = |id: u64| format!(r#"{{"id":{id},"genre_ids":[18],"vote_count":900}}"#);
        // More than are looked up, the watched ones first in every list.
        let rows: Vec<String> = (2..=90).map(row).collect();
        let list = format!(
            r#"{{"page":1,"total_pages":1,"results":[{}]}}"#,
            rows.join(",")
        );
        let films: Vec<(String, String)> = (1..=90)
            .map(|id| {
                (
                    format!("/3/movie/{id}?"),
                    movie(id, "Ann Maker", "vampire", 900),
                )
            })
            .collect();
        let find = r#"{"movie_results":[{"id":1}],"tv_results":[]}"#;
        let mut answers = vec![
            ("/3/find/tt0000001", 200, find),
            ("/3/discover/movie", 200, list.as_str()),
            ("/3/person/", 200, r#"{"cast":[],"crew":[]}"#),
        ];
        answers.extend(films.iter().map(|(u, f)| (u.as_str(), 200, f.as_str())));
        let (p, canned) = provider(answers).await;
        let watched: HashMap<(Kind, String), u64> = (2..=60)
            .map(|id| ((Kind::Movie, format!("tt{id:07}")), id))
            .collect();
        let exclude = watched.keys().map(|(_, imdb)| imdb.clone()).collect();
        p.set_library_ids(watched);
        let picks: Vec<Movie> = p
            .similar(
                ContentKind::Movie,
                "tt0000001",
                &exclude,
                20,
                Some(&crate::SimilarPreferences::default()),
                &p.movie_pools,
            )
            .await
            .unwrap();
        assert_eq!(picks.len(), 20, "the row is full");
        let asked = canned.asked.lock().unwrap();
        assert!(
            !asked.iter().any(|u| u.contains("/3/movie/2?")),
            "{asked:?}"
        );
    }

    #[tokio::test]
    async fn one_slow_search_does_not_empty_more_like_this() {
        let rows =
            r#"{"page":1,"total_pages":1,"results":[{"id":2,"genre_ids":[18],"vote_count":300}]}"#;
        let (p, _) = slow_provider(
            vec![
                (
                    "/3/find/tt0000001",
                    200,
                    r#"{"movie_results":[{"id":1}],"tv_results":[]}"#,
                ),
                ("/3/movie/1?", 200, &movie(1, "Ann Maker", "vampire", 500)),
                ("/3/movie/2?", 200, &movie(2, "Ann Maker", "vampire", 300)),
                ("/3/discover/movie", 200, rows),
                ("/3/person/", 200, r#"{"cast":[],"crew":[]}"#),
            ],
            false,
            // Longer than the whole time a pool may take.
            Some(("/3/person/", Duration::from_secs(8))),
        )
        .await;
        let picks: Vec<Movie> = p
            .similar(
                ContentKind::Movie,
                "tt0000001",
                &std::collections::HashSet::new(),
                3,
                Some(&crate::SimilarPreferences::default()),
                &p.movie_pools,
            )
            .await
            .unwrap();
        let ids: Vec<&str> = picks.iter().map(|m| m.imdb_id.as_str()).collect();
        assert_eq!(ids, ["tt0000002"]);
    }

    /// A movie with these `(id, name)` keywords and genre ids.
    fn tagged(id: u64, votes: u32, genres: &[u32], keywords: &[(u64, &str)]) -> String {
        let kw: Vec<String> = keywords
            .iter()
            .map(|(id, name)| format!(r#"{{"id":{id},"name":"{name}"}}"#))
            .collect();
        let genres: Vec<String> = genres
            .iter()
            .map(|g| {
                format!(
                    r#"{{"id":{g},"name":"{}"}}"#,
                    if *g == 18 { "Drama" } else { "Action" }
                )
            })
            .collect();
        format!(
            r#"{{"id":{id},"imdb_id":"tt{id:07}","title":"Film {id}","original_language":"en",
            "release_date":"2015-01-01","genres":[{}],"vote_average":7.0,"vote_count":{votes},
            "popularity":10.0,"keywords":{{"keywords":[{}]}},"credits":{{"cast":[],"crew":[]}}}}"#,
            genres.join(","),
            kw.join(",")
        )
    }

    /// A list of `(id, votes, genre)` rows out of `total` titles.
    fn listed(total: u32, rows: &[(u64, u32, u32)]) -> String {
        let rows: Vec<String> = rows
            .iter()
            .map(|(id, votes, g)| {
                format!(r#"{{"id":{id},"genre_ids":[{g}],"vote_count":{votes}}}"#)
            })
            .collect();
        format!(
            r#"{{"page":1,"total_pages":1,"total_results":{total},"results":[{}]}}"#,
            rows.join(",")
        )
    }

    /// A film about a stage actor that mentions superheroes in passing (1),
    /// one that shares its real subjects (2), superhero hits (3 to 5).
    async fn stage_actor() -> (Arc<TmdbProvider>, Arc<Canned>) {
        let hero = (30, "superhero");
        let stage = [(10, "stage play"), (20, "aging actor"), hero];
        let seed = tagged(1, 9000, &[18], &stage);
        let close = tagged(2, 300, &[18], &stage[..2]);
        let hits: Vec<String> = (3..6)
            .map(|id| tagged(id, 30_000, &[28], &[hero]))
            .collect();
        provider(vec![
            (
                "/3/find/tt0000001",
                200,
                r#"{"movie_results":[{"id":1}],"tv_results":[]}"#,
            ),
            ("/3/movie/1?", 200, &seed),
            ("/3/movie/2?", 200, &close),
            ("/3/movie/3?", 200, &hits[0]),
            ("/3/movie/4?", 200, &hits[1]),
            ("/3/movie/5?", 200, &hits[2]),
            (
                "~/3/discover/movie with_keywords=10",
                200,
                &listed(90, &[(1, 9000, 18), (2, 300, 18)]),
            ),
            (
                "~/3/discover/movie with_keywords=20",
                200,
                &listed(25, &[(2, 300, 18)]),
            ),
            (
                "~/3/discover/movie with_keywords=30",
                200,
                &listed(700, &[(3, 30_000, 28), (4, 30_000, 28), (5, 30_000, 28)]),
            ),
            (
                "/3/discover/movie",
                200,
                &listed(3, &[(3, 30_000, 18), (4, 30_000, 18), (5, 30_000, 18)]),
            ),
            (
                "/3/search/",
                200,
                r#"{"page":1,"total_pages":0,"results":[]}"#,
            ),
        ])
        .await
    }

    #[tokio::test]
    async fn more_like_this_follows_the_real_subject_not_a_word_in_passing() {
        let (p, _) = stage_actor().await;
        let picks: Vec<Movie> = p
            .similar(
                ContentKind::Movie,
                "tt0000001",
                &std::collections::HashSet::new(),
                4,
                Some(&crate::SimilarPreferences::default()),
                &p.movie_pools,
            )
            .await
            .unwrap();
        let ids: Vec<&str> = picks.iter().map(|m| m.imdb_id.as_str()).collect();
        assert_eq!(ids.first(), Some(&"tt0000002"), "{ids:?}");
    }

    /// More like this for movie 1, without the `watched` ones, by number.
    async fn more_like_1(p: &Arc<TmdbProvider>, watched: &[u64]) -> Result<Vec<u64>, CatalogError> {
        let exclude: HashSet<String> = watched.iter().map(|id| format!("tt{id:07}")).collect();
        let preferences = crate::SimilarPreferences::default();
        let picks: Vec<Movie> = p
            .similar(
                ContentKind::Movie,
                "tt0000001",
                &exclude,
                10,
                Some(&preferences),
                &p.movie_pools,
            )
            .await?;
        let mut ids: Vec<u64> = picks.iter().filter_map(|m| m.tmdb_id).collect();
        ids.sort_unstable();
        Ok(ids)
    }

    /// Paths asked for since the last call.
    fn asked_since(canned: &Canned) -> Vec<String> {
        std::mem::take(&mut *canned.asked.lock().unwrap())
    }

    #[tokio::test]
    async fn a_title_no_longer_watched_comes_back_to_more_like_this() {
        let (p, canned) = stage_actor().await;
        // Known from the library before the page is opened.
        p.details(Kind::Movie, 2).await.unwrap();
        assert_eq!(more_like_1(&p, &[2]).await.unwrap(), [3, 4, 5]);
        asked_since(&canned);
        assert_eq!(more_like_1(&p, &[]).await.unwrap(), [2, 3, 4, 5]);
        // Marking more as watched only ranks again, and so does taking back
        // what was known when the pool was built.
        let key = "tmdb|Movie|tt0000001";
        let pool = p.movie_pools.get(key).unwrap();
        for watched in [&[3, 4][..], &[2], &[3], &[]] {
            let left: Vec<u64> = (2..6).filter(|id| !watched.contains(id)).collect();
            assert_eq!(more_like_1(&p, watched).await.unwrap(), left);
        }
        assert!(Arc::ptr_eq(&pool, &p.movie_pools.get(key).unwrap()));
        // Everything needed was there already.
        assert_eq!(asked_since(&canned), Vec::<String>::new());
    }

    #[tokio::test]
    async fn with_everything_watched_more_like_this_is_empty_not_a_failure() {
        let (p, _) = stage_actor().await;
        for id in 2..6 {
            p.details(Kind::Movie, id).await.unwrap();
        }
        assert_eq!(more_like_1(&p, &[2, 3, 4, 5]).await.unwrap(), [0; 0]);
        assert_eq!(more_like_1(&p, &[2, 3, 5]).await.unwrap(), [4]);
    }

    /// Movie 1 and what its genre list has on Christmas Eve 2026: 2 comes out
    /// today, 3 in two days, as the list says, and 4 a day later, which only
    /// its details tell.
    async fn some_not_out_yet() -> (Arc<TmdbProvider>, Arc<Canned>) {
        let drama = [(10, "stage play")];
        let on = |id: u64, date: &str| tagged(id, 900, &[18], &drama).replace("2015-01-01", date);
        let rows = listed(3, &[(2, 900, 18), (3, 900, 18), (4, 900, 18)])
            .replace(r#""id":3,"#, r#""id":3,"release_date":"2026-12-26","#);
        let (p, canned) = provider(vec![
            (
                "/3/find/tt0000001",
                200,
                r#"{"movie_results":[{"id":1}],"tv_results":[]}"#,
            ),
            ("/3/movie/1?", 200, &on(1, "2015-01-01")),
            ("/3/movie/2?", 200, &on(2, "2026-12-24")),
            ("/3/movie/3?", 200, &on(3, "2026-12-26")),
            ("/3/movie/4?", 200, &on(4, "2026-12-27")),
            ("/3/discover/movie", 200, &rows),
            (
                "/3/search/",
                200,
                r#"{"page":1,"total_pages":0,"results":[]}"#,
            ),
        ])
        .await;
        p.clock.set(phoenix_core::Day::parse("2026-12-24").unwrap());
        (p, canned)
    }

    #[tokio::test]
    async fn a_movie_joins_more_like_this_on_its_release_day() {
        let (p, canned) = some_not_out_yet().await;
        let day = |text: &str| phoenix_core::Day::parse(text).unwrap();
        // 2 comes out today, so it counts. No lookup went to 3.
        assert_eq!(more_like_1(&p, &[]).await.unwrap(), [2]);
        let asked = asked_since(&canned);
        assert!(
            !asked.iter().any(|a| a.starts_with("/3/movie/3?")),
            "{asked:?}"
        );
        // The same pool answers while nothing has changed.
        p.clock.set(day("2026-12-25"));
        assert_eq!(more_like_1(&p, &[]).await.unwrap(), [2]);
        assert_eq!(asked_since(&canned), Vec::<String>::new());
        // It is gathered again once 3 is out, and 4 joins from the same pool.
        p.clock.set(day("2026-12-26"));
        assert_eq!(more_like_1(&p, &[]).await.unwrap(), [2, 3]);
        assert_eq!(asked_since(&canned).len(), 1);
        p.clock.set(day("2026-12-27"));
        assert_eq!(more_like_1(&p, &[]).await.unwrap(), [2, 3, 4]);
        assert_eq!(asked_since(&canned), Vec::<String>::new());
    }

    #[tokio::test]
    async fn details_without_a_day_get_the_one_a_list_gave() {
        let (p, _) = provider(vec![
            (
                "/3/movie/2?",
                200,
                r#"{"id":2,"imdb_id":"tt0000002","title":"Two"}"#,
            ),
            (
                "/3/movie/3?",
                200,
                &tagged(3, 9, &[18], &[]).replace("2015-01-01", "2026-12-20"),
            ),
        ])
        .await;
        let day = |text: &str| phoenix_core::Day::parse(text).unwrap();
        p.clock.set(day("2026-12-24"));
        let row = |id: u64, date: Option<&str>| ListItem {
            id,
            release_date: date.map(str::to_owned),
            ..ListItem::default()
        };
        let released = async |imdb: &str| p.movie(imdb).await.unwrap().release.date;
        p.remember_id("tt0000002", Kind::Movie, 2);
        p.remember_id("tt0000003", Kind::Movie, 3);
        assert_eq!(released("tt0000002").await, None);
        // Put off from January to March, says the newer list, and a third one
        // knows nothing.
        for date in [Some("2027-03-05"), Some("2027-01-14"), Some(""), None] {
            p.note_days(Kind::Movie, &[row(2, date), row(3, date)]);
        }
        assert_eq!(released("tt0000002").await, Some(day("2027-03-05")));
        assert_eq!(
            p.announced(Kind::Movie, &row(2, None)),
            Some(day("2027-03-05"))
        );
        // Details with a day of their own know better.
        assert_eq!(released("tt0000003").await, Some(day("2026-12-20")));
        // A series has the same number as some movie.
        assert_eq!(p.announced(Kind::Tv, &row(2, None)), None);
        p.note_days(Kind::Tv, &[row(4, Some("2027-03-05"))]);
        assert_eq!(p.noted_day(4), None);
    }

    /// Movie 1 has two subjects, each brings one title (2 and 3).
    async fn two_subjects() -> (Arc<TmdbProvider>, Arc<Canned>) {
        let stage = [(10, "stage play"), (20, "aging actor")];
        let movies = [
            tagged(1, 9000, &[18], &stage),
            tagged(2, 300, &[18], &stage[..1]),
            tagged(3, 300, &[18], &stage[1..]),
        ];
        let empty = r#"{"page":1,"total_pages":0,"total_results":0,"results":[]}"#;
        provider(vec![
            (
                "/3/find/tt0000001",
                200,
                r#"{"movie_results":[{"id":1}],"tv_results":[]}"#,
            ),
            ("/3/movie/1?", 200, &movies[0]),
            ("/3/movie/2?", 200, &movies[1]),
            ("/3/movie/3?", 200, &movies[2]),
            (
                "~/3/discover/movie with_keywords=10",
                200,
                &listed(90, &[(2, 300, 18)]),
            ),
            (
                "~/3/discover/movie with_keywords=20",
                200,
                &listed(90, &[(3, 300, 18)]),
            ),
            ("/3/discover/movie", 200, empty),
            ("/3/search/", 200, empty),
        ])
        .await
    }

    /// Movie 1 is a crime thriller. 2 is a crime comedy, 3 a crime film tagged as
    /// action and not as a thriller; nothing else tells them apart.
    #[tokio::test]
    async fn a_related_genre_puts_a_film_before_one_with_an_unrelated_genre() {
        let (drama, comedy, crime) = (18, 35, 80);
        let heist = [(10, "bank heist")];
        let movies = [
            tagged(1, 9000, &[drama, crime, 53], &heist),
            tagged(2, 300, &[drama, crime, comedy], &heist),
            tagged(3, 300, &[drama, crime, 28], &heist),
        ];
        let empty = r#"{"page":1,"total_pages":0,"total_results":0,"results":[]}"#;
        let found = listed(90, &[(2, 300, 18), (3, 300, 18)]);
        let (p, _) = provider(vec![
            (
                "/3/find/tt0000001",
                200,
                r#"{"movie_results":[{"id":1}],"tv_results":[]}"#,
            ),
            ("/3/movie/1?", 200, &movies[0]),
            ("/3/movie/2?", 200, &movies[1]),
            ("/3/movie/3?", 200, &movies[2]),
            ("~/3/discover/movie with_keywords=10", 200, &found),
            ("/3/discover/movie", 200, empty),
            ("/3/search/", 200, empty),
        ])
        .await;
        let settings = crate::SimilarPreferences::default();
        let (kind, none) = (ContentKind::Movie, HashSet::new());
        let picks: Vec<Movie> = p
            .similar(
                kind,
                "tt0000001",
                &none,
                10,
                Some(&settings),
                &p.movie_pools,
            )
            .await
            .unwrap();
        let ids: Vec<_> = picks.iter().filter_map(|m| m.tmdb_id).collect();
        assert_eq!(ids, [3, 2]);
    }

    /// Casablanca (289) and To Have and Have Not (22584) share a war, a romance
    /// and film noir in the facts that come with the app; no list here has it.
    #[tokio::test]
    async fn wikidata_facts_lead_to_a_film_no_list_has() {
        let empty = r#"{"page":1,"total_pages":0,"total_results":0,"results":[]}"#;
        let lists = listed(90, &[(3, 300, 18)]);
        let (mut p, canned) = provider(vec![
            (
                "/3/find/tt0034583",
                200,
                r#"{"movie_results":[{"id":289}],"tv_results":[]}"#,
            ),
            (
                "/3/movie/289?",
                200,
                &tagged(289, 9000, &[18], &[(10, "nightclub")]),
            ),
            (
                "/3/movie/22584?",
                200,
                &tagged(22584, 900, &[18], &[(10, "nightclub")]),
            ),
            ("/3/movie/3?", 200, &tagged(3, 300, &[18], &[])),
            ("/3/discover/movie", 200, &lists),
            ("/3/search/", 200, empty),
        ])
        .await;
        Arc::get_mut(&mut p).unwrap().facts = Bundle::get;
        let row = async |watched: &[&str]| -> Vec<u64> {
            let exclude: HashSet<String> = watched.iter().map(|id| (*id).to_owned()).collect();
            let kind = ContentKind::Movie;
            let settings = crate::SimilarPreferences::default();
            let pools = &p.movie_pools;
            let picks: Vec<Movie> = p
                .similar(kind, "tt0034583", &exclude, 10, Some(&settings), pools)
                .await
                .unwrap();
            picks.iter().filter_map(|m| m.tmdb_id).collect()
        };
        // Watched: not even looked up.
        assert_eq!(row(&["tt0037382"]).await, [3]);
        let asked = asked_since(&canned);
        assert!(!asked.iter().any(|a| a.contains("/movie/22584")));
        // It comes back with one request for its page, none to find its number.
        assert_eq!(row(&[]).await, [22584, 3]);
        let asked = asked_since(&canned);
        assert!(asked.iter().any(|a| a.contains("/movie/22584")));
        assert!(!asked.iter().any(|a| a.contains("/find/")), "{asked:?}");
        // Never more pages than without the facts.
        let pages = asked.iter().filter(|a| a.contains("/3/movie/")).count();
        assert!(pages <= 60, "{pages}");
        // The facts don't tell when a film comes out, its page does (2015 here).
        let day = |text: &str| phoenix_core::Day::parse(text).unwrap();
        p.clock.set(day("2014-12-31"));
        assert_eq!(row(&[]).await, [0; 0]);
        p.clock.set(day("2015-01-01"));
        assert_eq!(row(&[]).await, [22584, 3]);
    }

    /// Only the facts lead to it, and a list says it isn't out yet: the row
    /// notices when it is.
    #[tokio::test]
    async fn a_film_only_the_facts_know_joins_the_kept_row_when_it_is_out() {
        let empty = r#"{"page":1,"total_pages":0,"total_results":0,"results":[]}"#;
        let lists = listed(90, &[(3, 300, 18)]);
        let (mut p, canned) = provider(vec![
            (
                "/3/find/tt0034583",
                200,
                r#"{"movie_results":[{"id":289}],"tv_results":[]}"#,
            ),
            (
                "/3/movie/289?",
                200,
                &tagged(289, 9000, &[18], &[(10, "nightclub")]),
            ),
            (
                "/3/movie/22584?",
                200,
                &tagged(22584, 900, &[18], &[(10, "nightclub")]),
            ),
            ("/3/movie/3?", 200, &tagged(3, 300, &[18], &[])),
            ("/3/discover/movie", 200, &lists),
            ("/3/search/", 200, empty),
        ])
        .await;
        Arc::get_mut(&mut p).unwrap().facts = Bundle::get;
        let day = |text: &str| phoenix_core::Day::parse(text).unwrap();
        p.clock.set(day("2026-12-24"));
        let row = async || -> Vec<u64> {
            let settings = crate::SimilarPreferences::default();
            let (none, pools) = (HashSet::new(), &p.movie_pools);
            let picks: Vec<Movie> = p
                .similar(
                    ContentKind::Movie,
                    "tt0034583",
                    &none,
                    10,
                    Some(&settings),
                    pools,
                )
                .await
                .unwrap();
            picks.iter().filter_map(|m| m.tmdb_id).collect()
        };
        let list_says = |date: &str| {
            let row = ListItem {
                id: 22584,
                release_date: Some(date.into()),
                ..ListItem::default()
            };
            p.note_days(Kind::Movie, &[row]);
        };
        list_says("2027");
        assert_eq!(row().await, [3]);
        asked_since(&canned);
        assert_eq!(row().await, [3]);
        assert_eq!(asked_since(&canned), [""; 0], "kept while it waits");
        list_says("2026-12-18");
        assert_eq!(row().await, [22584, 3]);
        asked_since(&canned);
        assert_eq!(row().await, [22584, 3]);
        assert_eq!(asked_since(&canned), [""; 0], "and from then on");

        // The same when only the library knows, by its IMDb id, and which movie
        // that is on TMDB turns out later.
        p.releases.clear();
        p.movie_pools.clear();
        list_says("2027");
        assert_eq!(row().await, [3]);
        let release = phoenix_core::Release {
            date: Some(day("2026-12-18")),
            in_the_making: false,
        };
        let today = p.clock.today();
        let from = phoenix_core::ReleaseSource::Unknown;
        p.releases
            .note_saved("tt0037382", (release, Some(2026)), from, today);
        assert_eq!(row().await, [3]);
        p.releases.link("tt0037382", 22584);
        assert_eq!(row().await, [22584, 3]);
    }

    #[tokio::test]
    async fn what_failed_is_asked_for_again_soon_and_only_that() {
        for (broken, found, again) in [
            // One keyword's list, or one title's details.
            (
                "~with_keywords=20",
                &[2][..],
                &["with_keywords=20", "/movie/3?"][..],
            ),
            ("/3/movie/3?", &[2], &["/movie/3?"]),
            // A list that would have been empty anyway may have had titles.
            ("/3/search/", &[2, 3], &["/3/search/"]),
        ] {
            let (p, canned) = two_subjects().await;
            *canned.broken.lock().unwrap() = Some(broken.to_owned());
            // What did arrive is shown, and kept for a moment.
            assert_eq!(more_like_1(&p, &[]).await.unwrap(), found, "{broken}");
            *canned.broken.lock().unwrap() = None;
            asked_since(&canned);
            assert_eq!(more_like_1(&p, &[]).await.unwrap(), found, "{broken}");
            assert_eq!(asked_since(&canned), Vec::<String>::new(), "{broken}");

            p.movie_pools.age(crate::cinemeta::PARTIAL_TTL);
            assert_eq!(more_like_1(&p, &[]).await.unwrap(), [2, 3], "{broken}");
            let asked = asked_since(&canned);
            assert_eq!(asked.len(), again.len(), "{broken}: {asked:?}");
            for path in again {
                assert!(asked.iter().any(|a| a.contains(path)), "{asked:?}");
            }
            // Now it is complete and stays.
            p.movie_pools.age(crate::cinemeta::PARTIAL_TTL);
            assert_eq!(more_like_1(&p, &[]).await.unwrap(), [2, 3], "{broken}");
            assert_eq!(asked_since(&canned), Vec::<String>::new(), "{broken}");
        }
    }

    /// Broken JSON, and an error report that comes with 200: neither may be
    /// kept, or the row lacks a title for a week.
    #[tokio::test]
    async fn an_unreadable_answer_is_asked_for_again_also_after_a_restart() {
        for (n, garbled) in [
            r#"{"page":1,"results":["#,
            r#"{"success":false,"status_code":11,"status_message":"Internal error"}"#,
        ]
        .into_iter()
        .enumerate()
        {
            for (m, broken) in ["~with_keywords=20", "/3/movie/3?"].into_iter().enumerate() {
                let (_, plain) = two_subjects().await;
                let canned = Arc::new(Canned {
                    routes: plain.routes.clone(),
                    garbled: Some(garbled),
                    ..Canned::default()
                });
                let base = test_server::start(Arc::clone(&canned)).await;
                let dir = format!("phoenix-garbled-{}-{n}{m}", std::process::id());
                let dir = std::env::temp_dir().join(dir);
                let _ = std::fs::remove_dir_all(&dir);
                let open = || {
                    let token = TmdbToken::new("eyJtest-token").unwrap();
                    let http = reqwest::Client::new();
                    let mut p = TmdbProvider::with_base(token, http, Some(dir.clone()), &base);
                    p.facts = || None;
                    Arc::new(p)
                };
                let (running, seen) = (open(), format!("{broken} {garbled}"));
                *canned.broken.lock().unwrap() = Some(broken.to_owned());
                assert_eq!(more_like_1(&running, &[]).await.unwrap(), [2], "{seen}");
                *canned.broken.lock().unwrap() = None;
                asked_since(&canned);
                // The app that kept running, and one started afresh.
                running.movie_pools.age(crate::cinemeta::PARTIAL_TTL);
                let row = more_like_1(&running, &[]).await.unwrap();
                assert_eq!(row, [2, 3], "{seen}");
                let asked = asked_since(&canned);
                assert!(asked.len() <= 2, "only what was unreadable: {asked:?}");
                let row = more_like_1(&open(), &[]).await.unwrap();
                assert_eq!(row, [2, 3], "{seen}");
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }

    #[tokio::test]
    async fn a_title_tmdb_no_longer_has_is_no_failure() {
        let (p, canned) = two_subjects().await;
        // Listed, but its page is gone (404).
        let gone = Canned {
            routes: canned
                .routes
                .iter()
                .filter(|(path, _, _)| path != "/3/movie/3?")
                .cloned()
                .collect(),
            ..Canned::default()
        };
        let gone = Arc::new(gone);
        let base = test_server::start(Arc::clone(&gone)).await;
        let token = TmdbToken::new("eyJtest-token").unwrap();
        let mut p2 = TmdbProvider::with_base(token, reqwest::Client::new(), None, &base);
        p2.facts = || None;
        let p2 = Arc::new(p2);
        drop(p);
        assert_eq!(more_like_1(&p2, &[]).await.unwrap(), [2]);
        asked_since(&gone);
        p2.movie_pools.age(crate::cinemeta::PARTIAL_TTL);
        assert_eq!(more_like_1(&p2, &[]).await.unwrap(), [2]);
        assert_eq!(asked_since(&gone), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_title_like_no_other_has_an_empty_row_but_a_failed_search_an_error() {
        let empty = r#"{"page":1,"total_pages":0,"total_results":0,"results":[]}"#;
        let seed = tagged(1, 9000, &[18], &[(10, "stage play")]);
        let (p, canned) = provider(vec![
            (
                "/3/find/tt0000001",
                200,
                r#"{"movie_results":[{"id":1}],"tv_results":[]}"#,
            ),
            ("/3/movie/1?", 200, &seed),
            ("/3/", 200, empty),
        ])
        .await;
        *canned.broken.lock().unwrap() = Some("~with_keywords=".into());
        assert!(more_like_1(&p, &[]).await.is_err());
        *canned.broken.lock().unwrap() = None;
        // An error isn't kept.
        assert_eq!(more_like_1(&p, &[]).await.unwrap(), [0; 0]);
        asked_since(&canned);
        assert_eq!(more_like_1(&p, &[]).await.unwrap(), [0; 0]);
        assert_eq!(asked_since(&canned), Vec::<String>::new());
    }

    #[tokio::test]
    async fn taste_titles_search_a_favourites_subjects_and_leave_out_seen_titles() {
        let (p, canned) = stage_actor().await;
        let liked = [(ContentKind::Movie, "tt0000001".to_owned())];
        let mut seen = std::collections::HashSet::from(["tt0000001".to_owned()]);
        let ids = |v: Vec<crate::ProfiledTitle>| -> Vec<String> {
            v.into_iter().map(|p| p.profile.imdb_id).collect()
        };
        let found = ids(p
            .taste_titles(
                ContentKind::Movie,
                &liked,
                &[],
                &seen,
                RetrievalSignals::default(),
            )
            .await);
        assert_eq!(
            found.first().map(String::as_str),
            Some("tt0000002"),
            "{found:?}"
        );
        assert!(!found.contains(&"tt0000001".to_owned()), "{found:?}");
        let asked = canned.asked.lock().unwrap().clone();
        assert!(
            asked.iter().all(|a| !a.contains("/recommendations")),
            "{asked:?}"
        );

        // Rare subjects now weigh more than common ones in the ranking.
        let keys = ["kw:20".to_owned(), "superhero".to_owned()];
        let w = p.theme_weights(Kind::Movie, keys.iter());
        assert!(w["kw:20"] > 1.3 * w["superhero"], "{w:?}");

        seen.insert("tt0000002".into());
        let found = ids(p
            .taste_titles(
                ContentKind::Movie,
                &liked,
                &[],
                &seen,
                RetrievalSignals::default(),
            )
            .await);
        assert!(!found.contains(&"tt0000002".to_owned()), "{found:?}");
        assert!(
            p.taste_titles(
                ContentKind::Movie,
                &[],
                &[],
                &seen,
                RetrievalSignals::default()
            )
            .await
            .is_empty()
        );
    }

    #[tokio::test]
    async fn saved_library_ids_only_tell_which_titles_are_seen() {
        let (p, _) = provider(vec![("/3/movie/45745", 200, MOVIE)]).await;
        let seen = HashSet::from(["tt1727587".to_owned(), "tt0000009".to_owned()]);
        let saved = |movie, show| {
            HashMap::from([
                ((Kind::Movie, "tt1727587".to_owned()), movie),
                ((Kind::Tv, "tt0000009".to_owned()), show),
            ])
        };
        p.set_library_ids(saved(7, 9));
        assert_eq!(p.seen_ids(Kind::Movie, &seen), HashSet::from([7]));
        assert_eq!(p.seen_ids(Kind::Tv, &seen), HashSet::from([9]));
        // An out of date id is never used to look the title up.
        assert_eq!(p.known_id(Kind::Movie, "tt1727587"), None);
        // What TMDB says now wins over what was saved.
        p.movie_details(45745).await.unwrap();
        assert_eq!(p.known_id(Kind::Movie, "tt1727587"), Some(45745));
        assert_eq!(p.seen_ids(Kind::Movie, &seen), HashSet::from([45745]));
        // Removing the library removes its ids.
        p.set_library_ids(HashMap::new());
        assert!(p.seen_ids(Kind::Tv, &seen).is_empty());
    }

    #[tokio::test]
    async fn a_subject_of_the_library_brings_titles_no_favourite_does() {
        let (p, _) = stage_actor().await;
        let liked = [(ContentKind::Movie, "tt0000002".to_owned())];
        let seen = HashSet::from(["tt0000002".to_owned()]);
        // The favourite has nothing to do with superheroes, the library does.
        p.details(Kind::Movie, 3).await.unwrap();
        let hero = [("superhero".to_owned(), 0.5)];
        for (subjects, expected) in [(&[][..], false), (&hero[..], true)] {
            let found = p
                .taste_titles(
                    ContentKind::Movie,
                    &liked,
                    subjects,
                    &seen,
                    RetrievalSignals::default(),
                )
                .await;
            let hit = found.iter().any(|t| t.profile.imdb_id == "tt0000004");
            assert_eq!(hit, expected, "{subjects:?}");
        }
    }

    #[tokio::test]
    async fn a_subject_is_counted_once_from_a_title_that_has_it_and_can_be_saved() {
        let (p, canned) = stage_actor().await;
        let keys = ["kw:20".to_owned(), "superhero".to_owned()];
        assert!(!p.subject_counted(Kind::Movie, &keys[0]));
        assert!(p.theme_fame(Kind::Movie, keys.iter()).is_empty());
        for key in &keys {
            // Nothing is known about the keyword but a title that has it.
            p.count_subject(Kind::Movie, key, "tt0000001")
                .await
                .unwrap();
            assert!(p.subject_counted(Kind::Movie, key), "{key}");
        }
        let fame = p.theme_fame(Kind::Movie, keys.iter());
        assert!(fame["superhero"] > 10.0 * fame["kw:20"], "{fame:?}");
        let asked = canned.asked.lock().unwrap().len();
        p.count_subject(Kind::Movie, &keys[0], "tt0000001")
            .await
            .unwrap();
        assert_eq!(canned.asked.lock().unwrap().len(), asked);

        let saved = p.subject_facts(Kind::Movie, keys.iter());
        let (other, canned) = stage_actor().await;
        other.learn_subjects(&saved);
        assert_eq!(other.theme_fame(Kind::Movie, keys.iter()), fame);
        assert!(other.subject_counted(Kind::Movie, &keys[1]));
        assert!(!other.subject_counted(Kind::Tv, &keys[1]));
        assert!(canned.asked.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn tmdb_recommendations_retrieve_candidates_filter_adult_and_warm_cache_only_home() {
        let seed = movie(1, "Ann Maker", "vampire hunter", 500);
        let discover_hit = movie(2, "Bob Other", "lighthouse keeper", 3000);
        // Only returned by `/movie/1/recommendations` (not in discover/credits):
        let rec_hit = movie(5, "Ann Maker", "vampire", 800);
        let adult_hit = movie(6, "Ann Maker", "vampire", 800);
        let wrong_kind = movie(7, "Ann Maker", "vampire", 800);
        let discover_rows =
            r#"{"page":1,"total_pages":1,"results":[{"id":2,"genre_ids":[18],"vote_count":3000}]}"#;
        let rec_rows = r#"{"page":1,"total_pages":1,"results":[
            {"id":5,"media_type":"movie","adult":false,"genre_ids":[18],"vote_count":800},
            {"id":6,"media_type":"movie","adult":true,"genre_ids":[18],"vote_count":800},
            {"id":7,"media_type":"tv","adult":false,"genre_ids":[18],"vote_count":800}
        ]}"#;
        let (p, canned) = test_provider(
            vec![
                (
                    "/3/find/tt0000001",
                    200,
                    r#"{"movie_results":[{"id":1}],"tv_results":[]}"#,
                ),
                ("/3/movie/1/recommendations", 200, rec_rows),
                ("/3/movie/1?", 200, &seed),
                ("/3/movie/2?", 200, &discover_hit),
                ("/3/movie/5?", 200, &rec_hit),
                ("/3/movie/6?", 200, &adult_hit),
                ("/3/movie/7?", 200, &wrong_kind),
                ("/3/discover/movie", 200, discover_rows),
                ("/3/person/", 200, r#"{"cast":[],"crew":[]}"#),
                (
                    "/3/search/",
                    200,
                    r#"{"page":1,"total_pages":0,"results":[]}"#,
                ),
            ],
            true,
        )
        .await;

        // Cold Home check: zero network requests before Details opens the seed.
        assert!(
            p.cached_recommendation_titles(ContentKind::Movie, "tt0000001")
                .await
                .is_empty()
        );
        assert!(canned.asked.lock().unwrap().is_empty());

        // Open Details: fetches `/movie/1/recommendations` (never `/similar`),
        // filters out adult (6) and wrong kind (7), retains rec_hit (5) above discover_hit (2).
        let picks: Vec<Movie> = p
            .similar(
                ContentKind::Movie,
                "tt0000001",
                &std::collections::HashSet::new(),
                5,
                Some(&crate::SimilarPreferences::default()),
                &p.movie_pools,
            )
            .await
            .unwrap();
        let ids: Vec<&str> = picks.iter().map(|m| m.imdb_id.as_str()).collect();
        assert_eq!(ids, ["tt0000005", "tt0000002"]);
        let asked_after_details = canned.asked.lock().unwrap().len();
        assert!(
            canned
                .asked
                .lock()
                .unwrap()
                .iter()
                .any(|u| u.contains("/movie/1/recommendations"))
        );
        assert!(
            !canned
                .asked
                .lock()
                .unwrap()
                .iter()
                .any(|u| u.contains("/similar")),
            "TMDB /similar must stay unused"
        );

        // Warm Home check: reads cached `/recommendations` page with ZERO extra HTTP requests.
        let warm = p
            .cached_recommendation_titles(ContentKind::Movie, "tt0000001")
            .await;
        assert_eq!(warm, ["tt0000005"]);
        assert_eq!(canned.asked.lock().unwrap().len(), asked_after_details);
    }

    #[tokio::test]
    async fn tmdb_recommendations_429_or_error_leaves_existing_pool_usable() {
        let seed = movie(1, "Ann Maker", "vampire hunter", 500);
        let discover_hit = movie(2, "Ann Maker", "vampire", 300);
        let discover_rows =
            r#"{"page":1,"total_pages":1,"results":[{"id":2,"genre_ids":[18],"vote_count":300}]}"#;
        // 1) 404 / error on `/recommendations`: uncached discover candidates stay usable.
        let (p_err, _) = test_provider(
            vec![
                (
                    "/3/find/tt0000001",
                    200,
                    r#"{"movie_results":[{"id":1}],"tv_results":[]}"#,
                ),
                ("/3/movie/1/recommendations", 404, r#"{"status_code":34}"#),
                ("/3/movie/1?", 200, &seed),
                ("/3/movie/2?", 200, &discover_hit),
                ("/3/discover/movie", 200, discover_rows),
                ("/3/person/", 200, r#"{"cast":[],"crew":[]}"#),
                (
                    "/3/search/",
                    200,
                    r#"{"page":1,"total_pages":0,"results":[]}"#,
                ),
            ],
            true,
        )
        .await;
        let picks: Vec<Movie> = p_err
            .similar(
                ContentKind::Movie,
                "tt0000001",
                &std::collections::HashSet::new(),
                3,
                Some(&crate::SimilarPreferences::default()),
                &p_err.movie_pools,
            )
            .await
            .unwrap();
        assert_eq!(picks.len(), 1);
        assert_eq!(picks[0].imdb_id, "tt0000002");

        // 2) 429 rate-limit on `/recommendations` activates host cooldown, yet
        //    already-cached seed + candidate details still produce a usable pool.
        let (p_429, _) = test_provider(
            vec![
                (
                    "/3/find/tt0000001",
                    200,
                    r#"{"movie_results":[{"id":1}],"tv_results":[]}"#,
                ),
                (
                    "/3/find/tt0000002",
                    200,
                    r#"{"movie_results":[{"id":2}],"tv_results":[]}"#,
                ),
                ("/3/movie/1/recommendations", 429, r#"{"status_code":25}"#),
                ("/3/movie/1?", 200, &seed),
                ("/3/movie/2?", 200, &discover_hit),
                ("/3/discover/movie", 200, discover_rows),
                ("/3/person/", 200, r#"{"cast":[],"crew":[]}"#),
                (
                    "/3/search/",
                    200,
                    r#"{"page":1,"total_pages":0,"results":[]}"#,
                ),
            ],
            true,
        )
        .await;
        // Pre-warm movie 2 in cache before 429 triggers cooldown.
        let _ = p_429.movie("tt0000002").await.unwrap();
        let picks_429: Vec<Movie> = p_429
            .similar(
                ContentKind::Movie,
                "tt0000001",
                &std::collections::HashSet::new(),
                3,
                Some(&crate::SimilarPreferences::default()),
                &p_429.movie_pools,
            )
            .await
            .unwrap();
        assert_eq!(picks_429.len(), 1);
        assert_eq!(picks_429[0].imdb_id, "tt0000002");
    }

    #[tokio::test]
    async fn tmdb_recommendations_survive_72_candidate_prescore_cutoff() {
        let seed = movie(1, "Ann Maker", "vampire hunter", 500);
        // Strong match that appears ONLY in `/recommendations`, with lower vote_count
        // than the 80 discover filler rows so it would be dropped without prescore weight.
        let rec_hit = movie(5, "Ann Maker", "vampire", 400);
        let mut filler_rows = Vec::new();
        let mut filler_movies = Vec::new();
        for id in 100u64..180 {
            filler_rows.push(format!(
                r#"{{"id":{id},"genre_ids":[18],"vote_count":5000}}"#
            ));
            filler_movies.push((
                format!("/3/movie/{id}?"),
                movie(id, "Generic Dir", "generic drama", 5000),
            ));
        }
        let discover_json = format!(
            r#"{{"page":1,"total_pages":1,"results":[{}]}}"#,
            filler_rows.join(",")
        );
        let rec_json = r#"{"page":1,"total_pages":1,"results":[{"id":5,"media_type":"movie","adult":false,"genre_ids":[18],"vote_count":400}]}"#;
        let mut routes: Vec<(&str, u16, &str)> = vec![
            (
                "/3/find/tt0000001",
                200,
                r#"{"movie_results":[{"id":1}],"tv_results":[]}"#,
            ),
            ("/3/movie/1/recommendations", 200, rec_json),
            ("/3/movie/1?", 200, &seed),
            ("/3/movie/5?", 200, &rec_hit),
            ("/3/discover/movie", 200, &discover_json),
            ("/3/person/", 200, r#"{"cast":[],"crew":[]}"#),
            (
                "/3/search/",
                200,
                r#"{"page":1,"total_pages":0,"results":[]}"#,
            ),
        ];
        for (path, body) in &filler_movies {
            routes.push((path.as_str(), 200, body.as_str()));
        }
        let (p, _) = test_provider(routes, true).await;
        let picks: Vec<Movie> = p
            .similar(
                ContentKind::Movie,
                "tt0000001",
                &std::collections::HashSet::new(),
                5,
                Some(&crate::SimilarPreferences::default()),
                &p.movie_pools,
            )
            .await
            .unwrap();
        let ids: Vec<&str> = picks.iter().map(|m| m.imdb_id.as_str()).collect();
        assert_eq!(
            ids.first(),
            Some(&"tt0000005"),
            "TMDB /recommendations candidate must survive the 72-title cutoff: {ids:?}"
        );
    }

    fn tv_detail(id: u64, title: &str, lang: Option<&str>, genres: &[(u32, &str)]) -> String {
        let genres: Vec<String> = genres
            .iter()
            .map(|(gid, name)| format!(r#"{{"id":{gid},"name":"{name}"}}"#))
            .collect();
        let lang_field = lang
            .map(|l| format!(r#","original_language":"{l}""#))
            .unwrap_or_default();
        format!(
            r#"{{"id":{id},"name":"{title}"{lang_field},"first_air_date":"2023-01-10",
            "genres":[{}],"vote_average":8.1,"vote_count":500,"popularity":40.0,
            "external_ids":{{"imdb_id":"tt{id:07}"}},"keywords":{{"results":[]}},
            "credits":{{"cast":[],"crew":[]}},"created_by":[]}}"#,
            genres.join(",")
        )
    }

    #[tokio::test]
    async fn tmdb_list_shows_filters_anime_before_limit_and_skips_list_row_hydration() {
        let page1 = r#"{"page":1,"total_pages":1,"results":[
            {"id":10,"name":"Anime One","genre_ids":[16,10759],"original_language":"ja","vote_count":500},
            {"id":11,"name":"Anime Two","genre_ids":[16],"original_language":"ja","vote_count":450},
            {"id":12,"name":"Western Toon","genre_ids":[16,35],"original_language":"en","vote_count":400},
            {"id":13,"name":"J-Drama","genre_ids":[18],"original_language":"ja","vote_count":350},
            {"id":14,"name":"Missing Lang Anime","genre_ids":[16],"vote_count":300}
        ]}"#;
        let d10 = tv_detail(10, "Anime One", Some("ja"), &[(16, "Animation")]);
        let d11 = tv_detail(11, "Anime Two", Some("ja"), &[(16, "Animation")]);
        let d12 = tv_detail(
            12,
            "Western Toon",
            Some("en"),
            &[(16, "Animation"), (35, "Comedy")],
        );
        let d13 = tv_detail(13, "J-Drama", Some("ja"), &[(18, "Drama")]);
        let d14 = tv_detail(14, "Missing Lang Anime", Some("ja"), &[(16, "Animation")]);
        let (p, canned) = provider(vec![
            ("/3/trending/tv/week", 200, page1),
            ("/3/search/tv", 200, page1),
            (
                "/3/search/person",
                200,
                r#"{"page":1,"total_pages":1,"results":[]}"#,
            ),
            ("/3/tv/10?", 200, &d10),
            ("/3/tv/11?", 200, &d11),
            ("/3/tv/12?", 200, &d12),
            ("/3/tv/13?", 200, &d13),
            ("/3/tv/14?", 200, &d14),
        ])
        .await;

        let on = p
            .list_shows(&crate::ListQuery {
                limit: 2,
                hide_anime: true,
                ..crate::ListQuery::default()
            })
            .await
            .unwrap();
        let on_ids: Vec<&str> = on.items.iter().map(|s| s.imdb_id.as_str()).collect();
        assert_eq!(on_ids, ["tt0000012", "tt0000013"]);
        assert_eq!(
            on.filtered_out, 3,
            "two list-row anime + one detail-only anime"
        );
        assert_eq!(on.scanned_pages, 1);
        let asked = asked_since(&canned);
        assert!(
            !asked
                .iter()
                .any(|u| u.starts_with("/3/tv/10?") || u.starts_with("/3/tv/11?")),
            "list-row anime must not be hydrated when hide_anime is on: {asked:?}"
        );

        // Switching off restores the original top 2 anime.
        let off = p
            .list_shows(&crate::ListQuery {
                limit: 2,
                hide_anime: false,
                ..crate::ListQuery::default()
            })
            .await
            .unwrap();
        let off_ids: Vec<&str> = off.items.iter().map(|s| s.imdb_id.as_str()).collect();
        assert_eq!(off_ids, ["tt0000010", "tt0000011"]);

        // Direct text search keeps the exact same anime ID even when hide_anime is on.
        let searched = p
            .list_shows(&crate::ListQuery {
                keywords: Some("Anime One".into()),
                limit: 5,
                hide_anime: true,
                ..crate::ListQuery::default()
            })
            .await
            .unwrap();
        assert!(
            searched.items.iter().any(|s| s.imdb_id == "tt0000010"),
            "search must preserve anime IDs: {:?}",
            searched
                .items
                .iter()
                .map(|s| &s.imdb_id)
                .collect::<Vec<_>>()
        );
    }

    #[tokio::test]
    async fn tmdb_list_shows_bridges_hidden_pages_with_bounded_scan_and_theme_filtering() {
        let anime_page = |page: u32, total: u32, id: u64| {
            format!(
                r#"{{"page":{page},"total_pages":{total},"results":[{{"id":{id},"name":"Anime {id}","genre_ids":[16],"original_language":"ja","vote_count":400}}]}}"#
            )
        };
        let visible_page = |page: u32, total: u32, id: u64| {
            format!(
                r#"{{"page":{page},"total_pages":{total},"results":[{{"id":{id},"name":"Show {id}","genre_ids":[18],"original_language":"en","vote_count":400}}]}}"#
            )
        };
        let p1 = visible_page(1, 3, 21);
        let p2 = anime_page(2, 3, 22);
        let p3 = visible_page(3, 3, 23);
        let d21 = tv_detail(21, "Show 21", Some("en"), &[(18, "Drama")]);
        let d23 = tv_detail(23, "Show 23", Some("en"), &[(18, "Drama")]);
        let (p, canned) = provider(vec![
            ("~/3/trending/tv/week page=1", 200, &p1),
            ("~/3/trending/tv/week page=2", 200, &p2),
            ("~/3/trending/tv/week page=3", 200, &p3),
            ("/3/tv/21?", 200, &d21),
            ("/3/tv/23?", 200, &d23),
        ])
        .await;
        // Hidden-only middle page 2 between visible page 1 and page 3.
        let first = p
            .list_shows(&crate::ListQuery {
                page: 1,
                hide_anime: true,
                ..crate::ListQuery::default()
            })
            .await
            .unwrap();
        assert_eq!(first.items[0].imdb_id, "tt0000021");
        assert_eq!(first.next_page, Some(2));
        let bridged = p
            .list_shows(&crate::ListQuery {
                page: 2,
                hide_anime: true,
                ..crate::ListQuery::default()
            })
            .await
            .unwrap();
        assert_eq!(bridged.items.len(), 1);
        assert_eq!(bridged.items[0].imdb_id, "tt0000023");
        assert_eq!(bridged.scanned_pages, 2);
        assert_eq!(bridged.filtered_out, 1);
        assert_eq!(bridged.next_page, None);
        let asked = asked_since(&canned);
        assert!(
            !asked.iter().any(|u| u.starts_with("/3/tv/22?")),
            "{asked:?}"
        );

        // Four consecutive hidden-only pages stop at the 3-page scan cap with continuation cursor 4.
        let cap1 = anime_page(1, 5, 31);
        let cap2 = anime_page(2, 5, 32);
        let cap3 = anime_page(3, 5, 33);
        let cap4 = visible_page(4, 5, 34);
        let d34 = tv_detail(34, "Show 34", Some("en"), &[(18, "Drama")]);
        let (cap_p, cap_canned) = provider(vec![
            ("~/3/trending/tv/week page=1", 200, &cap1),
            ("~/3/trending/tv/week page=2", 200, &cap2),
            ("~/3/trending/tv/week page=3", 200, &cap3),
            ("~/3/trending/tv/week page=4", 200, &cap4),
            ("/3/tv/34?", 200, &d34),
        ])
        .await;
        let capped = cap_p
            .list_shows(&crate::ListQuery {
                page: 1,
                hide_anime: true,
                ..crate::ListQuery::default()
            })
            .await
            .unwrap();
        assert!(capped.items.is_empty());
        assert_eq!(capped.scanned_pages, crate::MAX_BROWSE_SCAN_PAGES);
        assert_eq!(capped.filtered_out, 3);
        assert_eq!(capped.next_page, Some(4));
        let cap_asked = asked_since(&cap_canned);
        assert_eq!(
            cap_asked.len(),
            3,
            "must scan at most 3 raw pages and 0 details: {cap_asked:?}"
        );
        let manual = cap_p
            .list_shows(&crate::ListQuery {
                page: 4,
                hide_anime: true,
                ..crate::ListQuery::default()
            })
            .await
            .unwrap();
        assert_eq!(manual.items[0].imdb_id, "tt0000034");
        assert_eq!(manual.next_page, Some(5));

        // Repeated raw anime page stops instead of looping, and page-2 failure surfaces an error.
        let rep = anime_page(1, 5, 41);
        let (rep_p, _) = provider(vec![("/3/trending/tv/week", 200, &rep)]).await;
        let stopped = rep_p
            .list_shows(&crate::ListQuery {
                page: 1,
                hide_anime: true,
                ..crate::ListQuery::default()
            })
            .await
            .unwrap();
        assert!(stopped.items.is_empty());
        assert_eq!(stopped.next_page, None);

        let err_p1 = anime_page(1, 3, 51);
        let (err_p, _) = provider(vec![
            ("~/3/trending/tv/week page=1", 200, &err_p1),
            (
                "~/3/trending/tv/week page=2",
                500,
                r#"{"status_message":"boom"}"#,
            ),
        ])
        .await;
        assert!(
            err_p
                .list_shows(&crate::ListQuery {
                    page: 1,
                    hide_anime: true,
                    ..crate::ListQuery::default()
                })
                .await
                .is_err()
        );

        // Spotlight theme browse filters anime when hide_anime is on and restores when off.
        let theme_rows = r#"{"page":1,"total_pages":1,"results":[
            {"id":61,"name":"Heist Anime","genre_ids":[16,80],"original_language":"ja","vote_count":400},
            {"id":62,"name":"Heist Live","genre_ids":[80,18],"original_language":"en","vote_count":400}
        ]}"#;
        let d61 = tv_detail(
            61,
            "Heist Anime",
            Some("ja"),
            &[(16, "Animation"), (80, "Crime")],
        );
        let d62 = tv_detail(
            62,
            "Heist Live",
            Some("en"),
            &[(80, "Crime"), (18, "Drama")],
        );
        let (theme_p, _) = provider(vec![
            ("/3/discover/tv", 200, theme_rows),
            ("/3/tv/61?", 200, &d61),
            ("/3/tv/62?", 200, &d62),
        ])
        .await;
        let theme_on = theme_p
            .list_shows(&crate::ListQuery {
                theme: Some("heist".into()),
                hide_anime: true,
                ..crate::ListQuery::default()
            })
            .await
            .unwrap();
        assert_eq!(
            theme_on
                .items
                .iter()
                .map(|s| s.imdb_id.as_str())
                .collect::<Vec<_>>(),
            ["tt0000062"]
        );
        let theme_off = theme_p
            .list_shows(&crate::ListQuery {
                theme: Some("heist".into()),
                hide_anime: false,
                ..crate::ListQuery::default()
            })
            .await
            .unwrap();
        assert_eq!(
            theme_off
                .items
                .iter()
                .map(|s| s.imdb_id.as_str())
                .collect::<Vec<_>>(),
            ["tt0000061", "tt0000062"]
        );

        // Movies are never filtered even if Animation (16) + original_language == ja.
        let movie_rows = r#"{"page":1,"total_pages":1,"results":[
            {"id":71,"title":"Anime Film","genre_ids":[16],"original_language":"ja","vote_count":900}
        ]}"#;
        let m71 = r#"{"id":71,"imdb_id":"tt0000071","title":"Anime Film","original_language":"ja",
            "release_date":"2015-01-01","genres":[{"id":16,"name":"Animation"}],
            "vote_average":8.5,"vote_count":900,"popularity":30.0,
            "keywords":{"keywords":[]},"credits":{"cast":[],"crew":[]}}"#;
        let (movie_p, _) = provider(vec![
            ("/3/trending/movie/week", 200, movie_rows),
            ("/3/movie/71?", 200, m71),
        ])
        .await;
        let movies = movie_p
            .list::<Movie>(
                Kind::Movie,
                &crate::ListQuery {
                    hide_anime: true,
                    ..crate::ListQuery::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            movies
                .items
                .iter()
                .map(|m| m.imdb_id.as_str())
                .collect::<Vec<_>>(),
            ["tt0000071"]
        );
    }

    #[tokio::test]
    async fn tmdb_similar_shows_filters_anime_before_limit_and_reuses_warm_pool_on_toggle() {
        // Seed is itself anime (preserved as seed), top 2 matches by rating/votes are anime,
        // next 2 are non-anime animated/live-action shows.
        let seed = tv_detail(
            80,
            "Anime Seed",
            Some("ja"),
            &[(16, "Animation"), (10759, "Action & Adventure")],
        );
        let a1 = tv_detail(
            81,
            "Anime Match 1",
            Some("ja"),
            &[(16, "Animation"), (10759, "Action & Adventure")],
        )
        .replace("8.1", "9.5");
        let a2 = tv_detail(
            82,
            "Anime Match 2",
            Some("ja"),
            &[(16, "Animation"), (10759, "Action & Adventure")],
        )
        .replace("8.1", "9.2");
        let v1 = tv_detail(
            83,
            "Western Toon",
            Some("en"),
            &[(16, "Animation"), (10759, "Action & Adventure")],
        )
        .replace("8.1", "7.8");
        let v2 = tv_detail(
            84,
            "Action Live",
            Some("ja"),
            &[(10759, "Action & Adventure")],
        )
        .replace("8.1", "7.5");
        let rows = r#"{"page":1,"total_pages":1,"results":[
            {"id":81,"name":"Anime Match 1","genre_ids":[16,10759],"original_language":"ja","vote_count":5000},
            {"id":82,"name":"Anime Match 2","genre_ids":[16,10759],"original_language":"ja","vote_count":4000},
            {"id":83,"name":"Western Toon","genre_ids":[16,10759],"original_language":"en","vote_count":1000},
            {"id":84,"name":"Action Live","genre_ids":[10759],"original_language":"ja","vote_count":900}
        ]}"#;
        let (p, canned) = provider(vec![
            (
                "/3/find/tt0000080",
                200,
                r#"{"movie_results":[],"tv_results":[{"id":80}]}"#,
            ),
            ("/3/tv/80?", 200, &seed),
            ("/3/tv/81?", 200, &a1),
            ("/3/tv/82?", 200, &a2),
            ("/3/tv/83?", 200, &v1),
            ("/3/tv/84?", 200, &v2),
            ("/3/discover/tv", 200, rows),
            (
                "/3/search/",
                200,
                r#"{"page":1,"total_pages":0,"results":[]}"#,
            ),
        ])
        .await;

        let hide_on = crate::SimilarPreferences {
            hide_anime: true,
            ..crate::SimilarPreferences::default()
        };
        let hide_off = crate::SimilarPreferences {
            hide_anime: false,
            ..crate::SimilarPreferences::default()
        };
        let on: Vec<phoenix_core::ShowSummary> = p
            .similar(
                ContentKind::Show,
                "tt0000080",
                &HashSet::new(),
                2,
                Some(&hide_on),
                &p.show_pools,
            )
            .await
            .unwrap();
        assert_eq!(
            on.iter().map(|s| s.imdb_id.as_str()).collect::<Vec<_>>(),
            ["tt0000083", "tt0000084"]
        );
        // Pool is warm: toggling OFF then ON again must do ZERO network requests.
        asked_since(&canned);
        let off: Vec<phoenix_core::ShowSummary> = p
            .similar(
                ContentKind::Show,
                "tt0000080",
                &HashSet::new(),
                2,
                Some(&hide_off),
                &p.show_pools,
            )
            .await
            .unwrap();
        assert_eq!(
            off.iter().map(|s| s.imdb_id.as_str()).collect::<Vec<_>>(),
            ["tt0000081", "tt0000082"]
        );
        let on_again: Vec<phoenix_core::ShowSummary> = p
            .similar(
                ContentKind::Show,
                "tt0000080",
                &HashSet::new(),
                2,
                Some(&hide_on),
                &p.show_pools,
            )
            .await
            .unwrap();
        assert_eq!(
            on_again
                .iter()
                .map(|s| s.imdb_id.as_str())
                .collect::<Vec<_>>(),
            ["tt0000083", "tt0000084"]
        );
        assert!(
            asked_since(&canned).is_empty(),
            "toggle must reuse warm similar pool"
        );
    }

    #[tokio::test]
    async fn tmdb_list_shows_respects_caller_scan_budget_and_reports_raw_ids() {
        let anime_page = |page: u32, total: u32, id: u64| {
            format!(
                r#"{{"page":{page},"total_pages":{total},"results":[{{"id":{id},"name":"Anime {id}","genre_ids":[16],"original_language":"ja","vote_count":400}}]}}"#
            )
        };
        let p1 = anime_page(1, 5, 101);
        let p2 = anime_page(2, 5, 102);
        let p3 = anime_page(3, 5, 103);
        let (p, canned) = provider(vec![
            ("~/3/trending/tv/week page=1", 200, &p1),
            ("~/3/trending/tv/week page=2", 200, &p2),
            ("~/3/trending/tv/week page=3", 200, &p3),
        ])
        .await;

        let one = p
            .list_shows(&crate::ListQuery {
                page: 1,
                hide_anime: true,
                max_scan_pages: 1,
                ..crate::ListQuery::default()
            })
            .await
            .unwrap();
        assert!(one.items.is_empty());
        assert_eq!(one.scanned_pages, 1);
        assert_eq!(one.next_page, Some(2));
        assert_eq!(one.raw_ids, ["tmdb:101"]);
        assert_eq!(asked_since(&canned).len(), 1);

        let two = p
            .list_shows(&crate::ListQuery {
                page: 2,
                hide_anime: true,
                max_scan_pages: 2,
                ..crate::ListQuery::default()
            })
            .await
            .unwrap();
        assert!(two.items.is_empty());
        assert_eq!(two.scanned_pages, 2);
        assert_eq!(two.next_page, Some(4));
        assert_eq!(two.raw_ids, ["tmdb:102", "tmdb:103"]);
        assert_eq!(asked_since(&canned).len(), 2);
    }
}
