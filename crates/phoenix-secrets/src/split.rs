//! Values longer than one entry of the OS store may be.

use crate::{KeyringSecretStore, SecretError, SecretStore};

/// Longest value of one Windows credential in UTF-16 units (2,560 bytes).
const KEYRING_ENTRY_UNITS: usize = 1280;

/// What an entry starts with when its value is kept in parts:
/// `phoenix-split:<set>:<number of parts>`.
const SPLIT_MARK: &str = "phoenix-split:";

/// The two sets of parts a value can be in. A new long value is written to the
/// set that isn't in use, so a save that fails half way leaves the old one whole.
const SETS: [&str; 2] = ["a", "b"];

/// Keeps values that are too long for one entry of `inner` in several.
///
/// Short values are stored as they are, under their own key.
#[derive(Debug, Clone)]
pub struct SplitSecretStore<S> {
    inner: S,
    limit: usize,
}

impl SplitSecretStore<KeyringSecretStore> {
    /// Wraps the OS keychain with the limit of Windows Credential Manager.
    pub fn for_keyring(inner: KeyringSecretStore) -> Self {
        Self::new(inner, KEYRING_ENTRY_UNITS)
    }
}

impl<S: SecretStore> SplitSecretStore<S> {
    /// Wraps `inner`, whose entries hold at most `limit` UTF-16 units (at least
    /// 20, the room the note about the parts needs).
    pub fn new(inner: S, limit: usize) -> Self {
        Self {
            inner,
            limit: limit.max(20),
        }
    }

    /// Deletes the parts of `set` from number `from` on: all up to `known` and
    /// any that a failed save left behind them.
    fn drop_parts(
        &self,
        key: &str,
        set: &str,
        from: usize,
        known: usize,
    ) -> Result<(), SecretError> {
        let mut i = from;
        while i < known || self.inner.get(&part_key(key, set, i))?.is_some() {
            self.inner.delete(&part_key(key, set, i))?;
            i += 1;
        }
        Ok(())
    }
}

fn part_key(key: &str, set: &str, i: usize) -> String {
    format!("{key}.{set}{i}")
}

/// The set and number of parts `entry` names, if its value is kept in parts.
fn parts_of(entry: &str) -> Option<(&str, usize)> {
    let (set, count) = entry.strip_prefix(SPLIT_MARK)?.split_once(':')?;
    Some((set, count.parse().ok()?))
}

/// Cuts `value` into pieces of at most `limit` UTF-16 units, never inside a character.
fn pieces(value: &str, limit: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut units) = (0, 0);
    for (at, c) in value.char_indices() {
        if units + c.len_utf16() > limit {
            out.push(&value[start..at]);
            (start, units) = (at, 0);
        }
        units += c.len_utf16();
    }
    out.push(&value[start..]);
    out
}

