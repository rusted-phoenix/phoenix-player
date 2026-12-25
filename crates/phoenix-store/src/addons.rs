//! Addon addresses, kept apart from the other settings.
//!
//! An address can carry a personal key in its path, so the app gives the store an
//! [`AddonVault`] (its secret storage) for them. The state file then holds the
//! standard lists in their place, which is also what an older version finds.

use crate::{DEFAULT_SUBTITLE_ADDON, JsonFileStore, StoreData, StoreError, StoredSettings};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The addresses of the installed addons.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddonLists {
    /// Stream addons ([`StoredSettings::stream_addons`]).
    pub stream: Vec<String>,
    /// Subtitle addons ([`StoredSettings::subtitle_addons`]).
    pub subtitles: Vec<String>,
}

/// Safe storage for the addresses of the installed addons.
pub trait AddonVault: std::fmt::Debug + Send + Sync {
    /// The saved lists, or `None` if none were ever saved.
    fn load(&self) -> Result<Option<AddonLists>, StoreError>;
    /// Replaces the saved lists.
    fn save(&self, lists: &AddonLists) -> Result<(), StoreError>;
}

impl AddonLists {
    pub(crate) fn of(settings: &StoredSettings) -> Self {
        Self {
            stream: settings.stream_addons.clone(),
            subtitles: settings.subtitle_addons.clone(),
        }
    }

    fn put_into(self, settings: &mut StoredSettings) {
        settings.stream_addons = self.stream;
        settings.subtitle_addons = self.subtitles;
    }

    /// What the state file says instead of the real lists.
    fn stand_in() -> Self {
        Self::of(&StoredSettings::default())
    }

    /// Adds what `file` has on top. The default subtitle addon doesn't count: an
    /// older version, or a new file, puts it there without the user.
    fn join(&mut self, file: Self) {
        let add = |list: &mut Vec<String>, more: Vec<String>| {
            for url in more {
                if !list.contains(&url) {
                    list.push(url);
                }
            }
        };
        add(&mut self.stream, file.stream);
        let mut subtitles = file.subtitles;
        subtitles.retain(|url| url != DEFAULT_SUBTITLE_ADDON);
        add(&mut self.subtitles, subtitles);
    }
}

/// The content of the state file: `data`, without the addon addresses if they
/// are in the vault.
pub(crate) fn file_bytes(data: &mut StoreData) -> Result<Vec<u8>, serde_json::Error> {
    if !data.addons_moved {
        return serde_json::to_vec(data);
    }
    let lists = AddonLists::of(&data.settings);
    AddonLists::stand_in().put_into(&mut data.settings);
    // A 1.x leftover nothing reads any more.
    data.settings.custom_catalog_addon = None;
    let bytes = serde_json::to_vec(data);
    lists.put_into(&mut data.settings);
    bytes
}

impl JsonFileStore {
    /// Keeps the addon addresses in `vault` from now on instead of the state file,
    /// and moves the ones in the file there. Call it right after [`Self::open`].
    ///
    /// They leave the file only once the vault gives them back. With a vault that
    /// can't be used, this run goes on with what the file has, and what the user
    /// adds is joined with the saved lists at the next start that can read them.
    pub fn keep_addons_in(&mut self, vault: Arc<dyn AddonVault>) {
        if self.move_addons(vault.as_ref()).is_ok() {
            self.vault = Some(vault);
        } else {
            tracing::warn!(
                target: "phoenix_diag::storage.credentials::storage_io",
                "addon addresses not in the credential storage"
            );
        }
    }

    fn move_addons(&self, vault: &dyn AddonVault) -> Result<(), StoreError> {
        let saved = vault.load()?;
        let _io = self.io_lock.lock().map_err(|_| StoreError::Lock)?;
        let mut next = self.state.read().map_err(|_| StoreError::Lock)?.clone();
        if next.addons_moved {
            if let Some(lists) = saved {
                lists.put_into(&mut next.settings);
            }
            *self.state.write().map_err(|_| StoreError::Lock)? = next;
            return Ok(());
        }
        let in_file = AddonLists::of(&next.settings);
        let lists = match saved.clone() {
            Some(mut lists) => {
                lists.join(in_file);
                lists
            }
            None => in_file,
        };
        if saved.as_ref() != Some(&lists) {
            vault.save(&lists)?;
            if vault.load()?.as_ref() != Some(&lists) {
                return Err(StoreError::Addons("not kept".into()));
            }
        }
        lists.put_into(&mut next.settings);
        next.addons_moved = true;
        // If the file can't be written now, it keeps its copy until the next save.
        let _ = self.persist_bytes(&file_bytes(&mut next)?);
        *self.state.write().map_err(|_| StoreError::Lock)? = next;
        Ok(())
    }

