//! Discovery building blocks: catalog listings that come back *with* their
//! ranking metadata ([`ProfiledTitle`]), plus the Home "New Releases" and
//! "Top Rated on IMDb" rankers.
//!
//! The personal recommender (`phoenix-recommend`) builds on [`CatalogClient::discover`]
//! and [`CatalogClient::profiled_title`]; the rankers here are pure and unit-tested.
//!
//! [`CatalogClient::discover`]: crate::CatalogClient::discover
//! [`CatalogClient::profiled_title`]: crate::CatalogClient::profiled_title

use crate::CatalogError;
use crate::cache::{HostCooldown, ResponseCache};
use crate::cinemeta::{self, CinemetaMeta, encode_segment};
use crate::similar::TitleProfile;
use phoenix_core::{ContentKind, Day, Movie, ShowSummary};
use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::Semaphore;

/// A movie or a show as listed in a catalog.
#[derive(Debug, Clone, PartialEq)]
pub enum Title {
    /// A feature film.
    Movie(Movie),
    /// A TV series.
    Show(ShowSummary),
}

impl Title {
    /// IMDb id of the title.
    pub fn imdb_id(&self) -> &str {
        match self {
            Self::Movie(m) => &m.imdb_id,
            Self::Show(s) => &s.imdb_id,
        }
    }

    /// Movie or show.
    pub fn kind(&self) -> ContentKind {
        match self {
            Self::Movie(_) => ContentKind::Movie,
            Self::Show(_) => ContentKind::Show,
        }
    }

    /// The first day a movie counts as out ([`phoenix_core::Release::out_from`]).
    /// A show never waits: its episodes say for themselves when they air.
    pub fn out_from(&self) -> Option<Day> {
        match self {
            Self::Movie(m) => m.out_from(),
            Self::Show(_) => None,
        }
    }

    /// Whether it is a movie nobody can watch yet on `today`, which is no
    /// recommendation.
    pub fn is_upcoming(&self, today: Day) -> bool {
        self.out_from().is_some_and(|day| day > today)
    }

    /// Whether discovery and recommendation lists may show this title when
    /// `hide_anime` is enabled (movies are always eligible).
    #[must_use]
    pub fn eligible_for_discovery(&self, hide_anime: bool) -> bool {
        match self {
            Self::Movie(_) => true,
            Self::Show(s) => s.eligible_for_discovery(hide_anime),
        }
    }
}

/// What this device knows about a title beyond its details, without asking.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalFacts {
    /// Keys for `TitleProfile::themes`.
    pub themes: HashSet<String>,
    /// How well known the title is, in the votes a title like it has on TMDB:
    /// Cinemeta's popularity only says what is watched this week.
    pub popularity: f64,
}

/// A listed title together with the metadata rankers look at.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfiledTitle {
    /// Genres, credits, rating, popularity, … (genres are empty for thin
    /// search hits; hydrate those with [`crate::CatalogClient::profiled_title`]).
    pub profile: TitleProfile,
    /// Release date as Unix seconds, when the catalog knows it.
    pub released_unix: Option<i64>,
    /// The listing itself.
    pub title: Title,
}

impl ProfiledTitle {
    /// Whether the profile has full metadata (search hits don't).
    pub fn is_rich(&self) -> bool {
        !self.profile.genres.is_empty()
    }
}

/// Where to take a discovery listing from (all Stremio catalog addon, keyless).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DiscoverSource {
    /// Popular now, optionally within one genre; `page` is 1-based (50 per page).
    Popular {
        /// Genre name (any casing / alias), `None` = all genres.
        genre: Option<String>,
        /// 1-based page.
        page: u32,
    },
    /// Featured / IMDb-rated catalog (`imdbRating`), 1-based page.
    Featured {
        /// 1-based page.
        page: u32,
    },
    /// Cinemeta's "New" catalog: titles from one release `year`, by popularity.
    NewIn {
        /// Release year.
        year: u16,
        /// 1-based page.
        page: u32,
    },
    /// Title / people search (thin results: id, name, poster, year only).
    Search(String),
}

pub(crate) fn kind_path(kind: ContentKind) -> &'static str {
    match kind {
        ContentKind::Movie => "movie",
        ContentKind::Show => "series",
    }
}

