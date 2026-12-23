//! "More Like This" on TMDB: candidates from TMDB's own filters (the seed's
//! genres, its makers' credits, its collection and franchise, and above all
//! titles sharing its keywords), hydrated and ranked by `similar::rank_similar`
//! with what only TMDB knows ([`TmdbFit`]).

use super::keywords::{self, SeedKeywords};
use super::map::{self, FromDetails};
use super::{Details, LIST_TTL, TmdbProvider, kind_of};
use crate::cinemeta::{PARTIAL_TTL, POOL_TTL, PoolCache, PoolEntry, SimilarPool, rank_pool};
use crate::plot::{Plot, PlotIndex};
use crate::similar::{
    FROM_GENRE, FROM_PERSON, FROM_THEME, FROM_TITLE, FROM_TMDB_RECS, SimilarPreferences, TmdbFit,
    franchise_stem,
};
use crate::{CatalogError, themes};
use phoenix_core::ContentKind;
use phoenix_tmdb::{Collection, Keyword, Kind, ListItem, PersonCredits, genres, urls};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

/// Titles taken from each person's credits.
const PERSON_TITLES: usize = 15;
/// Hits taken from the franchise search.
const TITLE_TAKE: usize = 10;
/// Candidates hydrated per seed (the best by a cheap pre-score).
const MAX_CANDIDATES: usize = 72;
/// How long building a pool may take before ranking what arrived.
const BUILD_BUDGET: Duration = Duration::from_secs(5);
/// How much of that the searches may take; the rest is for looking up what
/// they found.
const SEARCH_BUDGET: Duration = Duration::from_millis(3500);
/// Makers (directors, creators) whose credits are searched.
const MAKERS: usize = 2;
/// Votes a genre candidate needs (keeps out obscure titles).
const GENRE_VOTES: u32 = 50;
/// Favourites whose keywords are searched for Top picks, the searches for
/// all of them, the titles looked up and how many each favourite is sure of.
const TASTE_ANCHORS: usize = 10;
const TASTE_SEARCHES: usize = 60;
const TASTE_TITLES: usize = 48;
const TASTE_EACH: usize = 2;
/// Extra lookups in place of titles that turn out to be seen already.
const TASTE_EXTRA: usize = 48;
/// Titles added for the subjects that stand out in the viewer's library.
const LIBRARY_TITLES: usize = 24;
/// Longest Top picks wait for them.
const TASTE_BUDGET: Duration = Duration::from_millis(3500);
/// Keyword searches at the same time.
const SEARCHES: usize = 12;
/// Person credits and collections change rarely.
const STABLE: Duration = Duration::from_secs(7 * 24 * 3600);

/// What a seed offers to search with.
struct SeedSearch<'a> {
    kind: Kind,
    genres: Vec<u32>,
    makers: Vec<u64>,
    collection: Option<u64>,
    language: Option<&'a str>,
    keywords: &'a [Keyword],
    overview: Option<&'a str>,
}

impl<'a> SeedSearch<'a> {
    fn new(d: &'a Details) -> Self {
        let ids = |genres: &[phoenix_tmdb::NamedId]| {
            genres
                .iter()
                .filter_map(|g| u32::try_from(g.id).ok())
                .collect()
        };
        match d {
            Details::Movie(d) => Self {
                kind: Kind::Movie,
                genres: ids(&d.genres),
                makers: d
                    .credits
                    .iter()
                    .flat_map(|c| &c.crew)
                    .filter(|c| c.did("Director"))
                    .map(|c| c.id)
                    .take(MAKERS)
                    .collect(),
                collection: d.belongs_to_collection.as_ref().map(|c| c.id),
                language: d.original_language.as_deref(),
                keywords: d.keyword_list(),
                overview: d.overview.as_deref(),
            },
            Details::Tv(d) => Self {
                kind: Kind::Tv,
                genres: ids(&d.genres),
                makers: d.created_by.iter().map(|c| c.id).take(MAKERS).collect(),
                collection: None,
                language: d.original_language.as_deref(),
                keywords: d.keyword_list(),
                overview: d.overview.as_deref(),
            },
        }
    }
}