    /// Saves changed settings. Changed addon lists go to the vault first; without
    /// a usable one they stay in the file.
    pub(crate) fn save_settings_apart(&self, settings: StoredSettings) -> Result<(), StoreError> {
        let _io = self.io_lock.lock().map_err(|_| StoreError::Lock)?;
        let mut next = self.state.read().map_err(|_| StoreError::Lock)?.clone();
        if next.settings == settings {
            return Ok(());
        }
        let before = AddonLists::of(&next.settings);
        let lists = AddonLists::of(&settings);
        next.settings = settings;
        let changed = lists != before;
        if changed {
            match &self.vault {
                Some(vault) => vault.save(&lists)?,
                None => next.addons_moved = false,
            }
        }
        let written = file_bytes(&mut next)
            .map_err(StoreError::from)
            .and_then(|bytes| self.persist_bytes(&bytes));
        if let Err(e) = written {
            if let Some(vault) = self.vault.as_ref().filter(|_| changed) {
                let _ = vault.save(&before);
            }
            return Err(e);
        }
        *self.state.write().map_err(|_| StoreError::Lock)? = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::AppStore;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    const KEYED: &str = "https://a.example.test/key=0123abc";
    const OTHER: &str = "https://b.example.test";
    const SUBS: &str = "https://subs.example.test/key=0123abc";

    #[derive(Debug, Default)]
    struct Vault {
        lists: Mutex<Option<AddonLists>>,
        unreadable: AtomicBool,
        read_only: AtomicBool,
        /// Says it saved but keeps nothing.
        forgets: AtomicBool,
    }

    impl AddonVault for Vault {
        fn load(&self) -> Result<Option<AddonLists>, StoreError> {
            if self.unreadable.load(Ordering::Relaxed) {
                return Err(StoreError::Addons("unreadable".into()));
            }
            Ok(self.lists.lock().unwrap().clone())
        }
        fn save(&self, lists: &AddonLists) -> Result<(), StoreError> {
            if self.unreadable.load(Ordering::Relaxed) || self.read_only.load(Ordering::Relaxed) {
                return Err(StoreError::Addons("read only".into()));
            }
            if !self.forgets.load(Ordering::Relaxed) {
                *self.lists.lock().unwrap() = Some(lists.clone());
            }
            Ok(())
        }
    }

    /// A folder with a state file as 2.0.0 leaves it: both lists in it.
    struct Profile {
        dir: PathBuf,
        vault: Arc<Vault>,
    }

    impl Profile {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "phoenix-store-addons-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self {
                dir,
                vault: Arc::default(),
            }
        }

        fn with_old_file(name: &str) -> Self {
            let p = Self::new(name);
            p.write_as_2_0(&[KEYED], &[SUBS]);
            p
        }

        fn file(&self) -> PathBuf {
            self.dir.join("state.json")
        }

        /// What 2.0.0 writes: it knows nothing of the vault and drops keys it
        /// doesn't know.
        fn write_as_2_0(&self, stream: &[&str], subtitles: &[&str]) {
            let json = serde_json::json!({"settings": {
                "stream_addons": stream,
                "subtitle_addons": subtitles,
                "custom_catalog_addon": "https://catalog.example.test/key=0123abc",
                "subtitle_scale_pct": 125,
            }});
            std::fs::write(self.file(), json.to_string()).unwrap();
        }

        /// A start of the app.
        fn open(&self) -> JsonFileStore {
            let mut store = JsonFileStore::open(self.file()).unwrap();
            store.keep_addons_in(self.vault.clone());
            store
        }

