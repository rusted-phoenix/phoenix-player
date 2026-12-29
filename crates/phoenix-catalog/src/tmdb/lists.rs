//! Browse lists, search, discovery listings and the Home rails on TMDB.

use super::Details;
use super::map::{self, FromDetails};
use super::studios::{self, StudioIds};
use super::theme_filters::theme_ids;
use super::{LIST_TTL, TmdbProvider, kind_of, rows};
use crate::titles::{FoundTitle, rate, tmdb_fame};
use crate::{
    CatalogError, DiscoverSource, Genre, ListQuery, Page, ProfiledTitle, Section, Sort, Title,
    discover,
};
use phoenix_core::{ContentKind, Movie};
use phoenix_tmdb::{Kind, ListItem, PersonCredits, PersonHit, genres, urls};
use std::sync::Arc;
use std::time::Duration;

/// Search hits kept per search (as Cinemeta's thin search results).
const SEARCH_TAKE: usize = 10;
/// A person's best-known titles added to a search.
const PERSON_TAKE: usize = 20;
/// Votes a title needs for "Top rated" (`Sort::Featured`).
const FEATURED_VOTES: u32 = 1000;
/// How long a title must have been out for the all-time and decade "Top
/// rated" lists (live, 2026-12-20: 2026 releases at 8.8-8.9 led the list).
const FEATURED_SETTLE_SECS: i64 = 365 * 86_400;
/// "Top rated" within one year: fewer titles have had time to gather votes.
const FEATURED_YEAR_VOTES: u32 = 300;
/// Votes a movie needs for "Top rated" (well-voted all-time greats).
pub(crate) const TOP_RATED_VOTES: u32 = 5000;
/// Votes a new release needs (keeps out obscure titles).
const NEW_RELEASE_VOTES: u32 = 20;
/// Votes a title of a theme needs for `Sort::Popular`: a small theme would open
/// on things nobody knows (live, 2026-12-26: 12 of the first 20 silent films
/// were city views of 1920).
const THEME_VOTES: u32 = 10;
/// Oldest movies: well-known enough to lead the list (live, 2026-12-20: the
/// list opens with The Birth of a Nation, Caligari, Nosferatu).
const OLDEST_MOVIE_VOTES: u32 = 300;
/// Oldest series (opens with I Love Lucy, Gunsmoke, Alfred Hitchcock Presents).
const OLDEST_TV_VOTES: u32 = 100;
/// Person credits change rarely.
const PERSON_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
/// TMDB serves at most this many pages of a list.
const MAX_PAGES: u32 = 500;

/// `YYYY-MM-DD` (UTC) of a Unix time.
pub(crate) fn ymd(unix: i64) -> String {
    let z = unix.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

/// The genre filter of a query (`None` = all).
fn query_genre(q: &ListQuery) -> Option<&str> {
    q.genre
        .as_deref()
        .map(str::trim)
        .filter(|g| !g.is_empty() && !g.eq_ignore_ascii_case("all"))
}

/// A browse year filter: one calendar year or a decade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum YearRange {
    /// One calendar year.
    Year(u16),
    /// Ten years from this one (`2010` = 2010–2019).
    Decade(u16),
}

impl YearRange {
    /// `"2024"` or `"2010s"`; anything else is no filter.
    pub(crate) fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let digits = |d: &str| d.len() == 4 && d.bytes().all(|b| b.is_ascii_digit());
        if let Some(d) = s.strip_suffix('s').filter(|d| digits(d)) {
            let y: u16 = d.parse().ok()?;
            return (y % 10 == 0).then_some(Self::Decade(y));
        }
        digits(s).then(|| s.parse().ok().map(Self::Year)).flatten()
    }

    /// First and last day, `YYYY-MM-DD`.
    fn bounds(self) -> (String, String) {
        let (from, to) = match self {
            Self::Year(y) => (y, y),
            Self::Decade(y) => (y, y.saturating_add(9)),
        };
        (format!("{from:04}-01-01"), format!("{to:04}-12-31"))
    }
}

/// The year filter of a query (`None` = all years).
fn query_year(q: &ListQuery) -> Option<YearRange> {
    q.year.as_deref().and_then(YearRange::parse)
}

/// The earlier of two `YYYY-MM-DD` dates.
fn earlier(a: String, b: String) -> String {
    if a <= b { a } else { b }
}

/// What a browse page is narrowed to.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Filters<'a> {
    pub(crate) genre: Option<&'a str>,
    pub(crate) year: Option<YearRange>,
    pub(crate) studio: Option<&'a StudioIds>,
    /// Any of these keywords (`theme_filters.rs`).
    pub(crate) theme: Option<&'a [u64]>,
}

