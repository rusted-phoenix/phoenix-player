//! Opt-in live check of the "More Like This" ranking against real Cinemeta
//! and Wikidata:
//! `cargo test -p phoenix-catalog --test similar_live -- --ignored --nocapture`
#![allow(clippy::unwrap_used, missing_docs, clippy::print_stdout)]

use phoenix_catalog::CatalogClient;
use std::collections::HashSet;

#[tokio::test]
#[ignore = "hits the live Cinemeta and Wikidata APIs"]
async fn similar_movies_and_shows_live() {
    let client = CatalogClient::new().unwrap();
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

/// A vampire film brings up vampire films, also for a film whose plot blurb
/// never says "vampire" (Sinners), and watched titles stay out.
#[tokio::test]
#[ignore = "hits the live Cinemeta and Wikidata APIs"]
async fn vampire_films_bring_up_vampire_films_live() {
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
    let client = CatalogClient::new().unwrap();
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

        let watched: HashSet<String> = movies.iter().take(3).map(|m| m.imdb_id.clone()).collect();
        let again = client.similar_movies(id, &watched, 20).await.unwrap();
        assert!(again.iter().all(|m| !watched.contains(&m.imdb_id)));
        assert!(again.len() >= movies.len().min(17));
    }
}

/// Speed: the first visit builds the pool, a second visit (or a watched change)
/// only re-ranks it, and after a restart the disk caches keep it quick.
#[tokio::test]
#[ignore = "hits the live Cinemeta and Wikidata APIs"]
async fn more_like_this_is_fast_when_cached_live() {
    let dir = std::env::temp_dir().join(format!("phoenix-similar-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let id = "tt0093437"; // The Lost Boys
    let none = HashSet::new();

    let client = CatalogClient::with_options(None, Some(dir.clone())).unwrap();
    let t = std::time::Instant::now();
    let first = client.similar_movies(id, &none, 20).await.unwrap();
    let cold = t.elapsed();

    let t = std::time::Instant::now();
    let again = client.similar_movies(id, &none, 20).await.unwrap();
    let warm = t.elapsed();

    let watched: HashSet<String> = first.iter().take(2).map(|m| m.imdb_id.clone()).collect();
    let t = std::time::Instant::now();
    let filtered = client.similar_movies(id, &watched, 20).await.unwrap();
    let rerank = t.elapsed();

    // Let background writes land (theme memory: within 0.5 s), then simulate an
    // app restart.
    tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
    let restarted = CatalogClient::with_options(None, Some(dir.clone())).unwrap();
    let t = std::time::Instant::now();
    let after_restart = restarted.similar_movies(id, &none, 20).await.unwrap();
    let restart = t.elapsed();

    println!("cold {cold:?}, warm {warm:?}, watched change {rerank:?}, after restart {restart:?}");
    for m in &first {
        println!("  {} ({:?})", m.title, m.year);
    }
    assert_eq!(first, again);
    assert!(filtered.iter().all(|m| !watched.contains(&m.imdb_id)));
    assert!(warm < std::time::Duration::from_millis(50), "warm {warm:?}");
    assert!(
        rerank < std::time::Duration::from_millis(50),
        "rerank {rerank:?}"
    );
    assert_eq!(after_restart.len(), first.len());
    let _ = std::fs::remove_dir_all(&dir);
}

/// First visits: titles whose themes were looked up ahead of time (as the app
/// does for every list on screen) open about as fast as without Wikidata.
#[tokio::test]
#[ignore = "hits the live Cinemeta and Wikidata APIs"]
async fn first_visit_after_prefetch_is_fast_live() {
    let dir = std::env::temp_dir().join(format!("phoenix-prefetch-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let client = CatalogClient::with_options(None, Some(dir.clone())).unwrap();
    let none = HashSet::new();
    // Not prefetched: Alien, Heat, The Matrix.
    for id in ["tt0078748", "tt0113277", "tt0133093"] {
        let t = std::time::Instant::now();
        let r = client.similar_movies(id, &none, 20).await.unwrap();
        println!("cold      {id}: {:?} ({} titles)", t.elapsed(), r.len());
    }
    // Prefetched like a browse page: Pulp Fiction, Se7en, The Thing, Jaws.
    let page: Vec<String> = ["tt0110912", "tt0114369", "tt0084787", "tt0073195"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    client.prefetch_themes(&page, phoenix_core::ContentKind::Movie);
    tokio::time::sleep(std::time::Duration::from_secs(4)).await;
    let mut total = std::time::Duration::ZERO;
    for id in &page {
        let t = std::time::Instant::now();
        let r = client.similar_movies(id, &none, 20).await.unwrap();
        total += t.elapsed();
        println!("prefetch  {id}: {:?} ({} titles)", t.elapsed(), r.len());
    }
    println!("prefetched average {:?}", total / 4);
    let _ = std::fs::remove_dir_all(&dir);
}
