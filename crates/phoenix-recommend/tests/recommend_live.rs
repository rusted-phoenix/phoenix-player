//! Opt-in live check of personal picks for synthetic histories:
//! `cargo test -p phoenix-recommend --test recommend_live -- --ignored --nocapture`
#![allow(clippy::unwrap_used, missing_docs, clippy::print_stdout)]

use phoenix_catalog::{CatalogClient, Title};
use phoenix_core::ContentKind;
use phoenix_recommend::{HistoryEntry, Reason, Recommender, Signals};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn now() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap()
}

fn h(id: &str, title: &str, kind: ContentKind, s: Signals) -> HistoryEntry {
    HistoryEntry {
        imdb_id: id.into(),
        kind,
        title: title.into(),
        signals: s,
    }
}

fn name(t: &Title) -> String {
    match t {
        Title::Movie(m) => format!("{} ({:?}) {:?} {:?}", m.title, m.year, m.genres, m.rating),
        Title::Show(s) => format!("{} ({:?}) {:?}", s.title, s.year, s.rating),
    }
}

#[tokio::test]
#[ignore = "hits the live Cinemeta API"]
async fn personal_picks_live() {
    let n = now();
    let d = 86_400;
    let history = vec![
        h(
            "tt2543164",
            "Arrival",
            ContentKind::Movie,
            Signals {
                watched: true,
                favorite: true,
                last_activity: n - 3 * d,
                ..Signals::default()
            },
        ),
        h(
            "tt1160419",
            "Dune",
            ContentKind::Movie,
            Signals {
                watched: true,
                last_activity: n - 10 * d,
                ..Signals::default()
            },
        ),
        h(
            "tt1856101",
            "Blade Runner 2049",
            ContentKind::Movie,
            Signals {
                progress: Some(0.6),
                last_activity: n - d,
                ..Signals::default()
            },
        ),
        h(
            "tt0482571",
            "The Prestige",
            ContentKind::Movie,
            Signals {
                watched: true,
                last_activity: n - 200 * d,
                ..Signals::default()
            },
        ),
        h(
            "tt0903747",
            "Breaking Bad",
            ContentKind::Show,
            Signals {
                episodes_watched: 45,
                last_activity: n - 5 * d,
                ..Signals::default()
            },
        ),
        h(
            "tt1632701",
            "Suits",
            ContentKind::Show,
            Signals {
                progress: Some(0.05),
                last_activity: n - 60 * d,
                ..Signals::default()
            },
        ),
        h(
            "tt7286456",
            "Joker",
            ContentKind::Movie,
            Signals {
                views: 2,
                last_activity: n - 2 * d,
                ..Signals::default()
            },
        ),
    ];
    let rec = Recommender::new(Arc::new(CatalogClient::new().unwrap()));
    for kind in [ContentKind::Movie, ContentKind::Show] {
        let t = std::time::Instant::now();
        let picks = rec.for_you(kind, &history, n, 20).await;
        println!("\n{kind:?} for you ({:?}):", t.elapsed());
        for p in &picks {
            println!("  {}  <- {}", name(&p.title), p.reason.label());
        }
        assert!(picks.len() >= 10);
        // Watched / favorited / in-progress titles never return; view-only (Joker) is NOT seen.
        let seen_ids: Vec<&str> = history
            .iter()
            .filter(|e| e.signals.is_seen())
            .map(|e| e.imdb_id.as_str())
            .collect();
        assert!(picks.iter().all(|p| !seen_ids.contains(&p.title.imdb_id())));
        assert!(
            picks.iter().all(|p| !p.reason.label().contains("Joker")),
            "view-only title must never appear in reasons"
        );
    }
    let t = std::time::Instant::now();
    let again = rec.for_you(ContentKind::Movie, &history, n, 20).await;
    println!(
        "\ncached recompute: {:?} ({} picks)",
        t.elapsed(),
        again.len()
    );
    let byw = rec.because_you_watched(&history, n, 16).await.unwrap();
    println!("\nBecause you watched {}:", byw.anchor_title);
    for t in &byw.titles {
        println!("  {}", name(t));
    }
}

#[tokio::test]
#[ignore = "hits the live Cinemeta API"]
async fn review_user_scenarios_live() {
    let n = now();
    let rec = Recommender::new(Arc::new(CatalogClient::new().unwrap()));

    // Scenario A: watched MobLand S1E1 today; opened Gladiator & The Odyssey (never watched).
    let mobland_only = vec![
        h(
            "tt31510819",
            "MobLand",
            ContentKind::Show,
            Signals {
                episodes_watched: 1,
                last_activity: n - 60,
                ..Signals::default()
            },
        ),
        h(
            "tt0172495",
            "Gladiator",
            ContentKind::Movie,
            Signals {
                views: 2,
                last_activity: n - 120,
                ..Signals::default()
            },
        ),
        h(
            "tt33764258",
            "The Odyssey",
            ContentKind::Movie,
            Signals {
                views: 3,
                last_activity: n - 180,
                ..Signals::default()
            },
        ),
    ];
    println!("\n=== Scenario A: Only MobLand S1E1 watched (+ Gladiator/Odyssey viewed) ===");
    for kind in [ContentKind::Movie, ContentKind::Show] {
        let picks = rec.for_you(kind, &mobland_only, n, 10).await;
        println!("\n  {kind:?}:");
        for p in &picks {
            println!("    {}  <- {}", name(&p.title), p.reason.label());
            assert!(
                !p.reason.label().contains("Gladiator") && !p.reason.label().contains("Odyssey"),
                "unwatched viewed title leaked into reason: {}",
                p.reason.label()
            );
        }
        assert!(!picks.is_empty());
    }

    // Scenario B: Only LOTR: Fellowship favorited (nothing watched).
    let lotr_fav = vec![h(
        "tt0120737",
        "The Lord of the Rings: The Fellowship of the Ring",
        ContentKind::Movie,
        Signals {
            favorite: true,
            last_activity: n - 60,
            ..Signals::default()
        },
    )];
    println!("\n=== Scenario B: Only LOTR Fellowship favorited (nothing watched) ===");
    let fav_picks = rec.for_you(ContentKind::Movie, &lotr_fav, n, 10).await;
    for p in &fav_picks {
        println!("    {}  <- {}", name(&p.title), p.reason.label());
        assert!(
            !matches!(p.reason, Reason::BecauseYouWatched(_)),
            "favorited-only history must never say 'Because you watched': {:?}",
            p.reason
        );
    }
    assert!(!fav_picks.is_empty());

    // Scenario C: Brief 2% stream check only -> empty picks.
    let brief_only = vec![h(
        "tt0172495",
        "Gladiator",
        ContentKind::Movie,
        Signals {
            progress: Some(0.02),
            last_activity: n - 30,
            ..Signals::default()
        },
    )];
    assert!(
        rec.for_you(ContentKind::Movie, &brief_only, n, 10)
            .await
            .is_empty(),
        "a brief < 10% stream test should not generate picks"
    );
}
