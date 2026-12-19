//! The TMDB-only Home row "Hidden gems" (ADR 0055), built from the user's
//! own history. Best effort: empty when nothing qualifies or TMDB fails.

use super::lists::ymd;
use super::{CONCURRENCY, Details, LIST_TTL, TmdbProvider, map};
use crate::{TasteTitle, Title};
use phoenix_core::{ContentKind, Movie};
use phoenix_tmdb::{Kind, ListItem, Page, urls};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::Semaphore;

/// Most recent history titles looked at (their details are cached already).
const HISTORY_TAKE: usize = 60;
/// Hidden gems: TMDB score floor, in tenths.
pub(super) const GEM_SCORE_TENTHS: u8 = 75;
/// Hidden gems: vote window (well rated by few).
pub(super) const GEM_MIN_VOTES: u32 = 100;
/// See [`GEM_MIN_VOTES`].
pub(super) const GEM_MAX_VOTES: u32 = 1500;
/// Hidden gems rotate over this many pages, one a day.
const GEM_PAGES: u32 = 5;
/// The user's top movie genres hidden gems lean on.
const GEM_GENRES: usize = 3;
/// Genres hidden gems leave out unless the user's top genres include them
/// (animation, documentary, family, music, TV movie: fans rate them high, so
/// they would fill the row).
pub(super) const GEM_SKIP_GENRES: [u32; 5] = [16, 99, 10751, 10402, 10770];
/// Results on a TMDB discover page.
const TMDB_PAGE_SIZE: u32 = 20;
/// Hidden gems are feature length: well-loved shorts (music videos, short
/// films) would otherwise fill the row.
pub(super) const GEM_MIN_RUNTIME: u32 = 60;
/// Hidden gems are at least this old: a new title's first votes run high.
pub(super) const GEM_MIN_AGE_DAYS: i64 = 365;
/// Series genres a studio or Oldest series list leaves out unless picked
/// (kids, news, reality, soap, talk): a network's most popular shows are often these.
pub(super) const NETWORK_SKIP_GENRES: [u32; 5] = [10762, 10763, 10764, 10766, 10767];

