//! What the engine keeps between app runs.
//!
//! librqbit's own JSON session store (with fastresume) lives in [`SESSION_DIR_NAME`]
//! inside the download folder: each torrent's metadata, selected files and which pieces
//! are on disk. So a finished movie opens again after a restart without asking peers
//! for its file list and without re-checking the whole file.
//!
//! Next to it, `downloads.json` lists the info-hashes of background downloads, so they
//! are never treated as streams whose data may be deleted to make room.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Folder (inside the download folder) holding the saved torrent session.
pub const SESSION_DIR_NAME: &str = ".phoenix-session";

/// librqbit's session database inside [`SESSION_DIR_NAME`].
const SESSION_FILE: &str = "session.json";

/// Our list of background downloads inside [`SESSION_DIR_NAME`].
const DOWNLOADS_FILE: &str = "downloads.json";

/// Torrents opened only as a backup source (ADR 0052) inside [`SESSION_DIR_NAME`]:
/// deleted at the next start, since the player never took them.
const BACKUPS_FILE: &str = "backups.json";

/// The session folder for `download_dir`.
pub(crate) fn session_dir(download_dir: &Path) -> PathBuf {
    download_dir.join(SESSION_DIR_NAME)
}

/// Marks every saved torrent paused before librqbit restores the session, so nothing
/// reaches the network at startup (the VPN kill switch isn't watching yet) and finished
/// streams don't start seeding by themselves. Returns the lowercase info-hashes that
/// were running when the app closed.
///
/// A session file that can't be read is moved aside (`session.json.bad`): librqbit
/// would refuse to start on it, and the app must start.
pub(crate) fn pause_saved_torrents(dir: &Path) -> HashSet<String> {
    let path = dir.join(SESSION_FILE);
    let Ok(raw) = std::fs::read(&path) else {
        return HashSet::new();
    };
    let mut db: serde_json::Value = match serde_json::from_slice(&raw) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(error = %e, file = %path.display(), "torrent session unreadable, starting empty");
            let _ = std::fs::rename(&path, dir.join(format!("{SESSION_FILE}.bad")));
            return HashSet::new();
        }
    };
    let mut running = HashSet::new();
    let Some(torrents) = db.get_mut("torrents").and_then(|t| t.as_object_mut()) else {
        return running;
    };
    // Without its saved `.torrent` file librqbit would restore an entry from a magnet,
    // asking peers for metadata at startup: drop those (the data stays on disk).
    let before = torrents.len();
    torrents.retain(|_, entry| {
        entry
            .get("info_hash")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|h| {
                dir.join(format!("{}.torrent", h.to_ascii_lowercase()))
                    .is_file()
            })
    });
    let mut changed = torrents.len() != before;
    for entry in torrents.values_mut() {
        let Some(obj) = entry.as_object_mut() else {
            continue;
        };
        let paused = obj
            .get("is_paused")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        if !paused {
            if let Some(hash) = obj.get("info_hash").and_then(serde_json::Value::as_str) {
                running.insert(hash.to_ascii_lowercase());
            }
            obj.insert("is_paused".into(), serde_json::Value::Bool(true));
            changed = true;
        }
    }
    if changed {
        match serde_json::to_vec(&db) {
            Ok(bytes) => {
                if let Err(e) = write_atomic(&path, &bytes) {
                    tracing::warn!(error = %e, "couldn't mark saved torrents paused");
                }
            }
            Err(e) => tracing::warn!(error = %e, "couldn't serialize torrent session"),
        }
    }
    running
}