/// The URL of one list page for a browse query (no search text).
pub(crate) fn list_url(
    kind: Kind,
    sort: Sort,
    filters: &Filters<'_>,
    page: u32,
    now: i64,
) -> String {
    let Filters {
        genre,
        year,
        studio,
        theme,
    } = *filters;
    let genre_ids = genre.map(|g| genres::tmdb_ids(kind, g)).unwrap_or_default();
    let (date_gte, date_lte) = year.map(YearRange::bounds).unzip();
    // A network's most popular "shows" are talk, kids, news, reality and soap;
    // they show when their genre is picked.
    let skip_on_tv = kind == Kind::Tv && studio.is_some() && genre_ids.is_empty();
    let range = urls::Discover {
        page,
        genres: genre_ids.clone(),
        date_gte,
        date_lte,
        with_companies: studio.map(|s| s.companies.clone()).unwrap_or_default(),
        with_networks: studio.map(|s| s.networks.clone()).unwrap_or_default(),
        with_keywords: theme.map(<[u64]>::to_vec).unwrap_or_default(),
        // Animation studios make shorts too; a studio's list is its features.
        runtime_gte: (kind == Kind::Movie && studio.is_some()).then_some(rows::GEM_MIN_RUNTIME),
        without_genres: if skip_on_tv {
            rows::NETWORK_SKIP_GENRES.to_vec()
        } else {
            Vec::new()
        },
        ..urls::Discover::default()
    };
    match sort {
        // Trending takes no filters; TMDB's popularity is recent interest too.
        Sort::Popular
            if genre_ids.is_empty() && year.is_none() && studio.is_none() && theme.is_none() =>
        {
            urls::trending(kind, page)
        }
        Sort::Popular => urls::discover(
            kind,
            &urls::Discover {
                sort: "popularity.desc",
                vote_count_gte: theme.map(|_| THEME_VOTES),
                ..range
            },
        ),
        Sort::Newest => {
            let today = ymd(now);
            urls::discover(
                kind,
                &urls::Discover {
                    sort: match kind {
                        Kind::Movie => "primary_release_date.desc",
                        Kind::Tv => "first_air_date.desc",
                    },
                    date_lte: Some(
                        range
                            .date_lte
                            .clone()
                            .map_or(today.clone(), |d| earlier(d, today)),
                    ),
                    vote_count_gte: Some(NEW_RELEASE_VOTES),
                    release_types: (kind == Kind::Movie).then_some("2|3|4"),
                    ..range
                },
            )
        }
        Sort::Featured => {
            let one_year = matches!(year, Some(YearRange::Year(_)));
            // A title out less than a year has early, fan-heavy scores (a
            // 2026 film at 8.9 above The Godfather): all-time and decade lists
            // wait a year; a single year's list shows it.
            let date_lte = if one_year {
                range.date_lte.clone()
            } else {
                let settled = ymd(now - FEATURED_SETTLE_SECS);
                Some(
                    range
                        .date_lte
                        .clone()
                        .map_or(settled.clone(), |d| earlier(d, settled)),
                )
            };
            urls::discover(
                kind,
                &urls::Discover {
                    sort: "vote_average.desc",
                    // A theme has few titles, like a year.
                    vote_count_gte: Some(if one_year || theme.is_some() {
                        FEATURED_YEAR_VOTES
                    } else {
                        FEATURED_VOTES
                    }),
                    date_lte,
                    ..range
                },
            )
        }
        // Oldest first: enough votes and, for movies, feature length, or the
        // 1870s-1890s camera tests lead; a channel's news, kids and talk shows
        // stay out unless their genre is picked.
        Sort::Oldest => urls::discover(
            kind,
            &urls::Discover {
                sort: match kind {
                    Kind::Movie => "primary_release_date.asc",
                    Kind::Tv => "first_air_date.asc",
                },
                vote_count_gte: Some(match kind {
                    Kind::Movie => OLDEST_MOVIE_VOTES,
                    Kind::Tv => OLDEST_TV_VOTES,
                }),
                runtime_gte: (kind == Kind::Movie).then_some(rows::GEM_MIN_RUNTIME),
                without_genres: if kind == Kind::Tv && genre_ids.is_empty() {
                    rows::NETWORK_SKIP_GENRES.to_vec()
                } else {
                    range.without_genres.clone()
                },
                ..range
            },
        ),
    }
}

/// One page of the title list the search uses (`titles`): by `sort`, and only
/// titles since January of last year when `recent`.
pub(crate) fn title_page_url(
    kind: Kind,
    sort: &'static str,
    recent: bool,
    page: u32,
    now: i64,
) -> String {
    let last_year = discover::year_of(now).saturating_sub(1);
    urls::discover(
        kind,
        &urls::Discover {
            page,
            sort,
            date_gte: recent.then(|| format!("{last_year}-01-01")),
            ..urls::Discover::default()
        },
    )
}

/// Home New Releases' source: one year's released titles, most popular first.
fn new_in_url(kind: Kind, year: u16, page: u32, now: i64) -> String {
    urls::discover(
        kind,
        &urls::Discover {
            page,
            year: Some(year),
            date_lte: Some(ymd(now)),
            sort: "popularity.desc",
            release_types: (kind == Kind::Movie).then_some("2|3|4"),
            ..urls::Discover::default()
        },
    )
}

/// Whether every word of `query` is in `name` (case-insensitive).
fn names_person(name: &str, query: &str) -> bool {
    let name = name.to_lowercase();
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    !words.is_empty()
        && words.iter().all(|w| {
            name.split(|c: char| !c.is_alphanumeric())
                .any(|n| n == w.as_str())
        })
}

/// A person's titles of `kind`, best known first (cast and crew, deduped).
fn person_titles(credits: PersonCredits, kind: Kind) -> Vec<ListItem> {
    let mut seen = std::collections::HashSet::new();
    let mut rows: Vec<ListItem> = credits
        .cast
        .into_iter()
        .chain(credits.crew)
        .filter(|r| r.kind_or(kind) == Some(kind))
        .filter(|r| seen.insert(r.id))
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.vote_count.unwrap_or(0)));
    rows.truncate(PERSON_TAKE);
    rows
}

