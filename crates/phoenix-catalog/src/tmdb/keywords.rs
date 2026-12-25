//! What TMDB keywords say about how alike two titles are.
//!
//! A shared keyword counts by how rare it is: "advertising agency" links two
//! shows, "murder" hardly does. TMDB also tags moods ("hopeful", "intense")
//! and places; those say little about what a title is like.

use crate::concepts::Concept;
use crate::themes;
use phoenix_tmdb::{Keyword, Kind};
use std::collections::{HashMap, HashSet};

/// Keywords of one title that get their own search.
pub(super) const MAX_SEARCHES: usize = 20;
/// A keyword on more titles than this describes nothing in particular, so the
/// titles that have it are no candidates.
const COMMON: u32 = 4_000;
/// How keywords are weighed against each other.
#[derive(Clone, Copy)]
pub(super) struct Weighing {
    /// Rarity stops counting here, so an odd tag can't decide.
    max: f32,
    /// How much more a curated subject (vampires, a heist) counts at most.
    subject: f32,
}

impl Weighing {
    /// Subjects that are often a detail (a dog, the police) gain less.
    fn emphasis(self, concept: Option<&Concept>) -> f32 {
        1.0 + concept.map_or(0.0, |c| (self.subject - 1.0) * c.weight)
    }
}

/// For one title. Recent hits carry dozens of odd tags that would drown out
/// what they are about; 5 is about 270 movies.
pub(super) const ONE_TITLE: Weighing = Weighing {
    max: 5.0,
    subject: 2.0,
};
/// For a viewer's favourites, which back each other up; 6 is about 100 movies.
pub(super) const FAVOURITES: Weighing = Weighing {
    max: 6.0,
    subject: 1.0,
};
/// Weight of a seed keyword whose number of titles isn't known.
const UNKNOWN_WEIGHT: f32 = 4.0;
/// A related keyword ("vampire hunter" for "vampire") against the same one.
/// Less for subjects that are often a detail, by their weight.
const RELATED: f32 = 0.5;
/// One about a close subject ("con artist" for "heist") against the same one.
const CLOSE: f32 = 0.25;
/// Weight taken as unshared in every comparison, about two subjects: with only
/// a few keywords to go by, sharing one of them is no proof of being alike.
const DOUBT: f32 = 20.0;

/// Added weight from which a keyword list is so long that it drowns out what
/// the title is about, some twenty keywords.
const LONG_LIST: f32 = 150.0;
/// How alike a title with the same main subject is at least, if the list is
/// that long.
const SAME_POINT: f32 = 0.3;

/// How a title was made or released, not what it is like.
const PRODUCTION: &[&str] = &[
    "3d",
    "aftercreditsstinger",
    "duringcreditsstinger",
    "franchise",
    "imax",
    "independent film",
    "live action and animation",
    "live action remake",
    "prequel",
    "reboot",
    "remake",
    "sequel",
    "short film",
    "spin off",
    "spin-off",
    "tv movie",
    "woman director",
];

/// TMDB's mood tags, sorted.
const MOODS: &[&str] = &[
    "absurd",
    "admiring",
    "adoring",
    "aggressive",
    "ambiguous",
    "ambivalent",
    "amused",
    "angry",
    "antagonistic",
    "anxious",
    "apathetic",
    "appreciative",
    "arrogant",
    "assertive",
    "audacious",
    "awestruck",
    "baffled",
    "bewildered",
    "biting",
    "bold",
    "callous",
    "candid",
    "casual",
    "cautionary",
    "cheerful",
    "comforting",
    "comical",
    "compassionate",
    "complex",
    "conceited",
    "condescending",
    "confused",
    "contemplative",
    "contemptuous",
    "critical",
    "cruel",
    "curious",
    "cynical",
    "defiant",
    "demeaning",
    "depressing",
    "derisive",
    "derogatory",
    "desperate",
    "detached",
    "didactic",
    "dignified",
    "direct",
    "distressing",
    "disturbed",
    "dramatic",
    "earnest",
    "egotistical",
    "embarrassed",
    "empathetic",
    "enchant",
    "enthusiastic",
    "euphoric",
    "excited",
    "exhilarated",
    "familiar",
    "farcical",
    "foreboding",
    "frantic",
    "frightened",
    "frustrated",
    "gentle",
    "ghoulish",
    "grand",
    "harsh",
    "hilarious",
    "hopeful",
    "horrified",
    "hostile",
    "humble",
    "impassioned",
    "incredulous",
    "indifferent",
    "inflammatory",
    "informative",
    "inspirational",
    "intense",
    "introspective",
    "ironic",
    "joyful",
    "joyous",
    "lighthearted",
    "loving",
    "lyrical",
    "malicious",
    "melancholy",
    "mischievous",
    "nostalgic",
    "optimistic",
    "pessimistic",
    "philosophical",
    "playful",
    "powerful",
    "pretentious",
    "provocative",
    "relaxed",
    "romantic",
    "sentimental",
    "serene",
    "sincere",
    "somber",
    "suspenseful",
    "sympathetic",
    "tense",
    "thoughtful",
    "tragic",
    "understated",
    "urgent",
    "vibrant",
    "vindictive",
    "whimsical",
    "witty",
    "zealous",
];

