//! Loading the title lists in the background: slowly, never while a video
//! plays, and going on where the last run stopped.

use super::list::{Kept, Row};
use super::{Source, TitleLists};
use crate::cache::HostCooldown;
use crate::tmdb::{TmdbProvider, map, title_page_url};
use crate::{CatalogError, cinemeta};
use phoenix_tmdb::{Kind, ListItem, urls};
use serde::Deserialize;
use std::collections::HashMap;
use std::time::Duration;

/// Cinemeta's own list for searching while typing: about 20,000 titles.
pub(crate) const CINEMETA_FEED: &str = "https://cinemeta-catalogs.strem.io/feed.json";

const DAY: i64 = 86_400;
/// How long Cinemeta's list is used.
const FEED_AGE: i64 = 7 * DAY;
/// It is one big answer (3.8 MB).
const FEED_TIMEOUT: Duration = Duration::from_secs(60);
/// How often a paused load looks whether it may go on.
const PAUSE: Duration = Duration::from_secs(2);
/// Pages or lookups between two saves.
const SAVE_EVERY: usize = 50;
/// TMDB titles with fewer votes often have no IMDb id (one series in ten).
const SURE_VOTES: u32 = 100;

/// A run of TMDB pages that belongs to the list.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pages {
    pub name: &'static str,
    /// 20 titles each.
    pub pages: u32,
    /// Loaded again after this many seconds.
    pub age: i64,
    pub sort: &'static str,
    /// Only titles since January of last year.
    pub recent: bool,
}

/// What is loaded for movies and for series: the classics, what is popular
/// now, and the best known new ones, which have few votes yet.
const PAGES: [Pages; 3] = [
    Pages {
        name: "popular",
        pages: 50,
        age: 7 * DAY,
        sort: "popularity.desc",
        recent: false,
    },
    Pages {
        name: "recent",
        pages: 40,
        age: 7 * DAY,
        sort: "vote_count.desc",
        recent: true,
    },
    Pages {
        name: "votes",
        pages: 250,
        age: 30 * DAY,
        sort: "vote_count.desc",
        recent: false,
    },
];

/// How well known a TMDB title is: its votes and how popular it is now.
pub(crate) fn tmdb_fame(votes: u32, popularity: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let (votes, popularity) = (votes as f32, popularity.max(0.0) as f32);
    round(votes.ln_1p() / 4.0 + popularity.ln_1p() / 2.0)
}

/// How well known the title at `rank` of `total` in Cinemeta's list is.
fn feed_fame(rank: usize, total: usize) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let (rank, total) = (rank.max(1) as f32, total.max(1) as f32);
    round((total.ln() - rank.ln()) / 2.0)
}

/// Two digits are plenty and keep the file small.
fn round(fame: f32) -> f32 {
    (fame * 100.0).round() / 100.0
}

fn row_of(item: &ListItem, kind: Kind, known: &HashMap<(Kind, u64), String>) -> Option<Row> {
    let title = item.display_title().trim().to_owned();
    let date = match kind {
        Kind::Movie => item.release_date.as_deref(),
        Kind::Tv => item.first_air_date.as_deref(),
    };
    let votes = item.vote_count.unwrap_or(0);
    let imdb = known.get(&(kind, item.id)).cloned();
    (!title.is_empty()).then(|| Row {
        unsure: imdb.is_none() && votes < SURE_VOTES,
        imdb,
        tmdb: Some(item.id),
        title,
        year: map::year(date),
        poster: item.poster_path.clone(),
        fame: tmdb_fame(votes, item.popularity.unwrap_or(0.0)),
    })
}

fn kind_of(shows: bool) -> Kind {
    if shows { Kind::Tv } else { Kind::Movie }
}

/// One title of Cinemeta's list.
#[derive(Deserialize)]
struct FeedTitle {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default, rename = "releaseInfo")]
    release_info: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    poster: Option<String>,
    /// The most popular title has the highest number.
    #[serde(default)]
    popularity: f64,
}