/// One answered candidate search.
#[derive(Default)]
struct Hits {
    flag: u8,
    /// The keyword searched for and how many known titles have it.
    keyword: Option<(u64, u32)>,
    rows: Vec<ListItem>,
}

/// A candidate row with the sources that found it.
struct Found {
    kind: Kind,
    flags: u8,
    /// Best rank in any source (0 = top).
    rank: usize,
    row: ListItem,
    /// Added weight of the keywords whose lists have it.
    keywords: f32,
    /// How much its plot shares with the seed's.
    plot: f32,
}

/// Cheap score to choose which candidates to hydrate.
fn prescore(f: &Found, seed_genres: &HashSet<u32>) -> f64 {
    let mut s = 0.0;
    for (flag, w) in [(FROM_TITLE, 1.5), (FROM_PERSON, 0.5), (FROM_TMDB_RECS, 3.0)] {
        if f.flags & flag != 0 {
            s += w;
        }
    }
    let row_genres: HashSet<u32> = f.row.genre_ids.iter().copied().collect();
    let union = seed_genres.union(&row_genres).count().max(1);
    #[allow(clippy::cast_precision_loss)] // small counts
    {
        s += 3.6 * seed_genres.intersection(&row_genres).count() as f64 / union as f64;
        s += 0.07 * (1.0 + f64::from(f.row.vote_count.unwrap_or(0))).ln();
        s -= 0.002 * f.rank as f64;
    }
    s += f64::from(f.keywords) + 5.0 * f64::from(f.plot);
    s
}

/// Minimum reserved slots inside [`MAX_CANDIDATES`] for each specialized
/// retrieval source so high-vote genre/keyword floods cannot starve out
/// title, person, theme or TMDB-recommendation candidates before hydration.
const SOURCE_QUOTA: usize = 8;

/// Selects up to `limit` candidates for hydration with fair per-source
/// interleaving, keeping the selected list ordered by descending [`prescore`]
/// so the strongest multi-source hits hydrate first within `BUILD_BUDGET`.
fn select_for_hydration(
    mut candidates: Vec<Found>,
    seed_genres: &HashSet<u32>,
    limit: usize,
) -> Vec<Found> {
    candidates.sort_by(|a, b| {
        prescore(b, seed_genres)
            .total_cmp(&prescore(a, seed_genres))
            .then_with(|| a.row.id.cmp(&b.row.id))
    });
    if candidates.len() <= limit {
        return candidates;
    }
    let mut picked = vec![false; candidates.len()];
    let mut picked_count = 0usize;
    for flag in [FROM_TITLE, FROM_PERSON, FROM_THEME, FROM_TMDB_RECS] {
        let mut taken = 0usize;
        for (idx, cand) in candidates.iter().enumerate() {
            if taken >= SOURCE_QUOTA || picked_count >= limit {
                break;
            }
            if cand.flags & flag != 0 {
                if !picked[idx] {
                    picked[idx] = true;
                    picked_count += 1;
                }
                taken += 1;
            }
        }
    }
    for (idx, flag) in picked.iter_mut().enumerate() {
        if picked_count >= limit {
            break;
        }
        if !*flag {
            *flag = true;
            picked_count += 1;
        }
        let _ = idx;
    }
    // `candidates` is already in descending prescore order, so filtering by
    // `picked` preserves global hydration priority.
    candidates
        .into_iter()
        .zip(picked)
        .filter_map(|(c, keep)| keep.then_some(c))
        .collect()
}

