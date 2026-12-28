//! "More Like This" on TMDB: candidates from TMDB's own filters (the seed's
//! genres, its makers' credits, its collection and franchise, and above all
//! titles sharing its keywords), hydrated and ranked by `similar::rank_similar`
//! with what only TMDB knows ([`Fit`]).

use super::keywords::{self, SeedKeywords};
use super::map::{self, FromDetails};
use super::related_genres;
use super::{Details, LIST_TTL, TmdbProvider, failed, kind_of};
use crate::bundle::Alike;
use crate::cinemeta::{
    DiscoveryEligible, PARTIAL_TTL, POOL_TTL, PoolCache, PoolEntry, SimilarPool, rank_entries,
    wait_for,
};
use crate::plot::{Plot, PlotIndex};
use crate::releases::MovieId;
use crate::similar::{
    Evidence, FROM_COLLECTION, FROM_FACTS, FROM_GENRE, FROM_PERSON, FROM_THEME, FROM_TITLE,
    FROM_TMDB_RECS, Fit, MAKER_LIKENESS, SimilarPreferences, fame, franchise_stem, genre_weight,
    quality, shared_genres,
};
use crate::{CatalogError, Title, themes};
use phoenix_core::ContentKind;
use phoenix_tmdb::{Collection, Keyword, Kind, ListItem, PersonCredits, genres, urls};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

/// Titles taken from each person's credits.
const PERSON_TITLES: usize = 15;
/// Hits taken from the franchise search.
const TITLE_TAKE: usize = 10;
/// Candidates hydrated per seed (the best by a cheap pre-score).
const MAX_CANDIDATES: usize = 60;
/// Titles TMDB's lists don't have that Wikidata's facts add to the choice.
const FACT_TITLES: usize = 40;
/// How much a place in the list by facts counts against the same place in
/// TMDB's own, and how slowly places lose value (the usual 60).
const FACT_PLACES: f32 = 0.7;
const PLACE_DOUBT: f32 = 60.0;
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
const TASTE_TITLES: usize = 80;
const TASTE_EACH: usize = 2;
/// Extra lookups in place of titles that turn out to be seen already.
const TASTE_EXTRA: usize = 48;
/// Titles added for the subjects that stand out in the viewer's library.
const LIBRARY_TITLES: usize = 24;
/// Top picks never show a title rated lower, whatever the viewer's settings.
const LOWEST_RATING: f32 = 5.0;
/// Longest Top picks wait for them.
const TASTE_BUDGET: Duration = Duration::from_millis(3500);
/// Keyword searches at the same time.
const SEARCHES: usize = 12;
/// Person credits and collections change rarely.
const STABLE: Duration = Duration::from_secs(7 * 24 * 3600);

/// What a seed offers to search with.
#[derive(Clone)]
struct SeedSearch<'a> {
    kind: Kind,
    genres: Vec<u32>,
    makers: Vec<u64>,
    collection: Option<u64>,
    language: Option<&'a str>,
    keywords: &'a [Keyword],
    overview: Option<&'a str>,
    year: Option<u16>,
    /// US age rating.
    certification: Option<String>,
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
                year: map::year(d.release_date.as_deref()),
                certification: d.release_dates.as_ref().and_then(|r| r.us_certification()),
            },
            Details::Tv(d) => Self {
                kind: Kind::Tv,
                genres: ids(&d.genres),
                makers: d.created_by.iter().map(|c| c.id).take(MAKERS).collect(),
                collection: None,
                language: d.original_language.as_deref(),
                keywords: d.keyword_list(),
                overview: d.overview.as_deref(),
                year: map::year(d.first_air_date.as_deref()),
                certification: d.content_ratings.as_ref().and_then(|r| r.us_rating()),
            },
        }
    }
}

/// How much a TMDB genre tells. The ones for shows that combine two
/// ("Sci-Fi & Fantasy") still are one.
fn weight_of_genre(kind: Kind, id: u32) -> f32 {
    let keys = genres::phoenix_keys(kind, id);
    let sum: f32 = keys.iter().map(|k| genre_weight(&k.to_lowercase())).sum();
    #[allow(clippy::cast_precision_loss)] // one or two
    if keys.is_empty() {
        0.5
    } else {
        sum / keys.len() as f32
    }
}