/// Cinemeta's list as rows, movies and series apart.
fn feed_rows(body: &[u8]) -> Result<(Vec<Row>, Vec<Row>), CatalogError> {
    let feed: Vec<FeedTitle> = serde_json::from_slice(body)?;
    let of_kind = |kind: &str| {
        let mut titles: Vec<&FeedTitle> = feed.iter().filter(|t| t.kind == kind).collect();
        titles.sort_by(|a, b| b.popularity.total_cmp(&a.popularity));
        let total = titles.len();
        titles
            .into_iter()
            .enumerate()
            .filter(|(_, t)| crate::is_valid_imdb_id(&t.id) && !t.name.trim().is_empty())
            .map(|(i, t)| Row {
                imdb: Some(t.id.trim().to_owned()),
                title: t.name.trim().to_owned(),
                year: map::year(t.release_info.as_deref()),
                poster: t.poster.clone().filter(|p| !p.is_empty()),
                fame: feed_fame(i + 1, total),
                ..Row::default()
            })
            .collect()
    };
    Ok((of_kind("movie"), of_kind("series")))
}

/// How a load behaves: as in the app, or fast and small in tests.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pace<'a> {
    pub pages: &'a [Pages],
    /// Between two requests.
    pub wait: Duration,
}

impl Default for Pace<'_> {
    fn default() -> Self {
        Self {
            pages: &PAGES,
            wait: Duration::from_millis(200),
        }
    }
}

/// Whether what was loaded at `loaded` has to be loaded again. A clock that was
/// set back counts as old too.
fn is_old(loaded: Option<i64>, age: i64, now: i64) -> bool {
    loaded.is_none_or(|at| at > now || now - at >= age)
}

impl TitleLists {
    /// Waits for the next request's turn. `false` when `wanted` says that this
    /// list is no longer used.
    async fn turn(&self, wait: Duration, wanted: &(impl Fn() -> bool + Sync)) -> bool {
        tokio::time::sleep(wait).await;
        while self.is_paused() && wanted() {
            tokio::time::sleep(PAUSE).await;
        }
        wanted()
    }

    /// Loads what is missing or old of TMDB's list. Every run goes on where
    /// the last one stopped. Does nothing while another load runs.
    pub(crate) async fn load_tmdb(
        &self,
        tmdb: &TmdbProvider,
        now: i64,
        pace: Pace<'_>,
        wanted: impl Fn() -> bool + Sync,
    ) -> Result<(), CatalogError> {
        let Ok(_one) = self.loading.try_lock() else {
            return Ok(());
        };
        if self.dir.is_none() {
            return Ok(());
        }
        let mut kept = self.read(Source::Tmdb);
        let known = known_ids(&kept);
        for pages in pace.pages {
            for shows in [false, true] {
                let part = kept.part(pages.name, shows);
                if part.next_page.is_none() && is_old(part.loaded, pages.age, now) {
                    part.next_page = Some(1);
                    part.coming.clear();
                }
            }
        }
        let mut unsaved = 0;
        let done = self
            .fill(tmdb, &mut kept, &known, now, pace, &wanted, &mut unsaved)
            .await;
        // Also after an error: the next run goes on from here.
        if unsaved > 0 {
            self.write(Source::Tmdb, &kept).await;
        }
        done
    }