/// Whether `query` is a person's whole name ("tom hanks" for Tom Hanks; not
/// "nolan" for Christopher Nolan).
fn is_full_name(name: &str, query: &str) -> bool {
    let words = |s: &str| -> Vec<String> {
        let mut w: Vec<String> = s
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect();
        w.sort();
        w
    };
    let name = words(name);
    !name.is_empty() && name == words(query)
}

/// The rows of a search. Title hits first, then the titles of the person the
/// query names; when the query is that person's whole name, their titles come
/// right after any title called exactly that (search "Tom Hanks": his films,
/// not documentaries about him).
pub(crate) fn merge_search(
    query: &str,
    titles: Vec<ListItem>,
    person: Vec<ListItem>,
    full_name: bool,
) -> Vec<ListItem> {
    let mut seen = std::collections::HashSet::new();
    let ordered: Vec<ListItem> = if full_name && !person.is_empty() {
        let q = query.trim().to_lowercase();
        let (exact, other): (Vec<_>, Vec<_>) = titles.into_iter().partition(|r| {
            r.title
                .as_deref()
                .or(r.name.as_deref())
                .is_some_and(|t| t.trim().to_lowercase() == q)
        });
        exact.into_iter().chain(person).chain(other).collect()
    } else {
        titles.into_iter().chain(person).collect()
    };
    ordered.into_iter().filter(|r| seen.insert(r.id)).collect()
}

/// How many more hits than wanted are looked up, for those without an IMDb id.
const SPARE: usize = 4;

/// TMDB's title hits and the titles on this device in one order: the better
/// the text fits and the better known, the earlier. TMDB finds no typos, so
/// guesses from the device count only when nothing fits as it is typed.
fn rank_found(text: &str, titles: Vec<ListItem>, listed: Vec<FoundTitle>) -> Vec<ListItem> {
    let mut fits = false;
    let mut found: Vec<(f32, ListItem)> = titles
        .into_iter()
        .map(|row| {
            let votes = row.vote_count.unwrap_or(0);
            let fame = tmdb_fame(votes, row.popularity.unwrap_or(0.0));
            let (score, exact) = rate(text, row.display_title(), fame);
            fits |= exact;
            (score, row)
        })
        .collect();
    fits |= listed.iter().any(|f| f.exact);
    found.extend(
        listed
            .into_iter()
            .filter(|f| f.exact || !fits)
            .filter_map(|f| {
                let row = ListItem {
                    id: f.title.tmdb_id?,
                    title: Some(f.title.title),
                    ..ListItem::default()
                };
                Some((f.score, row))
            }),
    );
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.into_iter().map(|(_, row)| row).collect()
}

/// The first `take` titles of what [`TmdbProvider::hydrate`] brought. None at
/// all because requests failed is a failure too: an empty answer says that
/// nothing fits, and an empty page ends its list.
fn answered<T: FromDetails>(
    (details, complete): &(Vec<Details>, bool),
    take: usize,
) -> Result<Vec<T>, CatalogError> {
    let titles: Vec<T> = details
        .iter()
        .filter_map(T::from_details)
        .take(take)
        .collect();
    if titles.is_empty() && !complete {
        return Err(CatalogError::Upstream("no details of the titles".into()));
    }
    Ok(titles)
}

impl TmdbProvider {
    async fn page(
        &self,
        kind: Kind,
        url: &str,
    ) -> Result<phoenix_tmdb::Page<ListItem>, CatalogError> {
        let page: phoenix_tmdb::Page<ListItem> = self.get_json(url, LIST_TTL).await?;
        self.note_days(kind, &page.results);
        Ok(page)
    }

    /// The titles of `kind` of the person `query` names, if it names one, and
    /// whether the query is that person's whole name.
    async fn person_rows(&self, kind: Kind, query: &str) -> (Vec<ListItem>, bool) {
        let Ok(hits) = self
            .get_json::<phoenix_tmdb::Page<PersonHit>>(&urls::search_person(query), LIST_TTL)
            .await
        else {
            return (Vec::new(), false);
        };
        let Some(person) = hits
            .results
            .into_iter()
            .find(|p| names_person(&p.name, query))
        else {
            return (Vec::new(), false);
        };
        let full_name = is_full_name(&person.name, query);
        match self
            .get_json::<PersonCredits>(&urls::person_credits(person.id), PERSON_TTL)
            .await
        {
            Ok(credits) => {
                let rows = person_titles(credits, kind);
                self.note_days(kind, &rows);
                (rows, full_name)
            }
            Err(_) => (Vec::new(), false),
        }
    }

    /// What TMDB finds for `query`: titles, the titles of a person it names,
    /// and whether it is that person's whole name.
    async fn search_hits(
        &self,
        kind: Kind,
        query: &str,
    ) -> Result<(Vec<ListItem>, Vec<ListItem>, bool), CatalogError> {
        let url = urls::search(kind, query, 1);
        let (titles, (person, full_name)) =
            tokio::join!(self.page(kind, &url), self.person_rows(kind, query));
        let titles = match titles {
            Ok(p) => p.results,
            Err(CatalogError::Unauthorized) => return Err(CatalogError::Unauthorized),
            Err(e) if person.is_empty() => return Err(e),
            Err(_) => Vec::new(),
        };
        Ok((titles, person, full_name))
    }

    /// Search: titles matching `query`, then the titles of a person it names.
    pub(crate) async fn search_rows(
        &self,
        kind: Kind,
        query: &str,
    ) -> Result<Vec<ListItem>, CatalogError> {
        let (titles, person, full_name) = self.search_hits(kind, query).await?;
        Ok(merge_search(query, titles, person, full_name))
    }

