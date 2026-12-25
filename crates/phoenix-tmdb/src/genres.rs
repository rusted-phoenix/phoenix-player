//! TMDB genre ids ↔ Phoenix genre keys.
//!
//! Phoenix genre keys are the English names the app translates (`genreLabel`
//! in the Flutter app: "Action", "Sci-Fi", …). TMDB's show genres combine two
//! ("Action & Adventure"); they map to both keys.

use crate::Kind;

/// `(TMDB id, Phoenix keys)` for movies.
const MOVIE: &[(u32, &[&str])] = &[
    (28, &["Action"]),
    (12, &["Adventure"]),
    (16, &["Animation"]),
    (35, &["Comedy"]),
    (80, &["Crime"]),
    (99, &["Documentary"]),
    (18, &["Drama"]),
    (10751, &["Family"]),
    (14, &["Fantasy"]),
    (36, &["History"]),
    (27, &["Horror"]),
    (10402, &["Music"]),
    (9648, &["Mystery"]),
    (10749, &["Romance"]),
    (878, &["Sci-Fi"]),
    (10770, &["TV Movie"]),
    (53, &["Thriller"]),
    (10752, &["War"]),
    (37, &["Western"]),
];

/// `(TMDB id, Phoenix keys)` for shows.
const TV: &[(u32, &[&str])] = &[
    (10759, &["Action", "Adventure"]),
    (16, &["Animation"]),
    (35, &["Comedy"]),
    (80, &["Crime"]),
    (99, &["Documentary"]),
    (18, &["Drama"]),
    (10751, &["Family"]),
    (10762, &["Kids"]),
    (9648, &["Mystery"]),
    (10763, &["News"]),
    (10764, &["Reality"]),
    (10765, &["Sci-Fi", "Fantasy"]),
    (10766, &["Soap"]),
    (10767, &["Talk"]),
    (10768, &["War", "Politics"]),
    (37, &["Western"]),
];

/// Genres offered in the Browse filter, in display order.
const MOVIE_FILTER: &[&str] = &[
    "Action",
    "Adventure",
    "Animation",
    "Comedy",
    "Crime",
    "Documentary",
    "Drama",
    "Family",
    "Fantasy",
    "History",
    "Horror",
    "Music",
    "Mystery",
    "Romance",
    "Sci-Fi",
    "Thriller",
    "War",
    "Western",
];

/// Show genres offered in the Browse filter (talk, news and soaps are left out).
const TV_FILTER: &[&str] = &[
    "Action",
    "Adventure",
    "Animation",
    "Comedy",
    "Crime",
    "Documentary",
    "Drama",
    "Family",
    "Fantasy",
    "Kids",
    "Mystery",
    "Reality",
    "Sci-Fi",
    "War",
    "Western",
];

fn table(kind: Kind) -> &'static [(u32, &'static [&'static str])] {
    match kind {
        Kind::Movie => MOVIE,
        Kind::Tv => TV,
    }
}

/// The Phoenix keys of a TMDB genre id (empty when unknown).
#[must_use]
pub fn phoenix_keys(kind: Kind, tmdb_id: u32) -> &'static [&'static str] {
    table(kind)
        .iter()
        .find(|(id, _)| *id == tmdb_id)
        .map_or(&[], |(_, keys)| keys)
}

/// Phoenix keys of a list of genre ids, deduplicated, in order.
#[must_use]
pub fn phoenix_keys_of(kind: Kind, ids: impl IntoIterator<Item = u32>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        for k in phoenix_keys(kind, id) {
            if !out.iter().any(|o| o == k) {
                out.push((*k).to_owned());
            }
        }
    }
    out
}

/// TMDB genre ids that mean Phoenix key `key` (any case; "science fiction"
/// and "scifi" mean "Sci-Fi").
#[must_use]
pub fn tmdb_ids(kind: Kind, key: &str) -> Vec<u32> {
    let key = match key.trim().to_ascii_lowercase().as_str() {
        "science fiction" | "science-fiction" | "scifi" => "sci-fi".to_owned(),
        "sports" => "sport".to_owned(),
        other => other.to_owned(),
    };
    table(kind)
        .iter()
        .filter(|(_, keys)| keys.iter().any(|k| k.eq_ignore_ascii_case(&key)))
        .map(|(id, _)| *id)
        .collect()
}

/// The genre ids of the other kind that mean the same as `ids` (movies and
/// shows number and split their genres differently).
#[must_use]
pub fn translate(from: Kind, to: Kind, ids: &[u32]) -> Vec<u32> {
    if from == to {
        return ids.to_vec();
    }
    let mut out = Vec::new();
    for key in phoenix_keys_of(from, ids.iter().copied()) {
        for id in tmdb_ids(to, &key) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

/// Genre keys for the Browse filter.
#[must_use]
pub fn filter_keys(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Movie => MOVIE_FILTER,
        Kind::Tv => TV_FILTER,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genre_split_tv_combined() {
        assert_eq!(phoenix_keys(Kind::Tv, 10759), &["Action", "Adventure"]);
        assert_eq!(
            phoenix_keys_of(Kind::Tv, [10765, 18, 10759]),
            vec!["Sci-Fi", "Fantasy", "Drama", "Action", "Adventure"]
        );
        assert_eq!(tmdb_ids(Kind::Tv, "fantasy"), vec![10765]);
        assert_eq!(tmdb_ids(Kind::Movie, "science fiction"), vec![878]);
        assert!(phoenix_keys(Kind::Movie, 1).is_empty());
    }

    #[test]
    fn genres_translate_between_kinds() {
        let to_movies = |ids: &[u32]| translate(Kind::Tv, Kind::Movie, ids);
        assert_eq!(to_movies(&[10765, 18]), vec![878, 14, 18]);
        assert_eq!(translate(Kind::Movie, Kind::Tv, &[28, 12, 80]), [10759, 80]);
        // Horror has no show genre; an id both know stays.
        assert!(translate(Kind::Movie, Kind::Tv, &[27]).is_empty());
        assert_eq!(translate(Kind::Tv, Kind::Tv, &[10765]), vec![10765]);
    }

    #[test]
    fn every_filter_key_has_an_id() {
        for kind in [Kind::Movie, Kind::Tv] {
            for k in filter_keys(kind) {
                assert!(!tmdb_ids(kind, k).is_empty(), "{k}");
            }
        }
    }
}
