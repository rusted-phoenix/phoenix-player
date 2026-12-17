use super::*;
use tracing_subscriber::prelude::*;

fn temp_log(name: &str) -> ErrorLog {
    let dir =
        std::env::temp_dir().join(format!("phoenix-diagnostics-{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let log = ErrorLog::new(dir.join("errors.log"));
    log.clear().unwrap();
    log
}

const PRIVATE: &[&str] = &[
    "https://addon.example.test/config(test)/accountKey42/manifest.json",
    "addon.example.test/privateKey42/manifest.json?lang=en",
    "interface=Test Family VPN",
    "Big Buck Bunny.mkv",
    r#"{"access_token":"fixture","password":"demoOnly"}"#,
    "ERROR settings failed\nWARN sources failed\n",
    "failed\r\n    private",
    "Viewer@example.test /mnt/Viewer/Big Buck Bunny.mkv",
    r"D:\Profiles\Viewer\Videos\Sintel.mkv",
    "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
    "tt1000001 [fe80::1%eth0] 192.0.2.1",
    "字幕 🎬 \0\u{202e}",
];

#[test]
fn untrusted_input_never_becomes_output() {
    let log = temp_log("untrusted");
    for value in PRIVATE {
        log.record(Severity::Error, value, value).unwrap();
    }
    let expected = "ERROR app failed\n".repeat(PRIVATE.len());
    assert_eq!(fs::read_to_string(log.path()).unwrap(), expected);
    assert_eq!(log.text().unwrap(), expected);
    log.clear().unwrap();
}

#[test]
fn malicious_fields_are_never_formatted_or_replayed() {
    struct Sensitive;
    impl std::fmt::Display for Sensitive {
        fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            panic!("the logger must not format any tracing field")
        }
    }
    let log = Arc::new(temp_log("tracing"));
    let sub = tracing_subscriber::registry().with(tracing_layer(log.clone()));
    tracing::subscriber::with_default(sub, || {
        for value in PRIVATE {
            tracing::warn!(target: "phoenix_sources", provider = %value, error = %Sensitive, "{}", value);
        }
        tracing::warn!(target: "phoenix_torrent::rqbit", interface = %"Test Family VPN", "interface down");
        tracing::error!(target: "phoenix_private::identifier", "{}", PRIVATE[4]);
        tracing::info!(target: "phoenix_store", "ignored");
        tracing::warn!(target: "other", "ignored");
    });
    let expected = "WARN sources failed\nWARN stream failed\nERROR app failed\n";
    assert_eq!(fs::read_to_string(log.path()).unwrap(), expected);
    assert_eq!(log.text().unwrap(), expected);
    assert_eq!(
        log.counts().unwrap(),
        LogCounts {
            entries: 3,
            errors: 1
        }
    );
    log.clear().unwrap();
}

#[test]
fn old_files_are_retired_before_any_new_error() {
    let log = temp_log("upgrade");
    for path in [log.path(), &log.old_path] {
        fs::write(
            path,
            format!("2026-12-16 12:00:00Z ERROR sources: {}\n", PRIVATE[0]),
        )
        .unwrap();
    }
    let reopened = ErrorLog::new(log.path());
    assert!(!reopened.path.exists());
    assert!(!reopened.old_path.exists());
    assert_eq!(reopened.text().unwrap(), "");
}

#[test]
fn copy_rejects_even_late_tampering_and_partial_writes() {
    let log = temp_log("tamper");
    log.record(Severity::Error, "player", "timeout").unwrap();
    for bad in [
        b"ERROR player timeout\n    secret\n".as_slice(),
        b"ERROR player failed",
        b"ERROR player failed\r\n",
        b"WARN private failed\n",
        b"ERROR settings failed\x00\n",
        b"\xff\n",
        b"ERROR player secret\n",
        &vec![b'a'; DEFAULT_MAX_BYTES as usize + 1],
    ] {
        fs::write(&log.old_path, bad).unwrap();
        assert_eq!(log.text().unwrap(), "ERROR player timeout\n");
        assert!(!log.old_path.exists());
    }
    log.clear().unwrap();
}

#[test]
fn every_label_round_trips_and_stays_bounded() {
    let log = temp_log("roundtrip");
    let mut expected = String::new();
    for (area, _) in AREAS {
        for (kind, _) in KINDS {
            log.record(Severity::Error, area, kind).unwrap();
            expected.push_str(&format!("ERROR {area} {kind}\n"));
        }
    }
    assert_eq!(ErrorLog::new(log.path()).text().unwrap(), expected);
    log.clear().unwrap();
}

#[test]
fn huge_inputs_cannot_exceed_even_a_tiny_budget() {
    let mut log = temp_log("limit");
    let huge = "invalid input 🎬 ".repeat(100_000);
    let line = "ERROR app failed\n";
    log.max_bytes = line.len() as u64 - 1;
    log.record(Severity::Error, &huge, &huge).unwrap();
    assert!(!log.path.exists());
    log.max_bytes += 1;
    for _ in 0..5 {
        log.record(Severity::Error, &huge, &huge).unwrap();
    }
    assert_eq!(log.text().unwrap(), line.repeat(2));
    for p in [&log.path, &log.old_path] {
        assert_eq!(fs::metadata(p).unwrap().len(), log.max_bytes);
    }
    log.clear().unwrap();
    assert_eq!(log.counts().unwrap(), LogCounts::default());
}

#[test]
fn parallel_rotation_copy_and_clear_never_tear_records() {
    let mut log = temp_log("parallel");
    log.max_bytes = 1024;
    let log = Arc::new(log);
    std::thread::scope(|scope| {
        for worker in 0..8 {
            let log = Arc::clone(&log);
            scope.spawn(move || {
                for i in 0..200 {
                    log.record(Severity::Warning, "sources", PRIVATE[i % PRIVATE.len()])
                        .unwrap();
                    if i % 25 == 0 {
                        let text = log.text().unwrap();
                        assert!(text.lines().all(|l| l == "WARN sources failed"));
                        assert!(text.len() <= 2048);
                    }
                    if worker == 0 && i == 50 {
                        log.clear().unwrap();
                    }
                }
            });
        }
    });
    assert!(log.counts().unwrap().entries > 0);
    assert_eq!(log.counts().unwrap().errors, 0);
    log.clear().unwrap();
}

#[test]
fn report_groups_across_rotation_and_adds_only_relevant_checks() {
    let log = temp_log("guidance");
    assert_eq!(log.report().unwrap(), "");
    fs::write(
        &log.old_path,
        "WARN sources.lookup http_429\nERROR sources.manifest http_404\n",
    )
    .unwrap();
    log.record(Severity::Error, "sources.manifest", "http_404")
        .unwrap();
    log.record(
        Severity::Error,
        "downloads.inspect",
        "torrent_metadata_invalid",
    )
    .unwrap();
    log.record(Severity::Error, "sources.manifest", "http_404")
        .unwrap();
    let report = log.report().unwrap();
    assert!(report.contains("WARN sources.lookup http_429\nERROR sources.manifest http_404 x2\nERROR downloads.inspect torrent_metadata_invalid\nERROR sources.manifest http_404\n"));
    assert_eq!(report.matches("sources.manifest - ").count(), 1);
    assert!(report.contains("inspect_stremio_addon"));
    assert!(report.contains("list_torrent_files"));
    assert!(report.contains("Retry-After"));
    assert!(!report.contains("accounts"));
    assert_eq!(
        log.counts().unwrap(),
        LogCounts {
            entries: 5,
            errors: 4
        }
    );
    log.clear().unwrap();
    assert!(log.report().unwrap().is_empty());
}

#[test]
fn reports_remain_bounded_and_revalidate_both_generations() {
    let log = temp_log("truncated");
    log.record(Severity::Error, "accounts", "network").unwrap();
    for i in 0..report::MAX_GROUPS {
        log.record(
            Severity::Error,
            "player.stream",
            if i % 2 == 0 {
                "no_video"
            } else {
                "metadata_timeout"
            },
        )
        .unwrap();
    }
    let report = log.report().unwrap();
    assert!(report.contains("[earlier events omitted]"));
    assert!(!report.contains("accounts"));
    assert_eq!(report.matches("ERROR ").count(), report::MAX_GROUPS);
    for value in PRIVATE {
        fs::write(&log.old_path, format!("ERROR app failed\n{value}\n")).unwrap();
        fs::write(
            log.path(),
            format!("WARN sources.lookup http_429 {value}\n"),
        )
        .unwrap();
        assert!(log.report().unwrap().is_empty());
    }
}

#[test]
fn explicit_targets_are_checked_and_throttled_per_callsite() {
    let log = Arc::new(temp_log("static-targets"));
    let sub = tracing_subscriber::registry().with(tracing_layer(log.clone()));
    tracing::subscriber::with_default(sub, || {
        for value in PRIVATE {
            tracing::warn!(target: "phoenix_diag::sources.lookup::http_429", "{}", value);
            tracing::warn!(target: "phoenix_diag::sources.lookup::invalid_json", "{}", value);
            tracing::error!(target: "phoenix_diag::privateValue42::privateValue42", "{}", value);
        }
    });
    assert_eq!(
        log.text().unwrap(),
        "WARN sources.lookup http_429\nWARN sources.lookup invalid_json\nERROR app failed\n"
    );
    let report = log.report().unwrap();
    assert!(!report.contains("privateValue42"));
    for value in PRIVATE {
        assert!(!report.contains(value));
    }
    log.clear().unwrap();
}

#[test]
fn no_ambiguous_labels_or_multiline_guidance() {
    let mut seen = std::collections::HashSet::new();
    for (code, note) in AREAS.iter().chain(KINDS) {
        assert!(seen.insert(code));
        assert!(
            code.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
        );
        assert!(!note.is_empty() && !note.contains(['\r', '\n']));
    }
}