pub(crate) fn source_url(base: &str, kind: ContentKind, source: &DiscoverSource) -> String {
    let k = kind_path(kind);
    let with_extras = |catalog: &str, mut extras: Vec<String>, page: u32| {
        let skip = page.saturating_sub(1).saturating_mul(50);
        if skip > 0 {
            extras.push(format!("skip={skip}"));
        }
        if extras.is_empty() {
            format!("{base}/catalog/{k}/{catalog}.json")
        } else {
            format!("{base}/catalog/{k}/{catalog}/{}.json", extras.join("&"))
        }
    };
    match source {
        DiscoverSource::Popular { genre, page } => {
            let extras = genre
                .as_deref()
                .map(str::trim)
                .filter(|g| !g.is_empty())
                .map(|g| {
                    vec![format!(
                        "genre={}",
                        encode_segment(&cinemeta::normalize_genre(g))
                    )]
                })
                .unwrap_or_default();
            with_extras("top", extras, *page)
        }
        DiscoverSource::Featured { page } => with_extras("imdbRating", Vec::new(), *page),
        DiscoverSource::NewIn { year, page } => {
            with_extras("year", vec![format!("genre={year}")], *page)
        }
        DiscoverSource::Search(q) => cinemeta::search_url(base, k, q),
    }
}

/// Converts a Cinemeta meta into a [`ProfiledTitle`] of `kind`.
pub(crate) fn to_profiled(kind: ContentKind, meta: CinemetaMeta) -> Option<ProfiledTitle> {
    let profile = cinemeta::meta_profile(&meta)?;
    let released_unix = meta.released.as_deref().and_then(cinemeta::parse_iso_unix);
    let title = match kind {
        ContentKind::Movie => Title::Movie(cinemeta::meta_to_movie(meta)?),
        ContentKind::Show => Title::Show(cinemeta::meta_to_show_summary(meta)?),
    };
    Some(ProfiledTitle {
        profile,
        released_unix,
        title,
    })
}

/// One discovery listing; failures are logged and yield an empty list.
pub(crate) async fn discover(
    http: &reqwest::Client,
    cache: &Arc<ResponseCache>,
    cooldown: &Arc<HostCooldown>,
    base: &str,
    kind: ContentKind,
    source: &DiscoverSource,
) -> Vec<ProfiledTitle> {
    let (metas, _) = cinemeta::get_metas(
        http.clone(),
        Arc::clone(cache),
        Arc::clone(cooldown),
        source_url(base, kind, source),
        cinemeta::CATALOG_LIST_TTL,
    )
    .await;
    metas
        .into_iter()
        .filter_map(|m| to_profiled(kind, m))
        .collect()
}

/// Full metadata for one title.
pub(crate) async fn profiled_title(
    http: &reqwest::Client,
    cache: &ResponseCache,
    cooldown: &HostCooldown,
    base: &str,
    kind: ContentKind,
    imdb_id: &str,
) -> Result<ProfiledTitle, CatalogError> {
    let meta = cinemeta::get_meta(http, cache, cooldown, base, kind_path(kind), imdb_id).await?;
    to_profiled(kind, meta).ok_or(CatalogError::NotFound)
}

/// Cache-only read of a title's full metadata (zero network I/O).
pub(crate) async fn cached_profiled_title(
    cache: &ResponseCache,
    base: &str,
    kind: ContentKind,
    imdb_id: &str,
) -> Option<ProfiledTitle> {
    let meta = cinemeta::peek_meta(cache, base, kind_path(kind), imdb_id).await?;
    to_profiled(kind, meta)
}

/// Full metadata for many titles, at most `HYDRATE_CONCURRENCY` requests in flight via
/// a sliding-window semaphore (so one slow response never stalls the next batch);
/// titles that fail are skipped. Order follows `ids`.
pub(crate) async fn profiled_titles(
    http: &reqwest::Client,
    cache: &Arc<ResponseCache>,
    cooldown: &Arc<HostCooldown>,
    base: &str,
    kind: ContentKind,
    ids: &[String],
    deadline: Option<tokio::time::Instant>,
) -> Vec<ProfiledTitle> {
    if ids.is_empty() {
        return Vec::new();
    }
    let sem = Arc::new(Semaphore::new(crate::HYDRATE_CONCURRENCY));
    let mut set = tokio::task::JoinSet::new();
    for (idx, id) in ids.iter().enumerate() {
        let http = http.clone();
        let cache = Arc::clone(cache);
        let cooldown = Arc::clone(cooldown);
        let base = base.to_owned();
        let sem = Arc::clone(&sem);
        let id = id.clone();
        set.spawn(async move {
            let _permit = sem.acquire_owned().await.ok()?;
            Some((
                idx,
                profiled_title(&http, &cache, &cooldown, &base, kind, &id).await,
            ))
        });
    }
    collect_profiles(set, ids.len(), deadline).await
}