/// Create an empty ownership record only when none exists, never truncate one.
pub(crate) fn initialize_downloads(dir: &Path) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(dir)?;
    match std::fs::File::create_new(dir.join(DOWNLOADS_FILE)) {
        Ok(mut file) => file.write_all(b"[]"),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

/// Info-hashes (lowercase hex) of saved background downloads.
pub(crate) fn load_downloads(dir: &Path) -> Option<HashSet<String>> {
    load_hashes(&dir.join(DOWNLOADS_FILE))
}

/// Info-hashes of backup torrents left open when the app last closed. Empty when the
/// list is missing or unreadable: then nothing is deleted.
pub(crate) fn load_backups(dir: &Path) -> HashSet<String> {
    load_hashes(&dir.join(BACKUPS_FILE)).unwrap_or_default()
}

/// Saves the backup torrents' info-hashes.
pub(crate) fn save_backups(dir: &Path, hashes: &HashSet<String>) -> std::io::Result<()> {
    save_hashes(&dir.join(BACKUPS_FILE), hashes)
}

fn load_hashes(path: &Path) -> Option<HashSet<String>> {
    let raw = std::fs::read(path).ok()?;
    let hashes: Vec<String> = serde_json::from_slice(&raw).ok()?;
    hashes
        .into_iter()
        .map(|hash| {
            (hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| hash.to_ascii_lowercase())
        })
        .collect()
}

/// Saves a sorted snapshot. The caller serializes snapshots through the rename.
pub(crate) fn save_downloads(dir: &Path, hashes: &HashSet<String>) -> std::io::Result<()> {
    save_hashes(&dir.join(DOWNLOADS_FILE), hashes)
}

fn save_hashes(path: &Path, hashes: &HashSet<String>) -> std::io::Result<()> {
    let mut list: Vec<&String> = hashes.iter().collect();
    list.sort();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    write_atomic(path, &serde_json::to_vec(&list)?)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("phoenix-persist-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn saved_torrents_come_back_paused_and_report_what_was_running() {
        let dir = temp_dir("pause");
        let db = serde_json::json!({
            "torrents": {
                "0": { "info_hash": "A111111111111111111111111111111111111111", "is_paused": false, "only_files": [0] },
                "1": { "info_hash": "b222222222222222222222222222222222222222", "is_paused": true }
            }
        });
        std::fs::write(dir.join(SESSION_FILE), db.to_string()).expect("write");
        for name in [
            "a111111111111111111111111111111111111111.torrent",
            "b222222222222222222222222222222222222222.torrent",
        ] {
            std::fs::write(dir.join(name), b"d4:infode").expect("write");
        }

        let running = pause_saved_torrents(&dir);
        assert_eq!(
            running,
            HashSet::from(["a111111111111111111111111111111111111111".to_owned()])
        );
        let after: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join(SESSION_FILE)).expect("read"))
                .expect("json");
        assert_eq!(after["torrents"]["0"]["is_paused"], true);
        assert_eq!(after["torrents"]["1"]["is_paused"], true);
        // Fields librqbit needs are kept as they were.
        assert_eq!(after["torrents"]["0"]["only_files"], serde_json::json!([0]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn entries_without_torrent_file_are_dropped() {
        let dir = temp_dir("orphan");
        let db = serde_json::json!({
            "torrents": {
                "0": { "info_hash": "a111111111111111111111111111111111111111", "is_paused": true },
                "1": { "info_hash": "b222222222222222222222222222222222222222", "is_paused": false }
            }
        });
        std::fs::write(dir.join(SESSION_FILE), db.to_string()).expect("write");
        std::fs::write(dir.join(format!("a{}.torrent", "1".repeat(39))), b"x").expect("write");

        // The one without metadata would need peers: it is not restored (or resumed).
        assert!(pause_saved_torrents(&dir).is_empty());
        let after: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join(SESSION_FILE)).expect("read"))
                .expect("json");
        let kept: Vec<&String> = after["torrents"]
            .as_object()
            .expect("object")
            .keys()
            .collect();
        assert_eq!(kept, ["0"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_session_is_moved_aside() {
        let dir = temp_dir("bad");
        std::fs::write(dir.join(SESSION_FILE), b"{ not json").expect("write");
        assert!(pause_saved_torrents(&dir).is_empty());
        assert!(!dir.join(SESSION_FILE).exists());
        assert!(dir.join("session.json.bad").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_session_is_fine() {
        let dir = temp_dir("missing");
        assert!(pause_saved_torrents(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn downloads_list_round_trips() {
        let dir = temp_dir("downloads").join(SESSION_DIR_NAME);
        assert!(load_downloads(&dir).is_none());
        save_downloads(&dir, &HashSet::new()).expect("download fixture");
        assert_eq!(load_downloads(&dir), Some(HashSet::new()));
        let set = HashSet::from(["c".repeat(40), "a".repeat(40)]);
        save_downloads(&dir, &set).expect("download fixture");
        assert_eq!(load_downloads(&dir), Some(set));
        for bad in ["[", r#"["truncated"]"#] {
            std::fs::write(dir.join(DOWNLOADS_FILE), bad).expect("download fixture");
            initialize_downloads(&dir).expect("download fixture");
            assert!(load_downloads(&dir).is_none());
        }
        let _ = std::fs::remove_dir_all(dir.parent().expect("parent"));
    }
}
