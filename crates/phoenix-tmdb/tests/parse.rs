//! Parsers against real TMDB responses (`tools/tmdb-fixtures.ps1`).
#![allow(clippy::unwrap_used)]

use phoenix_tmdb::{
    FindResult, ListItem, MovieDetails, Page, PersonCredits, PersonHit, TmdbError, classify, parse,
    parse_tv,
};

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap()
}

#[test]
fn find_maps_imdb_ids_to_tmdb_ids() {
    let movie: FindResult = parse(&fixture("find_sintel")).unwrap();
    assert_eq!(movie.movie_results[0].id, 45745);
    let show: FindResult = parse(&fixture("find_breaking_bad")).unwrap();
    assert_eq!(show.tv_results[0].id, 1396);
    let none: FindResult = parse(&fixture("find_unknown")).unwrap();
    assert!(none.movie_results.is_empty() && none.tv_results.is_empty());
}

#[test]
fn movie_details_carry_everything_appended() {
    let m: MovieDetails = parse(&fixture("movie_sintel")).unwrap();
    assert_eq!(
        (m.id, m.imdb(), m.title.as_str()),
        (45745, Some("tt1727587"), "Sintel")
    );
    assert_eq!(m.runtime, Some(14));
    let genres: Vec<&str> = m.genres.iter().map(|g| g.name.as_str()).collect();
    assert!(genres.contains(&"Animation") && genres.contains(&"Fantasy"));
    assert!(!m.keyword_list().is_empty());
    let credits = m.credits.as_ref().unwrap();
    assert!(
        credits
            .crew
            .iter()
            .any(|c| c.did("Director") && c.name == "Colin Levy")
    );
    assert!(m.vote_count.unwrap() > 0);
}

#[test]
fn tv_details_and_seasons() {
    let tv = parse_tv(&fixture("tv_breaking_bad")).unwrap();
    assert_eq!(
        (tv.id, tv.imdb(), tv.name.as_str()),
        (1396, Some("tt0903747"), "Breaking Bad")
    );
    assert_eq!(tv.season_numbers(), vec![0, 1, 2, 3, 4, 5]);
    assert!(tv.created_by.iter().any(|c| c.name == "Vince Gilligan"));
    assert!(!tv.keyword_list().is_empty());

    let seasons = parse_tv(&fixture("tv_breaking_bad_seasons")).unwrap();
    let numbers: Vec<u32> = seasons
        .season_details
        .iter()
        .map(|s| s.season_number)
        .collect();
    assert_eq!(numbers, vec![0, 1, 2]);
    let first = &seasons.season_details[1];
    assert_eq!(first.episodes.len(), 7);
    assert_eq!(first.episodes[0].episode_number, 1);
    assert!(
        first
            .episodes
            .iter()
            .all(|e| e.season_number == 1 && !e.name.is_empty())
    );
    assert_eq!(seasons.season_details[2].episodes.len(), 13);
}

#[test]
fn lists_parse_as_pages_of_rows() {
    for name in ["trending_movie", "discover_movie", "search_movie_sintel"] {
        let page: Page<ListItem> = parse(&fixture(name)).unwrap();
        assert_eq!(page.page, 1, "{name}");
        assert!(!page.results.is_empty(), "{name}");
        assert!(
            page.results
                .iter()
                .all(|r| r.id > 0 && !r.display_title().is_empty()),
            "{name}"
        );
    }
    let search: Page<ListItem> = parse(&fixture("search_movie_sintel")).unwrap();
    assert_eq!(search.results[0].id, 45745);
    let top: Page<ListItem> = parse(&fixture("discover_movie")).unwrap();
    assert!(
        top.results
            .iter()
            .all(|r| r.vote_count.unwrap_or(0) >= 5000)
    );
}

#[test]
fn people_and_their_credits() {
    let hits: Page<PersonHit> = parse(&fixture("search_person_nolan")).unwrap();
    assert_eq!(
        (hits.results[0].id, hits.results[0].name.as_str()),
        (525, "Christopher Nolan")
    );
    let credits: PersonCredits = parse(&fixture("person_credits_nolan")).unwrap();
    assert!(
        credits
            .crew
            .iter()
            .any(|r| r.job.as_deref() == Some("Director"))
    );
    assert!(credits.crew.iter().all(|r| r.media_type.is_some()));
}

#[test]
fn authentication_answers_are_classified() {
    assert!(classify(200, &fixture("authentication_ok")).is_none());
    assert!(matches!(
        classify(401, &fixture("authentication_rejected")),
        Some(TmdbError::Unauthorized)
    ));
}
