//! Cinemeta (`v3-cinemeta.strem.io`) fresh catalog & metadata client.
//!
//! Provides up-to-date trending, top-rated, genre-filtered, and searchable
//! movies and TV series backed by IMDb/TMDB/Trakt metadata.

use crate::cache::{HostCooldown, ResponseCache};
use crate::facts::{self, FactFit, Facts};
use crate::releases::{KnownReleases, MovieId};
use crate::similar::{
    self, Candidate, FROM_GENRE, FROM_PERSON, FROM_THEME, FROM_TITLE, TitleProfile,
};
use crate::{CatalogError, Genre, ListQuery, Page, Section, Sort};
use crate::{themes, wikidata};
use phoenix_core::{Day, Episode, Images, Movie, Release, Show, ShowSummary};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;

/// Default Stremio catalog addon base URL (Cinemeta public metadata catalog).
pub const DEFAULT_CATALOG_BASE: &str = "https://v3-cinemeta.strem.io";

/// Cache TTL for catalog / search pages (30 minutes).
pub(crate) const CATALOG_LIST_TTL: Duration = Duration::from_secs(30 * 60);
/// Cache TTL for movie metadata (7 days; cast/director/rating barely change).
pub(crate) const MOVIE_META_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
/// Cache TTL for series metadata (6 hours; picks up newly aired episodes).
pub(crate) const SHOW_META_TTL: Duration = Duration::from_secs(6 * 3600);

pub(crate) fn meta_ttl(kind: &str) -> Duration {
    if kind == "movie" {
        MOVIE_META_TTL
    } else {
        SHOW_META_TTL
    }
}

/// Official Cinemeta genre list (used for both Movies and Series).
const CINEMETA_GENRES: &[&str] = &[
    "Action",
    "Adventure",
    "Animation",
    "Biography",
    "Comedy",
    "Crime",
    "Documentary",
    "Drama",
    "Family",
    "Fantasy",
    "History",
    "Horror",
    "Mystery",
    "Romance",
    "Sci-Fi",
    "Sport",
    "Thriller",
    "War",
    "Western",
];

#[derive(Debug, Deserialize)]
struct CatalogResponse {
    /// Always there, also when empty; an error report has none.
    metas: Vec<CinemetaMeta>,
}

#[derive(Debug, Deserialize)]
struct MetaResponse {
    meta: Option<CinemetaMeta>,
}

