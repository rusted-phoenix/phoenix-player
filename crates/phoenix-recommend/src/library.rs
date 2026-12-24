//! Catalog details of every title in the user's own library, so all of them
//! shape the picks, however large the library is.
//!
//! The shared catalog cache keeps a few hundred recent answers for some days,
//! too little for a synced library of many hundreds. The compact details kept
//! here have their own file per metadata source, are filled in gently in the
//! background ([`Library::fill`]) and only refreshed after [`FRESH_SECS`].
//! Titles that leave the library are removed from the file.

use crate::taste::recurring_themes;
use phoenix_catalog::plot::Plot;
use phoenix_catalog::{
    CatalogClient, MetadataProvider, SubjectFacts, TitleProfile, subjects_version, without_cache,
};
use phoenix_core::ContentKind;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) type Key = (ContentKind, String);

/// Raise it when saved details can't be read or used as before.
const FORMAT: u32 = 1;
/// Most titles kept.
const MAX_TITLES: usize = 5_000;
/// Saved details are used however old they are, but looked up again after this.
const FRESH_SECS: i64 = 60 * 86_400;
/// A title the catalog doesn't have is asked for again after this.
const UNAVAILABLE_SECS: i64 = 7 * 86_400;
/// Lookups running at once in the background.
const FILL_CONCURRENCY: usize = 4;
/// Pause between two lookups: about ten titles a second, so browsing stays
/// fast and the source's request limits are never near.
const FILL_PACE: Duration = Duration::from_millis(100);
/// Titles after which progress is saved and announced.
const FILL_STEP: usize = 200;
/// Subjects counted after which they are saved.
const SUBJECT_STEP: usize = 40;
/// Failures in a row (offline, rate limit) that pause a run.
const MAX_FAILURES: usize = 8;
/// New titles from which a run reports [`Library::progress`]: fewer are done
/// in a moment and not worth showing.
const SHOW_FROM: usize = 25;
/// Failures in a row that hide the progress (it isn't moving).
const HIDE_AFTER: usize = 3;
/// Wait before going on after that, and how often in one run.
const RETRY_AFTER: Duration = Duration::from_secs(60);
const MAX_RETRIES: usize = 10;
/// Tries per title and run.
const MAX_TRIES: u8 = 3;

/// Words hashed into a saved file: another result means its plots can't be
/// compared. Has endings and filler, whose handling may change too.
const PLOT_CHECK: &str = "the harbors lantern was painted near an orchard, playing violin";

#[derive(Serialize, Deserialize)]
struct SavedFile {
    format: u32,
    plot_check: Vec<u64>,
    /// [`subjects_version`] its themes were found with.
    #[serde(default)]
    subjects_check: u64,
    titles: Vec<SavedTitle>,
    unavailable: Vec<(bool, String, i64)>,
    /// How many titles TMDB has about the library's recurring subjects.
    #[serde(default)]
    subjects: Vec<SubjectFacts>,
}

#[derive(Serialize, Deserialize)]
struct SavedTitle {
    show: bool,
    at: i64,
    /// TMDB's id. Files from before it was kept don't have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_id: Option<u64>,
    id: String,
    title: String,
    plot: Vec<u64>,
    year: Option<u16>,
    genres: Vec<String>,
    rating: Option<f32>,
    popularity: Option<f64>,
    directors: Vec<String>,
    writers: Vec<String>,
    cast: Vec<String>,
    countries: Vec<String>,
    themes: Vec<String>,
}

fn kind_of(show: bool) -> ContentKind {
    if show {
        ContentKind::Show
    } else {
        ContentKind::Movie
    }
}

impl SavedTitle {
    fn new(kind: ContentKind, known: &Known) -> Self {
        let p = &known.profile;
        Self {
            show: kind == ContentKind::Show,
            at: known.at,
            source_id: known.source_id,
            id: p.imdb_id.clone(),
            title: p.title.clone(),
            plot: p.plot.words().to_vec(),
            year: p.year,
            genres: p.genres.clone(),
            rating: p.rating,
            popularity: p.popularity,
            directors: p.directors.clone(),
            writers: p.writers.clone(),
            cast: p.cast.clone(),
            countries: p.countries.clone(),
            themes: p.themes.clone(),
        }
    }

