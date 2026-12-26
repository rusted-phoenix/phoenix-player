//! The Theme filter of Movies and Series (ADR 0077): the subjects a pick can name
//! as its reason, each with the TMDB keywords that stand for it. A theme shows
//! on a page only where it has enough titles.

use crate::concepts::CONCEPTS;
use phoenix_tmdb::Kind;

/// A subject to browse by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    /// [`crate::ListQuery::theme`] key, one with a caption ([`crate::has_caption`]).
    pub key: String,
    /// There are movies about it.
    pub movies: bool,
    /// There are series about it.
    pub shows: bool,
    /// Lowercase English words that mean it ("bank robbery"), to search by.
    pub words: Vec<String>,
}

/// Where a theme has titles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum On {
    Both,
    Movies,
}
use On::{Both, Movies};

/// Theme key and TMDB keyword ids, checked on live TMDB, 2026-12-26: what the
/// first titles are, and that a page has at least seven with 100+ votes (then
/// there are some twenty in all). Without the Wild West and music, which are
/// genres already.
const ENTRIES: &[(On, &str, &[u64])] = &[
    (Both, "alien-invasion", &[14909]),
    (Both, "aliens", &[9951, 4862, 9739, 160_515, 163_252, 9738]),
    (
        Both,
        "ancient-world",
        &[5049, 1405, 157_894, 162_861, 14704, 317_728],
    ),
    (
        Both,
        "aristocracy",
        &[15060, 195_013, 208_570, 155_697, 165_282],
    ),
    (Both, "body-swap", &[33721]),
    (Movies, "boxing", &[209_476, 2792]),
    (Both, "cannibal", &[14895, 278_235]),
    (Both, "christmas", &[207_317, 1991]),
    (Movies, "circus", &[291, 207_545, 3473]),
    (Both, "civil-war", &[179_585, 393]),
    (Both, "cold-case", &[210_662]),
    (Both, "cold-war", &[2106, 292]),
    (Both, "college", &[3616, 13160, 207_844, 8039]),
    (Both, "coming-of-age", &[10683]),
    (Both, "con-artist", &[3202, 10453, 11454, 159_607]),
    (Both, "cooking", &[1918, 18293]),
    (Both, "courtroom", &[33519, 11038, 3012, 222_517, 207_240]),
    (Both, "cyberpunk", &[12190]),
    (Both, "dance", &[1691, 246, 733, 10551, 10104]),
    (Both, "deadly-game", &[295_702, 220_572]),
    (Both, "dinosaur", &[12616, 1720]),
    (
        Both,
        "disaster",
        &[10617, 189_411, 5096, 3521, 3347, 2215, 2213, 6941],
    ),
    (Both, "dreams", &[1566]),
    (
        Both,
        "drugs",
        &[2231, 2149, 2150, 18026, 10175, 2671, 3391, 11733, 14658],
    ),
    (Both, "dystopia", &[4565, 178_712]),
    (Both, "epic-fantasy", &[211_227, 234_213, 170_362, 603]),
    (
        Both,
        "expedition",
        &[6956, 1963, 1454, 11088, 157_155, 197_052],
    ),
    (Both, "fairy-tale", &[3205, 179_411]),
    (Both, "fashion", &[15479, 7024, 236_197, 275_133]),
    (Both, "filmmaking", &[33490, 886, 12396, 235_736, 263_398]),
    (Both, "forensics", &[11727, 6780, 156_179, 160_313]),
    (Both, "found-footage", &[163_053]),
    (Both, "ghost", &[162_846, 3358, 10224, 156_580, 3350]),
    (Both, "heist", &[10051, 642, 15363, 6168, 14789, 11728]),
    (Both, "hitman", &[2708, 177_964, 166_571, 782]),
    (Both, "journalism", &[917, 736, 12193, 195_240]),
    (Both, "kaiju", &[161_791, 11100, 257_384]),
    (Both, "magic", &[2343, 177_912, 10821, 5147]),
    (Movies, "magician", &[236_458, 210_730, 2594]),
    (
        Both,
        "martial-arts",
        &[779, 780, 10278, 184_656, 3436, 14941],
    ),
    (
        Both,
        "medieval-warfare",
        &[161_257, 10466, 10982, 2868, 326_020],
    ),
    (
        Both,
        "mind-bending",
        &[157_171, 186_760, 275_311, 326_438, 174_089],
    ),
    (
        Both,
        "missing-person",
        &[156_091, 10941, 156_948, 197_430, 222_665],
    ),
    (Both, "mythology", &[2035, 2036, 179_101, 187_301, 180_548]),
    (Both, "noir", &[207_268, 9807, 178_657]),
    (Both, "occult", &[6158, 156_174, 209_568, 3099, 163_055]),
    (
        Both,
        "organized-crime",
        &[3149, 10291, 10391, 11578, 1794, 15011, 9730, 33421, 190_636],
    ),
    (
        Both,
        "outbreak",
        &[188_957, 188_973, 17995, 9744, 188_959, 6898],
    ),
    (
        Both,
        "parallel-worlds",
        &[33465, 9820, 243_230, 336_874, 245_157, 12446],
    ),
    (Both, "pirate", &[12988, 185_200]),
    (Both, "police-corruption", &[11734, 11719, 267_608, 11730]),
    (
        Both,
        "political-conspiracy",
        &[10410, 298_532, 181_635, 162_300, 181_659, 215_664, 11208],
    ),
    (Both, "possession", &[2626, 161_261, 159_940, 10375]),
    (Both, "post-apocalyptic", &[4458, 359_337, 12332, 10150]),
    (Both, "prison", &[378, 9777, 2501, 207_445]),
    (Both, "psychic", &[5086, 9815, 14742, 1475, 10170, 170_620]),
    (Both, "psychological-thriller", &[12565, 295_907]),
    (Both, "racing", &[830, 10039, 14725]),
    (Both, "revenge", &[9748, 232_766, 162_388]),
    (Both, "road-trip", &[7312, 167_043]),
    (Both, "robots-ai", &[310, 14544, 803, 679, 1373, 220_903]),
    (Both, "samurai", &[1462, 155_198, 186_753]),
    (Both, "serial-killer", &[10714, 14676, 17987, 220_455]),
    (Movies, "shark", &[15097, 2988]),
    (Both, "simulated-reality", &[4563, 238_719, 2423]),
    (Both, "slasher", &[12339, 305_666]),
    (
        Both,
        "space",
        &[9882, 3801, 161_176, 14626, 252_937, 156_039, 252_634],
    ),
    (
        Both,
        "space-exploration",
        &[191_132, 4040, 1432, 839, 7422, 209_280],
    ),
    (
        Both,
        "sports",
        &[6075, 6496, 579, 1480, 2070, 8338, 6483, 2702, 1488],
    ),
    (
        Both,
        "spy",
        &[470, 4289, 5265, 3278, 14555, 332_774, 9846, 3037],
    ),
    (
        Both,
        "superhero",
        &[9715, 155_030, 163_074, 194_404, 158_456],
    ),
    (Both, "survival", &[10349, 15354, 328_072, 155_746, 9743]),
    (Movies, "theatre", &[10965, 156_028, 4333, 284_103]),
    (Both, "time-loop", &[10854]),
    (Both, "time-travel", &[4379, 5455, 208_757]),
    (Both, "undercover", &[1568, 4654, 11199, 12347]),
    (Both, "vampire", &[3133, 261_274]),
    (Both, "video-game", &[282, 10439]),
    (Movies, "vietnam-war", &[2957]),
    (Both, "vigilante", &[7002, 266_013, 193_551]),
    (Both, "viking", &[5895]),
    (Both, "werewolf", &[12564, 228_001]),
    (Both, "witch", &[616, 40931, 157_667]),
    (Movies, "ww1", &[2504, 230_915]),
    (Both, "ww2", &[1956, 279_911, 9156, 3365, 9904, 161_246]),
    (Both, "zombie", &[12377, 186_565]),
];

