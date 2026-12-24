//! Genres that often go together. TMDB's tags have gaps: one crime film is
//! also tagged as a thriller, the next one like it isn't. A genre only one of
//! two titles has therefore counts in part when the other has a related one.

use phoenix_tmdb::Kind;

/// How far one genre stands in for another, by TMDB id (smaller id first), 0
/// to 1: one and a half times the normalized pointwise mutual information of
/// the two among 1,464 films and 1,029 series of all periods with many votes.
/// Animation, family and kids aren't here: they are formats, which the score
/// compares on its own.
const FILMS: &[(u32, u32, f32)] = &[
    (12, 14, 0.35),    // adventure, fantasy
    (12, 28, 0.42),    // adventure, action
    (12, 878, 0.34),   // adventure, science fiction
    (14, 35, 0.06),    // fantasy, comedy
    (18, 36, 0.35),    // drama, history
    (18, 10402, 0.14), // drama, music
    (18, 10749, 0.22), // drama, romance
    (18, 10752, 0.25), // drama, war
    (27, 53, 0.22),    // horror, thriller
    (27, 878, 0.17),   // horror, science fiction
    (27, 9648, 0.25),  // horror, mystery
    (28, 53, 0.26),    // action, thriller
    (28, 80, 0.12),    // action, crime
    (28, 878, 0.45),   // action, science fiction
    (35, 10402, 0.13), // comedy, music
    (35, 10749, 0.26), // comedy, romance
    (36, 10752, 0.68), // history, war
    (53, 80, 0.37),    // thriller, crime
    (53, 878, 0.05),   // thriller, science fiction
    (53, 9648, 0.37),  // thriller, mystery
    (80, 9648, 0.27),  // crime, mystery
];
const SERIES: &[(u32, u32, f32)] = &[
    (18, 80, 0.28),       // drama, crime
    (18, 9648, 0.19),     // drama, mystery
    (18, 10766, 0.12),    // drama, soap
    (18, 10768, 0.09),    // drama, war & politics
    (80, 9648, 0.37),     // crime, mystery
    (10759, 10765, 0.55), // action & adventure, sci-fi & fantasy
    (10759, 10768, 0.09), // action & adventure, war & politics
];

/// How far a title with the genres `others` counts as one of `genre`, which it
/// isn't tagged with, 0 to 1.
pub(super) fn stand_in(kind: Kind, genre: u32, others: &[u32]) -> f32 {
    let table = match kind {
        Kind::Movie => FILMS,
        Kind::Tv => SERIES,
    };
    table
        .iter()
        .filter(|(a, b, _)| *a == genre && others.contains(b) || *b == genre && others.contains(a))
        .fold(0.0, |best, (_, _, related)| best.max(*related))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_are_in_order_and_name_each_pair_once() {
        for table in [FILMS, SERIES] {
            assert!(table.is_sorted_by(|x, y| (x.0, x.1) < (y.0, y.1)));
            assert!(table.iter().all(|(a, b, r)| a < b && *r > 0.0 && *r < 1.0));
        }
    }

    #[test]
    fn the_closest_genre_stands_in_whichever_way_round() {
        assert_eq!(stand_in(Kind::Movie, 80, &[18, 53, 28]), 0.37);
        assert_eq!(stand_in(Kind::Movie, 53, &[80]), 0.37);
        // Comedy is no war film, and film genres say nothing about series.
        assert_eq!(stand_in(Kind::Movie, 10752, &[35]), 0.0);
        assert_eq!(stand_in(Kind::Tv, 53, &[80]), 0.0);
        assert_eq!(stand_in(Kind::Movie, 80, &[]), 0.0);
        // Formats are compared elsewhere.
        assert_eq!(stand_in(Kind::Movie, 16, &[10751, 12, 14]), 0.0);
    }
}