/// How alike two titles are by TMDB genre, 0 to 1. `only_one` tells how far a
/// genre counts as shared that only one has, given the genres of the other.
fn genre_overlap(
    kind: Kind,
    a: &[u32],
    b: &[u32],
    only_one: impl Fn(Kind, u32, &[u32]) -> f32,
) -> f32 {
    let (mut shared, mut all) = (0.0, 0.0);
    for (i, g) in a.iter().enumerate() {
        if !a[..i].contains(g) {
            let w = weight_of_genre(kind, *g);
            all += w;
            shared += if b.contains(g) {
                w
            } else {
                w * only_one(kind, *g, b)
            };
        }
    }
    for (i, g) in b.iter().enumerate() {
        if !b[..i].contains(g) && !a.contains(g) {
            let w = weight_of_genre(kind, *g);
            all += w;
            shared += w * only_one(kind, *g, a);
        }
    }
    shared_genres(shared, all)
}

/// [`genre_overlap`] by the same genres alone, to choose what is looked up.
fn genre_fit(kind: Kind, a: &[u32], b: &[u32]) -> f32 {
    genre_overlap(kind, a, b, |_, _, _| 0.0)
}

/// [`genre_overlap`] that forgives gaps in the tags, to order what was looked
/// up: related genres count in part.
fn related_genre_fit(kind: Kind, a: &[u32], b: &[u32]) -> f32 {
    genre_overlap(kind, a, b, related_genres::stand_in)
}

const ANIMATION: u32 = 16;
const DOCUMENTARY: u32 = 99;
/// Family, and Kids for shows.
const FAMILY: [u32; 2] = [10751, 10762];

/// One answered candidate search.
#[derive(Default)]
struct Hits {
    flag: u8,
    /// The keyword searched for and how many known titles have it.
    keyword: Option<(u64, u32)>,
    rows: Vec<ListItem>,
    /// The request failed, so there may have been more.
    failed: bool,
}

impl Hits {
    /// The rows of a search, none if it failed.
    fn of(flag: u8, rows: Result<Vec<ListItem>, CatalogError>) -> Self {
        Self {
            flag,
            failed: failed(&rows),
            rows: rows.unwrap_or_default(),
            keyword: None,
        }
    }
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

impl Found {
    /// A title only Wikidata's facts led to: nothing else is known yet.
    fn by_facts(kind: Kind, title: &Alike) -> Self {
        Self {
            kind,
            flags: FROM_FACTS,
            rank: 0,
            row: ListItem {
                id: title.tmdb_id,
                ..ListItem::default()
            },
            keywords: 0.0,
            plot: 0.0,
        }
    }
}

/// Which signals may choose the titles to look up. A viewer can switch them
/// off for Top picks. What keeps formats apart (cartoons, documentaries) and
/// the lowest rating shown always apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetrievalSignals {
    /// Shared genres.
    pub genres: bool,
    /// Films of the same time.
    pub era: bool,
    /// How well a title is rated.
    pub rating: bool,
}

impl Default for RetrievalSignals {
    fn default() -> Self {
        Self {
            genres: true,
            era: true,
            rating: true,
        }
    }
}

/// What a list row tells in words, to compare before looking the title up.
fn row_story(row: &ListItem) -> Plot {
    let name = row.title.as_deref().or(row.name.as_deref());
    let plot = row.overview.as_deref().unwrap_or_default();
    Plot::new(&format!("{}. {plot}", name.unwrap_or_default()))
}

