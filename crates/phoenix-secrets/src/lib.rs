//! Secret storage for account credentials (Trakt tokens, OpenSubtitles login) and
//! addon addresses, which can carry a personal key.
//!
//! Secrets never go into `phoenix_state.json`: [`KeyringSecretStore`] keeps
//! them in the OS keychain (Windows Credential Manager, iOS Keychain).
//! [`FileSecretStore`] is a separate owner-only file inside the app's private
//! sandbox: on Android, which `keyring` has no backend for, and on macOS, where
//! the ad-hoc signed app would otherwise be asked for keychain access after
//! every update (ADR 0031; [`move_secrets`] takes old keychain items over once).
//! [`SplitSecretStore`] keeps values that are too long for one keychain entry.
//! [`MemorySecretStore`] is for tests.

mod split;

pub use split::SplitSecretStore;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Errors from a secret store.
#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    /// The OS keychain rejected the operation.
    #[error("keychain error: {0}")]
    Keychain(String),
    /// Reading or writing the secrets file failed.
    #[error("secrets file error: {0}")]
    File(String),
    /// Internal lock was poisoned.
    #[error("secret store lock poisoned")]
    Lock,
}

/// Key/value store for small secrets, addressed by a stable `key`
/// (e.g. `"trakt.tokens"`).
pub trait SecretStore: Send + Sync {
    /// Returns the secret for `key`, or `None` if it was never set / was deleted.
    fn get(&self, key: &str) -> Result<Option<String>, SecretError>;
    /// Creates or replaces the secret for `key`.
    fn set(&self, key: &str, value: &str) -> Result<(), SecretError>;
    /// Deletes the secret for `key` (no error if absent).
    fn delete(&self, key: &str) -> Result<(), SecretError>;
    /// Whether secrets are still there at the next start of the app.
    fn is_persistent(&self) -> bool {
        true
    }
}

/// OS keychain store. Each key becomes one credential under `service`.
#[derive(Debug, Clone)]
pub struct KeyringSecretStore {
    service: String,
}

impl KeyringSecretStore {
    /// Creates a store whose credentials are grouped under `service`
    /// (e.g. `"Phoenix Player"`).
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, key: &str) -> Result<keyring::Entry, SecretError> {
        keyring::Entry::new(&self.service, key).map_err(|e| SecretError::Keychain(e.to_string()))
    }
}

impl SecretStore for KeyringSecretStore {
    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        match self.entry(key)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(SecretError::Keychain(e.to_string())),
        }
    }

    fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
        self.entry(key)?
            .set_password(value)
            .map_err(|e| SecretError::Keychain(e.to_string()))
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(SecretError::Keychain(e.to_string())),
        }
    }
}

/// File-backed store for Android (no keychain backend) and macOS (ADR 0031).
///
/// All secrets live in one JSON object at `path`, which must be inside the
/// app's private data directory (per-app sandbox; other apps can't read it
/// without root). Writes are atomic (temp file + rename) and the file is
/// owner-only (`0600`) on Unix. Not encrypted: the sandbox is the boundary.
#[derive(Debug)]
pub struct FileSecretStore {
    path: PathBuf,
    map: Mutex<BTreeMap<String, String>>,
}

impl FileSecretStore {
    /// Opens (or lazily creates) the secrets file at `path`.
    ///
    /// A missing file is an empty store. An unreadable or corrupt file is an
    /// error rather than silently starting empty and overwriting it later.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, SecretError> {
        let path = path.into();
        let map = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| SecretError::File(format!("{}: {e}", path.display())))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(SecretError::File(format!("{}: {e}", path.display()))),
        };
        Ok(Self {
            path,
            map: Mutex::new(map),
        })
    }

    /// Writes the file now, even with nothing in it, so its existence records
    /// that the store was set up (used to move keychain items only once).
    pub fn save(&self) -> Result<(), SecretError> {
        let map = self.map.lock().map_err(|_| SecretError::Lock)?;
        self.persist(&map)
    }

    fn persist(&self, map: &BTreeMap<String, String>) -> Result<(), SecretError> {
        let bytes = serde_json::to_vec(map).map_err(|e| SecretError::File(e.to_string()))?;
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| SecretError::File(e.to_string()))?;
        }
        let tmp = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        write_private(&tmp, &bytes).map_err(|e| SecretError::File(e.to_string()))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            SecretError::File(e.to_string())
        })
    }

    fn update(&self, edit: impl FnOnce(&mut BTreeMap<String, String>)) -> Result<(), SecretError> {
        let mut map = self.map.lock().map_err(|_| SecretError::Lock)?;
        let mut next = map.clone();
        edit(&mut next);
        if next == *map {
            return Ok(());
        }
        self.persist(&next)?;
        *map = next;
        Ok(())
    }
}