    /// `subjects_match`: its themes are the ones it would get now.
    fn into_known(self, plots_match: bool, subjects_match: bool) -> (Key, Known) {
        let key = (kind_of(self.show), self.id.clone());
        let profile = TitleProfile {
            imdb_id: self.id,
            title: self.title,
            plot: if plots_match {
                Plot::from_words(self.plot)
            } else {
                Plot::default()
            },
            year: self.year,
            genres: self.genres,
            rating: self.rating,
            popularity: self.popularity,
            directors: self.directors,
            writers: self.writers,
            cast: self.cast,
            countries: self.countries,
            themes: self.themes,
        };
        // Usable as it is, but looked up again soon.
        let at = if plots_match && subjects_match {
            self.at
        } else {
            0
        };
        (
            key,
            Known {
                at,
                source_id: self.source_id,
                profile: Arc::new(profile),
            },
        )
    }
}

/// How far the lookup of the user's library is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LibraryProgress {
    /// Titles whose details are known, so the picks can learn from them.
    pub known: usize,
    /// `known` plus the titles the catalog turned out not to have.
    pub checked: usize,
    /// Library titles that can shape the picks.
    pub total: usize,
}

/// A run worth showing, see [`Library::progress`].
struct Shown {
    generation: u64,
    wanted: Vec<Key>,
    /// Lookups are being answered.
    moving: bool,
}

struct Known {
    /// When the details were looked up, unix seconds.
    at: i64,
    /// The source's own id, once known.
    source_id: Option<u64>,
    profile: Arc<TitleProfile>,
}

#[derive(Default)]
struct State {
    /// Catalog generation the details belong to; `None` until loaded.
    generation: Option<u64>,
    /// Where they are saved. Not looked up again when saving: TMDB can refuse
    /// the token at any time, and the active source is another one then.
    file: Option<PathBuf>,
    known: HashMap<Key, Known>,
    /// Titles the catalog doesn't have, and when to ask again.
    unavailable: HashMap<Key, i64>,
    changed: bool,
}

pub(crate) struct Library {
    catalog: Arc<CatalogClient>,
    dir: Option<PathBuf>,
    pace: Duration,
    state: Mutex<State>,
    filling: AtomicBool,
    shown: Mutex<Option<Shown>>,
    /// Goes up whenever a run added titles.
    revision: AtomicU64,
}

/// Marks the run as over, also when it is cancelled.
struct Filling(Arc<Library>);

impl Drop for Filling {
    fn drop(&mut self) {
        if let Ok(mut shown) = self.0.shown.lock() {
            *shown = None;
        }
        self.0.filling.store(false, Ordering::Release);
    }
}

impl Library {
    pub(crate) fn new(catalog: Arc<CatalogClient>, dir: Option<PathBuf>) -> Self {
        Self {
            catalog,
            dir,
            pace: FILL_PACE,
            state: Mutex::new(State::default()),
            filling: AtomicBool::new(false),
            shown: Mutex::new(None),
            revision: AtomicU64::new(0),
        }
    }

    #[cfg(test)]
    pub(crate) fn without_pauses(self) -> Self {
        self.with_pace(Duration::ZERO)
    }

    #[cfg(test)]
    pub(crate) fn with_pace(mut self, pace: Duration) -> Self {
        self.pace = pace;
        self
    }

