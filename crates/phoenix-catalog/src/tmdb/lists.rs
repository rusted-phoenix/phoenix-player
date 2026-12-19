//! Browse lists, search, discovery listings and the Home rails on TMDB.

use super::map::{self, FromDetails};
use super::{LIST_TTL, TmdbProvider, kind_of};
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
/// Votes a title needs for "Featured".
const FEATURED_VOTES: u32 = 1000;
/// Votes a movie needs for "Top rated" (well-voted all-time greats).
pub(crate) const TOP_RATED_VOTES: u32 = 5000;
/// Votes a new release needs (keeps out obscure titles).
const NEW_RELEASE_VOTES: u32 = 20;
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

/// A four-digit year given as Newest's "genre" (as with Cinemeta).
fn query_year(q: &ListQuery) -> Option<u16> {
    query_genre(q)
        .filter(|g| g.len() == 4)
        .and_then(|g| g.parse().ok())
}

/// The URL of one list page for a browse query (no search text).
pub(crate) fn list_url(
    kind: Kind,
    sort: Sort,
    genre: Option<&str>,
    year: Option<u16>,
    page: u32,
    now: i64,
) -> String {
    let genre_ids = genre.map(|g| genres::tmdb_ids(kind, g)).unwrap_or_default();
    match sort {
        Sort::Popular if genre_ids.is_empty() => urls::trending(kind, page),
        Sort::Popular => urls::discover(
            kind,
            &urls::Discover {
                page,
                genres: genre_ids,
                sort: "popularity.desc",
                ..urls::Discover::default()
            },
        ),
        Sort::Newest => urls::discover(
            kind,
            &urls::Discover {
                page,
                year: Some(year.unwrap_or_else(|| discover::year_of(now))),
                date_lte: Some(ymd(now)),
                sort: "popularity.desc",
                release_types: (kind == Kind::Movie).then_some("2|3|4"),
                ..urls::Discover::default()
            },
        ),
        Sort::Featured => urls::discover(
            kind,
            &urls::Discover {
                page,
                genres: genre_ids,
                sort: "vote_average.desc",
                vote_count_gte: Some(FEATURED_VOTES),
                ..urls::Discover::default()
            },
        ),
    }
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

/// Title hits first, then the titles of the person the query names.
pub(crate) fn merge_search(titles: Vec<ListItem>, person: Vec<ListItem>) -> Vec<ListItem> {
    let mut seen = std::collections::HashSet::new();
    titles
        .into_iter()
        .chain(person)
        .filter(|r| seen.insert(r.id))
        .collect()
}

impl TmdbProvider {
    async fn page(&self, url: &str) -> Result<phoenix_tmdb::Page<ListItem>, CatalogError> {
        self.get_json(url, LIST_TTL).await
    }

    /// The titles of `kind` of the person `query` names, if it names one.
    async fn person_rows(&self, kind: Kind, query: &str) -> Vec<ListItem> {
        let Ok(hits) = self
            .get_json::<phoenix_tmdb::Page<PersonHit>>(&urls::search_person(query), LIST_TTL)
            .await
        else {
            return Vec::new();
        };
        let Some(person) = hits
            .results
            .into_iter()
            .find(|p| names_person(&p.name, query))
        else {
            return Vec::new();
        };
        match self
            .get_json::<PersonCredits>(&urls::person_credits(person.id), PERSON_TTL)
            .await
        {
            Ok(credits) => person_titles(credits, kind),
            Err(_) => Vec::new(),
        }
    }

    /// Search: titles matching `query`, then the titles of a person it names.
    pub(crate) async fn search_rows(
        &self,
        kind: Kind,
        query: &str,
    ) -> Result<Vec<ListItem>, CatalogError> {
        let url = urls::search(kind, query, 1);
        let (titles, person) = tokio::join!(self.page(&url), self.person_rows(kind, query));
        let titles = match titles {
            Ok(p) => p.results,
            Err(CatalogError::Unauthorized) => return Err(CatalogError::Unauthorized),
            Err(e) if person.is_empty() => return Err(e),
            Err(_) => Vec::new(),
        };
        Ok(merge_search(titles, person))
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
        let (rows, next_page) = if let Some(text) = keywords {
            (self.search_rows(kind, text).await?, None)
        } else {
            let page = q.page.clamp(1, MAX_PAGES);
            let url = list_url(
                kind,
                q.sort,
                query_genre(q),
                query_year(q),
                page,
                now_unix(),
            );
            let p = self.page(&url).await?;
            let next =
                (page < p.total_pages.min(MAX_PAGES) && !p.results.is_empty()).then_some(page + 1);
            (p.results, next)
        };
        let (details, _) = self.hydrate(&map::row_ids(&rows, kind), None).await;
        let limit = usize::try_from(q.limit).unwrap_or(usize::MAX).max(1);
        let items = details
            .iter()
            .filter_map(T::from_details)
            .take(limit)
            .collect();
        Ok(Page { items, next_page })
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
                .page(&list_url(
                    k,
                    Sort::Popular,
                    genre.as_deref(),
                    None,
                    *page,
                    now,
                ))
                .await
                .map(|p| p.results),
            DiscoverSource::Featured { page } => self
                .page(&list_url(k, Sort::Featured, None, None, *page, now))
                .await
                .map(|p| p.results),
            DiscoverSource::NewIn { year, page } => self
                .page(&list_url(k, Sort::Newest, None, Some(*year), *page, now))
                .await
                .map(|p| p.results),
            DiscoverSource::Search(q) => self.search_rows(k, q).await.map(|mut r| {
                r.truncate(SEARCH_TAKE);
                r
            }),
        };
        let Ok(rows) = rows else { return Vec::new() };
        let (details, _) = self.hydrate(&map::row_ids(&rows, k), None).await;
        details.iter().filter_map(map::profiled).collect()
    }

    /// Rows of several list pages, hydrated and profiled.
    async fn profiled_pages(self: &Arc<Self>, kind: Kind, urls: Vec<String>) -> Vec<ProfiledTitle> {
        let mut set = tokio::task::JoinSet::new();
        for (i, url) in urls.into_iter().enumerate() {
            let this = Arc::clone(self);
            set.spawn(async move { (i, this.page(&url).await) });
        }
        let mut pages = Vec::new();
        while let Some(joined) = set.join_next().await {
            if let Ok((i, Ok(p))) = joined {
                pages.push((i, p.results));
            }
        }
        pages.sort_unstable_by_key(|(i, _)| *i);
        let rows: Vec<ListItem> = pages.into_iter().flat_map(|(_, r)| r).collect();
        let (details, _) = self.hydrate(&map::row_ids(&rows, kind), None).await;
        details.iter().filter_map(map::profiled).collect()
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

/// Years Newest can show, newest first.
pub(crate) fn years(now: i64) -> Vec<String> {
    let this = discover::year_of(now);
    (1900..=this).rev().map(|y| y.to_string()).collect()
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

    #[test]
    fn ymd_formats_utc_dates() {
        assert_eq!(ymd(0), "1970-01-01");
        assert_eq!(ymd(1_200_787_200), "2008-01-20");
        assert_eq!(ymd(1_798_761_600 - 1), "2026-12-31");
    }

    #[test]
    fn newest_sort_builds_released_only_query() {
        let now = 1_797_638_400; // 2026-12-19
        let u = list_url(Kind::Movie, Sort::Newest, None, None, 1, now);
        assert!(u.contains("primary_release_year=2026"), "{u}");
        assert!(u.contains("primary_release_date.lte=2026-12-19"), "{u}");
        assert!(u.contains("with_release_type=2%7C3%7C4"), "{u}");
        let y = list_url(Kind::Tv, Sort::Newest, None, Some(2019), 2, now);
        assert!(
            y.contains("first_air_date_year=2019") && y.contains("page=2"),
            "{y}"
        );
    }

    #[test]
    fn popular_uses_trending_unless_filtered() {
        let now = 1_797_638_400;
        assert!(
            list_url(Kind::Movie, Sort::Popular, None, None, 1, now)
                .contains("/trending/movie/week")
        );
        let g = list_url(Kind::Tv, Sort::Popular, Some("fantasy"), None, 1, now);
        assert!(
            g.contains("/discover/tv") && g.contains("with_genres=10765"),
            "{g}"
        );
    }

    #[test]
    fn featured_uses_vote_floor() {
        let u = list_url(Kind::Movie, Sort::Featured, Some("Action"), None, 1, 0);
        assert!(
            u.contains("sort_by=vote_average.desc")
                && u.contains("vote_count.gte=1000")
                && u.contains("with_genres=28"),
            "{u}"
        );
    }

    #[test]
    fn search_merges_person_credits_titles_first() {
        let row = |id: u64| ListItem {
            id,
            ..ListItem::default()
        };
        let merged = merge_search(vec![row(1), row(2)], vec![row(2), row(3)]);
        assert_eq!(
            merged.iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert!(names_person("Christopher Nolan", "nolan"));
        assert!(names_person("Christopher Nolan", "christopher NOLAN"));
        assert!(!names_person("Christopher Nolan", "inception"));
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