/// Keep completed results in source order and cancel outstanding optional work.
async fn collect_profiles<E: 'static>(
    mut set: tokio::task::JoinSet<Option<(usize, Result<ProfiledTitle, E>)>>,
    count: usize,
    deadline: Option<tokio::time::Instant>,
) -> Vec<ProfiledTitle> {
    let mut out: Vec<Option<ProfiledTitle>> = vec![None; count];
    while let Some(joined) = match deadline {
        Some(end) => tokio::time::timeout_at(end, set.join_next())
            .await
            .unwrap_or_default(),
        None => set.join_next().await,
    } {
        if let Ok(Some((idx, Ok(p)))) = joined
            && let Some(slot) = out.get_mut(idx)
        {
            *slot = Some(p);
        }
    }
    out.into_iter().flatten().collect()
}

const DAY: i64 = 86_400;
/// How far back a title still counts as a "new release".
pub(crate) const NEW_RELEASE_WINDOW_DAYS: i64 = 150;

/// Calendar year of a Unix timestamp (UTC).
pub(crate) fn year_of(unix: i64) -> u16 {
    // Howard Hinnant's civil_from_days.
    let z = unix.div_euclid(DAY) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    u16::try_from(year).unwrap_or(0)
}

/// Orders "New Releases": titles released in the last
/// [`NEW_RELEASE_WINDOW_DAYS`] (never in the future), ranked by popularity
/// with a freshness boost; unknown-date titles, unrated titles that aren't
/// clearly popular, and titles rated below 4 are dropped.
pub(crate) fn rank_new_releases(
    items: Vec<ProfiledTitle>,
    now_unix: i64,
    limit: usize,
) -> Vec<Title> {
    let mut seen = HashSet::new();
    let mut scored: Vec<(f64, Title)> = items
        .into_iter()
        .filter_map(|p| {
            let released = p.released_unix?;
            let age_days = (now_unix - released) / DAY;
            if !(0..=NEW_RELEASE_WINDOW_DAYS).contains(&age_days) {
                return None;
            }
            let pop = p.profile.popularity.filter(|v| v.is_finite() && *v > 0.0);
            // Unrated titles only make it when they are clearly popular
            // (brand-new blockbusters), otherwise they are noise.
            if p.profile.rating.is_none() && pop.is_none_or(|v| v < 1.5) {
                return None;
            }
            if p.profile.rating.is_some_and(|r| r < 4.0) {
                return None;
            }
            if !seen.insert(p.title.imdb_id().to_owned()) {
                return None;
            }
            #[allow(clippy::cast_precision_loss)] // age_days <= 150
            let freshness = 0.45 + 0.55 * (-(age_days as f64) / 60.0).exp();
            let mut score = (1.0 + pop.unwrap_or(0.05)).ln() * freshness;
            match p.profile.rating {
                Some(r) if r >= 7.0 => score *= 1.25,
                Some(r) if r < 5.5 => score *= 0.6,
                Some(_) => {}
                None => score *= 0.55,
            }
            Some((score, p.title))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().take(limit).map(|(_, t)| t).collect()
}

/// Orders "Top Rated on IMDb": by IMDb rating (highest first), popularity
/// breaking ties; unrated titles are dropped.
pub(crate) fn rank_top_rated(items: Vec<ProfiledTitle>, limit: usize) -> Vec<Title> {
    let mut seen = HashSet::new();
    let mut rated: Vec<(f32, f64, Title)> = items
        .into_iter()
        .filter_map(|p| {
            let r = p.profile.rating?;
            if !seen.insert(p.title.imdb_id().to_owned()) {
                return None;
            }
            Some((r, p.profile.popularity.unwrap_or(0.0), p.title))
        })
        .collect();
    rated.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.total_cmp(&a.1)));
    rated.into_iter().take(limit).map(|(_, _, t)| t).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::Images;

    const NOW: i64 = 1_795_737_600; // 2026-11-27

    fn movie(id: &str) -> Movie {
        Movie {
            imdb_id: id.into(),
            tmdb_id: None,
            title: id.into(),
            year: Some(2026),
            release: Default::default(),
            synopsis: String::new(),
            runtime_minutes: None,
            genres: vec![],
            rating: None,
            certification: None,
            trailer: None,
            directors: vec![],
            cast: vec![],
            images: Images::default(),
            torrents: vec![],
        }
    }

    fn pt(id: &str, days_ago: Option<i64>, pop: Option<f64>, rating: Option<f32>) -> ProfiledTitle {
        ProfiledTitle {
            profile: TitleProfile {
                imdb_id: id.into(),
                title: id.into(),
                genres: vec!["Drama".into()],
                rating,
                popularity: pop,
                ..TitleProfile::default()
            },
            released_unix: days_ago.map(|d| NOW - d * DAY),
            title: Title::Movie(movie(id)),
        }
    }

    fn ids(v: &[Title]) -> Vec<&str> {
        v.iter().map(Title::imdb_id).collect()
    }

    #[test]
    fn year_of_matches_calendar() {
        assert_eq!(year_of(NOW), 2026);
        assert_eq!(year_of(0), 1970);
        assert_eq!(year_of(1_735_689_599), 2024); // 2024-12-31T23:59:59Z
        assert_eq!(year_of(1_735_689_600), 2025);
    }

    #[test]
    fn new_releases_keep_only_recent_released_and_known_titles() {
        let ranked = rank_new_releases(
            vec![
                pt("fresh-hit", Some(10), Some(8.0), Some(7.4)),
                pt("older-hit", Some(120), Some(8.0), Some(7.4)),
                pt("upcoming", Some(-20), Some(20.0), None),
                pt("classic", Some(4000), Some(30.0), Some(9.0)),
                pt("no-date", None, Some(30.0), Some(8.0)),
                pt("obscure", Some(5), None, None),
                pt("unrated-niche", Some(5), Some(0.9), None),
                pt("flop", Some(5), Some(9.0), Some(3.1)),
                pt("fresh-hit", Some(10), Some(8.0), Some(7.4)),
            ],
            NOW,
            10,
        );
        assert_eq!(ids(&ranked), ["fresh-hit", "older-hit"]);
    }

    #[test]
    fn new_releases_weigh_popularity_against_freshness() {
        let ranked = rank_new_releases(
            vec![
                pt("niche-today", Some(1), Some(0.3), Some(6.5)),
                pt("blockbuster-month", Some(30), Some(12.0), Some(7.2)),
            ],
            NOW,
            10,
        );
        assert_eq!(ids(&ranked), ["blockbuster-month", "niche-today"]);
    }

    #[test]
    fn top_rated_sorts_by_imdb_rating_and_drops_unrated() {
        let ranked = rank_top_rated(
            vec![
                pt("good", Some(9000), Some(1.0), Some(8.5)),
                pt("best", Some(9000), Some(1.0), Some(9.3)),
                pt("unrated", Some(9000), Some(50.0), None),
                pt("tie-popular", Some(9000), Some(9.0), Some(8.5)),
            ],
            10,
        );
        assert_eq!(ids(&ranked), ["best", "tie-popular", "good"]);
    }

    #[test]
    fn source_urls_match_cinemeta_catalog_ids() {
        let base = cinemeta::DEFAULT_CATALOG_BASE;
        assert_eq!(
            source_url(
                base,
                ContentKind::Movie,
                &DiscoverSource::Popular {
                    genre: Some("science fiction".into()),
                    page: 2
                }
            ),
            "https://v3-cinemeta.strem.io/catalog/movie/top/genre=Sci-Fi&skip=50.json"
        );
        assert_eq!(
            source_url(
                base,
                ContentKind::Show,
                &DiscoverSource::NewIn {
                    year: 2026,
                    page: 1
                }
            ),
            "https://v3-cinemeta.strem.io/catalog/series/year/genre=2026.json"
        );
        assert_eq!(
            source_url(
                base,
                ContentKind::Movie,
                &DiscoverSource::Popular {
                    genre: None,
                    page: 1
                }
            ),
            "https://v3-cinemeta.strem.io/catalog/movie/top.json"
        );
        assert_eq!(
            source_url(
                base,
                ContentKind::Movie,
                &DiscoverSource::Featured { page: 2 }
            ),
            "https://v3-cinemeta.strem.io/catalog/movie/imdbRating/skip=50.json"
        );
    }

    #[tokio::test]
    async fn optional_deadline_keeps_fast_hits_without_waiting_for_stragglers() {
        let mut set = tokio::task::JoinSet::new();
        set.spawn(async { Some((1, Ok::<_, ()>(pt("tt2", None, None, None)))) });
        set.spawn(std::future::pending());
        let result = collect_profiles(
            set,
            2,
            Some(tokio::time::Instant::now() + std::time::Duration::from_millis(50)),
        )
        .await;
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].profile.imdb_id, "tt2");
    }
}