/// Score to choose which candidates to look up: the final one, as far as a
/// list row tells. Signals switched off don't count.
fn prescore(
    f: &Found,
    seed: &SeedSearch<'_>,
    seed_keywords: &SeedKeywords,
    signals: RetrievalSignals,
) -> f32 {
    let mut likeness = 0.6 * seed_keywords.share(f.keywords).sqrt() + 1.8 * f.plot;
    for (flag, more) in [
        (FROM_PERSON, MAKER_LIKENESS),
        (FROM_COLLECTION, 1.0),
        (FROM_TITLE, 0.2),
        (FROM_TMDB_RECS, 0.6),
    ] {
        if f.flags & flag != 0 {
            likeness += more;
        }
    }
    let row = &f.row;
    let votes = f64::from(row.vote_count.unwrap_or(0));
    let differs = |ids: &[u32]| {
        ids.iter().any(|g| seed.genres.contains(g)) != ids.iter().any(|g| row.genre_ids.contains(g))
    };
    Evidence {
        genres: if signals.genres {
            genre_fit(f.kind, &seed.genres, &row.genre_ids)
        } else {
            0.0
        },
        likeness,
        fame: fame(votes),
        quality: if signals.rating {
            quality(row.vote_average, votes)
        } else {
            0.0
        },
        same_language: row.original_language.as_deref() == seed.language,
        years: if signals.era {
            let released = row.release_date.as_deref();
            let year = map::year(released.or(row.first_air_date.as_deref()));
            (seed.year, year)
        } else {
            (None, None)
        },
        animation_mismatch: differs(&[ANIMATION]),
        documentary_mismatch: differs(&[DOCUMENTARY]),
        family_mismatch: differs(&FAMILY),
    }
    .score(0.8)
}

/// Minimum reserved slots inside [`MAX_CANDIDATES`] for each specialized
/// retrieval source so high-vote genre/keyword floods cannot starve out
/// title, person, theme or TMDB-recommendation candidates before hydration.
const SOURCE_QUOTA: usize = 8;