/// Places without TMDB's usual "city, country" form.
const PLACES: &[&str] = &[
    "america",
    "china",
    "england",
    "europe",
    "france",
    "germany",
    "india",
    "italy",
    "japan",
    "mexico",
    "new york city",
    "russia",
    "spain",
    "usa",
];

/// On every other film: says where the story is from, not what it is.
const FROM_A_BOOK: &str = "based on novel or book";

/// What kind of tag a keyword is: 0 for production, little for moods, half
/// for places, 1 for everything that describes the title.
pub(super) fn relevance(name: &str) -> f32 {
    let name = name.trim().to_lowercase();
    if name.is_empty() || PRODUCTION.contains(&name.as_str()) {
        0.0
    } else if name == FROM_A_BOOK || MOODS.binary_search(&name.as_str()).is_ok() {
        0.3
    } else if PLACES.contains(&name.as_str()) || name.contains(", ") {
        0.5
    } else {
        1.0
    }
}

/// How much a keyword on `titles` known titles tells.
#[allow(clippy::cast_precision_loss)] // counts far below f32's exact range
fn rarity(kind: Kind, titles: u32, max: f32) -> f32 {
    let known: f32 = match kind {
        Kind::Movie => 40_000.0,
        Kind::Tv => 12_000.0,
    };
    (known / (1.0 + titles.max(1) as f32)).ln().clamp(0.0, max)
}

/// How telling a keyword is for a taste, 0 to 1: `titles` known titles have
/// it, if known.
pub(super) fn telling(kind: Kind, relevance: f32, titles: Option<u32>) -> f32 {
    relevance * titles.map_or(UNKNOWN_WEIGHT, |n| rarity(kind, n, FAVOURITES.max)) / FAVOURITES.max
}

/// The keywords worth searching titles with, in TMDB's order.
pub(super) fn searchable(keywords: &[Keyword]) -> Vec<u64> {
    let mut seen = HashSet::new();
    keywords
        .iter()
        .filter(|k| relevance(&k.name) >= 0.5 && seen.insert(k.id))
        .map(|k| k.id)
        .take(MAX_SEARCHES)
        .collect()
}

/// Whether the titles with a keyword are candidates: not when it is common.
pub(super) fn finds_candidates(titles: u32) -> bool {
    titles <= COMMON
}