#[derive(Debug, Deserialize)]
struct CinemetaTrailer {
    source: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CinemetaVideo {
    #[serde(default)]
    season: Option<u32>,
    #[serde(default)]
    episode: Option<u32>,
    #[serde(default)]
    number: Option<u32>,
    name: Option<String>,
    title: Option<String>,
    overview: Option<String>,
    description: Option<String>,
    pub(crate) released: Option<String>,
    thumbnail: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct CinemetaMeta {
    id: Option<String>,
    imdb_id: Option<String>,
    #[serde(default)]
    name: String,
    year: Option<serde_json::Value>,
    #[serde(rename = "releaseInfo")]
    release_info: Option<String>,
    description: Option<String>,
    runtime: Option<String>,
    #[serde(default)]
    genres: Vec<String>,
    #[serde(default)]
    genre: Vec<String>,
    #[serde(rename = "imdbRating")]
    imdb_rating: Option<serde_json::Value>,
    poster: Option<String>,
    background: Option<String>,
    moviedb_id: Option<u64>,
    #[serde(default)]
    trailers: Vec<CinemetaTrailer>,
    #[serde(default)]
    director: Option<Vec<String>>,
    #[serde(default)]
    writer: Option<Vec<String>>,
    #[serde(default)]
    cast: Option<Vec<String>>,
    status: Option<String>,
    #[serde(default)]
    videos: Vec<CinemetaVideo>,
    popularity: Option<serde_json::Value>,
    country: Option<String>,
    /// Release date (ISO 8601), movies: theatrical/digital premiere.
    pub(crate) released: Option<String>,
}

fn clean_names(raw: Option<Vec<String>>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(items) = raw {
        for name in items {
            let mut clean = name.trim().to_owned();
            if clean.contains('&') {
                clean = clean
                    .replace("&apos;", "'")
                    .replace("&#39;", "'")
                    .replace("&amp;", "&");
            }
            if !clean.is_empty() && !out.contains(&clean) {
                out.push(clean);
            }
        }
    }
    out
}

fn parse_year(year: Option<&serde_json::Value>, release_info: Option<&str>) -> Option<u16> {
    if let Some(v) = year {
        if let Some(n) = v.as_u64() {
            return u16::try_from(n).ok();
        }
        if let Some(s) = v.as_str()
            && let Some(y) = first_4_digit_year(s)
        {
            return Some(y);
        }
    }
    release_info.and_then(first_4_digit_year)
}

fn first_4_digit_year(s: &str) -> Option<u16> {
    let bytes = s.as_bytes();
    let start = bytes.iter().position(u8::is_ascii_digit)?;
    let slice = bytes.get(start..start + 4)?;
    if slice.iter().all(u8::is_ascii_digit) {
        std::str::from_utf8(slice).ok()?.parse().ok()
    } else {
        None
    }
}

fn parse_rating(v: Option<&serde_json::Value>) -> Option<f32> {
    let raw = v?;
    let val = match raw {
        serde_json::Value::Number(n) => n.as_f64().map(|f| f as f32),
        serde_json::Value::String(s) => s.trim().parse::<f32>().ok(),
        _ => None,
    }?;
    (val > 0.0).then_some(val)
}

fn parse_runtime_minutes(raw: Option<&str>) -> Option<u32> {
    let bytes = raw?.as_bytes();
    let start = bytes.iter().position(u8::is_ascii_digit)?;
    let len = bytes[start..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    std::str::from_utf8(&bytes[start..start + len])
        .ok()?
        .parse::<u32>()
        .ok()
        .filter(|m| *m > 0)
}

fn safe_http_url(url: Option<String>) -> Option<String> {
    let trimmed = url?.trim().to_owned();
    if let Some(rest) = trimmed.strip_prefix("http://") {
        Some(format!("https://{rest}"))
    } else if trimmed.starts_with("https://") {
        Some(trimmed)
    } else {
        None
    }
}

fn upgrade_poster(url: Option<String>, imdb_id: &str) -> Option<String> {
    let u = safe_http_url(url)
        .unwrap_or_else(|| format!("https://images.metahub.space/poster/medium/{imdb_id}/img"));
    Some(u.replace("/poster/small/", "/poster/medium/"))
}

fn resolve_background(url: Option<String>, imdb_id: &str) -> Option<String> {
    let u = safe_http_url(url)
        .unwrap_or_else(|| format!("https://images.metahub.space/background/medium/{imdb_id}/img"));
    Some(u)
}

pub(crate) fn meta_imdb_id(m: &CinemetaMeta) -> Option<String> {
    m.imdb_id
        .as_deref()
        .or(m.id.as_deref())
        .map(str::trim)
        .filter(|s| crate::is_valid_imdb_id(s))
        .map(str::to_owned)
}

fn meta_release(m: &CinemetaMeta) -> Release {
    Release {
        date: m.released.as_deref().and_then(Day::parse),
        in_the_making: false,
    }
}

fn meta_year(m: &CinemetaMeta) -> Option<u16> {
    parse_year(m.year.as_ref(), m.release_info.as_deref())
}

/// Gives a movie the release that everything known about it agrees on.
fn settle_meta(releases: &KnownReleases, id: &str, m: &mut CinemetaMeta) {
    let own = (meta_release(m), meta_year(m));
    let (release, year) = releases.agreed(MovieId::Imdb(id), own.0, own.1);
    if release.date != own.0.date {
        m.released = release.date.map(|day| day.to_string());
    }
    if year != own.1 {
        m.year = year.map(serde_json::Value::from);
    }
}

pub(crate) fn meta_to_movie(m: CinemetaMeta) -> Option<Movie> {
    let imdb_id = meta_imdb_id(&m)?;
    let (year, release) = (meta_year(&m), meta_release(&m));
    let genres = if !m.genres.is_empty() {
        m.genres
    } else {
        m.genre
    };
    let trailer = m
        .trailers
        .into_iter()
        .find_map(|t| t.source.filter(|s| !s.trim().is_empty()))
        .and_then(|yt| {
            let trimmed = yt.trim();
            if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
                Some(trimmed.to_owned())
            } else if trimmed.len() <= 32
                && trimmed
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                Some(format!("https://www.youtube.com/watch?v={trimmed}"))
            } else {
                None
            }
        });
    let rating = parse_rating(m.imdb_rating.as_ref());
    let runtime_minutes = parse_runtime_minutes(m.runtime.as_deref());
    let poster = upgrade_poster(m.poster, &imdb_id);
    let fanart = resolve_background(m.background, &imdb_id);
    let directors = clean_names(m.director);
    let cast = clean_names(m.cast);

    Some(Movie {
        imdb_id,
        tmdb_id: m.moviedb_id,
        title: m.name,
        year,
        release,
        synopsis: m.description.unwrap_or_default(),
        runtime_minutes,
        genres,
        rating,
        certification: None,
        trailer,
        directors,
        cast,
        images: Images { poster, fanart },
        torrents: Vec::new(),
    })
}

/// A plot text without the space around it, `None` when there is none.
pub(crate) fn plot(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Whether a Cinemeta/Stremio series entry has Animation in its effective
/// genres (`genres`, falling back to `genre`) and Japan as its first
/// comma-separated country. Missing or partial evidence stays visible.
pub(crate) fn meta_is_likely_anime(m: &CinemetaMeta) -> bool {
    let genres = if !m.genres.is_empty() {
        &m.genres
    } else {
        &m.genre
    };
    let is_animation = genres
        .iter()
        .any(|g| g.trim().eq_ignore_ascii_case("animation"));
    if !is_animation {
        return false;
    }
    m.country
        .as_deref()
        .and_then(|c| c.split(',').next())
        .map(str::trim)
        .is_some_and(|first| first.eq_ignore_ascii_case("japan"))
}

pub(crate) fn meta_to_show_summary(m: CinemetaMeta) -> Option<ShowSummary> {
    let imdb_id = meta_imdb_id(&m)?;
    let likely_anime = meta_is_likely_anime(&m);
    let year = parse_year(m.year.as_ref(), m.release_info.as_deref());
    let rating = parse_rating(m.imdb_rating.as_ref());
    let poster = upgrade_poster(m.poster, &imdb_id);
    let fanart = resolve_background(m.background, &imdb_id);
    let seasons: HashSet<u32> = m
        .videos
        .iter()
        .filter_map(|v| v.season)
        .filter(|s| *s > 0)
        .collect();
    Some(ShowSummary {
        imdb_id,
        title: m.name,
        year,
        num_seasons: u32::try_from(seasons.len()).unwrap_or(0),
        rating,
        synopsis: m.description.as_deref().and_then(plot),
        images: Images { poster, fanart },
        likely_anime,
    })
}

fn meta_to_show(m: CinemetaMeta) -> Option<Show> {
    let imdb_id = meta_imdb_id(&m)?;
    let likely_anime = meta_is_likely_anime(&m);
    let genres = if !m.genres.is_empty() {
        m.genres
    } else {
        m.genre
    };
    let year = parse_year(m.year.as_ref(), m.release_info.as_deref());
    let rating = parse_rating(m.imdb_rating.as_ref());
    let poster = upgrade_poster(m.poster, &imdb_id);
    let fanart = resolve_background(m.background, &imdb_id);
    let creators = {
        let dirs = clean_names(m.director);
        if !dirs.is_empty() {
            dirs
        } else {
            clean_names(m.writer)
        }
    };
    let cast = clean_names(m.cast);

    let mut episodes: Vec<Episode> = m
        .videos
        .into_iter()
        .filter_map(|v| {
            let season = v.season?;
            let episode = v.episode.or(v.number)?;
            if episode == 0 {
                return None;
            }
            let title = v
                .name
                .or(v.title)
                .unwrap_or_else(|| format!("Episode {episode}"));
            let overview = v.overview.or(v.description).unwrap_or_default();
            let first_aired = v.released.as_deref().and_then(parse_iso_unix);
            let thumbnail = v
                .thumbnail
                .map(|t| t.trim().to_owned())
                .filter(|t| t.starts_with("https://") || t.starts_with("http://"));
            Some(Episode {
                season,
                episode,
                title,
                overview,
                first_aired,
                thumbnail,
                torrents: Vec::new(),
            })
        })
        .collect();
    episodes.sort_by_key(|e| (e.season, e.episode));
    episodes.dedup_by_key(|e| (e.season, e.episode));

    let seasons: HashSet<u32> = episodes
        .iter()
        .map(|e| e.season)
        .filter(|s| *s > 0)
        .collect();

    Some(Show {
        summary: ShowSummary {
            imdb_id,
            title: m.name,
            year,
            num_seasons: u32::try_from(seasons.len()).unwrap_or(0),
            rating,
            synopsis: m.description.as_deref().and_then(plot),
            images: Images { poster, fanart },
            likely_anime,
        },
        synopsis: m.description.unwrap_or_default(),
        genres,
        status: m.status.filter(|s| !s.trim().is_empty()),
        network: None,
        creators,
        cast,
        episodes,
    })
}

/// Minimal ISO-8601 `YYYY-MM-DD...` parser to approximate Unix seconds (no extra chrono dep).
pub(crate) fn parse_iso_unix(iso: &str) -> Option<i64> {
    let date = iso.split('T').next()?;
    let mut parts = date.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    if !(1970..=2100).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Days since 1970-01-01 (Howard Hinnant civil-from-days inverse).
    let y_adj = y - i64::from(m <= 2);
    let era = y_adj.div_euclid(400);
    let yoe = y_adj.rem_euclid(400);
    let m_adj = m + if m > 2 { -3 } else { 9 };
    let doy = (153 * m_adj + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400)
}

/// Normalizes any genre alias (e.g. `"science fiction"`, `"action"`) to Cinemeta's exact key.
pub(crate) fn normalize_genre(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "sci-fi" | "science fiction" | "science-fiction" | "scifi" => "Sci-Fi".into(),
        other => {
            for &g in CINEMETA_GENRES {
                if g.eq_ignore_ascii_case(other) {
                    return g.to_owned();
                }
            }
            let mut chars = trimmed.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        }
    }
}

pub(crate) fn encode_segment(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Titles per catalog page (Stremio catalogs page by 50 via `skip`).
const CATALOG_PAGE_SIZE: u32 = 50;

/// The genre filter of a list query, as the catalog's key (`None` = all).
fn list_genre(query: &ListQuery) -> Option<String> {
    query
        .genre
        .as_deref()
        .map(str::trim)
        .filter(|g| !g.is_empty() && !g.eq_ignore_ascii_case("all"))
        .map(normalize_genre)
}

/// Newest's year: the query's year when it is one (a decade or none is not),
/// else a year given as its genre (the catalog's own form).
fn newest_year(query: &ListQuery) -> Option<String> {
    let is_year = |y: &str| y.len() == 4 && y.bytes().all(|b| b.is_ascii_digit());
    query
        .year
        .as_deref()
        .map(str::trim)
        .filter(|y| is_year(y))
        .map(str::to_owned)
        .or_else(|| list_genre(query).filter(|g| is_year(g)))
}

/// The search text of a list query, if any.
fn list_keywords(query: &ListQuery) -> Option<&str> {
    query
        .keywords
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// URL of one catalog page (1-based `page`).
fn catalog_url(base: &str, kind: &str, query: &ListQuery, page: u32) -> String {
    if let Some(search) = list_keywords(query) {
        return format!(
            "{base}/catalog/{kind}/top/search={}.json",
            encode_segment(search)
        );
    }

    let (catalog_id, genre) = match query.sort {
        // Cinemeta has no oldest-first list.
        Sort::Popular | Sort::Oldest => ("top", list_genre(query)),
        // Hidden gems is TMDB's; the curated list is the nearest Cinemeta has.
        Sort::Featured => ("imdbRating", list_genre(query)),
        // The manifest makes `genre` required on `year`, and its values are
        // years; `fetch_list` fills in the newest one when none was picked.
        Sort::Newest => ("year", newest_year(query)),
    };

    let mut extras = Vec::new();
    if let Some(genre) = genre {
        extras.push(format!("genre={}", encode_segment(&genre)));
    }
    let skip = page.saturating_sub(1).saturating_mul(CATALOG_PAGE_SIZE);
    if skip > 0 {
        extras.push(format!("skip={skip}"));
    }

    if extras.is_empty() {
        format!("{base}/catalog/{kind}/{catalog_id}.json")
    } else {
        format!(
            "{base}/catalog/{kind}/{catalog_id}/{}.json",
            extras.join("&")
        )
    }
}

async fn fetch_cached_json<T: serde::de::DeserializeOwned>(
    http: &reqwest::Client,
    cache: &ResponseCache,
    cooldown: &HostCooldown,
    url: &str,
    ttl: Duration,
    timeout: Option<Duration>,
) -> Result<T, CatalogError> {
    let parse = |b: &[u8]| Ok(serde_json::from_slice(b)?);
    let request = || http.get(url);
    fetch_cached_request(cache, cooldown, url, url, ttl, timeout, parse, request).await
}

/// Like [`fetch_cached_json`] for any request (`make` builds it, e.g. a POST),
/// cached under `key`; `url` names the host for rate-limit cooldowns. Only what
/// `parse` can read is kept.
#[allow(clippy::too_many_arguments)] // one call per provider
pub(crate) async fn fetch_cached_request<T>(
    cache: &ResponseCache,
    cooldown: &HostCooldown,
    key: &str,
    url: &str,
    ttl: Duration,
    timeout: Option<Duration>,
    parse: impl Fn(&[u8]) -> Result<T, CatalogError>,
    make: impl Fn() -> reqwest::RequestBuilder,
) -> Result<T, CatalogError> {
    let fetch = || request_bytes(cooldown, url, timeout, make);
    cache.get_or_fetch_parsed(key, ttl, parse, fetch).await
}

/// The metas of a catalog list page, cached under its URL without what no list shows: a page
/// of series brings every episode of all of them, four fifths of its size.
async fn fetch_cached_list(
    http: &reqwest::Client,
    cache: &ResponseCache,
    cooldown: &HostCooldown,
    url: &str,
    ttl: Duration,
    timeout: Option<Duration>,
) -> Result<Vec<CinemetaMeta>, CatalogError> {
    let parse = |b: &[u8]| Ok(serde_json::from_slice::<CatalogResponse>(b)?.metas);
    let fetch = || async {
        let body = request_bytes(cooldown, url, timeout, || http.get(url)).await?;
        Ok(lean_list(&body).map_or(body, Arc::from))
    };
    cache.get_or_fetch_parsed(url, ttl, parse, fetch).await
}

/// A list page with one episode per season (a card shows how many seasons there
/// are) and without Stremio's own links. `None` when it isn't a list page.
fn lean_list(body: &[u8]) -> Option<Vec<u8>> {
    let mut page: serde_json::Value = serde_json::from_slice(body).ok()?;
    for meta in page.get_mut("metas")?.as_array_mut()? {
        let Some(meta) = meta.as_object_mut() else {
            continue;
        };
        meta.remove("links");
        if let Some(videos) = meta.get_mut("videos").and_then(|v| v.as_array_mut()) {
            let mut seasons: Vec<u64> = videos
                .iter()
                .filter_map(|v| v.get("season")?.as_u64())
                .collect();
            seasons.sort_unstable();
            seasons.dedup();
            *videos = seasons
                .into_iter()
                .map(|s| serde_json::json!({ "season": s }))
                .collect();
        }
    }
    serde_json::to_vec(&page).ok()
}

/// Sends the request `make` builds, unless `url`'s host asked for a pause.
/// When the connection is lost before the time is up, it is sent once more.
pub(crate) async fn request_bytes(
    cooldown: &HostCooldown,
    url: &str,
    timeout: Option<Duration>,
    make: impl Fn() -> reqwest::RequestBuilder,
) -> Result<Arc<[u8]>, CatalogError> {
    let answer = request_bytes_uncounted(cooldown, url, timeout, make).await;
    if answer.as_ref().is_err_and(CatalogError::is_no_answer) {
        cooldown.note_unanswered();
    }
    answer
}

async fn request_bytes_uncounted(
    cooldown: &HostCooldown,
    url: &str,
    timeout: Option<Duration>,
    make: impl Fn() -> reqwest::RequestBuilder,
) -> Result<Arc<[u8]>, CatalogError> {
    let host = HostCooldown::host_key(url);
    if let Some(ref h) = host
        && let Some(rem) = cooldown.remaining_secs(h)
    {
        return Err(CatalogError::Upstream(format!(
            "{h}: rate-limited (cooldown {rem}s)"
        )));
    }
    let started = tokio::time::Instant::now();
    match send_once(cooldown, host.as_deref(), timeout, &make).await {
        Err(CatalogError::Http(e))
            if crate::net::connection_lost(&e)
                && started.elapsed() < timeout.unwrap_or(crate::net::REQUEST_TIMEOUT) =>
        {
            send_once(cooldown, host.as_deref(), timeout, &make).await
        }
        other => other,
    }
}

async fn send_once(
    cooldown: &HostCooldown,
    host: Option<&str>,
    timeout: Option<Duration>,
    make: &impl Fn() -> reqwest::RequestBuilder,
) -> Result<Arc<[u8]>, CatalogError> {
    let mut req = make();
    if let Some(t) = timeout {
        req = req.timeout(t);
    }
    let resp = req.send().await?;
    let status = resp.status();
    if let Some(h) = host {
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok());
        if let Some(dur) = cooldown.record_http_status(h, status, retry_after) {
            tracing::warn!(
                host = %h,
                %status,
                cooldown_secs = dur.as_secs(),
                "catalog upstream rate-limited or blocked; entering cooldown"
            );
        }
    }
    let resp = resp.error_for_status()?;
    crate::read_bounded_bytes(resp, crate::MAX_HTTP_BODY_BYTES).await
}

/// A movie of the title list as a search shows it: Cinemeta's own answers have
/// no more either.
pub(crate) fn listed_movie(t: crate::ListedTitle) -> Option<Movie> {
    Some(Movie {
        imdb_id: t.imdb_id?,
        tmdb_id: t.tmdb_id,
        title: t.title,
        year: t.year,
        release: Release::default(),
        synopsis: String::new(),
        runtime_minutes: None,
        genres: Vec::new(),
        rating: None,
        certification: None,
        trailer: None,
        directors: Vec::new(),
        cast: Vec::new(),
        images: Images {
            poster: t.poster,
            fanart: None,
        },
        torrents: Vec::new(),
    })
}

/// The same for a series.
pub(crate) fn listed_show(t: crate::ListedTitle) -> Option<ShowSummary> {
    Some(ShowSummary {
        imdb_id: t.imdb_id?,
        title: t.title,
        year: t.year,
        num_seasons: 0,
        rating: None,
        synopsis: None,
        images: Images {
            poster: t.poster,
            fanart: None,
        },
        likely_anime: false,
    })
}

pub(crate) async fn fetch_movies(
    http: &reqwest::Client,
    cache: &Arc<ResponseCache>,
    cooldown: &Arc<HostCooldown>,
    base: &str,
    query: &ListQuery,
) -> Result<Page<Movie>, CatalogError> {
    fetch_list(http, cache, cooldown, base, "movie", query, meta_to_movie).await
}

/// Fetches one catalog page's metas.
async fn fetch_catalog_metas(
    http: &reqwest::Client,
    cache: &ResponseCache,
    cooldown: &HostCooldown,
    url: &str,
) -> Result<Vec<CinemetaMeta>, CatalogError> {
    fetch_cached_list(http, cache, cooldown, url, CATALOG_LIST_TTL, None).await
}

/// One page of a movie or series list.
async fn fetch_list<T>(
    http: &reqwest::Client,
    cache: &Arc<ResponseCache>,
    cooldown: &Arc<HostCooldown>,
    base: &str,
    kind: &'static str,
    query: &ListQuery,
    convert: fn(CinemetaMeta) -> Option<T>,
) -> Result<Page<T>, CatalogError> {
    // Newest must name a year (required extra): default to the newest year the
    // manifest offers, as Stremio does. No `year` catalog: nothing to list.
    let defaulted;
    let query = if query.sort == Sort::Newest
        && list_keywords(query).is_none()
        && newest_year(query).is_none()
    {
        let Some(year) = fetch_years(http, cache, cooldown, base, kind)
            .await?
            .into_iter()
            .next()
        else {
            return Ok(Page {
                items: Vec::new(),
                next_page: None,
                filtered_out: 0,
                scanned_pages: 1,
                raw_ids: Vec::new(),
            });
        };
        defaulted = ListQuery {
            year: Some(year),
            ..query.clone()
        };
        &defaulted
    } else {
        query
    };
    let page = query.page.max(1);
    let url = catalog_url(base, kind, query, page);
    let metas = fetch_catalog_metas(http, cache, cooldown, &url).await?;
    // Search has a single page; an empty page ends the list.
    let next_page = (!metas.is_empty() && list_keywords(query).is_none()).then_some(page + 1);
    let limit = usize::try_from(query.limit).unwrap_or(usize::MAX);
    let items = metas.into_iter().filter_map(convert).take(limit).collect();
    Ok(Page {
        items,
        next_page,
        filtered_out: 0,
        scanned_pages: 1,
        raw_ids: Vec::new(),
    })
}

pub(crate) async fn fetch_movie(
    http: &reqwest::Client,
    cache: &ResponseCache,
    cooldown: &HostCooldown,
    base: &str,
    imdb_id: &str,
) -> Result<Movie, CatalogError> {
    let url = format!("{base}/meta/movie/{imdb_id}.json");
    let parsed: MetaResponse =
        fetch_cached_json(http, cache, cooldown, &url, MOVIE_META_TTL, None).await?;
    parsed
        .meta
        .and_then(meta_to_movie)
        .ok_or(CatalogError::NotFound)
}

pub(crate) async fn fetch_shows(
    http: &reqwest::Client,
    cache: &Arc<ResponseCache>,
    cooldown: &Arc<HostCooldown>,
    base: &str,
    query: &ListQuery,
) -> Result<Page<ShowSummary>, CatalogError> {
    if list_keywords(query).is_some() || !query.hide_anime {
        return fetch_list(
            http,
            cache,
            cooldown,
            base,
            "series",
            query,
            meta_to_show_summary,
        )
        .await;
    }
    // Resolve Newest default year once before scanning pages.
    let defaulted;
    let query = if query.sort == Sort::Newest && newest_year(query).is_none() {
        let Some(year) = fetch_years(http, cache, cooldown, base, "series")
            .await?
            .into_iter()
            .next()
        else {
            return Ok(Page {
                items: Vec::new(),
                next_page: None,
                filtered_out: 0,
                scanned_pages: 1,
                raw_ids: Vec::new(),
            });
        };
        defaulted = ListQuery {
            year: Some(year),
            ..query.clone()
        };
        &defaulted
    } else {
        query
    };

    let limit = usize::try_from(query.limit).unwrap_or(usize::MAX);
    let max_scan = query.scan_budget();
    let mut cur_page = query.page.max(1);
    let mut scanned = 0u32;
    let mut filtered_out = 0u32;
    let mut seen_raw = HashSet::<String>::new();
    let mut raw_ids = Vec::<String>::new();
    let mut next_page = None;
    while scanned < max_scan {
        let url = catalog_url(base, "series", query, cur_page);
        let metas = fetch_catalog_metas(http, cache, cooldown, &url).await?;
        scanned += 1;
        let mut raw_next = (!metas.is_empty()).then_some(cur_page + 1);
        if raw_next.is_some_and(|n| n <= cur_page) {
            raw_next = None;
        }
        if !metas.is_empty() {
            let mut any_new_raw = false;
            for meta in &metas {
                if let Some(id) = meta_imdb_id(meta)
                    && seen_raw.insert(id.clone())
                {
                    any_new_raw = true;
                    raw_ids.push(id);
                }
            }
            if !any_new_raw && !seen_raw.is_empty() {
                next_page = None;
                break;
            }
        }
        next_page = raw_next;

        let mut eligible = Vec::new();
        let mut page_filtered = 0u32;
        for show in metas.into_iter().filter_map(meta_to_show_summary) {
            if show.eligible_for_discovery(true) {
                eligible.push(show);
            } else {
                page_filtered = page_filtered.saturating_add(1);
            }
        }
        filtered_out = filtered_out.saturating_add(page_filtered);
        eligible.truncate(limit);
        if !eligible.is_empty() {
            return Ok(Page {
                items: eligible,
                next_page,
                filtered_out,
                scanned_pages: scanned,
                raw_ids,
            });
        }
        match next_page {
            Some(next) if page_filtered > 0 && scanned < max_scan => {
                cur_page = next;
            }
            _ => break,
        }
    }
    Ok(Page {
        items: Vec::new(),
        next_page,
        filtered_out,
        scanned_pages: scanned,
        raw_ids,
    })
}

pub(crate) async fn fetch_show(
    http: &reqwest::Client,
    cache: &ResponseCache,
    cooldown: &HostCooldown,
    base: &str,
    imdb_id: &str,
) -> Result<Show, CatalogError> {
    let url = format!("{base}/meta/series/{imdb_id}.json");
    let parsed: MetaResponse =
        fetch_cached_json(http, cache, cooldown, &url, SHOW_META_TTL, None).await?;
    parsed
        .meta
        .and_then(meta_to_show)
        .ok_or(CatalogError::NotFound)
}

/// How long the addon manifest (catalog list and filter options) is reused.
const MANIFEST_TTL: Duration = Duration::from_secs(24 * 60 * 60);

/// The parts of an addon manifest we read: catalogs and their extras.
#[derive(Debug, Deserialize)]
struct Manifest {
    #[serde(default)]
    catalogs: Vec<ManifestCatalog>,
}

#[derive(Debug, Deserialize)]
struct ManifestCatalog {
    #[serde(rename = "type")]
    kind: String,
    id: String,
    #[serde(default)]
    extra: Vec<ManifestExtra>,
}

#[derive(Debug, Deserialize)]
struct ManifestExtra {
    name: String,
    #[serde(default)]
    options: Vec<String>,
}

/// The years the `year` ("Newest") catalog of `kind` accepts, newest first, as
/// the addon's manifest lists them. Empty when the addon has no such catalog.
pub(crate) async fn fetch_years(
    http: &reqwest::Client,
    cache: &ResponseCache,
    cooldown: &HostCooldown,
    base: &str,
    kind: &str,
) -> Result<Vec<String>, CatalogError> {
    let url = format!("{base}/manifest.json");
    let manifest: Manifest =
        fetch_cached_json(http, cache, cooldown, &url, MANIFEST_TTL, None).await?;
    Ok(manifest
        .catalogs
        .into_iter()
        .find(|c| c.kind == kind && c.id == "year")
        .and_then(|c| c.extra.into_iter().find(|e| e.name == "genre"))
        .map(|e| e.options)
        .unwrap_or_default())
}

pub(crate) fn default_genres(_section: Section) -> Vec<Genre> {
    CINEMETA_GENRES
        .iter()
        .map(|&name| Genre {
            key: name.to_owned(),
            title: name.to_owned(),
            count: 0,
        })
        .collect()
}

pub(crate) fn parse_movies_json(body: &str) -> Result<Vec<Movie>, CatalogError> {
    let parsed: CatalogResponse = serde_json::from_str(body)?;
    Ok(parsed.metas.into_iter().filter_map(meta_to_movie).collect())
}

pub(crate) fn parse_show_json(body: &str) -> Result<Show, CatalogError> {
    let parsed: MetaResponse = serde_json::from_str(body)?;
    parsed
        .meta
        .and_then(meta_to_show)
        .ok_or(CatalogError::NotFound)
}

// ---------------------------------------------------------------------------
// "More Like This" (candidate gathering; scoring lives in `similar.rs`)
// ---------------------------------------------------------------------------

/// Ranking metadata of a Cinemeta meta (see `similar.rs`).
pub(crate) fn meta_profile(m: &CinemetaMeta) -> Option<TitleProfile> {
    let imdb_id = meta_imdb_id(m)?;
    let genres = if m.genres.is_empty() {
        &m.genre
    } else {
        &m.genres
    };
    let popularity = match m.popularity.as_ref() {
        Some(serde_json::Value::Number(n)) => n.as_f64(),
        Some(serde_json::Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    };
    let countries = m
        .country
        .as_deref()
        .map(|c| {
            c.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Some(TitleProfile {
        imdb_id,
        title: m.name.clone(),
        plot: crate::plot::Plot::new(m.description.as_deref().unwrap_or_default()),
        year: parse_year(m.year.as_ref(), m.release_info.as_deref()),
        genres: genres.iter().map(|g| normalize_genre(g)).collect(),
        rating: parse_rating(m.imdb_rating.as_ref()),
        popularity,
        directors: clean_names(m.director.clone()),
        writers: clean_names(m.writer.clone()),
        cast: clean_names(m.cast.clone()),
        countries,
        themes: themes::sorted(themes::text_keys(&m.name, m.description.as_deref())),
    })
}

fn has_genres(m: &CinemetaMeta) -> bool {
    !m.genres.is_empty() || !m.genre.is_empty()
}

/// Per-request timeout for recommendation lookups (the rail must not hang).
const SIMILAR_TIMEOUT: Duration = Duration::from_secs(8);
/// How many results of each people/title search are considered.
const SEARCH_TAKE: usize = 10;
/// Max thin search hits hydrated with a full meta request.
const MAX_HYDRATE: usize = 5;
/// Max theme hits (Wikidata ids only) hydrated with a full meta request.
const MAX_THEME_HYDRATE: usize = 20;
/// Least time a Wikidata answer gets when it is asked for late (theme lists
/// after the seed's themes, facts of the titles they add; see `build_pool`).
const WIKIDATA_GRACE: Duration = Duration::from_millis(400);
/// How long after the start a rail still waits for what Wikidata says about its
/// candidates. Most of them are known from titles opened before; what comes
/// later counts from the next look at the title.
const FACTS_BUDGET: Duration = Duration::from_millis(700);
/// Pages read of each genre list. They are ordered by what is watched this
/// week, so what goes with the seed is as likely on the fifth as on the first.
const GENRE_PAGES: usize = 5;
/// Titles on a page of a Cinemeta list.
const PAGE_SIZE: usize = 50;
/// Titles a pool goes on with, the most promising by their metadata: one
/// Wikidata request says what they are about.
const POOL_SIZE: usize = 150;
/// Max concurrent `/meta` hydrations inside `similar_titles` (thin hits and
/// theme hits share it; ~25 requests, so 10 means about three rounds).
const SIMILAR_HYDRATE_CONCURRENCY: usize = 10;

/// How long the lists and searches behind "More Like This" are good for. What
/// is watched this week moves titles up and down, but the hundreds a pool takes
/// from them stay the same.
const SOURCE_TTL: Duration = Duration::from_secs(24 * 3600);

/// A catalog body's metas, at most `ttl` old; any failure is logged and yields
/// an empty list so one dead candidate source never breaks the whole rail. Also
/// tells whether the source answered; one that doesn't exist did.
pub(crate) async fn get_metas(
    http: reqwest::Client,
    cache: Arc<ResponseCache>,
    cooldown: Arc<HostCooldown>,
    url: String,
    ttl: Duration,
) -> (Vec<CinemetaMeta>, bool) {
    match fetch_cached_list(&http, &cache, &cooldown, &url, ttl, Some(SIMILAR_TIMEOUT)).await {
        Ok(metas) => (metas, true),
        Err(e) => {
            tracing::debug!(%url, error = %e, "similar: candidate source failed");
            (Vec::new(), e.is_missing_title())
        }
    }
}

pub(crate) async fn get_meta(
    http: &reqwest::Client,
    cache: &ResponseCache,
    cooldown: &HostCooldown,
    base: &str,
    kind: &str,
    imdb_id: &str,
) -> Result<CinemetaMeta, CatalogError> {
    let url = format!("{base}/meta/{kind}/{imdb_id}.json");
    let parsed: MetaResponse = fetch_cached_json(
        http,
        cache,
        cooldown,
        &url,
        meta_ttl(kind),
        Some(SIMILAR_TIMEOUT),
    )
    .await?;
    parsed.meta.ok_or(CatalogError::NotFound)
}

/// Cache-only read of a title's Cinemeta metadata (memory + disk; zero network I/O).
pub(crate) async fn peek_meta(
    cache: &ResponseCache,
    base: &str,
    kind: &str,
    imdb_id: &str,
) -> Option<CinemetaMeta> {
    let url = format!("{base}/meta/{kind}/{imdb_id}.json");
    let parse = |b: &[u8]| serde_json::from_slice::<MetaResponse>(b);
    cache.peek(&url, meta_ttl(kind), parse).await?.meta
}

pub(crate) fn search_url(base: &str, kind: &str, query: &str) -> String {
    format!(
        "{base}/catalog/{kind}/top/search={}.json",
        encode_segment(query)
    )
}

/// One candidate source: its `FROM_*` flag, URL, and whether it is a search
/// (only the first [`SEARCH_TAKE`] hits count).
struct CandidateUrl {
    flag: u8,
    url: String,
    search: bool,
}

/// Candidate-source URLs for a seed.
fn candidate_urls(base: &str, kind: &str, seed: &TitleProfile) -> Vec<CandidateUrl> {
    let mut urls = Vec::new();
    // Every genre of the seed (not just the first).
    for g in seed.genres.iter().take(3) {
        let g = encode_segment(g);
        for page in 0..GENRE_PAGES {
            let skip = match page {
                0 => String::new(),
                _ => format!("&skip={}", page * PAGE_SIZE),
            };
            urls.push(CandidateUrl {
                flag: FROM_GENRE,
                url: format!("{base}/catalog/{kind}/top/genre={g}{skip}.json"),
                search: false,
            });
        }
    }
    // Filmographies: director (movies) or creator (shows keep them in `writer`),
    // plus the two top-billed actors.
    let maker = seed.directors.first().or_else(|| seed.writers.first());
    for person in maker.into_iter().chain(seed.cast.iter().take(2)) {
        urls.push(CandidateUrl {
            flag: FROM_PERSON,
            url: search_url(base, kind, person),
            search: true,
        });
    }
    // Same franchise / title.
    let stem = similar::franchise_stem(&seed.title);
    if stem.chars().count() >= 4 {
        urls.push(CandidateUrl {
            flag: FROM_TITLE,
            url: search_url(base, kind, &stem),
            search: true,
        });
    }
    urls
}

/// Places at the top of a theme list that count about the same.
const LIST_HEAD: f32 = 20.0;

/// The titles of all theme lists (best known first in each), those worth
/// looking up first: a place near the top of a list counts, and places on
/// several lists add up, because such a title shares more than one theme.
fn merge_lists(lists: &[Vec<String>]) -> Vec<String> {
    let mut points: HashMap<&String, f32> = HashMap::new();
    for list in lists {
        for (place, id) in list.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)] // at most a hundred
            let place = place as f32;
            *points.entry(id).or_default() += 1.0 / (LIST_HEAD + place);
        }
    }
    let mut merged: Vec<(&String, f32)> = points.into_iter().collect();
    merged.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    merged.into_iter().map(|(id, _)| id.clone()).collect()
}

/// A thin hit beyond the search budget still qualifies for a theme slot.
fn needs_theme_meta(existing: Option<&mut (u8, CinemetaMeta)>, scheduled: bool) -> bool {
    let Some((flags, meta)) = existing else {
        return true;
    };
    *flags |= FROM_THEME;
    !scheduled && !has_genres(meta)
}

/// How long a built "More Like This" pool is reused (reopening a title, or a
/// watched change, then only re-ranks: milliseconds, no network).
pub(crate) const POOL_TTL: Duration = Duration::from_secs(30 * 60);
/// Reuse partial results for immediate back navigation and feedback, then
/// rebuild them with the answers that arrived after the deadline.
pub(crate) const PARTIAL_TTL: Duration = Duration::from_secs(10);
/// Most pools kept in memory.
const POOL_MAX: usize = 16;

/// One scored-ready candidate of a pool.
#[derive(Clone)]
pub(crate) struct PoolEntry<T> {
    pub(crate) profile: TitleProfile,
    pub(crate) sources: u8,
    /// Themes of the theme lists that found it.
    pub(crate) listed: Vec<String>,
    /// `listed` and the themes of its title and plot (word list); known
    /// without waiting for Wikidata.
    pub(crate) base_themes: HashSet<String>,
    /// `base_themes` plus its Wikidata genres and subjects, when known.
    pub(crate) themes: HashSet<String>,
    /// What Wikidata says about it; `None` when not known yet (or with TMDB).
    pub(crate) facts: Option<Facts>,
    /// How it compares with the seed by what TMDB knows; `None` with Cinemeta.
    pub(crate) fit: Option<similar::Fit>,
    /// What its own listing or details say about when a movie is out; the rest
    /// is asked each time ([`KnownReleases`]). `None` for a series.
    pub(crate) out_from: Option<Release>,
    /// A movie only lists have named so far, without its day.
    pub(crate) undated: bool,
    pub(crate) item: T,
}

/// Everything "More Like This" needs for one seed, before the watched filter.
#[derive(Clone)]
pub(crate) struct SimilarPool<T> {
    pub(crate) seed: TitleProfile,
    pub(crate) seed_themes: Vec<themes::SeedTheme>,
    /// What Wikidata says about the seed; `None` when not known (or with TMDB).
    pub(crate) seed_facts: Option<Facts>,
    pub(crate) entries: Vec<PoolEntry<T>>,
    /// Titles that are not in `entries` only because the viewer had already
    /// seen them when it was built (TMDB leaves them out before any lookup).
    pub(crate) left_out: HashSet<String>,
    /// The movies that are not in `entries` only because they weren't out when
    /// those were gathered.
    pub(crate) opens: Option<Waiting>,
    /// Some candidates' Wikidata facts were still being fetched.
    pub(crate) pending: bool,
}

impl<T> SimilarPool<T> {
    /// Whether every movie it left out as not released still isn't, by what is
    /// known now: the day can have come, or been brought forward.
    pub(crate) fn is_current(&self, releases: &KnownReleases, today: Day) -> bool {
        self.opens
            .as_ref()
            .is_none_or(|waiting| waiting.still(releases, today))
    }
}

/// What a movie says about itself when it comes out: a day, a status, a year.
type Own = (Release, Option<u16>);

/// Movies that were left out of a pool, each with what the list it was on said
/// and no more: "2027" is no exact January 1, and any day beats it. Asked in the
/// same way as when it was left out, so a new pool never waits for it again
/// unless something changed.
#[derive(Debug, Clone, Default)]
pub(crate) struct Waiting {
    /// By IMDb id.
    imdb: HashMap<String, Own>,
    /// By TMDB number.
    tmdb: HashMap<u64, Own>,
}

impl Waiting {
    fn still(&self, releases: &KnownReleases, today: Day) -> bool {
        let ahead = |id, (own, year): Own| releases.out_from(id, own, year) > Some(today);
        let imdb = self.imdb.iter();
        let tmdb = self.tmdb.iter();
        imdb.map(|(id, own)| ahead(MovieId::Imdb(id), *own))
            .chain(tmdb.map(|(id, own)| ahead(MovieId::Tmdb(*id), *own)))
            .all(|ahead| ahead)
    }
}

/// Notes a movie that is left out until it is released.
pub(crate) fn wait_for(opens: &mut Option<Waiting>, id: MovieId<'_>, own: Own) {
    let waiting = opens.get_or_insert_default();
    match id {
        MovieId::Imdb(id) => _ = waiting.imdb.insert(id.to_owned(), own),
        MovieId::Tmdb(id) => _ = waiting.tmdb.insert(id, own),
    }
}

impl<T: Clone> SimilarPool<T> {
    /// A copy with the candidates' themes updated from the store, if the
    /// background lookup has answered since; `None` when nothing changed.
    fn refreshed(&self, store: &wikidata::FacetStore) -> Option<Self> {
        let waiting: Vec<String> = self
            .entries
            .iter()
            .filter(|e| !e.facts.as_ref().is_some_and(Facts::complete))
            .map(|e| e.profile.imdb_id.clone())
            .collect();
        let (known, missing) = store.lookup(&waiting);
        if known.is_empty() {
            return None;
        }
        let entries = self
            .entries
            .iter()
            .map(|e| match known.get(&e.profile.imdb_id) {
                Some(facts) => {
                    let mut e = e.clone();
                    e.themes = with_facets(&e.base_themes, &facts.facets);
                    e.facts = Facts::new(Some(facts), &e.listed);
                    e
                }
                None => e.clone(),
            })
            .collect();
        Some(Self {
            seed: self.seed.clone(),
            seed_themes: self.seed_themes.clone(),
            seed_facts: self.seed_facts.clone(),
            entries,
            left_out: self.left_out.clone(),
            opens: self.opens.clone(),
            pending: !missing.is_empty(),
        })
    }
}

/// `base` plus the theme keys of Wikidata `facets`.
fn with_facets(base: &HashSet<String>, facets: &[themes::Facet]) -> HashSet<String> {
    let mut keys = base.clone();
    keys.extend(facets.iter().map(|f| themes::key_of_qid(&f.qid)));
    keys
}

/// Expiry time and cached pool.
type PoolSlot<T> = (std::time::Instant, Arc<SimilarPool<T>>);

/// Recently built pools per catalog, kind and seed.
pub(crate) struct PoolCache<T> {
    inner: std::sync::Mutex<HashMap<String, PoolSlot<T>>>,
}

impl<T> Default for PoolCache<T> {
    fn default() -> Self {
        Self {
            inner: std::sync::Mutex::new(HashMap::new()),
        }
    }
}

impl<T> std::fmt::Debug for PoolCache<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self.inner.lock().map_or(0, |g| g.len());
        f.debug_struct("PoolCache").field("pools", &n).finish()
    }
}

