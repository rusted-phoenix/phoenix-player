//! Genres that often go together. TMDB's tags have gaps: one crime film is
//! also tagged as a thriller, the next one like it isn't. A genre only one of
//! two titles has therefore counts in part when the other has a related one.

use phoenix_tmdb::Kind;

/// How far one genre stands in for another, by TMDB id (smaller id first), 0
/// to 1: one and a half times the normalized pointwise mutual information of
/// the two, so how much more often than by chance they go together.
///
/// Counted only from the Wikidata facts that come with the app (CC0,
/// `bundle.rs`): 2,181 films at least 40 Wikipedias write about and 1,025 series
/// at least 25 do. The test `the_tables_follow_from_the_bundled_facts` has the
/// whole method, with what counts as which genre, and counts them again.
///
/// Animation, family and kids aren't here: they are formats, which the score
/// compares on its own.
#[rustfmt::skip]
const FILMS: &[(u32, u32, f32)] = &[
    (12, 14, 0.41),       // adventure, fantasy
    (12, 28, 0.39),       // adventure, action
    (12, 36, 0.19),       // adventure, history
    (12, 878, 0.38),      // adventure, science fiction
    (14, 27, 0.25),       // fantasy, horror
    (14, 28, 0.05),       // fantasy, action
    (14, 35, 0.12),       // fantasy, comedy
    (14, 878, 0.19),      // fantasy, science fiction
    (14, 10402, 0.31),    // fantasy, music
    (18, 36, 0.26),       // drama, history
    (18, 80, 0.11),       // drama, crime
    (18, 9648, 0.15),     // drama, mystery
    (18, 10749, 0.25),    // drama, romance
    (18, 10752, 0.27),    // drama, war
    (27, 53, 0.39),       // horror, thriller
    (27, 878, 0.23),      // horror, science fiction
    (27, 9648, 0.44),     // horror, mystery
    (28, 37, 0.08),       // action, western
    (28, 53, 0.40),       // action, thriller
    (28, 80, 0.17),       // action, crime
    (28, 878, 0.51),      // action, science fiction
    (35, 10402, 0.25),    // comedy, music
    (35, 10749, 0.24),    // comedy, romance
    (36, 10752, 0.56),    // history, war
    (37, 80, 0.11),       // western, crime
    (53, 80, 0.57),       // thriller, crime
    (53, 878, 0.10),      // thriller, science fiction
    (53, 9648, 0.60),     // thriller, mystery
    (80, 9648, 0.59),     // crime, mystery
    (10402, 10749, 0.26), // music, romance
];
#[rustfmt::skip]
const SERIES: &[(u32, u32, f32)] = &[
    (18, 37, 0.15),       // drama, western
    (18, 80, 0.34),       // drama, crime
    (18, 9648, 0.17),     // drama, mystery
    (18, 10766, 0.15),    // drama, soap
    (18, 10768, 0.09),    // drama, war & politics
    (80, 9648, 0.48),     // crime, mystery
    (10759, 10765, 0.53), // action & adventure, sci-fi & fantasy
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
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    /// The words in the name of a Wikidata genre that make it one of ours, by
    /// what they mean ("heist film" is a crime film). A name can be several.
    const FILM_WORDS: &[(u32, &str)] = &[
        (
            28,
            "action|martial arts|kung fu|ninja|superhero|girls with guns|vigilante|samurai|wuxia",
        ),
        (
            12,
            "adventure|swashbuckler|pirate film|treasure hunt|sword and sandal|sword and sorcery",
        ),
        (35, "comed|sitcom|parody|slapstick|satir|mockumentary|humor"),
        (
            80,
            "crime|gangster|heist|noir|police|detective|cop film|mafia|yakuza|prison film|hood film|giallo",
        ),
        (18, "drama|telenovela|sageuk|tragicomedy"),
        (
            14,
            "fantasy|fairy tale|sword and sorcery|magical girl|magic realist",
        ),
        (36, "histor|period drama|sword and sandal|medieval|sageuk"),
        (
            27,
            "horror|slasher|zombie|vampire|werewolf|splatter|giallo|satanic|ghost film|monster film",
        ),
        (10402, "music|concert"),
        (9648, "mystery|detective|giallo|whodunit"),
        (10749, "romance|romantic"),
        (
            878,
            "science fiction|cyberpunk|dystopian|apocalyptic|alien invasion|time travel|space opera|biopunk|steampunk|mecha|kaiju|space western",
        ),
        (53, "thriller|suspense|giallo|spy film|espionage"),
        (10752, " war | partisan"),
        (37, "western"),
        (99, "documentary"),
    ];
    /// Series: as films, but some of TMDB's genres are two in one.
    const SERIES_WORDS: &[(u32, &[u32], &str)] = &[
        (10759, &[28, 12], "tokusatsu"),
        (35, &[35], ""),
        (80, &[80], ""),
        (18, &[18], ""),
        (9648, &[9648], ""),
        (10765, &[878, 14], ""),
        (10766, &[], "soap|telenovela"),
        (10768, &[10752], "politic"),
        (37, &[37], ""),
        (10764, &[], "reality|game show|talent show"),
        (10763, &[], " news "),
        (10767, &[], "talk show"),
        (99, &[99], "docu"),
    ];

    fn has(name: &str, words: &str) -> bool {
        words.split('|').any(|w| !w.is_empty() && name.contains(w))
    }

    /// Our genres a Wikidata genre stands for.
    fn genres_of(name: &str, series: bool) -> Vec<u32> {
        let spaced = |c: char| if c.is_alphanumeric() { c } else { ' ' };
        let name: String = name.to_lowercase().chars().map(spaced).collect();
        // A live-action film isn't an action film.
        let name = format!(" {name} ").replace("live action", "");
        let of_film = |id: u32| {
            let words = FILM_WORDS.iter().find(|(g, _)| *g == id);
            words.is_some_and(|(_, words)| has(&name, words))
        };
        if series {
            let own = SERIES_WORDS
                .iter()
                .filter(|(_, films, words)| films.iter().any(|g| of_film(*g)) || has(&name, words));
            own.map(|(id, ..)| *id).collect()
        } else {
            let all = FILM_WORDS.iter().map(|(id, _)| *id);
            all.filter(|id| of_film(*id)).collect()
        }
    }

    /// Counts a table from the bundled facts. Only pairs at least eight titles
    /// have, and with a weight that matters.
    fn count(series: bool, editions: u16) -> BTreeMap<(u32, u32), f64> {
        let bundle = crate::bundle::Bundle::get().unwrap();
        let (mut titles, mut one, mut both) = (0.0_f64, BTreeMap::new(), BTreeMap::new());
        for names in bundle.genre_names(series, editions) {
            let own: BTreeSet<u32> = names.iter().flat_map(|n| genres_of(n, series)).collect();
            titles += f64::from(u8::from(!own.is_empty()));
            for a in &own {
                *one.entry(*a).or_insert(0.0) += 1.0;
                for b in own.range(a + 1..) {
                    *both.entry((*a, *b)).or_insert(0.0) += 1.0;
                }
            }
        }
        let weight = |((a, b), n): ((u32, u32), f64)| {
            let related = (n * titles / (one[&a] * one[&b])).ln() / -(n / titles).ln();
            let weight = (150.0 * related).round() / 100.0;
            (n >= 8.0 && weight >= 0.05).then_some(((a, b), weight))
        };
        both.into_iter().filter_map(weight).collect()
    }

    /// Renewed facts may move the weights a little; when they move far, take
    /// over the table this prints.
    #[test]
    fn the_tables_follow_from_the_bundled_facts() {
        for (table, series, editions) in [(FILMS, false, 40), (SERIES, true, 25)] {
            let counted = count(series, editions);
            let shipped: BTreeMap<_, _> = table.iter().map(|(a, b, r)| ((*a, *b), *r)).collect();
            let pairs: BTreeSet<_> = counted.keys().chain(shipped.keys()).collect();
            let far = pairs.into_iter().any(|pair| {
                let new = counted.get(pair).copied().unwrap_or(0.0);
                let old = shipped.get(pair).copied().map_or(0.0, f64::from);
                (new - old).abs() > 0.1
            });
            assert!(!far, "series {series}: {counted:#?}");
        }
    }

    #[test]
    fn the_tables_are_in_order_and_name_each_pair_once() {
        for table in [FILMS, SERIES] {
            assert!(table.is_sorted_by(|x, y| (x.0, x.1) < (y.0, y.1)));
            assert!(table.iter().all(|(a, b, r)| a < b && *r > 0.0 && *r < 1.0));
        }
    }

    #[test]
    fn the_closest_genre_stands_in_whichever_way_round() {
        assert_eq!(stand_in(Kind::Movie, 80, &[18, 53, 28]), 0.57);
        assert_eq!(stand_in(Kind::Movie, 53, &[80]), 0.57);
        // Comedy is no war film, and film genres say nothing about series.
        assert_eq!(stand_in(Kind::Movie, 10752, &[35]), 0.0);
        assert_eq!(stand_in(Kind::Tv, 53, &[80]), 0.0);
        assert_eq!(stand_in(Kind::Movie, 80, &[]), 0.0);
        // Formats are compared elsewhere.
        assert_eq!(stand_in(Kind::Movie, 16, &[10751, 12, 14]), 0.0);
    }
}