        fn text(&self) -> String {
            std::fs::read_to_string(self.file()).unwrap()
        }
    }

    impl Drop for Profile {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn lists(store: &JsonFileStore) -> (Vec<String>, Vec<String>) {
        let s = store.load_settings();
        (s.stream_addons, s.subtitle_addons)
    }

    fn owned(urls: &[&str]) -> Vec<String> {
        urls.iter().map(|u| (*u).to_owned()).collect()
    }

    fn change(
        store: &JsonFileStore,
        edit: impl FnOnce(&mut StoredSettings),
    ) -> Result<(), StoreError> {
        let mut s = store.load_settings();
        edit(&mut s);
        store.save_settings(s)
    }

    #[test]
    fn addresses_leave_the_file_and_stay_installed() {
        let p = Profile::with_old_file("move");
        let store = p.open();
        assert_eq!(lists(&store), (owned(&[KEYED]), owned(&[SUBS])));
        assert!(!p.text().contains("0123abc"), "{}", p.text());
        assert_eq!(store.load_settings().subtitle_scale_pct, 125);
        let again = p.open();
        assert_eq!(lists(&again), (owned(&[KEYED]), owned(&[SUBS])));
        assert_eq!(again.load_settings().subtitle_scale_pct, 125);
    }

    #[test]
    fn later_saves_keep_them_out_of_the_file() {
        let p = Profile::new("later");
        let store = p.open();
        change(&store, |s| s.stream_addons.push(KEYED.into())).unwrap();
        change(&store, |s| s.subtitle_scale_pct = 150).unwrap();
        store.set_new_episodes_hidden("tt1", true).unwrap();
        assert!(!p.text().contains("0123abc"), "{}", p.text());
        let again = p.open();
        assert_eq!(
            lists(&again),
            (owned(&[KEYED]), owned(&[DEFAULT_SUBTITLE_ADDON]))
        );
        assert_eq!(again.load_settings().subtitle_scale_pct, 150);
    }

    #[test]
    fn removing_every_addon_lasts() {
        let p = Profile::with_old_file("remove");
        change(&p.open(), |s| {
            s.stream_addons.clear();
            s.subtitle_addons.clear();
        })
        .unwrap();
        assert_eq!(lists(&p.open()), (vec![], vec![]));
    }

    #[test]
    fn a_vault_that_does_not_keep_them_leaves_the_file_alone() {
        type Broken = fn(&Vault) -> &AtomicBool;
        let ways: [(&str, Broken); 3] = [
            ("unreadable", |v| &v.unreadable),
            ("read-only", |v| &v.read_only),
            ("forgets", |v| &v.forgets),
        ];
        for (name, broken) in ways {
            let p = Profile::with_old_file(name);
            broken(&p.vault).store(true, Ordering::Relaxed);
            let store = p.open();
            assert_eq!(lists(&store), (owned(&[KEYED]), owned(&[SUBS])), "{name}");
            // Still usable, and the file is still the only copy.
            change(&store, |s| s.stream_addons.push(OTHER.into())).unwrap();
            let both = (owned(&[KEYED, OTHER]), owned(&[SUBS]));
            assert_eq!(lists(&p.open()), both, "{name}");
            broken(&p.vault).store(false, Ordering::Relaxed);
            assert_eq!(lists(&p.open()), both, "{name}");
            assert!(!p.text().contains("0123abc"), "{name}");
        }
    }

    #[test]
    fn a_start_that_cannot_read_the_vault_loses_nothing() {
        let p = Profile::with_old_file("locked");
        drop(p.open());
        p.vault.unreadable.store(true, Ordering::Relaxed);
        change(&p.open(), |s| s.subtitle_scale_pct = 150).unwrap();
        p.vault.unreadable.store(false, Ordering::Relaxed);
        let store = p.open();
        assert_eq!(lists(&store), (owned(&[KEYED]), owned(&[SUBS])));
        assert_eq!(store.load_settings().subtitle_scale_pct, 150);
    }

    #[test]
    fn an_addon_added_while_the_vault_was_unreadable_joins_the_others() {
        let p = Profile::with_old_file("added-locked");
        drop(p.open());
        p.vault.unreadable.store(true, Ordering::Relaxed);
        change(&p.open(), |s| s.stream_addons.push(OTHER.into())).unwrap();
        assert_eq!(lists(&p.open()).0, owned(&[OTHER]), "kept until then");
        p.vault.unreadable.store(false, Ordering::Relaxed);
        assert_eq!(
            lists(&p.open()),
            (owned(&[KEYED, OTHER]), owned(&[SUBS])),
            "the default subtitle addon was never removed or added by the user"
        );
        assert!(!p.text().contains(OTHER));
    }

    #[test]
    fn going_back_to_2_0_and_forward_again_keeps_both_sets() {
        let p = Profile::with_old_file("downgrade");
        drop(p.open());
        // What 2.0.0 sees: no stream addons, the standard subtitles.
        let old = JsonFileStore::open(p.file()).unwrap();
        assert_eq!(lists(&old), (vec![], owned(&[DEFAULT_SUBTITLE_ADDON])));
        p.write_as_2_0(&[OTHER, KEYED], &[DEFAULT_SUBTITLE_ADDON]);
        assert_eq!(
            lists(&p.open()),
            (owned(&[KEYED, OTHER]), owned(&[SUBS])),
            "2.0.0 put the default there itself"
        );
        assert!(!p.text().contains("0123abc"));
    }

    #[test]
    fn an_unreadable_state_file_does_not_take_the_addons_with_it() {
        let p = Profile::with_old_file("corrupt");
        drop(p.open());
        std::fs::write(p.file(), "{not json").unwrap();
        assert_eq!(lists(&p.open()), (owned(&[KEYED]), owned(&[SUBS])));
    }

    #[test]
    fn a_change_the_vault_refuses_is_reported_and_can_be_retried() {
        let p = Profile::with_old_file("refused");
        let store = p.open();
        p.vault.read_only.store(true, Ordering::Relaxed);
        let add = |s: &mut StoredSettings| s.stream_addons.push(OTHER.into());
        assert!(change(&store, add).is_err());
        assert_eq!(lists(&store).0, owned(&[KEYED]));
        change(&store, |s| s.subtitle_scale_pct = 150).unwrap();
        p.vault.read_only.store(false, Ordering::Relaxed);
        change(&store, add).unwrap();
        assert_eq!(lists(&p.open()).0, owned(&[KEYED, OTHER]));
    }

    #[test]
    fn a_change_the_file_refuses_changes_nothing() {
        let p = Profile::with_old_file("file-refused");
        let store = p.open();
        std::fs::remove_file(p.file()).unwrap();
        std::fs::create_dir(p.file()).unwrap();
        assert!(change(&store, |s| s.stream_addons.push(OTHER.into())).is_err());
        assert_eq!(lists(&store).0, owned(&[KEYED]));
        std::fs::remove_dir(p.file()).unwrap();
        assert_eq!(lists(&p.open()).0, owned(&[KEYED]));
    }
}
