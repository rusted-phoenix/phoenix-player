//! Opt-in live check of the Home "New Releases" / "Top Rated on IMDb" rails:
//! `cargo test -p phoenix-catalog --test discover_live -- --ignored --nocapture`
#![allow(clippy::unwrap_used, missing_docs, clippy::print_stdout)]

use phoenix_catalog::{CatalogClient, Title};
use phoenix_core::ContentKind;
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

#[tokio::test]
#[ignore = "hits the live Cinemeta catalog API"]
async fn new_releases_and_top_rated_live() {
    let client = CatalogClient::new().unwrap();
    let t = std::time::Instant::now();
    let fresh = client.new_releases(ContentKind::Movie, now(), 20).await;
    println!("\nnew releases ({:?}):", t.elapsed());
    for item in &fresh {
        if let Title::Movie(m) = item {
            println!("  {} ({:?}) {:?}", m.title, m.year, m.rating);
        }
    }
    assert!(fresh.len() >= 10);

    let t = std::time::Instant::now();
    let top = client.top_rated_movies(now(), 30).await;
    println!("\ntop rated ({:?}):", t.elapsed());
    for m in &top {
        println!("  {} ({:?}) {:?}", m.title, m.year, m.rating);
    }
    assert!(top.len() >= 20);
    assert!(top.windows(2).all(|w| w[0].rating >= w[1].rating));
}
