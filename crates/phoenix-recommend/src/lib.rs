//! Personal recommendations learned **only from the user's own activity in
//! Phoenix** (favorites, watched titles and episodes, playback progress).
//! No other users' data, no accounts, nothing leaves the device except plain
//! catalog lookups.
//!
//! - [`taste`]: turns the history into a [`TasteProfile`] (what, how much, how recently).
//! - [`rank`]: scores catalog candidates against it, explains each pick, diversifies.
//! - [`Recommender`]: gathers candidates from the catalog (the user's top genres,
//!   favourite directors/creators and actors, top franchise, popular titles, and the
//!   best-known titles of their favourite themes when this device already has those
//!   lists), with an in-memory `Arc`-backed cache so recomputing after every favourite
//!   toggle is cheap.
//!
//! Themes come only from what the device already knows
//! (`CatalogClient::attach_known_themes`, `known_theme_titles`): picks never ask
//! Wikidata anything, so it never learns the user's history.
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
/// How long hydrated per-title profiles stay cached in memory.
const PROFILE_TTL: Duration = Duration::from_secs(6 * 60 * 60);
/// Short TTL for empty listings or missing `/meta` lookups so rapid favorite
/// toggles don't re-hit the network on every recompute, while transient
/// failures still recover quickly.
const NEGATIVE_TTL: Duration = Duration::from_secs(5 * 60);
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
/// Favourite themes whose best-known titles join the candidates.
const MAX_THEMES: usize = 2;
/// Theme-list titles hydrated per request.
const MAX_THEME_HYDRATE: usize = 12;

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

type Cached<T> = Mutex<HashMap<String, (Instant, Duration, Arc<T>)>>;
type ProfileEntry = (Instant, Duration, Option<Arc<ProfiledTitle>>);
type ProfileCache = Mutex<HashMap<(ContentKind, String), ProfileEntry>>;

/// Personal recommender (cheap to share; keep one per app).
pub struct Recommender {
    catalog: Arc<CatalogClient>,
    /// Full metadata per title (history and hydrated search hits), TTL-bounded.
    profiles: ProfileCache,
    listings: Cached<Vec<ProfiledTitle>>,
    similar: Cached<Vec<Title>>,
}

fn cache_get<T>(cache: &Cached<T>, key: &str) -> Option<Arc<T>> {
    let g = cache.lock().ok()?;
    g.get(key)
        .filter(|(at, ttl, _)| at.elapsed() < *ttl)
        .map(|(_, _, v)| Arc::clone(v))
}

fn cache_put<T>(cache: &Cached<T>, key: String, value: Arc<T>, ttl: Duration, max_entries: usize) {
    if let Ok(mut g) = cache.lock() {
        g.retain(|_, (at, entry_ttl, _)| at.elapsed() < *entry_ttl);
        if g.len() >= max_entries && !g.contains_key(&key) {
            let drop_n = (max_entries / 4).max(1);
            let mut ages: Vec<(Instant, String)> =
                g.iter().map(|(k, (at, _, _))| (*at, k.clone())).collect();
            ages.sort_unstable_by_key(|(at, _)| *at);
            for (_, k) in ages.into_iter().take(drop_n) {
                g.remove(&k);
            }
        }
        g.insert(key, (Instant::now(), ttl, value));
    }
}

