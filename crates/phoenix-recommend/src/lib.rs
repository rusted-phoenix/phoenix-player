//! Personal recommendations learned **only from the user's own activity in
//! Phoenix** (favorites, watched titles and episodes, playback progress).
//! No other users' data, no accounts, nothing leaves the device except plain
//! catalog lookups.
//!
//! - [`taste`]: turns the history into a [`TasteProfile`] (what, how much, how recently).
//! - [`rank`]: scores catalog candidates against it, explains each pick, diversifies.
//! - [`Recommender`]: gathers candidates from the catalog (the user's top genres,
//!   favourite directors/creators and actors, top franchise, popular titles), with an
//!   in-memory cache so recomputing after every favourite toggle is cheap.
//!
//! Weights and their rationale are documented in the module headers.

pub mod rank;
pub mod taste;

pub use rank::Reason;
pub use taste::{HistoryEntry, LikeOrigin, Signals, TasteProfile, engagement};

use phoenix_catalog::{
    CatalogClient, DiscoverSource, ProfiledTitle, Title, TitleProfile, franchise_stem,
};
use phoenix_core::ContentKind;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long catalog listings are reused before being fetched again.
const LISTING_TTL: Duration = Duration::from_secs(30 * 60);
/// Upper bound on cached title profiles kept in memory across a session.
const MAX_CACHED_PROFILES: usize = 512;
/// Upper bound on cached discovery listings.
const MAX_CACHED_LISTINGS: usize = 128;
/// Upper bound on cached "Because you watched" similar lists.
const MAX_CACHED_SIMILAR: usize = 64;
/// History titles (by engagement) whose metadata is used to learn the taste.
const MAX_HISTORY: usize = 40;
/// Thin people/franchise search hits hydrated per request.
const MAX_HYDRATE: usize = 16;

/// One personal pick.
#[derive(Debug, Clone, PartialEq)]
pub struct Recommendation {
    /// The recommended movie or show.
    pub title: Title,
    /// Why it was picked.
    pub reason: Reason,
}

/// "Because you watched X" rail.
#[derive(Debug, Clone, PartialEq)]
pub struct BecauseYouWatched {
    /// Title the rail is anchored on.
    pub anchor_title: String,
    /// Its IMDb id.
    pub anchor_imdb_id: String,
    /// Similar titles the user hasn't touched yet, best first.
    pub titles: Vec<Title>,
}

type Cached<T> = Mutex<HashMap<String, (Instant, T)>>;

/// Personal recommender (cheap to share; keep one per app).
pub struct Recommender {
    catalog: Arc<CatalogClient>,
    /// Full metadata per title (history and hydrated search hits), per session.
    profiles: Mutex<HashMap<(ContentKind, String), ProfiledTitle>>,
    listings: Cached<Vec<ProfiledTitle>>,
    similar: Cached<Vec<Title>>,
}

fn cache_get<T: Clone>(cache: &Cached<T>, key: &str) -> Option<T> {
    let g = cache.lock().ok()?;
    g.get(key)
        .filter(|(at, _)| at.elapsed() < LISTING_TTL)
        .map(|(_, v)| v.clone())
}

fn cache_put<T>(cache: &Cached<T>, key: String, value: T, max_entries: usize) {
    if let Ok(mut g) = cache.lock() {
        g.retain(|_, (at, _)| at.elapsed() < LISTING_TTL);
        while g.len() >= max_entries {
            let Some(oldest) = g
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            g.remove(&oldest);
        }
        g.insert(key, (Instant::now(), value));
    }
}

impl Recommender {
    /// Recommender over `catalog`.
    pub fn new(catalog: Arc<CatalogClient>) -> Self {
        Self {
            catalog,
            profiles: Mutex::new(HashMap::new()),
            listings: Mutex::new(HashMap::new()),
            similar: Mutex::new(HashMap::new()),
        }
    }

    /// Clears cached title profiles, listings, and similar-title results
    /// (called when the user resets recommendations or switches metadata catalog).
    pub fn clear_cache(&self) {
        if let Ok(mut g) = self.profiles.lock() {
            g.clear();
        }
        if let Ok(mut g) = self.listings.lock() {
            g.clear();
        }
        if let Ok(mut g) = self.similar.lock() {
            g.clear();
        }
    }

