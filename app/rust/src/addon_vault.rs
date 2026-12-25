//! Addon addresses in the account secret storage: they can carry a personal key.

use phoenix_secrets::SecretStore;
use phoenix_store::{AddonLists, AddonVault, JsonFileStore, StoreError};
use std::sync::Arc;

/// Secret with the addresses of all installed addons, as JSON.
const ADDONS_KEY: &str = "sources.addons";

struct SecretVault(Arc<dyn SecretStore>);

impl std::fmt::Debug for SecretVault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretVault")
    }
}

impl AddonVault for SecretVault {
    fn load(&self) -> Result<Option<AddonLists>, StoreError> {
        let saved = self
            .0
            .get(ADDONS_KEY)
            .map_err(|e| StoreError::Addons(e.to_string()))?;
        // A damaged entry holds nothing worth keeping: the next save replaces it.
        Ok(saved.and_then(|json| serde_json::from_str(&json).ok()))
    }

    fn save(&self, lists: &AddonLists) -> Result<(), StoreError> {
        self.0
            .set(ADDONS_KEY, &serde_json::to_string(lists)?)
            .map_err(|e| StoreError::Addons(e.to_string()))
    }
}

/// Keeps the addon addresses of `store` in `secrets`, unless those are only in
/// memory: then the state file stays the only lasting copy.
pub(crate) fn keep_addons_secret(store: &mut JsonFileStore, secrets: Arc<dyn SecretStore>) {
    if secrets.is_persistent() {
        store.keep_addons_in(Arc::new(SecretVault(secrets)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_secrets::{FileSecretStore, MemorySecretStore};
    use phoenix_store::AppStore;
    use std::path::{Path, PathBuf};

    const KEYED: &str = "https://a.example.test/key=0123abc";

    fn old_profile(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("phoenix-addon-vault-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let json = serde_json::json!({"settings": {"stream_addons": [KEYED]}});
        std::fs::write(dir.join("state.json"), json.to_string()).unwrap();
        dir
    }

    fn start(dir: &Path, secrets: Arc<dyn SecretStore>) -> JsonFileStore {
        let mut store = JsonFileStore::open(dir.join("state.json")).unwrap();
        keep_addons_secret(&mut store, secrets);
        store
    }

    #[test]
    fn addon_addresses_move_to_the_secret_storage() {
        let dir = old_profile("moves");
        for _ in 0..2 {
            let secrets = FileSecretStore::open(dir.join("secrets.json")).unwrap();
            let store = start(&dir, Arc::new(secrets));
            assert_eq!(store.load_settings().stream_addons, [KEYED]);
        }
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
        assert!(!read("state.json").contains("0123abc"));
        assert!(read("secrets.json").contains("0123abc"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Test profiles, and a secrets file that can't be opened: what is in memory
    /// only is gone after this run.
    #[test]
    fn storage_that_forgets_at_exit_never_gets_the_only_copy() {
        let dir = old_profile("memory");
        for _ in 0..2 {
            let store = start(&dir, Arc::new(MemorySecretStore::default()));
            assert_eq!(store.load_settings().stream_addons, [KEYED]);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_entry_is_replaced() {
        let dir = old_profile("damaged");
        let secrets = Arc::new(FileSecretStore::open(dir.join("secrets.json")).unwrap());
        secrets.set(ADDONS_KEY, "{not json").unwrap();
        for _ in 0..2 {
            let store = start(&dir, secrets.clone());
            assert_eq!(store.load_settings().stream_addons, [KEYED]);
        }
        let state = std::fs::read_to_string(dir.join("state.json")).unwrap();
        assert!(!state.contains("0123abc"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The whole move with the real Credential Manager, under a service of its own:
    /// `cargo test -p phoenix_bridge windows_keeps_addons -- --ignored`
    #[cfg(windows)]
    #[test]
    #[ignore = "writes to the real Credential Manager"]
    fn windows_keeps_addons_with_long_addresses() {
        use phoenix_secrets::{KeyringSecretStore, SplitSecretStore};
        let dir = old_profile("windows");
        let service = format!("Phoenix Player test {}", std::process::id());
        let secrets = || SplitSecretStore::for_keyring(KeyringSecretStore::new(service.clone()));
        let long = format!("https://b.example.test/{}", "0123abc".repeat(400));
        let first = start(&dir, Arc::new(secrets()));
        let mut settings = first.load_settings();
        settings.stream_addons.push(long.clone());
        let saved = first.save_settings(settings);
        let found = start(&dir, Arc::new(secrets()))
            .load_settings()
            .stream_addons;
        secrets().delete(ADDONS_KEY).unwrap();
        saved.unwrap();
        assert_eq!(found, [KEYED.to_owned(), long]);
        let state = std::fs::read_to_string(dir.join("state.json")).unwrap();
        assert!(!state.contains("0123abc"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
