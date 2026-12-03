//! Cinemeta (`v3-cinemeta.strem.io`) fresh catalog & metadata client.
//!
//! Provides up-to-date trending, top-rated, genre-filtered, and searchable
//! movies and TV series backed by IMDb/TMDB/Trakt metadata.

use crate::cache::{HostCooldown, ResponseCache};
use crate::similar::{self, Candidate, FROM_GENRE, FROM_PERSON, FROM_TITLE, TitleProfile};
use crate::{CatalogError, Genre, ListQuery, Page, Section, Sort};
use phoenix_core::{Episode, Images, Movie, Show, ShowSummary};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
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
    #[serde(default)]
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
            let trimmed = name.trim();
            if !trimmed.is_empty() && !out.iter().any(|existing: &String| existing == trimmed) {
                out.push(trimmed.to_owned());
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

/// Puts one batch of the `year` ("Newest") catalog in newest-first order.
///
/// That catalog is only roughly ordered (by release date, with stragglers a
/// year or more off), so its pages show e.g. a 2025 title among 2026 ones. A
/// stable sort by the year the card shows, then by release date, fixes the
/// order within each batch; titles already on screen never move.
fn sort_newest_first(metas: &mut [CinemetaMeta]) {
    metas.sort_by_cached_key(|m| {
        let year = parse_year(m.year.as_ref(), m.release_info.as_deref()).unwrap_or(0);
        // ISO 8601 dates sort as text; a missing date ends its year's run.
        let released = m
            .released
            .as_deref()
            .map(|d| d.get(..10).unwrap_or(d).to_owned());
        std::cmp::Reverse((year, released))
    });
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

pub(crate) fn meta_to_movie(m: CinemetaMeta) -> Option<Movie> {
    let imdb_id = meta_imdb_id(&m)?;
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
    let year = parse_year(m.year.as_ref(), m.release_info.as_deref());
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

pub(crate) fn meta_to_show_summary(m: CinemetaMeta) -> Option<ShowSummary> {
    let imdb_id = meta_imdb_id(&m)?;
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
        images: Images { poster, fanart },
    })
}

fn meta_to_show(m: CinemetaMeta) -> Option<Show> {
    let imdb_id = meta_imdb_id(&m)?;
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
            images: Images { poster, fanart },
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
/// Newest + genre: catalog pages fetched at once while scanning.
const NEWEST_GENRE_BATCH: u32 = 4;
/// Newest + genre: one call stops scanning once it has this many matches...
const NEWEST_GENRE_MIN_ITEMS: usize = 24;
/// ...or after this many catalog pages (rare genres; the next call goes on).
const NEWEST_GENRE_MAX_PAGES: u32 = 24;

/// The genre filter of a list query, as the catalog's key (`None` = all).
fn list_genre(query: &ListQuery) -> Option<String> {
    query
        .genre
        .as_deref()
        .map(str::trim)
        .filter(|g| !g.is_empty() && !g.eq_ignore_ascii_case("all"))
        .map(normalize_genre)
}

/// The search text of a list query, if any.
fn list_keywords(query: &ListQuery) -> Option<&str> {
    query
        .keywords
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Newest + genre: the `year` catalog only takes a year as its `genre`, so
/// the genre is filtered on our side instead.
fn filters_genre_locally(query: &ListQuery) -> bool {
    query.sort == Sort::Newest && list_keywords(query).is_none() && list_genre(query).is_some()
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
        Sort::Popular => ("top", list_genre(query)),
        Sort::Featured => ("imdbRating", list_genre(query)),
        // `year` wants a year as its genre; a real genre returns nothing.
        Sort::Newest => ("year", None),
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

async fn fetch_cached_bytes(
    http: &reqwest::Client,
    cache: &ResponseCache,
    cooldown: &HostCooldown,
    url: &str,
    ttl: Duration,
    timeout: Option<Duration>,
) -> Result<Arc<[u8]>, CatalogError> {
    cache
        .get_or_fetch_with_ttl(url, ttl, || async {
            let host = HostCooldown::host_key(url);
            if let Some(ref h) = host
                && let Some(rem) = cooldown.remaining_secs(h)
            {
                return Err(CatalogError::Upstream(format!(
                    "{h}: rate-limited (cooldown {rem}s)"
                )));
            }
            let mut req = http.get(url);
            if let Some(t) = timeout {
                req = req.timeout(t);
            }
            let resp = req.send().await?;
            let status = resp.status();
            if let Some(ref h) = host {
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
        })
        .await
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
    let body = fetch_cached_bytes(http, cache, cooldown, url, CATALOG_LIST_TTL, None).await?;
    let parsed: CatalogResponse = serde_json::from_slice(&body)?;
    Ok(parsed.metas)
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
    if filters_genre_locally(query) {
        return fetch_newest_in_genre(http, cache, cooldown, base, kind, query, convert).await;
    }
    let page = query.page.max(1);
    let url = catalog_url(base, kind, query, page);
    let mut metas = fetch_catalog_metas(http, cache, cooldown, &url).await?;
    if query.sort == Sort::Newest && list_keywords(query).is_none() {
        sort_newest_first(&mut metas);
    }
    // Search has a single page; an empty page ends the list.
    let next_page = (!metas.is_empty() && list_keywords(query).is_none()).then_some(page + 1);
    let limit = usize::try_from(query.limit).unwrap_or(usize::MAX);
    let items = metas.into_iter().filter_map(convert).take(limit).collect();
    Ok(Page { items, next_page })
}

/// Newest titles in one genre: scans the `year` catalog from `query.page` on
/// and keeps the titles in that genre. Returns once it has
/// [`NEWEST_GENRE_MIN_ITEMS`], after [`NEWEST_GENRE_MAX_PAGES`] catalog pages,
/// or at the end of the catalog; `next_page` is the first page not scanned,
/// so pages never overlap.
async fn fetch_newest_in_genre<T>(
    http: &reqwest::Client,
    cache: &Arc<ResponseCache>,
    cooldown: &Arc<HostCooldown>,
    base: &str,
    kind: &'static str,
    query: &ListQuery,
    convert: fn(CinemetaMeta) -> Option<T>,
) -> Result<Page<T>, CatalogError> {
    let Some(wanted) = list_genre(query) else {
        return Ok(Page {
            items: Vec::new(),
            next_page: None,
        });
    };
    let first = query.page.max(1);
    let stop = first.saturating_add(NEWEST_GENRE_MAX_PAGES);
    let mut next = first;
    let mut seen = HashSet::new();
    let mut kept: Vec<CinemetaMeta> = Vec::new();
    let finish = |mut kept: Vec<CinemetaMeta>, next_page| {
        sort_newest_first(&mut kept);
        Page {
            items: kept.into_iter().filter_map(convert).collect(),
            next_page,
        }
    };

    while next < stop {
        let batch_end = next.saturating_add(NEWEST_GENRE_BATCH).min(stop);
        let mut set = tokio::task::JoinSet::new();
        for page in next..batch_end {
            let url = catalog_url(base, kind, query, page);
            let http = http.clone();
            let cache = Arc::clone(cache);
            let cooldown = Arc::clone(cooldown);
            set.spawn(async move {
                let res = fetch_catalog_metas(&http, &cache, &cooldown, &url).await;
                (page, res)
            });
        }
        let mut results = Vec::new();
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok(r) => results.push(r),
                Err(e) => return Err(CatalogError::Upstream(format!("catalog task: {e}"))),
            }
        }
        results.sort_by_key(|(page, _)| *page);

        for (page, res) in results {
            let metas = match res {
                Ok(m) => m,
                // Keep what we have; the next call retries from this page.
                Err(_) if !kept.is_empty() => return Ok(finish(kept, Some(page))),
                Err(e) => return Err(e),
            };
            if metas.is_empty() {
                return Ok(finish(kept, None));
            }
            for meta in metas {
                let in_genre = meta
                    .genres
                    .iter()
                    .chain(&meta.genre)
                    .any(|g| normalize_genre(g) == wanted);
                if !in_genre {
                    continue;
                }
                if let Some(id) = meta_imdb_id(&meta)
                    && !seen.insert(id)
                {
                    continue;
                }
                kept.push(meta);
            }
            next = page + 1;
        }
        if kept.len() >= NEWEST_GENRE_MIN_ITEMS {
            break;
        }
    }
    Ok(finish(kept, Some(next)))
}

pub(crate) async fn fetch_movie(
    http: &reqwest::Client,
    cache: &ResponseCache,
    cooldown: &HostCooldown,
    base: &str,
    imdb_id: &str,
) -> Result<Movie, CatalogError> {
    let url = format!("{base}/meta/movie/{imdb_id}.json");
    let body = fetch_cached_bytes(http, cache, cooldown, &url, MOVIE_META_TTL, None).await?;
    let parsed: MetaResponse = serde_json::from_slice(&body)?;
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
    fetch_list(
        http,
        cache,
        cooldown,
        base,
        "series",
        query,
        meta_to_show_summary,
    )
    .await
}

pub(crate) async fn fetch_show(
    http: &reqwest::Client,
    cache: &ResponseCache,
    cooldown: &HostCooldown,
    base: &str,
    imdb_id: &str,
) -> Result<Show, CatalogError> {
    let url = format!("{base}/meta/series/{imdb_id}.json");
    let body = fetch_cached_bytes(http, cache, cooldown, &url, SHOW_META_TTL, None).await?;
    let parsed: MetaResponse = serde_json::from_slice(&body)?;
    parsed
        .meta
        .and_then(meta_to_show)
        .ok_or(CatalogError::NotFound)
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
        year: parse_year(m.year.as_ref(), m.release_info.as_deref()),
        genres: genres.iter().map(|g| normalize_genre(g)).collect(),
        rating: parse_rating(m.imdb_rating.as_ref()),
        popularity,
        directors: clean_names(m.director.clone()),
        writers: clean_names(m.writer.clone()),
        cast: clean_names(m.cast.clone()),
        countries,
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
const MAX_HYDRATE: usize = 10;
/// Max concurrent `/meta` hydrations inside `similar_titles`.
const SIMILAR_HYDRATE_CONCURRENCY: usize = 6;

/// A catalog body's metas; any failure is logged and yields an empty list so
/// one dead candidate source never breaks the whole rail.
pub(crate) async fn get_metas(
    http: reqwest::Client,
    cache: Arc<ResponseCache>,
    cooldown: Arc<HostCooldown>,
    url: String,
) -> Vec<CinemetaMeta> {
    let res = async {
        let body = fetch_cached_bytes(
            &http,
            &cache,
            &cooldown,
            &url,
            CATALOG_LIST_TTL,
            Some(SIMILAR_TIMEOUT),
        )
        .await?;
        let parsed: CatalogResponse = serde_json::from_slice(&body)?;
        Ok::<_, CatalogError>(parsed.metas)
    }
    .await;
    res.unwrap_or_else(|e| {
        tracing::debug!(%url, error = %e, "similar: candidate source failed");
        Vec::new()
    })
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
    let body = fetch_cached_bytes(
        http,
        cache,
        cooldown,
        &url,
        meta_ttl(kind),
        Some(SIMILAR_TIMEOUT),
    )
    .await?;
    let parsed: MetaResponse = serde_json::from_slice(&body)?;
    parsed.meta.ok_or(CatalogError::NotFound)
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
    // Every genre of the seed (not just the first), two pages for the primary one.
    for (i, g) in seed.genres.iter().take(3).enumerate() {
        let g = encode_segment(g);
        urls.push(CandidateUrl {
            flag: FROM_GENRE,
            url: format!("{base}/catalog/{kind}/top/genre={g}.json"),
            search: false,
        });
        if i == 0 {
            urls.push(CandidateUrl {
                flag: FROM_GENRE,
                url: format!("{base}/catalog/{kind}/top/genre={g}&skip=50.json"),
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

/// "More Like This" for a movie (`kind = "movie"`) or show (`kind = "series"`):
/// gathers candidates from several Cinemeta queries in parallel, hydrates thin
/// search hits, and ranks them with `similar::rank_similar`.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn similar_titles<T>(
    http: &reqwest::Client,
    cache: &Arc<ResponseCache>,
    cooldown: &Arc<HostCooldown>,
    base: &str,
    kind: &'static str,
    seed_id: &str,
    limit: usize,
    convert: fn(CinemetaMeta) -> Option<T>,
) -> Result<Vec<T>, CatalogError> {
    let seed_meta = get_meta(http, cache, cooldown, base, kind, seed_id).await?;
    let seed = meta_profile(&seed_meta).ok_or(CatalogError::NotFound)?;

    let mut set = tokio::task::JoinSet::new();
    for src in candidate_urls(base, kind, &seed) {
        let http = http.clone();
        let cache = Arc::clone(cache);
        let cooldown = Arc::clone(cooldown);
        set.spawn(async move {
            let mut metas = get_metas(http, cache, cooldown, src.url).await;
            if src.search {
                metas.truncate(SEARCH_TAKE);
            }
            (src.flag, metas)
        });
    }

    // Merge by IMDb id, OR-ing source flags and keeping the richest meta.
    let mut pool: HashMap<String, (u8, CinemetaMeta)> = HashMap::new();
    let mut thin: Vec<(u8, usize, String)> = Vec::new();
    while let Some(joined) = set.join_next().await {
        let Ok((flag, metas)) = joined else { continue };
        for (rank, meta) in metas.into_iter().enumerate() {
            let Some(id) = meta_imdb_id(&meta) else {
                continue;
            };
            if id == seed.imdb_id {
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

    // Hydrate the best thin search hits (people/title searches return only
    // id/name/poster) so they can be scored on genres, rating and credits.
    // Person hits first, then by search rank; skip titles *about* a seed person.
    thin.sort_by_key(|(flag, rank, _)| (u8::from(*flag != FROM_PERSON), *rank));
    let seed_people = similar::seed_people_lower(&seed);
    let to_hydrate: Vec<String> = thin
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
    let mut hydrate = tokio::task::JoinSet::new();
    for id in to_hydrate {
        let http = http.clone();
        let cache = Arc::clone(cache);
        let cooldown = Arc::clone(cooldown);
        let base = base.to_owned();
        let sem = Arc::clone(&sem);
        hydrate.spawn(async move {
            let _permit = sem.acquire_owned().await.ok();
            (
                get_meta(&http, &cache, &cooldown, &base, kind, &id).await,
                id,
            )
        });
    }
    while let Some(joined) = hydrate.join_next().await {
        let Ok((Ok(full), id)) = joined else { continue };
        if let Some((_, existing)) = pool.get_mut(&id) {
            *existing = full;
        }
    }

    let candidates: Vec<Candidate<T>> = pool
        .into_values()
        .filter_map(|(sources, meta)| {
            let profile = meta_profile(&meta)?;
            let item = convert(meta)?;
            Some(Candidate {
                profile,
                sources,
                item,
            })
        })
        .collect();
    tracing::debug!(seed = %seed.imdb_id, pool = candidates.len(), "similar: ranking");
    Ok(similar::rank_similar(&seed, candidates, limit))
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

    const BASE: &str = "https://catalog.example.test";

    fn query(sort: Sort, genre: Option<&str>) -> ListQuery {
        ListQuery {
            sort,
            genre: genre.map(str::to_owned),
            ..ListQuery::default()
        }
    }

    #[test]
    fn each_sort_reads_its_own_catalog() {
        let url = |sort, page| catalog_url(BASE, "movie", &query(sort, None), page);
        assert_eq!(
            url(Sort::Popular, 1),
            format!("{BASE}/catalog/movie/top.json")
        );
        assert_eq!(
            url(Sort::Newest, 1),
            format!("{BASE}/catalog/movie/year.json")
        );
        assert_eq!(
            url(Sort::Featured, 3),
            format!("{BASE}/catalog/movie/imdbRating/skip=100.json")
        );
    }

    #[test]
    fn newest_never_sends_a_genre_the_year_catalog_rejects() {
        // `year/genre=Action` returns nothing upstream: the genre is filtered locally.
        let q = query(Sort::Newest, Some("action"));
        assert!(filters_genre_locally(&q));
        assert_eq!(
            catalog_url(BASE, "series", &q, 2),
            format!("{BASE}/catalog/series/year/skip=50.json")
        );
        let popular = query(Sort::Popular, Some("science fiction"));
        assert!(!filters_genre_locally(&popular));
        assert_eq!(
            catalog_url(BASE, "movie", &popular, 1),
            format!("{BASE}/catalog/movie/top/genre=Sci-Fi.json")
        );
        assert!(!filters_genre_locally(&query(Sort::Newest, Some("All"))));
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

    fn newest_url(page: u32) -> String {
        catalog_url(BASE, "movie", &query(Sort::Newest, None), page)
    }

    #[tokio::test]
    async fn newest_in_a_rare_genre_scans_until_the_catalog_ends() {
        let cache = Arc::new(ResponseCache::new(Duration::from_secs(3600), 64));
        let cooldown = Arc::new(HostCooldown::default());
        // Westerns: id 20 on page 1, id 20 again (repeat) and id 130 on page 3.
        let western = |i| {
            if i == 20 || i == 130 {
                "Western"
            } else {
                "Drama"
            }
        };
        seed(&cache, newest_url(1), page_body(1, 50, western)).await;
        seed(&cache, newest_url(2), page_body(51, 50, western)).await;
        let mut p3 = page_body(101, 50, western);
        p3 = p3
            .replacen("tt0000101", "tt0000020", 2)
            .replacen(r#"["Drama"]"#, r#"["Western"]"#, 1);
        seed(&cache, newest_url(3), p3).await;
        seed(&cache, newest_url(4), r#"{"metas":[]}"#.to_owned()).await;

        let q = query(Sort::Newest, Some("western"));
        let page = fetch_movies(&reqwest::Client::new(), &cache, &cooldown, BASE, &q)
            .await
            .unwrap();
        let ids: Vec<&str> = page.items.iter().map(|m| m.imdb_id.as_str()).collect();
        assert_eq!(ids, ["tt0000020", "tt0000130"]);
        assert_eq!(page.next_page, None);
    }

    #[tokio::test]
    async fn newest_in_a_common_genre_stops_after_one_batch() {
        let cache = Arc::new(ResponseCache::new(Duration::from_secs(3600), 64));
        let cooldown = Arc::new(HostCooldown::default());
        let half = |i| if i % 2 == 0 { "Action" } else { "Comedy" };
        for page in 5..9 {
            seed(&cache, newest_url(page), page_body(page * 100, 50, half)).await;
        }

        let mut q = query(Sort::Newest, Some("Action"));
        q.page = 5;
        let page = fetch_movies(&reqwest::Client::new(), &cache, &cooldown, BASE, &q)
            .await
            .unwrap();
        assert_eq!(page.items.len(), 4 * 25);
        assert!(page.items.iter().all(|m| m.genres == ["Action"]));
        // Pages 5-8 were read; the next call starts at 9 (no overlap, no gap).
        assert_eq!(page.next_page, Some(9));
    }

    /// A `year` catalog page in the catalog's loose order: (id, year, released).
    fn dated_page(titles: &[(u32, u16, Option<&str>)]) -> String {
        let metas: Vec<String> = titles
            .iter()
            .map(|(i, year, released)| {
                let released = released.map_or(String::new(), |d| format!(r#","released":"{d}T00:00:00.000Z""#));
                format!(
                    r#"{{"id":"tt{i:07}","imdb_id":"tt{i:07}","name":"Open Film {i}","year":{year},"genres":["Crime"]{released}}}"#
                )
            })
            .collect();
        format!(r#"{{"metas":[{}]}}"#, metas.join(","))
    }

    /// Loose order as the catalog sends it: a 2025 straggler first, two 2026
    /// titles in the wrong release order, one 2026 title without a date, and
    /// two titles with the same year and date (must keep catalog order).
    const LOOSE: [(u32, u16, Option<&str>); 6] = [
        (1, 2025, Some("2025-12-01")),
        (2, 2026, Some("2026-01-10")),
        (3, 2026, None),
        (4, 2026, Some("2026-03-05")),
        (5, 2024, Some("2024-06-01")),
        (6, 2024, Some("2024-06-01")),
    ];
    const NEWEST_FIRST: [&str; 6] = [
        "tt0000004",
        "tt0000002",
        "tt0000003",
        "tt0000001",
        "tt0000005",
        "tt0000006",
    ];

    #[tokio::test]
    async fn newest_pages_come_newest_first() {
        let cache = Arc::new(ResponseCache::new(Duration::from_secs(3600), 64));
        let cooldown = Arc::new(HostCooldown::default());
        seed(&cache, newest_url(1), dated_page(&LOOSE)).await;
        let page = fetch_movies(
            &reqwest::Client::new(),
            &cache,
            &cooldown,
            BASE,
            &query(Sort::Newest, None),
        )
        .await
        .unwrap();
        let ids: Vec<&str> = page.items.iter().map(|m| m.imdb_id.as_str()).collect();
        assert_eq!(ids, NEWEST_FIRST);
    }

    #[tokio::test]
    async fn newest_in_a_genre_comes_newest_first() {
        let cache = Arc::new(ResponseCache::new(Duration::from_secs(3600), 64));
        let cooldown = Arc::new(HostCooldown::default());
        seed(&cache, newest_url(1), dated_page(&LOOSE)).await;
        seed(&cache, newest_url(2), r#"{"metas":[]}"#.to_owned()).await;
        let page = fetch_movies(
            &reqwest::Client::new(),
            &cache,
            &cooldown,
            BASE,
            &query(Sort::Newest, Some("Crime")),
        )
        .await
        .unwrap();
        let ids: Vec<&str> = page.items.iter().map(|m| m.imdb_id.as_str()).collect();
        assert_eq!(ids, NEWEST_FIRST);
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
}