    /// The titles the search page shows for `text`: what TMDB finds and what
    /// the `listed` titles on this device add, best first. At most `take`.
    pub(crate) async fn find<T: FromDetails>(
        self: &Arc<Self>,
        kind: Kind,
        text: &str,
        listed: Vec<FoundTitle>,
        take: usize,
    ) -> Result<Vec<T>, CatalogError> {
        let (titles, person, full_name) = self.search_hits(kind, text).await?;
        let titles = rank_found(text, titles, listed);
        let mut ids = map::row_ids(&merge_search(text, titles, person, full_name), kind);
        // Some have no IMDb id and drop out.
        ids.truncate(take.saturating_add(SPARE));
        answered(&self.hydrate(&ids, None).await, take)
    }

    /// One browse page.
    pub(crate) async fn list<T: FromDetails>(
        self: &Arc<Self>,
        kind: Kind,
        q: &ListQuery,
    ) -> Result<Page<T>, CatalogError> {
        let keywords = q
            .keywords
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let limit = usize::try_from(q.limit).unwrap_or(usize::MAX).max(1);
        if let Some(text) = keywords {
            return Ok(Page {
                items: self.find(kind, text, Vec::new(), limit).await?,
                next_page: None,
                filtered_out: 0,
                scanned_pages: 1,
                raw_ids: Vec::new(),
            });
        }
        let (rows, next_page) = {
            let page = q.page.clamp(1, MAX_PAGES);
            let studio = q
                .studio
                .as_deref()
                .and_then(|k| studios::studio_ids(kind, k));
            let theme = match q.theme.as_deref().map(str::trim) {
                None | Some("") => None,
                // Everything would be wrong for a theme without titles here.
                Some(key) => match theme_ids(kind, key) {
                    Some(ids) => Some(ids),
                    None => {
                        return Ok(Page {
                            items: Vec::new(),
                            next_page: None,
                            filtered_out: 0,
                            scanned_pages: 1,
                            raw_ids: Vec::new(),
                        });
                    }
                },
            };
            let url = list_url(
                kind,
                q.sort,
                &Filters {
                    genre: query_genre(q),
                    year: query_year(q),
                    studio: studio.as_ref(),
                    theme,
                },
                page,
                now_unix(),
            );
            let p = self.page(kind, &url).await?;
            let next =
                (page < p.total_pages.min(MAX_PAGES) && !p.results.is_empty()).then_some(page + 1);
            (p.results, next)
        };
        let hydrated = self.hydrate(&map::row_ids(&rows, kind), None).await;
        Ok(Page {
            items: answered(&hydrated, limit)?,
            next_page,
            filtered_out: 0,
            scanned_pages: 1,
            raw_ids: Vec::new(),
        })
    }

