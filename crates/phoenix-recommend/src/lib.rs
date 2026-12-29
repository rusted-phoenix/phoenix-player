//! Personal recommendations learned **only from the user's own activity in
//! Phoenix** (favorites, watched titles and episodes, playback progress).
//! No other users' data, no accounts, nothing leaves the device except plain
//! catalog lookups.
//!
//! - [`taste`]: turns the history into a [`TasteProfile`] (what, how much, how recently).
//! - [`rank`]: scores catalog candidates against it, explains each pick, diversifies.
//! - [`Recommender`]: gathers candidates from the catalog (the user's top genres,
//!   favourite directors/creators and actors, top franchise, popular titles, and
//!   titles that share their favourites' subjects), with an in-memory `Arc`-backed cache so recomputing after every favourite
//!   toggle is cheap.
//!
//! With TMDB, `CatalogClient::taste_titles` searches the keywords of the strongest
//! favourites; TMDB already serves those titles' details. With Cinemeta,
//! `CatalogClient::local_taste_titles` searches the Wikidata facts that come with the
//! app instead, and themes come only from what the device knows
//! (`CatalogClient::local_facts`): picks never ask Wikidata anything, so it never
//! learns the user's history.
//!
//! Weights and their rationale are documented in the module headers.

mod library;
pub mod rank;
#[cfg(test)]
mod retrieval_tests;
pub mod taste;

pub use library::LibraryProgress;
pub use rank::Reason;
use taste::HistoryWeighting;
pub use taste::{
    HistoryEntry, LikeOrigin, SignalWeights, Signals, TasteProfile, engagement,
    engagement_with_recency,
};

use phoenix_catalog::{
    CatalogClient, Clock, DiscoverSource, KnownReleases, MAX_DAY_LOOKUPS, MetadataProvider,
    ProfiledTitle, RetrievalSignals, ThemeWeights, Title, TitleProfile, franchise_stem,
};
use phoenix_core::ContentKind;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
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
/// History titles (by engagement) fetched in the foreground per refresh.
const MAX_HISTORY: usize = 40;
/// Active pins given deterministic priority slots per target kind.
const MAX_PIN_SLOTS: usize = 8;
/// Maximum disk-cache peeks for history titles when a preview opens.
const MAX_DISK_PEEKS: usize = 120;
/// Thin people/franchise search hits hydrated per request.
const MAX_HYDRATE: usize = 16;
/// Subjects that stand out in a large library searched for candidates.
const MAX_STANDING: usize = 12;
/// Soft per-stage limits. A cold history and a sparse catalog still get their
/// usual timeouts. Once a full page exists, do not wait 8 s for one actor.
const OPTIONAL_WAIT: Duration = Duration::from_millis(1500);
/// The same for titles like the viewer's favourites, the best candidates.
const TASTE_WAIT: Duration = Duration::from_millis(3500);

/// One personal pick.
#[derive(Debug, Clone, PartialEq)]
pub struct Recommendation {
    /// The recommended movie or show.
    pub title: Title,
    /// Why it was picked.
    pub reason: Reason,
}

/// One Home "Hidden gems" card: a qualified gem movie with an optional
/// truthful personal explanation (`None` for cold-start or general fallback gems).
#[derive(Debug, Clone, PartialEq)]
pub struct HiddenGem {
    /// The qualified gem movie.
    pub movie: phoenix_core::Movie,
    /// Truthful personalized reason when scored against the user's taste, or
    /// `None` for cold-start / general fallback gems.
    pub reason: Option<Reason>,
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

/// A "Because you watched" row as the catalog gave it.
struct KeptRow {
    titles: Vec<Title>,
    /// Movies: the day it was put together on and the latest release news
    /// then ([`KnownReleases::news`]), as it came without those not out yet.
    known: Option<(phoenix_core::Day, u32)>,
}

type ProfileEntry = (Instant, Duration, Option<Arc<ProfiledTitle>>);
type ProfileSlot = Arc<tokio::sync::OnceCell<ProfileEntry>>;
type ProfileMap = HashMap<(ContentKind, String), ProfileSlot>;

type CandidateCache = HashMap<ContentKind, (u64, Instant, Arc<Vec<(TitleProfile, Title)>>)>;

/// Personal recommender (cheap to share; keep one per app).
pub struct Recommender {
    catalog: Arc<CatalogClient>,
    /// Catalog generation the in-memory caches belong to; advances on provider
    /// switch or automatic TMDB fallback so stale results can never populate it.
    cached_generation: AtomicU64,
    /// Full metadata per title (history and hydrated search hits), TTL-bounded.
    profiles: Mutex<ProfileMap>,
    /// Details of every title in the user's library, filled in the background
    /// and saved, so the whole history shapes the picks.
    library: Arc<library::Library>,
    // Shared across rails. Only the first caller for a missing ID takes a permit.
    hydration: Arc<tokio::sync::Semaphore>,
    listings: Cached<Vec<ProfiledTitle>>,
    similar: Cached<KeptRow>,
    /// Most recent Top Picks IMDb IDs per kind (for soft cross-row overlap
    /// deprioritization in Hidden gems without extra network requests).
    last_picks: Mutex<HashMap<ContentKind, Vec<String>>>,
    /// Most recent ranked candidate pool per kind (for cache-only preview with
    /// exact Home parity and zero extra network requests).
    last_candidates: Mutex<CandidateCache>,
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

fn evict_profiles_if_needed(cache: &mut ProfileMap, incoming: usize) {
    cache.retain(|_, slot| {
        slot.get().map_or_else(
            || Arc::strong_count(slot) > 1,
            |(at, ttl, _)| at.elapsed() < *ttl,
        )
    });
    if cache.len().saturating_add(incoming) > MAX_CACHED_PROFILES {
        let drop_n = (MAX_CACHED_PROFILES / 4)
            .max(cache.len().saturating_add(incoming) - MAX_CACHED_PROFILES);
        let mut ages: Vec<(Instant, (ContentKind, String))> = cache
            .iter()
            .filter_map(|(k, slot)| slot.get().map(|(at, _, _)| (*at, k.clone())))
            .collect();
        ages.sort_unstable_by_key(|(at, _)| *at);
        for (_, k) in ages.into_iter().take(drop_n) {
            cache.remove(&k);
        }
    }
}

/// Select after kind adjustment. Protect recent plays and established interests
/// even when the opposite kind has many high-weight favorites or binges.
#[cfg(test)]
fn select_history(history: &[HistoryEntry], target: ContentKind, now: i64) -> Vec<&HistoryEntry> {
    select_history_with(history, target, now, &RecommendSettings::default())
}

fn select_history_with<'a>(
    history: &'a [HistoryEntry],
    target: ContentKind,
    now: i64,
    settings: &RecommendSettings,
) -> Vec<&'a HistoryEntry> {
    let mut ranked: Vec<_> = history
        .iter()
        .filter_map(|e| {
            let w = taste::target_weight_with(
                e,
                target,
                now,
                settings.weights.recency,
                settings.cross_kind,
            );
            (w.is_finite() && w.abs() >= 1e-3).then_some((e, w))
        })
        .collect();
    ranked.sort_unstable_by(|a, b| {
        b.1.abs()
            .total_cmp(&a.1.abs())
            .then_with(|| a.0.imdb_id.cmp(&b.0.imdb_id))
    });
    // Eligible active pins get deterministic slots first (up to MAX_PIN_SLOTS
    // per kind), guaranteeing a pinned title beyond 40 is hydrated and considered.
    let mut selected: HashSet<&str> = HashSet::new();
    let mut pinned_same = 0usize;
    let mut pinned_other = 0usize;
    for (e, w) in &ranked {
        if *w <= 0.0 || !settings.pinned.contains(&e.imdb_id) {
            continue;
        }
        let counter = if e.kind == target {
            &mut pinned_same
        } else {
            &mut pinned_other
        };
        if *counter < MAX_PIN_SLOTS && selected.len() < MAX_HISTORY {
            *counter += 1;
            selected.insert(e.imdb_id.as_str());
        }
    }
    let mut recent: Vec<_> = ranked
        .iter()
        .filter(|(e, w)| e.kind == target && *w > 0.0 && e.signals.positive_activity_at() > 0)
        .collect();
    recent.sort_unstable_by(|a, b| {
        b.0.signals
            .positive_activity_at()
            .cmp(&a.0.signals.positive_activity_at())
            .then_with(|| a.0.imdb_id.cmp(&b.0.imdb_id))
    });
    for (e, _) in recent.into_iter().take(8) {
        if selected.len() < MAX_HISTORY {
            selected.insert(e.imdb_id.as_str());
        }
    }
    for (e, w) in &ranked {
        if selected.len() >= 24.max(pinned_same + pinned_other) {
            break;
        }
        if e.kind == target && *w > 0.0 {
            selected.insert(e.imdb_id.as_str());
        }
    }
    let mut remaining = MAX_HISTORY.saturating_sub(selected.len());
    ranked
        .into_iter()
        .filter_map(|(e, _)| {
            if selected.contains(e.imdb_id.as_str()) {
                Some(e)
            } else if remaining > 0 {
                remaining -= 1;
                Some(e)
            } else {
                None
            }
        })
        .collect()
}

/// The user's recommendation preferences, in engine terms (the app converts
/// its saved preferences into this). The default is today's behaviour.
#[derive(Debug, Clone, PartialEq)]
pub struct RecommendSettings {
    /// Signal weights for this target kind.
    pub weights: SignalWeights,
    /// Other-kind influence multiplier (`0.0` = Off, `1.0` = Standard, `2.0` = Most).
    pub cross_kind: f32,
    /// Pinned IMDb ids (eligible positive entries receive priority in C2).
    pub pinned: HashSet<String>,
    /// Titles left out of taste entirely (still never recommended back when seen).
    pub ignored: HashSet<String>,
    /// Hide likely anime series from series recommendations and previews.
    pub hide_anime: bool,
}

impl Default for RecommendSettings {
    fn default() -> Self {
        Self {
            weights: SignalWeights::default(),
            cross_kind: 1.0,
            pinned: HashSet::new(),
            ignored: HashSet::new(),
            hide_anime: true,
        }
    }
}

impl RecommendSettings {
    /// The history entries that may shape taste.
    fn taste_history(&self, history: &[HistoryEntry]) -> Vec<HistoryEntry> {
        history
            .iter()
            .filter(|e| !self.ignored.contains(&e.imdb_id))
            .cloned()
            .collect()
    }
}

/// The taste Home ranks with: learned from the profiled part of the history,
/// adjusted by pick activity, and excluding every seen title of the whole
/// history (not just the profiled entries).
fn personal_taste(
    profiled: &[(HistoryEntry, TitleProfile)],
    history: &[HistoryEntry],
    kind: ContentKind,
    now_unix: i64,
    activity: Vec<(String, u32, u32)>,
    settings: &RecommendSettings,
) -> TasteProfile {
    let mut taste = TasteProfile::learn_weighted(
        profiled,
        kind,
        HistoryWeighting::Personal {
            now: now_unix,
            cross_kind: settings.cross_kind,
        },
        settings.weights,
        &settings.pinned,
    );
    taste.apply_pick_activity(activity);
    taste.add_seen(
        history
            .iter()
            .filter(|e| e.signals.is_seen())
            .map(|e| e.imdb_id.clone()),
    );
    taste
}

/// All eligible entries in `history` (non-zero target weight, respecting
/// recency and cross-kind), deterministically ordered by `|weight|` desc then id.
fn eligible_history<'a>(
    history: &'a [HistoryEntry],
    target: ContentKind,
    now: i64,
    settings: &RecommendSettings,
) -> Vec<&'a HistoryEntry> {
    let mut items: Vec<_> = history
        .iter()
        .filter_map(|e| {
            let w = taste::target_weight_with(
                e,
                target,
                now,
                settings.weights.recency,
                settings.cross_kind,
            );
            (w.is_finite() && w.abs() >= 1e-3).then_some((e, w))
        })
        .collect();
    items.sort_unstable_by(|a, b| {
        b.1.abs()
            .total_cmp(&a.1.abs())
            .then_with(|| a.0.imdb_id.cmp(&b.0.imdb_id))
    });
    items.into_iter().map(|(e, _)| e).collect()
}

/// Home's personal ranking without any I/O: the same learning, exclusions and
/// ranking as [`Recommender::for_you_with_activity`], using every eligible
/// history entry whose metadata is available in `profiles` (no 40-title cutoff)
/// and a caller-supplied candidate pool instead of catalog retrieval.
/// Used by the offline evaluation; returns scores for inspection.
#[allow(clippy::too_many_arguments)]
pub fn rank_offline<T>(
    history: &[HistoryEntry],
    profiles: &HashMap<String, TitleProfile>,
    kind: ContentKind,
    now_unix: i64,
    activity: Vec<(String, u32, u32)>,
    settings: &RecommendSettings,
    candidates: Vec<(TitleProfile, T)>,
    limit: usize,
) -> Vec<rank::Scored<T>> {
    let taste_history = settings.taste_history(history);
    let profiled: Vec<_> = eligible_history(&taste_history, kind, now_unix, settings)
        .into_iter()
        .filter_map(|e| Some((e.clone(), profiles.get(&e.imdb_id)?.clone())))
        .collect();
    let taste = personal_taste(&profiled, history, kind, now_unix, activity, settings);
    if taste.is_empty() {
        return Vec::new();
    }
    rank::rank(&taste, candidates, limit)
}