impl<T> PoolCache<T> {
    pub(crate) fn get(&self, key: &str) -> Option<Arc<SimilarPool<T>>> {
        let mut g = self.inner.lock().ok()?;
        match g.get(key) {
            Some((until, pool)) if *until > std::time::Instant::now() => Some(Arc::clone(pool)),
            Some(_) => {
                g.remove(key);
                None
            }
            None => None,
        }
    }

    pub(crate) fn put(&self, key: String, pool: Arc<SimilarPool<T>>, ttl: Duration) {
        let Ok(mut g) = self.inner.lock() else { return };
        let now = std::time::Instant::now();
        let expires = now + ttl;
        g.retain(|_, (until, _)| *until > now);
        // A complete pool stays, unless titles it left out are wanted again.
        if g.get(&key)
            .is_some_and(|(until, old)| *until > expires && old.left_out.is_subset(&pool.left_out))
        {
            return;
        }
        if g.len() >= POOL_MAX
            && !g.contains_key(&key)
            && let Some(oldest) = g
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(k, _)| k.clone())
        {
            g.remove(&oldest);
        }
        g.insert(key, (expires, pool));
    }

    /// Puts `new` in the place of `old`, for as long as that would have stayed.
    fn replace(&self, key: &str, old: &Arc<SimilarPool<T>>, new: &Arc<SimilarPool<T>>) {
        if let Ok(mut g) = self.inner.lock()
            && let Some((_, pool)) = g.get_mut(key)
            && Arc::ptr_eq(pool, old)
        {
            *pool = Arc::clone(new);
        }
    }

    /// Makes every pool `by` older.
    #[cfg(test)]
    pub(crate) fn age(&self, by: Duration) {
        if let Ok(mut g) = self.inner.lock() {
            g.values_mut().for_each(|(until, _)| *until -= by);
        }
    }

    /// Drops every pool (catalog switched).
    pub(crate) fn clear(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.clear();
        }
    }
}