impl TmdbProvider {
    /// Details of the user's most recent history titles that `keep` accepts,
    /// paired with them (failures dropped, most recent first).
    async fn history_details<'a>(
        self: &Arc<Self>,
        history: &'a [TasteTitle],
        keep: impl Fn(&TasteTitle) -> bool,
    ) -> Vec<(&'a TasteTitle, Details)> {
        let mut picked: Vec<&TasteTitle> = history.iter().filter(|t| keep(t)).collect();
        picked.sort_by_key(|t| std::cmp::Reverse(t.last_activity));
        picked.truncate(HISTORY_TAKE);
        let sem = Arc::new(Semaphore::new(CONCURRENCY));
        let mut set = tokio::task::JoinSet::new();
        for (i, t) in picked.iter().enumerate() {
            let this = Arc::clone(self);
            let sem = Arc::clone(&sem);
            let imdb = t.imdb_id.clone();
            let kind = super::kind_of(t.kind);
            set.spawn(async move {
                let _permit = sem.acquire_owned().await.ok();
                let details = match this.tmdb_id(kind, &imdb).await {
                    Ok(id) => this.details(kind, id).await,
                    Err(e) => Err(e),
                };
                (i, details)
            });
        }
        let mut done = Vec::new();
        while let Some(joined) = set.join_next().await {
            if let Ok((i, Ok(d))) = joined {
                done.push((i, d));
            }
        }
        done.sort_unstable_by_key(|(i, _)| *i);
        done.into_iter().map(|(i, d)| (picked[i], d)).collect()
    }

    /// Titles of a list page, hydrated, as Home cards (failures dropped).
    async fn row_titles(self: &Arc<Self>, kind: Kind, rows: &[ListItem]) -> Vec<Title> {
        let (details, _) = self.hydrate(&map::row_ids(rows, kind), None).await;
        details
            .iter()
            .filter_map(|d| match d {
                Details::Movie(m) => map::movie(m).map(Title::Movie),
                Details::Tv(s) => map::show_summary(s).map(Title::Show),
            })
            .collect()
    }

    /// "Hidden gems": well-rated movies few people voted on, at least a year
    /// old, in both of the user's top two genres (any of the top three when
    /// that finds too few); a different page each day.
    pub(crate) async fn hidden_gems(
        self: &Arc<Self>,
        history: &[TasteTitle],
        exclude: &HashSet<String>,
        now: i64,
        limit: usize,
    ) -> Vec<Movie> {
        let seen = self
            .history_details(history, |t| t.kind == ContentKind::Movie && t.weight > 0.0)
            .await;
        let mut genre_weight: HashMap<u32, f32> = HashMap::new();
        for (t, d) in &seen {
            if let Details::Movie(m) = d {
                for g in &m.genres {
                    if let Ok(id) = u32::try_from(g.id) {
                        *genre_weight.entry(id).or_default() += t.weight;
                    }
                }
            }
        }
        let mut top: Vec<(u32, f32)> = genre_weight.into_iter().collect();
        top.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let genres: Vec<u32> = top.into_iter().take(GEM_GENRES).map(|(g, _)| g).collect();
        let without: Vec<u32> = GEM_SKIP_GENRES
            .into_iter()
            .filter(|g| !genres.contains(g))
            .collect();
        let before = ymd(now - GEM_MIN_AGE_DAYS * 86_400);
        let url = |page: u32, all: bool| {
            urls::discover(
                Kind::Movie,
                &urls::Discover {
                    page,
                    sort: "vote_average.desc",
                    genres: if all {
                        genres.iter().copied().take(2).collect()
                    } else {
                        genres.clone()
                    },
                    all_genres: all,
                    without_genres: without.clone(),
                    date_lte: Some(before.clone()),
                    vote_count_gte: Some(GEM_MIN_VOTES),
                    vote_count_lte: Some(GEM_MAX_VOTES),
                    vote_average_gte_tenths: Some(GEM_SCORE_TENTHS),
                    runtime_gte: Some(GEM_MIN_RUNTIME),
                    ..urls::Discover::default()
                },
            )
        };
        // Both top genres first; any of the top three if that is too narrow.
        let mut all = genres.len() >= 2;
        let mut first = self
            .get_json::<Page<ListItem>>(&url(1, all), LIST_TTL)
            .await;
        if all
            && first
                .as_ref()
                .is_ok_and(|p| usize::try_from(p.total_results).unwrap_or(0) < limit)
        {
            all = false;
            first = self
                .get_json::<Page<ListItem>>(&url(1, all), LIST_TTL)
                .await;
        }
        let Ok(first) = first else {
            return Vec::new();
        };
        // Only full pages take turns: a short last page would make a short row.
        let pages = (first.total_results / TMDB_PAGE_SIZE).clamp(1, GEM_PAGES);
        let day = u32::try_from(now.div_euclid(86_400).rem_euclid(i64::from(pages))).unwrap_or(0);
        let rows = if day == 0 {
            first.results
        } else {
            match self
                .get_json::<Page<ListItem>>(&url(day + 1, all), LIST_TTL)
                .await
            {
                Ok(p) if !p.results.is_empty() => p.results,
                _ => first.results,
            }
        };
        let skip: HashSet<&str> = history
            .iter()
            .map(|t| t.imdb_id.as_str())
            .chain(exclude.iter().map(String::as_str))
            .collect();
        self.row_titles(Kind::Movie, &rows)
            .await
            .into_iter()
            .filter_map(|t| match t {
                Title::Movie(m) if !skip.contains(m.imdb_id.as_str()) => Some(m),
                _ => None,
            })
            .take(limit)
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::test_server::{Canned, start};
    use super::*;
    use phoenix_tmdb::TmdbToken;

    /// 2026-12-19, 12:00 UTC.
    const NOW: i64 = 1_798_113_600;

    fn film(id: u64, date: &str, extra: &str) -> String {
        format!(
            r#"{{"id":{id},"imdb_id":"tt{id:07}","title":"Film {id}","release_date":"{date}",
            "genres":[{{"id":18,"name":"Drama"}}],"vote_average":7.8,"vote_count":400{extra}}}"#
        )
    }

    fn find(id: u64, tv: bool) -> (String, u16, String) {
        let hit = format!(r#"[{{"id":{id}}}]"#);
        let body = if tv {
            format!(r#"{{"movie_results":[],"tv_results":{hit}}}"#)
        } else {
            format!(r#"{{"movie_results":{hit},"tv_results":[]}}"#)
        };
        (format!("/3/find/tt{id:07}"), 200, body)
    }

    fn page(ids: &[u64], total: u32) -> String {
        let rows: Vec<String> = ids.iter().map(|id| format!(r#"{{"id":{id}}}"#)).collect();
        format!(
            r#"{{"page":1,"total_pages":3,"total_results":{total},"results":[{}]}}"#,
            rows.join(",")
        )
    }

    async fn provider(routes: Vec<(String, u16, String)>) -> (Arc<TmdbProvider>, Arc<Canned>) {
        let canned = Arc::new(Canned {
            routes,
            ..Canned::default()
        });
        let base = start(Arc::clone(&canned)).await;
        let p = TmdbProvider::with_base(
            TmdbToken::new("eyJtest-token").unwrap(),
            reqwest::Client::new(),
            None,
            &base,
        );
        (Arc::new(p), canned)
    }

    fn taste(id: u64, kind: ContentKind, finished: bool, at: i64) -> TasteTitle {
        TasteTitle {
            imdb_id: format!("tt{id:07}"),
            kind,
            finished,
            weight: 1.0,
            last_activity: at,
        }
    }

    #[tokio::test]
    async fn hidden_gems_lean_on_top_genres_and_rotate_daily() {
        let mut routes = vec![
            find(1, false),
            ("/3/movie/1?".into(), 200, film(1, "2020-01-01", "")),
            ("~/3/discover/movie page=1&".into(), 200, page(&[31, 1], 60)),
            ("~/3/discover/movie page=2&".into(), 200, page(&[32], 60)),
            ("~/3/discover/movie page=3&".into(), 200, page(&[33], 60)),
        ];
        for id in 31..=33 {
            routes.push((format!("/3/movie/{id}?"), 200, film(id, "2015-01-01", "")));
        }
        let (p, canned) = provider(routes).await;
        let history = [taste(1, ContentKind::Movie, true, 1)];
        // Day 0 of 3 pages: page 1, without the watched title.
        let day0 = 3 * 86_400 * 7_000;
        let gems: Vec<String> = p
            .hidden_gems(&history, &HashSet::new(), day0, 20)
            .await
            .into_iter()
            .map(|m| m.imdb_id)
            .collect();
        assert_eq!(gems, ["tt0000031"]);
        let next: Vec<String> = p
            .hidden_gems(&history, &HashSet::new(), day0 + 86_400, 20)
            .await
            .into_iter()
            .map(|m| m.imdb_id)
            .collect();
        assert_eq!(next, ["tt0000032"], "the next day shows the next page");
        let asked = canned.asked.lock().unwrap();
        let first = asked
            .iter()
            .find(|u| u.contains("/discover/movie"))
            .unwrap();
        for part in [
            "with_genres=18",
            "without_genres=16%2C99%2C10751%2C10402%2C10770",
            "primary_release_date.lte=2026-07-01",
            "vote_count.gte=100",
            "vote_count.lte=1500",
            "vote_average.gte=7.5",
            "with_runtime.gte=60",
        ] {
            assert!(first.contains(part), "{part} in {first}");
        }
    }

    #[tokio::test]
    async fn hidden_gems_skip_a_short_last_page() {
        let mut routes = vec![
            // 50 results: two full pages and a short third one.
            ("~/3/discover/movie page=1&".into(), 200, page(&[31], 50)),
            ("~/3/discover/movie page=2&".into(), 200, page(&[32], 50)),
            ("~/3/discover/movie page=3&".into(), 200, page(&[33], 50)),
        ];
        for id in 31..=33 {
            routes.push((format!("/3/movie/{id}?"), 200, film(id, "2015-01-01", "")));
        }
        let (p, _) = provider(routes).await;
        let day2 = 3 * 86_400 * 7_000 + 2 * 86_400;
        let gems = p.hidden_gems(&[], &HashSet::new(), day2, 20).await;
        assert_eq!(
            gems[0].imdb_id, "tt0000031",
            "day 2 of 2 full pages is page 1"
        );
    }

    #[tokio::test]
    async fn hidden_gems_without_history_are_general() {
        let routes = vec![
            ("~/3/discover/movie page=1&".into(), 200, page(&[31], 10)),
            ("/3/movie/31?".into(), 200, film(31, "2015-01-01", "")),
        ];
        let (p, canned) = provider(routes).await;
        let gems = p.hidden_gems(&[], &HashSet::new(), NOW, 20).await;
        assert_eq!(gems.len(), 1);
        let asked = canned.asked.lock().unwrap();
        assert!(!asked.iter().any(|u| u.contains("with_genres")));
    }
}