/// How much of the user's library contributed to a ranking.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HistoryCoverage {
    /// Non-ignored, non-hidden history titles examined.
    pub considered: usize,
    /// Titles with non-zero weight for this target kind.
    pub eligible: usize,
    /// Eligible titles with local metadata available.
    pub profiled: usize,
    /// Eligible titles whose last metadata lookup failed (cooling down).
    pub unavailable: usize,
    /// Eligible titles not yet fetched.
    pub pending: usize,
}

/// Everything one Home ranking used, frozen, so drafts of the preferences
/// can be re-ranked without any I/O (Settings → Recommendations preview).
#[derive(Debug, Clone)]
pub struct PreviewSnapshot {
    kind: ContentKind,
    generation: u64,
    now_unix: i64,
    history: Vec<HistoryEntry>,
    activity: Vec<(String, u32, u32)>,
    /// History profiles by IMDb id: the ones Home used (with their known
    /// themes) plus any other cached ones.
    profiles: HashMap<String, TitleProfile>,
    /// History ids known to be unavailable (negative-cached) at snapshot time.
    unavailable: HashSet<String>,
    candidates: Vec<(TitleProfile, Title)>,
    /// How telling each theme was when the candidates were gathered.
    theme_weights: ThemeWeights,
    /// Same for how much people watch about each theme.
    theme_fame: HashMap<String, f32>,
    /// Tells which candidates are not out yet, also on a later day.
    clock: Clock,
    /// And what the catalog has said about that, also since.
    releases: KnownReleases,
}

/// A preview ranking and how much of the history it could use.
#[derive(Debug, Clone)]
pub struct PreviewResult {
    /// Picks in Home's order.
    pub picks: Vec<Recommendation>,
    /// Eligible history titles the draft would learn from.
    pub selected: usize,
    /// Of those, how many had metadata on this device.
    pub profiled: usize,
    /// Detailed history coverage counts.
    pub coverage: HistoryCoverage,
    /// Candidates the snapshot holds.
    pub candidates: usize,
}

impl PreviewSnapshot {
    /// Empty snapshot constructor for bridge invalidation tests.
    #[doc(hidden)]
    pub fn empty_for_test(kind: ContentKind) -> Self {
        Self {
            kind,
            generation: 0,
            now_unix: 0,
            history: Vec::new(),
            activity: Vec::new(),
            profiles: HashMap::new(),
            unavailable: HashSet::new(),
            candidates: Vec::new(),
            theme_weights: ThemeWeights::default(),
            theme_fame: HashMap::new(),
            clock: Clock::default(),
            releases: KnownReleases::default(),
        }
    }

    /// Which kind of picks this snapshot is for.
    pub fn kind(&self) -> ContentKind {
        self.kind
    }

    /// Catalog provider generation this snapshot was captured under.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Re-ranks the frozen candidates for `settings`, exactly as Home would
    /// with the same inputs. No I/O, nothing recorded.
    pub fn rank(&self, settings: &RecommendSettings, limit: usize) -> PreviewResult {
        let taste_history = settings.taste_history(&self.history);
        let considered = taste_history
            .iter()
            .filter(|e| !e.signals.seen_only)
            .count();
        let eligible = eligible_history(&taste_history, self.kind, self.now_unix, settings);
        let eligible_n = eligible.len();
        let mut unavailable_n = 0usize;
        let mut profiled = Vec::new();
        for e in eligible {
            if let Some(p) = self.profiles.get(&e.imdb_id) {
                profiled.push((e.clone(), p.clone()));
            } else if self.unavailable.contains(&e.imdb_id) {
                unavailable_n += 1;
            }
        }
        let profiled_n = profiled.len();
        let pending_n = eligible_n.saturating_sub(profiled_n + unavailable_n);
        let mut taste = personal_taste(
            &profiled,
            &self.history,
            self.kind,
            self.now_unix,
            self.activity.clone(),
            settings,
        );
        taste.theme_weights.clone_from(&self.theme_weights);
        taste.theme_fame.clone_from(&self.theme_fame);
        let today = self.clock.today();
        let candidates: Vec<(&TitleProfile, &Title)> = self
            .candidates
            .iter()
            .filter(|(_, t)| {
                t.eligible_for_discovery(settings.hide_anime)
                    && !self.releases.is_upcoming(t, today)
            })
            .map(|(p, t)| (p, t))
            .collect();
        let candidates_n = candidates.len();
        let picks = if taste.is_empty() {
            Vec::new()
        } else {
            rank::rank_borrowed(&taste, candidates, limit)
                .into_iter()
                .map(|(reason, title)| Recommendation {
                    title: title.clone(),
                    reason,
                })
                .collect()
        };
        PreviewResult {
            picks,
            selected: eligible_n,
            profiled: profiled_n,
            coverage: HistoryCoverage {
                considered,
                eligible: eligible_n,
                profiled: profiled_n,
                unavailable: unavailable_n,
                pending: pending_n,
            },
            candidates: candidates_n,
        }
    }
}

/// Allocate lookups by result rank across all pages. A prolific first maker
/// cannot consume the entire budget before later actors and franchise hits.
fn search_slots(
    pages: &[Arc<Vec<ProfiledTitle>>],
    unavailable: &mut HashSet<String>,
    people: &[String],
    seen: &HashSet<String>,
    upcoming: impl Fn(&Title) -> bool,
) -> Vec<String> {
    let mut lists: Vec<_> = pages
        .iter()
        .map(|page| page.iter().filter(|p| !p.is_rich()))
        .collect();
    let mut ids = Vec::new();
    loop {
        let mut advanced = false;
        for list in &mut lists {
            for p in list.by_ref() {
                let id = &p.profile.imdb_id;
                if seen.contains(id) || unavailable.contains(id) || upcoming(&p.title) {
                    continue;
                }
                let name = p.profile.title.to_lowercase();
                if people.iter().any(|n| name.contains(n)) {
                    continue;
                }
                unavailable.insert(id.clone());
                ids.push(id.clone());
                if ids.len() == MAX_HYDRATE {
                    return ids;
                }
                advanced = true;
                break;
            }
        }
        if !advanced {
            return ids;
        }
    }
}

fn enrich(profile: &mut TitleProfile, keys: HashSet<String>) {
    profile.themes.extend(keys);
    profile.themes.sort_unstable();
    profile.themes.dedup();
}

impl Recommender {
    /// Recommender over `catalog` that keeps nothing between runs.
    pub fn new(catalog: Arc<CatalogClient>) -> Self {
        Self::build(catalog, None)
    }

    /// Recommender that saves the details of the user's library in `dir`, so
    /// they are looked up once and not after every start.
    pub fn with_library_dir(catalog: Arc<CatalogClient>, dir: PathBuf) -> Self {
        Self::build(catalog, Some(dir))
    }

    fn build(catalog: Arc<CatalogClient>, dir: Option<PathBuf>) -> Self {
        let generation = catalog.generation();
        Self {
            library: Arc::new(library::Library::new(Arc::clone(&catalog), dir)),
            catalog,
            cached_generation: AtomicU64::new(generation),
            profiles: Mutex::new(HashMap::new()),
            hydration: Arc::new(tokio::sync::Semaphore::new(12)),
            listings: Mutex::new(HashMap::new()),
            similar: Mutex::new(HashMap::new()),
            last_picks: Mutex::new(HashMap::new()),
            last_candidates: Mutex::new(HashMap::new()),
        }
    }

    /// Drops cached entries if the catalog provider generation changed (e.g.
    /// automatic TMDB 401 fallback or manual source switch) and returns the
    /// active generation.
    fn sync_generation(&self) -> u64 {
        let current = self.catalog.generation();
        let prev = self.cached_generation.swap(current, Ordering::AcqRel);
        if prev != current {
            self.clear_cache();
            self.library.clear();
        }
        current
    }

    /// Goes up whenever more of the library has been looked up: picks worked
    /// out again then learn from more titles.
    pub fn library_revision(&self) -> u64 {
        self.library.revision()
    }

    /// How far a big first lookup of the user's library is. `None` when nothing
    /// (or only a few titles) is left to look up, or while the source doesn't
    /// answer.
    pub fn library_progress(&self) -> Option<LibraryProgress> {
        self.library.progress()
    }

    /// Looks up the rest of the user's library in the background.
    fn fill_library(&self, history: &[HistoryEntry], now_unix: i64, settings: &RecommendSettings) {
        let wanted_history = settings.taste_history(history);
        // A title counts most for its own kind, so this covers both rows.
        let mut wanted: Vec<library::Key> = Vec::new();
        for kind in [ContentKind::Movie, ContentKind::Show] {
            wanted.extend(
                eligible_history(&wanted_history, kind, now_unix, settings)
                    .into_iter()
                    .filter(|e| e.kind == kind)
                    .map(|e| (kind, e.imdb_id.clone())),
            );
        }
        let keep = history
            .iter()
            .map(|e| (e.kind, e.imdb_id.clone()))
            .collect();
        self.library.fill(wanted, &keep, now_unix);
    }