    /// One series browse page, applying `q.hide_anime` before truncation and
    /// scanning at most `q.scan_budget()` raw pages when filtering empties a
    /// page. Explicit text search never filters.
    pub(crate) async fn list_shows(
        self: &Arc<Self>,
        q: &ListQuery,
    ) -> Result<Page<phoenix_core::ShowSummary>, CatalogError> {
        let keywords = q
            .keywords
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if keywords.is_some() || !q.hide_anime {
            return self.list::<phoenix_core::ShowSummary>(Kind::Tv, q).await;
        }
        let limit = usize::try_from(q.limit).unwrap_or(usize::MAX).max(1);
        let max_scan = q.scan_budget();
        let studio = q
            .studio
            .as_deref()
            .and_then(|k| studios::studio_ids(Kind::Tv, k));
        let theme = match q.theme.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(key) => match theme_ids(Kind::Tv, key) {
                Some(ids) => Some(ids),
                None => {
                    return Ok(Page {
                        items: Vec::new(),
                        next_page: None,
                        filtered_out: 0,
                        scanned_pages: 1,
                        raw_ids: Vec::new(),
                    });
                }
            },
        };
        let filters = Filters {
            genre: query_genre(q),
            year: query_year(q),
            studio: studio.as_ref(),
            theme,
        };
        let now = now_unix();
        let mut cur_page = q.page.clamp(1, MAX_PAGES);
        let mut scanned = 0u32;
        let mut filtered_out = 0u32;
        let mut seen_raw = std::collections::HashSet::<u64>::new();
        let mut raw_ids = Vec::<String>::new();
        let mut next_page = None;
        while scanned < max_scan {
            let url = list_url(Kind::Tv, q.sort, &filters, cur_page, now);
            let p = self.page(Kind::Tv, &url).await?;
            scanned += 1;
            let mut raw_next = (cur_page < p.total_pages.min(MAX_PAGES) && !p.results.is_empty())
                .then_some(cur_page + 1);
            if raw_next.is_some_and(|n| n <= cur_page) {
                raw_next = None;
            }
            if !p.results.is_empty() {
                let mut any_new_raw = false;
                for row in &p.results {
                    if seen_raw.insert(row.id) {
                        any_new_raw = true;
                        raw_ids.push(format!("tmdb:{}", row.id));
                    }
                }
                if !any_new_raw {
                    next_page = None;
                    break;
                }
            }
            next_page = raw_next;

            let mut kept_rows = Vec::with_capacity(p.results.len());
            let mut page_filtered = 0u32;
            for row in p.results {
                if row.kind_or(Kind::Tv) == Some(Kind::Tv) && map::list_item_is_likely_anime(&row) {
                    page_filtered = page_filtered.saturating_add(1);
                } else {
                    kept_rows.push(row);
                }
            }
            let ids = map::row_ids(&kept_rows, Kind::Tv);
            let mut eligible = Vec::new();
            if !ids.is_empty() {
                let (details, complete) = self.hydrate(&ids, None).await;
                let hydrated: Vec<phoenix_core::ShowSummary> = details
                    .iter()
                    .filter_map(phoenix_core::ShowSummary::from_details)
                    .collect();
                if hydrated.is_empty() && !complete {
                    return Err(CatalogError::Upstream("no details of the titles".into()));
                }
                for show in hydrated {
                    if show.eligible_for_discovery(true) {
                        eligible.push(show);
                    } else {
                        page_filtered = page_filtered.saturating_add(1);
                    }
                }
                eligible.truncate(limit);
            }
            filtered_out = filtered_out.saturating_add(page_filtered);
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

    /// One discovery listing with ranking metadata (best effort: empty on failure).
    pub(crate) async fn discover(
        self: &Arc<Self>,
        kind: ContentKind,
        source: &DiscoverSource,
    ) -> Vec<ProfiledTitle> {
        let k = kind_of(kind);
        let now = now_unix();
        let rows = match source {
            DiscoverSource::Popular { genre, page } => self
                .page(
                    k,
                    &list_url(
                        k,
                        Sort::Popular,
                        &Filters {
                            genre: genre.as_deref(),
                            ..Filters::default()
                        },
                        *page,
                        now,
                    ),
                )
                .await
                .map(|p| p.results),
            DiscoverSource::Featured { page } => self
                .page(
                    k,
                    &list_url(k, Sort::Featured, &Filters::default(), *page, now),
                )
                .await
                .map(|p| p.results),
            DiscoverSource::NewIn { year, page } => self
                .page(k, &new_in_url(k, *year, *page, now))
                .await
                .map(|p| p.results),
            DiscoverSource::Search(q) => self.search_rows(k, q).await.map(|mut r| {
                r.truncate(SEARCH_TAKE);
                r
            }),
        };
        let Ok(rows) = rows else { return Vec::new() };
        let list_anime: std::collections::HashSet<u64> = rows
            .iter()
            .filter(|r| r.kind_or(k) == Some(Kind::Tv) && map::list_item_is_likely_anime(r))
            .map(|r| r.id)
            .collect();
        let (details, _) = self.hydrate(&map::row_ids(&rows, k), None).await;
        details
            .iter()
            .filter_map(|d| {
                let mut p = map::profiled(d)?;
                if let (Details::Tv(tv), Title::Show(s)) = (d, &mut p.title) {
                    map::preserve_list_anime(tv, list_anime.contains(&tv.id), s);
                }
                Some(p)
            })
            .collect()
    }

    /// Rows of several list pages, hydrated and profiled.
    async fn profiled_pages(self: &Arc<Self>, kind: Kind, urls: Vec<String>) -> Vec<ProfiledTitle> {
        let mut set = tokio::task::JoinSet::new();
        for (i, url) in urls.into_iter().enumerate() {
            let this = Arc::clone(self);
            set.spawn(async move { (i, this.page(kind, &url).await) });
        }
        let mut pages = Vec::new();
        while let Some(joined) = set.join_next().await {
            if let Ok((i, Ok(p))) = joined {
                pages.push((i, p.results));
            }
        }
        pages.sort_unstable_by_key(|(i, _)| *i);
        let rows: Vec<ListItem> = pages.into_iter().flat_map(|(_, r)| r).collect();
        let list_anime: std::collections::HashSet<u64> = rows
            .iter()
            .filter(|r| r.kind_or(kind) == Some(Kind::Tv) && map::list_item_is_likely_anime(r))
            .map(|r| r.id)
            .collect();
        let (details, _) = self.hydrate(&map::row_ids(&rows, kind), None).await;
        details
            .iter()
            .filter_map(|d| {
                let mut p = map::profiled(d)?;
                if let (Details::Tv(tv), Title::Show(s)) = (d, &mut p.title) {
                    map::preserve_list_anime(tv, list_anime.contains(&tv.id), s);
                }
                Some(p)
            })
            .collect()
    }

    /// Home "New Releases": released in the last ~5 months, freshest hits first.
    pub(crate) async fn new_releases(
        self: &Arc<Self>,
        kind: ContentKind,
        now: i64,
        limit: usize,
    ) -> Vec<Title> {
        let k = kind_of(kind);
        let urls = (1..=3)
            .map(|page| {
                urls::discover(
                    k,
                    &urls::Discover {
                        page,
                        sort: "popularity.desc",
                        date_gte: Some(ymd(now - discover::NEW_RELEASE_WINDOW_DAYS * 86_400)),
                        date_lte: Some(ymd(now)),
                        vote_count_gte: Some(NEW_RELEASE_VOTES),
                        release_types: (k == Kind::Movie).then_some("2|3|4"),
                        ..urls::Discover::default()
                    },
                )
            })
            .collect();
        let pool = self.profiled_pages(k, urls).await;
        discover::rank_new_releases(pool, now, limit)
    }

    /// Home "Top rated": well-voted movies from before this year, by TMDB score.
    pub(crate) async fn top_rated_movies(self: &Arc<Self>, now: i64, limit: usize) -> Vec<Movie> {
        let this_year = discover::year_of(now);
        let urls = (1..=3)
            .map(|page| {
                urls::discover(
                    Kind::Movie,
                    &urls::Discover {
                        page,
                        sort: "vote_average.desc",
                        vote_count_gte: Some(TOP_RATED_VOTES),
                        date_lte: Some(format!("{}-12-31", this_year.saturating_sub(1))),
                        ..urls::Discover::default()
                    },
                )
            })
            .collect();
        let pool = self.profiled_pages(Kind::Movie, urls).await;
        discover::rank_top_rated(pool, limit)
            .into_iter()
            .filter_map(|t| match t {
                Title::Movie(m) => Some(m),
                Title::Show(_) => None,
            })
            .collect()
    }
}

/// Single years the year menu lists before its decades.
const RECENT_YEARS: u16 = 10;
/// The oldest decade the year menu lists.
const FIRST_DECADE: u16 = 1920;

/// The browse year menu, newest first: the last ten years, then every decade
/// back to the 1920s (`"2026"` … `"2017"`, `"2020s"` … `"1920s"`).
pub(crate) fn years(now: i64) -> Vec<String> {
    let this = discover::year_of(now);
    let recent = (this.saturating_sub(RECENT_YEARS - 1)..=this)
        .rev()
        .map(|y| y.to_string());
    let decades = (FIRST_DECADE / 10..=this / 10)
        .rev()
        .map(|d| format!("{}s", d * 10));
    recent.chain(decades).collect()
}

/// Genres for the Browse filter.
pub(crate) fn genre_list(section: Section) -> Vec<Genre> {
    let kind = match section {
        Section::Movies => Kind::Movie,
        Section::Shows => Kind::Tv,
    };
    genres::filter_keys(kind)
        .iter()
        .map(|k| Genre {
            key: (*k).to_owned(),
            title: (*k).to_owned(),
            count: 0,
        })
        .collect()
}

/// Current time (for callers outside this module).
pub(crate) fn now() -> i64 {
    now_unix()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const NOW_2026: i64 = 1_797_700_000;

    #[test]
    fn a_theme_narrows_every_list() {
        let theme = Filters {
            theme: theme_ids(Kind::Movie, "time-loop"),
            ..Filters::default()
        };
        for sort in [Sort::Popular, Sort::Newest, Sort::Featured, Sort::Oldest] {
            let u = list_url(Kind::Movie, sort, &theme, 1, NOW_2026);
            assert!(u.contains("/discover/movie"), "{u}");
            assert!(u.contains("with_keywords=10854"), "{u}");
        }
        let both = Filters {
            genre: Some("Comedy"),
            theme: theme_ids(Kind::Tv, "heist"),
            ..Filters::default()
        };
        let u = list_url(Kind::Tv, Sort::Popular, &both, 2, NOW_2026);
        assert!(u.contains("with_genres=35") && u.contains("page=2"), "{u}");
        assert!(u.contains("with_keywords=10051%7C642"), "{u}");
        // Not the things nobody knows; a genre is large enough without it.
        assert!(u.ends_with("vote_count.gte=10") || u.contains("vote_count.gte=10&"));
        let genre = Filters {
            theme: None,
            ..both
        };
        let u = list_url(Kind::Tv, Sort::Popular, &genre, 2, NOW_2026);
        assert!(!u.contains("vote_count.gte"), "{u}");
        let top = list_url(Kind::Tv, Sort::Featured, &both, 1, NOW_2026);
        assert!(top.contains("vote_count.gte=300"), "{top}");
    }

    #[test]
    fn found_titles_are_ordered_by_fit_then_fame() {
        let row = |id: u64, title: &str, votes: u32| ListItem {
            id,
            title: Some(title.into()),
            vote_count: Some(votes),
            ..ListItem::default()
        };
        let listed = |id: u64, title: &str, score: f32, exact: bool| FoundTitle {
            title: crate::ListedTitle {
                imdb_id: None,
                tmdb_id: Some(id),
                title: title.into(),
                year: None,
                poster: None,
            },
            score,
            exact,
        };
        let ids = |rows: Vec<ListItem>| rows.iter().map(|r| r.id).collect::<Vec<_>>();
        let tmdb = || {
            vec![
                row(1, "Heat Wave", 50),
                row(2, "Heat", 7000),
                row(3, "Il calore", 9),
            ]
        };
        // Known to the device as well (2) or only there (4), and one guess (5).
        let known = vec![
            listed(2, "Heat", 11.0, true),
            listed(4, "The Heat", 10.5, true),
            listed(5, "Head", 3.0, false),
        ];
        let merged = merge_search("heat", rank_found("heat", tmdb(), known), Vec::new(), false);
        assert_eq!(ids(merged), [2, 4, 1, 3]);
        // A typo: TMDB has nothing that fits.
        let guess = vec![listed(2, "Heat", 2.2, false)];
        assert_eq!(ids(rank_found("haet", vec![], guess)), [2]);
    }

    #[test]
    fn ymd_formats_utc_dates() {
        assert_eq!(ymd(0), "1970-01-01");
        assert_eq!(ymd(1_200_787_200), "2008-01-20");
        assert_eq!(ymd(1_798_761_600 - 1), "2026-12-31");
    }

    #[test]
    fn newest_is_newest_first_across_all_years_with_genres() {
        let now = 1_797_638_400; // 2026-12-19
        let u = list_url(
            Kind::Movie,
            Sort::Newest,
            &Filters {
                genre: Some("Horror"),
                ..Filters::default()
            },
            1,
            now,
        );
        assert!(u.contains("sort_by=primary_release_date.desc"), "{u}");
        assert!(u.contains("primary_release_date.lte=2026-12-19"), "{u}");
        assert!(!u.contains("primary_release_date.gte"), "{u}");
        assert!(u.contains("with_genres=27"), "{u}");
        assert!(u.contains("vote_count.gte=20"), "{u}");
        assert!(u.contains("with_release_type=2%7C3%7C4"), "{u}");
        // A year caps at today; a past decade at its own end.
        let y = list_url(
            Kind::Tv,
            Sort::Newest,
            &Filters {
                year: YearRange::parse("2026"),
                ..Filters::default()
            },
            2,
            now,
        );
        assert!(y.contains("sort_by=first_air_date.desc"), "{y}");
        assert!(y.contains("first_air_date.gte=2026-01-01"), "{y}");
        assert!(y.contains("first_air_date.lte=2026-12-19"), "{y}");
        assert!(y.contains("page=2"), "{y}");
        let d = list_url(
            Kind::Movie,
            Sort::Newest,
            &Filters {
                year: YearRange::parse("1980s"),
                ..Filters::default()
            },
            1,
            now,
        );
        assert!(d.contains("primary_release_date.gte=1980-01-01"), "{d}");
        assert!(d.contains("primary_release_date.lte=1989-12-31"), "{d}");
    }

    #[test]
    fn home_new_releases_keep_one_year_by_popularity() {
        let now = 1_797_638_400;
        let u = new_in_url(Kind::Movie, 2026, 1, now);
        assert!(u.contains("primary_release_year=2026"), "{u}");
        assert!(u.contains("sort_by=popularity.desc"), "{u}");
        assert!(u.contains("primary_release_date.lte=2026-12-19"), "{u}");
    }

    #[test]
    fn year_filters_parse_years_and_decades_only() {
        assert_eq!(YearRange::parse("2024"), Some(YearRange::Year(2024)));
        assert_eq!(YearRange::parse(" 1980s "), Some(YearRange::Decade(1980)));
        for bad in ["", "all", "1985s", "24", "20245", "horror"] {
            assert_eq!(YearRange::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn year_menu_lists_ten_years_then_decades() {
        let y = years(1_797_638_400);
        assert_eq!(y[..3], ["2026", "2025", "2024"]);
        assert_eq!(y[9], "2017");
        assert_eq!(y[10], "2020s");
        assert_eq!(y.last().map(String::as_str), Some("1920s"));
        assert_eq!(y.len(), 10 + 11);
    }

    #[test]
    fn a_studio_filters_by_company_or_network() {
        let now = 1_797_638_400;
        let marvel = studios::studio_ids(Kind::Movie, "marvel");
        let u = list_url(
            Kind::Movie,
            Sort::Popular,
            &Filters {
                studio: marvel.as_ref(),
                ..Filters::default()
            },
            1,
            now,
        );
        assert!(
            u.contains("/discover/movie") && u.contains("with_companies=420"),
            "{u}"
        );
        assert!(u.contains("with_runtime.gte=60"), "features only: {u}");
        let hbo = studios::studio_ids(Kind::Tv, "hbo");
        let t = list_url(
            Kind::Tv,
            Sort::Featured,
            &Filters {
                studio: hbo.as_ref(),
                ..Filters::default()
            },
            1,
            now,
        );
        assert!(t.contains("with_networks=49"), "{t}");
        assert!(
            t.contains("without_genres=10762%2C10763%2C10764%2C10766%2C10767"),
            "no talk or kids shows leading a network: {t}"
        );
        // A picked genre shows them.
        let k = list_url(
            Kind::Tv,
            Sort::Featured,
            &Filters {
                genre: Some("Kids"),
                studio: hbo.as_ref(),
                ..Filters::default()
            },
            1,
            now,
        );
        assert!(!k.contains("without_genres"), "{k}");
        // Oldest on a network keeps the same skips.
        let o = list_url(
            Kind::Tv,
            Sort::Oldest,
            &Filters {
                studio: hbo.as_ref(),
                ..Filters::default()
            },
            1,
            now,
        );
        assert!(o.contains("with_networks=49"), "{o}");
        assert!(
            o.contains("without_genres=10762%2C10763%2C10764%2C10766%2C10767"),
            "{o}"
        );
    }

    #[test]
    fn popular_with_a_year_leaves_trending() {
        let u = list_url(
            Kind::Movie,
            Sort::Popular,
            &Filters {
                year: YearRange::parse("1990s"),
                ..Filters::default()
            },
            1,
            0,
        );
        assert!(
            u.contains("/discover/movie") && u.contains("sort_by=popularity.desc"),
            "{u}"
        );
        assert!(u.contains("primary_release_date.gte=1990-01-01"), "{u}");
    }

    #[test]
    fn oldest_lists_known_features_and_shows_oldest_first() {
        let now = 1_797_638_400;
        let u = list_url(Kind::Movie, Sort::Oldest, &Filters::default(), 1, now);
        for part in [
            "sort_by=primary_release_date.asc",
            "vote_count.gte=300",
            "with_runtime.gte=60",
        ] {
            assert!(u.contains(part), "{part} in {u}");
        }
        let t = list_url(
            Kind::Tv,
            Sort::Oldest,
            &Filters {
                year: YearRange::parse("1950s"),
                ..Filters::default()
            },
            1,
            now,
        );
        for part in [
            "sort_by=first_air_date.asc",
            "vote_count.gte=100",
            "first_air_date.gte=1950-01-01",
            "without_genres=10762%2C10763%2C10764%2C10766%2C10767",
        ] {
            assert!(t.contains(part), "{part} in {t}");
        }
        // A picked genre is never left out.
        let k = list_url(
            Kind::Tv,
            Sort::Oldest,
            &Filters {
                genre: Some("Kids"),
                ..Filters::default()
            },
            1,
            now,
        );
        assert!(!k.contains("without_genres"), "{k}");
    }

    #[test]
    fn popular_uses_trending_unless_filtered() {
        let now = 1_797_638_400;
        assert!(
            list_url(Kind::Movie, Sort::Popular, &Filters::default(), 1, now)
                .contains("/trending/movie/week")
        );
        let g = list_url(
            Kind::Tv,
            Sort::Popular,
            &Filters {
                genre: Some("fantasy"),
                ..Filters::default()
            },
            1,
            now,
        );
        assert!(
            g.contains("/discover/tv") && g.contains("with_genres=10765"),
            "{g}"
        );
    }

    #[test]
    fn featured_uses_vote_floor() {
        let u = list_url(
            Kind::Movie,
            Sort::Featured,
            &Filters {
                genre: Some("Action"),
                ..Filters::default()
            },
            1,
            0,
        );
        assert!(
            u.contains("sort_by=vote_average.desc")
                && u.contains("vote_count.gte=1000")
                && u.contains("with_genres=28"),
            "{u}"
        );
        let y = list_url(
            Kind::Movie,
            Sort::Featured,
            &Filters {
                year: YearRange::parse("2025"),
                ..Filters::default()
            },
            1,
            0,
        );
        assert!(
            y.contains("vote_count.gte=300"),
            "a single year needs fewer votes: {y}"
        );
        let d = list_url(
            Kind::Movie,
            Sort::Featured,
            &Filters {
                year: YearRange::parse("1980s"),
                ..Filters::default()
            },
            1,
            0,
        );
        assert!(d.contains("vote_count.gte=1000"), "{d}");
    }

    #[test]
    fn top_rated_leaves_out_titles_out_less_than_a_year() {
        // 2026-12-20.
        let now = 1_797_724_800;
        let all = list_url(Kind::Movie, Sort::Featured, &Filters::default(), 1, now);
        assert!(all.contains("primary_release_date.lte=2025-12-20"), "{all}");
        let tv = list_url(
            Kind::Tv,
            Sort::Featured,
            &Filters {
                genre: Some("Animation"),
                ..Filters::default()
            },
            1,
            now,
        );
        assert!(tv.contains("first_air_date.lte=2025-12-20"), "{tv}");
        let decade = list_url(
            Kind::Movie,
            Sort::Featured,
            &Filters {
                year: YearRange::parse("2020s"),
                ..Filters::default()
            },
            1,
            now,
        );
        assert!(
            decade.contains("primary_release_date.lte=2025-12-20"),
            "{decade}"
        );
        let old = list_url(
            Kind::Movie,
            Sort::Featured,
            &Filters {
                year: YearRange::parse("1980s"),
                ..Filters::default()
            },
            1,
            now,
        );
        assert!(old.contains("primary_release_date.lte=1989-12-31"), "{old}");
        let year = list_url(
            Kind::Movie,
            Sort::Featured,
            &Filters {
                year: YearRange::parse("2026"),
                ..Filters::default()
            },
            1,
            now,
        );
        assert!(
            year.contains("primary_release_date.lte=2026-12-31"),
            "a year's list keeps its new titles: {year}"
        );
    }

    #[test]
    fn search_merges_person_credits_titles_first() {
        let row = |id: u64| ListItem {
            id,
            ..ListItem::default()
        };
        let merged = merge_search("nolan", vec![row(1), row(2)], vec![row(2), row(3)], false);
        assert_eq!(
            merged.iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert!(names_person("Christopher Nolan", "nolan"));
        assert!(names_person("Christopher Nolan", "christopher NOLAN"));
        assert!(!names_person("Christopher Nolan", "inception"));
    }

    #[test]
    fn a_whole_name_search_lists_the_persons_titles_before_films_about_them() {
        let row = |id: u64, title: &str| ListItem {
            id,
            title: Some(title.to_owned()),
            ..ListItem::default()
        };
        let titles = vec![
            row(1, "Tom Hanks: The Nomad"),
            row(2, "Tom Hanks"),
            row(3, "Saturday Night Live: The Best of Tom Hanks"),
        ];
        let person = vec![row(10, "Forrest Gump"), row(11, "Saving Private Ryan")];
        let merged = merge_search("tom hanks", titles, person, true);
        assert_eq!(
            merged.iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![2, 10, 11, 1, 3],
            "a title called exactly that, then his films, then the rest"
        );
        assert!(is_full_name("Tom Hanks", "  tom   HANKS "));
        assert!(is_full_name("Christopher Nolan", "Nolan Christopher"));
        assert!(!is_full_name("Christopher Nolan", "nolan"));
    }

    #[test]
    fn person_titles_keep_kind_and_best_known_first() {
        let credits: PersonCredits = serde_json::from_str(
            r#"{"cast":[{"id":1,"media_type":"movie","vote_count":10},{"id":2,"media_type":"tv","vote_count":99}],
                "crew":[{"id":3,"media_type":"movie","vote_count":500,"job":"Director"},{"id":1,"media_type":"movie","vote_count":10,"job":"Writer"}]}"#,
        )
        .unwrap();
        let ids: Vec<u64> = person_titles(credits, Kind::Movie)
            .iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(ids, vec![3, 1]);
    }
}
