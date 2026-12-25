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
    for id in [
        "tt15239678",
        "tt33764258",
        "tt0468569",
        "tt0816692",
        "tt1375666",
    ] {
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
    // Only Lovers Left Alive, Fright Night, Abraham Lincoln: Vampire Hunter; Blade
    // II and Trinity, Vampires and its sequel, Day Shift, Night Teeth, Priest, The
    // Legend of the 7 Golden Vampires, Dracula Untold, Queen of the Damned,
    // Byzantium, The Last Voyage of the Demeter, Underworld: Awakening, Vampire's
    // Kiss, Let Me In, Van Helsing.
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
        "tt0187738",
        "tt0359013",
        "tt0120877",
        "tt0272147",
        "tt13314558",
        "tt10763820",
        "tt0822847",
        "tt0070297",
        "tt0829150",
        "tt0238546",
        "tt1531901",
        "tt1001520",
        "tt1496025",
        "tt0098577",
        "tt1228987",
        "tt0338526",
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
        let hits = |first: usize| {
            movies
                .iter()
                .take(first)
                .filter(|m| vampire.contains(m.imdb_id.as_str()))
                .count()
        };
        assert!(hits(10) >= 5, "{} vampire films in ten for {id}", hits(10));
        assert!(hits(20) >= 8, "{} vampire films in all for {id}", hits(20));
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
        taste("tt1160419", Movie, 900),
        taste("tt6710474", Movie, 800),
        taste("tt5727208", Movie, 700),
        taste("tt7984734", Movie, 600),
        taste("tt0944947", Show, 500),
        taste("tt7366338", Show, 400),
        taste("tt0141842", Show, 300),
        taste("tt7660850", Show, 200),
    ];
    let t = std::time::Instant::now();
    let dune = client.movie_collection("tt15239678").await.unwrap();
    println!("\nDune: Part Two's collection ({:?}):", t.elapsed());
    let Some(dune) = dune else {
        panic!("Dune: Part Two has a collection")
    };
    println!("  {}", dune.name);
    for m in &dune.movies {
        println!("    {} ({:?})", m.title, m.year);
    }
    assert_eq!(dune.name, "Dune");
    let ids: Vec<&str> = dune.movies.iter().map(|m| m.imdb_id.as_str()).collect();
    assert_eq!(&ids[..2], ["tt1160419", "tt15239678"], "release order");
    // A film without a collection.
    assert!(
        client
            .movie_collection("tt6710474")
            .await
            .unwrap()
            .is_none()
    );

    let t = std::time::Instant::now();
    let gems = client.hidden_gems(&history, &none, now, 20).await;
    println!("\nhidden gems ({:?}):", t.elapsed());
    for m in &gems {
        println!("  {} ({:?}) {:?} {:?}", m.title, m.year, m.genres, m.rating);
    }
    assert!(gems.len() >= 10);
}