    #[allow(clippy::too_many_arguments)] // one caller
    async fn fill(
        &self,
        tmdb: &TmdbProvider,
        kept: &mut Kept,
        known: &HashMap<(Kind, u64), String>,
        now: i64,
        pace: Pace<'_>,
        wanted: &(impl Fn() -> bool + Sync),
        unsaved: &mut usize,
    ) -> Result<(), CatalogError> {
        // One page of every part in turn, so the best known titles of each are
        // there after the first seconds.
        loop {
            let mut asked = false;
            for pages in pace.pages {
                for shows in [false, true] {
                    let Some(page) = kept.part(pages.name, shows).next_page else {
                        continue;
                    };
                    if !self.turn(pace.wait, wanted).await {
                        return Ok(());
                    }
                    asked = true;
                    let kind = kind_of(shows);
                    let url = title_page_url(kind, pages.sort, pages.recent, page, now);
                    let answer: phoenix_tmdb::Page<ListItem> = tmdb.get_once(&url).await?;
                    // These pages always have titles. Without any, the list of
                    // before is worth more.
                    if page == 1 && answer.results.is_empty() {
                        return Err(CatalogError::Upstream("the title list is empty".into()));
                    }
                    let part = kept.part(pages.name, shows);
                    part.coming
                        .extend(answer.results.iter().filter_map(|i| row_of(i, kind, known)));
                    if page < pages.pages.min(answer.total_pages) {
                        part.next_page = Some(page + 1);
                    } else {
                        part.rows = std::mem::take(&mut part.coming);
                        part.next_page = None;
                        part.loaded = Some(now);
                    }
                    self.save_sometimes(kept, unsaved).await;
                }
            }
            if !asked {
                break;
            }
        }
        self.ask_unsure(tmdb, kept, pace, wanted, unsaved).await
    }

    /// Asks TMDB for the IMDb id of every title that may have none, and drops
    /// the ones that don't.
    async fn ask_unsure(
        &self,
        tmdb: &TmdbProvider,
        kept: &mut Kept,
        pace: Pace<'_>,
        wanted: &(impl Fn() -> bool + Sync),
        unsaved: &mut usize,
    ) -> Result<(), CatalogError> {
        loop {
            // The best known first.
            let next = kept
                .parts
                .iter()
                .flat_map(|p| p.rows.iter().map(|r| (p.shows, r)))
                .filter(|(_, r)| r.unsure)
                .max_by(|a, b| a.1.fame.total_cmp(&b.1.fame))
                .and_then(|(shows, r)| Some((shows, r.tmdb?)));
            let Some((shows, id)) = next else {
                return Ok(());
            };
            if !self.turn(pace.wait, wanted).await {
                return Ok(());
            }
            let found = tmdb
                .get_once::<phoenix_tmdb::ExternalIds>(&urls::external_ids(kind_of(shows), id))
                .await;
            let imdb = match found {
                Ok(ids) => ids.imdb_id.filter(|i| crate::is_valid_imdb_id(i)),
                Err(e) if e.is_missing_title() => None,
                Err(e) => return Err(e),
            };
            for part in kept.parts.iter_mut().filter(|p| p.shows == shows) {
                match &imdb {
                    Some(imdb) => {
                        for row in part.rows.iter_mut().filter(|r| r.tmdb == Some(id)) {
                            row.imdb = Some(imdb.clone());
                            row.unsure = false;
                        }
                    }
                    None => part.rows.retain(|r| r.tmdb != Some(id) || !r.unsure),
                }
            }
            self.save_sometimes(kept, unsaved).await;
        }
    }

    async fn save_sometimes(&self, kept: &Kept, unsaved: &mut usize) {
        *unsaved += 1;
        if *unsaved >= SAVE_EVERY {
            self.write(Source::Tmdb, kept).await;
            *unsaved = 0;
        }
    }

    /// Loads Cinemeta's list when it is missing or old.
    pub(crate) async fn load_cinemeta(
        &self,
        http: &reqwest::Client,
        cooldown: &HostCooldown,
        url: &str,
        now: i64,
        wanted: impl Fn() -> bool + Sync,
    ) -> Result<(), CatalogError> {
        let Ok(_one) = self.loading.try_lock() else {
            return Ok(());
        };
        if self.dir.is_none() {
            return Ok(());
        }
        let mut kept = self.read(Source::Cinemeta);
        let due = |kept: &mut Kept, shows| is_old(kept.part("feed", shows).loaded, FEED_AGE, now);
        if !(due(&mut kept, false) || due(&mut kept, true))
            || !self.turn(Duration::ZERO, &wanted).await
        {
            return Ok(());
        }
        let body =
            cinemeta::request_bytes(cooldown, url, Some(FEED_TIMEOUT), || http.get(url)).await?;
        let (movies, shows) = feed_rows(&body)?;
        if movies.is_empty() && shows.is_empty() {
            return Err(CatalogError::Upstream("the title list is empty".into()));
        }
        for (rows, is_shows) in [(movies, false), (shows, true)] {
            let part = kept.part("feed", is_shows);
            part.rows = rows;
            part.loaded = Some(now);
        }
        self.write(Source::Cinemeta, &kept).await;
        Ok(())
    }
}