/// Whether an item in a "More Like This" pool may appear when Hide anime is active.
/// Movies always stay eligible; series check [`ShowSummary::eligible_for_discovery`].
pub(crate) trait DiscoveryEligible {
    fn eligible_for_discovery(&self, hide_anime: bool) -> bool;
}

impl DiscoveryEligible for Movie {
    fn eligible_for_discovery(&self, _hide_anime: bool) -> bool {
        true
    }
}

impl DiscoveryEligible for ShowSummary {
    fn eligible_for_discovery(&self, hide_anime: bool) -> bool {
        ShowSummary::eligible_for_discovery(self, hide_anime)
    }
}

#[cfg(test)]
impl DiscoveryEligible for String {
    fn eligible_for_discovery(&self, _hide_anime: bool) -> bool {
        true
    }
}

/// Shared state "More Like This" works with.
pub(crate) struct SimilarCtx<'a, T> {
    pub http: &'a reqwest::Client,
    pub cache: &'a Arc<ResponseCache>,
    pub cooldown: &'a Arc<HostCooldown>,
    pub facets: &'a Arc<wikidata::FacetStore>,
    pub pools: &'a PoolCache<T>,
    /// The seed comes from the user's history, not from them opening it: use
    /// only themes already on the device and ask Wikidata nothing (privacy).
    /// Such pools are not cached, so opening the title later gets the full one.
    pub local_only: bool,
    pub preferences: Option<&'a similar::SimilarPreferences>,
    /// Filter likely anime series before ranking/truncation (movies ignore it).
    pub hide_anime: bool,
    /// Movies that come out later are left out.
    pub today: Day,
    /// What this catalog has said about that.
    pub releases: &'a KnownReleases,
}

impl<T> SimilarCtx<'_, T> {
    fn wikidata(&self) -> wikidata::Ctx {
        wikidata::Ctx {
            http: self.http.clone(),
            cache: Arc::clone(self.cache),
            cooldown: Arc::clone(self.cooldown),
            store: Arc::clone(self.facets),
        }
    }
}

/// "More Like This" for a movie (`kind = "movie"`) or show (`kind = "series"`),
/// at most `limit` titles, never one in `exclude` (watched titles).
///
/// The candidate pool is built once per seed (see [`build_pool`]) and kept for
/// [`POOL_TTL`]; later calls only re-rank it, so reopening a title or marking
/// something watched answers in milliseconds.
pub(crate) async fn similar_titles<T: DiscoveryEligible + Clone + Send + Sync + 'static>(
    ctx: &SimilarCtx<'_, T>,
    base: &str,
    kind: &'static str,
    seed_id: &str,
    exclude: &HashSet<String>,
    limit: usize,
    convert: fn(CinemetaMeta) -> Option<T>,
) -> Result<Vec<T>, CatalogError> {
    let key = format!("{base}|{kind}|{seed_id}");
    let kept = ctx.pools.get(&key);
    let kept = kept.filter(|p| p.is_current(ctx.releases, ctx.today));
    let pool = match kept {
        Some(pool) if pool.pending => match pool.refreshed(ctx.facets) {
            Some(fresh) => {
                let fresh = Arc::new(fresh);
                ctx.pools.put(key.clone(), Arc::clone(&fresh), POOL_TTL);
                fresh
            }
            None => pool,
        },
        Some(pool) => pool,
        None => {
            let (mut pool, complete) = build_pool(ctx, base, kind, seed_id, convert).await?;
            // Partial snapshots stay stable until both seed and candidate
            // themes can be reconsidered together. Never promote one to 30 min.
            pool.pending &= complete;
            let pool = Arc::new(pool);
            // Nothing at all after a failure is no empty row.
            if !ctx.local_only && !complete && pool.entries.is_empty() {
                return Err(CatalogError::Upstream("no similar title arrived".into()));
            }
            if !ctx.local_only {
                ctx.pools.put(
                    key.clone(),
                    Arc::clone(&pool),
                    if complete { POOL_TTL } else { PARTIAL_TTL },
                );
            }
            pool
        }
    };
    let pool = match find_days(ctx, base, kind, &pool, exclude, limit, convert).await {
        Some(dated) => {
            ctx.pools.replace(&key, &pool, &dated);
            dated
        }
        None => pool,
    };
    let picks = rank_entries(
        &pool,
        exclude,
        limit,
        ctx.preferences,
        ctx.hide_anime,
        ctx.releases,
        ctx.today,
    );
    Ok(picks.into_iter().map(|e| e.item.clone()).collect())
}

/// Most details asked for to find out when the movies of a row come out.
pub const MAX_DAY_LOOKUPS: usize = 20;
/// How long a row waits for them; a movie whose day stays unknown is shown.
const DAY_WAIT: Duration = Duration::from_millis(1500);

/// Looks up the movies of a row that could still be ahead: the ones of this
/// year that came from a list without their day. The next ones take the place
/// of a movie that isn't out, and are looked up in turn. `None` when nothing
/// new was learned, as always once a row's days are known.
async fn find_days<T: DiscoveryEligible + Clone>(
    ctx: &SimilarCtx<'_, T>,
    base: &str,
    kind: &'static str,
    pool: &SimilarPool<T>,
    exclude: &HashSet<String>,
    limit: usize,
    convert: fn(CinemetaMeta) -> Option<T>,
) -> Option<Arc<SimilarPool<T>>> {
    let end = tokio::time::Instant::now() + DAY_WAIT;
    let sem = Arc::new(Semaphore::new(SIMILAR_HYDRATE_CONCURRENCY));
    let this_year = ctx.today.ymd().0;
    let mut dated: Option<SimilarPool<T>> = None;
    let mut tried: HashSet<String> = HashSet::new();
    loop {
        let now = dated.as_ref().unwrap_or(pool);
        let ranked = rank_entries(
            now,
            exclude,
            limit,
            ctx.preferences,
            ctx.hide_anime,
            ctx.releases,
            ctx.today,
        );
        let open: Vec<String> = ranked
            .into_iter()
            .filter(|e| e.undated && e.profile.year.is_none_or(|y| i64::from(y) >= this_year))
            .map(|e| e.profile.imdb_id.clone())
            .filter(|id| !tried.contains(id))
            .take(MAX_DAY_LOOKUPS.saturating_sub(tried.len()))
            .collect();
        if open.is_empty() {
            return dated.map(Arc::new);
        }
        tried.extend(open.iter().cloned());
        let lookups = spawn_hydration(ctx, base, kind, open.clone(), &sem);
        let (full, answered) = join_hydration(lookups, Some(end)).await;
        if full.is_empty() && !answered {
            continue;
        }
        let mut full: HashMap<String, CinemetaMeta> = full.into_iter().collect();
        let next = dated.get_or_insert_with(|| pool.clone());
        let asked = next.entries.iter_mut();
        for e in asked.filter(|e| open.contains(&e.profile.imdb_id)) {
            let id = &e.profile.imdb_id;
            let Some(mut meta) = full.remove(id) else {
                // The catalog has no details of it: not asked again.
                e.undated &= !answered;
                continue;
            };
            e.undated = false;
            let (release, year) = (meta_release(&meta), meta_year(&meta));
            let known = MovieId::Imdb(id);
            ctx.releases.note_details(known, release, year, ctx.today);
            settle_meta(ctx.releases, id, &mut meta);
            e.out_from = Some(meta_release(&meta));
            if let Some(item) = convert(meta) {
                e.item = item;
            }
        }
    }
}