impl<S: SecretStore> SecretStore for SplitSecretStore<S> {
    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        let Some(entry) = self.inner.get(key)? else {
            return Ok(None);
        };
        let Some((set, count)) = parts_of(&entry) else {
            return Ok(Some(entry));
        };
        let mut value = String::new();
        for i in 0..count {
            match self.inner.get(&part_key(key, set, i))? {
                Some(part) => value.push_str(&part),
                // Deleted by hand: the rest is of no use.
                None => return Ok(None),
            }
        }
        Ok(Some(value))
    }

    fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
        let before = self.inner.get(key)?;
        let used = before.as_deref().and_then(parts_of);
        let known = |set: &str| used.filter(|(s, _)| *s == set).map_or(0, |(_, n)| n);
        let pieces = pieces(value, self.limit);
        if pieces.len() == 1 {
            self.inner.set(key, value)?;
            // The value is saved: parts that can't be deleted now go next time.
            for set in SETS {
                let _ = self.drop_parts(key, set, 0, known(set));
            }
            return Ok(());
        }
        let [new, old] = if used.is_some_and(|(s, _)| s == SETS[0]) {
            [SETS[1], SETS[0]]
        } else {
            SETS
        };
        let written = pieces
            .iter()
            .enumerate()
            .try_for_each(|(i, piece)| self.inner.set(&part_key(key, new, i), piece))
            .and_then(|()| {
                let note = format!("{SPLIT_MARK}{new}:{}", pieces.len());
                self.inner.set(key, &note)
            });
        if let Err(e) = written {
            let _ = self.drop_parts(key, new, 0, 0);
            return Err(e);
        }
        let _ = self.drop_parts(key, new, pieces.len(), 0);
        let _ = self.drop_parts(key, old, 0, known(old));
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        let before = self.inner.get(key)?;
        self.inner.delete(key)?;
        let used = before.as_deref().and_then(parts_of);
        for set in SETS {
            let known = used.filter(|(s, _)| *s == set).map_or(0, |(_, n)| n);
            self.drop_parts(key, set, 0, known)?;
        }
        Ok(())
    }

    fn is_persistent(&self) -> bool {
        self.inner.is_persistent()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::{MemorySecretStore, SecretError};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Refuses entries over `limit` UTF-16 units, like Windows Credential
    /// Manager, and every write after the first `writes_left`.
    struct Small {
        inner: MemorySecretStore,
        limit: usize,
        writes_left: AtomicUsize,
    }

    impl Small {
        fn new(limit: usize) -> Self {
            Self {
                inner: MemorySecretStore::default(),
                limit,
                writes_left: AtomicUsize::new(usize::MAX),
            }
        }

        fn entries(&self) -> usize {
            self.inner.map.lock().unwrap().len()
        }
    }

    impl SecretStore for Small {
        fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
            self.inner.get(key)
        }
        fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
            if value.encode_utf16().count() > self.limit {
                return Err(SecretError::Keychain("too long".into()));
            }
            if self.writes_left.load(Ordering::Relaxed) == 0 {
                return Err(SecretError::Keychain("write failed".into()));
            }
            self.writes_left.fetch_sub(1, Ordering::Relaxed);
            self.inner.set(key, value)
        }
        fn delete(&self, key: &str) -> Result<(), SecretError> {
            self.inner.delete(key)
        }
    }

    #[test]
    fn a_value_over_the_limit_comes_back_whole() {
        let s = SplitSecretStore::new(Small::new(20), 20);
        // An emoji is two UTF-16 units; one falls on every border.
        let long = format!("x{}", "😀".repeat(50));
        s.set("k", &long).unwrap();
        assert_eq!(s.get("k").unwrap(), Some(long));
    }

    #[test]
    fn a_short_value_stays_one_plain_entry() {
        let s = SplitSecretStore::new(Small::new(20), 20);
        s.set("k", "12345678901234567890").unwrap();
        assert_eq!(
            s.inner.get("k").unwrap().as_deref(),
            Some("12345678901234567890")
        );
        assert_eq!(s.inner.entries(), 1);
    }

    #[test]
    fn replacing_or_deleting_a_long_value_leaves_no_parts() {
        let s = SplitSecretStore::new(Small::new(20), 20);
        s.set("k", &"a".repeat(200)).unwrap();
        s.set("k", &"b".repeat(50)).unwrap();
        assert_eq!(s.get("k").unwrap(), Some("b".repeat(50)));
        assert_eq!(s.inner.entries(), 4, "three parts and what names them");
        s.set("k", "short").unwrap();
        assert_eq!(s.get("k").unwrap().as_deref(), Some("short"));
        assert_eq!(s.inner.entries(), 1);
        s.set("k", &"c".repeat(50)).unwrap();
        s.delete("k").unwrap();
        assert_eq!(s.get("k").unwrap(), None);
        assert_eq!(s.inner.entries(), 0);
    }

    #[test]
    fn a_save_that_fails_half_way_keeps_the_old_value() {
        // Three parts and the entry that names them: stop before each write.
        for writes in 0..4 {
            let s = SplitSecretStore::new(Small::new(20), 20);
            s.set("k", &"a".repeat(60)).unwrap();
            s.inner.writes_left.store(writes, Ordering::Relaxed);
            assert!(s.set("k", &"b".repeat(60)).is_err());
            assert_eq!(s.inner.entries(), 4, "nothing of the new one: {writes}");
            assert_eq!(s.get("k").unwrap(), Some("a".repeat(60)), "{writes}");
            s.inner.writes_left.store(usize::MAX, Ordering::Relaxed);
            s.set("k", &"c".repeat(60)).unwrap();
            assert_eq!(s.get("k").unwrap(), Some("c".repeat(60)), "{writes}");
            assert_eq!(s.inner.entries(), 4, "{writes}");
        }
    }

    #[test]
    fn the_next_save_clears_what_a_crash_left_behind() {
        for next in [60, 5] {
            let s = SplitSecretStore::new(Small::new(20), 20);
            s.set("k", &"a".repeat(60)).unwrap();
            // The app died after five parts of a longer value.
            for i in 0..5 {
                s.inner.set(&part_key("k", SETS[1], i), "b").unwrap();
            }
            s.set("k", &"c".repeat(next)).unwrap();
            assert_eq!(s.get("k").unwrap(), Some("c".repeat(next)));
            assert_eq!(s.inner.entries(), if next == 60 { 4 } else { 1 });
        }
    }

    #[test]
    fn a_value_with_a_lost_part_reads_as_never_saved() {
        let s = SplitSecretStore::new(Small::new(20), 20);
        s.set("k", &"a".repeat(60)).unwrap();
        let part = {
            let map = s.inner.inner.map.lock().unwrap();
            map.keys().find(|k| *k != "k").cloned().unwrap()
        };
        s.inner.delete(&part).unwrap();
        assert_eq!(s.get("k").unwrap(), None);
        s.set("k", "again").unwrap();
        assert_eq!(s.get("k").unwrap().as_deref(), Some("again"));
    }

    /// The real Credential Manager, under a service of its own:
    /// `cargo test -p phoenix-secrets windows_keeps -- --ignored`
    #[cfg(windows)]
    #[test]
    #[ignore = "writes to the real Credential Manager"]
    fn windows_keeps_a_long_value() {
        let service = format!("Phoenix Player test {}", std::process::id());
        let plain = crate::KeyringSecretStore::new(service.clone());
        let long = "https://addon.example.test/".repeat(300);
        assert!(plain.set("k", &long).is_err(), "no longer needs splitting");
        let s = SplitSecretStore::for_keyring(plain);
        s.set("k", &long).unwrap();
        let reopened = SplitSecretStore::for_keyring(crate::KeyringSecretStore::new(service));
        let read = reopened.get("k");
        reopened.delete("k").unwrap();
        assert_eq!(read.unwrap(), Some(long));
        assert_eq!(reopened.get("k").unwrap(), None);
    }
}