/// The IMDb ids that were asked for before.
fn known_ids(kept: &Kept) -> HashMap<(Kind, u64), String> {
    kept.parts
        .iter()
        .flat_map(|p| p.all().map(|r| (kind_of(p.shows), r)))
        .filter_map(|(kind, r)| Some(((kind, r.tmdb?), r.imdb.clone()?)))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::tmdb::test_server::{Canned, start};
    use phoenix_tmdb::TmdbToken;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const NOW: i64 = 1_798_000_000; // December 2026

    /// Two pages of popular titles, one of recent ones.
    const SMALL: [Pages; 2] = [
        Pages {
            name: "popular",
            pages: 2,
            age: 7 * DAY,
            sort: "popularity.desc",
            recent: false,
        },
        Pages {
            name: "recent",
            pages: 1,
            age: 30 * DAY,
            sort: "vote_count.desc",
            recent: true,
        },
    ];

    const PACE: Pace<'static> = Pace {
        pages: &SMALL,
        wait: Duration::ZERO,
    };

    /// An empty folder of its own, removed at the end.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            static N: AtomicUsize = AtomicUsize::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("phoenix-titles-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Self(dir)
        }

        fn lists(&self) -> TitleLists {
            TitleLists::new(Some(&self.0))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn page(rows: &str) -> String {
        format!(r#"{{"page":1,"total_pages":9,"total_results":99,"results":[{rows}]}}"#)
    }

    fn canned() -> Arc<Canned> {
        let route = |path: &str, body: String| (path.to_owned(), 200, body);
        Arc::new(Canned {
            routes: vec![
                route(
                    "~/discover/movie popularity page=1",
                    page(
                        r#"{"id":1,"title":"Sintel","release_date":"2010-09-27","vote_count":900,"popularity":20}"#,
                    ),
                ),
                route(
                    "~/discover/movie popularity page=2",
                    page(
                        r#"{"id":2,"title":"Sintel Returns","vote_count":3},{"id":3,"title":"Sintel Lost","vote_count":4}"#,
                    ),
                ),
                route(
                    "~/discover/movie vote_count primary_release_date.gte=2025-01-01",
                    page(
                        r#"{"id":1,"title":"Sintel","release_date":"2010-09-27","vote_count":900}"#,
                    ),
                ),
                route(
                    "~/discover/tv",
                    page(
                        r#"{"id":1,"name":"Sintel: The Series","first_air_date":"2020-01-01","vote_count":150}"#,
                    ),
                ),
                route(
                    "/3/movie/2/external_ids",
                    r#"{"id":2,"imdb_id":"tt0000002"}"#.into(),
                ),
                route(
                    "/3/movie/3/external_ids",
                    r#"{"id":3,"imdb_id":null}"#.into(),
                ),
            ],
            ..Canned::default()
        })
    }

    async fn provider(canned: &Arc<Canned>) -> TmdbProvider {
        let base = start(Arc::clone(canned)).await;
        let token = TmdbToken::new("eyJx").unwrap();
        TmdbProvider::with_base(token, reqwest::Client::new(), None, &base)
    }

    fn asked(canned: &Canned) -> usize {
        canned.asked.lock().unwrap().len()
    }

    fn movies(lists: &TitleLists, text: &str) -> Vec<(String, Option<String>)> {
        let found = lists.search(Source::Tmdb, text, 9).movies;
        let of = |f: super::super::FoundTitle| (f.title.title, f.title.imdb_id);
        found.into_iter().map(of).collect()
    }

    #[tokio::test]
    async fn the_list_is_loaded_once_and_only_with_titles_that_can_be_opened() {
        let (folder, canned) = (Folder::new(), canned());
        let tmdb = provider(&canned).await;
        let lists = folder.lists();
        assert!(movies(&lists, "sintel").is_empty(), "not loaded yet");
        lists.load_tmdb(&tmdb, NOW, PACE, || true).await.unwrap();
        // Six pages and two titles with few votes.
        assert_eq!(asked(&canned), 8);
        let sintel = ("Sintel".to_owned(), None);
        let returns = ("Sintel Returns".to_owned(), Some("tt0000002".to_owned()));
        assert_eq!(movies(&lists, "sintel"), [sintel, returns]);
        let shows = lists.search(Source::Tmdb, "sintel", 9).shows;
        assert_eq!(shows[0].title.year, Some(2020));

        // The next start finds it on the device and asks nothing.
        let lists = folder.lists();
        assert_eq!(movies(&lists, "sintel").len(), 2);
        lists
            .load_tmdb(&tmdb, NOW + DAY, PACE, || true)
            .await
            .unwrap();
        assert_eq!(asked(&canned), 8);
    }

    #[tokio::test]
    async fn old_parts_are_renewed_and_known_ids_not_asked_again() {
        let (folder, canned) = (Folder::new(), canned());
        let tmdb = provider(&canned).await;
        let lists = folder.lists();
        lists.load_tmdb(&tmdb, NOW, PACE, || true).await.unwrap();
        lists
            .load_tmdb(&tmdb, NOW + 8 * DAY, PACE, || true)
            .await
            .unwrap();
        // Four pages of popular titles, and the one that had no IMDb id.
        assert_eq!(asked(&canned), 8 + 5);
        assert_eq!(movies(&lists, "sintel").len(), 2);
    }

    #[tokio::test]
    async fn a_load_that_fails_goes_on_where_it_stopped() {
        let (folder, canned) = (Folder::new(), canned());
        let tmdb = provider(&canned).await;
        *canned.broken.lock().unwrap() = Some("~/discover/movie page=2".into());
        let lists = folder.lists();
        lists
            .load_tmdb(&tmdb, NOW, PACE, || true)
            .await
            .unwrap_err();
        assert_eq!(movies(&lists, "sintel").len(), 1, "what came is used");
        assert_eq!(asked(&canned), 5);
        *canned.broken.lock().unwrap() = None;
        let lists = folder.lists();
        lists.load_tmdb(&tmdb, NOW, PACE, || true).await.unwrap();
        // Page 2 of movies and of series, two ids.
        assert_eq!(asked(&canned), 5 + 4);
        assert_eq!(movies(&lists, "sintel").len(), 2);
    }

    #[tokio::test]
    async fn an_empty_answer_does_not_replace_the_list() {
        let (folder, canned) = (Folder::new(), canned());
        let tmdb = provider(&canned).await;
        let lists = folder.lists();
        lists.load_tmdb(&tmdb, NOW, PACE, || true).await.unwrap();
        let nothing = Arc::new(Canned {
            routes: vec![(
                "/3/discover/".into(),
                200,
                r#"{"page":1,"total_pages":0,"total_results":0,"results":[]}"#.into(),
            )],
            ..Canned::default()
        });
        let empty = provider(&nothing).await;
        let later = NOW + 8 * DAY;
        let answer = lists.load_tmdb(&empty, later, PACE, || true).await;
        assert!(answer.is_err());
        assert_eq!(movies(&lists, "sintel").len(), 2, "still there");
        // And asked for again, not only in a week.
        lists.load_tmdb(&tmdb, later, PACE, || true).await.unwrap();
        assert_eq!(movies(&lists, "sintel").len(), 2);
    }

    #[tokio::test]
    async fn a_damaged_file_is_loaded_again() {
        let (folder, canned) = (Folder::new(), canned());
        let tmdb = provider(&canned).await;
        let lists = folder.lists();
        lists.load_tmdb(&tmdb, NOW, PACE, || true).await.unwrap();
        std::fs::write(folder.0.join("titles/tmdb.json"), b"{\"version\":1,\"par").unwrap();
        let lists = folder.lists();
        assert!(movies(&lists, "sintel").is_empty());
        lists.load_tmdb(&tmdb, NOW, PACE, || true).await.unwrap();
        assert_eq!(movies(&lists, "sintel").len(), 2);
    }

    #[tokio::test]
    async fn loading_waits_for_a_video_and_ends_with_the_source() {
        let (folder, canned) = (Folder::new(), canned());
        let tmdb = provider(&canned).await;
        let lists = folder.lists();
        lists.pause(true);
        let load = lists.load_tmdb(&tmdb, NOW, PACE, || true);
        let waited = tokio::time::timeout(Duration::from_millis(300), load).await;
        assert!(waited.is_err());
        assert_eq!(asked(&canned), 0);
        // TMDB was switched off meanwhile: it ends although still paused.
        lists.load_tmdb(&tmdb, NOW, PACE, || false).await.unwrap();
        lists.pause(false);
        assert_eq!(asked(&canned), 0);
    }

    #[tokio::test]
    async fn a_refused_token_is_noticed() {
        let canned = Arc::new(Canned {
            routes: vec![(
                "/3/".into(),
                401,
                r#"{"status_code":7,"success":false}"#.into(),
            )],
            ..Canned::default()
        });
        let tmdb = provider(&canned).await;
        let answer = Folder::new()
            .lists()
            .load_tmdb(&tmdb, NOW, PACE, || true)
            .await;
        assert!(matches!(answer, Err(CatalogError::Unauthorized)));
        assert!(tmdb.is_rejected());
    }

    #[tokio::test]
    async fn cinemetas_list_is_one_request_a_week() {
        let feed = r#"[
            {"id":"tt0000001","name":"Sintel","releaseInfo":"2010","type":"movie","poster":"https://img.example.test/1","popularity":2},
            {"id":"tt0000002","name":"Sintel Two","releaseInfo":"2024-","type":"movie","poster":"","popularity":9},
            {"id":"tt0000003","name":"Sintel: The Series","releaseInfo":"2019–2022","type":"series","popularity":4},
            {"id":"other:4","name":"Sintel Four","type":"movie","popularity":99},
            {"id":"tt0000005","name":"Sintel Live","type":"channel","popularity":99}]"#;
        let canned = Arc::new(Canned {
            routes: vec![("/3/feed.json".into(), 200, feed.into())],
            ..Canned::default()
        });
        let url = format!("{}/feed.json", start(Arc::clone(&canned)).await);
        let (folder, http, cooldown) = (
            Folder::new(),
            reqwest::Client::new(),
            HostCooldown::default(),
        );
        let lists = folder.lists();
        for day in [0, 1, 6] {
            let now = NOW + day * DAY;
            lists
                .load_cinemeta(&http, &cooldown, &url, now, || true)
                .await
                .unwrap();
        }
        assert_eq!(asked(&canned), 1);
        lists
            .load_cinemeta(&http, &cooldown, &url, NOW + 7 * DAY, || true)
            .await
            .unwrap();
        assert_eq!(asked(&canned), 2);

        let found = lists.search(Source::Cinemeta, "sintel", 9);
        let of = |f: &super::super::FoundTitle| (f.title.imdb_id.clone().unwrap(), f.title.year);
        // "Sintel" is the whole title, the other one is better known.
        let expected = [
            ("tt0000001".to_owned(), Some(2010)),
            ("tt0000002".to_owned(), Some(2024)),
        ];
        assert_eq!(found.movies.iter().map(of).collect::<Vec<_>>(), expected);
        assert_eq!(found.movies[1].title.poster, None);
        assert_eq!(of(&found.shows[0]), ("tt0000003".to_owned(), Some(2019)));
        assert!(lists.search(Source::Tmdb, "sintel", 9).movies.is_empty());
    }

    #[test]
    fn a_clock_set_back_does_not_keep_a_list_forever() {
        assert!(is_old(None, DAY, NOW));
        assert!(!is_old(Some(NOW), DAY, NOW));
        assert!(is_old(Some(NOW), DAY, NOW + DAY));
        assert!(is_old(Some(NOW + 400 * DAY), DAY, NOW));
    }
}