    /// Catalog metadata for the most engaged history titles (cached per session).
    /// Zero-engagement entries (e.g. view-only or pre-reset `seen_only`) are
    /// skipped so they never consume hydration slots.
    async fn history_profiles(
        &self,
        history: &[HistoryEntry],
        now_unix: i64,
    ) -> Vec<(HistoryEntry, TitleProfile)> {
        let mut ordered: Vec<&HistoryEntry> = history
            .iter()
            .filter(|e| engagement(&e.signals, now_unix).abs() >= 1e-3)
            .collect();
        ordered.sort_by(|a, b| {
            engagement(&b.signals, now_unix)
                .abs()
                .total_cmp(&engagement(&a.signals, now_unix).abs())
        });
        ordered.truncate(MAX_HISTORY);

        let missing_for = |kind: ContentKind| -> Vec<String> {
            let Ok(cache) = self.profiles.lock() else {
                return Vec::new();
            };
            ordered
                .iter()
                .filter(|e| e.kind == kind && !cache.contains_key(&(kind, e.imdb_id.clone())))
                .map(|e| e.imdb_id.clone())
                .collect()
        };
        let missing_movies = missing_for(ContentKind::Movie);
        let missing_shows = missing_for(ContentKind::Show);
        tokio::join!(
            async {
                if !missing_movies.is_empty() {
                    self.hydrate(ContentKind::Movie, &missing_movies).await;
                }
            },
            async {
                if !missing_shows.is_empty() {
                    self.hydrate(ContentKind::Show, &missing_shows).await;
                }
            },
        );

        let Ok(cache) = self.profiles.lock() else {
            return Vec::new();
        };
        ordered
            .into_iter()
            .filter_map(|e| {
                cache
                    .get(&(e.kind, e.imdb_id.clone()))
                    .map(|p| (e.clone(), p.profile.clone()))
            })
            .collect()
    }

    /// Full metadata for `ids` of `kind`, fetching only what isn't cached yet.
    async fn hydrate(&self, kind: ContentKind, ids: &[String]) -> Vec<ProfiledTitle> {
        let missing: Vec<String> = match self.profiles.lock() {
            Ok(cache) => ids
                .iter()
                .filter(|id| !cache.contains_key(&(kind, (*id).clone())))
                .cloned()
                .collect(),
            Err(_) => return Vec::new(),
        };
        if !missing.is_empty() {
            let fetched = self.catalog.profiled_titles(kind, &missing).await;
            if let Ok(mut cache) = self.profiles.lock() {
                if cache.len().saturating_add(fetched.len()) > MAX_CACHED_PROFILES {
                    let keep = MAX_CACHED_PROFILES / 2;
                    let drop_count = cache.len().saturating_sub(keep);
                    let to_drop: Vec<_> = cache.keys().take(drop_count).cloned().collect();
                    for k in to_drop {
                        cache.remove(&k);
                    }
                }
                for p in fetched {
                    cache.insert((kind, p.profile.imdb_id.clone()), p);
                }
            }
        }
        let Ok(cache) = self.profiles.lock() else {
            return Vec::new();
        };
        ids.iter()
            .filter_map(|id| cache.get(&(kind, id.clone())).cloned())
            .collect()
    }

    /// Fetches the given listings in parallel, reusing cached ones.
    async fn listings(
        &self,
        kind: ContentKind,
        sources: Vec<DiscoverSource>,
    ) -> Vec<ProfiledTitle> {
        let mut out = Vec::new();
        let mut set = tokio::task::JoinSet::new();
        for src in sources {
            let key = format!("{kind:?}:{src:?}");
            if let Some(hit) = cache_get(&self.listings, &key) {
                out.extend(hit);
                continue;
            }
            let catalog = Arc::clone(&self.catalog);
            set.spawn(async move {
                let items = catalog.discover(kind, &src).await;
                (key, items)
            });
        }
        while let Some(joined) = set.join_next().await {
            if let Ok((key, items)) = joined {
                if !items.is_empty() {
                    cache_put(&self.listings, key, items.clone(), MAX_CACHED_LISTINGS);
                }
                out.extend(items);
            }
        }
        out
    }