/// Writes `bytes` to a new file readable only by its owner (Unix `0600`).
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

impl SecretStore for FileSecretStore {
    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        Ok(self
            .map
            .lock()
            .map_err(|_| SecretError::Lock)?
            .get(key)
            .cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
        self.update(|m| {
            m.insert(key.to_owned(), value.to_owned());
        })
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.update(|m| {
            m.remove(key);
        })
    }
}

/// Moves the secrets named in `keys` from `from` into `to`, then deletes them
/// from `from`. A value `to` already has is kept (and the old copy still
/// deleted). Best effort: a key that can't be read (e.g. the user declined the
/// keychain prompt) is skipped and left where it is, so one refusal doesn't
/// stop the others. Returns how many secrets were copied.
pub fn move_secrets(from: &dyn SecretStore, to: &dyn SecretStore, keys: &[&str]) -> usize {
    let mut moved = 0;
    for &key in keys {
        let value = match from.get(key) {
            Ok(Some(v)) => v,
            Ok(None) => continue,
            Err(e) => {
                tracing::warn!(key, error = %e, "couldn't read old secret; skipped");
                continue;
            }
        };
        match to.get(key) {
            Ok(Some(_)) => {}
            Ok(None) => match to.set(key, &value) {
                Ok(()) => moved += 1,
                Err(e) => {
                    tracing::warn!(key, error = %e, "couldn't copy secret; old copy kept");
                    continue;
                }
            },
            Err(e) => {
                tracing::warn!(key, error = %e, "couldn't check new store; old copy kept");
                continue;
            }
        }
        if let Err(e) = from.delete(key) {
            tracing::warn!(key, error = %e, "couldn't delete old copy of secret");
        }
    }
    moved
}

/// In-memory store: tests, and when the real one can't be opened.
#[derive(Debug, Default)]
pub struct MemorySecretStore {
    map: Mutex<HashMap<String, String>>,
}

impl SecretStore for MemorySecretStore {
    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        Ok(self
            .map
            .lock()
            .map_err(|_| SecretError::Lock)?
            .get(key)
            .cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
        self.map
            .lock()
            .map_err(|_| SecretError::Lock)?
            .insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.map.lock().map_err(|_| SecretError::Lock)?.remove(key);
        Ok(())
    }

