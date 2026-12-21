//! "More Like This" on TMDB: candidates from TMDB's own filters (the seed's
//! genres, its makers' and lead actors' credits, its collection and franchise,
//! titles sharing its keywords), hydrated and scored by the same ranking as
//! with Cinemeta (`similar::rank_similar` through `cinemeta::rank_pool`).

use super::map::{self, FromDetails};
use super::{Details, LIST_TTL, TmdbProvider, kind_of};
use crate::cinemeta::{PARTIAL_TTL, POOL_TTL, PoolCache, PoolEntry, SimilarPool, rank_pool};
use crate::similar::{
    FROM_GENRE, FROM_PERSON, FROM_THEME, FROM_TITLE, FROM_TMDB_RECS, SimilarPreferences,
    franchise_stem,
};
use crate::{CatalogError, themes};
use phoenix_core::ContentKind;
use phoenix_tmdb::{Collection, Kind, ListItem, PersonCredits, urls};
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
/// Lead actors whose credits are searched.
const LEAD_CAST: usize = 3;
/// Makers (directors, creators) whose credits are searched.
const MAKERS: usize = 2;
/// Votes a genre candidate needs (keeps out obscure titles).
const GENRE_VOTES: u32 = 50;
/// Person credits and collections change rarely.
const STABLE: Duration = Duration::from_secs(7 * 24 * 3600);

/// What a seed offers to search with: genre ids, makers, lead actors,
/// collection, keywords and plot.
type SeedSearch = (
    Vec<u32>,
    Vec<u64>,
    Vec<u64>,
    Option<u64>,
    Vec<(u64, String)>,
    Option<String>,
);

/// A candidate row with the sources that found it.
struct Found {
    kind: Kind,
    flags: u8,
    /// Best rank in any source (0 = top).
    rank: usize,
    row: ListItem,
    /// Theme keys of the keyword lists that found it.
    themes: HashSet<String>,
}

/// Cheap score to choose which candidates to hydrate.
fn prescore(f: &Found, seed_genres: &HashSet<u32>) -> f64 {
    let mut s = 0.0;
    for (flag, w) in [
        (FROM_TITLE, 4.0),
        (FROM_PERSON, 3.0),
        (FROM_THEME, 3.0),
        (FROM_TMDB_RECS, 3.0),
        (FROM_GENRE, 1.0),
    ] {
        if f.flags & flag != 0 {
            s += w;
        }
    }
    let row_genres: HashSet<u32> = f.row.genre_ids.iter().copied().collect();
    let union = seed_genres.union(&row_genres).count().max(1);
    #[allow(clippy::cast_precision_loss)] // small counts
    {
        s += 3.0 * seed_genres.intersection(&row_genres).count() as f64 / union as f64;
        s += 0.25 * (1.0 + f64::from(f.row.vote_count.unwrap_or(0))).ln();
        s -= 0.02 * f.rank as f64;
    }
    s
}