/// A title's keywords, weighted, to compare other titles with.
pub(super) struct SeedKeywords {
    kind: Kind,
    /// Keyword id → weight and the curated theme it belongs to.
    weights: HashMap<u64, (f32, Option<&'static Concept>)>,
    by: Weighing,
    norm: f32,
    /// Strong subjects several of the keywords name ("vampire", "vampire
    /// hunter"): what the title is about. Only for a [`LONG_LIST`].
    main: Vec<&'static str>,
}

impl SeedKeywords {
    /// `titles`: keyword id → how many known titles have it.
    pub(super) fn new(
        kind: Kind,
        keywords: &[Keyword],
        titles: &HashMap<u64, u32>,
        by: Weighing,
    ) -> Self {
        let weights: HashMap<u64, (f32, Option<&'static Concept>)> = keywords
            .iter()
            .filter_map(|k| {
                let rare = titles
                    .get(&k.id)
                    .map_or(UNKNOWN_WEIGHT, |n| rarity(kind, *n, by.max));
                let theme = concept(k);
                let w = relevance(&k.name) * rare * by.emphasis(theme);
                (w > 0.0).then_some((k.id, (w, theme)))
            })
            .collect();
        let norm = sum(weights.values().map(|(w, _)| *w));
        let mut main = Vec::new();
        if norm >= LONG_LIST {
            let mut named = HashMap::new();
            for (_, theme) in weights.values() {
                if let Some(c) = theme.filter(|c| c.weight >= 1.0) {
                    *named.entry(c.key).or_insert(0) += 1;
                }
            }
            main.extend(named.into_iter().filter(|(_, n)| *n > 1).map(|(k, _)| k));
        }
        Self {
            kind,
            weights,
            by,
            norm,
            main,
        }
    }

    /// Weight of one keyword.
    pub(super) fn weight(&self, id: u64) -> f32 {
        self.weights.get(&id).map_or(0.0, |(w, _)| *w)
    }

    /// How much of the seed the keywords of added weight `found` stand for, 0
    /// to 1.
    pub(super) fn share(&self, found: f32) -> f32 {
        if self.norm > 0.0 {
            (found / self.norm).min(1.0)
        } else {
            0.0
        }
    }

    /// How alike `keywords` are to the seed's: 0 for nothing shared, near 1
    /// for the same long list. Titles with long keyword lists don't win by length.
    pub(super) fn fit(&self, keywords: &[Keyword]) -> f32 {
        let mut ids = HashSet::new();
        let mut concepts = HashSet::new();
        let mut families = HashSet::new();
        let mut own = Vec::with_capacity(keywords.len());
        for k in keywords {
            if ids.insert(k.id) {
                let theme = concept(k);
                let more = self.by.emphasis(theme);
                own.push(self.weights.get(&k.id).map_or_else(
                    || relevance(&k.name) * rarity(self.kind, 30, self.by.max) * more,
                    |(w, _)| *w,
                ));
                concepts.extend(theme.map(|c| c.key));
                families.extend(theme.map(|c| c.family));
            }
        }
        let shared = sum(self.weights.iter().filter_map(|(id, (w, theme))| {
            if ids.contains(id) {
                Some(*w)
            } else {
                let theme = theme.as_ref()?;
                if concepts.contains(theme.key) {
                    Some(w * theme.weight * RELATED)
                } else {
                    families
                        .contains(theme.family)
                        .then_some(w * theme.weight * CLOSE)
                }
            }
        }));
        let norm = ((self.norm + DOUBT) * (sum(own.into_iter()) + DOUBT)).sqrt();
        let fit = (shared / norm).min(1.0);
        if self.main.iter().any(|k| concepts.contains(k)) {
            fit.max(SAME_POINT)
        } else {
            fit
        }
    }
}

/// The curated theme a keyword belongs to.
fn concept(k: &Keyword) -> Option<&'static Concept> {
    themes::keyword_theme(k.id, &k.name).and_then(|(key, _)| themes::concept_of_key(&key))
}

/// Adds up in a fixed order: maps iterate in random order, and a float sum in
/// another order can flip an exact tie.
fn sum(weights: impl Iterator<Item = f32>) -> f32 {
    let mut v: Vec<f32> = weights.collect();
    v.sort_by(f32::total_cmp);
    v.iter().sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kw(id: u64, name: &str) -> Keyword {
        Keyword {
            id,
            name: name.into(),
        }
    }

    #[test]
    fn a_rare_shared_keyword_beats_a_common_one_and_moods_hardly_count() {
        let seed = [
            kw(1, "advertising agency"),
            kw(2, "murder"),
            kw(3, "hopeful"),
        ];
        let titles = HashMap::from([(1, 20), (2, 3_500), (3, 90)]);
        let s = SeedKeywords::new(Kind::Movie, &seed, &titles, ONE_TITLE);
        let rare = s.fit(&[kw(1, "advertising agency"), kw(9, "lighthouse")]);
        let common = s.fit(&[kw(2, "murder"), kw(9, "lighthouse")]);
        let mood = s.fit(&[kw(3, "hopeful"), kw(9, "lighthouse")]);
        assert!(rare > 1.5 * common, "{rare} {common}");
        assert!(common > mood && mood > 0.0, "{common} {mood}");
        assert!(s.fit(&seed) > rare && s.fit(&seed) < 1.0);
        assert!(s.fit(&[]).abs() < f32::EPSILON);
    }

    #[test]
    fn a_long_keyword_list_does_not_win_by_length() {
        let seed = [kw(1, "submarine"), kw(2, "mutiny")];
        let s = SeedKeywords::new(
            Kind::Movie,
            &seed,
            &HashMap::from([(1, 80), (2, 60)]),
            ONE_TITLE,
        );
        let short = [kw(1, "submarine"), kw(5, "cold war")];
        let mut long = short.to_vec();
        long.extend((10..30).map(|i| kw(i, &format!("subject {i}"))));
        assert!(s.fit(&short) > 1.8 * s.fit(&long));
    }

    /// Recent hits carry dozens of tags, so one shared subject is a small part
    /// of the list even when it is what the film is about.
    #[test]
    fn a_vampire_film_with_a_long_keyword_list_still_brings_up_vampire_films() {
        let mut seed = vec![kw(1, "vampire"), kw(2, "vampire hunter")];
        seed.extend((10..40).map(|i| kw(i, &format!("odd detail {i}"))));
        let counts: HashMap<u64, u32> = seed.iter().map(|k| (k.id, 60)).collect();
        let fit = |seed: &[Keyword], other: &[Keyword]| {
            SeedKeywords::new(Kind::Movie, seed, &counts, ONE_TITLE).fit(other)
        };
        let vampire = [kw(1, "vampire"), kw(90, "castle")];
        let details = [kw(10, "odd detail 10"), kw(11, "odd detail 11")];
        assert!(fit(&seed, &vampire) > 1.5 * fit(&seed, &details));
        // Named only once it can be a detail like the others.
        let once: Vec<Keyword> = seed.iter().filter(|k| k.id != 2).cloned().collect();
        assert!(fit(&once, &vampire) < fit(&seed, &vampire) / 1.5);
        // A short list isn't diluted: the usual comparison decides.
        let short = [kw(1, "vampire"), kw(2, "vampire hunter"), kw(10, "x")];
        let related = [kw(3, "vampires"), kw(90, "castle"), kw(91, "opera")];
        assert!(fit(&short, &related) < SAME_POINT);
    }

    #[test]
    fn a_related_keyword_counts_less_than_the_same_one() {
        let seed = [kw(1, "vampire hunter")];
        let s = SeedKeywords::new(Kind::Movie, &seed, &HashMap::from([(1, 50)]), ONE_TITLE);
        let same = s.fit(&[kw(1, "vampire hunter")]);
        let related = s.fit(&[kw(2, "vampire")]);
        assert!(same > related && related > 0.0, "{same} {related}");
        assert!(s.fit(&[kw(3, "lighthouse")]).abs() < f32::EPSILON);
    }

    #[test]
    fn the_known_subject_outweighs_odd_tags() {
        let seed = [
            kw(1, "vampire"),
            kw(2, "lake house"),
            kw(3, "cousin"),
            kw(4, "salvation"),
        ];
        let titles = HashMap::from([(1, 450), (2, 150), (3, 40), (4, 6)]);
        let vampires = [kw(1, "vampire"), kw(8, "castle")];
        let lakes = [kw(2, "lake house"), kw(8, "castle")];
        let s = SeedKeywords::new(Kind::Movie, &seed, &titles, ONE_TITLE);
        assert!(s.fit(&vampires) > 1.1 * s.fit(&lakes));
        let plain = SeedKeywords::new(Kind::Movie, &seed, &titles, FAVOURITES);
        assert!(plain.fit(&vampires) < plain.fit(&lakes));
    }

    #[test]
    fn one_shared_keyword_proves_less_than_several() {
        let seed: Vec<Keyword> = (1..=8).map(|i| kw(i, &format!("subject {i}"))).collect();
        let titles = (1..=8).map(|i| (i, 100)).collect();
        let s = SeedKeywords::new(Kind::Tv, &seed, &titles, ONE_TITLE);
        // Its only keyword, against three of six.
        let sparse = s.fit(&seed[..1]);
        let mut rich = seed[1..4].to_vec();
        rich.extend((20..23).map(|i| kw(i, &format!("other {i}"))));
        assert!(s.fit(&rich) > 1.7 * sparse, "{} {sparse}", s.fit(&rich));
    }

    #[test]
    fn a_close_subject_counts_a_little() {
        let seed = [kw(1, "heist")];
        let s = SeedKeywords::new(Kind::Movie, &seed, &HashMap::from([(1, 300)]), ONE_TITLE);
        let related = s.fit(&[kw(2, "bank robbery")]);
        let close = s.fit(&[kw(3, "con artist")]);
        let other = s.fit(&[kw(4, "lighthouse keeper")]);
        assert!(
            related > close && close > other,
            "{related} {close} {other}"
        );
    }

    #[test]
    fn only_descriptive_keywords_are_searched() {
        assert!(MOODS.is_sorted(), "found by binary search");
        let list = [
            kw(1, "sequel"),
            kw(2, "hopeful"),
            kw(3, "heist"),
            kw(4, "boston, massachusetts"),
            kw(3, "heist"),
            kw(5, "based on young adult novel"),
            kw(6, "based on novel or book"),
        ];
        assert_eq!(searchable(&list), [3, 4, 5]);
        assert!(finds_candidates(200) && !finds_candidates(9_000));
    }
}