/// Selects up to `limit` candidates for hydration with fair per-source
/// interleaving, keeping the selected list ordered by descending [`prescore`]
/// so the strongest multi-source hits hydrate first within `BUILD_BUDGET`.
///
/// Two lists compete for the places the quotas leave: the candidates by
/// [`prescore`], from what TMDB says, and by Wikidata's facts (`by_facts`, a
/// candidate's place there). Their scores can't be compared, so the places are
/// (reciprocal rank fusion): high up in one list is enough, and a title both
/// put forward on their own comes first.
fn select_for_hydration(
    candidates: Vec<Found>,
    score: impl Fn(&Found) -> f32,
    by_facts: impl Fn(&Found) -> Option<usize>,
    limit: usize,
) -> Vec<Found> {
    let mut scored: Vec<(f32, Found)> = candidates.into_iter().map(|c| (score(&c), c)).collect();
    scored.sort_by(|(a, x), (b, y)| b.total_cmp(a).then_with(|| x.row.id.cmp(&y.row.id)));
    let candidates: Vec<Found> = scored.into_iter().map(|(_, c)| c).collect();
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
    #[allow(clippy::cast_precision_loss)] // a few thousand places
    let value = |place: usize| 1.0 / (PLACE_DOUBT + place as f32);
    let mut fused: Vec<(f32, usize)> = candidates
        .iter()
        .enumerate()
        .filter(|(i, _)| !picked[*i])
        .map(|(i, c)| {
            // Only the facts know such a title: it has no place of its own.
            let own = if c.flags == FROM_FACTS { 0.0 } else { value(i) };
            (own + by_facts(c).map_or(0.0, |p| FACT_PLACES * value(p)), i)
        })
        .collect();
    fused.sort_by(|(a, i), (b, j)| b.total_cmp(a).then(i.cmp(j)));
    for (_, i) in fused.into_iter().take(limit.saturating_sub(picked_count)) {
        picked[i] = true;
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
        self.cache
            .peek(&self.at(url), ttl, phoenix_tmdb::parse)
            .await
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
        signals: RetrievalSignals,
    ) -> Vec<crate::ProfiledTitle> {
        let k = kind_of(kind);
        let deadline = tokio::time::Instant::now() + TASTE_BUDGET;
        let mut set = tokio::task::JoinSet::new();
        for (kind, imdb) in anchors.iter().take(TASTE_ANCHORS).cloned() {
            let this = Arc::clone(self);
            ask(&mut set, async move {
                let id = this.tmdb_id(kind_of(kind), &imdb).await.ok()?;
                this.details(kind_of(kind), id).await.ok()
            });
        }
        let liked: Vec<Details> = collect_until(set, deadline)
            .await
            .into_iter()
            .flatten()
            .collect();
        let stories: Vec<Plot> = liked.iter().map(map::story_of).collect();
        let liked: Vec<SeedSearch<'_>> = liked
            .iter()
            .map(|d| {
                let search = SeedSearch::new(d);
                SeedSearch {
                    // A series leads to movies of its own genres.
                    genres: genres::translate(search.kind, k, &search.genres),
                    ..search
                }
            })
            .collect();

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
            ask(&mut set, async move {
                let _permit = searches.acquire_owned().await.ok();
                Some((id, this.keyword_page(k, id).await.ok()?))
            });
        }
        // By keyword, so that nothing below depends on what answered first.
        let lists: BTreeMap<u64, phoenix_tmdb::Page<ListItem>> = collect_until(set, deadline)
            .await
            .into_iter()
            .flatten()
            .collect();
        let titles: HashMap<u64, u32> =
            lists.iter().map(|(id, p)| (*id, p.total_results)).collect();

        let known = self.seen_ids(k, seen);
        let today = self.clock.today();
        let shown = |row: &ListItem| {
            row.adult != Some(true)
                && self.announced(k, row).is_none_or(|day| day <= today)
                && !known.contains(&row.id)
                && map::rating(row.vote_average, row.vote_count).is_none_or(|r| r >= LOWEST_RATING)
        };
        // Rows bring their plot, so it can help choose before any lookup.
        let mut plots: BTreeMap<u64, Plot> = BTreeMap::new();
        for row in lists.values().flat_map(|p| &p.results) {
            plots.entry(row.id).or_insert_with(|| row_story(row));
        }
        let index = PlotIndex::new(&stories, plots.values());
        // How alike each title is to every favourite, in the order of `liked`.
        let plots: HashMap<u64, _> = plots
            .iter()
            .map(|(id, plot)| (*id, index.scores(plot)))
            .collect();
        // Per title: how well it fits each favourite, best and second best.
        let mut best: HashMap<u64, (f32, f32)> = HashMap::new();
        let mut order: Vec<Vec<u64>> = Vec::new();
        for (at, (search, ids)) in liked.iter().zip(&own).enumerate() {
            let weights = SeedKeywords::new(k, search.keywords, &titles, keywords::FAVOURITES);
            let mut found: HashMap<u64, Found> = HashMap::new();
            for id in ids {
                let Some(page) = lists.get(id) else { continue };
                if !keywords::finds_candidates(page.total_results) {
                    continue;
                }
                for (rank, row) in page.results.iter().enumerate() {
                    if !shown(row) {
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
                            plot: plots.get(&row.id).map_or(0.0, |scores| scores[at]),
                        })
                        .keywords += weights.weight(*id);
                }
            }
            let mut scored: Vec<(u64, f32)> = found
                .into_iter()
                .map(|(id, f)| (id, prescore(&f, search, &weights, signals)))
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
        let mut overall: Vec<(u64, f32)> = best
            .into_iter()
            .map(|(id, (a, b))| (id, a + 0.2 * b))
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
                    if shown(row) && found.insert(row.id) {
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
        let list_anime: HashSet<u64> = lists
            .values()
            .flat_map(|p| &p.results)
            .filter(|r| k == Kind::Tv && map::list_item_is_likely_anime(r))
            .map(|r| r.id)
            .collect();
        let mut next = next.as_slice();
        // A seen title whose TMDB id wasn't known yet shows only now. The next
        // ones take its place, and its id is known from here on.
        let mut titles = Vec::new();
        while titles.len() < wanted && !next.is_empty() {
            let (ids, rest) = next.split_at(next.len().min(wanted - titles.len()));
            next = rest;
            let (details, _) = self.hydrate(ids, Some(deadline)).await;
            let found = details.iter().filter_map(|d| {
                let mut p = map::profiled(d)?;
                if let (Details::Tv(tv), Title::Show(s)) = (d, &mut p.title) {
                    map::preserve_list_anime(tv, list_anime.contains(&tv.id), s);
                }
                Some(p)
            });
            titles.extend(
                found.filter(|p| !seen.contains(&p.profile.imdb_id) && !p.title.is_upcoming(today)),
            );
            if tokio::time::Instant::now() >= deadline {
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
        let page: phoenix_tmdb::Page<ListItem> =
            self.get_json(&keyword_url(kind, id), STABLE).await?;
        self.remember_count(kind, id, &page);
        self.note_days(kind, &page.results);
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
    #[cfg(test)]
    pub(crate) async fn similar<
        T: FromDetails + DiscoveryEligible + Clone + Send + Sync + 'static,
    >(
        self: &Arc<Self>,
        kind: ContentKind,
        imdb: &str,
        exclude: &HashSet<String>,
        limit: usize,
        preferences: Option<&SimilarPreferences>,
        pools: &PoolCache<T>,
    ) -> Result<Vec<T>, CatalogError> {
        let hide_anime = preferences.is_some_and(|p| p.hide_anime);
        self.similar_with_hide(kind, imdb, exclude, limit, preferences, hide_anime, pools)
            .await
    }

    /// "More Like This" for `imdb`, keeping the cached pool raw and applying
    /// `hide_anime` at rank time before truncation.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn similar_with_hide<
        T: FromDetails + DiscoveryEligible + Clone + Send + Sync + 'static,
    >(
        self: &Arc<Self>,
        kind: ContentKind,
        imdb: &str,
        exclude: &HashSet<String>,
        limit: usize,
        preferences: Option<&SimilarPreferences>,
        hide_anime: bool,
        pools: &PoolCache<T>,
    ) -> Result<Vec<T>, CatalogError> {
        let local_only = preferences.is_none();
        let key = format!("tmdb|{kind:?}|{}", imdb.trim());
        let cached = pools.get(&key);
        // Titles that were left out as watched and no longer are would be
        // missing. Most of what a new pool needs is still there.
        // The same goes for movies that have come out since.
        let today = self.clock.today();
        let usable = cached
            .as_ref()
            .filter(|p| p.left_out.is_subset(exclude) && p.is_current(&self.releases, today));
        let pool = if let Some(pool) = usable {
            Arc::clone(pool)
        } else {
            let built = self
                .build_pool::<T>(kind, imdb.trim(), exclude, local_only)
                .await;
            match (built, cached) {
                // Nothing at all after a failure is no empty row.
                (Ok((pool, false)), None) if !local_only && pool.entries.is_empty() => {
                    return Err(CatalogError::Upstream("no similar title arrived".into()));
                }
                (Ok((pool, false)), Some(old)) if pool.entries.is_empty() => old,
                (Ok((pool, complete)), _) => {
                    let pool = Arc::new(pool);
                    if !local_only {
                        let ttl = if complete { POOL_TTL } else { PARTIAL_TTL };
                        pools.put(key, Arc::clone(&pool), ttl);
                    }
                    pool
                }
                (Err(_), Some(old)) => old,
                (Err(e), None) => return Err(e),
            }
        };
        // What was learned since the pool was built counts too.
        let picks = rank_entries(
            &pool,
            exclude,
            limit,
            preferences,
            hide_anime,
            &self.releases,
            today,
        );
        Ok(picks.into_iter().map(|e| e.item.clone()).collect())
    }

    /// Gathers, hydrates and describes the candidates for one seed. Titles of
    /// `exclude` that are known not to be shown aren't looked up. Also tells
    /// whether every request was answered in time.
    #[allow(clippy::too_many_lines)]
    async fn build_pool<T: FromDetails + Send + 'static>(
        self: &Arc<Self>,
        kind: ContentKind,
        imdb: &str,
        exclude: &HashSet<String>,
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
        let mut set = tokio::task::JoinSet::new();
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
            ask(&mut set, async move {
                let page = this.get_json::<phoenix_tmdb::Page<ListItem>>(&url, LIST_TTL);
                Hits::of(FROM_GENRE, page.await.map(|p| p.results))
            });
        }
        for person in search.makers.iter().copied().collect::<BTreeSet<u64>>() {
            let this = Arc::clone(self);
            ask(&mut set, async move {
                let credits = this
                    .get_json::<PersonCredits>(&urls::person_credits(person), STABLE)
                    .await;
                let rows = credits.map(|c| {
                    let mut rows: Vec<ListItem> = c
                        .cast
                        .into_iter()
                        .chain(c.crew)
                        .filter(|r| r.kind_or(k) == Some(k))
                        .collect();
                    rows.sort_by_key(|r| std::cmp::Reverse(r.vote_count.unwrap_or(0)));
                    rows.dedup_by_key(|r| r.id);
                    rows.truncate(PERSON_TITLES);
                    rows
                });
                Hits::of(FROM_PERSON, rows)
            });
        }
        if let Some(cid) = search.collection {
            let this = Arc::clone(self);
            ask(&mut set, async move {
                let url = urls::collection(cid);
                let films = this.get_json::<Collection>(&url, STABLE);
                Hits::of(FROM_TITLE | FROM_COLLECTION, films.await.map(|c| c.parts))
            });
        }
        let stem = franchise_stem(&seed.title);
        if stem.len() >= 4 {
            let this = Arc::clone(self);
            ask(&mut set, async move {
                let url = urls::search(k, &stem, 1);
                let page = this.get_json::<phoenix_tmdb::Page<ListItem>>(&url, LIST_TTL);
                let mut hits = Hits::of(FROM_TITLE, page.await.map(|p| p.results));
                hits.rows.truncate(TITLE_TAKE);
                hits
            });
        }
        let searches = Arc::new(tokio::sync::Semaphore::new(SEARCHES));
        for id in keywords::searchable(search.keywords) {
            let this = Arc::clone(self);
            let searches = Arc::clone(&searches);
            ask(&mut set, async move {
                let _permit = searches.acquire_owned().await.ok();
                let page = this.keyword_page(k, id).await;
                Hits {
                    keyword: page.as_ref().ok().map(|p| (id, p.total_results)),
                    ..Hits::of(FROM_THEME, page.map(|p| p.results))
                }
            });
        }
        // First page of TMDB's `/recommendations` for this explicitly opened
        // seed (coalesced, cached; cache-only when `local_only`; never `/similar`).
        if self.audience_candidates {
            let url = urls::recommendations(k, seed_id, 1);
            let this = Arc::clone(self);
            ask(&mut set, async move {
                let page = if local_only {
                    let saved = this.peek_json::<phoenix_tmdb::Page<ListItem>>(&url, LIST_TTL);
                    saved.await.ok_or(CatalogError::NotFound)
                } else {
                    this.get_json(&url, LIST_TTL).await
                };
                Hits::of(FROM_TMDB_RECS, page.map(|p| p.results))
            });
        }

        let searched = set.len();
        let lists: Vec<Hits> = collect_until(set, started + SEARCH_BUDGET).await;
        let all_answered = lists.len() == searched && lists.iter().all(|l| !l.failed);
        let titles: HashMap<u64, u32> = lists.iter().filter_map(|l| l.keyword).collect();
        let seed_keywords = SeedKeywords::new(k, search.keywords, &titles, keywords::ONE_TITLE);
        // Before any row is judged: one list can have the day another leaves out.
        for list in &lists {
            self.note_days(k, &list.rows);
        }

        // Merge by TMDB id.
        let hidden = self.seen_titles(k, exclude);
        let mut left_out = HashSet::new();
        let today = self.clock.today();
        let mut opens = None;
        let mut found: BTreeMap<u64, Found> = BTreeMap::new();
        for Hits {
            flag,
            keyword,
            rows,
            ..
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
                if let Some(imdb) = hidden.get(&row.id) {
                    left_out.insert(imdb.clone());
                    continue;
                }
                // Not out yet: the lookup goes to a movie that is.
                if self.announced(rk, &row) > Some(today) {
                    wait_for(&mut opens, MovieId::Tmdb(row.id), map::row_release(&row));
                    continue;
                }
                let entry = found.entry(row.id).or_insert_with(|| Found {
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
        // What Wikidata's facts say is alike, from the data that comes with the
        // app: also titles none of the lists above had, which costs no request.
        let bundle = (self.facts)();
        let alike = bundle.map_or_else(Vec::new, |b| b.alike_on_tmdb(imdb, k == Kind::Tv));
        let mut by_facts: HashMap<u64, usize> = HashMap::new();
        let mut added = 0;
        for (place, title) in alike.iter().enumerate() {
            by_facts.entry(title.tmdb_id).or_insert(place);
            if added == FACT_TITLES || title.tmdb_id == seed_id {
                continue;
            }
            // The facts don't tell when a movie comes out, but a list might have.
            let by_facts = Found::by_facts(k, title);
            if self.announced(k, &by_facts.row) > Some(today) {
                let own = map::row_release(&by_facts.row);
                wait_for(&mut opens, MovieId::Tmdb(title.tmdb_id), own);
                continue;
            }
            let Entry::Vacant(entry) = found.entry(title.tmdb_id) else {
                continue;
            };
            let id = bundle.and_then(|b| b.imdb_id_of(title)).unwrap_or_default();
            if exclude.contains(&id) {
                left_out.insert(id);
                continue;
            }
            entry.insert(by_facts);
            added += 1;
        }

        // Rows bring their plot, so it can help choose before any lookup.
        let mut found: Vec<Found> = found.into_values().collect();
        let plots: Vec<Plot> = found.iter().map(|f| row_story(&f.row)).collect();
        let index = PlotIndex::new([&seed.plot], &plots);
        for (f, plot) in found.iter_mut().zip(&plots) {
            f.plot = index.scores(plot)[0];
        }

        // Hydrate the most promising candidates within the budget using fair
        // source interleaving so no single high-vote source starves the others.
        let ranked = select_for_hydration(
            found,
            |f| prescore(f, &search, &seed_keywords, RetrievalSignals::default()),
            |f| by_facts.get(&f.row.id).copied(),
            MAX_CANDIDATES,
        );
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
                let votes = profiled.profile.popularity.unwrap_or(0.0);
                Some(PoolEntry {
                    sources: f.flags,
                    listed: Vec::new(),
                    base_themes: themes.clone(),
                    themes,
                    facts: None,
                    fit: Some(Fit {
                        genres: related_genre_fit(k, &search.genres, &own.genres),
                        subjects: seed_keywords.fit(own.keywords),
                        fame: fame(votes),
                        quality: quality(profiled.profile.rating, votes),
                        same_language: own.language == search.language,
                        same_series: search.collection.is_some()
                            && own.collection == search.collection,
                        same_certification: search
                            .certification
                            .as_ref()
                            .zip(own.certification.as_ref())
                            .map(|(a, b)| a == b),
                    }),
                    out_from: match &profiled.title {
                        Title::Movie(movie) => Some(movie.release),
                        Title::Show(_) => None,
                    },
                    undated: false,
                    item: T::from_details_with_row(d, &f.row)?,
                    profile: profiled.profile,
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
                seed_facts: None,
                entries,
                left_out,
                opens,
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

/// Adds a request to `set` for [`collect_until`], with its place in the order
/// they were asked in.
fn ask<T: Send + 'static>(
    set: &mut tokio::task::JoinSet<(usize, T)>,
    request: impl Future<Output = T> + Send + 'static,
) {
    let place = set.len();
    set.spawn(async move { (place, request.await) });
}

/// What `set` finishes by `deadline`, in the order it was asked for: weights
/// added up in the order the answers arrive differ in their last digits, which
/// decides between two titles that are level. The rest goes on in the
/// background, so its answers are saved for the next time.
async fn collect_until<T: Send + 'static>(
    mut set: tokio::task::JoinSet<(usize, T)>,
    deadline: tokio::time::Instant,
) -> Vec<T> {
    let mut done = Vec::with_capacity(set.len());
    while let Ok(Some(joined)) = tokio::time::timeout_at(deadline, set.join_next()).await {
        done.extend(joined.ok());
    }
    set.detach_all();
    done.sort_unstable_by_key(|(place, _)| *place);
    done.into_iter().map(|(_, answer)| answer).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Titles 0 to `n`, best first by what TMDB says, and `more` only the
    /// facts know.
    fn candidates(n: u64, more: std::ops::Range<u64>) -> Vec<Found> {
        let title = |id, flags| Found {
            kind: Kind::Movie,
            flags,
            rank: 0,
            row: ListItem {
                id,
                ..ListItem::default()
            },
            keywords: 0.0,
            plot: 0.0,
        };
        let listed = (0..n).map(|id| title(id, FROM_GENRE));
        listed.chain(more.map(|id| title(id, FROM_FACTS))).collect()
    }

    #[allow(clippy::cast_precision_loss)]
    fn chosen(found: Vec<Found>, by_facts: &[u64]) -> HashSet<u64> {
        let place = |f: &Found| by_facts.iter().position(|id| *id == f.row.id);
        select_for_hydration(found, |f| -(f.row.id as f32), place, 10)
            .iter()
            .map(|f| f.row.id)
            .collect()
    }

    /// Every order of `n` things.
    fn orders(n: usize) -> Vec<Vec<usize>> {
        if n == 0 {
            return vec![Vec::new()];
        }
        let shorter = orders(n - 1);
        let put = |at: usize| {
            shorter.iter().map(move |order| {
                let mut order = order.clone();
                order.insert(at, n - 1);
                order
            })
        };
        (0..n).flat_map(put).collect()
    }

    #[tokio::test]
    #[allow(clippy::unwrap_used)]
    async fn answers_count_in_the_order_they_were_asked_for() {
        // Added up in another order these differ in their last digit.
        let weights = [0.1_f32, 0.7, 0.3, 0.9];
        let sum = |all: &[f32]| all.iter().sum::<f32>();
        let mut sums = HashSet::new();
        for arrival in orders(weights.len()) {
            let (send, answers): (Vec<_>, Vec<_>) = weights
                .map(|_| tokio::sync::oneshot::channel())
                .into_iter()
                .unzip();
            let mut set = tokio::task::JoinSet::new();
            for answer in answers {
                ask(&mut set, async move { answer.await.unwrap() });
            }
            let mut send: Vec<_> = send.into_iter().map(Some).collect();
            for i in &arrival {
                send[*i].take().unwrap().send(weights[*i]).unwrap();
                // Its request is over before the next one is.
                tokio::task::yield_now().await;
            }
            let end = tokio::time::Instant::now() + Duration::from_secs(5);
            let all = collect_until(set, end).await;
            assert_eq!(all, weights, "arrived as {arrival:?}");
            sums.insert(sum(&arrival.iter().map(|i| weights[*i]).collect::<Vec<_>>()).to_bits());
        }
        assert!(sums.len() > 1, "the weights don't show the difference");
    }

    #[test]
    fn related_genres_make_up_for_gaps_in_the_tags() {
        let (action, comedy, crime, drama, thriller) = (28, 35, 80, 18, 53);
        let seed = [drama, thriller, crime];
        let fit = |other: &[u32]| related_genre_fit(Kind::Movie, &seed, other);
        let exact = |other: &[u32]| genre_fit(Kind::Movie, &seed, other);
        // A heist film tagged "action" instead of "thriller" is closer than a
        // comedy with as many of the same tags, but not as close as one with all.
        let (heist, caper) = ([action, crime, drama], [comedy, crime, drama]);
        assert!((exact(&heist) - exact(&caper)).abs() < 1e-6);
        assert!(fit(&heist) > fit(&caper) + 0.05);
        assert!(fit(&heist) < fit(&seed));
        // The same tags count as they did, and either title can be the seed.
        assert!((fit(&seed) - exact(&seed)).abs() < 1e-6);
        assert!((fit(&heist) - related_genre_fit(Kind::Movie, &heist, &seed)).abs() < 1e-6);
        // Nothing in common stays nothing.
        assert!(related_genre_fit(Kind::Movie, &[comedy], &[10752]) < 1e-6);
        assert!(related_genre_fit(Kind::Tv, &[drama], &[]) < 1e-6);
    }

    #[test]
    fn both_lists_choose_what_is_looked_up() {
        // Without facts the best by TMDB's lists, as before.
        assert_eq!(chosen(candidates(100, 0..0), &[]), (0..10).collect());
        // What both put forward comes first, also from further down.
        let both = chosen(candidates(100, 0..0), &[30, 31]);
        assert!(both.contains(&30) && both.contains(&31) && !both.contains(&9));
        // Titles only the facts know get in when there's room for them, but
        // don't push out the best of the others.
        let new = chosen(candidates(100, 200..240), &(200..240).collect::<Vec<_>>());
        assert!((0..5).all(|id| new.contains(&id)), "{new:?}");
        let few = chosen(candidates(5, 200..240), &(200..240).collect::<Vec<_>>());
        assert_eq!(few, (0..5).chain(200..205).collect());
    }
}
