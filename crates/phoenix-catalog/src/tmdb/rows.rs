//! TMDB-only Home rows (ADR 0055), built from the user's own history:
//! "Complete the collection", "From <studio>" / "On <network>" and
//! "Hidden gems". Best effort: empty when nothing qualifies or TMDB fails.

use super::lists::ymd;
use super::{CONCURRENCY, Details, LIST_TTL, STABLE_TTL, TmdbProvider, map};
use crate::{CollectionMovie, StudioRow, TasteTitle, Title};
use phoenix_core::{ContentKind, Movie};
use phoenix_tmdb::{Collection, Kind, ListItem, NamedId, Page, urls};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::Semaphore;

/// Most recent history titles looked at (their details are cached already).
const HISTORY_TAKE: usize = 60;
/// Collections "Complete the collection" looks at.
const COLLECTIONS: usize = 8;
/// A studio or network needs this many of the user's titles.
const STUDIO_MIN_TITLES: usize = 3;
/// Best studios (and networks) whose size is looked up.
const STUDIO_CANDIDATES: usize = 4;
/// Votes a title in a studio row needs.
const STUDIO_VOTES: u32 = 100;
/// A studio row with fewer titles than this is not shown.
const ROW_MIN: usize = 5;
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
/// Series genres a network row leaves out (kids, news, reality, soap, talk):
/// a network's most popular shows are often these, not its drama.
pub(super) const NETWORK_SKIP_GENRES: [u32; 5] = [10762, 10763, 10764, 10766, 10767];

/// A collection's display name: "Dune Collection" → "Dune".
fn collection_name(name: &str) -> String {
    let name = name.trim();
    name.strip_suffix(" Collection")
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or(name)
        .to_owned()
}

/// Adds `weight` to each of `names` (once per title).
fn tally(into: &mut HashMap<u64, (String, f32, usize)>, names: &[NamedId], weight: f32) {
    let mut once = HashSet::new();
    for n in names.iter().filter(|n| n.id > 0 && once.insert(n.id)) {
        let slot = into.entry(n.id).or_insert_with(|| (n.name.clone(), 0.0, 0));
        slot.1 += weight;
        slot.2 += 1;
    }
}

