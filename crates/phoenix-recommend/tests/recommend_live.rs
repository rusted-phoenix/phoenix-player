//! Opt-in live check of personal picks for a synthetic history:
//! `cargo test -p phoenix-recommend --test recommend_live -- --ignored --nocapture`
#![allow(clippy::unwrap_used, missing_docs, clippy::print_stdout)]

use phoenix_catalog::{CatalogClient, Title};
use phoenix_core::ContentKind;
use phoenix_recommend::{HistoryEntry, Recommender, Signals};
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
        assert!(
            picks
                .iter()
                .all(|p| history.iter().all(|h| h.imdb_id != p.title.imdb_id()))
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
