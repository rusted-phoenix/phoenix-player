//! Parser tests against captured Stremio catalog (Cinemeta) responses.
//! See `docs/API_NOTES.md` for the quirks each test pins down.
#![allow(clippy::unwrap_used, missing_docs)]

use phoenix_catalog::testing::{
    parse_cinemeta_movies, parse_cinemeta_profiles, parse_cinemeta_show,
};

const CINEMETA_MOVIES: &str = include_str!("fixtures/cinemeta_movies.json");
const CINEMETA_SHOW: &str = include_str!("fixtures/cinemeta_show.json");
/// `catalog/movie/top/search=Christopher Nolan.json`, first 6 hits (2026-11-27).
const CINEMETA_SEARCH_PERSON: &str = include_str!("fixtures/cinemeta_search_person.json");

#[test]
fn cinemeta_movies_and_show_parse_fresh_entries() {
    let movies = parse_cinemeta_movies(CINEMETA_MOVIES).unwrap();
    assert!(!movies.is_empty());
    assert!(movies[0].imdb_id.starts_with("tt"));
    assert!(
        movies[0]
            .images
            .poster
            .as_deref()
            .is_some_and(|p| p.contains("/poster/medium/"))
    );
    assert!(
        movies[0]
            .images
            .fanart
            .as_deref()
            .is_some_and(|f| f.starts_with("https://"))
    );
    assert_eq!(movies[0].directors, vec!["Elizabeth Allen Rosenbaum"]);
    assert!(movies[0].cast.iter().any(|c| c == "Leighton Meester"));

    let show = parse_cinemeta_show(CINEMETA_SHOW).unwrap();
    assert_eq!(show.summary.imdb_id, "tt0903747");
    assert_eq!(show.creators, vec!["Vince Gilligan"]);
    assert!(show.cast.iter().any(|c| c == "Bryan Cranston"));
    assert!(!show.episodes.is_empty());
    assert!(show.episodes[0].season >= 1);
    // Episode stills come from the video entries' `thumbnail`.
    assert!(
        show.episodes[0]
            .thumbnail
            .as_deref()
            .is_some_and(|t| t.starts_with("https://") && t.ends_with(".jpg"))
    );
}

#[test]
fn cinemeta_catalog_items_carry_ranking_metadata() {
    // Genre/top catalog items are rich: genres, credits, rating, popularity, countries.
    let profiles = parse_cinemeta_profiles(CINEMETA_MOVIES).unwrap();
    assert!(!profiles.is_empty());
    let p = &profiles[0];
    assert!(!p.genres.is_empty());
    assert!(p.popularity.is_some_and(|v| v > 0.0));
    assert!(!p.writers.is_empty());
    assert_eq!(p.countries, ["United States"]);
}

#[test]
fn cinemeta_person_search_hits_are_thin_and_need_hydrating() {
    // Search matches people (Nolan → his filmography) but returns only
    // id/name/poster, plus titles *about* the person.
    let profiles = parse_cinemeta_profiles(CINEMETA_SEARCH_PERSON).unwrap();
    assert!(profiles.iter().any(|p| p.title == "Interstellar"));
    assert!(
        profiles
            .iter()
            .any(|p| p.title.contains("Christopher Nolan"))
    );
    assert!(
        profiles
            .iter()
            .all(|p| p.genres.is_empty() && p.rating.is_none())
    );
}