    #[cfg(test)]
    pub(crate) fn is_filling(&self) -> bool {
        self.filling.load(Ordering::Acquire)
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// How far a big lookup of new titles is; `None` when there is none, it is
    /// finished or the source doesn't answer.
    pub(crate) fn progress(&self) -> Option<LibraryProgress> {
        let shown = self.shown.lock().ok()?;
        let run = shown.as_ref().filter(|r| r.moving)?;
        let s = self.state.lock().ok()?;
        if s.generation != Some(run.generation) || self.catalog.generation() != run.generation {
            return None;
        }
        let known = run.wanted.iter().filter(|k| s.known.contains_key(k));
        let missing = run.wanted.iter().filter(|k| s.unavailable.contains_key(k));
        let known = known.count();
        let progress = LibraryProgress {
            known,
            checked: known + missing.count(),
            total: run.wanted.len(),
        };
        (progress.checked < progress.total).then_some(progress)
    }

    /// Says whether the active run is getting answers.
    fn set_moving(&self, moving: bool) {
        if let Ok(mut shown) = self.shown.lock()
            && let Some(run) = shown.as_mut()
        {
            run.moving = moving;
        }
    }

    /// The file for the active source. A custom catalog has none.
    fn file(&self) -> Option<PathBuf> {
        let name = match self.catalog.provider() {
            MetadataProvider::Tmdb => "library-tmdb.json",
            MetadataProvider::Cinemeta => "library-cinemeta.json",
            MetadataProvider::CustomCatalog if cfg!(test) => "library-custom.json",
            MetadataProvider::CustomCatalog => return None,
        };
        Some(self.dir.as_ref()?.join(name))
    }

    /// Reads the saved details of the active source, once per source change.
    pub(crate) async fn load(&self) {
        let generation = self.catalog.generation();
        if self
            .state
            .lock()
            .is_ok_and(|s| s.generation == Some(generation))
        {
            return;
        }
        let file = self.file();
        let saved = match file.clone() {
            Some(file) => tokio::task::spawn_blocking(move || read(&file))
                .await
                .ok()
                .flatten(),
            None => None,
        };
        let Ok(mut s) = self.state.lock() else { return };
        if s.generation == Some(generation) || self.catalog.generation() != generation {
            return;
        }
        // Details remembered while the file was read are newer than it.
        let newer = if s.generation.is_none() {
            std::mem::take(&mut s.known)
        } else {
            HashMap::new()
        };
        *s = State {
            generation: Some(generation),
            file,
            changed: !newer.is_empty(),
            ..State::default()
        };
        if let Some(saved) = saved {
            self.catalog.learn_subjects(&saved.subjects);
            let plots_match = saved.plot_check == Plot::new(PLOT_CHECK).words();
            let subjects_match = saved.subjects_check == subjects_version();
            s.known.extend(
                saved
                    .titles
                    .into_iter()
                    .take(MAX_TITLES)
                    .map(|t| t.into_known(plots_match, subjects_match)),
            );
            s.unavailable = saved
                .unavailable
                .into_iter()
                .map(|(show, id, until)| ((kind_of(show), id), until))
                .collect();
        }
        s.known.extend(newer);
        self.catalog.set_library_ids(
            s.known
                .iter()
                .filter_map(|((kind, id), k)| Some((*kind, id.clone(), k.source_id?))),
        );
    }

    /// Forgets what is in memory (the source changed). The file stays.
    pub(crate) fn clear(&self) {
        if let Ok(mut s) = self.state.lock() {
            *s = State::default();
        }
    }

    /// Forgets everything, the saved files included.
    pub(crate) fn delete(&self) {
        self.clear();
        self.catalog.set_library_ids([]);
        if let Some(dir) = &self.dir {
            for name in [
                "library-tmdb.json",
                "library-cinemeta.json",
                "library-custom.json",
            ] {
                let _ = std::fs::remove_file(dir.join(name));
            }
        }
    }

    pub(crate) fn get(&self, kind: ContentKind, id: &str) -> Option<Arc<TitleProfile>> {
        let s = self.state.lock().ok()?;
        s.known
            .get(&(kind, id.to_owned()))
            .map(|k| Arc::clone(&k.profile))
    }

    pub(crate) fn is_unavailable(&self, kind: ContentKind, id: &str) -> bool {
        self.state
            .lock()
            .is_ok_and(|s| s.unavailable.contains_key(&(kind, id.to_owned())))
    }

    pub(crate) fn remember(&self, kind: ContentKind, profile: &TitleProfile, now: i64) {
        let source_id = self.catalog.source_id(kind, &profile.imdb_id);
        if let Ok(mut s) = self.state.lock() {
            let key = (kind, profile.imdb_id.clone());
            if s.known.len() >= MAX_TITLES && !s.known.contains_key(&key) {
                return;
            }
            s.unavailable.remove(&key);
            s.changed = true;
            s.known.insert(
                key,
                Known {
                    at: now,
                    source_id,
                    profile: Arc::new(profile.clone()),
                },
            );
        }
    }

    /// Looks up the `wanted` titles that are missing or old in the background
    /// and forgets those no longer in the library (`keep`). Does nothing while
    /// a run is active.
    pub(crate) fn fill(self: &Arc<Self>, mut wanted: Vec<Key>, keep: &HashSet<Key>, now: i64) {
        let generation = self.catalog.generation();
        wanted.truncate(MAX_TITLES);
        let (missing, new) = {
            let Ok(mut s) = self.state.lock() else { return };
            if s.generation != Some(generation) {
                return;
            }
            let before = s.known.len() + s.unavailable.len();
            s.known.retain(|k, _| keep.contains(k));
            s.unavailable
                .retain(|k, until| keep.contains(k) && *until > now);
            s.changed |= s.known.len() + s.unavailable.len() != before;
            // An older file has no source ids; searches turn some up.
            let mut learned = false;
            for ((kind, id), k) in s.known.iter_mut().filter(|(_, k)| k.source_id.is_none()) {
                k.source_id = self.catalog.source_id(*kind, id);
                learned |= k.source_id.is_some();
            }
            s.changed |= learned;
            // Titles never looked up first, then those to refresh.
            let (mut missing, known): (Vec<&Key>, Vec<&Key>) = wanted
                .iter()
                .filter(|k| !s.unavailable.contains_key(*k))
                .partition(|k| !s.known.contains_key(*k));
            let new = missing.len();
            missing.extend(
                known
                    .into_iter()
                    .filter(|k| s.known.get(*k).is_some_and(|v| now - v.at > FRESH_SECS)),
            );
            (missing.into_iter().cloned().collect::<Vec<Key>>(), new)
        };
        if self.filling.swap(true, Ordering::AcqRel) {
            return;
        }
        let running = Filling(Arc::clone(self));
        if new >= SHOW_FROM
            && let Ok(mut shown) = self.shown.lock()
        {
            *shown = Some(Shown {
                generation,
                wanted: wanted.clone(),
                // Until the first answer, the app may just as well be offline.
                moving: false,
            });
        }
        tokio::spawn(async move {
            running.0.run(missing, wanted, generation, now).await;
        });
    }

    async fn run(self: &Arc<Self>, missing: Vec<Key>, wanted: Vec<Key>, generation: u64, now: i64) {
        let mut queue: VecDeque<(Key, u8)> = missing.into_iter().map(|k| (k, 1)).collect();
        let mut lookups = tokio::task::JoinSet::new();
        let (mut added, mut failures, mut retries) = (0usize, 0usize, 0usize);
        loop {
            while lookups.len() < FILL_CONCURRENCY && failures < MAX_FAILURES {
                let Some(((kind, id), tries)) = queue.pop_front() else {
                    break;
                };
                let catalog = Arc::clone(&self.catalog);
                lookups.spawn(async move {
                    let result = without_cache(catalog.profiled_title(kind, &id)).await;
                    (kind, id, tries, result)
                });
                tokio::time::sleep(self.pace).await;
            }
            let Some(done) = lookups.join_next().await else {
                // Everything answered: done, or offline for a while.
                if queue.is_empty() || retries >= MAX_RETRIES {
                    break;
                }
                retries += 1;
                failures = 0;
                let until = tokio::time::Instant::now() + RETRY_AFTER;
                while tokio::time::Instant::now() < until {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    if self.catalog.generation() != generation {
                        return;
                    }
                }
                continue;
            };
            if self.catalog.generation() != generation {
                return;
            }
            match done {
                Ok((kind, _, _, Ok(title))) => {
                    failures = 0;
                    added += 1;
                    self.remember(kind, &title.profile, now);
                }
                Ok((kind, id, tries, Err(e)))
                    if e.is_missing_title() || (e.is_unreadable() && tries >= MAX_TRIES) =>
                {
                    failures = 0;
                    if let Ok(mut s) = self.state.lock() {
                        s.unavailable.insert((kind, id), now + UNAVAILABLE_SECS);
                        s.changed = true;
                    }
                }
                Ok((kind, id, tries, Err(_))) => {
                    failures += 1;
                    if tries < MAX_TRIES {
                        queue.push_back(((kind, id), tries + 1));
                    }
                }
                Err(_) => failures += 1,
            }
            if failures == 0 || failures >= HIDE_AFTER {
                self.set_moving(failures == 0);
            }
            if added >= FILL_STEP {
                added = 0;
                self.save(generation).await;
                self.revision.fetch_add(1, Ordering::AcqRel);
            }
        }
        let counted = self.count_subjects(&wanted, generation).await;
        self.save(generation).await;
        if added > 0 || counted {
            self.revision.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// Looks up how common the subjects are that recur in a large library, to
    /// tell its own from the ones everybody watches. `true` if any was new.
    async fn count_subjects(&self, wanted: &[Key], generation: u64) -> bool {
        let mut queue = self.recurring(wanted).into_iter();
        let mut lookups = tokio::task::JoinSet::new();
        let (mut counted, mut failures) = (0usize, 0usize);
        loop {
            while lookups.len() < FILL_CONCURRENCY && failures < MAX_FAILURES {
                let Some((kind, theme, example)) = queue.next() else {
                    break;
                };
                if self.catalog.subject_counted(kind, &theme) {
                    continue;
                }
                let catalog = Arc::clone(&self.catalog);
                lookups.spawn(async move {
                    without_cache(catalog.count_subject(kind, &theme, &example)).await
                });
                tokio::time::sleep(self.pace).await;
            }
            let Some(done) = lookups.join_next().await else {
                break;
            };
            if self.catalog.generation() != generation {
                return false;
            }
            if !matches!(done, Ok(Ok(()))) {
                failures += 1;
                continue;
            }
            failures = 0;
            counted += 1;
            if let Ok(mut s) = self.state.lock() {
                s.changed = true;
            }
            if counted % SUBJECT_STEP == 0 {
                self.save(generation).await;
            }
        }
        counted > 0
    }

    /// The recurring subjects of the `wanted` titles, per kind, each with a
    /// title that has it.
    fn recurring(&self, wanted: &[Key]) -> Vec<(ContentKind, String, String)> {
        let Ok(s) = self.state.lock() else {
            return Vec::new();
        };
        let mut subjects = Vec::new();
        for kind in [ContentKind::Movie, ContentKind::Show] {
            let profiles = || {
                wanted
                    .iter()
                    .filter(|k| k.0 == kind)
                    .filter_map(|k| s.known.get(k))
                    .map(|k| k.profile.as_ref())
            };
            let mut examples: HashMap<&str, &str> = HashMap::new();
            for p in profiles() {
                for t in &p.themes {
                    examples.entry(t).or_insert(&p.imdb_id);
                }
            }
            for t in recurring_themes(profiles().map(|p| p.themes.as_slice())) {
                subjects.push((kind, t.to_owned(), examples[t].to_owned()));
            }
        }
        subjects
    }

    async fn save(&self, generation: u64) {
        let (file, library): (PathBuf, Vec<Key>) = match self.state.lock() {
            Ok(s) if s.generation == Some(generation) => match &s.file {
                Some(file) => (file.clone(), s.known.keys().cloned().collect()),
                None => return,
            },
            _ => return,
        };
        // Of every subject, not only the counted ones: how much a keyword
        // tells must not depend on what else this run has looked up.
        let mut subjects = Vec::new();
        for kind in [ContentKind::Movie, ContentKind::Show] {
            let themes: BTreeSet<String> = match self.state.lock() {
                Ok(s) => library
                    .iter()
                    .filter(|k| k.0 == kind)
                    .filter_map(|k| s.known.get(k))
                    .flat_map(|k| k.profile.themes.iter().cloned())
                    .collect(),
                Err(_) => return,
            };
            subjects.extend(self.catalog.subject_facts(kind, themes.iter()));
        }
        let saved = {
            let Ok(mut s) = self.state.lock() else { return };
            if !s.changed || s.generation != Some(generation) {
                return;
            }
            s.changed = false;
            let mut titles: Vec<SavedTitle> = s
                .known
                .iter()
                .map(|((kind, _), k)| SavedTitle::new(*kind, k))
                .collect();
            titles.sort_unstable_by(|a, b| a.id.cmp(&b.id));
            SavedFile {
                format: FORMAT,
                plot_check: Plot::new(PLOT_CHECK).words().to_vec(),
                subjects_check: subjects_version(),
                titles,
                unavailable: s
                    .unavailable
                    .iter()
                    .map(|((kind, id), until)| (*kind == ContentKind::Show, id.clone(), *until))
                    .collect(),
                subjects,
            }
        };
        let written = tokio::task::spawn_blocking(move || write(&file, &saved)).await;
        if !matches!(written, Ok(Ok(()))) {
            tracing::debug!("library details not saved; trying again later");
            if let Ok(mut s) = self.state.lock() {
                s.changed = true;
            }
        }
    }
}

fn read(file: &Path) -> Option<SavedFile> {
    let saved: SavedFile = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    (saved.format == FORMAT).then_some(saved)
}

/// Writes next to the file and renames, so a crash never leaves half a file.
fn write(file: &Path, saved: &SavedFile) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(saved)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, file).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}