impl TmdbProvider {
    /// Cached JSON only (never fetched): for history seeds.
    async fn peek_json<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        ttl: Duration,
    ) -> Option<T> {
        let body = self.cache.peek(&self.at(url), ttl).await?;
        phoenix_tmdb::parse(&body).ok()
    }

    /// Titles for a viewer who likes `anchors` (their own kind and IMDb id,
    /// favourites first): the ones sharing the most distinctive keywords with
    /// one of them, best first and without `seen`, led by titles about the
    /// `subjects` that stand out in the whole library (theme keys and how much
    /// each counts, 0 to 1). Only keyword ids are sent. Answers with what
    /// is ready within [`TASTE_BUDGET`]; the rest finishes in the background
    /// and is there next time.
    pub(crate) async fn taste_titles(
        self: &Arc<Self>,
        kind: ContentKind,
        anchors: &[(ContentKind, String)],
        subjects: &[(String, f32)],
        seen: &HashSet<String>,
    ) -> Vec<crate::ProfiledTitle> {
        let k = kind_of(kind);
        let deadline = tokio::time::Instant::now() + TASTE_BUDGET;
        let mut set = tokio::task::JoinSet::new();
        for (i, (kind, imdb)) in anchors.iter().take(TASTE_ANCHORS).cloned().enumerate() {
            let this = Arc::clone(self);
            set.spawn(async move {
                let id = this.tmdb_id(kind_of(kind), &imdb).await.ok()?;
                Some((i, this.details(kind_of(kind), id).await.ok()?))
            });
        }
        let mut liked: Vec<(usize, Details)> = collect_until(set, deadline)
            .await
            .into_iter()
            .flatten()
            .collect();
        liked.sort_by_key(|(i, _)| *i);
        let liked: Vec<SeedSearch<'_>> = liked.iter().map(|(_, d)| SeedSearch::new(d)).collect();

        // Keywords several favourites share first, then each one's own in turn.
        let own: Vec<Vec<u64>> = liked
            .iter()
            .map(|s| keywords::searchable(s.keywords))
            .collect();
        let mut wanted: HashMap<u64, (usize, usize)> = HashMap::new();
        for ids in &own {
            for (place, id) in ids.iter().enumerate() {
                let e = wanted.entry(*id).or_insert((0, place));
                e.0 += 1;
                e.1 = e.1.min(place);
            }
        }
        let mut wanted: Vec<(u64, (usize, usize))> = wanted.into_iter().collect();
        wanted.sort_by_key(|(id, (shared, place))| (std::cmp::Reverse(*shared), *place, *id));
        wanted.truncate(TASTE_SEARCHES);
        let mut wanted: Vec<u64> = wanted.into_iter().map(|(id, _)| id).collect();
        let subjects: Vec<(Vec<u64>, f32)> = subjects
            .iter()
            .map(|(key, weight)| (self.subject_keywords(key), *weight))
            .collect();
        for id in subjects.iter().flat_map(|(ids, _)| ids) {
            if !wanted.contains(id) {
                wanted.push(*id);
            }
        }
        let searches = Arc::new(tokio::sync::Semaphore::new(SEARCHES));
        let mut set = tokio::task::JoinSet::new();
        for id in wanted {
            let this = Arc::clone(self);
            let searches = Arc::clone(&searches);
            set.spawn(async move {
                let _permit = searches.acquire_owned().await.ok();
                Some((id, this.keyword_page(k, id).await.ok()?))
            });
        }
        let lists: HashMap<u64, phoenix_tmdb::Page<ListItem>> = collect_until(set, deadline)
            .await
            .into_iter()
            .flatten()
            .collect();
        let titles: HashMap<u64, u32> =
            lists.iter().map(|(id, p)| (*id, p.total_results)).collect();

        let known = self.seen_ids(k, seen);
        // Per title: how well it fits each favourite, best and second best.
        let mut best: HashMap<u64, (f64, f64)> = HashMap::new();
        let mut order: Vec<Vec<u64>> = Vec::new();
        for (search, ids) in liked.iter().zip(&own) {
            let weights = SeedKeywords::new(k, search.keywords, &titles, keywords::FAVOURITES);
            let mut found: HashMap<u64, Found> = HashMap::new();
            for id in ids {
                let Some(page) = lists.get(id) else { continue };
                if !keywords::finds_candidates(page.total_results) {
                    continue;
                }
                for (rank, row) in page.results.iter().enumerate() {
                    if row.adult == Some(true) || known.contains(&row.id) {
                        continue;
                    }
                    found
                        .entry(row.id)
                        .or_insert_with(|| Found {
                            kind: k,
                            flags: FROM_THEME,
                            rank,
                            row: row.clone(),
                            keywords: 0.0,
                            plot: 0.0,
                        })
                        .keywords += weights.weight(*id);
                }
            }
            let genres = genres::translate(search.kind, k, &search.genres);
            let genres: HashSet<u32> = genres.into_iter().collect();
            let mut scored: Vec<(u64, f64)> = found
                .into_iter()
                .map(|(id, f)| (id, prescore(&f, &genres)))
                .collect();
            scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            for (id, s) in &scored {
                let e = best.entry(*id).or_default();
                if *s > e.0 {
                    *e = (*s, e.0);
                } else if *s > e.1 {
                    e.1 = *s;
                }
            }
            order.push(scored.into_iter().map(|(id, _)| id).collect());
        }
        // Every favourite brings its closest titles, the best overall fill up.
        let mut overall: Vec<(u64, f64)> = best
            .into_iter()
            .map(|(id, (a, b))| (id, a + 0.5 * b))
            .collect();
        overall.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        // Titles about the library's subjects: on several of them, then on the
        // strongest one.
        let mut about: HashMap<u64, f64> = HashMap::new();
        for (ids, weight) in &subjects {
            let mut found = HashSet::new();
            let pages = ids.iter().filter_map(|id| lists.get(id));
            for page in pages.filter(|p| keywords::finds_candidates(p.total_results)) {
                for (rank, row) in page.results.iter().enumerate() {
                    if row.adult != Some(true) && !known.contains(&row.id) && found.insert(row.id) {
                        #[allow(clippy::cast_precision_loss)] // at most 20
                        let place = 1.0 - 0.02 * rank as f64;
                        *about.entry(row.id).or_default() += f64::from(*weight) * place;
                    }
                }
            }
        }
        let mut about: Vec<(u64, f64)> = about.into_iter().collect();
        about.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        about.truncate(LIBRARY_TITLES);

        let mut picked = HashSet::new();
        let own = (0..TASTE_EACH)
            .flat_map(|i| order.iter().filter_map(move |o| o.get(i).copied()))
            .chain(overall.into_iter().map(|(id, _)| id));
        let wanted = TASTE_TITLES + about.len();
        let next: Vec<(Kind, u64)> = about
            .iter()
            .map(|(id, _)| *id)
            .chain(own)
            .filter(|id| picked.insert(*id))
            .take(wanted + TASTE_EXTRA)
            .map(|id| (k, id))
            .collect();
        let mut next = next.as_slice();
        // A seen title whose TMDB id wasn't known yet shows only now. The next
        // ones take its place, and its id is known from here on.
        let mut titles = Vec::new();
        while titles.len() < wanted && !next.is_empty() {
            let (ids, rest) = next.split_at(next.len().min(wanted - titles.len()));
            next = rest;
            let (details, complete) = self.hydrate(ids, Some(deadline)).await;
            let found = details.iter().filter_map(map::profiled);
            titles.extend(found.filter(|p| !seen.contains(&p.profile.imdb_id)));
            if !complete {
                break;
            }
        }
        titles
    }

    /// The best-known titles with one keyword and how many known titles have it.
    pub(super) async fn keyword_page(
        &self,
        kind: Kind,
        id: u64,
    ) -> Result<phoenix_tmdb::Page<ListItem>, CatalogError> {
        let page = self.get_json(&keyword_url(kind, id), STABLE).await?;
        self.remember_count(kind, id, &page);
        Ok(page)
    }

    /// Cached IMDb IDs from TMDB's `/recommendations` first page for `imdb_id`,
    /// strictly cache-only (zero network requests): returns only titles whose
    /// recommendations page and TMDB→IMDb mapping are already cached locally
    /// (for example, warmed when the user opened that title's Details page).
    pub(crate) async fn cached_recommendation_titles(
        &self,
        kind: ContentKind,
        imdb_id: &str,
    ) -> Vec<String> {
        if !self.audience_candidates {
            return Vec::new();
        }
        let k = kind_of(kind);
        let tmdb_id = self
            .ids
            .lock()
            .ok()
            .and_then(|g| g.get(imdb_id.trim()).copied())
            .filter(|(rk, _)| *rk == k)
            .map(|(_, id)| id);
        let Some(tmdb_id) = tmdb_id else {
            return Vec::new();
        };
        let Some(page) = self
            .peek_json::<phoenix_tmdb::Page<ListItem>>(
                &urls::recommendations(k, tmdb_id, 1),
                LIST_TTL,
            )
            .await
        else {
            return Vec::new();
        };
        let Ok(known) = self.ids.lock() else {
            return Vec::new();
        };
        let by_tmdb: HashMap<(Kind, u64), &String> =
            known.iter().map(|(imdb, key)| (*key, imdb)).collect();
        page.results
            .iter()
            .filter(|r| r.adult != Some(true) && r.kind_or(k) == Some(k) && r.id != tmdb_id)
            .filter_map(|r| by_tmdb.get(&(k, r.id)).map(|s| (*s).clone()))
            .collect()
    }

    /// "More Like This" for `imdb` from a cached or freshly built pool.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn similar<T: FromDetails + Clone + Send + Sync + 'static>(
        self: &Arc<Self>,
        kind: ContentKind,
        imdb: &str,
        exclude: &HashSet<String>,
        limit: usize,
        preferences: Option<&SimilarPreferences>,
        pools: &PoolCache<T>,
    ) -> Result<Vec<T>, CatalogError> {
        let local_only = preferences.is_none();
        let key = format!("tmdb|{kind:?}|{}", imdb.trim());
        let pool = match pools.get(&key) {
            Some(p) => p,
            None => {
                let (pool, complete) = self.build_pool::<T>(kind, imdb.trim(), local_only).await?;
                let pool = Arc::new(pool);
                if !local_only && !pool.entries.is_empty() {
                    pools.put(
                        key,
                        Arc::clone(&pool),
                        if complete { POOL_TTL } else { PARTIAL_TTL },
                    );
                }
                pool
            }
        };
        Ok(rank_pool(&pool, exclude, limit, preferences))
    }

    /// Gathers, hydrates and describes the candidates for one seed.
    #[allow(clippy::too_many_lines)]
    async fn build_pool<T: FromDetails + Send + 'static>(
        self: &Arc<Self>,
        kind: ContentKind,
        imdb: &str,
        local_only: bool,
    ) -> Result<(SimilarPool<T>, bool), CatalogError> {
        let started = tokio::time::Instant::now();
        let k = kind_of(kind);
        let seed_id = self.tmdb_id(k, imdb).await?;
        let seed_details = self.details(k, seed_id).await?;
        let seed_profiled = map::profiled(&seed_details).ok_or(CatalogError::NotFound)?;
        let seed = seed_profiled.profile;

        let search = SeedSearch::new(&seed_details);
        let seed_themes = themes::seed_themes_from_keywords(
            search.keywords.iter().map(|k| (k.id, k.name.as_str())),
            &seed.title,
            search.overview,
        );

        // Candidate sources, all at once.
        let mut set: tokio::task::JoinSet<Hits> = tokio::task::JoinSet::new();
        let genre_urls: Vec<String> = {
            let list = |sort: &'static str, page: u32| {
                urls::discover(
                    k,
                    &urls::Discover {
                        page,
                        genres: search.genres.clone(),
                        all_genres: true,
                        sort,
                        vote_count_gte: Some(GENRE_VOTES),
                        ..urls::Discover::default()
                    },
                )
            };
            if search.genres.is_empty() {
                Vec::new()
            } else {
                vec![
                    list("vote_count.desc", 1),
                    list("vote_count.desc", 2),
                    list("popularity.desc", 1),
                ]
            }
        };
        for url in genre_urls {
            let this = Arc::clone(self);
            set.spawn(async move {
                let rows = this
                    .get_json::<phoenix_tmdb::Page<ListItem>>(&url, LIST_TTL)
                    .await
                    .map(|p| p.results)
                    .unwrap_or_default();
                Hits {
                    flag: FROM_GENRE,
                    rows,
                    ..Hits::default()
                }
            });
        }
        for person in search.makers.iter().copied().collect::<HashSet<u64>>() {
            let this = Arc::clone(self);
            set.spawn(async move {
                let rows = match this
                    .get_json::<PersonCredits>(&urls::person_credits(person), STABLE)
                    .await
                {
                    Ok(c) => {
                        let mut rows: Vec<ListItem> = c
                            .cast
                            .into_iter()
                            .chain(c.crew)
                            .filter(|r| r.kind_or(k) == Some(k))
                            .collect();
                        rows.sort_by(|a, b| {
                            b.vote_count.unwrap_or(0).cmp(&a.vote_count.unwrap_or(0))
                        });
                        rows.dedup_by_key(|r| r.id);
                        rows.truncate(PERSON_TITLES);
                        rows
                    }
                    Err(_) => Vec::new(),
                };
                Hits {
                    flag: FROM_PERSON,
                    rows,
                    ..Hits::default()
                }
            });
        }
        if let Some(cid) = search.collection {
            let this = Arc::clone(self);
            set.spawn(async move {
                let rows = this
                    .get_json::<Collection>(&urls::collection(cid), STABLE)
                    .await
                    .map(|c| c.parts)
                    .unwrap_or_default();
                Hits {
                    flag: FROM_TITLE,
                    rows,
                    ..Hits::default()
                }
            });
        }
        let stem = franchise_stem(&seed.title);
        if stem.len() >= 4 {
            let this = Arc::clone(self);
            set.spawn(async move {
                let mut rows = this
                    .get_json::<phoenix_tmdb::Page<ListItem>>(&urls::search(k, &stem, 1), LIST_TTL)
                    .await
                    .map(|p| p.results)
                    .unwrap_or_default();
                rows.truncate(TITLE_TAKE);
                Hits {
                    flag: FROM_TITLE,
                    rows,
                    ..Hits::default()
                }
            });
        }
        let searches = Arc::new(tokio::sync::Semaphore::new(SEARCHES));
        for id in keywords::searchable(search.keywords) {
            let this = Arc::clone(self);
            let searches = Arc::clone(&searches);
            set.spawn(async move {
                let _permit = searches.acquire_owned().await.ok();
                let page = this.keyword_page(k, id).await.ok();
                Hits {
                    flag: FROM_THEME,
                    keyword: page.as_ref().map(|p| (id, p.total_results)),
                    rows: page.map(|p| p.results).unwrap_or_default(),
                }
            });
        }
        // First page of TMDB's `/recommendations` for this explicitly opened
        // seed (coalesced, cached; cache-only when `local_only`; never `/similar`).
        if self.audience_candidates {
            let url = urls::recommendations(k, seed_id, 1);
            let this = Arc::clone(self);
            set.spawn(async move {
                let page = if local_only {
                    this.peek_json::<phoenix_tmdb::Page<ListItem>>(&url, LIST_TTL)
                        .await
                } else {
                    this.get_json::<phoenix_tmdb::Page<ListItem>>(&url, LIST_TTL)
                        .await
                        .ok()
                };
                Hits {
                    flag: FROM_TMDB_RECS,
                    rows: page.map(|p| p.results).unwrap_or_default(),
                    ..Hits::default()
                }
            });
        }

        let searched = set.len();
        let lists: Vec<Hits> = collect_until(set, started + SEARCH_BUDGET).await;
        let all_answered = lists.len() == searched;
        let titles: HashMap<u64, u32> = lists.iter().filter_map(|l| l.keyword).collect();
        let seed_keywords = SeedKeywords::new(k, search.keywords, &titles, keywords::ONE_TITLE);

        // Merge by TMDB id.
        let mut found: HashMap<(Kind, u64), Found> = HashMap::new();
        for Hits {
            flag,
            keyword,
            rows,
        } in lists
        {
            if keyword.is_some_and(|(_, n)| !keywords::finds_candidates(n)) {
                continue;
            }
            let weight = keyword.map_or(0.0, |(id, _)| seed_keywords.weight(id));
            for (rank, row) in rows.into_iter().enumerate() {
                if row.adult == Some(true) {
                    continue;
                }
                let Some(rk) = row.kind_or(k) else { continue };
                if rk != k || row.id == seed_id {
                    continue;
                }
                let entry = found.entry((rk, row.id)).or_insert_with(|| Found {
                    kind: rk,
                    flags: 0,
                    rank,
                    row: row.clone(),
                    keywords: 0.0,
                    plot: 0.0,
                });
                entry.flags |= flag;
                entry.rank = entry.rank.min(rank);
                entry.keywords += weight;
            }
        }
        // Rows bring their plot, so it can help choose before any lookup.
        let mut found: Vec<Found> = found.into_values().collect();
        let plots: Vec<Plot> = found
            .iter()
            .map(|f| Plot::new(f.row.overview.as_deref().unwrap_or_default()))
            .collect();
        let index = PlotIndex::new([&seed.plot], &plots);
        for (f, plot) in found.iter_mut().zip(&plots) {
            f.plot = index.scores(plot)[0];
        }

        // Hydrate the most promising candidates within the budget using fair
        // source interleaving so no single high-vote source starves the others.
        let seed_genres: HashSet<u32> = search.genres.iter().copied().collect();
        let ranked = select_for_hydration(found, &seed_genres, MAX_CANDIDATES);
        let ids: Vec<(Kind, u64)> = ranked.iter().map(|f| (f.kind, f.row.id)).collect();
        let (details, hydrated) = self.hydrate(&ids, Some(started + BUILD_BUDGET)).await;
        let complete = hydrated && all_answered;
        let by_id: HashMap<u64, &Found> = ranked.iter().map(|f| (f.row.id, f)).collect();

        let entries: Vec<PoolEntry<T>> = details
            .iter()
            .filter_map(|d| {
                let f = by_id.get(&d.tmdb_id())?;
                let profiled = map::profiled(d)?;
                if profiled.profile.imdb_id == seed.imdb_id {
                    return None;
                }
                let themes: HashSet<String> = profiled.profile.themes.iter().cloned().collect();
                let own = SeedSearch::new(d);
                Some(PoolEntry {
                    profile: profiled.profile,
                    sources: f.flags,
                    base_themes: themes.clone(),
                    themes,
                    facets_known: true,
                    tmdb: Some(TmdbFit {
                        keywords: seed_keywords.fit(own.keywords),
                        same_language: own.language == search.language,
                        same_collection: search.collection.is_some()
                            && own.collection == search.collection,
                    }),
                    item: T::from_details(d)?,
                })
            })
            .collect();
        tracing::debug!(
            seed = %seed.imdb_id,
            pool = entries.len(),
            complete,
            ms = started.elapsed().as_millis(),
            "similar (tmdb): pool built"
        );
        Ok((
            SimilarPool {
                seed,
                seed_themes,
                entries,
                pending: false,
            },
            complete,
        ))
    }
}

/// The best-known titles with one keyword. The vote floor leaves out entries
/// nobody watched, so the number of titles says how rare the keyword is.
fn keyword_url(kind: Kind, id: u64) -> String {
    urls::discover(
        kind,
        &urls::Discover {
            page: 1,
            with_keywords: vec![id],
            sort: "vote_count.desc",
            vote_count_gte: Some(match kind {
                Kind::Movie => 20,
                Kind::Tv => 10,
            }),
            ..urls::Discover::default()
        },
    )
}

/// What `set` finishes by `deadline`. The rest goes on in the background, so
/// its answers are saved for the next time.
async fn collect_until<T: Send + 'static>(
    mut set: tokio::task::JoinSet<T>,
    deadline: tokio::time::Instant,
) -> Vec<T> {
    let mut done = Vec::with_capacity(set.len());
    while let Ok(Some(joined)) = tokio::time::timeout_at(deadline, set.join_next()).await {
        done.extend(joined.ok());
    }
    set.detach_all();
    done
}
