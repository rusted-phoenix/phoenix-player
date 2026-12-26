//! The titles the search answers from while someone types: a list per metadata
//! source, loaded in the background and kept on the device. Nothing typed
//! leaves it.

mod list;
mod load;
mod matching;

pub(crate) use list::Kept;
pub use list::{Fit, FoundTitle, FoundTitles, ListedTitle, matching_titles};
pub(crate) use list::{missing, rate};
pub(crate) use load::{CINEMETA_FEED, Pace, tmdb_fame};
pub use matching::fold as fold_title;

use list::Index;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Whose titles a list has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    Tmdb,
    Cinemeta,
}

impl Source {
    fn file(self) -> &'static str {
        match self {
            Self::Tmdb => "tmdb.json",
            Self::Cinemeta => "cinemeta.json",
        }
    }
}

/// The list read last, ready to be searched.
#[derive(Debug)]
struct Ready {
    source: Source,
    revision: u64,
    index: Arc<Index>,
}

/// The title lists on this device.
#[derive(Debug)]
pub(crate) struct TitleLists {
    /// Where they are kept. Without a folder there are none.
    dir: Option<PathBuf>,
    /// Loading waits, because a video plays.
    paused: AtomicBool,
    /// Goes up with every saved change.
    revision: AtomicU64,
    ready: Mutex<Option<Ready>>,
    /// Held by the one load that runs.
    loading: tokio::sync::Mutex<()>,
}

impl TitleLists {
    /// Lists kept in `<cache_dir>/titles`.
    pub(crate) fn new(cache_dir: Option<&Path>) -> Self {
        Self {
            dir: cache_dir.map(|d| d.join("titles")),
            paused: AtomicBool::new(false),
            revision: AtomicU64::new(0),
            ready: Mutex::new(None),
            loading: tokio::sync::Mutex::new(()),
        }
    }

    /// Lets loading wait, or go on.
    pub(crate) fn pause(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    /// What is kept of `source`; nothing when it was never loaded or the file
    /// can't be read.
    fn read(&self, source: Source) -> Kept {
        self.dir
            .as_ref()
            .and_then(|dir| std::fs::read(dir.join(source.file())).ok())
            .and_then(|bytes| Kept::parse(&bytes))
            .unwrap_or_default()
    }

    /// Keeps `kept`, whole or not at all.
    async fn write(&self, source: Source, kept: &Kept) {
        let Some(dir) = self.dir.clone() else { return };
        let Ok(bytes) = serde_json::to_vec(kept) else {
            return;
        };
        let written = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&dir)?;
            let part = dir.join(format!("{}.part", source.file()));
            std::fs::write(&part, bytes)?;
            std::fs::rename(part, dir.join(source.file()))
        })
        .await;
        if matches!(written, Ok(Ok(()))) {
            self.revision.fetch_add(1, Ordering::AcqRel);
        } else {
            tracing::warn!(target: "phoenix_diag::catalog::storage_io", "title list not saved");
        }
    }

    /// The list of `source`, read again only after it changed. Reads a file:
    /// not for async code.
    fn index(&self, source: Source) -> Arc<Index> {
        let revision = self.revision.load(Ordering::Acquire);
        let Ok(mut ready) = self.ready.lock() else {
            return Arc::default();
        };
        if let Some(r) = ready.as_ref()
            && r.source == source
            && r.revision == revision
        {
            return Arc::clone(&r.index);
        }
        let index = Arc::new(self.read(source).into_index());
        *ready = Some(Ready {
            source,
            revision,
            index: Arc::clone(&index),
        });
        index
    }

    /// The titles that fit `text`, best first, at most `limit` of each kind.
    pub(crate) fn search(&self, source: Source, text: &str, limit: usize) -> FoundTitles {
        self.index(source).search(text, limit)
    }
}