fn evict_profiles_if_needed(
    cache: &mut HashMap<(ContentKind, String), ProfileEntry>,
    incoming: usize,
) {
    cache.retain(|_, (at, ttl, _)| at.elapsed() < *ttl);
    if cache.len().saturating_add(incoming) > MAX_CACHED_PROFILES {
        let drop_n = (MAX_CACHED_PROFILES / 4)
            .max(cache.len().saturating_add(incoming) - MAX_CACHED_PROFILES);
        let mut ages: Vec<(Instant, (ContentKind, String))> = cache
            .iter()
            .map(|(k, (at, _, _))| (*at, k.clone()))
            .collect();
        ages.sort_unstable_by_key(|(at, _)| *at);
        for (_, k) in ages.into_iter().take(drop_n) {
            cache.remove(&k);
        }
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

    /// Catalog metadata for the most engaged history titles (cached with TTL).
    /// Zero-engagement entries (e.g. view-only or pre-reset `seen_only`) are
    /// skipped so they never consume hydration slots.
    async fn history_profiles(
        &self,
        history: &[HistoryEntry],
        now_unix: i64,
    ) -> Vec<(HistoryEntry, TitleProfile)> {
        let mut ordered: Vec<(&HistoryEntry, f32)> = history
            .iter()
            .filter_map(|e| {
                let w = engagement(&e.signals, now_unix).abs();
                (w.is_finite() && w >= 1e-3).then_some((e, w))
            })
            .collect();
        ordered.sort_by(|a, b| b.1.total_cmp(&a.1));
        ordered.truncate(MAX_HISTORY);

        let missing_for = |kind: ContentKind| -> Vec<String> {
            let Ok(cache) = self.profiles.lock() else {
                return Vec::new();
            };
            ordered
                .iter()
                .filter(|(e, _)| {
                    e.kind == kind
                        && !cache
                            .get(&(kind, e.imdb_id.clone()))
                            .is_some_and(|(at, ttl, _)| at.elapsed() < *ttl)
                })
                .map(|(e, _)| e.imdb_id.clone())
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
            .filter_map(|(e, _)| {
                cache
                    .get(&(e.kind, e.imdb_id.clone()))
                    .filter(|(at, ttl, _)| at.elapsed() < *ttl)
                    .and_then(|(_, _, opt)| opt.as_ref())
                    .map(|p| (e.clone(), p.profile.clone()))
            })
            .collect()
    }

    /// Full metadata for `ids` of `kind`, fetching only what isn't cached (or expired).
    async fn hydrate(&self, kind: ContentKind, ids: &[String]) -> Vec<Arc<ProfiledTitle>> {
        let missing: Vec<String> = match self.profiles.lock() {
            Ok(cache) => ids
                .iter()
                .filter(|id| {
                    !cache
                        .get(&(kind, (*id).clone()))
                        .is_some_and(|(at, ttl, _)| at.elapsed() < *ttl)
                })
                .cloned()
                .collect(),
            Err(_) => return Vec::new(),
        };
        if !missing.is_empty() {
            let mut fetched = self.catalog.profiled_titles(kind, &missing).await;
            self.catalog.attach_known_themes(&mut fetched).await;
            if let Ok(mut cache) = self.profiles.lock() {
                evict_profiles_if_needed(&mut cache, missing.len());
                let now = Instant::now();
                let mut got: HashSet<String> = HashSet::with_capacity(fetched.len());
                for p in fetched {
                    let id = p.profile.imdb_id.clone();
                    got.insert(id.clone());
                    cache.insert((kind, id), (now, PROFILE_TTL, Some(Arc::new(p))));
                }
                for id in missing {
                    if !got.contains(&id) {
                        cache.insert((kind, id), (now, NEGATIVE_TTL, None));
                    }
                }
            }
        }
        let Ok(cache) = self.profiles.lock() else {
            return Vec::new();
        };
        ids.iter()
            .filter_map(|id| {
                cache
                    .get(&(kind, id.clone()))
                    .filter(|(at, ttl, _)| at.elapsed() < *ttl)
                    .and_then(|(_, _, opt)| opt.as_ref())
                    .map(Arc::clone)
            })
            .collect()
    }

    /// Fetches deduplicated listings in parallel, preserving `sources` order
    /// (so thin-hit selection is deterministic across cold and cached runs) and
    /// returning cheap `Arc` slices from cache without deep-cloning.
    async fn listings(
        &self,
        kind: ContentKind,
        sources: Vec<DiscoverSource>,
    ) -> Vec<Arc<Vec<ProfiledTitle>>> {
        let mut unique: Vec<DiscoverSource> = Vec::with_capacity(sources.len());
        let mut seen_src: HashSet<DiscoverSource> = HashSet::with_capacity(sources.len());
        for src in sources {
            if seen_src.insert(src.clone()) {
                unique.push(src);
            }
        }
        let mut out: Vec<Option<Arc<Vec<ProfiledTitle>>>> = vec![None; unique.len()];
        let mut set = tokio::task::JoinSet::new();
        for (idx, src) in unique.into_iter().enumerate() {
            let key = format!("{kind:?}:{src:?}");
            if let Some(hit) = cache_get(&self.listings, &key) {
                out[idx] = Some(hit);
                continue;
            }
            let catalog = Arc::clone(&self.catalog);
            set.spawn(async move {
                let mut items = catalog.discover(kind, &src).await;
                catalog.attach_known_themes(&mut items).await;
                let items = Arc::new(items);
                (idx, key, items)
            });
        }
        while let Some(joined) = set.join_next().await {
            if let Ok((idx, key, items)) = joined {
                let ttl = if items.is_empty() {
                    NEGATIVE_TTL
                } else {
                    LISTING_TTL
                };
                cache_put(
                    &self.listings,
                    key,
                    Arc::clone(&items),
                    ttl,
                    MAX_CACHED_LISTINGS,
                );
                if let Some(slot) = out.get_mut(idx) {
                    *slot = Some(items);
                }
            }
        }
        out.into_iter().flatten().collect()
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
        let mut seen_people: HashSet<String> = HashSet::new();
        let people: Vec<String> = maker_keys
            .into_iter()
            .chain(cast_keys)
            .filter(|k| seen_people.insert(k.clone()))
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
        let themes = taste.top_themes(MAX_THEMES);
        let (pages, theme_lists) = tokio::join!(self.listings(kind, sources), async {
            let mut lists = Vec::with_capacity(themes.len());
            for t in &themes {
                lists.push((t.clone(), self.catalog.known_theme_titles(kind, t).await));
            }
            lists
        });

        // People/title searches return thin hits: hydrate up to MAX_HYDRATE.
        let rich: HashSet<&str> = pages
            .iter()
            .flat_map(|page| page.iter())
            .filter(|p| p.is_rich())
            .map(|p| p.profile.imdb_id.as_str())
            .collect();
        let people_lower: Vec<String> = people.iter().map(|n| n.to_lowercase()).collect();
        let mut thin_ids: Vec<String> = Vec::with_capacity(MAX_HYDRATE);
        let mut thin_seen: HashSet<&str> = HashSet::with_capacity(MAX_HYDRATE);
        'outer: for page in &pages {
            for p in page.iter().filter(|p| !p.is_rich()) {
                let id = p.profile.imdb_id.as_str();
                if rich.contains(id) || taste.seen.contains(id) || !thin_seen.insert(id) {
                    continue;
                }
                let title_lower = p.profile.title.to_lowercase();
                let about_person = people_lower.iter().any(|name| title_lower.contains(name));
                if !about_person {
                    thin_ids.push(id.to_owned());
                    if thin_ids.len() >= MAX_HYDRATE {
                        break 'outer;
                    }
                }
            }
        }
        // Best-known titles of the favourite themes (round-robin), not already
        // listed or seen; each remembers which theme list found it.
        let mut theme_of: HashMap<String, String> = HashMap::new();
        let mut theme_ids: Vec<String> = Vec::with_capacity(MAX_THEME_HYDRATE);
        let longest = theme_lists.iter().map(|(_, l)| l.len()).max().unwrap_or(0);
        'themes: for i in 0..longest {
            for (theme, list) in &theme_lists {
                let Some(id) = list.get(i) else { continue };
                if rich.contains(id.as_str())
                    || taste.seen.contains(id)
                    || thin_seen.contains(id.as_str())
                    || theme_of.contains_key(id)
                {
                    continue;
                }
                theme_of.insert(id.clone(), theme.clone());
                theme_ids.push(id.clone());
                if theme_ids.len() >= MAX_THEME_HYDRATE {
                    break 'themes;
                }
            }
        }
        thin_ids.extend(theme_ids);
        let hydrated = self.hydrate(kind, &thin_ids).await;
        // A theme-list hit has that theme even when its own facets aren't known.
        let tagged: Vec<(TitleProfile, &Title)> = hydrated
            .iter()
            .filter_map(|p| {
                let theme = theme_of.get(&p.profile.imdb_id)?;
                if p.profile.themes.contains(theme) {
                    return None;
                }
                let mut profile = p.profile.clone();
                profile.themes.push(theme.clone());
                Some((profile, &p.title))
            })
            .collect();

        // Pass borrowed `&TitleProfile` and `&Title` into ranking so only the
        // `limit` winning picks are cloned.
        let candidates: Vec<(&TitleProfile, &Title)> = pages
            .iter()
            .flat_map(|page| page.iter())
            .filter(|p| p.is_rich() && p.title.kind() == kind)
            .map(|p| (&p.profile, &p.title))
            .chain(
                tagged
                    .iter()
                    .filter(|(_, t)| t.kind() == kind)
                    .map(|(p, t)| (p, *t)),
            )
            .chain(
                hydrated
                    .iter()
                    .filter(|p| p.title.kind() == kind)
                    .map(|p| (&p.profile, &p.title)),
            )
            .collect();
        tracing::debug!(
            ?kind,
            pool = candidates.len(),
            liked = taste.liked.len(),
            ?themes,
            "for_you: ranking"
        );
        rank::rank_borrowed(&taste, candidates, limit)
            .into_iter()
            .map(|(reason, title)| Recommendation {
                title: title.clone(),
                reason,
            })
            .collect()
    }

    /// "Because you watched X": titles similar to the user's most engaging
    /// recently watched title (any kind), minus everything already seen. Uses
    /// only themes already on the device (`*_from_history`): the anchor comes
    /// from the history, so Wikidata must not hear about it.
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
                        .similar_movies_from_history(&anchor.imdb_id, &HashSet::new(), limit + 12)
                        .await
                        .ok()?
                        .into_iter()
                        .map(Title::Movie)
                        .collect(),
                    ContentKind::Show => self
                        .catalog
                        .similar_shows_from_history(&anchor.imdb_id, &HashSet::new(), limit + 12)
                        .await
                        .ok()?
                        .into_iter()
                        .map(Title::Show)
                        .collect(),
                };
                let arc = Arc::new(fetched);
                cache_put(
                    &self.similar,
                    key,
                    Arc::clone(&arc),
                    LISTING_TTL,
                    MAX_CACHED_SIMILAR,
                );
                arc
            }
        };
        let titles: Vec<Title> = titles
            .iter()
            .filter(|t| !seen.contains(t.imdb_id()))
            .take(limit)
            .cloned()
            .collect();
        (!titles.is_empty()).then(|| BecauseYouWatched {
            anchor_title: anchor.title.clone(),
            anchor_imdb_id: anchor.imdb_id.clone(),
            titles,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use phoenix_core::{Images, Movie};

    fn dummy_profiled(id: &str) -> ProfiledTitle {
        ProfiledTitle {
            profile: TitleProfile {
                imdb_id: id.into(),
                title: id.into(),
                genres: vec!["Drama".into()],
                ..TitleProfile::default()
            },
            released_unix: None,
            title: Title::Movie(Movie {
                imdb_id: id.into(),
                tmdb_id: None,
                title: id.into(),
                year: Some(2020),
                synopsis: String::new(),
                runtime_minutes: None,
                rating: Some(7.5),
                certification: None,
                genres: vec!["Drama".into()],
                directors: Vec::new(),
                cast: Vec::new(),
                images: Images::default(),
                trailer: None,
                torrents: Vec::new(),
            }),
        }
    }

    #[test]
    fn profile_cache_evicts_oldest_entries_and_expired_items() {
        let mut cache: HashMap<(ContentKind, String), ProfileEntry> = HashMap::new();
        let base = Instant::now();
        // Insert MAX_CACHED_PROFILES entries with monotonic timestamps (oldest = 0).
        for i in 0..MAX_CACHED_PROFILES {
            let id = format!("tt{i:07}");
            let age = Duration::from_secs(u64::try_from(MAX_CACHED_PROFILES - i).unwrap());
            let ts = base.checked_sub(age).unwrap_or(base);
            cache.insert(
                (ContentKind::Movie, id.clone()),
                (ts, PROFILE_TTL, Some(Arc::new(dummy_profiled(&id)))),
            );
        }
        evict_profiles_if_needed(&mut cache, 10);
        assert!(cache.len() + 10 <= MAX_CACHED_PROFILES);
        // Oldest entry (tt0000000) was evicted; newest entry survived.
        assert!(!cache.contains_key(&(ContentKind::Movie, "tt0000000".into())));
        assert!(cache.contains_key(&(
            ContentKind::Movie,
            format!("tt{:07}", MAX_CACHED_PROFILES - 1)
        )));
    }
}