/// Starts full `/meta` lookups for `ids` (at most `sem` at a time).
fn spawn_hydration<T>(
    ctx: &SimilarCtx<'_, T>,
    base: &str,
    kind: &'static str,
    ids: Vec<String>,
    sem: &Arc<Semaphore>,
) -> tokio::task::JoinSet<(Result<CinemetaMeta, CatalogError>, String)> {
    let mut tasks = tokio::task::JoinSet::new();
    for id in ids {
        let http = ctx.http.clone();
        let cache = Arc::clone(ctx.cache);
        let cooldown = Arc::clone(ctx.cooldown);
        let base = base.to_owned();
        let sem = Arc::clone(sem);
        tasks.spawn(async move {
            let _permit = sem.acquire_owned().await.ok();
            (
                get_meta(&http, &cache, &cooldown, &base, kind, &id).await,
                id,
            )
        });
    }
    tasks
}

/// Collects finished `/meta` lookups (failures dropped) and tells whether all
/// were answered; one for a title the catalog doesn't have was.
async fn join_hydration(
    mut tasks: tokio::task::JoinSet<(Result<CinemetaMeta, CatalogError>, String)>,
    deadline: Option<tokio::time::Instant>,
) -> (Vec<(String, CinemetaMeta)>, bool) {
    let mut full = Vec::new();
    let mut answered = true;
    while !tasks.is_empty() {
        let joined = if let Some(end) = deadline {
            match tokio::time::timeout_at(end, tasks.join_next()).await {
                Ok(joined) => joined,
                Err(_) => return (full, false),
            }
        } else {
            tasks.join_next().await
        };
        match joined {
            Some(Ok((Ok(meta), id))) => full.push((id, meta)),
            Some(Ok((Err(e), _))) => answered &= e.is_missing_title(),
            Some(Err(_)) => answered = false,
            None => {}
        }
    }
    (full, answered)
}

/// The titles of [`rank_entries`] when nothing else is known about releases.
#[cfg(test)]
fn rank_pool<T: DiscoveryEligible + Clone>(
    pool: &SimilarPool<T>,
    exclude: &HashSet<String>,
    limit: usize,
    preferences: Option<&similar::SimilarPreferences>,
    today: Day,
) -> Vec<T> {
    let releases = KnownReleases::default();
    let hide_anime = preferences.is_some_and(|p| p.hide_anime);
    rank_entries(
        pool,
        exclude,
        limit,
        preferences,
        hide_anime,
        &releases,
        today,
    )
    .into_iter()
    .map(|e| e.item.clone())
    .collect()
}

/// Ranks a pool without the excluded ids, hidden anime series (when `hide_anime`
/// is on), and what isn't out on `today`, by what is known about that now (pure,
/// no network). The next ones take the places before final truncation.
pub(crate) fn rank_entries<'a, T: DiscoveryEligible>(
    pool: &'a SimilarPool<T>,
    exclude: &HashSet<String>,
    limit: usize,
    preferences: Option<&similar::SimilarPreferences>,
    hide_anime: bool,
    releases: &KnownReleases,
    today: Day,
) -> Vec<&'a PoolEntry<T>> {
    let is_out = |e: &PoolEntry<T>| {
        let id = MovieId::Imdb(&e.profile.imdb_id);
        let from = e
            .out_from
            .and_then(|own| releases.out_from(id, own, e.profile.year));
        from.is_none_or(|day| day <= today)
    };
    let facts: Vec<Option<&Facts>> = pool.entries.iter().map(|e| e.facts.as_ref()).collect();
    let candidates: Vec<Candidate<usize>> = pool
        .entries
        .iter()
        .zip(facts::compare(pool.seed_facts.as_ref(), &facts))
        .enumerate()
        .filter(|(_, (e, _))| {
            !exclude.contains(&e.profile.imdb_id)
                && e.item.eligible_for_discovery(hide_anime)
                && is_out(e)
        })
        .map(|(i, (e, facts))| Candidate {
            profile: e.profile.clone(),
            sources: e.sources,
            themes: e.themes.clone(),
            fit: e.fit,
            facts,
            item: i,
        })
        .collect();
    similar::rank_similar(
        &pool.seed,
        &pool.seed_themes,
        candidates,
        exclude,
        limit,
        preferences.unwrap_or(&similar::SimilarPreferences::default()),
    )
    .into_iter()
    .filter_map(|i| pool.entries.get(i))
    .collect()
}

/// Keeps the most promising titles of a large `pool` and returns the others,
/// which only come back if a theme list has them too.
fn set_aside(
    seed: &TitleProfile,
    description: Option<&str>,
    pool: &mut BTreeMap<String, (u8, CinemetaMeta)>,
) -> BTreeMap<String, (u8, CinemetaMeta)> {
    if pool.len() <= POOL_SIZE {
        return BTreeMap::new();
    }
    let candidates = pool
        .iter()
        .filter_map(|(id, (sources, meta))| {
            let profile = meta_profile(meta)?;
            Some(Candidate {
                sources: *sources,
                themes: profile.themes.iter().cloned().collect(),
                profile,
                fit: None,
                facts: FactFit::default(),
                item: id.clone(),
            })
        })
        .collect();
    let themes = themes::seed_themes(&[], &seed.title, description);
    let keep: HashSet<String> = similar::most_promising(seed, &themes, candidates, POOL_SIZE)
        .into_iter()
        .collect();
    let (kept, spare) = std::mem::take(pool)
        .into_iter()
        .partition(|(id, (_, meta))| !has_genres(meta) || keep.contains(id));
    *pool = kept;
    spare
}

/// Theme list titles `ids` in the order of what Wikidata says they have in
/// common with the seed and how well known they are. `others` (the rest of the
/// pool) tell which facts are common.
fn most_alike(
    seed: Option<&Facts>,
    ids: Vec<String>,
    listed: &HashMap<String, HashSet<String>>,
    others: &[String],
    store: &wikidata::FacetStore,
) -> Vec<String> {
    let (known, _) = store.lookup(&[ids.as_slice(), others].concat());
    let facts: Vec<Option<Facts>> = ids
        .iter()
        .chain(others)
        .map(|id| {
            let listed: Vec<String> = listed.get(id).into_iter().flatten().cloned().collect();
            Facts::new(known.get(id), &listed)
        })
        .collect();
    let facts: Vec<Option<&Facts>> = facts.iter().map(Option::as_ref).collect();
    let mut order: Vec<(String, f32)> = ids
        .into_iter()
        .zip(facts::compare(seed, &facts))
        .map(|(id, fit)| (id, fit.promise()))
        .collect();
    // Stable: what the facts can't tell apart stays in the order of the lists.
    order.sort_by(|a, b| b.1.total_cmp(&a.1));
    order.into_iter().map(|(id, _)| id).collect()
}