    /// Personal picks of `kind` for this history, best first (empty when the
    /// history has nothing positive to learn from).
    pub async fn for_you(
        &self,
        kind: ContentKind,
        history: &[HistoryEntry],
        now_unix: i64,
        limit: usize,
    ) -> Vec<Recommendation> {
        let profiled = self.history_profiles(history, now_unix).await;
        let mut taste = TasteProfile::learn(&profiled, kind, now_unix);
        // Exclude every watched/in-progress/favorited title across the entire
        // history, not just the top MAX_HISTORY hydrated entries.
        taste.add_seen(
            history
                .iter()
                .filter(|e| e.signals.is_seen())
                .map(|e| e.imdb_id.clone()),
        );
        if taste.is_empty() {
            return Vec::new();
        }

        // Candidate pool: popular titles, top genres (2 pages for top 2 genres),
        // filmographies of favourite directors/creators and actors, plus a
        // franchise search for the strongest liked title of this kind.
        let mut sources = vec![DiscoverSource::Popular {
            genre: None,
            page: 1,
        }];
        for (i, g) in taste.top_genres(4).into_iter().enumerate() {
            sources.push(DiscoverSource::Popular {
                genre: Some(g.clone()),
                page: 1,
            });
            if i < 2 {
                sources.push(DiscoverSource::Popular {
                    genre: Some(g),
                    page: 2,
                });
            }
        }
        let mut maker_keys = TasteProfile::top_people(&taste.makers, 2, 0.8);
        if maker_keys.is_empty() {
            maker_keys = TasteProfile::top_people(&taste.makers, 1, 0.45);
        }
        let mut cast_keys = TasteProfile::top_people(&taste.cast, 2, 1.0);
        if cast_keys.is_empty() {
            cast_keys = TasteProfile::top_people(&taste.cast, 2, 0.45);
        }
        let people: Vec<String> = maker_keys
            .into_iter()
            .chain(cast_keys)
            .map(|k| taste.display(&k))
            .collect();
        for p in &people {
            sources.push(DiscoverSource::Search(p.clone()));
        }
        if let Some(top_same_kind) = profiled
            .iter()
            .filter(|(e, _)| e.kind == kind && e.signals.like_origin().is_some())
            .max_by(|a, b| {
                engagement(&a.0.signals, now_unix).total_cmp(&engagement(&b.0.signals, now_unix))
            })
        {
            let stem = franchise_stem(&top_same_kind.1.title);
            if stem.len() >= 4 {
                sources.push(DiscoverSource::Search(stem));
            }
        }
        let pool = self.listings(kind, sources).await;

        // People/title searches return thin hits: hydrate the ones we don't know yet.
        let rich: HashSet<String> = pool
            .iter()
            .filter(|p| p.is_rich())
            .map(|p| p.profile.imdb_id.clone())
            .collect();
        let people_lower: Vec<String> = people.iter().map(|n| n.to_lowercase()).collect();
        let mut thin_ids: Vec<String> = Vec::new();
        for p in pool.iter().filter(|p| !p.is_rich()) {
            let id = &p.profile.imdb_id;
            if rich.contains(id) || taste.seen.contains(id) || thin_ids.contains(id) {
                continue;
            }
            let title_lower = p.profile.title.to_lowercase();
            let about_person = people_lower.iter().any(|name| title_lower.contains(name));
            if !about_person {
                thin_ids.push(id.clone());
            }
        }
        thin_ids.truncate(MAX_HYDRATE);
        let hydrated = self.hydrate(kind, &thin_ids).await;

        let candidates: Vec<(TitleProfile, Title)> = pool
            .into_iter()
            .filter(ProfiledTitle::is_rich)
            .chain(hydrated)
            .filter(|p| p.title.kind() == kind)
            .map(|p| (p.profile, p.title))
            .collect();
        tracing::debug!(
            ?kind,
            pool = candidates.len(),
            liked = taste.liked.len(),
            "for_you: ranking"
        );
        rank::rank(&taste, candidates, limit)
            .into_iter()
            .map(|s| Recommendation {
                title: s.item,
                reason: s.reason,
            })
            .collect()
    }

    /// "Because you watched X": titles similar to the user's most engaging
    /// recently watched title (any kind), minus everything already seen.
    pub async fn because_you_watched(
        &self,
        history: &[HistoryEntry],
        now_unix: i64,
        limit: usize,
    ) -> Option<BecauseYouWatched> {
        let anchor = history
            .iter()
            .filter(|e| e.signals.is_watched_signal() && !e.title.trim().is_empty())
            .map(|e| (engagement(&e.signals, now_unix), e))
            .filter(|(w, _)| *w >= 1.5)
            .max_by(|a, b| a.0.total_cmp(&b.0))?
            .1;
        let seen: HashSet<&str> = history
            .iter()
            .filter(|e| e.signals.is_seen())
            .map(|e| e.imdb_id.as_str())
            .collect();
        let key = format!("{:?}:{}", anchor.kind, anchor.imdb_id);
        let titles = match cache_get(&self.similar, &key) {
            Some(hit) => hit,
            None => {
                let fetched: Vec<Title> = match anchor.kind {
                    ContentKind::Movie => self
                        .catalog
                        .similar_movies(&anchor.imdb_id, limit + 12)
                        .await
                        .ok()?
                        .into_iter()
                        .map(Title::Movie)
                        .collect(),
                    ContentKind::Show => self
                        .catalog
                        .similar_shows(&anchor.imdb_id, limit + 12)
                        .await
                        .ok()?
                        .into_iter()
                        .map(Title::Show)
                        .collect(),
                };
                cache_put(&self.similar, key, fetched.clone(), MAX_CACHED_SIMILAR);
                fetched
            }
        };
        let titles: Vec<Title> = titles
            .into_iter()
            .filter(|t| !seen.contains(t.imdb_id()))
            .take(limit)
            .collect();
        (!titles.is_empty()).then(|| BecauseYouWatched {
            anchor_title: anchor.title.clone(),
            anchor_imdb_id: anchor.imdb_id.clone(),
            titles,
        })
    }
}