    /// Clears cached title profiles, listings, and similar-title results. The
    /// saved details of the user's library stay.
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
        if let Ok(mut g) = self.last_picks.lock() {
            g.clear();
        }
        if let Ok(mut g) = self.last_candidates.lock() {
            g.clear();
        }
    }

    /// Returns the most recently ranked Top Picks IMDb IDs for `kind` (zero
    /// I/O), used by Hidden gems for deterministic soft cross-row overlap
    /// deprioritization.
    pub fn cached_top_pick_ids(&self, kind: ContentKind) -> HashSet<String> {
        let _ = self.sync_generation();
        self.last_picks
            .lock()
            .ok()
            .and_then(|g| g.get(&kind).cloned())
            .map(|ids| ids.into_iter().collect())
            .unwrap_or_default()
    }

    /// True if `(kind, id)` currently has a live negative-cache entry (failed
    /// lookup still within `NEGATIVE_TTL`).
    fn is_negatively_cached(&self, kind: ContentKind, id: &str) -> bool {
        if self.library.is_unavailable(kind, id) {
            return true;
        }
        let Ok(cache) = self.profiles.lock() else {
            return false;
        };
        cache
            .get(&(kind, id.to_owned()))
            .and_then(|slot| slot.get())
            .is_some_and(|(at, ttl, p)| at.elapsed() < *ttl && p.is_none())
    }

    /// Catalog metadata for the history titles: everything already known, plus
    /// the up to `MAX_HISTORY` strongest titles, which are fetched now if they
    /// aren't. [`Self::fill_library`] adds the others in the background.
    async fn history_profiles(
        &self,
        history: &[HistoryEntry],
        target: ContentKind,
        now_unix: i64,
        settings: &RecommendSettings,
    ) -> Vec<(HistoryEntry, TitleProfile)> {
        let _ = self.sync_generation();
        self.library.load().await;
        let all_eligible = eligible_history(history, target, now_unix, settings);
        let mut loaded: HashMap<String, TitleProfile> = HashMap::new();
        for e in &all_eligible {
            if let Some(p) = self.cached_profile(e.kind, &e.imdb_id) {
                loaded.insert(e.imdb_id.clone(), p);
            }
        }
        let fetch_list: Vec<&HistoryEntry> =
            select_history_with(history, target, now_unix, settings)
                .into_iter()
                .filter(|e| {
                    !loaded.contains_key(&e.imdb_id)
                        && !self.library.is_unavailable(e.kind, &e.imdb_id)
                })
                .collect();
        let ids_for = |kind| {
            fetch_list
                .iter()
                .filter(|e| e.kind == kind)
                .map(|e| e.imdb_id.clone())
                .collect::<Vec<_>>()
        };
        let movies = ids_for(ContentKind::Movie);
        let shows = ids_for(ContentKind::Show);
        let theme_ids: Vec<String> = all_eligible.iter().map(|e| e.imdb_id.clone()).collect();
        let (movies, shows, mut known) = tokio::join!(
            self.hydrate(ContentKind::Movie, &movies, None),
            self.hydrate(ContentKind::Show, &shows, None),
            self.catalog.local_facts(&theme_ids)
        );
        for p in movies.iter().chain(&shows) {
            self.library.remember(p.title.kind(), &p.profile, now_unix);
            loaded.insert(p.profile.imdb_id.clone(), p.profile.clone());
        }
        all_eligible
            .into_iter()
            .filter_map(|e| {
                let mut profile = loaded.remove(&e.imdb_id)?;
                if let Some(facts) = known.remove(&e.imdb_id) {
                    enrich(&mut profile, facts.themes);
                }
                Some((e.clone(), profile))
            })
            .collect()
    }

    /// Full metadata for `ids` of `kind`, fetching only what isn't cached (or
    /// expired). With `wait`, whatever is there by then.
    async fn hydrate(
        &self,
        kind: ContentKind,
        ids: &[String],
        wait: Option<Duration>,
    ) -> Vec<Arc<ProfiledTitle>> {
        if ids.is_empty() {
            return Vec::new();
        }
        let generation = self.sync_generation();
        let deadline = wait.map(|wait| tokio::time::Instant::now() + wait);
        let slots: Vec<_> = {
            let Ok(mut cache) = self.profiles.lock() else {
                return Vec::new();
            };
            ids.iter()
                .map(|id| {
                    let key = (kind, id.clone());
                    if let Some(slot) = cache.get(&key)
                        && slot.get().is_none_or(|(at, ttl, _)| at.elapsed() < *ttl)
                    {
                        return Arc::clone(slot);
                    }
                    if cache.len() >= MAX_CACHED_PROFILES {
                        evict_profiles_if_needed(&mut cache, 1);
                    }
                    let slot = ProfileSlot::default();
                    if cache.len() < MAX_CACHED_PROFILES {
                        cache.insert(key, Arc::clone(&slot));
                    }
                    slot
                })
                .collect()
        };
        let mut tasks = tokio::task::JoinSet::new();
        for (id, slot) in ids.iter().zip(&slots) {
            if slot.get().is_some() {
                continue;
            }
            let (id, slot, catalog, permits) = (
                id.clone(),
                slot.clone(),
                self.catalog.clone(),
                self.hydration.clone(),
            );
            tasks.spawn(async move {
                // A cancelled initializer leaves an empty slot for another waiter.
                // Clearing the map detaches outstanding requests from future lookups.
                slot.get_or_init(|| async {
                    let _permit = permits.acquire().await.ok();
                    let result = catalog.profiled_title(kind, &id).await;
                    let ttl = match &result {
                        Ok(_) => PROFILE_TTL,
                        // The network may be back in a moment.
                        Err(e) if e.is_no_answer() => Duration::ZERO,
                        Err(_) => NEGATIVE_TTL,
                    };
                    (Instant::now(), ttl, result.ok().map(Arc::new))
                })
                .await;
            });
        }
        let wait = async { while tasks.join_next().await.is_some() {} };
        if let Some(end) = deadline {
            let _ = tokio::time::timeout_at(end, wait).await;
        } else {
            wait.await;
        }
        if self.catalog.generation() != generation {
            self.sync_generation();
            return Vec::new();
        }
        slots
            .iter()
            .filter_map(|slot| slot.get()?.2.clone())
            .collect()
    }

    /// Fetches deduplicated listings in parallel, preserving `sources` order
    /// (so thin-hit selection is deterministic across cold and cached runs) and
    /// returning cheap `Arc` slices from cache without deep-cloning.
    async fn listings(
        &self,
        kind: ContentKind,
        sources: Vec<DiscoverSource>,
        seen: &HashSet<String>,
        limit: usize,
        hide_anime: bool,
    ) -> Vec<Arc<Vec<ProfiledTitle>>> {
        let generation = self.sync_generation();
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
            let key = format!("{generation}:{kind:?}:{src:?}");
            if let Some(hit) = cache_get(&self.listings, &key) {
                out[idx] = Some(hit);
                continue;
            }
            let catalog = Arc::clone(&self.catalog);
            set.spawn(async move {
                let unanswered = catalog.unanswered();
                let items = catalog.discover(kind, &src).await;
                let failed = items.is_empty() && catalog.unanswered() != unanswered;
                (idx, key, Arc::new(items), failed)
            });
        }
        // Count distinct usable results once when the deadline fires. If a
        // sparse pool still needs more data, keep waiting with normal timeouts.
        let deadline = tokio::time::Instant::now() + OPTIONAL_WAIT;
        let mut checked = false;
        let today = self.catalog.clock().today();
        let releases = self.catalog.releases();
        loop {
            let joined = if checked {
                set.join_next().await
            } else {
                match tokio::time::timeout_at(deadline, set.join_next()).await {
                    Ok(item) => item,
                    Err(_) => {
                        checked = true;
                        let usable: HashSet<_> = out
                            .iter()
                            .flatten()
                            .flat_map(|page| page.iter())
                            .filter(|p| {
                                p.is_rich()
                                    && p.title.eligible_for_discovery(hide_anime)
                                    && !releases.is_upcoming(&p.title, today)
                                    && !seen.contains(&p.profile.imdb_id)
                                    && p.profile.rating.is_none_or(|r| r >= 5.0)
                            })
                            .map(|p| &p.profile.imdb_id)
                            .collect();
                        if usable.len() >= limit.saturating_mul(2) {
                            break;
                        }
                        continue;
                    }
                }
            };
            let Some(joined) = joined else {
                break;
            };
            if let Ok((idx, key, items, failed)) = joined {
                // Never publish a late completion from an older provider generation.
                if self.catalog.generation() != generation {
                    self.sync_generation();
                    continue;
                }
                let ttl = if failed {
                    Duration::ZERO
                } else if items.is_empty() {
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

    /// Local-only personalization for Details. Never fetch history because
    /// someone opened a title. Cold caches fall back to content matching.
    pub fn similar_preferences(
        &self,
        history: &[HistoryEntry],
        kind: ContentKind,
        now: i64,
    ) -> phoenix_catalog::SimilarPreferences {
        self.similar_preferences_with_settings(history, kind, now, &RecommendSettings::default())
    }

    /// Light tie-breaks from same-kind cached history, regardless of when
    /// it was watched. Pins and ignores still apply.
    pub fn similar_preferences_with_settings(
        &self,
        history: &[HistoryEntry],
        kind: ContentKind,
        _now: i64,
        settings: &RecommendSettings,
    ) -> phoenix_catalog::SimilarPreferences {
        let taste = self.local_taste(history, kind, HistoryWeighting::Similar, settings);
        let w = settings.weights;
        // Four people or six subjects cover little of a large library.
        // Broaden only the local lookup at More and Most.
        let breadth = |weight: f32| {
            if weight >= 2.0 {
                4
            } else if weight > 1.0 {
                2
            } else {
                1
            }
        };
        phoenix_catalog::SimilarPreferences {
            genres: if w.genres > 0.0 {
                taste.top_genres(3).into_iter().collect()
            } else {
                HashSet::new()
            },
            themes: if w.themes > 0.0 {
                taste
                    .top_themes(6 * breadth(w.themes))
                    .into_iter()
                    .collect()
            } else {
                HashSet::new()
            },
            makers: if w.makers > 0.0 {
                TasteProfile::top_people(&taste.makers, 4 * breadth(w.makers), 1.5)
                    .into_iter()
                    .collect()
            } else {
                HashSet::new()
            },
            cast: if w.cast > 0.0 {
                TasteProfile::top_people(&taste.cast, 4 * breadth(w.cast), 1.5)
                    .into_iter()
                    .collect()
            } else {
                HashSet::new()
            },
            genre_weight: w.genres,
            theme_weight: w.themes,
            maker_weight: w.makers,
            cast_weight: w.cast,
            quality_bar: taste.quality_bar,
            rating_emphasis: (w.rating - 1.0).clamp(0.0, 1.0),
            hide_anime: settings.hide_anime,
        }
    }

    /// The themes this history is most about, strongest first: curated keys and
    /// single keywords. Asks nobody, so it knows only what the device has
    /// looked up by now. Empty when themes are turned off.
    pub fn local_themes(
        &self,
        history: &[HistoryEntry],
        kind: ContentKind,
        now: i64,
        settings: &RecommendSettings,
    ) -> Vec<String> {
        if settings.weights.themes <= 0.0 {
            return Vec::new();
        }
        self.local_taste(
            history,
            kind,
            HistoryWeighting::Personal {
                now,
                cross_kind: settings.cross_kind,
            },
            settings,
        )
        .top_themes(usize::MAX)
    }

    /// The taste in `history`, from the profiles this device has.
    fn local_taste(
        &self,
        history: &[HistoryEntry],
        kind: ContentKind,
        weighting: HistoryWeighting,
        settings: &RecommendSettings,
    ) -> TasteProfile {
        let _ = self.sync_generation();
        let filtered: Vec<HistoryEntry> = history
            .iter()
            .filter(|e| e.kind == kind || matches!(weighting, HistoryWeighting::Personal { .. }))
            .filter(|e| !e.signals.seen_only && !settings.ignored.contains(&e.imdb_id))
            .cloned()
            .collect();
        let mut profiles: Vec<(HistoryEntry, TitleProfile)> = Vec::new();
        let mut seen = HashSet::new();
        {
            let cache_guard = self.profiles.lock().ok();
            for e in &filtered {
                if !seen.insert((e.kind, e.imdb_id.clone())) {
                    continue;
                }
                let from_mem = cache_guard.as_ref().and_then(|cache| {
                    let (at, ttl, p) = cache.get(&(e.kind, e.imdb_id.clone()))?.get()?;
                    if at.elapsed() >= *ttl {
                        return None;
                    }
                    Some(p.as_ref()?.profile.clone())
                });
                let prof =
                    from_mem.or_else(|| self.library.get(e.kind, &e.imdb_id).map(|p| (*p).clone()));
                if let Some(p) = prof {
                    profiles.push((e.clone(), p));
                }
            }
        }
        TasteProfile::learn_weighted(
            &profiles,
            kind,
            weighting,
            settings.weights,
            &settings.pinned,
        )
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
        self.for_you_with_activity(kind, history, now_unix, limit, Vec::new())
            .await
    }

    /// Personal picks with optional per-title impression and open day counts.
    pub async fn for_you_with_activity(
        &self,
        kind: ContentKind,
        history: &[HistoryEntry],
        now_unix: i64,
        limit: usize,
        activity: Vec<(String, u32, u32)>,
    ) -> Vec<Recommendation> {
        self.for_you_with_settings(
            kind,
            history,
            now_unix,
            limit,
            activity,
            &RecommendSettings::default(),
        )
        .await
    }

    /// Personal picks shaped by the user's recommendation `settings`.
    pub async fn for_you_with_settings(
        &self,
        kind: ContentKind,
        history: &[HistoryEntry],
        now_unix: i64,
        limit: usize,
        activity: Vec<(String, u32, u32)>,
        settings: &RecommendSettings,
    ) -> Vec<Recommendation> {
        let (picks, _) = self
            .for_you_inner(kind, history, now_unix, limit, activity, settings, false)
            .await;
        self.fill_library(history, now_unix, settings);
        picks
    }

    /// Builds a frozen preview strictly from already-cached listings and
    /// locally cached profiles (**zero network requests**). When Home has
    /// already refreshed `kind`, reuses the exact cached candidate pool for
    /// 100% Home parity; on a cold cache returns an empty candidate list with
    /// honest coverage counts so the UI can offer an explicit Refresh action.
    pub async fn preview_snapshot_cached(
        &self,
        kind: ContentKind,
        history: &[HistoryEntry],
        now_unix: i64,
        limit: usize,
        activity: Vec<(String, u32, u32)>,
        settings: &RecommendSettings,
    ) -> (Vec<Recommendation>, PreviewSnapshot) {
        let generation = self.sync_generation();
        self.library.load().await;
        let mut profiles: HashMap<String, TitleProfile> = HashMap::new();
        let mut unavailable: HashSet<String> = HashSet::new();
        let mut disk_peeks = 0usize;
        for e in history {
            if profiles.contains_key(&e.imdb_id) || unavailable.contains(&e.imdb_id) {
                continue;
            }
            if let Some(p) = self.cached_profile(e.kind, &e.imdb_id) {
                profiles.insert(e.imdb_id.clone(), p);
            } else if self.is_negatively_cached(e.kind, &e.imdb_id) {
                unavailable.insert(e.imdb_id.clone());
            } else if disk_peeks < MAX_DISK_PEEKS {
                disk_peeks += 1;
                if let Some(pt) = self.catalog.cached_profiled_title(e.kind, &e.imdb_id).await {
                    self.library.remember(e.kind, &pt.profile, now_unix);
                    profiles.insert(e.imdb_id.clone(), pt.profile);
                }
            }
        }
        let mut candidates: Vec<(TitleProfile, Title)> = self
            .last_candidates
            .lock()
            .ok()
            .and_then(|g| {
                g.get(&kind)
                    .filter(|(gen_id, at, _)| *gen_id == generation && at.elapsed() < LISTING_TTL)
                    .map(|(_, _, c)| (**c).clone())
            })
            .unwrap_or_else(|| {
                // Fall back to any non-expired cached listings for `kind` at
                // this generation (still strictly zero network I/O).
                let prefix = format!("{generation}:{kind:?}:");
                let mut seen: HashSet<String> = HashSet::new();
                let mut out: Vec<(TitleProfile, Title)> = Vec::new();
                if let Ok(g) = self.listings.lock() {
                    let mut keys: Vec<&String> = g
                        .iter()
                        .filter(|(k, (at, ttl, _))| k.starts_with(&prefix) && at.elapsed() < *ttl)
                        .map(|(k, _)| k)
                        .collect();
                    keys.sort_unstable();
                    for k in keys {
                        if let Some((_, _, list)) = g.get(k) {
                            for pt in list.iter() {
                                if pt.is_rich()
                                    && pt.title.kind() == kind
                                    && seen.insert(pt.profile.imdb_id.clone())
                                {
                                    out.push((pt.profile.clone(), pt.title.clone()));
                                }
                            }
                        }
                    }
                }
                out
            });
        self.attach_local_themes(
            profiles
                .values_mut()
                .chain(candidates.iter_mut().map(|(p, _)| p))
                .collect(),
        )
        .await;
        let theme_weights = self.catalog.theme_weights(
            kind,
            profiles
                .values()
                .chain(candidates.iter().map(|(p, _)| p))
                .flat_map(|p| &p.themes),
        );
        let theme_fame = self
            .catalog
            .theme_fame(kind, profiles.values().flat_map(|p| &p.themes));
        let snapshot = PreviewSnapshot {
            kind,
            generation,
            now_unix,
            history: history.to_vec(),
            activity,
            profiles,
            unavailable,
            candidates,
            theme_weights,
            theme_fame,
            clock: self.catalog.clock().clone(),
            releases: self.catalog.releases(),
        };
        let ranked = snapshot.rank(settings, limit);
        (ranked.picks, snapshot)
    }

    /// Works out Home's picks once (an ordinary refresh: cached lists and
    /// profiles are reused, so a warm Home costs no requests) and keeps
    /// everything they were ranked from, so drafts of the preferences can be
    /// re-ranked against the same candidates without any I/O.
    pub async fn preview_snapshot(
        &self,
        kind: ContentKind,
        history: &[HistoryEntry],
        now_unix: i64,
        limit: usize,
        activity: Vec<(String, u32, u32)>,
        settings: &RecommendSettings,
    ) -> (Vec<Recommendation>, PreviewSnapshot) {
        let (picks, snapshot) = self
            .for_you_inner(kind, history, now_unix, limit, activity, settings, true)
            .await;
        self.fill_library(history, now_unix, settings);
        let generation = self.sync_generation();
        let mut snapshot = snapshot.unwrap_or_else(|| PreviewSnapshot {
            kind,
            generation,
            now_unix,
            history: history.to_vec(),
            activity: Vec::new(),
            profiles: HashMap::new(),
            unavailable: HashSet::new(),
            candidates: Vec::new(),
            theme_weights: ThemeWeights::default(),
            theme_fame: HashMap::new(),
            clock: self.catalog.clock().clone(),
            releases: self.catalog.releases(),
        });
        // Profiles of every other history title this device has cached, so a
        // draft that stops ignoring a title can still use it (never fetched).
        for e in history {
            if !snapshot.profiles.contains_key(&e.imdb_id) {
                if let Some(p) = self.cached_profile(e.kind, &e.imdb_id) {
                    snapshot.profiles.insert(e.imdb_id.clone(), p);
                } else if self.is_negatively_cached(e.kind, &e.imdb_id) {
                    snapshot.unavailable.insert(e.imdb_id.clone());
                }
            }
        }
        self.attach_local_themes(snapshot.profiles.values_mut().collect())
            .await;
        (picks, snapshot)
    }

    /// Adds the themes this device already knows, as Home does when it ranks,
    /// so a preview learns from the same metadata. Themes can arrive after Home
    /// ranked. Uses only the local theme store, and is safe to repeat.
    async fn attach_local_themes(&self, profiles: Vec<&mut TitleProfile>) {
        let ids: Vec<String> = profiles.iter().map(|p| p.imdb_id.clone()).collect();
        let known = self.catalog.local_facts(&ids).await;
        for p in profiles {
            if let Some(facts) = known.get(&p.imdb_id) {
                enrich(p, facts.themes.clone());
            }
        }
    }

    /// A still-valid cached profile (from the full cache or compact long-tail
    /// store), without any I/O.
    fn cached_profile(&self, kind: ContentKind, id: &str) -> Option<TitleProfile> {
        let _ = self.sync_generation();
        if let Ok(cache) = self.profiles.lock()
            && let Some((at, ttl, p)) = cache.get(&(kind, id.to_owned())).and_then(|s| s.get())
            && at.elapsed() < *ttl
            && let Some(profiled) = p.as_ref()
        {
            return Some(profiled.profile.clone());
        }
        self.library.get(kind, id).map(|p| (*p).clone())
    }

    #[allow(clippy::too_many_arguments)]
    async fn for_you_inner(
        &self,
        kind: ContentKind,
        history: &[HistoryEntry],
        now_unix: i64,
        limit: usize,
        activity: Vec<(String, u32, u32)>,
        settings: &RecommendSettings,
        capture: bool,
    ) -> (Vec<Recommendation>, Option<PreviewSnapshot>) {
        let generation = self.sync_generation();
        let taste_history = settings.taste_history(history);
        let profiled = self
            .history_profiles(&taste_history, kind, now_unix, settings)
            .await;
        let captured_activity = if capture {
            activity.clone()
        } else {
            Vec::new()
        };
        let mut taste = personal_taste(&profiled, history, kind, now_unix, activity, settings);
        if taste.is_empty() {
            let snapshot = capture.then(|| PreviewSnapshot {
                kind,
                generation,
                now_unix,
                history: history.to_vec(),
                activity: captured_activity,
                profiles: profiled
                    .iter()
                    .map(|(e, p)| (e.imdb_id.clone(), p.clone()))
                    .collect(),
                unavailable: HashSet::new(),
                candidates: Vec::new(),
                theme_weights: ThemeWeights::default(),
                theme_fame: HashMap::new(),
                clock: self.catalog.clock().clone(),
                releases: self.catalog.releases(),
            });
            return (Vec::new(), snapshot);
        }

        // Candidate pool: popular titles, plus only enabled signals' retrieval
        // paths (top genres when genres > 0, makers when makers > 0, cast when
        // cast > 0, cached themes when themes > 0, plus top anchor franchise).
        let mut sources = vec![DiscoverSource::Popular {
            genre: None,
            page: 1,
        }];
        if settings.weights.genres > 0.0 {
            // With TMDB, looking up titles about the viewer's subjects finds
            // far better ones than going deeper into what is popular.
            let deeper = match self.catalog.provider() {
                MetadataProvider::Tmdb if settings.weights.themes > 0.0 => 0,
                _ => 2,
            };
            for (i, g) in taste.discovery_genres(4).into_iter().enumerate() {
                sources.push(DiscoverSource::Popular {
                    genre: Some(g.clone()),
                    page: 1,
                });
                if i < deeper {
                    sources.push(DiscoverSource::Popular {
                        genre: Some(g),
                        page: 2,
                    });
                }
            }
        }
        let maker_keys = if settings.weights.makers > 0.0 {
            let mut k = taste.discovery_makers(2, 0.8);
            if k.is_empty() {
                k = TasteProfile::top_people(&taste.makers, 1, 0.45);
            }
            k
        } else {
            Vec::new()
        };
        let cast_keys = if settings.weights.cast > 0.0 {
            let mut k = TasteProfile::top_people(&taste.cast, 2, 1.0);
            if k.is_empty() {
                k = TasteProfile::top_people(&taste.cast, 2, 0.45);
            }
            k
        } else {
            Vec::new()
        };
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
        let favourites: Vec<(ContentKind, String)> = if settings.weights.themes > 0.0 {
            taste
                .search_order()
                .into_iter()
                .map(|l| (l.kind, l.profile.imdb_id.clone()))
                .collect()
        } else {
            Vec::new()
        };
        taste.theme_weights = self.catalog.theme_weights(kind, taste.theme_titles.keys());
        taste.theme_fame = self.catalog.theme_fame(kind, taste.theme_titles.keys());
        let subjects: Vec<(String, f32)> = if settings.weights.themes > 0.0 {
            let standing = taste.standing_themes().into_iter();
            standing
                .take(MAX_STANDING)
                .map(|(k, w)| (k.clone(), w))
                .collect()
        } else {
            Vec::new()
        };
        let signals = RetrievalSignals {
            genres: settings.weights.genres > 0.0,
            era: settings.weights.era > 0.0,
            rating: settings.weights.rating > 0.0,
        };
        let (pages, subject_hits, local_hits) = tokio::join!(
            self.listings(kind, sources, &taste.seen, limit, settings.hide_anime),
            self.catalog
                .taste_titles(kind, &favourites, &subjects, &taste.seen, signals),
            async {
                let liked: Vec<String> = favourites.iter().map(|(_, id)| id.clone()).collect();
                let catalog = &self.catalog;
                let ids = catalog.local_taste_titles(kind, &liked, &taste.seen);
                self.hydrate(kind, &ids.await, Some(TASTE_WAIT)).await
            }
        );

        let today = self.catalog.clock().today();
        let releases = self.catalog.releases();
        let upcoming = |title: &Title| releases.is_upcoming(title, today);
        // People/title searches return thin hits: hydrate up to MAX_HYDRATE.
        let mut unavailable = HashSet::new();
        let mut unique: Vec<_> = pages
            .iter()
            .flat_map(|p| p.iter())
            .chain(&subject_hits)
            .chain(local_hits.iter().map(Arc::as_ref))
            .filter(|p| {
                p.is_rich()
                    && p.title.kind() == kind
                    && !taste.seen.contains(&p.profile.imdb_id)
                    && unavailable.insert(p.profile.imdb_id.clone())
            })
            .collect();
        let people_lower: Vec<_> = people.iter().map(|s| s.to_lowercase()).collect();
        let mut thin_ids = search_slots(
            &pages,
            &mut unavailable,
            &people_lower,
            &taste.seen,
            upcoming,
        );
        // Warmed TMDB `/recommendations` pages for eligible non-ignored anchors
        // (strictly cache-only: zero network requests in cold/Legacy/ignored).
        const MAX_WARM_REC_HYDRATE: usize = 8;
        let mut warm_rec_added = 0usize;
        for anchor in taste.liked.iter().take(6) {
            if warm_rec_added >= MAX_WARM_REC_HYDRATE {
                break;
            }
            for id in self
                .catalog
                .cached_tmdb_recommendations(kind, &anchor.profile.imdb_id)
                .await
            {
                if warm_rec_added >= MAX_WARM_REC_HYDRATE {
                    break;
                }
                if !taste.seen.contains(&id) && unavailable.insert(id.clone()) {
                    thin_ids.push(id);
                    warm_rec_added += 1;
                }
            }
        }
        let ids: Vec<_> = unique
            .iter()
            .map(|p| p.profile.imdb_id.clone())
            .chain(thin_ids.iter().cloned())
            .collect();
        let enough = unique
            .iter()
            .filter(|p| p.title.eligible_for_discovery(settings.hide_anime) && !upcoming(&p.title))
            .filter(|p| p.profile.rating.is_none_or(|r| r >= 5.0))
            .take(limit.saturating_mul(2))
            .count()
            >= limit.saturating_mul(2);
        let (hydrated, mut known) = tokio::join!(
            self.hydrate(kind, &thin_ids, enough.then_some(OPTIONAL_WAIT)),
            self.catalog.local_facts(&ids)
        );
        unique.extend(
            hydrated
                .iter()
                .filter(|p| p.title.kind() == kind)
                .map(Arc::as_ref),
        );
        // Movies that come out on another day than they say themselves.
        let mut dated: HashMap<String, Title> = unique
            .iter()
            .filter_map(|p| Some((p.profile.imdb_id.clone(), releases.settled(&p.title)?)))
            .collect();
        // Only clone profiles that gain something. Never clone payloads here.
        let mut enriched = Vec::new();
        let mut plain = Vec::new();
        for p in unique {
            if let Some(facts) = known.remove(&p.profile.imdb_id) {
                let mut profile = p.profile.clone();
                enrich(&mut profile, facts.themes);
                profile.popularity = Some(facts.popularity);
                enriched.push((profile, &p.title));
            } else {
                plain.push((&p.profile, &p.title));
            }
        }
        let candidates: Vec<_> = plain
            .into_iter()
            .chain(enriched.iter().map(|(p, t)| (p, *t)))
            .collect();
        taste.theme_weights = self.catalog.theme_weights(
            kind,
            profiled
                .iter()
                .map(|(_, p)| p)
                .chain(candidates.iter().map(|(p, _)| *p))
                .flat_map(|p| &p.themes),
        );
        tracing::debug!(
            ?kind,
            pool = candidates.len(),
            liked = taste.liked.len(),
            "for_you: ranking"
        );
        let picks = self
            .pick_released(
                kind,
                &taste,
                &candidates,
                &mut dated,
                limit,
                settings.hide_anime,
            )
            .await;
        let title_of = |p: &TitleProfile, t: &Title| dated.get(&p.imdb_id).unwrap_or(t).clone();
        // A movie that isn't out stays: it joins in on its release day.
        let snapshot_candidates: Vec<(TitleProfile, Title)> = candidates
            .iter()
            .map(|(p, t)| ((*p).clone(), title_of(p, t)))
            .collect();
        if self.catalog.generation() == generation
            && let Ok(mut lc) = self.last_candidates.lock()
        {
            lc.insert(
                kind,
                (
                    generation,
                    Instant::now(),
                    Arc::new(snapshot_candidates.clone()),
                ),
            );
        }
        let snapshot = capture.then(|| PreviewSnapshot {
            kind,
            generation,
            now_unix,
            history: history.to_vec(),
            activity: captured_activity,
            profiles: profiled
                .iter()
                .map(|(e, p)| (e.imdb_id.clone(), p.clone()))
                .collect(),
            unavailable: HashSet::new(),
            candidates: snapshot_candidates,
            theme_weights: taste.theme_weights.clone(),
            theme_fame: taste.theme_fame.clone(),
            clock: self.catalog.clock().clone(),
            releases: self.catalog.releases(),
        });
        if !capture && let Ok(mut lp) = self.last_picks.lock() {
            lp.insert(
                kind,
                picks.iter().map(|r| r.title.imdb_id().to_owned()).collect(),
            );
        }
        (picks, snapshot)
    }

    /// The best `limit` of `candidates` that are out, each by its title in
    /// `dated` if it has one there. Picks that a list named without their day
    /// could still be ahead: their details are asked, and the next ones take
    /// the place of a movie that isn't out.
    async fn pick_released(
        &self,
        kind: ContentKind,
        taste: &TasteProfile,
        candidates: &[(&TitleProfile, &Title)],
        dated: &mut HashMap<String, Title>,
        limit: usize,
        hide_anime: bool,
    ) -> Vec<Recommendation> {
        let today = self.catalog.clock().today();
        let releases = self.catalog.releases();
        let end = Instant::now() + OPTIONAL_WAIT;
        let mut tried: HashSet<String> = HashSet::new();
        loop {
            let out: Vec<(&TitleProfile, &Title)> = candidates
                .iter()
                .map(|(p, title)| (*p, dated.get(&p.imdb_id).unwrap_or(*title)))
                .filter(|(_, title)| {
                    title.eligible_for_discovery(hide_anime) && !releases.is_upcoming(title, today)
                })
                .collect();
            let ranked = rank::rank_borrowed(taste, out, limit);
            let open: Vec<String> = ranked
                .iter()
                .filter(|(_, title)| self.catalog.day_is_open(title, today))
                .map(|(_, title)| title.imdb_id().to_owned())
                .filter(|id| !tried.contains(id))
                .take(MAX_DAY_LOOKUPS.saturating_sub(tried.len()))
                .collect();
            if open.is_empty() {
                return ranked
                    .into_iter()
                    .map(|(reason, title)| Recommendation {
                        title: title.clone(),
                        reason,
                    })
                    .collect();
            }
            tried.extend(open.iter().cloned());
            let wait = end.saturating_duration_since(Instant::now());
            for found in self.hydrate(kind, &open, Some(wait)).await {
                dated.insert(found.profile.imdb_id.clone(), found.title.clone());
            }
        }
    }

    /// Pure Hidden gems ordering: ranks qualified gem candidates against
    /// `taste` when available (preserving general TMDB order on cold start),
    /// backfills deterministically from remaining qualified gems, and softly
    /// moves titles already in `soft_avoid` (e.g. Top Picks) behind
    /// non-overlapping qualified gems without unrelated padding.
    ///
    /// Personalized ranked gems carry their truthful [`Reason`]; cold-start and
    /// generic fallback gems carry `reason: None` so the UI never fabricates a
    /// personal explanation.
    pub fn rank_hidden_gems(
        taste: &TasteProfile,
        candidates: Vec<(TitleProfile, phoenix_core::Movie)>,
        limit: usize,
        soft_avoid: &HashSet<String>,
    ) -> Vec<HiddenGem> {
        if limit == 0 || candidates.is_empty() {
            return Vec::new();
        }
        let ordered: Vec<HiddenGem> = if taste.is_empty() {
            candidates
                .into_iter()
                .map(|(_, movie)| HiddenGem {
                    movie,
                    reason: None,
                })
                .collect()
        } else {
            let mut by_id: HashMap<String, phoenix_core::Movie> = HashMap::new();
            let mut order_ids: Vec<String> = Vec::with_capacity(candidates.len());
            let mut pairs: Vec<(TitleProfile, String)> = Vec::with_capacity(candidates.len());
            for (p, m) in candidates {
                let id = p.imdb_id.clone();
                if by_id.contains_key(&id) {
                    continue;
                }
                order_ids.push(id.clone());
                by_id.insert(id.clone(), m);
                pairs.push((p, id));
            }
            let ranked = rank::rank(taste, pairs, order_ids.len());
            let mut out = Vec::with_capacity(order_ids.len());
            for s in ranked {
                if let Some(movie) = by_id.remove(&s.item) {
                    out.push(HiddenGem {
                        movie,
                        reason: Some(s.reason),
                    });
                }
            }
            // Backfill remaining qualified gems deterministically with `reason: None`
            // so strict weights never leave an otherwise valid gem page empty and
            // never invent a personalized reason for general fallbacks.
            for id in order_ids {
                if let Some(movie) = by_id.remove(&id) {
                    out.push(HiddenGem {
                        movie,
                        reason: None,
                    });
                }
            }
            out
        };
        // Soft cross-row overlap deprioritization: keep non-overlapping gems
        // ahead of titles already shown in Top Picks, then backfill if needed.
        if soft_avoid.is_empty() {
            return ordered.into_iter().take(limit).collect();
        }
        let mut fresh = Vec::with_capacity(ordered.len());
        let mut overlap = Vec::new();
        for g in ordered {
            if soft_avoid.contains(&g.movie.imdb_id) {
                overlap.push(g);
            } else {
                fresh.push(g);
            }
        }
        fresh.into_iter().chain(overlap).take(limit).collect()
    }

    /// Home "Hidden gems" (TMDB only; empty with zero requests in Legacy):
    /// reuses shared history & saved preferences, rotates over up to 14 full
    /// pages, ranks with the shared scorer, and softly avoids `soft_avoid`.
    pub async fn hidden_gems(
        &self,
        history: &[HistoryEntry],
        now_unix: i64,
        limit: usize,
        settings: &RecommendSettings,
        soft_avoid: &HashSet<String>,
    ) -> Vec<HiddenGem> {
        if limit == 0 {
            return Vec::new();
        }
        let taste_history = settings.taste_history(history);
        let profiled = self
            .history_profiles(&taste_history, ContentKind::Movie, now_unix, settings)
            .await;
        let mut taste = personal_taste(
            &profiled,
            history,
            ContentKind::Movie,
            now_unix,
            Vec::new(),
            settings,
        );
        let top_genres = if settings.weights.genres > 0.0 && !taste.is_empty() {
            taste.top_genres(3)
        } else {
            Vec::new()
        };
        let exclude: HashSet<String> = history
            .iter()
            .filter(|e| e.signals.is_seen())
            .map(|e| e.imdb_id.clone())
            .collect();
        let mut candidates = self
            .catalog
            .hidden_gem_candidates(&top_genres, &exclude, now_unix, limit)
            .await;
        let today = self.catalog.clock().today();
        let releases = self.catalog.releases();
        candidates.retain(|(_, movie)| !releases.is_ahead(movie, today));
        taste.theme_weights = self.catalog.theme_weights(
            ContentKind::Movie,
            profiled
                .iter()
                .map(|(_, p)| p)
                .chain(candidates.iter().map(|(p, _)| p))
                .flat_map(|p| &p.themes),
        );
        Self::rank_hidden_gems(&taste, candidates, limit, soft_avoid)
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
        self.because_you_watched_with_settings(history, now_unix, limit, false)
            .await
    }

    /// [`Self::because_you_watched`] honoring `hide_anime` for series anchors
    /// before truncation while keeping movie anchors untouched and preserving
    /// cache separation across toggles.
    pub async fn because_you_watched_with_settings(
        &self,
        history: &[HistoryEntry],
        now_unix: i64,
        limit: usize,
        hide_anime: bool,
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
        let generation = self.sync_generation();
        let hide_shows = anchor.kind == ContentKind::Show && hide_anime;
        let key = format!(
            "{generation}:{:?}:{}:{hide_shows}",
            anchor.kind, anchor.imdb_id
        );
        // It came without the movies that weren't out by what was known then.
        let today = self.catalog.clock().today();
        let releases = self.catalog.releases();
        let known = (anchor.kind == ContentKind::Movie).then(|| (today, releases.news()));
        let kept = cache_get(&self.similar, &key).filter(|row| row.known == known);
        let row = match kept {
            Some(hit) => hit,
            None => {
                let titles: Vec<Title> = match anchor.kind {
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
                        .similar_shows_from_history_for(
                            &anchor.imdb_id,
                            &HashSet::new(),
                            limit + 12,
                            hide_shows,
                        )
                        .await
                        .ok()?
                        .into_iter()
                        .map(Title::Show)
                        .collect(),
                };
                let arc = Arc::new(KeptRow { titles, known });
                if self.catalog.generation() == generation {
                    cache_put(
                        &self.similar,
                        key,
                        Arc::clone(&arc),
                        LISTING_TTL,
                        MAX_CACHED_SIMILAR,
                    );
                }
                arc
            }
        };
        let titles: Vec<Title> = row
            .titles
            .iter()
            .filter(|t| {
                !seen.contains(t.imdb_id())
                    && t.eligible_for_discovery(hide_shows)
                    && !releases.is_upcoming(t, today)
            })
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
    use phoenix_core::{Day, Images, Movie};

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
                release: phoenix_core::Release::default(),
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

    #[tokio::test]
    async fn overlapping_requests_share_work_and_cached_hits_bypass_slow_metadata() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::time::timeout;
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = CatalogClient::new().unwrap();
        client
            .configure(Some(&format!("http://{}", server.local_addr().unwrap())))
            .unwrap();
        let rec = Arc::new(Recommender::new(Arc::new(client)));
        let kind = ContentKind::Movie;
        let warm = "tt0000001";
        rec.profiles.lock().unwrap().insert(
            (kind, warm.into()),
            Arc::new(tokio::sync::OnceCell::new_with(Some((
                Instant::now(),
                PROFILE_TTL,
                Some(Arc::new(dummy_profiled(warm))),
            )))),
        );
        let spawn = || {
            let rec = rec.clone();
            tokio::spawn(async move { rec.hydrate(kind, &["tt0000002".into()], None).await })
        };
        let a = spawn();
        let (mut socket, _) = timeout(Duration::from_secs(3), server.accept())
            .await
            .unwrap()
            .unwrap();
        let mut buf = [0; 2048];
        assert!(socket.read(&mut buf).await.unwrap() > 0);
        let b = spawn();
        let hit = timeout(
            Duration::from_millis(250),
            rec.hydrate(kind, &[warm.into()], None),
        )
        .await
        .unwrap();
        assert_eq!(hit.len(), 1);
        tokio::task::yield_now().await;
        let body =
            r#"{"meta":{"id":"tt0000002","name":"Other","type":"movie","genres":["Drama"]}}"#;
        socket
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let a = a.await.unwrap();
        let b = timeout(Duration::from_secs(1), b).await.unwrap().unwrap();
        assert!(Arc::ptr_eq(&a[0], &b[0]));
        assert!(
            timeout(Duration::from_millis(15), server.accept())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn optional_deadline_includes_queued_time_and_never_caches_a_timeout() {
        let rec = Recommender::new(Arc::new(CatalogClient::new().unwrap()));
        let _all = rec.hydration.acquire_many(12).await.unwrap();
        let kind = ContentKind::Movie;
        let result = tokio::time::timeout(
            OPTIONAL_WAIT + Duration::from_secs(1),
            rec.hydrate(kind, &["tt0000003".into()], Some(OPTIONAL_WAIT)),
        )
        .await
        .unwrap();
        assert!(result.is_empty());
        assert!(
            rec.profiles.lock().unwrap()[&(kind, "tt0000003".into())]
                .get()
                .is_none()
        );
    }

    #[test]
    fn profile_cache_evicts_oldest_entries_and_expired_items() {
        let mut cache = ProfileMap::new();
        let base = Instant::now();
        // Insert MAX_CACHED_PROFILES entries with monotonic timestamps (oldest = 0).
        for i in 0..MAX_CACHED_PROFILES {
            let id = format!("tt{i:07}");
            let age = Duration::from_secs(u64::try_from(MAX_CACHED_PROFILES - i).unwrap());
            let ts = base.checked_sub(age).unwrap_or(base);
            cache.insert(
                (ContentKind::Movie, id.clone()),
                Arc::new(tokio::sync::OnceCell::new_with(Some((
                    ts,
                    PROFILE_TTL,
                    Some(Arc::new(dummy_profiled(&id))),
                )))),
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

    #[test]
    fn large_libraries_keep_recent_movies_despite_binges_and_favorites() {
        let history: Vec<_> = (0..120)
            .map(|i| HistoryEntry {
                imdb_id: format!("tt{i}"),
                kind: if i < 80 {
                    ContentKind::Show
                } else {
                    ContentKind::Movie
                },
                title: String::new(),
                signals: Signals {
                    favorite: i < 119,
                    watched: true,
                    last_activity: 1000 + i,
                    ..Default::default()
                },
            })
            .collect();
        let chosen = select_history(&history, ContentKind::Movie, 1120);
        assert_eq!(chosen.len(), MAX_HISTORY);
        assert!(chosen.iter().any(|e| e.imdb_id == "tt119"));
        assert!(
            chosen
                .iter()
                .filter(|e| e.kind == ContentKind::Movie)
                .count()
                >= 24
        );
        let mut reversed = history.clone();
        reversed.reverse();
        assert_eq!(chosen, select_history(&reversed, ContentKind::Movie, 1120));
    }

    #[test]
    fn search_slots_are_fair() {
        let page = |prefix: &str| {
            Arc::new(
                (0..20)
                    .map(|i| {
                        let mut p = dummy_profiled(&format!("{prefix}{i}"));
                        p.profile.genres.clear();
                        p
                    })
                    .collect(),
            )
        };
        let mut reserved = HashSet::from(["rich".to_owned()]);
        let seen = HashSet::from(["b0".to_owned()]);
        let ids = search_slots(
            &[page("a"), page("b"), page("c")],
            &mut reserved,
            &[],
            &seen,
            |title| title.is_upcoming(Day::from_number(20_811)),
        );
        assert_eq!(ids.len(), MAX_HYDRATE);
        assert_eq!(ids[..3], ["a0", "b1", "c0"]);
        // What only this request learns never reaches the shared cache.
        let cached = dummy_profiled("rich");
        let mut refreshed = cached.profile.clone();
        let themes = ["space", "heist", "space"].map(str::to_owned);
        enrich(&mut refreshed, HashSet::from(themes));
        assert!(cached.profile.themes.is_empty());
        assert_eq!(refreshed.themes, ["heist", "space"]);
    }

    #[tokio::test]
    async fn late_listing_from_old_generation_cannot_repopulate_cache_after_source_switch() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::time::timeout;
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Arc::new(CatalogClient::new().unwrap());
        client
            .configure(Some(&format!("http://{}", server.local_addr().unwrap())))
            .unwrap();
        let rec = Arc::new(Recommender::new(Arc::clone(&client)));
        let src = DiscoverSource::Popular {
            genre: None,
            page: 1,
        };
        let rec_task = Arc::clone(&rec);
        let src_task = src.clone();
        let slow = tokio::spawn(async move {
            rec_task
                .listings(
                    ContentKind::Movie,
                    vec![src_task],
                    &HashSet::new(),
                    10,
                    true,
                )
                .await
        });
        let (mut socket, _) = timeout(Duration::from_secs(3), server.accept())
            .await
            .unwrap()
            .unwrap();
        let mut buf = [0; 2048];
        assert!(socket.read(&mut buf).await.unwrap() > 0);
        // Simulate a provider switch (bumps catalog generation) while the slow fetch is in flight.
        client.set_tmdb_token(None);
        let body =
            r#"{"metas":[{"id":"tt0000777","name":"Stale","type":"movie","genres":["Drama"]}]}"#;
        socket
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let _ = slow.await.unwrap();
        assert!(
            rec.listings.lock().unwrap().is_empty(),
            "stale generation listing must not remain in cache"
        );
    }

    #[test]
    fn pins_get_deterministic_foreground_slots_while_hidden_and_ignored_never_do() {
        let now = 1_800_000_000;
        let mut history: Vec<HistoryEntry> = (0..60)
            .map(|i| HistoryEntry {
                imdb_id: format!("tt{i:07}"),
                kind: ContentKind::Movie,
                title: format!("Movie {i}"),
                signals: Signals {
                    favorite: i < 50,
                    watched: true,
                    last_activity: now - i64::from(i) * 86_400,
                    ..Default::default()
                },
            })
            .collect();
        // Title #59 is the oldest non-favorite: excluded without a pin.
        let mut settings = RecommendSettings::default();
        let baseline = select_history_with(&history, ContentKind::Movie, now, &settings);
        assert_eq!(baseline.len(), MAX_HISTORY);
        assert!(!baseline.iter().any(|e| e.imdb_id == "tt0000059"));

        // Pinning #59 guarantees it a foreground slot.
        settings.pinned.insert("tt0000059".into());
        let with_pin = select_history_with(&history, ContentKind::Movie, now, &settings);
        assert_eq!(with_pin.len(), MAX_HISTORY);
        assert!(with_pin.iter().any(|e| e.imdb_id == "tt0000059"));

        // Hidden (`seen_only`) or ignored pin never gets a slot.
        history[59].signals.seen_only = true;
        let hidden_pin = select_history_with(&history, ContentKind::Movie, now, &settings);
        assert!(!hidden_pin.iter().any(|e| e.imdb_id == "tt0000059"));
        history[59].signals.seen_only = false;
        settings.ignored.insert("tt0000059".into());
        let taste_hist = settings.taste_history(&history);
        let ignored_pin = select_history_with(&taste_hist, ContentKind::Movie, now, &settings);
        assert!(!ignored_pin.iter().any(|e| e.imdb_id == "tt0000059"));
    }

    #[tokio::test]
    async fn cached_preview_gives_candidates_the_themes_learned_since_home_ranked() {
        let kind = ContentKind::Movie;
        // Not among the facts that come with the app.
        let (seen, plain, themed) = ("tt99000001", "tt99000002", "tt99000003");
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let dir = std::env::temp_dir().join(format!("phoenix-late-themes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("wikidata_themes.json"),
            format!(
                r#"{{"titles":{{"{seen}":[{now},["s:Q496523"]],"{themed}":[{now},["s:Q496523"]]}},"labels":{{}}}}"#
            ),
        )
        .unwrap();
        let client = CatalogClient::with_options(None, Some(dir.clone())).unwrap();
        let rec = Recommender::new(Arc::new(client));
        rec.profiles.lock().unwrap().insert(
            (kind, seen.into()),
            Arc::new(tokio::sync::OnceCell::new_with(Some((
                Instant::now(),
                PROFILE_TTL,
                Some(Arc::new(dummy_profiled(seen))),
            )))),
        );
        // Home ranked these two before their themes had arrived.
        let candidates = [plain, themed].map(|id| {
            let p = dummy_profiled(id);
            (p.profile, p.title)
        });
        rec.last_candidates.lock().unwrap().insert(
            kind,
            (
                rec.catalog.generation(),
                Instant::now(),
                Arc::new(candidates.to_vec()),
            ),
        );
        let history = [HistoryEntry {
            imdb_id: seen.into(),
            kind,
            title: "Seen".into(),
            signals: Signals {
                watched: true,
                last_activity: i64::try_from(now).unwrap(),
                ..Signals::default()
            },
        }];
        let (picks, _) = rec
            .preview_snapshot_cached(
                kind,
                &history,
                i64::try_from(now).unwrap(),
                10,
                Vec::new(),
                &RecommendSettings::default(),
            )
            .await;
        std::fs::remove_dir_all(&dir).ok();
        let ids: Vec<&str> = picks.iter().map(|r| r.title.imdb_id()).collect();
        assert_eq!(ids, [themed, plain], "the shared theme must count");
    }

    /// Answers every `/meta/` request with a small film or series (ids ending
    /// in `99` don't exist) and lists the requests.
    async fn meta_server() -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = Arc::clone(&asked);
        let task = tokio::spawn(async move {
            while let Ok((mut s, _)) = server.accept().await {
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                let path = request.split_whitespace().nth(1).unwrap_or("");
                let mut status = "200 OK";
                let mut body = r#"{"metas":[]}"#.to_owned();
                if path.contains("/meta/") {
                    let id = path.rsplit('/').next().unwrap().replace(".json", "");
                    let kind = if path.contains("/series/") {
                        "series"
                    } else {
                        "movie"
                    };
                    body = format!(
                        r#"{{"meta":{{"id":"{id}","name":"Film {id}","type":"{kind}","genres":["Drama"],"description":"An orchard keeper restores a violin","director":["Ada Vale"]}}}}"#
                    );
                    if id.ends_with("99") {
                        status = "404 Not Found";
                    }
                    log.lock().unwrap().push(id);
                }
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
            }
        });
        (base, asked, task)
    }

    #[tokio::test]
    async fn with_cinemeta_favourite_series_lead_to_films_about_the_same() {
        let (base, asked, server) = meta_server().await;
        let client = Arc::new(CatalogClient::with_options(Some(&base), None).unwrap());
        let rec = Recommender::new(Arc::clone(&client));
        // Two series about vampires, and a vampire film that was seen.
        let [film, series @ ..] = ["tt0021814", "tt0118276", "tt1405406"];
        let entry = |id: &str, kind| HistoryEntry {
            imdb_id: id.into(),
            kind,
            title: id.into(),
            signals: Signals {
                watched: true,
                favorite: true,
                last_activity: 1_800_000_000,
                ..Signals::default()
            },
        };
        let mut history = series.map(|id| entry(id, ContentKind::Show)).to_vec();
        history.push(entry(film, ContentKind::Movie));
        // The catalog lists nothing: only the facts on the device can help.
        let picks = rec
            .for_you(ContentKind::Movie, &history, 1_800_000_000, 20)
            .await;
        server.abort();
        assert!(picks.len() >= 10, "{}", picks.len());
        let ids: Vec<String> = picks.iter().map(|p| p.title.imdb_id().to_owned()).collect();
        assert!(!ids.contains(&film.to_owned()));
        let facts = client.local_facts(&ids).await;
        let about = facts.values().filter(|f| f.themes.contains("vampire"));
        assert!(about.count() * 2 > ids.len(), "{ids:?}");
        let asked = asked.lock().unwrap();
        let once: HashSet<&String> = asked.iter().collect();
        assert_eq!(once.len(), asked.len(), "each title is looked up once");
        assert!(asked.len() < 60, "{}", asked.len());
    }

    fn recommender_in(base: &str, dir: &std::path::Path) -> Recommender {
        let client = Arc::new(
            CatalogClient::with_options(Some(base), Some(dir.join("catalog_cache"))).unwrap(),
        );
        let mut rec = Recommender::with_library_dir(Arc::clone(&client), dir.to_owned());
        rec.library =
            Arc::new(library::Library::new(client, Some(dir.to_owned())).without_pauses());
        rec
    }

    async fn filled(rec: &Recommender) {
        for _ in 0..3_000 {
            if !rec.library.is_filling() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("still filling");
    }

    /// Everything `progress()` said during one run over `movies` new titles.
    async fn progress_seen(base: &str, name: &str, movies: usize) -> Vec<LibraryProgress> {
        let dir = std::env::temp_dir().join(format!("phoenix-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let client = Arc::new(CatalogClient::with_options(Some(base), None).unwrap());
        let library = Arc::new(
            library::Library::new(client, Some(dir.clone())).with_pace(Duration::from_millis(10)),
        );
        library.load().await;
        let wanted: Vec<library::Key> = (0..movies)
            .map(|i| (ContentKind::Movie, format!("tt2000{i:03}")))
            .collect();
        let keep = wanted.iter().cloned().collect();
        library.fill(wanted.clone(), &keep, 1_800_000_000);
        let mut seen = Vec::new();
        for _ in 0..1_000 {
            if !library.is_filling() {
                break;
            }
            seen.extend(library.progress());
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        assert_eq!(library.progress(), None, "nothing shown without a run");
        // Everything is known now: another start has nothing to show.
        library.fill(wanted, &keep, 1_800_000_000);
        assert_eq!(library.progress(), None);
        std::fs::remove_dir_all(&dir).ok();
        seen
    }

    #[tokio::test]
    async fn a_big_library_lookup_reports_its_progress_title_by_title() {
        let (base, _, server) = meta_server().await;
        // 100 titles, and one of them (…99) isn't in the catalog.
        let seen = progress_seen(&base, "progress", 100).await;
        let steps: HashSet<usize> = seen.iter().map(|p| p.known).collect();
        assert!(steps.len() > 20, "the count moves smoothly: {steps:?}");
        assert!(seen.iter().all(|p| p.total == 100 && p.known <= p.checked));
        assert!(seen.windows(2).all(|w| w[0].known <= w[1].known));
        assert!(
            seen.iter().all(|p| p.checked < p.total),
            "gone when finished"
        );

        // A few new titles are nothing to tell the user about.
        assert_eq!(progress_seen(&base, "progress-few", 10).await, []);
        server.abort();
    }

    #[tokio::test]
    async fn no_progress_is_shown_while_the_source_does_not_answer() {
        let client = Arc::new(
            // Nothing listens here.
            CatalogClient::with_options(Some("http://127.0.0.1:9"), None).unwrap(),
        );
        let library = Arc::new(library::Library::new(client, None).without_pauses());
        library.load().await;
        let wanted: Vec<library::Key> = (0..100)
            .map(|i| (ContentKind::Movie, format!("tt2000{i:03}")))
            .collect();
        let keep = wanted.iter().cloned().collect();
        library.fill(wanted, &keep, 1_800_000_000);
        for _ in 0..50 {
            assert_eq!(library.progress(), None);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(library.is_filling(), "it waits and tries again");
    }

    /// A small TMDB: films with one of nine subjects or a mood, 80 titles each.
    async fn tmdb_server() -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
        tmdb_server_with(true).await
    }

    /// The same, but it may refuse the token once lists are asked for.
    async fn tmdb_server_with(
        lists: bool,
    ) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/3", server.local_addr().unwrap());
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = Arc::clone(&asked);
        let task = tokio::spawn(async move {
            while let Ok((mut s, _)) = server.accept().await {
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                let path = request.split_whitespace().nth(1).unwrap_or("").to_owned();
                let id = |after: &str| -> u64 {
                    let rest = path.split(after).nth(1).unwrap_or("");
                    let digits = rest.chars().take_while(char::is_ascii_digit);
                    digits.collect::<String>().parse().unwrap_or(0)
                };
                let body = if path.contains("/find/tt") {
                    format!(
                        r#"{{"movie_results":[{{"id":{}}}],"tv_results":[]}}"#,
                        id("/find/tt")
                    )
                } else if path.contains("/3/movie/") {
                    let id = id("/3/movie/");
                    format!(
                        r#"{{"id":{id},"imdb_id":"tt{id:07}","title":"Film {id}","genres":[{{"id":18,"name":"Drama"}}],"vote_average":7.0,"vote_count":900,"keywords":{{"keywords":[{{"id":{},"name":"{}"}}]}},"credits":{{"cast":[],"crew":[]}}}}"#,
                        700 + id % 10,
                        // The last one says nothing about the subject.
                        [
                            "lighthouse",
                            "orchard",
                            "violin",
                            "glacier",
                            "pottery",
                            "chess",
                            "beekeeper",
                            "windmill",
                            "gardener",
                            "suspenseful"
                        ][usize::try_from(id % 10).unwrap()]
                    )
                } else {
                    r#"{"page":1,"total_pages":4,"total_results":80,"results":[{"id":5000,"genre_ids":[18],"vote_count":400}]}"#
                        .to_owned()
                };
                let refused = !lists && path.contains("/3/discover/");
                let status = if refused {
                    "401 Unauthorized"
                } else {
                    "200 OK"
                };
                log.lock().unwrap().push(path);
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
            }
        });
        (base, asked, task)
    }

    #[tokio::test]
    async fn the_subjects_of_a_large_library_are_counted_once_and_remembered() {
        let (base, asked, server) = tmdb_server().await;
        let dir = std::env::temp_dir().join(format!("phoenix-subjects-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let wanted: Vec<library::Key> = (1..=60)
            .map(|i| (ContentKind::Movie, format!("tt{i:07}")))
            .collect();
        let keep: HashSet<library::Key> = wanted.iter().cloned().collect();
        let subjects: Vec<String> = (0..10).map(|i| format!("kw:{}", 700 + i)).collect();
        // One start of the app: how many subjects are known when it opens and
        // after the background lookup.
        let start = async || {
            let client = CatalogClient::with_tmdb_base("t", &base, None, false).unwrap();
            let client = Arc::new(client);
            let library = library::Library::new(Arc::clone(&client), Some(dir.clone()));
            let library = Arc::new(library.without_pauses());
            library.load().await;
            let known = || client.theme_fame(ContentKind::Movie, subjects.iter()).len();
            let before = known();
            library.fill(wanted.clone(), &keep, 1_800_000_000);
            while library.is_filling() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            (before, known())
        };
        assert_eq!(start().await, (0, 9));
        asked.lock().unwrap().clear();
        assert_eq!(start().await, (9, 9));
        assert_eq!(*asked.lock().unwrap(), Vec::<String>::new());

        // A library saved before subjects were counted gets them too.
        let file = dir.join("library-tmdb.json");
        let mut saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert!(saved.as_object_mut().unwrap().remove("subjects").is_some());
        std::fs::write(&file, saved.to_string()).unwrap();
        assert_eq!(start().await, (0, 9));
        server.abort();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn details_from_tmdb_never_end_up_in_the_cinemeta_file() {
        let (base, _, server) = tmdb_server_with(false).await;
        let dir = std::env::temp_dir().join(format!("phoenix-refused-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let wanted: Vec<library::Key> = (1..=60)
            .map(|i| (ContentKind::Movie, format!("tt{i:07}")))
            .collect();
        let keep: HashSet<library::Key> = wanted.iter().cloned().collect();
        let client = Arc::new(CatalogClient::with_tmdb_base("t", &base, None, false).unwrap());
        let library = library::Library::new(Arc::clone(&client), Some(dir.clone()));
        let library = Arc::new(library.without_pauses());
        library.load().await;
        library.fill(wanted, &keep, 1_800_000_000);
        while library.is_filling() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // TMDB refused the token while the subjects were counted.
        assert_eq!(
            client.provider(),
            phoenix_catalog::MetadataProvider::Cinemeta
        );
        assert!(!dir.join("library-cinemeta.json").exists());
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("library-tmdb.json")).unwrap()).unwrap();
        assert_eq!(saved["titles"].as_array().unwrap().len(), 60);
        server.abort();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn every_title_of_a_large_library_is_learned_from_and_remembered() {
        let (base, asked, server) = meta_server().await;
        let dir = std::env::temp_dir().join(format!("phoenix-library-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let now = 1_800_000_000;
        // 543 synced titles, movies and series; five don't exist in the catalog.
        let mut history: Vec<HistoryEntry> = (0..543i64)
            .map(|i| HistoryEntry {
                imdb_id: format!("tt1000{i:03}"),
                kind: if i % 3 == 0 {
                    ContentKind::Show
                } else {
                    ContentKind::Movie
                },
                title: format!("Film {i}"),
                signals: Signals {
                    watched: true,
                    last_activity: now - i * 86_400,
                    ..Default::default()
                },
            })
            .collect();
        let settings = RecommendSettings::default();
        let rec = recommender_in(&base, &dir);
        rec.for_you_with_settings(ContentKind::Movie, &history, now, 20, Vec::new(), &settings)
            .await;
        // The picks came back after the strongest titles only.
        assert!(rec.library_revision() == 0);
        filled(&rec).await;
        assert!(rec.library_revision() > 0, "the screens hear about it");
        let (_, snapshot) = rec
            .preview_snapshot_cached(ContentKind::Movie, &history, now, 20, Vec::new(), &settings)
            .await;
        let coverage = snapshot.rank(&settings, 20).coverage;
        assert_eq!((coverage.profiled, coverage.eligible), (538, 543));

        // The sweep doesn't crowd out the catalog cache the screens use.
        let cached = std::fs::read_dir(dir.join("catalog_cache")).map_or(0, |d| {
            d.flatten()
                .filter(|f| f.path().extension().is_some_and(|e| e == "cache"))
                .count()
        });
        assert!(cached < 100, "{cached} files");

        // After a restart nothing is looked up again, not even missing titles.
        asked.lock().unwrap().clear();
        let rec = recommender_in(&base, &dir);
        let learned = rec
            .history_profiles(&history, ContentKind::Movie, now, &settings)
            .await;
        assert_eq!(learned.len(), 538);
        assert!(!learned[0].1.plot.words().is_empty() && learned[0].1.directors == ["Ada Vale"]);
        rec.for_you_with_settings(ContentKind::Show, &history, now, 20, Vec::new(), &settings)
            .await;
        filled(&rec).await;
        assert_eq!(*asked.lock().unwrap(), Vec::<String>::new());

        // A title removed from the library is forgotten, a new one is added.
        let removed = history.remove(300).imdb_id;
        history.push(HistoryEntry {
            imdb_id: "tt2000001".into(),
            kind: ContentKind::Movie,
            title: "New".into(),
            signals: Signals {
                watched: true,
                last_activity: now - 900 * 86_400,
                ..Default::default()
            },
        });
        rec.for_you_with_settings(ContentKind::Movie, &history, now, 20, Vec::new(), &settings)
            .await;
        filled(&rec).await;
        let file = dir.join("library-custom.json");
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(!saved.contains(&removed) && saved.contains("tt2000001"));
        assert_eq!(*asked.lock().unwrap(), ["tt2000001"]);
        server.abort();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn new_subjects_in_an_update_refresh_the_saved_library_once() {
        let (base, asked, server) = meta_server().await;
        let dir = std::env::temp_dir().join(format!("phoenix-library-sub-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let now = 1_800_000_000;
        let history: Vec<HistoryEntry> = (1..=6i64)
            .map(|i| HistoryEntry {
                imdb_id: format!("tt100000{i}"),
                kind: ContentKind::Movie,
                title: format!("Film {i}"),
                signals: Signals {
                    watched: true,
                    last_activity: now - i * 86_400,
                    ..Default::default()
                },
            })
            .collect();
        let settings = RecommendSettings::default();
        let open = async || {
            let rec = recommender_in(&base, &dir);
            let picks = rec
                .for_you_with_settings(ContentKind::Movie, &history, now, 20, vec![], &settings)
                .await;
            filled(&rec).await;
            picks
        };
        open().await;
        // As saved by a version with other subjects.
        let file = dir.join("library-custom.json");
        let read = || -> serde_json::Value {
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap()
        };
        let mut saved = read();
        saved["subjects_check"] = 1.into();
        for title in saved["titles"].as_array_mut().unwrap() {
            title["themes"] = serde_json::json!(["heist"]);
        }
        std::fs::write(&file, saved.to_string()).unwrap();

        // What was saved can be used until the new subjects are known.
        let rec = recommender_in(&base, &dir);
        let learned = rec
            .history_profiles(&history, ContentKind::Movie, now, &settings)
            .await;
        assert_eq!(learned.len(), 6);
        assert_eq!(learned[0].1.themes, ["heist"]);
        open().await;
        let renewed = read();
        assert_ne!(renewed["subjects_check"], 1);
        for title in renewed["titles"].as_array().unwrap() {
            assert_ne!(title["themes"], serde_json::json!(["heist"]), "{title}");
        }
        // Once is enough.
        asked.lock().unwrap().clear();
        open().await;
        assert_eq!(read()["titles"], renewed["titles"]);
        assert_eq!(*asked.lock().unwrap(), Vec::<String>::new());
        server.abort();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn a_damaged_library_file_is_replaced() {
        let (base, _, server) = meta_server().await;
        let dir = std::env::temp_dir().join(format!("phoenix-library-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("library-custom.json");
        std::fs::write(&file, "{\"format\":1,\"titles\":[").unwrap();
        let history = [HistoryEntry {
            imdb_id: "tt1000001".into(),
            kind: ContentKind::Movie,
            title: "Film".into(),
            signals: Signals {
                watched: true,
                last_activity: 1_799_000_000,
                ..Default::default()
            },
        }];
        let settings = RecommendSettings::default();
        let rec = recommender_in(&base, &dir);
        rec.for_you_with_settings(
            ContentKind::Movie,
            &history,
            1_800_000_000,
            20,
            Vec::new(),
            &settings,
        )
        .await;
        filled(&rec).await;
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("tt1000001")
        );
        server.abort();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn similar_preferences_uses_local_cache_only_and_honors_weights_pins_and_ignores() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        let reqs_c = Arc::clone(&requests);
        let bg = tokio::spawn(async move {
            while let Ok((mut s, _)) = server.accept().await {
                reqs_c.fetch_add(1, Ordering::Relaxed);
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let line = String::from_utf8_lossy(&buf[..n])
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                let path = line.split_whitespace().nth(1).unwrap_or("");
                let id = path
                    .rsplit('/')
                    .next()
                    .and_then(|f| f.strip_suffix(".json"))
                    .unwrap_or("tt0000000");
                let (genre, dir) = if id == "tt0000001" {
                    ("Western", "Dir West")
                } else {
                    ("Sci-Fi", "Dir Space")
                };
                let body = format!(
                    r#"{{"meta":{{"id":"{id}","type":"movie","name":"Title {id}","year":"2018","genres":["{genre}"],"director":["{dir}"],"imdbRating":"8.0"}}}}"#
                );
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
            }
        });

        let catalog =
            Arc::new(CatalogClient::with_options(Some(&format!("http://{addr}")), None).unwrap());
        let rec = Recommender::new(catalog);
        let now = 1_800_000_000i64;
        let history = vec![
            HistoryEntry {
                imdb_id: "tt0000001".into(),
                kind: ContentKind::Movie,
                title: "West".into(),
                signals: Signals {
                    watched: true,
                    last_activity: now - 86_400,
                    ..Default::default()
                },
            },
            HistoryEntry {
                imdb_id: "tt0000002".into(),
                kind: ContentKind::Movie,
                title: "Space".into(),
                signals: Signals {
                    watched: true,
                    last_activity: now - 86_400,
                    ..Default::default()
                },
            },
        ];

        // Cold cache: Details MUST issue zero network requests.
        let cold = rec.similar_preferences_with_settings(
            &history,
            ContentKind::Movie,
            now,
            &RecommendSettings::default(),
        );
        assert!(cold.genres.is_empty());
        assert_eq!(requests.load(Ordering::Relaxed), 0);

        // Warm via normal history fetch, then verify Details honors ignores & Off weights
        // with zero additional network requests.
        let _ = rec
            .history_profiles(
                &history,
                ContentKind::Movie,
                now,
                &RecommendSettings::default(),
            )
            .await;
        let after_warm = requests.load(Ordering::Relaxed);
        assert_eq!(after_warm, 2);

        let mut settings = RecommendSettings::default();
        settings.ignored.insert("tt0000001".into());
        settings.weights.era = 2.0;
        settings.weights.rating = 1.5;
        let ignored_west =
            rec.similar_preferences_with_settings(&history, ContentKind::Movie, now, &settings);
        assert_eq!(requests.load(Ordering::Relaxed), after_warm);
        assert!(ignored_west.genres.contains("sci-fi"));
        assert!(!ignored_west.genres.contains("western"));
        assert_eq!(ignored_west.quality_bar, Some(8.0));
        assert_eq!(ignored_west.rating_emphasis, 0.5);

        let mut no_genres = RecommendSettings::default();
        no_genres.weights.genres = 0.0;
        let disabled =
            rec.similar_preferences_with_settings(&history, ContentKind::Movie, now, &no_genres);
        assert!(disabled.genres.is_empty());
        assert_eq!(disabled.genre_weight, 0.0);
        bg.abort();
    }

    #[test]
    fn similar_preferences_ignore_dates_and_the_other_category() {
        let rec = Recommender::new(Arc::new(CatalogClient::with_options(None, None).unwrap()));
        let now = 1_800_000_000;
        let mut history = Vec::new();
        for (kind, id, genre, rating) in [
            (ContentKind::Movie, "tt0000001", "Western", 7.0),
            (ContentKind::Show, "tt0000002", "Crime", 9.0),
        ] {
            rec.library.remember(
                kind,
                &TitleProfile {
                    imdb_id: id.into(),
                    genres: vec![genre.into()],
                    directors: vec!["Old Favorite".into()],
                    rating: Some(rating),
                    ..Default::default()
                },
                now,
            );
            history.push(HistoryEntry {
                imdb_id: id.into(),
                kind,
                title: genre.into(),
                signals: Signals {
                    watched: true,
                    watched_at: Some(now - 800 * 86_400),
                    ..Default::default()
                },
            });
        }
        for (kind, genre, rating) in [
            (ContentKind::Movie, "western", 7.0),
            (ContentKind::Show, "crime", 9.0),
        ] {
            let mut settings = RecommendSettings {
                cross_kind: 2.0,
                ..Default::default()
            };
            settings.weights.recency = 1.0;
            settings.weights.era = 2.0;
            settings.weights.familiarity = 1.0;
            let prefs = rec.similar_preferences_with_settings(&history, kind, now, &settings);
            settings.cross_kind = 0.0;
            settings.weights.recency = -1.0;
            settings.weights.era = 0.0;
            settings.weights.familiarity = -1.0;
            assert_eq!(
                prefs,
                rec.similar_preferences_with_settings(
                    &history,
                    kind,
                    now - 800 * 86_400,
                    &settings
                )
            );
            assert_eq!(prefs.genres, HashSet::from([genre.into()]));
            assert_eq!(prefs.quality_bar, Some(rating));
            assert!(prefs.makers.contains("old favorite"));
        }
    }

    #[test]
    fn hidden_gems_personalize_identical_genre_fans_and_softly_avoid_top_picks() {
        let now = 1_800_000_000i64;
        let movie = |id: &str, title: &str, dir: &str, theme: &str| {
            let prof = TitleProfile {
                imdb_id: id.into(),
                title: title.into(),
                year: Some(2016),
                genres: vec!["Drama".into()],
                rating: Some(8.0),
                popularity: Some(400.0),
                directors: vec![dir.into()],
                themes: vec![theme.into()],
                ..TitleProfile::default()
            };
            let m = phoenix_core::Movie {
                imdb_id: id.into(),
                tmdb_id: None,
                title: title.into(),
                year: Some(2016),
                release: phoenix_core::Release::default(),
                synopsis: String::new(),
                runtime_minutes: Some(110),
                rating: Some(8.0),
                certification: None,
                genres: vec!["Drama".into()],
                directors: vec![dir.into()],
                cast: Vec::new(),
                images: phoenix_core::Images::default(),
                trailer: None,
                torrents: Vec::new(),
            };
            (prof, m)
        };
        let watched = |id: &str, title: &str| HistoryEntry {
            imdb_id: id.into(),
            kind: ContentKind::Movie,
            title: title.into(),
            signals: Signals {
                watched: true,
                last_activity: now - 86_400,
                ..Default::default()
            },
        };

        // Two Drama fans with identical genres but different directors/themes.
        let (h_a_prof, _) = movie("tt0000001", "Lighthouse Watch", "Dir Sea", "lighthouse");
        let (h_b_prof, _) = movie("tt0000002", "Final Move", "Dir Board", "chess");
        let taste_a = TasteProfile::learn(
            &[(watched("tt0000001", "Lighthouse Watch"), h_a_prof)],
            ContentKind::Movie,
            now,
        );
        let taste_b = TasteProfile::learn(
            &[(watched("tt0000002", "Final Move"), h_b_prof)],
            ContentKind::Movie,
            now,
        );

        let pool = || {
            vec![
                movie("tt0000010", "Sea Beacon", "Dir Sea", "lighthouse"),
                movie("tt0000011", "Endgame Study", "Dir Board", "chess"),
                movie("tt0000012", "Plain Drama", "Dir Other", "road"),
            ]
        };
        let picks_a = Recommender::rank_hidden_gems(&taste_a, pool(), 3, &HashSet::new());
        let picks_b = Recommender::rank_hidden_gems(&taste_b, pool(), 3, &HashSet::new());
        assert_eq!(picks_a[0].movie.imdb_id, "tt0000010");
        assert!(
            picks_a[0].reason.is_some(),
            "personalized gem must carry a truthful reason"
        );
        assert_eq!(picks_b[0].movie.imdb_id, "tt0000011");
        assert!(
            picks_b[0].reason.is_some(),
            "personalized gem must carry a truthful reason"
        );

        // Soft cross-row overlap moves tt0000010 behind non-overlapping gems
        // without dropping it when needed to fill qualified slots.
        let avoid = HashSet::from(["tt0000010".to_owned()]);
        let deduped: Vec<String> = Recommender::rank_hidden_gems(&taste_a, pool(), 3, &avoid)
            .into_iter()
            .map(|g| g.movie.imdb_id)
            .collect();
        assert_eq!(deduped.last().map(String::as_str), Some("tt0000010"));
        assert_eq!(deduped.len(), 3);

        // Cold start (empty taste) preserves general qualified gems in order
        // and never invents personalized reasons.
        let cold =
            Recommender::rank_hidden_gems(&TasteProfile::default(), pool(), 3, &HashSet::new());
        let cold_ids: Vec<&str> = cold.iter().map(|g| g.movie.imdb_id.as_str()).collect();
        assert_eq!(cold_ids, ["tt0000010", "tt0000011", "tt0000012"]);
        assert!(
            cold.iter().all(|g| g.reason.is_none()),
            "general fallback gems must not invent personal reasons"
        );

        // A general backfill gem that didn't qualify personally has `reason: None`.
        let mut fallback_pool = pool();
        let (mut unrelated_prof, unrelated_m) = movie("tt0000099", "Far Horizon", "Dir Z", "opera");
        unrelated_prof.genres = vec!["Music".into()];
        fallback_pool.push((unrelated_prof, unrelated_m));
        let with_backfill =
            Recommender::rank_hidden_gems(&taste_a, fallback_pool, 4, &HashSet::new());
        let bf = with_backfill
            .iter()
            .find(|g| g.movie.imdb_id == "tt0000099")
            .unwrap();
        assert!(
            bf.reason.is_none(),
            "unmatched backfill gem must stay neutral without invented reason"
        );
    }

    #[tokio::test]
    async fn hide_anime_filters_series_picks_preview_and_because_you_watched_before_limit_and_reuses_warm_cache()
     {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_bg = Arc::clone(&hits);

        let show_meta = |id: &str, name: &str, genres: &str, country: &str, rating: &str| {
            format!(
                r#"{{"id":"{id}","imdb_id":"{id}","type":"series","name":"{name}","releaseInfo":"2023","imdbRating":"{rating}","genres":[{genres}],"country":"{country}","description":"Heroic adventure with friends in a distant realm."}}"#
            )
        };
        let seed_meta = show_meta(
            "tt8000001",
            "Seed Anime",
            r#""Animation","Action""#,
            "Japan",
            "8.8",
        );
        let a1 = show_meta(
            "tt8000002",
            "Crimson Blade",
            r#""Animation","Action""#,
            "Japan",
            "9.5",
        );
        let a2 = show_meta(
            "tt8000003",
            "Starlight Oath",
            r#""Animation","Action""#,
            "Japan, United States",
            "9.2",
        );
        let v1 = show_meta(
            "tt8000004",
            "Western Cartoon",
            r#""Animation","Action""#,
            "United States, Japan",
            "8.0",
        );
        let v2 = show_meta(
            "tt8000005",
            "Japanese Live Action",
            r#""Action","Drama""#,
            "Japan",
            "7.8",
        );
        let list_body = format!(r#"{{"metas":[{a1},{a2},{v1},{v2}]}}"#);
        let seed_body = format!(r#"{{"meta":{seed_meta}}}"#);
        let meta_map: HashMap<&'static str, String> = HashMap::from([
            ("tt8000001", seed_body),
            ("tt8000002", format!(r#"{{"meta":{a1}}}"#)),
            ("tt8000003", format!(r#"{{"meta":{a2}}}"#)),
            ("tt8000004", format!(r#"{{"meta":{v1}}}"#)),
            ("tt8000005", format!(r#"{{"meta":{v2}}}"#)),
        ]);

        let bg = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = server.accept().await else {
                    break;
                };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("");
                hits_bg.fetch_add(1, Ordering::Relaxed);
                let body = if path.starts_with("/meta/series/") {
                    let id = path
                        .trim_start_matches("/meta/series/")
                        .trim_end_matches(".json");
                    meta_map
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| r#"{"meta":{}}"#.to_owned())
                } else if path.starts_with("/catalog/series/") {
                    list_body.clone()
                } else {
                    r#"{"metas":[]}"#.to_owned()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let client = Arc::new(CatalogClient::new().unwrap());
        client.configure(Some(&format!("http://{addr}"))).unwrap();
        let rec = Recommender::new(Arc::clone(&client));
        let now = 1_800_000_000i64;
        let history = vec![HistoryEntry {
            imdb_id: "tt8000001".into(),
            kind: ContentKind::Show,
            title: "Seed Anime".into(),
            signals: Signals {
                watched: true,
                favorite: true,
                watched_at: Some(now - 3600),
                favorite_at: Some(now - 3600),
                last_activity: now - 3600,
                ..Default::default()
            },
        }];

        let on = RecommendSettings {
            hide_anime: true,
            ..RecommendSettings::default()
        };
        let off = RecommendSettings {
            hide_anime: false,
            ..RecommendSettings::default()
        };

        // 1. Personal series picks + PreviewSnapshot with limit 2 (2 anime ahead of 2 eligible).
        let (picks_on, snapshot) = rec
            .preview_snapshot(ContentKind::Show, &history, now, 2, Vec::new(), &on)
            .await;
        let ids_on: Vec<&str> = picks_on.iter().map(|r| r.title.imdb_id()).collect();
        assert_eq!(ids_on, ["tt8000004", "tt8000005"]);

        // Re-ranking the frozen snapshot ON -> OFF -> ON does zero network requests.
        let before_preview_toggle = hits.load(Ordering::Relaxed);
        let preview_off = snapshot.rank(&off, 2);
        let preview_off_ids: Vec<&str> = preview_off
            .picks
            .iter()
            .map(|r| r.title.imdb_id())
            .collect();
        assert_eq!(preview_off_ids, ["tt8000002", "tt8000003"]);
        let preview_on = snapshot.rank(&on, 2);
        let preview_on_ids: Vec<&str> =
            preview_on.picks.iter().map(|r| r.title.imdb_id()).collect();
        assert_eq!(preview_on_ids, ["tt8000004", "tt8000005"]);
        assert_eq!(hits.load(Ordering::Relaxed), before_preview_toggle);

        // Live for_you_with_settings ON -> OFF -> ON reuses warm listings cache too.
        let picks_off = rec
            .for_you_with_settings(ContentKind::Show, &history, now, 2, Vec::new(), &off)
            .await;
        assert_eq!(
            picks_off
                .iter()
                .map(|r| r.title.imdb_id())
                .collect::<Vec<_>>(),
            ["tt8000002", "tt8000003"]
        );
        let picks_on_again = rec
            .for_you_with_settings(ContentKind::Show, &history, now, 2, Vec::new(), &on)
            .await;
        assert_eq!(
            picks_on_again
                .iter()
                .map(|r| r.title.imdb_id())
                .collect::<Vec<_>>(),
            ["tt8000004", "tt8000005"]
        );
        assert_eq!(
            hits.load(Ordering::Relaxed),
            before_preview_toggle,
            "warm recommender caches must survive hide_anime toggle without refetching"
        );

        // 2. because_you_watched preserves the anime anchor while filtering anime candidates,
        //    and cache keys separate ON vs OFF so toggling restores the original top 2.
        let byw_on = rec
            .because_you_watched_with_settings(&history, now, 2, true)
            .await
            .unwrap();
        assert_eq!(byw_on.anchor_imdb_id, "tt8000001");
        assert_eq!(
            byw_on.titles.iter().map(Title::imdb_id).collect::<Vec<_>>(),
            ["tt8000004", "tt8000005"]
        );
        let byw_off = rec
            .because_you_watched_with_settings(&history, now, 2, false)
            .await
            .unwrap();
        assert_eq!(byw_off.anchor_imdb_id, "tt8000001");
        assert_eq!(
            byw_off
                .titles
                .iter()
                .map(Title::imdb_id)
                .collect::<Vec<_>>(),
            ["tt8000002", "tt8000003"]
        );

        // 3. When all candidates are anime and hide_anime is on, snapshot.rank returns empty.
        let mut anime_only = snapshot.clone();
        anime_only
            .candidates
            .retain(|(_, t)| !t.eligible_for_discovery(true));
        assert!(!anime_only.candidates.is_empty());
        assert!(anime_only.rank(&on, 2).picks.is_empty());
        assert_eq!(anime_only.rank(&on, 2).candidates, 0);
        assert_eq!(anime_only.rank(&off, 2).picks.len(), 2);

        bg.abort();
    }
}