/// Gathers and describes every candidate for a seed: Cinemeta lists and
/// searches and Wikidata theme searches in parallel, hydration of thin hits,
/// and every candidate's facts. Wikidata never holds Cinemeta up: the seed's
/// themes, the theme lists and the candidates' facts together get
/// `wikidata::BUDGET` from the start (thin hits are hydrated meanwhile). Facts
/// that come later are picked up by a later visit ([`SimilarPool::refreshed`]).
/// Returns the pool and whether everything asked for answered in time.
#[allow(clippy::too_many_lines)]
async fn build_pool<T: Send + 'static>(
    ctx: &SimilarCtx<'_, T>,
    base: &str,
    kind: &'static str,
    seed_id: &str,
    convert: fn(CinemetaMeta) -> Option<T>,
) -> Result<(SimilarPool<T>, bool), CatalogError> {
    let (http, cache, cooldown) = (ctx.http, ctx.cache, ctx.cooldown);
    let wctx = ctx.wikidata();
    let started = tokio::time::Instant::now();
    let wikidata_deadline = started + wikidata::BUDGET;
    let facets_task = if ctx.local_only {
        let store = Arc::clone(ctx.facets);
        let ids = [seed_id.to_owned()];
        tokio::spawn(async move {
            wikidata::known_facts(&store, &ids)
                .await
                .into_values()
                .next()
        })
    } else {
        wikidata::spawn_seed_facets(wctx.clone(), seed_id.to_owned())
    };
    let seed_meta = get_meta(http, cache, cooldown, base, kind, seed_id).await?;
    let seed = meta_profile(&seed_meta).ok_or(CatalogError::NotFound)?;

    // Cinemeta sources start right away; they don't depend on themes.
    let mut set = tokio::task::JoinSet::new();
    for (source_idx, src) in candidate_urls(base, kind, &seed).into_iter().enumerate() {
        let http = http.clone();
        let cache = Arc::clone(cache);
        let cooldown = Arc::clone(cooldown);
        set.spawn(async move {
            let (mut metas, answered) = get_metas(http, cache, cooldown, src.url, SOURCE_TTL).await;
            if src.search {
                metas.truncate(SEARCH_TAKE);
            }
            (source_idx, src.flag, metas, answered)
        });
    }

    // Merge by IMDb id, OR-ing source flags and keeping the richest meta.
    let mut pool: BTreeMap<String, (u8, CinemetaMeta)> = BTreeMap::new();
    let mut thin: Vec<(u8, usize, String)> = Vec::new();
    let mut opens = None;
    let mut pages = Vec::new();
    let mut partial = false;
    // Once enough distinct, usable titles exist, optional sources and thin
    // metadata share one deadline. Sparse catalogs keep their normal timeout.
    let end = tokio::time::Instant::now() + Duration::from_millis(2500);
    let mut rich = HashSet::new();
    while !set.is_empty() {
        let joined = if rich.len() >= 60 {
            match tokio::time::timeout_at(end, set.join_next()).await {
                Ok(joined) => joined,
                Err(_) => {
                    partial = true;
                    set.abort_all();
                    break;
                }
            }
        } else {
            set.join_next().await
        };
        if let Some(Ok(page)) = joined {
            partial |= !page.3;
            for m in &page.2 {
                if rich.len() >= 60 {
                    break;
                }
                if has_genres(m)
                    && let Some(id) = meta_imdb_id(m)
                {
                    rich.insert(id);
                }
            }
            pages.push(page);
        }
    }
    pages.sort_unstable_by_key(|(idx, ..)| *idx);
    // Before any is judged: one list can have the day or year another leaves out.
    let is_movie = kind == "movie";
    let metas = pages.iter().flat_map(|(_, _, metas, _)| metas);
    for meta in metas.filter(|_| is_movie) {
        if let Some(id) = meta_imdb_id(meta) {
            let (release, year) = (meta_release(meta), meta_year(meta));
            ctx.releases
                .note_list(MovieId::Imdb(&id), release, year, ctx.today);
        }
    }
    let is_ahead = |id: &str, (release, year): Own| {
        let from = ctx.releases.out_from(MovieId::Imdb(id), release, year);
        is_movie && from > Some(ctx.today)
    };
    for (_, flag, metas, _) in pages {
        for (rank, meta) in metas.into_iter().enumerate() {
            let Some(id) = meta_imdb_id(&meta) else {
                continue;
            };
            if id == seed.imdb_id {
                continue;
            }
            // Not out yet: no lookup and no place of a movie that is.
            let own = (meta_release(&meta), meta_year(&meta));
            if is_ahead(&id, own) {
                wait_for(&mut opens, MovieId::Imdb(&id), own);
                continue;
            }
            match pool.get_mut(&id) {
                Some((flags, existing)) => {
                    *flags |= flag;
                    if has_genres(&meta) && !has_genres(existing) {
                        *existing = meta;
                    }
                }
                None => {
                    if !has_genres(&meta) {
                        thin.push((flag, rank, id.clone()));
                    }
                    pool.insert(id, (flag, meta));
                }
            }
        }
    }

    let mut spare = set_aside(&seed, seed_meta.description.as_deref(), &mut pool);

    // Hydrate the best thin search hits (people/title searches return only
    // id/name/poster) so they can be scored on genres, rating and credits;
    // Start while Wikidata answers. Interleave searches so the title query
    // also gets a turn. Prefer people on equal rank.
    thin.sort_by_key(|(flag, rank, _)| (*rank, u8::from(*flag != FROM_PERSON)));
    let seed_people = similar::seed_people_lower(&seed);
    let thin_ids: Vec<String> = thin
        .into_iter()
        .map(|(_, _, id)| id)
        .filter(|id| {
            pool.get(id).is_some_and(|(_, m)| {
                !has_genres(m) && !similar::is_about_people(&seed_people, &m.name)
            })
        })
        .take(MAX_HYDRATE)
        .collect();
    let sem = Arc::new(Semaphore::new(SIMILAR_HYDRATE_CONCURRENCY));
    let scheduled: HashSet<_> = thin_ids.iter().cloned().collect();
    let thin_tasks = spawn_hydration(ctx, base, kind, thin_ids, &sem);

    // What the candidates are about: one request, so it starts right away.
    let described: Vec<String> = pool
        .iter()
        .filter(|(id, (_, m))| has_genres(m) || scheduled.contains(*id))
        .map(|(id, _)| id.clone())
        .collect();
    let mut fills = Vec::new();
    if !ctx.local_only {
        fills.push(wikidata::spawn_fill(wctx.clone(), described.clone()));
    }

    let seed_facts = wikidata::wait_until(facets_task, wikidata_deadline).await;
    let mut complete = seed_facts.is_some() && !partial;
    let seed_themes = themes::seed_themes(
        seed_facts.as_ref().map_or(&[], |f| f.facets.as_slice()),
        &seed.title,
        seed_meta.description.as_deref(),
    );
    tracing::debug!(
        seed = %seed.imdb_id,
        themes = ?seed_themes.iter().map(|t| t.key.as_str()).collect::<Vec<_>>(),
        "similar: seed themes"
    );
    let theme_tasks: Vec<_> = themes::search_themes(&seed_themes)
        .into_iter()
        .map(|t| {
            let task = if ctx.local_only {
                let (wctx, qids) = (wctx.clone(), t.qids.clone());
                tokio::spawn(async move {
                    let ids = wikidata::cached_titles_with(&wctx, &qids, kind).await;
                    (!ids.is_empty()).then_some(ids)
                })
            } else {
                wikidata::spawn_titles_with(wctx.clone(), t.qids.clone(), kind)
            };
            (t.key.clone(), task)
        })
        .collect();
    // Lists usually come from the cache; one asked for late still gets a moment.
    let themes_deadline = wikidata_deadline.max(tokio::time::Instant::now() + WIKIDATA_GRACE);

    // Theme hits already in the pool just gain the flag; the rest are ids only
    // and need a full meta (best known first, every theme in turn).
    // A title a theme search found has that theme, whatever its facets say.
    let mut theme_lists: Vec<Vec<String>> = Vec::with_capacity(theme_tasks.len());
    let mut list_themes: HashMap<String, HashSet<String>> = HashMap::new();
    for (theme_key, task) in theme_tasks {
        match wikidata::wait_until(task, themes_deadline).await {
            Some(ids) => {
                for id in &ids {
                    list_themes
                        .entry(id.clone())
                        .or_default()
                        .insert(theme_key.clone());
                }
                theme_lists.push(ids);
            }
            None => complete = false,
        }
    }
    let mut theme_only: Vec<String> = Vec::new();
    for id in merge_lists(&theme_lists) {
        if id == seed.imdb_id {
            continue;
        }
        if let Some(entry) = spare.remove(&id) {
            pool.insert(id.clone(), entry);
        }
        if needs_theme_meta(pool.get_mut(&id), scheduled.contains(&id)) {
            theme_only.push(id);
        }
    }
    // One small request tells what the list titles are about, so only the most
    // alike get the full look, which costs a request each.
    let mut added: Vec<String> = pool
        .iter()
        .filter(|(id, (flags, m))| {
            flags & FROM_THEME != 0 && has_genres(m) && !scheduled.contains(*id)
        })
        .map(|(id, _)| id.clone())
        .collect();
    theme_only.truncate(wikidata::MAX_BATCH.saturating_sub(added.len()));
    added.extend(theme_only.iter().cloned());
    let facts_deadline = started + FACTS_BUDGET;
    if !ctx.local_only && !added.is_empty() {
        let fill = wikidata::spawn_fill(wctx, added.clone());
        if theme_only.len() > MAX_THEME_HYDRATE {
            wikidata::wait_until(fill, facts_deadline).await;
        } else {
            fills.push(fill);
        }
    }
    let seed_facts = Facts::new(seed_facts.as_ref(), &[]);
    if theme_only.len() > MAX_THEME_HYDRATE {
        theme_only = most_alike(
            seed_facts.as_ref(),
            theme_only,
            &list_themes,
            &described,
            ctx.facets,
        );
        theme_only.truncate(MAX_THEME_HYDRATE);
    }
    let theme_tasks = spawn_hydration(ctx, base, kind, theme_only, &sem);

    let deadline = (rich.len() >= 60).then_some(end);
    let ((mut hydrated, thin_done), (theme_hydrated, themes_done)) = tokio::join!(
        join_hydration(thin_tasks, deadline),
        join_hydration(theme_tasks, deadline)
    );
    complete &= thin_done && themes_done;
    for fill in fills {
        wikidata::wait_until(fill, facts_deadline).await;
    }
    let all_ids: Vec<String> = described.into_iter().chain(added).collect();
    let (facts_by_id, missing) = ctx.facets.lookup(&all_ids);
    let pending = !missing.is_empty();
    hydrated.extend(theme_hydrated);
    let mut looked_up: HashSet<String> = HashSet::new();
    for (id, full) in hydrated {
        looked_up.insert(id.clone());
        if is_movie {
            let (release, year) = (meta_release(&full), meta_year(&full));
            ctx.releases
                .note_details(MovieId::Imdb(&id), release, year, ctx.today);
        }
        match pool.get_mut(&id) {
            Some((_, existing)) => *existing = full,
            None => {
                pool.insert(id, (FROM_THEME, full));
            }
        }
    }

    let entries: Vec<PoolEntry<T>> = pool
        .into_iter()
        .filter_map(|(id, (sources, mut meta))| {
            if !has_genres(&meta) {
                return None;
            }
            if is_movie {
                settle_meta(ctx.releases, &id, &mut meta);
            }
            let profile = meta_profile(&meta)?;
            // The profile already has the plot-blurb themes.
            let mut base_themes: HashSet<String> = profile.themes.iter().cloned().collect();
            let listed = list_themes
                .remove(&id)
                .map_or_else(Vec::new, themes::sorted);
            base_themes.extend(listed.iter().cloned());
            let facts = facts_by_id.get(&id);
            let themes = facts.map_or_else(
                || base_themes.clone(),
                |f| with_facets(&base_themes, &f.facets),
            );
            let release = meta_release(&meta);
            let undated =
                is_movie && !looked_up.contains(&id) && release.day(meta_year(&meta)).is_none();
            let item = convert(meta)?;
            Some(PoolEntry {
                profile,
                sources,
                base_themes,
                themes,
                facts: Facts::new(facts, &listed),
                listed,
                fit: None,
                out_from: is_movie.then_some(release),
                undated,
                item,
            })
        })
        .collect();
    tracing::debug!(
        seed = %seed.imdb_id,
        pool = entries.len(),
        complete,
        pending,
        ms = started.elapsed().as_millis(),
        "similar: pool built"
    );
    Ok((
        SimilarPool {
            seed,
            seed_themes,
            seed_facts,
            entries,
            left_out: HashSet::new(),
            opens,
            pending,
        },
        complete,
    ))
}