/// Minimum reserved slots inside [`MAX_CANDIDATES`] for each specialized
/// retrieval source so high-vote genre/keyword floods cannot starve out
/// title, person, theme or TMDB-recommendation candidates before hydration.
const SOURCE_QUOTA: usize = 12;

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

    /// The best-known titles with theme `key`, only if this device already
    /// has that list (a "More Like This" asked for it); never fetched here.
    pub(crate) async fn known_theme_titles(&self, kind: ContentKind, key: &str) -> Vec<String> {
        let ids = self.keyword_ids_for(key);
        if ids.is_empty() {
            return Vec::new();
        }
        let k = kind_of(kind);
        let Some(page) = self
            .peek_json::<phoenix_tmdb::Page<ListItem>>(&theme_list_url(k, &ids), LIST_TTL)
            .await
        else {
            return Vec::new();
        };
        let known = self.ids.lock().ok();
        let Some(known) = known else {
            return Vec::new();
        };
        let by_tmdb: HashMap<(Kind, u64), &String> =
            known.iter().map(|(imdb, key)| (*key, imdb)).collect();
        page.results
            .iter()
            .filter_map(|r| by_tmdb.get(&(k, r.id)).map(|s| (*s).clone()))
            .collect()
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

        // What the seed offers to search with.
        let (genre_ids, makers, cast, collection, keywords, overview): SeedSearch =
            match &seed_details {
                Details::Movie(d) => {
                    let credits = d.credits.clone().unwrap_or_default();
                    let mut cast = credits.cast.clone();
                    cast.sort_by_key(|c| c.order.unwrap_or(u32::MAX));
                    (
                        d.genres
                            .iter()
                            .filter_map(|g| u32::try_from(g.id).ok())
                            .collect(),
                        credits
                            .crew
                            .iter()
                            .filter(|c| c.did("Director"))
                            .map(|c| c.id)
                            .take(MAKERS)
                            .collect(),
                        cast.iter().map(|c| c.id).take(LEAD_CAST).collect(),
                        d.belongs_to_collection.as_ref().map(|c| c.id),
                        d.keyword_list()
                            .iter()
                            .map(|k| (k.id, k.name.clone()))
                            .collect(),
                        d.overview.clone(),
                    )
                }
                Details::Tv(d) => {
                    let credits = d.credits.clone().unwrap_or_default();
                    let mut cast = credits.cast.clone();
                    cast.sort_by_key(|c| c.order.unwrap_or(u32::MAX));
                    (
                        d.genres
                            .iter()
                            .filter_map(|g| u32::try_from(g.id).ok())
                            .collect(),
                        d.created_by.iter().map(|c| c.id).take(MAKERS).collect(),
                        cast.iter().map(|c| c.id).take(LEAD_CAST).collect(),
                        None,
                        d.keyword_list()
                            .iter()
                            .map(|k| (k.id, k.name.clone()))
                            .collect(),
                        d.overview.clone(),
                    )
                }
            };
        let seed_themes = themes::seed_themes_from_keywords(
            keywords.iter().map(|(id, n)| (*id, n.as_str())),
            &seed.title,
            overview.as_deref(),
        );

        // Candidate sources, all at once.
        let mut set: tokio::task::JoinSet<(u8, Option<String>, Vec<ListItem>)> =
            tokio::task::JoinSet::new();
        let genre_urls: Vec<String> = {
            let base = |genres: Vec<u32>, all: bool, page: u32| {
                urls::discover(
                    k,
                    &urls::Discover {
                        page,
                        genres,
                        all_genres: all,
                        sort: "popularity.desc",
                        vote_count_gte: Some(GENRE_VOTES),
                        ..urls::Discover::default()
                    },
                )
            };
            let mut v = Vec::new();
            if genre_ids.len() > 1 {
                v.push(base(genre_ids.clone(), true, 1));
                v.push(base(genre_ids.clone(), true, 2));
            }
            for g in genre_ids.iter().take(3) {
                v.push(base(vec![*g], false, 1));
            }
            v
        };
        for url in genre_urls {
            let this = Arc::clone(self);
            set.spawn(async move {
                let rows = this
                    .get_json::<phoenix_tmdb::Page<ListItem>>(&url, LIST_TTL)
                    .await
                    .map(|p| p.results)
                    .unwrap_or_default();
                (FROM_GENRE, None, rows)
            });
        }
        for person in makers
            .iter()
            .chain(&cast)
            .copied()
            .collect::<HashSet<u64>>()
        {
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
                (FROM_PERSON, None, rows)
            });
        }
        if let Some(cid) = collection {
            let this = Arc::clone(self);
            set.spawn(async move {
                let rows = this
                    .get_json::<Collection>(&urls::collection(cid), STABLE)
                    .await
                    .map(|c| c.parts)
                    .unwrap_or_default();
                (FROM_TITLE, None, rows)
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
                (FROM_TITLE, None, rows)
            });
        }
        for t in themes::search_themes(&seed_themes) {
            let ids = themes::keyword_ids(&t.qids);
            if ids.is_empty() {
                continue;
            }
            let url = theme_list_url(k, &ids);
            let key = t.key.clone();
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
                (
                    FROM_THEME,
                    Some(key),
                    page.map(|p| p.results).unwrap_or_default(),
                )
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
                (
                    FROM_TMDB_RECS,
                    None,
                    page.map(|p| p.results).unwrap_or_default(),
                )
            });
        }

        // Merge by TMDB id.
        let mut found: HashMap<(Kind, u64), Found> = HashMap::new();
        while let Some(joined) = set.join_next().await {
            let Ok((flag, theme, rows)) = joined else {
                continue;
            };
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
                    themes: HashSet::new(),
                });
                entry.flags |= flag;
                entry.rank = entry.rank.min(rank);
                if let Some(t) = &theme {
                    entry.themes.insert(t.clone());
                }
            }
        }

        // Hydrate the most promising candidates within the budget using fair
        // source interleaving so no single high-vote source starves the others.
        let seed_genres: HashSet<u32> = genre_ids.iter().copied().collect();
        let ranked =
            select_for_hydration(found.into_values().collect(), &seed_genres, MAX_CANDIDATES);
        let ids: Vec<(Kind, u64)> = ranked.iter().map(|f| (f.kind, f.row.id)).collect();
        let (details, complete) = self.hydrate(&ids, Some(started + BUILD_BUDGET)).await;
        let by_id: HashMap<u64, &Found> = ranked.iter().map(|f| (f.row.id, f)).collect();

        let entries: Vec<PoolEntry<T>> = details
            .iter()
            .filter_map(|d| {
                let f = by_id.get(&d.tmdb_id())?;
                let profiled = map::profiled(d)?;
                if profiled.profile.imdb_id == seed.imdb_id {
                    return None;
                }
                let mut themes: HashSet<String> = profiled.profile.themes.iter().cloned().collect();
                themes.extend(f.themes.iter().cloned());
                Some(PoolEntry {
                    profile: profiled.profile,
                    sources: f.flags,
                    base_themes: themes.clone(),
                    themes,
                    facets_known: true,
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

/// The list of best-known titles with any of these keywords (shared by
/// "More Like This" and [`TmdbProvider::known_theme_titles`], so both use one
/// cache entry).
pub(crate) fn theme_list_url(kind: Kind, keyword_ids: &[u64]) -> String {
    urls::discover(
        kind,
        &urls::Discover {
            page: 1,
            with_keywords: keyword_ids.to_vec(),
            sort: "vote_count.desc",
            ..urls::Discover::default()
        },
    )
}
