//! Opt-in live check of TMDB "More Like This" (same seeds as `similar_live.rs`):
//! `$env:PHOENIX_TMDB_TOKEN = '<token>'` then
//! `cargo test -p phoenix-catalog --test tmdb_live -- --ignored --nocapture`
#![allow(clippy::unwrap_used, missing_docs, clippy::print_stdout)]

use phoenix_catalog::{CatalogClient, MetadataProvider};
use std::collections::HashSet;

/// A TMDB client, or `None` (test skipped) without a token in the environment.
async fn tmdb() -> Option<CatalogClient> {
    let token = std::env::var("PHOENIX_TMDB_TOKEN").ok()?;
    let client = CatalogClient::with_tmdb(None, None, Some(&token)).unwrap();
    assert_eq!(client.verify_tmdb().await, MetadataProvider::Tmdb);
    Some(client)
}

#[tokio::test]
#[ignore = "hits the live TMDB API"]
async fn tmdb_similar_movies_and_shows_live() {
    let Some(client) = tmdb().await else { return };
    let none = HashSet::new();
    for id in ["tt33764258", "tt0468569", "tt0816692", "tt1375666"] {
        let t = std::time::Instant::now();
        let movies = client.similar_movies(id, &none, 20).await.unwrap();
        println!("\nmovie {id} ({:?}):", t.elapsed());
        for m in &movies {
            println!("  {} ({:?}) {:?} {:?}", m.title, m.year, m.genres, m.rating);
        }
        assert!(movies.len() >= 8);
        assert!(movies.iter().all(|m| m.imdb_id != id));
    }
    for id in ["tt0903747", "tt4574334", "tt1520211"] {
        let t = std::time::Instant::now();
        let shows = client.similar_shows(id, &none, 20).await.unwrap();
        println!("\nshow {id} ({:?}):", t.elapsed());
        for s in &shows {
            println!("  {} ({:?}) {:?}", s.title, s.year, s.rating);
        }
        assert!(shows.len() >= 8);
    }
}

/// Same vampire check as with Wikidata: TMDB keywords should do at least as well.
#[tokio::test]
#[ignore = "hits the live TMDB API"]
async fn tmdb_vampire_films_bring_up_vampire_films_live() {
    let Some(client) = tmdb().await else { return };
    // Nosferatu (1922, 1979, 2024), Bram Stoker's Dracula, Blade, The Lost Boys,
    // 30 Days of Night, Let the Right One In, Interview with the Vampire, Near
    // Dark, Underworld, From Dusk till Dawn, What We Do in the Shadows, Twilight,
    // Only Lovers Left Alive, Fright Night, Abraham Lincoln: Vampire Hunter.
    let vampire: HashSet<&str> = [
        "tt0013442",
        "tt0079641",
        "tt5040012",
        "tt0103874",
        "tt0120611",
        "tt0093437",
        "tt0389722",
        "tt1139797",
        "tt0110148",
        "tt0093605",
        "tt0320691",
        "tt0116367",
        "tt3416742",
        "tt1099212",
        "tt1714915",
        "tt0089175",
        "tt1611224",
        "tt1259571",
    ]
    .into();
    for id in ["tt31193180", "tt0110148"] {
        let t = std::time::Instant::now();
        let movies = client
            .similar_movies(id, &HashSet::new(), 20)
            .await
            .unwrap();
        println!("\nmovie {id} ({:?}):", t.elapsed());
        for m in &movies {
            let mark = if vampire.contains(m.imdb_id.as_str()) {
                "*"
            } else {
                " "
            };
            println!(
                "{mark} {} ({:?}) {:?} {:?}",
                m.title, m.year, m.genres, m.rating
            );
        }
        let hits = movies
            .iter()
            .filter(|m| vampire.contains(m.imdb_id.as_str()))
            .count();
        assert!(hits >= 4, "only {hits} known vampire films for {id}");
    }
}

fn taste(id: &str, kind: phoenix_core::ContentKind, at: i64) -> phoenix_catalog::TasteTitle {
    phoenix_catalog::TasteTitle {
        imdb_id: id.into(),
        kind,
        finished: true,
        weight: 2.0,
        last_activity: at,
    }
}

#[tokio::test]
#[ignore = "hits the live TMDB API"]
async fn tmdb_home_rows_live() {
    use phoenix_core::ContentKind::{Movie, Show};
    let Some(client) = tmdb().await else { return };
    let none = HashSet::new();
    let now = 1_798_113_600;
    let history = [
        // Dune (2021): its collection has Part Two.
        taste("tt1160419", Movie, 900),
        // Produced by A24 (TMDB lists production companies, not distributors).
        taste("tt6710474", Movie, 800),
        taste("tt5727208", Movie, 700),
        taste("tt7984734", Movie, 600),
        // HBO series.
        taste("tt0944947", Show, 500),
        taste("tt7366338", Show, 400),
        taste("tt0141842", Show, 300),
        taste("tt7660850", Show, 200),
    ];
    let t = std::time::Instant::now();
    let collection = client.collection_row(&history, &none, now, 20).await;
    println!("\ncomplete the collection ({:?}):", t.elapsed());
    for c in &collection {
        println!(
            "  {} ({:?}) next in {}",
            c.movie.title, c.movie.year, c.collection
        );
    }
    assert!(
        collection.iter().any(|c| c.movie.imdb_id == "tt15239678"),
        "Dune: Part Two"
    );

    let t = std::time::Instant::now();
    let studios = client.studio_rows(&history, &none, 20).await;
    println!("\nstudio rows ({:?}):", t.elapsed());
    for r in &studios {
        println!("  {} (network: {})", r.name, r.network);
        for title in &r.titles {
            match title {
                phoenix_catalog::Title::Movie(m) => println!("    {} ({:?})", m.title, m.year),
                phoenix_catalog::Title::Show(s) => println!("    {} ({:?})", s.title, s.year),
            }
        }
    }
    assert!(studios.iter().any(|r| r.name == "A24" && !r.network));
    assert!(studios.iter().any(|r| r.name == "HBO" && r.network));

    let t = std::time::Instant::now();
    let gems = client.hidden_gems(&history, &none, now, 20).await;
    println!("\nhidden gems ({:?}):", t.elapsed());
    for m in &gems {
        println!("  {} ({:?}) {:?} {:?}", m.title, m.year, m.genres, m.rating);
    }
    assert!(gems.len() >= 10);
}