fn entry(key: &str) -> Option<&'static (On, &'static str, &'static [u64])> {
    ENTRIES.iter().find(|(_, k, _)| *k == key)
}

/// Every theme, by key.
pub(crate) fn theme_list() -> Vec<Theme> {
    let words = |key: &str| {
        let concept = CONCEPTS.iter().find(|c| c.key == key);
        let words = concept.map_or("", |c| c.words).split(',');
        let words = words.map(|w| w.split_whitespace().collect::<Vec<_>>().join(" "));
        words.filter(|w| !w.is_empty()).collect()
    };
    ENTRIES
        .iter()
        .map(|(on, key, _)| Theme {
            key: (*key).to_owned(),
            movies: true,
            shows: *on == Both,
            words: words(key),
        })
        .collect()
}

/// The keywords behind a [`crate::ListQuery::theme`] key; `None` for a key with
/// nothing for `kind`.
pub(crate) fn theme_ids(kind: Kind, key: &str) -> Option<&'static [u64]> {
    let (on, _, ids) = entry(key.trim())?;
    (kind == Kind::Movie || *on == Both).then_some(*ids)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_theme_has_a_name_words_and_keywords() {
        let mut seen = HashSet::new();
        for theme in theme_list() {
            assert!(crate::has_caption(&theme.key), "{}", theme.key);
            assert!(!theme.words.is_empty(), "{}", theme.key);
            assert!(seen.insert(theme.key.clone()), "{} twice", theme.key);
            let ids = theme_ids(Kind::Movie, &theme.key).unwrap();
            let once: HashSet<_> = ids.iter().collect();
            assert!(!ids.is_empty() && once.len() == ids.len(), "{}", theme.key);
        }
        assert!(seen.len() > 80);
    }

    #[test]
    fn a_theme_is_only_offered_where_it_has_titles() {
        let has = |kind, key| theme_ids(kind, key).is_some();
        assert!(has(Kind::Movie, "time-travel") && has(Kind::Tv, "time-travel"));
        assert!(has(Kind::Movie, "shark") && !has(Kind::Tv, "shark"));
        assert!(!has(Kind::Movie, "no-such-theme"));
        let shark = theme_list().into_iter().find(|t| t.key == "shark").unwrap();
        assert!(shark.movies && !shark.shows);
    }

    #[test]
    fn themes_are_found_by_other_words_too() {
        let heist = theme_list().into_iter().find(|t| t.key == "heist").unwrap();
        assert!(heist.words.iter().any(|w| w == "bank robbery"));
        // The table breaks long lines; a word keeps single spaces.
        assert!(heist.words.iter().all(|w| !w.contains("  ")));
    }
}