/// Ranking profile of every meta in a Cinemeta catalog body (fixture tests).
pub(crate) fn parse_profiles_json(body: &str) -> Result<Vec<TitleProfile>, CatalogError> {
    let parsed: CatalogResponse = serde_json::from_str(body)?;
    Ok(parsed.metas.iter().filter_map(meta_profile).collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const TODAY: Day = Day::from_number(20_811);
    const BASE: &str = "https://catalog.example.test";

    fn query(sort: Sort, genre: Option<&str>) -> ListQuery {
        ListQuery {
            sort,
            genre: genre.map(str::to_owned),
            ..ListQuery::default()
        }
    }

    #[tokio::test]
    async fn optional_hydration_preserves_finished_hits_and_marks_partial_results() {
        let mut tasks = tokio::task::JoinSet::new();
        tasks.spawn(async { std::future::pending().await });
        tasks.spawn(async {
            (
                Ok(serde_json::from_str(r#"{"id":"tt0000001","name":"One"}"#).unwrap()),
                "tt0000001".into(),
            )
        });
        let (items, complete) = join_hydration(
            tasks,
            Some(tokio::time::Instant::now() + Duration::from_millis(50)),
        )
        .await;
        assert!(!complete);
        assert_eq!(items.len(), 1);
    }

    #[test]
    fn escaped_credit_names_match_plain_names_in_reasons() {
        assert_eq!(
            clean_names(Some(vec![
                " A O&apos;Example ".into(),
                "A O'Example".into(),
                "A O&#39;Example".into()
            ])),
            ["A O'Example"]
        );
    }

    #[test]
    fn each_sort_reads_its_own_catalog() {
        let url = |sort, page| catalog_url(BASE, "movie", &query(sort, None), page);
        assert_eq!(
            url(Sort::Popular, 1),
            format!("{BASE}/catalog/movie/top.json")
        );
        assert_eq!(
            catalog_url(BASE, "movie", &query(Sort::Newest, Some("2025")), 1),
            format!("{BASE}/catalog/movie/year/genre=2025.json")
        );
        assert_eq!(
            url(Sort::Featured, 3),
            format!("{BASE}/catalog/movie/imdbRating/skip=100.json")
        );
        assert_eq!(
            url(Sort::Oldest, 1),
            format!("{BASE}/catalog/movie/top.json"),
            "TMDB's Oldest falls back to Popular"
        );
    }

    #[test]
    fn newest_reads_its_year_from_the_year_field() {
        let mut q = query(Sort::Newest, Some("horror"));
        q.year = Some("2024".into());
        assert_eq!(
            catalog_url(BASE, "movie", &q, 1),
            format!("{BASE}/catalog/movie/year/genre=2024.json")
        );
        // A decade (TMDB's) or a genre is no year: the newest year is filled in.
        q.year = Some("2010s".into());
        assert_eq!(newest_year(&q), None);
        assert_eq!(
            newest_year(&query(Sort::Newest, Some("2025"))),
            Some("2025".into())
        );
    }

    #[test]
    fn genre_and_year_go_to_the_catalog_as_its_genre_extra() {
        let popular = query(Sort::Popular, Some("science fiction"));
        assert_eq!(
            catalog_url(BASE, "movie", &popular, 1),
            format!("{BASE}/catalog/movie/top/genre=Sci-Fi.json")
        );
        assert_eq!(
            catalog_url(BASE, "series", &query(Sort::Newest, Some("2024")), 2),
            format!("{BASE}/catalog/series/year/genre=2024&skip=50.json")
        );
    }

    /// A synthetic catalog page of `n` titles starting at id `first`; `genre_of(i)`
    /// picks each title's genre.
    fn page_body(first: u32, n: u32, genre_of: impl Fn(u32) -> &'static str) -> String {
        let metas: Vec<String> = (first..first + n)
            .map(|i| {
                format!(
                    r#"{{"id":"tt{i:07}","imdb_id":"tt{i:07}","name":"Open Film {i}","genres":["{}"]}}"#,
                    genre_of(i)
                )
            })
            .collect();
        format!(r#"{{"metas":[{}]}}"#, metas.join(","))
    }

    async fn seed(cache: &ResponseCache, url: String, body: String) {
        cache
            .get_or_fetch_with_ttl(&url, Duration::from_secs(3600), || async move {
                Ok::<_, CatalogError>(Arc::<[u8]>::from(body.into_bytes()))
            })
            .await
            .unwrap();
    }

    /// A manifest with a `year` catalog for movies only.
    const MANIFEST: &str = r#"{"id":"catalog.example.test","catalogs":[
        {"type":"movie","id":"top","extra":[{"name":"genre","options":["Action","Crime"]}]},
        {"type":"movie","id":"year","extra":[{"name":"genre","isRequired":true,"options":["2026","2025","2024"]},{"name":"skip"}]}
    ]}"#;

    #[tokio::test]
    async fn years_come_from_the_manifest() {
        let cache = Arc::new(ResponseCache::new(Duration::from_secs(3600), 64));
        let cooldown = Arc::new(HostCooldown::default());
        seed(&cache, format!("{BASE}/manifest.json"), MANIFEST.to_owned()).await;
        let http = reqwest::Client::new();
        let movie = fetch_years(&http, &cache, &cooldown, BASE, "movie")
            .await
            .unwrap();
        assert_eq!(movie, ["2026", "2025", "2024"]);
        // No `year` catalog for series in this addon.
        let series = fetch_years(&http, &cache, &cooldown, BASE, "series")
            .await
            .unwrap();
        assert!(series.is_empty());
    }

    #[tokio::test]
    async fn newest_defaults_to_the_newest_year_and_pages_within_it() {
        let cache = Arc::new(ResponseCache::new(Duration::from_secs(3600), 64));
        let cooldown = Arc::new(HostCooldown::default());
        seed(&cache, format!("{BASE}/manifest.json"), MANIFEST.to_owned()).await;
        let year = |y: &str, page| catalog_url(BASE, "movie", &query(Sort::Newest, Some(y)), page);
        seed(&cache, year("2026", 1), page_body(1, 50, |_| "Crime")).await;
        seed(&cache, year("2026", 2), r#"{"metas":[]}"#.to_owned()).await;
        seed(&cache, year("2025", 1), page_body(101, 3, |_| "Drama")).await;
        let http = reqwest::Client::new();

        // No year picked: the manifest's first (newest) year, in catalog order.
        let mut q = query(Sort::Newest, None);
        let first = fetch_movies(&http, &cache, &cooldown, BASE, &q)
            .await
            .unwrap();
        assert_eq!(first.items.len(), 50);
        assert_eq!(first.items[0].imdb_id, "tt0000001");
        assert_eq!(first.next_page, Some(2));
        q.page = 2;
        let end = fetch_movies(&http, &cache, &cooldown, BASE, &q)
            .await
            .unwrap();
        assert!(end.items.is_empty());
        assert_eq!(end.next_page, None);

        // A picked year is sent as is.
        let picked = fetch_movies(
            &http,
            &cache,
            &cooldown,
            BASE,
            &query(Sort::Newest, Some("2025")),
        )
        .await
        .unwrap();
        let ids: Vec<&str> = picked.items.iter().map(|m| m.imdb_id.as_str()).collect();
        assert_eq!(ids, ["tt0000101", "tt0000102", "tt0000103"]);
    }

    #[tokio::test]
    async fn newest_is_empty_when_the_addon_has_no_year_catalog() {
        let cache = Arc::new(ResponseCache::new(Duration::from_secs(3600), 64));
        let cooldown = Arc::new(HostCooldown::default());
        seed(&cache, format!("{BASE}/manifest.json"), MANIFEST.to_owned()).await;
        let page = fetch_shows(
            &reqwest::Client::new(),
            &cache,
            &cooldown,
            BASE,
            &query(Sort::Newest, None),
        )
        .await
        .unwrap();
        assert!(page.items.is_empty());
        assert_eq!(page.next_page, None);
    }

    #[tokio::test]
    async fn plain_lists_page_by_one_and_end_on_an_empty_page() {
        let cache = Arc::new(ResponseCache::new(Duration::from_secs(3600), 64));
        let cooldown = Arc::new(HostCooldown::default());
        let featured = |page| catalog_url(BASE, "movie", &query(Sort::Featured, None), page);
        seed(&cache, featured(1), page_body(1, 49, |_| "Drama")).await;
        seed(&cache, featured(2), r#"{"metas":[]}"#.to_owned()).await;
        let http = reqwest::Client::new();

        let mut q = query(Sort::Featured, None);
        let first = fetch_movies(&http, &cache, &cooldown, BASE, &q)
            .await
            .unwrap();
        assert_eq!(first.items.len(), 49);
        assert_eq!(first.next_page, Some(2));
        q.page = 2;
        let second = fetch_movies(&http, &cache, &cooldown, BASE, &q)
            .await
            .unwrap();
        assert!(second.items.is_empty());
        assert_eq!(second.next_page, None);
    }

    fn pool_entry(id: &str, rating: f32) -> PoolEntry<String> {
        PoolEntry {
            profile: TitleProfile {
                imdb_id: id.into(),
                title: format!("Title {id}"),
                year: Some(2020),
                genres: vec!["Horror".into()],
                rating: Some(rating),
                ..TitleProfile::default()
            },
            sources: FROM_GENRE,
            listed: Vec::new(),
            base_themes: HashSet::new(),
            themes: HashSet::new(),
            facts: Facts::new(
                Some(&wikidata::TitleFacts {
                    editions: Some(5),
                    ..wikidata::TitleFacts::default()
                }),
                &[],
            ),
            fit: None,
            out_from: None,
            undated: false,
            item: id.to_owned(),
        }
    }

    #[test]
    fn overlapping_thin_theme_hit_still_gets_a_lookup_once() {
        let mut hit = (
            FROM_PERSON,
            serde_json::from_str::<CinemetaMeta>(r#"{"id":"tt1","name":"Sintel"}"#).unwrap(),
        );
        assert!(needs_theme_meta(Some(&mut hit), false));
        assert_eq!(hit.0, FROM_PERSON | FROM_THEME);
        assert!(!needs_theme_meta(Some(&mut hit), true));
        hit.1.genres.push("Drama".into());
        assert!(!needs_theme_meta(Some(&mut hit), false));
    }

    #[test]
    fn cached_pool_reranks_without_watched_titles() {
        let pool = SimilarPool {
            seed: TitleProfile {
                imdb_id: "tt0".into(),
                title: "Seed".into(),
                genres: vec!["Horror".into()],
                ..TitleProfile::default()
            },
            seed_themes: Vec::new(),
            seed_facts: None,
            entries: vec![
                pool_entry("tt1", 8.0),
                pool_entry("tt2", 7.0),
                pool_entry("tt3", 6.0),
            ],
            left_out: HashSet::new(),
            opens: None,
            pending: false,
        };
        assert_eq!(
            rank_pool(&pool, &HashSet::new(), 10, None, TODAY),
            ["tt1", "tt2", "tt3"]
        );
        let watched: HashSet<String> = ["tt1".to_owned()].into();
        assert_eq!(rank_pool(&pool, &watched, 10, None, TODAY), ["tt2", "tt3"]);
    }

    #[test]
    fn pool_cache_returns_fresh_pools_and_clears() {
        let cache: PoolCache<String> = PoolCache::default();
        assert!(cache.get("k").is_none());
        let pool = Arc::new(SimilarPool {
            seed: TitleProfile::default(),
            seed_themes: Vec::new(),
            seed_facts: None,
            entries: Vec::new(),
            left_out: HashSet::new(),
            opens: None,
            pending: false,
        });
        cache.put("k".into(), Arc::clone(&pool), PARTIAL_TTL);
        assert!(cache.get("k").is_some());
        cache.inner.lock().unwrap().get_mut("k").unwrap().0 -= PARTIAL_TTL;
        assert!(cache.get("k").is_none());
        cache.put("k".into(), pool, POOL_TTL);
        cache.inner.lock().unwrap().get_mut("k").unwrap().0 -= PARTIAL_TTL;
        assert!(cache.get("k").is_some());
        cache.clear();
        assert!(cache.get("k").is_none());
    }

    #[test]
    fn a_kept_list_page_loses_its_episodes_but_not_the_seasons() {
        let episode = |season: u32, n: u32| serde_json::json!({ "season": season, "episode": n, "overview": "x".repeat(400) });
        let body = serde_json::json!({ "metas": [{
            "id": "tt1", "name": "Long Show", "genres": ["Drama"], "description": " A long story. ",
            "links": [{ "name": "8.1", "category": "imdb" }],
            "videos": [episode(0, 1), episode(1, 1), episode(1, 2), episode(2, 1), episode(2, 2)],
        }, { "id": "tt2", "name": "A Film" }] })
        .to_string();
        let lean = lean_list(body.as_bytes()).unwrap();
        assert!(lean.len() * 5 < body.len());
        let read = |b: &[u8]| -> Vec<ShowSummary> {
            let page: CatalogResponse = serde_json::from_slice(b).unwrap();
            page.metas
                .into_iter()
                .filter_map(meta_to_show_summary)
                .collect()
        };
        let (before, after) = (read(body.as_bytes()), read(&lean));
        assert_eq!(after[0].num_seasons, 2);
        assert_eq!(after[0].synopsis.as_deref(), Some("A long story."));
        assert_eq!(after[1].synopsis, None);
        assert_eq!(format!("{before:?}"), format!("{after:?}"));
        assert!(lean_list(b"<html>").is_none());
    }

    #[test]
    fn a_title_on_two_theme_lists_is_looked_up_first() {
        let list = |ids: &[&str]| ids.iter().map(|i| (*i).to_owned()).collect::<Vec<_>>();
        let merged = merge_lists(&[
            list(&["tt1", "tt2", "tt3", "both"]),
            list(&["tt4", "tt5", "both", "tt6"]),
        ]);
        assert_eq!(merged[..3], ["both", "tt1", "tt4"]);
        assert_eq!(merged.len(), 7);
    }

    #[tokio::test]
    async fn pending_pool_picks_up_themes_found_later() {
        let store = Arc::new(wikidata::FacetStore::new(None, None));
        let mut waiting = pool_entry("tt5", 7.0);
        waiting.facts = None;
        let pool = SimilarPool {
            seed: TitleProfile::default(),
            seed_themes: Vec::new(),
            seed_facts: None,
            entries: vec![pool_entry("tt1", 8.0), waiting],
            left_out: HashSet::new(),
            opens: None,
            pending: true,
        };
        assert!(pool.refreshed(&store).is_none(), "nothing new yet");
        store.remember_for_test("tt5", "Q2137852");
        let fresh = pool.refreshed(&store).unwrap();
        assert!(!fresh.pending);
        let e = fresh
            .entries
            .iter()
            .find(|e| e.profile.imdb_id == "tt5")
            .unwrap();
        assert!(e.facts.as_ref().unwrap().complete() && e.themes.contains("vampire"));
    }

    #[test]
    #[ignore = "offline ranking benchmark, run in release mode"]
    #[allow(clippy::print_stdout)]
    fn offline_ranking_cost() {
        let start = std::time::Instant::now();
        let entries:Vec<_>=(0..250).map(|i|{
            let mut e=pool_entry(&format!("tt{i}"),7.8);
            e.profile.plot=crate::plot::Plot::new("A lone detective searches for missing children in a haunted town near a forest");
            e.profile.directors=vec![format!("Director {}",i%17)];
            e.profile.cast=(0..4).map(|a|format!("Actor {}",(i+a)%61)).collect();
            e.themes.insert("ghost".into());
            e
        }).collect();
        let pool = SimilarPool {
            seed: entries[0].profile.clone(),
            seed_themes: themes::seed_themes(&[], "Ghost", None),
            seed_facts: None,
            entries,
            left_out: HashSet::new(),
            opens: None,
            pending: false,
        };
        let setup = start.elapsed();
        let mut timings = Vec::new();
        for _ in 0..31 {
            let start = std::time::Instant::now();
            let picks = rank_pool(&pool, &HashSet::new(), 20, None, TODAY);
            timings.push(start.elapsed());
            assert_eq!(picks.len(), 20);
        }
        let first = timings.remove(0);
        timings.sort_unstable();
        println!(
            "More Like This (250 candidates, 20 picks) profile setup {setup:?}, first {first:?}, median {:?}, p95 {:?}",
            timings[15], timings[28]
        );
    }

    /// A pool is put together again exactly when it would come out different: a
    /// year or a status is no day, and whatever the lists, the details or the
    /// library say counts in the same order as when a movie was left out.
    #[test]
    fn a_kept_pool_waits_by_the_rule_that_left_a_movie_out() {
        let day = |text: &str| Day::parse(text).unwrap();
        let says = |text: &str| -> Own {
            let release = Release {
                date: Day::parse(text),
                in_the_making: text == "in the making",
            };
            (release, text.get(..4).and_then(|y| y.parse().ok()))
        };
        let today = day("2026-12-24");
        let (list, details, library) = (0, 1, 2);
        // What the row said, who says what since, the last day it waits and the
        // first one it is out.
        for (own, news, eve, out) in [
            ("2027", None, "2026-12-31", "2027-01-01"),
            (
                "2027",
                Some((list, "2026-12-18")),
                "2026-12-17",
                "2026-12-18",
            ),
            (
                "2027",
                Some((details, "2026-12-18")),
                "2026-12-17",
                "2026-12-18",
            ),
            (
                "2027",
                Some((library, "2026-12-18")),
                "2026-12-17",
                "2026-12-18",
            ),
            (
                "2027",
                Some((library, "2027-02-05")),
                "2027-02-04",
                "2027-02-05",
            ),
            (
                "2027",
                Some((list, "2027-01-01")),
                "2026-12-31",
                "2027-01-01",
            ),
            ("2027", Some((details, "2026")), "2026-12-31", "2027-01-01"),
            (
                "in the making",
                Some((list, "2026-12-29")),
                "2026-12-28",
                "2026-12-29",
            ),
            (
                "in the making",
                Some((library, "2026-12-18")),
                "2026-12-17",
                "2026-12-18",
            ),
            (
                "2027-03-05",
                Some((details, "2026-12-29")),
                "2026-12-28",
                "2026-12-29",
            ),
            (
                "2027-03-05",
                Some((details, "in the making")),
                "2027-03-04",
                "2027-03-05",
            ),
            (
                "2026-12-29",
                Some((list, "2027-03-05")),
                "2027-03-04",
                "2027-03-05",
            ),
            (
                "2026-12-29",
                Some((library, "2027-03-05")),
                "2026-12-28",
                "2026-12-29",
            ),
        ] {
            for id in [MovieId::Imdb("tt0000002"), MovieId::Tmdb(2)] {
                let releases = KnownReleases::default();
                releases.link("tt0000002", 2);
                let own = says(own);
                releases.note_list(id, own.0, own.1, today);
                let mut opens = None;
                wait_for(&mut opens, id, own);
                let waiting = opens.unwrap();
                assert!(waiting.still(&releases, today));
                if let Some((from, text)) = news {
                    let (release, year) = says(text);
                    match from {
                        0 => releases.note_list(id, release, year, today),
                        1 => releases.note_details(id, release, year, today),
                        _ => {
                            let from = phoenix_core::ReleaseSource::Unknown;
                            releases.note_saved("tt0000002", (release, year), from, today);
                        }
                    }
                }
                assert!(waiting.still(&releases, day(eve)), "{own:?}, {news:?}");
                assert!(!waiting.still(&releases, day(out)), "{own:?}, {news:?}");
            }
        }
    }

    #[test]
    fn cinemeta_anime_classification_requires_animation_and_japan_first() {
        let parse_summary = |json: &str| {
            let meta: CinemetaMeta = serde_json::from_str(json).unwrap();
            meta_to_show_summary(meta).unwrap()
        };
        // Exact match with genres + Japan first.
        assert!(
            parse_summary(
                r#"{"id":"tt9000001","name":"Anime A","genres":["Animation","Action"],"country":"Japan, United States"}"#
            )
            .likely_anime
        );
        // Mixed case, surrounding whitespace, fallback `genre` field.
        assert!(
            parse_summary(
                r#"{"id":"tt9000002","name":"Anime B","genre":["  aNiMaTiOn "],"country":"  jApAn , France"}"#
            )
            .likely_anime
        );
        // `genres` non-empty takes precedence over `genre` fallback.
        assert!(
            !parse_summary(
                r#"{"id":"tt9000003","name":"Live Action","genres":["Drama"],"genre":["Animation"],"country":"Japan"}"#
            )
            .likely_anime
        );
        // Western animation with Japan second stays visible.
        assert!(
            !parse_summary(
                r#"{"id":"tt9000004","name":"Co-prod","genres":["Animation","Action"],"country":"United States, Japan"}"#
            )
            .likely_anime
        );
        // Leading empty country segment before comma stays visible.
        assert!(
            !parse_summary(
                r#"{"id":"tt9000005","name":"Leading comma","genres":["Animation"],"country":", Japan"}"#
            )
            .likely_anime
        );
        // Partial word match ("Japanese") does not count.
        assert!(
            !parse_summary(
                r#"{"id":"tt9000006","name":"Partial","genres":["Animation"],"country":"Japanese"}"#
            )
            .likely_anime
        );
        // Japanese live-action stays visible.
        assert!(
            !parse_summary(
                r#"{"id":"tt9000007","name":"J-Drama","genres":["Drama","Thriller"],"country":"Japan"}"#
            )
            .likely_anime
        );
        // Missing or empty country/genres stay visible.
        assert!(
            !parse_summary(r#"{"id":"tt9000008","name":"No Country","genres":["Animation"]}"#)
                .likely_anime
        );
        assert!(
            !parse_summary(
                r#"{"id":"tt9000009","name":"Empty Country","genres":["Animation"],"country":"  "}"#
            )
            .likely_anime
        );
        assert!(
            !parse_summary(r#"{"id":"tt9000010","name":"No Genres","country":"Japan"}"#)
                .likely_anime
        );
        // Detail loader preserves the same fact on `Show::summary` without dropping the show.
        let detail = parse_show_json(
            r#"{"meta":{"id":"tt9000011","name":"Anime Detail","genres":["Animation"],"country":"Japan"}}"#,
        )
        .unwrap();
        assert!(detail.summary.likely_anime);
    }

    #[tokio::test]
    async fn cinemeta_fetch_shows_filters_before_limit_and_bridges_hidden_pages() {
        let cache = Arc::new(ResponseCache::new(Duration::from_secs(3600), 64));
        let cooldown = Arc::new(HostCooldown::default());
        let http = reqwest::Client::new();

        let top = |page: u32| catalog_url(BASE, "series", &query(Sort::Popular, None), page);
        let page1 = r#"{"metas":[
            {"id":"tt9100001","name":"Anime 1","genres":["Animation","Action"],"country":"Japan"},
            {"id":"tt9100002","name":"Anime 2","genres":["Animation"],"country":"Japan, United States"},
            {"id":"tt9100003","name":"Co-prod Cartoon","genres":["Animation"],"country":"United States, Japan"},
            {"id":"tt9100004","name":"J-Drama","genres":["Drama"],"country":"Japan"}
        ]}"#;
        let page2 = r#"{"metas":[
            {"id":"tt9100005","name":"Anime 3","genres":["Animation"],"country":"Japan"}
        ]}"#;
        let page3 = r#"{"metas":[
            {"id":"tt9100006","name":"Visible 3","genres":["Drama"],"country":"United Kingdom"}
        ]}"#;
        let page4 = r#"{"metas":[]}"#;
        seed(&cache, top(1), page1.to_owned()).await;
        seed(&cache, top(2), page2.to_owned()).await;
        seed(&cache, top(3), page3.to_owned()).await;
        seed(&cache, top(4), page4.to_owned()).await;
        let search_q = ListQuery {
            keywords: Some("Anime 1".into()),
            hide_anime: true,
            ..ListQuery::default()
        };
        seed(
            &cache,
            catalog_url(BASE, "series", &search_q, 1),
            page1.to_owned(),
        )
        .await;

        // 2 hidden ahead of 2 eligible with limit 2.
        let on = fetch_shows(
            &http,
            &cache,
            &cooldown,
            BASE,
            &ListQuery {
                limit: 2,
                hide_anime: true,
                ..ListQuery::default()
            },
        )
        .await
        .unwrap();
        let on_ids: Vec<&str> = on.items.iter().map(|s| s.imdb_id.as_str()).collect();
        assert_eq!(on_ids, ["tt9100003", "tt9100004"]);
        assert_eq!(on.filtered_out, 2);
        assert_eq!(on.scanned_pages, 1);
        assert_eq!(on.next_page, Some(2));

        // Switching off restores the original top 2 anime.
        let off = fetch_shows(
            &http,
            &cache,
            &cooldown,
            BASE,
            &ListQuery {
                limit: 2,
                hide_anime: false,
                ..ListQuery::default()
            },
        )
        .await
        .unwrap();
        let off_ids: Vec<&str> = off.items.iter().map(|s| s.imdb_id.as_str()).collect();
        assert_eq!(off_ids, ["tt9100001", "tt9100002"]);

        // Hidden-only page 2 bridges forward to visible page 3.
        let bridged = fetch_shows(
            &http,
            &cache,
            &cooldown,
            BASE,
            &ListQuery {
                page: 2,
                hide_anime: true,
                ..ListQuery::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(
            bridged
                .items
                .iter()
                .map(|s| s.imdb_id.as_str())
                .collect::<Vec<_>>(),
            ["tt9100006"]
        );
        assert_eq!(bridged.scanned_pages, 2);
        assert_eq!(bridged.filtered_out, 1);
        assert_eq!(bridged.next_page, Some(4));

        // Direct search preserves the same anime ID even when hide_anime is on.
        let searched = fetch_shows(&http, &cache, &cooldown, BASE, &search_q)
            .await
            .unwrap();
        assert!(searched.items.iter().any(|s| s.imdb_id == "tt9100001"));

        // Movies are never filtered even when Animation + Japan.
        let movie_url = catalog_url(BASE, "movie", &query(Sort::Popular, None), 1);
        seed(&cache, movie_url, page1.to_owned()).await;
        let movies = fetch_movies(
            &http,
            &cache,
            &cooldown,
            BASE,
            &ListQuery {
                limit: 2,
                hide_anime: true,
                ..ListQuery::default()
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
            ["tt9100001", "tt9100002"]
        );
    }

    #[tokio::test]
    async fn cinemeta_fetch_shows_caps_hidden_scan_stops_on_repeat_and_surfaces_errors() {
        let cache = Arc::new(ResponseCache::new(Duration::from_secs(3600), 64));
        let cooldown = Arc::new(HostCooldown::default());
        let http = reqwest::Client::new();
        let feat = |page: u32| catalog_url(BASE, "series", &query(Sort::Featured, None), page);
        for p in 1..=4u32 {
            let body = format!(
                r#"{{"metas":[{{"id":"tt920000{p}","name":"Anime {p}","genres":["Animation"],"country":"Japan"}}]}}"#
            );
            seed(&cache, feat(p), body).await;
        }
        // 4 hidden-only pages -> stops at MAX_BROWSE_SCAN_PAGES with next_page = Some(4).
        let capped = fetch_shows(
            &http,
            &cache,
            &cooldown,
            BASE,
            &ListQuery {
                sort: Sort::Featured,
                page: 1,
                hide_anime: true,
                ..ListQuery::default()
            },
        )
        .await
        .unwrap();
        assert!(capped.items.is_empty());
        assert_eq!(capped.scanned_pages, crate::MAX_BROWSE_SCAN_PAGES);
        assert_eq!(capped.filtered_out, 3);
        assert_eq!(capped.next_page, Some(4));

        // Repeated raw anime page stops with next_page = None.
        let rep_q = query(Sort::Popular, Some("Animation"));
        let rep_body = r#"{"metas":[{"id":"tt9300001","name":"Loop","genres":["Animation"],"country":"Japan"}]}"#;
        seed(
            &cache,
            catalog_url(BASE, "series", &rep_q, 1),
            rep_body.to_owned(),
        )
        .await;
        seed(
            &cache,
            catalog_url(BASE, "series", &rep_q, 2),
            rep_body.to_owned(),
        )
        .await;
        let stopped = fetch_shows(
            &http,
            &cache,
            &cooldown,
            BASE,
            &ListQuery {
                genre: Some("Animation".into()),
                hide_anime: true,
                ..ListQuery::default()
            },
        )
        .await
        .unwrap();
        assert!(stopped.items.is_empty());
        assert_eq!(stopped.next_page, None);

        // True end: hidden page 1 followed by empty page 2 ends with next_page = None.
        let end_q = query(Sort::Popular, Some("Crime"));
        seed(
            &cache,
            catalog_url(BASE, "series", &end_q, 1),
            r#"{"metas":[{"id":"tt9300002","name":"Only Anime","genres":["Animation"],"country":"Japan"}]}"#.to_owned(),
        )
        .await;
        seed(
            &cache,
            catalog_url(BASE, "series", &end_q, 2),
            r#"{"metas":[]}"#.to_owned(),
        )
        .await;
        let ended = fetch_shows(
            &http,
            &cache,
            &cooldown,
            BASE,
            &ListQuery {
                genre: Some("Crime".into()),
                hide_anime: true,
                ..ListQuery::default()
            },
        )
        .await
        .unwrap();
        assert!(ended.items.is_empty());
        assert_eq!(ended.filtered_out, 1);
        assert_eq!(ended.next_page, None);

        // Error on page 2 after hidden-only page 1 returns Err instead of silent empty.
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let resp = if req.contains("skip=50") {
                    "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 4\r\nConnection: close\r\n\r\nboom".to_owned()
                } else {
                    let b = r#"{"metas":[{"id":"tt9400001","name":"Anime","genres":["Animation"],"country":"Japan"}]}"#;
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}",
                        b.len()
                    )
                };
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });
        let err_base = format!("http://{addr}");
        let err_cache = Arc::new(ResponseCache::new(Duration::from_secs(60), 16));
        let err_cd = Arc::new(HostCooldown::default());
        let res = fetch_shows(
            &http,
            &err_cache,
            &err_cd,
            &err_base,
            &ListQuery {
                hide_anime: true,
                ..ListQuery::default()
            },
        )
        .await;
        server.abort();
        assert!(
            res.is_err(),
            "page 2 failure after hidden page 1 must error"
        );
    }

    #[test]
    fn similar_show_pool_filters_anime_before_limit_and_restores_when_off() {
        let entry = |id: &str, rating: f32, anime: bool| PoolEntry {
            profile: TitleProfile {
                imdb_id: id.into(),
                title: format!("Show {id}"),
                year: Some(2022),
                genres: vec!["Animation".into(), "Action".into()],
                rating: Some(rating),
                ..TitleProfile::default()
            },
            sources: FROM_GENRE,
            listed: Vec::new(),
            base_themes: HashSet::new(),
            themes: HashSet::new(),
            facts: Facts::new(
                Some(&wikidata::TitleFacts {
                    editions: Some(5),
                    ..wikidata::TitleFacts::default()
                }),
                &[],
            ),
            fit: None,
            out_from: None,
            undated: false,
            item: ShowSummary {
                imdb_id: id.into(),
                title: format!("Show {id}"),
                year: Some(2022),
                num_seasons: 1,
                rating: Some(rating),
                images: phoenix_core::Images::default(),
                synopsis: None,
                likely_anime: anime,
            },
        };
        let pool = SimilarPool {
            seed: TitleProfile {
                imdb_id: "tt0".into(),
                title: "Seed Anime".into(),
                genres: vec!["Animation".into(), "Action".into()],
                ..TitleProfile::default()
            },
            seed_themes: Vec::new(),
            seed_facts: None,
            entries: vec![
                entry("tt1", 9.5, true),
                entry("tt2", 9.0, true),
                entry("tt3", 8.0, false),
                entry("tt4", 7.5, false),
            ],
            left_out: HashSet::new(),
            opens: None,
            pending: false,
        };
        let on_prefs = similar::SimilarPreferences {
            hide_anime: true,
            ..similar::SimilarPreferences::default()
        };
        let off_prefs = similar::SimilarPreferences {
            hide_anime: false,
            ..similar::SimilarPreferences::default()
        };
        let on: Vec<String> = rank_pool(&pool, &HashSet::new(), 2, Some(&on_prefs), TODAY)
            .into_iter()
            .map(|s| s.imdb_id)
            .collect();
        assert_eq!(on, ["tt3", "tt4"]);
        let off: Vec<String> = rank_pool(&pool, &HashSet::new(), 2, Some(&off_prefs), TODAY)
            .into_iter()
            .map(|s| s.imdb_id)
            .collect();
        assert_eq!(off, ["tt1", "tt2"]);
    }

    #[tokio::test]
    async fn cinemeta_fetch_shows_respects_caller_scan_budget_and_reports_raw_ids() {
        let cache = Arc::new(ResponseCache::new(Duration::from_secs(3600), 64));
        let cooldown = Arc::new(HostCooldown::default());
        let http = reqwest::Client::new();
        let top = |page: u32| catalog_url(BASE, "series", &query(Sort::Popular, None), page);
        for p in 1..=3u32 {
            let body = format!(
                r#"{{"metas":[{{"id":"tt950000{p}","name":"Anime {p}","genres":["Animation"],"country":"Japan"}}]}}"#
            );
            seed(&cache, top(p), body).await;
        }
        let one = fetch_shows(
            &http,
            &cache,
            &cooldown,
            BASE,
            &ListQuery {
                page: 1,
                hide_anime: true,
                max_scan_pages: 1,
                ..ListQuery::default()
            },
        )
        .await
        .unwrap();
        assert!(one.items.is_empty());
        assert_eq!(one.scanned_pages, 1);
        assert_eq!(one.next_page, Some(2));
        assert_eq!(one.raw_ids, ["tt9500001"]);

        let two = fetch_shows(
            &http,
            &cache,
            &cooldown,
            BASE,
            &ListQuery {
                page: 2,
                hide_anime: true,
                max_scan_pages: 2,
                ..ListQuery::default()
            },
        )
        .await
        .unwrap();
        assert!(two.items.is_empty());
        assert_eq!(two.scanned_pages, 2);
        assert_eq!(two.next_page, Some(4));
        assert_eq!(two.raw_ids, ["tt9500002", "tt9500003"]);
    }
}
