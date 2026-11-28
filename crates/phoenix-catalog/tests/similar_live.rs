//! Opt-in live check of the "More Like This" ranking against real Cinemeta:
//! `cargo test -p phoenix-catalog --test similar_live -- --ignored --nocapture`
#![allow(clippy::unwrap_used, missing_docs, clippy::print_stdout)]

use phoenix_catalog::CatalogClient;

#[tokio::test]
#[ignore = "hits the live Cinemeta API"]
async fn similar_movies_and_shows_live() {
    let client = CatalogClient::new().unwrap();
    for id in ["tt33764258", "tt0468569"] {
        let t = std::time::Instant::now();
        let movies = client.similar_movies(id, 20).await.unwrap();
        println!("\nmovie {id} ({:?}):", t.elapsed());
        for m in &movies {
            println!("  {} ({:?}) {:?} {:?}", m.title, m.year, m.genres, m.rating);
        }
        assert!(movies.len() >= 8);
        assert!(movies.iter().all(|m| m.imdb_id != id));
    }
    for id in ["tt0903747", "tt4574334"] {
        let t = std::time::Instant::now();
        let shows = client.similar_shows(id, 20).await.unwrap();
        println!("\nshow {id} ({:?}):", t.elapsed());
        for s in &shows {
            println!("  {} ({:?}) {:?}", s.title, s.year, s.rating);
        }
        assert!(shows.len() >= 8);
    }
}