/// How strongly a studio stands for the user's taste: their weight for it,
/// less for giants that made a bit of everything (`total` = titles TMDB lists).
fn studio_score(weight: f32, total: u32) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let size = (total as f32 + 2.0).ln();
    weight / size
}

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

    /// "Complete the collection": the released parts not yet watched of the
    /// collections of movies the user finished; the most recently watched
    /// collection first, parts in release order.
    pub(crate) async fn collection_row(
        self: &Arc<Self>,
        history: &[TasteTitle],
        exclude: &HashSet<String>,
        now: i64,
        limit: usize,
    ) -> Vec<CollectionMovie> {
        let finished = self
            .history_details(history, |t| t.kind == ContentKind::Movie && t.finished)
            .await;
        let mut ids: Vec<u64> = Vec::new();
        for (_, d) in &finished {
            if let Details::Movie(m) = d
                && let Some(c) = &m.belongs_to_collection
                && c.id > 0
                && !ids.contains(&c.id)
            {
                ids.push(c.id);
            }
        }
        ids.truncate(COLLECTIONS);
        let mut set = tokio::task::JoinSet::new();
        for (i, id) in ids.into_iter().enumerate() {
            let this = Arc::clone(self);
            set.spawn(async move {
                let c = this
                    .get_json::<Collection>(&urls::collection(id), STABLE_TTL)
                    .await;
                (i, c)
            });
        }
        let mut collections = Vec::new();
        while let Some(joined) = set.join_next().await {
            if let Ok((i, Ok(c))) = joined {
                collections.push((i, c));
            }
        }
        collections.sort_unstable_by_key(|(i, _)| *i);

        let skip: HashSet<&str> = history
            .iter()
            .map(|t| t.imdb_id.as_str())
            .chain(exclude.iter().map(String::as_str))
            .collect();
        let today = ymd(now);
        let mut out = Vec::new();
        for (_, c) in collections {
            let mut parts: Vec<&ListItem> = c
                .parts
                .iter()
                .filter(|p| {
                    p.release_date
                        .as_deref()
                        .is_some_and(|d| !d.is_empty() && d <= today.as_str())
                })
                .collect();
            parts.sort_by(|a, b| a.release_date.cmp(&b.release_date));
            let rows: Vec<ListItem> = parts.into_iter().cloned().collect();
            let name = collection_name(&c.name);
            for title in self.row_titles(Kind::Movie, &rows).await {
                if let Title::Movie(movie) = title
                    && !skip.contains(movie.imdb_id.as_str())
                {
                    out.push(CollectionMovie {
                        movie,
                        collection: name.clone(),
                    });
                }
            }
            if out.len() >= limit {
                break;
            }
        }
        out.truncate(limit);
        out
    }

    /// "From <studio>" (movies) and "On <network>" (series): at most one of
    /// each, for the studio or network that stands most for the user's taste.
    pub(crate) async fn studio_rows(
        self: &Arc<Self>,
        history: &[TasteTitle],
        exclude: &HashSet<String>,
        limit: usize,
    ) -> Vec<StudioRow> {
        let seen = self.history_details(history, |t| t.weight > 0.0).await;
        let mut studios = HashMap::new();
        let mut networks = HashMap::new();
        for (t, d) in &seen {
            match d {
                Details::Movie(m) => tally(&mut studios, &m.production_companies, t.weight),
                Details::Tv(s) => tally(&mut networks, &s.networks, t.weight),
            }
        }
        let skip: HashSet<&str> = history
            .iter()
            .map(|t| t.imdb_id.as_str())
            .chain(exclude.iter().map(String::as_str))
            .collect();
        let mut rows = Vec::new();
        for (kind, tallies) in [(Kind::Movie, studios), (Kind::Tv, networks)] {
            if let Some(row) = self.best_studio(kind, tallies, &skip, limit).await {
                rows.push(row);
            }
        }
        rows
    }

    /// The row of the best studio (or network) in `tallies`, if any qualifies.
    async fn best_studio(
        self: &Arc<Self>,
        kind: Kind,
        tallies: HashMap<u64, (String, f32, usize)>,
        skip: &HashSet<&str>,
        limit: usize,
    ) -> Option<StudioRow> {
        let mut candidates: Vec<(u64, String, f32)> = tallies
            .into_iter()
            .filter(|(_, (_, _, n))| *n >= STUDIO_MIN_TITLES)
            .map(|(id, (name, w, _))| (id, name, w))
            .collect();
        candidates.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
        candidates.truncate(STUDIO_CANDIDATES);
        let mut set = tokio::task::JoinSet::new();
        for (i, (id, _, _)) in candidates.iter().enumerate() {
            let this = Arc::clone(self);
            let url = urls::discover(
                kind,
                &urls::Discover {
                    sort: "popularity.desc",
                    vote_count_gte: Some(STUDIO_VOTES),
                    with_companies: if kind == Kind::Movie {
                        vec![*id]
                    } else {
                        Vec::new()
                    },
                    with_networks: if kind == Kind::Tv {
                        vec![*id]
                    } else {
                        Vec::new()
                    },
                    without_genres: if kind == Kind::Tv {
                        NETWORK_SKIP_GENRES.to_vec()
                    } else {
                        Vec::new()
                    },
                    ..urls::Discover::default()
                },
            );
            set.spawn(async move { (i, this.get_json::<Page<ListItem>>(&url, LIST_TTL).await) });
        }
        let mut best: Option<(f32, usize, Page<ListItem>)> = None;
        while let Some(joined) = set.join_next().await {
            let Ok((i, Ok(page))) = joined else { continue };
            if page.results.is_empty() {
                continue;
            }
            let score = studio_score(candidates[i].2, page.total_results);
            let better = best
                .as_ref()
                .is_none_or(|(s, bi, _)| score > *s || (score.total_cmp(s).is_eq() && i < *bi));
            if better {
                best = Some((score, i, page));
            }
        }
        let (_, i, page) = best?;
        let titles: Vec<Title> = self
            .row_titles(kind, &page.results)
            .await
            .into_iter()
            .filter(|t| !skip.contains(title_id(t)))
            .take(limit)
            .collect();
        (titles.len() >= ROW_MIN).then(|| StudioRow {
            name: candidates[i].1.clone(),
            network: kind == Kind::Tv,
            key: super::studios::studio_key(kind, kind == Kind::Tv, candidates[i].0),
            titles,
        })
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

/// A Home card's IMDb id.
fn title_id(t: &Title) -> &str {
    match t {
        Title::Movie(m) => &m.imdb_id,
        Title::Show(s) => &s.imdb_id,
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

    fn show(id: u64, extra: &str) -> String {
        format!(
            r#"{{"id":{id},"name":"Show {id}","first_air_date":"2020-01-01","vote_average":8.0,
            "vote_count":900,"external_ids":{{"imdb_id":"tt{id:07}"}}{extra}}}"#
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

    #[test]
    fn collection_names_drop_the_suffix() {
        assert_eq!(collection_name("Dune Collection"), "Dune");
        assert_eq!(collection_name("Collection"), "Collection");
        assert_eq!(collection_name("The Matrix"), "The Matrix");
    }

    #[test]
    fn a_distinctive_studio_beats_a_giant() {
        assert!(studio_score(3.0, 150) > studio_score(4.0, 9000));
    }

    #[tokio::test]
    async fn collection_row_lists_released_unwatched_parts_newest_collection_first() {
        let dune = r#","belongs_to_collection":{"id":10,"name":"Dune Collection"}"#;
        let alien = r#","belongs_to_collection":{"id":20,"name":"Alien Collection"}"#;
        let routes = vec![
            find(1, false),
            find(5, false),
            find(7, false),
            ("/3/movie/1?".into(), 200, film(1, "2021-09-15", dune)),
            ("/3/movie/2?".into(), 200, film(2, "2024-02-27", dune)),
            ("/3/movie/5?".into(), 200, film(5, "1979-05-25", alien)),
            ("/3/movie/6?".into(), 200, film(6, "1986-07-18", alien)),
            ("/3/movie/7?".into(), 200, film(7, "2000-01-01", "")),
            (
                "/3/collection/10".into(),
                200,
                r#"{"id":10,"name":"Dune Collection","parts":[
                    {"id":3,"release_date":"2099-01-01"},{"id":2,"release_date":"2024-02-27"},
                    {"id":1,"release_date":"2021-09-15"}]}"#
                    .into(),
            ),
            (
                "/3/collection/20".into(),
                200,
                r#"{"id":20,"name":"Alien Collection","parts":[
                    {"id":6,"release_date":"1986-07-18"},{"id":5,"release_date":"1979-05-25"}]}"#
                    .into(),
            ),
        ];
        let (p, canned) = provider(routes).await;
        let history = [
            taste(5, ContentKind::Movie, true, 100),
            taste(1, ContentKind::Movie, true, 200),
            // Not finished: its collection doesn't count.
            taste(7, ContentKind::Movie, false, 300),
        ];
        let row = p.collection_row(&history, &HashSet::new(), NOW, 20).await;
        let got: Vec<(&str, &str)> = row
            .iter()
            .map(|c| (c.movie.imdb_id.as_str(), c.collection.as_str()))
            .collect();
        assert_eq!(got, [("tt0000002", "Dune"), ("tt0000006", "Alien")]);
        let asked = canned.asked.lock().unwrap();
        assert!(
            !asked.iter().any(|u| u.contains("/movie/3?")),
            "unreleased part not loaded"
        );
    }

    fn studio_routes() -> Vec<(String, u16, String)> {
        let a24 = r#","production_companies":[{"id":41077,"name":"A24"},{"id":174,"name":"Warner Bros. Pictures"}]"#;
        let wb = r#","production_companies":[{"id":174,"name":"Warner Bros. Pictures"}]"#;
        let mut routes = Vec::new();
        for id in 1..=3 {
            routes.push(find(id, false));
            routes.push((format!("/3/movie/{id}?"), 200, film(id, "2020-01-01", a24)));
        }
        routes.push(find(4, false));
        routes.push(("/3/movie/4?".into(), 200, film(4, "2020-01-01", wb)));
        for id in 11..=17 {
            routes.push((format!("/3/movie/{id}?"), 200, film(id, "2019-01-01", "")));
        }
        // A24's row includes a title the user has seen (2).
        routes.push((
            "~/3/discover/movie with_companies=41077".into(),
            200,
            page(&[2, 11, 12, 13, 14, 15], 150),
        ));
        routes.push((
            "~/3/discover/movie with_companies=174".into(),
            200,
            page(&[16, 17], 9000),
        ));
        routes
    }

    #[tokio::test]
    async fn studio_row_picks_the_distinctive_studio_and_leaves_out_seen_titles() {
        let (p, _) = provider(studio_routes()).await;
        let history: Vec<TasteTitle> = (1..=4)
            .map(|id| taste(id, ContentKind::Movie, true, i64::try_from(id).unwrap()))
            .collect();
        let rows = p.studio_rows(&history, &HashSet::new(), 20).await;
        assert_eq!(rows.len(), 1, "no series history, no network row");
        assert_eq!(rows[0].name, "A24");
        assert!(!rows[0].network);
        assert_eq!(rows[0].key, "company:41077", "See all browses A24");
        let ids: Vec<&str> = rows[0].titles.iter().map(title_id).collect();
        assert_eq!(
            ids,
            [
                "tt0000011",
                "tt0000012",
                "tt0000013",
                "tt0000014",
                "tt0000015"
            ]
        );
    }

    #[tokio::test]
    async fn studio_needs_three_titles_and_a_full_row() {
        let (p, _) = provider(studio_routes()).await;
        // Only two A24 titles in the history.
        let history: Vec<TasteTitle> = (1..=2)
            .map(|id| taste(id, ContentKind::Movie, true, i64::try_from(id).unwrap()))
            .collect();
        assert!(
            p.studio_rows(&history, &HashSet::new(), 20)
                .await
                .is_empty()
        );
        // Three titles, but "Not interested" leaves too few cards.
        let history: Vec<TasteTitle> = (1..=3)
            .map(|id| taste(id, ContentKind::Movie, true, i64::try_from(id).unwrap()))
            .collect();
        let hidden: HashSet<String> = ["tt0000011".to_owned()].into();
        assert!(p.studio_rows(&history, &hidden, 20).await.is_empty());
    }

    #[tokio::test]
    async fn network_row_for_series() {
        let hbo = r#","networks":[{"id":49,"name":"HBO"}]"#;
        let mut routes = Vec::new();
        for id in 1..=3 {
            routes.push(find(id, true));
            routes.push((format!("/3/tv/{id}?"), 200, show(id, hbo)));
        }
        for id in 21..=25 {
            routes.push((format!("/3/tv/{id}?"), 200, show(id, "")));
        }
        routes.push((
            "~/3/discover/tv with_networks=49".into(),
            200,
            page(&[21, 22, 23, 24, 25], 400),
        ));
        let (p, _) = provider(routes).await;
        let history: Vec<TasteTitle> = (1..=3)
            .map(|id| taste(id, ContentKind::Show, false, 1))
            .collect();
        let rows = p.studio_rows(&history, &HashSet::new(), 20).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "HBO");
        assert!(rows[0].network);
        assert_eq!(rows[0].key, "hbo", "the Studio menu's HBO");
        assert!(rows[0].titles.iter().all(|t| matches!(t, Title::Show(_))));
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