    fn is_persistent(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn memory_store_round_trip() {
        let s = MemorySecretStore::default();
        assert_eq!(s.get("k").unwrap(), None);
        s.set("k", "v1").unwrap();
        s.set("k", "v2").unwrap();
        assert_eq!(s.get("k").unwrap().as_deref(), Some("v2"));
        s.delete("k").unwrap();
        s.delete("k").unwrap();
        assert_eq!(s.get("k").unwrap(), None);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-secrets-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Regression: Android has no `keyring` backend, so secrets went to an
    /// in-memory mock and were lost on restart. The file store must survive
    /// a reopen.
    #[test]
    fn file_store_survives_reopen() {
        let dir = temp_dir("reopen");
        let path = dir.join("nested").join("secrets.json");
        {
            let s = FileSecretStore::open(&path).unwrap();
            assert_eq!(s.get("trakt.tokens").unwrap(), None);
            s.set("trakt.tokens", "t1").unwrap();
            s.set("opensubtitles.login", "u:p").unwrap();
            s.delete("opensubtitles.login").unwrap();
        }
        let s = FileSecretStore::open(&path).unwrap();
        assert_eq!(s.get("trakt.tokens").unwrap().as_deref(), Some("t1"));
        assert_eq!(s.get("opensubtitles.login").unwrap(), None);
        // No temp files left behind.
        let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn file_store_rejects_corrupt_file_instead_of_wiping_it() {
        let dir = temp_dir("corrupt");
        let path = dir.join("secrets.json");
        std::fs::write(&path, b"{not json").unwrap();
        assert!(matches!(
            FileSecretStore::open(&path),
            Err(SecretError::File(_))
        ));
        assert_eq!(std::fs::read(&path).unwrap(), b"{not json");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn file_store_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("perms");
        let path = dir.join("secrets.json");
        FileSecretStore::open(&path).unwrap().set("k", "v").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn file_store_save_creates_empty_file() {
        let dir = temp_dir("save");
        let path = dir.join("secrets.json");
        let s = FileSecretStore::open(&path).unwrap();
        assert!(!path.exists());
        s.save().unwrap();
        assert!(path.exists());
        assert_eq!(
            FileSecretStore::open(&path).unwrap().get("k").unwrap(),
            None
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A store whose reads of one key fail, like a declined keychain prompt.
    struct Refusing {
        inner: MemorySecretStore,
        refused: &'static str,
    }

    impl SecretStore for Refusing {
        fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
            if key == self.refused {
                return Err(SecretError::Keychain("user canceled".into()));
            }
            self.inner.get(key)
        }
        fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
            self.inner.set(key, value)
        }
        fn delete(&self, key: &str) -> Result<(), SecretError> {
            self.inner.delete(key)
        }
    }

    /// Regression: the ad-hoc signed macOS app asked for keychain access after
    /// every update. Its secrets now live in a file; the old keychain items are
    /// moved over once, and a declined prompt must not stop the rest.
    #[test]
    fn move_secrets_copies_then_deletes_and_skips_refused_keys() {
        let old = Refusing {
            inner: MemorySecretStore::default(),
            refused: "opensubtitles.login",
        };
        old.set("trakt.tokens", "tok").unwrap();
        old.set("trakt.username", "old-name").unwrap();
        old.set("opensubtitles.login", "login").unwrap();
        let new = MemorySecretStore::default();
        new.set("trakt.username", "new-name").unwrap();

        let moved = move_secrets(
            &old,
            &new,
            &[
                "trakt.tokens",
                "trakt.username",
                "opensubtitles.login",
                "opensubtitles.api_key",
            ],
        );

        assert_eq!(moved, 1);
        assert_eq!(new.get("trakt.tokens").unwrap().as_deref(), Some("tok"));
        // A value already in the new store wins; the old copy is still removed.
        assert_eq!(
            new.get("trakt.username").unwrap().as_deref(),
            Some("new-name")
        );
        assert_eq!(old.inner.get("trakt.tokens").unwrap(), None);
        assert_eq!(old.inner.get("trakt.username").unwrap(), None);
        // The refused one stays where it was and isn't invented in the new store.
        assert_eq!(new.get("opensubtitles.login").unwrap(), None);
        assert_eq!(
            old.inner.get("opensubtitles.login").unwrap().as_deref(),
            Some("login")
        );
        assert_eq!(new.get("opensubtitles.api_key").unwrap(), None);
    }

    /// Exercises the real OS keychain; run with `--ignored` on a desktop.
    #[test]
    #[ignore = "touches the OS keychain"]
    fn keyring_store_round_trip() {
        let s = KeyringSecretStore::new("Phoenix Player (test)");
        s.set("phoenix-secrets-test", "hello").unwrap();
        assert_eq!(
            s.get("phoenix-secrets-test").unwrap().as_deref(),
            Some("hello")
        );
        s.delete("phoenix-secrets-test").unwrap();
        assert_eq!(s.get("phoenix-secrets-test").unwrap(), None);
    }
}
