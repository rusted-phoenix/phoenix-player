//! Themes: what a title is *about* ("vampires", "time travel", "heists"),
//! beyond its broad catalog genres.
//!
//! Cinemeta only knows broad genres (Horror, Drama…), and plot blurbs often
//! leave the theme out (a vampire film described as "an even greater evil").
//! Themes come from two places:
//!
//! 1. **Wikidata** (keyless): a title's fine genres (`P136`, "vampire film",
//!    "heist film") and main subjects (`P921`, "time travel", "organized crime"),
//!    fetched in `wikidata.rs`.
//! 2. **A word list** over the title and plot blurb, for titles Wikidata
//!    doesn't describe (new or obscure ones) or when it doesn't answer.
//!
//! Film and TV items, and genre vs subject, use different Wikidata ids for the
//! same idea ("vampire film", "vampire television program", "vampire"), so
//! [`CONCEPTS`] (`concepts.rs`) folds them into one key. Ids outside the table keep their own
//! id as key, so two titles with the same niche genre still match.
//!
//! Everything here is pure; scoring uses [`theme_score`] in `similar.rs`.

use crate::concepts::{CONCEPTS, Concept};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// Weight of a curated concept shared with the seed.
const CONCEPT_WEIGHT: f32 = 1.0;
/// Weight of a concept found only by the word list (blurbs can mislead).
const TEXT_CONCEPT_WEIGHT: f32 = 0.9;
/// Weight of a concept both the catalog and the story name.
const CENTRAL: f32 = 1.35;
/// Weight of a niche Wikidata genre outside the table ("police procedural film").
const OTHER_GENRE_WEIGHT: f32 = 0.6;
/// Weight of a Wikidata subject outside the table ("dream world").
const OTHER_SUBJECT_WEIGHT: f32 = 0.4;
/// Shared theme weight from which a candidate counts as related even without
/// a common catalog genre (one concept, or two niche genres).
pub(crate) const THEME_LINK_THRESHOLD: f32 = 0.8;
/// At most this many seed themes are used to look for more titles.
pub(crate) const MAX_SEARCH_THEMES: usize = 3;

/// A Wikidata statement about a title: a fine genre or a main subject.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Facet {
    /// Wikidata id ("Q2137852").
    pub qid: String,
    /// English label, when Wikidata has one ("vampire film").
    pub label: Option<String>,
    /// `true` for a genre (`P136`), `false` for a main subject (`P921`).
    pub genre: bool,
}

/// One theme of the seed title.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SeedTheme {
    /// Concept key or Wikidata id; compared with [`candidate_keys`].
    pub key: String,
    /// How much sharing it says (0.4–1.35).
    pub weight: f32,
    /// Wikidata ids that find more titles with this theme.
    pub qids: Vec<String>,
}

fn concept_by_qid() -> &'static HashMap<&'static str, &'static Concept> {
    static MAP: OnceLock<HashMap<&'static str, &'static Concept>> = OnceLock::new();
    MAP.get_or_init(|| {
        CONCEPTS
            .iter()
            .flat_map(|c| c.qids.iter().map(move |q| (*q, c)))
            .collect()
    })
}

/// The curated concept a Wikidata id belongs to, if any.
pub(crate) fn concept_of_qid(qid: &str) -> Option<&'static Concept> {
    concept_by_qid().get(qid).copied()
}

/// True when a Wikidata id belongs to a curated concept (needs no name).
pub(crate) fn is_concept_qid(qid: &str) -> bool {
    concept_by_qid().contains_key(qid)
}

/// The theme key of a Wikidata id: its concept's key, or the id itself.
pub(crate) fn key_of_qid(qid: &str) -> String {
    concept_by_qid()
        .get(qid)
        .map_or_else(|| qid.to_owned(), |c| c.key.to_owned())
}

/// Words that only restate a broad catalog genre or a format. A Wikidata genre
/// label made of nothing else ("drama film", "crime thriller film", "science
/// fiction television series") adds nothing to the catalog genres.
const GENERIC_WORDS: &[&str] = &[
    "action",
    "adventure",
    "animated",
    "animation",
    "anime",
    "biographical",
    "biography",
    "children's",
    "comedy",
    "comedy-drama",
    "crime",
    "documentary",
    "drama",
    "epic",
    "family",
    "fantasy",
    "fiction",
    "film",
    "historical",
    "history",
    "horror",
    "independent",
    "musical",
    "music",
    "mystery",
    "program",
    "programme",
    "romance",
    "romantic",
    "science",
    "series",
    "short",
    "speculative",
    "sports",
    "sport",
    "supernatural",
    "suspense",
    "television",
    "thriller",
    "war",
    "web",
    "western",
    "youth",
];

/// Subjects too broad to say what a title is about.
const GENERIC_SUBJECTS: &[&str] = &[
    "adolescence",
    "aggression",
    "betrayal",
    "childhood",
    "crime",
    "death",
    "dysfunctional family",
    "evil",
    "family",
    "friendship",
    "good and evil",
    "grief",
    "homicide",
    "human",
    "humanitas",
    "humanity",
    "internal conflict",
    "love",
    "loyalty",
    "marriage",
    "morality",
    "murder",
    "parent–child relationship",
    "parent-child relationship",
    "revenge",
    "self-discovery",
    "violence",
    "war",
    "woman",
    "women",
];

/// True for a Wikidata genre that only restates broad catalog genres, or a
/// subject that is too general (or a decade such as "1980s").
pub(crate) fn is_generic(label: &str, genre: bool) -> bool {
    let lower = label.trim().to_lowercase();
    if lower.is_empty() {
        return true;
    }
    if genre {
        if lower.contains("based on") {
            return true;
        }
        lower
            .split(|c: char| c.is_whitespace() || c == '/')
            .filter(|w| !w.is_empty())
            .all(|w| GENERIC_WORDS.contains(&w))
    } else {
        let decade = lower.len() == 5
            && lower.ends_with('s')
            && lower[..4].bytes().all(|b| b.is_ascii_digit());
        decade || GENERIC_SUBJECTS.contains(&lower.as_str())
    }
}

/// Lowercase text with every non-alphanumeric run turned into one space and a
/// space at both ends, so phrases match as whole words with `contains`.
fn normalize_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push(' ');
    let mut last_space = true;
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    if !last_space {
        out.push(' ');
    }
    out
}

/// The singular of an English plural, good enough to compare words.
pub(crate) fn singular(word: &str) -> Cow<'_, str> {
    let long = |n: usize| word.len() > n;
    if long(4) && word.ends_with("ies") {
        return Cow::Owned(format!("{}y", &word[..word.len() - 3]));
    }
    if long(4)
        && ["ches", "shes", "xes", "sses", "zes"]
            .iter()
            .any(|e| word.ends_with(e))
    {
        return Cow::Borrowed(&word[..word.len() - 2]);
    }
    if long(3) && word.ends_with('s') && !["ss", "us", "is"].iter().any(|e| word.ends_with(e)) {
        return Cow::Borrowed(&word[..word.len() - 1]);
    }
    Cow::Borrowed(word)
}

/// A word or phrase that gives a concept away.
struct Phrase {
    words: Vec<&'static str>,
    /// Place of its concept in [`CONCEPTS`].
    concept: usize,
}

impl Phrase {
    /// Whether `text` starts with the phrase. A word in the singular also
    /// stands for its plural.
    fn starts(&self, text: &[&str]) -> bool {
        self.words.len() <= text.len()
            && self
                .words
                .iter()
                .zip(text)
                .all(|(p, t)| p == t || *p == singular(t))
    }
}

/// The table's phrases by their first word, longest first.
type Phrases = HashMap<&'static str, Vec<Phrase>>;

fn index(list: impl Fn(&'static Concept) -> &'static str) -> Phrases {
    let mut phrases = Phrases::new();
    for (concept, c) in CONCEPTS.iter().enumerate() {
        for phrase in list(c).split(", ") {
            let words: Vec<&'static str> = phrase.split(' ').filter(|w| !w.is_empty()).collect();
            if let Some(first) = words.first() {
                phrases
                    .entry(first)
                    .or_default()
                    .push(Phrase { words, concept });
            }
        }
    }
    for list in phrases.values_mut() {
        list.sort_by_key(|p| std::cmp::Reverse(p.words.len()));
    }
    phrases
}

/// The longest phrase `text` starts with.
fn longest<'a>(phrases: &'a Phrases, text: &[&str]) -> Option<&'a Phrase> {
    let first = text.first()?;
    let one = singular(first);
    let find = |word: &str| phrases.get(word)?.iter().find(|p| p.starts(text));
    let exact = find(first);
    if one == *first {
        return exact;
    }
    match (exact, find(&one)) {
        (Some(a), Some(b)) if b.words.len() > a.words.len() => Some(b),
        (None, b) => b,
        (a, _) => a,
    }
}

/// Places in [`CONCEPTS`] of the concepts whose words appear in `text`.
fn concepts_in(text: &str, found: &mut Vec<usize>) {
    static WORDS: OnceLock<Phrases> = OnceLock::new();
    let phrases = WORDS.get_or_init(|| index(|c| c.words));
    let text = normalize_text(text);
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut i = 0;
    // The longest phrase wins, and its words are evidence for nothing else.
    while i < words.len() {
        i += longest(phrases, &words[i..]).map_or(1, |p| {
            found.push(p.concept);
            p.words.len()
        });
    }
}

/// Concepts whose words appear in `title` or `description`, in table order.
pub(crate) fn text_concepts(title: &str, description: Option<&str>) -> Vec<&'static Concept> {
    // Bound the work for malformed catalog descriptions.
    fn prefix(s: &str, limit: usize) -> &str {
        let mut end = s.len().min(limit);
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        &s[..end]
    }
    let mut found = Vec::new();
    // Apart, so no phrase forms across the title and the description.
    concepts_in(prefix(title, 512), &mut found);
    concepts_in(prefix(description.unwrap_or(""), 4096), &mut found);
    found.sort_unstable();
    found.dedup();
    found.into_iter().map(|i| &CONCEPTS[i]).collect()
}

/// The concept a catalog keyword or label stands for: the most telling one it
/// names. Unlike prose, a keyword can also be a [`Concept::tags`] word.
pub(crate) fn label_concept(name: &str) -> Option<&'static Concept> {
    static TAGS: OnceLock<Phrases> = OnceLock::new();
    let normalized = normalize_text(name);
    let words: Vec<&str> = normalized.split_whitespace().collect();
    let tag = longest(TAGS.get_or_init(|| index(|c| c.tags)), &words);
    if let Some(tag) = tag.filter(|p| p.words.len() == words.len()) {
        return Some(&CONCEPTS[tag.concept]);
    }
    text_concepts(name, None)
        .into_iter()
        .reduce(|best, c| if c.weight > best.weight { c } else { best })
}

/// Changes with the curated subjects and how a title gets its theme keys:
/// themes saved with another version are out of date.
pub fn subjects_version() -> u64 {
    /// Raise when [`taste_keys`] picks other keys from the same subjects.
    const KEYS: u64 = 1;
    static VERSION: OnceLock<u64> = OnceLock::new();
    *VERSION.get_or_init(|| {
        CONCEPTS.iter().fold(KEYS, |v, c| {
            [c.key, c.words, c.tags]
                .iter()
                .fold(v ^ u64::from(c.weight.to_bits()), |v, s| {
                    v.rotate_left(7) ^ crate::matching::fnv64(s)
                })
        })
    })
}

/// The curated concept with this theme key.
pub(crate) fn concept_of_key(key: &str) -> Option<&'static Concept> {
    static KEYS: OnceLock<HashMap<&'static str, &'static Concept>> = OnceLock::new();
    KEYS.get_or_init(|| CONCEPTS.iter().map(|c| (c.key, c)).collect())
        .get(key)
        .copied()
}

/// The seed's themes from its Wikidata facets plus the word list, strongest
/// first. Generic genres and subjects are skipped.
pub(crate) fn seed_themes(
    facets: &[Facet],
    title: &str,
    description: Option<&str>,
) -> Vec<SeedTheme> {
    let mut by_key: Vec<SeedTheme> = Vec::new();
    let mut add = |key: String, weight: f32, qids: Vec<String>| {
        push_theme(&mut by_key, key, weight, qids);
    };
    for f in facets {
        if let Some(c) = concept_by_qid().get(f.qid.as_str()) {
            add(
                c.key.to_owned(),
                CONCEPT_WEIGHT * c.weight,
                c.qids.iter().map(|q| (*q).to_owned()).collect(),
            );
            continue;
        }
        // Unknown ids without a label can't be judged; leave them out.
        let Some(label) = f.label.as_deref() else {
            continue;
        };
        if is_generic(label, f.genre) {
            continue;
        }
        let weight = if f.genre {
            OTHER_GENRE_WEIGHT
        } else {
            OTHER_SUBJECT_WEIGHT
        };
        add(f.qid.clone(), weight, vec![f.qid.clone()]);
    }
    for c in text_concepts(title, description) {
        add(
            c.key.to_owned(),
            TEXT_CONCEPT_WEIGHT * c.weight,
            c.qids.iter().map(|q| (*q).to_owned()).collect(),
        );
    }
    by_key.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    by_key
}

/// Adds a seed theme or strengthens the one with the same key.
fn push_theme(by_key: &mut Vec<SeedTheme>, key: String, weight: f32, qids: Vec<String>) {
    if let Some(t) = by_key.iter_mut().find(|t| t.key == key) {
        t.weight = match concept_of_key(&t.key).map(|c| c.weight) {
            // A subject visible in the story as well as in the catalog is
            // more central than a background classification. Reward once.
            Some(w) if weight < t.weight && t.weight <= CONCEPT_WEIGHT * w => CENTRAL * w,
            _ => t.weight.max(weight),
        };
        for q in qids {
            if !t.qids.contains(&q) {
                t.qids.push(q);
            }
        }
    } else {
        by_key.push(SeedTheme { key, weight, qids });
    }
}

/// Prefix of a TMDB keyword's theme key and search handle (`kw:9715`).
pub(crate) const KEYWORD_PREFIX: &str = "kw:";

/// TMDB keywords about how a title was made or released, not what it's about.
const GENERIC_KEYWORDS: &[&str] = &[
    "aftercreditsstinger",
    "duringcreditsstinger",
    "woman director",
    "sequel",
    "prequel",
    "remake",
    "reboot",
    "3d",
    "imax",
    "short film",
    "anthology",
    "miniseries",
    "limited series",
    "live action remake",
    "independent film",
    "duringcreditstinger",
    "aftercreditstinger",
    "based on novel or book",
    "based on comic",
    "based on manga",
    "based on video game",
    "based on play or musical",
    "based on short story",
    "based on young adult novel",
    "based on true story",
    "biography",
    "sitcom",
    "tv movie",
];

/// The theme a TMDB keyword stands for: a curated concept when the keyword's
/// name has one of its words ("vampire hunter" → `vampire`), else its own
/// niche key (`kw:<id>`). `None` for keywords about production or release.
pub(crate) fn keyword_theme(id: u64, name: &str) -> Option<(String, f32)> {
    let normalized = normalize_text(name);
    let lower = normalized.trim();
    if lower.is_empty() || GENERIC_KEYWORDS.contains(&lower) {
        return None;
    }
    if let Some(c) = label_concept(name) {
        return Some((c.key.to_owned(), CONCEPT_WEIGHT * c.weight));
    }
    if is_generic(lower, false) {
        return None;
    }
    Some((format!("{KEYWORD_PREFIX}{id}"), OTHER_SUBJECT_WEIGHT))
}

/// Subjects that say what a title is about wherever they turn up. The others
/// are mostly a detail (a friendship, the police).
const STRONG_SUBJECT: f32 = 1.0;

/// Theme keys of a title from its TMDB keywords, name and plot, to learn a
/// taste from: every telling keyword itself, so the same one says more than
/// one close to it, and the strong subjects they or the words stand for.
pub(crate) fn taste_keys<'a>(
    keywords: impl IntoIterator<Item = (u64, &'a str)>,
    title: &str,
    description: Option<&str>,
) -> HashSet<String> {
    let strong = |c: &&Concept| c.weight >= STRONG_SUBJECT;
    let mut keys: HashSet<String> = text_concepts(title, description)
        .into_iter()
        .filter(strong)
        .map(|c| c.key.to_owned())
        .collect();
    for (id, name) in keywords {
        let Some((key, _)) = keyword_theme(id, name) else {
            continue;
        };
        keys.insert(format!("{KEYWORD_PREFIX}{id}"));
        if concept_of_key(&key).as_ref().is_some_and(strong) {
            keys.insert(key);
        }
    }
    keys
}

/// The seed's themes from its TMDB keywords plus the word list, strongest
/// first.
pub(crate) fn seed_themes_from_keywords<'a>(
    keywords: impl IntoIterator<Item = (u64, &'a str)>,
    title: &str,
    description: Option<&str>,
) -> Vec<SeedTheme> {
    let mut by_key: Vec<SeedTheme> = Vec::new();
    for (id, name) in keywords {
        if let Some((key, weight)) = keyword_theme(id, name) {
            push_theme(&mut by_key, key, weight, Vec::new());
        }
    }
    for c in text_concepts(title, description) {
        push_theme(
            &mut by_key,
            c.key.to_owned(),
            TEXT_CONCEPT_WEIGHT * c.weight,
            Vec::new(),
        );
    }
    by_key.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    by_key
}

/// Seed themes worth a Wikidata search for more titles, strongest first, at most
/// [`MAX_SEARCH_THEMES`]: subjects and niche genres, also those outside the table
/// ("dream world").
pub(crate) fn search_themes(themes: &[SeedTheme]) -> Vec<&SeedTheme> {
    themes
        .iter()
        .filter(|t| !t.qids.is_empty())
        .take(MAX_SEARCH_THEMES)
        .collect()
}

/// A candidate's theme keys from its Wikidata ids plus the word list.
#[cfg(test)]
pub(crate) fn candidate_keys(
    qids: &[String],
    title: &str,
    description: Option<&str>,
) -> HashSet<String> {
    let mut keys: HashSet<String> = qids.iter().map(|q| key_of_qid(q)).collect();
    keys.extend(
        text_concepts(title, description)
            .into_iter()
            .map(|c| c.key.to_owned()),
    );
    keys
}

/// `keys` as a sorted list.
pub(crate) fn sorted(keys: HashSet<String>) -> Vec<String> {
    let mut v: Vec<String> = keys.into_iter().collect();
    v.sort_unstable();
    v
}

/// Theme keys worth learning a taste from: every curated concept, and niche
/// genres/subjects whose name is known and not generic ("drama film", "love").
pub(crate) fn profile_keys(facets: &[Facet]) -> HashSet<String> {
    facets
        .iter()
        .filter_map(|f| match concept_of_qid(&f.qid) {
            Some(c) => Some(c.key.to_owned()),
            None => f
                .label
                .as_deref()
                .filter(|l| !is_generic(l, f.genre))
                .map(|_| f.qid.clone()),
        })
        .collect()
}

/// Whether a theme key is a curated concept (vs. a niche Wikidata id or a
/// niche TMDB keyword, `kw:<id>`).
pub(crate) fn is_concept_key(key: &str) -> bool {
    !(key.starts_with(KEYWORD_PREFIX)
        || (key.starts_with('Q') && key[1..].bytes().all(|b| b.is_ascii_digit())))
}

/// Whether a theme key stands for a subject that says what a title is about
/// wherever it turns up ([`STRONG_SUBJECT`]), such as vampires or a heist.
/// A friendship or a place is no reason to recommend anything.
pub fn is_strong_subject(key: &str) -> bool {
    concept_of_key(key).is_some_and(|c| c.weight >= STRONG_SUBJECT)
}

/// Subjects a pick may name as its reason; the app has a caption for each.
/// Illness, abuse, addiction, orientation, belief and the like are left out on
/// purpose: they help to find titles, but others may look at the screen too.
const CAPTIONED: &[&str] = &[
    "psychological-thriller",
    "mind-bending",
    "revenge",
    "alien-invasion",
    "political-conspiracy",
    "medieval-warfare",
    "simulated-reality",
    "space-exploration",
    "time-dilation",
    "mythology",
    "courtroom",
    "undercover",
    "missing-person",
    "vampire",
    "zombie",
    "werewolf",
    "ghost",
    "possession",
    "witch",
    "slasher",
    "serial-killer",
    "time-travel",
    "heist",
    "space",
    "aliens",
    "robots-ai",
    "cyberpunk",
    "dystopia",
    "post-apocalyptic",
    "superhero",
    "organized-crime",
    "drugs",
    "spy",
    "prison",
    "martial-arts",
    "dinosaur",
    "kaiju",
    "shark",
    "pirate",
    "disaster",
    "boxing",
    "found-footage",
    "cannibal",
    "parallel-worlds",
    "dreams",
    "coming-of-age",
    "survival",
    "psychic",
    "magic",
    "frontier",
    "epic-fantasy",
    "aristocracy",
    "noir",
    "ww1",
    "ww2",
    "vietnam-war",
    "civil-war",
    "cold-war",
    "music",
    "hitman",
    "fairy-tale",
    "police-corruption",
    "expedition",
    "sports",
    "occult",
    "journalism",
    "forensics",
    "christmas",
    "filmmaking",
    "ancient-world",
    "deadly-game",
    "time-loop",
    "circus",
    "con-artist",
    "outbreak",
    "cooking",
    "cold-case",
    "samurai",
    "viking",
    "vigilante",
    "body-swap",
    "magician",
    "video-game",
    "racing",
    "road-trip",
    "dance",
    "theatre",
    "fashion",
    "college",
];

/// Whether a pick may name this subject as its reason.
pub fn has_caption(key: &str) -> bool {
    CAPTIONED.contains(&key)
}

/// Theme keys the word list finds in a title and its plot blurb.
pub(crate) fn text_keys(title: &str, description: Option<&str>) -> HashSet<String> {
    text_concepts(title, description)
        .into_iter()
        .map(|c| c.key.to_owned())
        .collect()
}

/// How much theme a candidate shares with the seed: the strongest shared theme
/// counts fully, each further one half as much as the one before (0 = none).
pub(crate) fn theme_score(seed: &[SeedTheme], candidate: &HashSet<String>) -> f32 {
    let mut shared: Vec<f32> = seed
        .iter()
        .filter(|t| candidate.contains(&t.key))
        .map(|t| t.weight)
        .collect();
    shared.sort_by(|a, b| b.total_cmp(a));
    let mut factor = 1.0;
    let mut sum = 0.0;
    for w in shared {
        sum += w * factor;
        factor *= 0.5;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facet(qid: &str, label: &str, genre: bool) -> Facet {
        Facet {
            qid: qid.into(),
            label: Some(label.into()),
            genre,
        }
    }

    #[test]
    fn concept_qids_are_unique_and_well_formed() {
        let mut seen = HashSet::new();
        for c in CONCEPTS {
            for q in c.qids {
                assert!(q.starts_with('Q') && q[1..].bytes().all(|b| b.is_ascii_digit()));
                assert!(seen.insert(*q), "{q} listed twice");
            }
            assert!((0.4..=1.0).contains(&c.weight), "{}", c.key);
        }
    }

    #[test]
    fn every_phrase_is_clean_and_belongs_to_one_concept() {
        let mut seen = HashMap::new();
        for c in CONCEPTS {
            assert!(!c.words.is_empty() && is_concept_key(c.key), "{}", c.key);
            for p in c.words.split(", ").chain(c.tags.split(", ")) {
                if p.is_empty() {
                    continue;
                }
                assert_eq!(normalize_text(p).trim(), p, "{}: written as matched", c.key);
                let other = seen.insert(p, c.key);
                assert!(other.is_none(), "{p}: {other:?} and {}", c.key);
            }
        }
        let keys: HashSet<&str> = CONCEPTS.iter().map(|c| c.key).collect();
        assert_eq!(keys.len(), CONCEPTS.len());
    }

    #[test]
    fn ambiguous_words_count_only_as_a_whole_keyword() {
        let key = |name: &str| label_concept(name).map(|c| c.key);
        assert_eq!(key("dreams"), Some("dreams"));
        assert_eq!(key("knight"), Some("medieval-warfare"));
        assert_eq!(key("frontier"), Some("frontier"));
        for prose in [
            "She dreams of a better life.",
            "The Dark Side of the Knight",
            "Robin Hood",
            "The final frontier",
        ] {
            assert!(text_concepts(prose, None).is_empty(), "{prose}");
        }
    }

    /// Films with these keywords are mostly about something else: Bourne is
    /// hunted, Whiplash is about an obsession, Corpse Bride visits an underworld.
    #[test]
    fn a_keyword_does_not_stand_for_a_subject_its_films_do_not_share() {
        let key = |name: &str| label_concept(name).map(|c| c.key);
        assert_eq!(key("hunted"), Some("fugitive"));
        assert_eq!(key("fighter"), Some("martial-arts"));
        for unclear in [
            "underworld",
            "invasion",
            "obsession",
            "manipulation",
            "runner",
            "reality",
            "labyrinth",
            "sleep",
            "insomnia",
            "jungle",
            "maid",
            "motorcycle",
            "professor",
            "prophecy",
            "restaurant",
            "secret society",
            "supernatural horror",
        ] {
            assert_eq!(key(unclear), None, "{unclear}");
        }
        assert_eq!(key("criminal underworld"), Some("organized-crime"));
        assert_eq!(key("wuxia"), Some("martial-arts"));
        assert_eq!(key("tournament"), Some("sports"));
        assert_eq!(key("teenage girl"), Some("coming-of-age"));
        assert_eq!(key("plane crash"), Some("disaster"));
        assert_eq!(key("alien invasion"), Some("alien-invasion"));
    }

    #[test]
    fn the_longest_phrase_wins() {
        let keys =
            |d: &str| -> Vec<&str> { text_concepts("", Some(d)).iter().map(|c| c.key).collect() };
        assert_eq!(keys("A corrupt cop hides."), ["police-corruption"]);
        assert_eq!(keys("A cop hides."), ["police"]);
        assert_eq!(keys("The suicide bomber."), ["terrorism"]);
        // Plurals of words written in the singular.
        assert_eq!(keys("Two witches and three lawyers."), ["lawyer", "witch"]);
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn the_app_names_every_subject_a_pick_can_name_and_every_theme() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../app/lib/l10n/l10n.dart");
        let dart = std::fs::read_to_string(path).unwrap();
        let translated: Vec<&str> = dart
            .lines()
            .filter(|l| l.contains("=> l.pickTheme"))
            .filter_map(|l| l.split('\'').nth(1))
            .collect();
        assert!(translated.starts_with(CAPTIONED), "{translated:?}");
        let mut others = translated[CAPTIONED.len()..].to_vec();
        others.sort_unstable();
        let themes = crate::tmdb::theme_list();
        let mut searched: Vec<&str> = themes.iter().map(|t| t.key.as_str()).collect();
        searched.retain(|key| !has_caption(key));
        searched.sort_unstable();
        assert_eq!(others, searched);
        for key in CAPTIONED {
            assert!(concept_of_key(key).is_some(), "{key}");
        }
        for private in ["lgbt", "addiction", "mental-illness", "abuse", "religion"] {
            assert!(concept_of_key(private).is_some() && !has_caption(private));
        }
    }

    #[test]
    fn a_taste_is_learned_from_exact_keywords_and_strong_subjects() {
        let keywords = [
            (1, "vampire hunter"),
            (2, "friendship"),
            (3, "lake house"),
            (4, "aftercreditsstinger"),
        ];
        let story = Some("Two friends plan a heist.");
        let keys = sorted(taste_keys(keywords, "Untitled", story));
        // "friendship" stays a keyword: it is no reason to like a film.
        assert_eq!(keys, ["heist", "kw:1", "kw:2", "kw:3", "vampire"]);
    }

    #[test]
    fn a_keyword_stands_for_its_most_telling_subject() {
        // "police" is a detail, "serial killer" the point.
        assert_eq!(
            label_concept("police hunting a serial killer").map(|c| c.key),
            Some("serial-killer")
        );
    }

    #[test]
    fn film_and_tv_ids_fold_into_one_key() {
        assert_eq!(key_of_qid("Q2137852"), "vampire"); // vampire film
        assert_eq!(key_of_qid("Q101893835"), "vampire"); // vampire television program
        assert_eq!(key_of_qid("Q46721"), "vampire"); // subject: vampire
        assert_eq!(key_of_qid("Q999999999"), "Q999999999");
    }

    #[test]
    fn broad_genres_and_subjects_are_generic() {
        for g in [
            "drama film",
            "crime thriller film",
            "science fiction television series",
            "film based on literature",
            "horror fiction",
            "romantic comedy",
        ] {
            assert!(is_generic(g, true), "{g}");
        }
        for g in [
            "vampire film",
            "police procedural film",
            "black comedy television series",
        ] {
            assert!(!is_generic(g, true), "{g}");
        }
        assert!(is_generic("love", false));
        assert!(is_generic("1980s", false));
        assert!(!is_generic("dream world", false));
    }

    #[test]
    fn two_sources_identify_a_central_subject_without_duplicate_votes() {
        let facts = [
            facet("Q2137852", "vampire film", true),
            facet("Q46721", "vampire", false),
            facet("Q182154", "time travel", false),
        ];
        let seed = seed_themes(&facts, "Vampire", Some("vampire vampire"));
        assert_eq!(seed[0].key, "vampire");
        assert!(seed[0].weight > seed[1].weight && seed[0].weight < 1.5);
        assert!(!text_keys("Time", Some("travel into the city")).contains("time-travel"));
    }

    #[test]
    fn related_phrases_require_independent_clues() {
        for phrase in [
            "wormhole",
            "deep space",
            "alien invasion",
            "invading aliens",
            "interstellar travel",
        ] {
            assert_eq!(text_keys("", Some(phrase)).len(), 1, "{phrase}");
        }
        assert!(text_keys("", Some("siege of the bank")).is_empty());
        assert_eq!(
            text_keys("", Some("wormhole causes time dilation")).len(),
            2
        );
    }

    #[test]
    fn word_list_finds_themes_as_whole_words_only() {
        let keys = |t: &str, d: &str| -> Vec<&str> {
            text_concepts(t, Some(d)).iter().map(|c| c.key).collect()
        };
        assert_eq!(
            keys("Abraham Lincoln: Vampire Hunter", "A tall man hunts."),
            ["vampire"]
        );
        assert_eq!(
            keys(
                "Untitled",
                "A loner builds a Time-Machine and goes back in time."
            ),
            ["time-travel"]
        );
        // "spying" is not "spy", "methodical" is not "meth".
        assert!(keys("Untitled", "A methodical man keeps spying.").is_empty());
    }

    #[test]
    fn seed_themes_merge_wikidata_and_text_and_skip_generic() {
        // Shaped like the live Wikidata answer for a vampire film whose blurb
        // never says "vampire".
        let facets = vec![
            facet("Q2137852", "vampire film", true),
            facet("Q130232", "drama film", true),
            facet("Q200092", "horror film", true),
            facet("Q1260024", "humanitas", false),
            facet("Q4425624", "dream world", false),
            facet("Q21401869", "flashback film", true),
        ];
        let themes = seed_themes(&facets, "Twin Evil", Some("Brothers return home."));
        let keys: Vec<&str> = themes.iter().map(|t| t.key.as_str()).collect();
        assert_eq!(keys[0], "vampire");
        assert!(keys.contains(&"dreams"));
        assert!(keys.contains(&"Q21401869"));
        assert!(!keys.contains(&"Q130232") && !keys.contains(&"Q1260024"));
        // The vampire theme searches with every vampire id (film, TV, subject).
        assert!(themes[0].qids.contains(&"Q101893835".to_owned()));
        // Only concepts and niche genres are searched, never loose subjects.
        let searched: Vec<&str> = search_themes(&themes)
            .iter()
            .map(|t| t.key.as_str())
            .collect();
        assert!(searched.contains(&"vampire") && searched.contains(&"dreams"));
    }

    #[test]
    fn text_only_seed_still_gets_concepts() {
        let themes = seed_themes(&[], "Night Shift", Some("A widowed man discovers zombies."));
        assert_eq!(themes.len(), 1);
        assert_eq!(themes[0].key, "zombie");
        assert!((themes[0].weight - TEXT_CONCEPT_WEIGHT).abs() < 1e-6);
    }

    #[test]
    fn theme_score_diminishes_and_links_on_one_concept() {
        let seed = seed_themes(
            &[
                facet("Q2137852", "vampire film", true),
                facet("Q21401869", "flashback film", true),
            ],
            "X",
            None,
        );
        let one = candidate_keys(&["Q101893835".into()], "Y", None);
        let both = candidate_keys(&["Q46721".into(), "Q21401869".into()], "Y", None);
        let none = candidate_keys(&["Q130232".into()], "Y", None);
        assert!((theme_score(&seed, &one) - 1.0).abs() < 1e-6);
        assert!((theme_score(&seed, &both) - 1.3).abs() < 1e-6);
        assert!(theme_score(&seed, &none).abs() < f32::EPSILON);
        assert!(theme_score(&seed, &one) >= THEME_LINK_THRESHOLD);
        // A single niche genre is a hint, not a link on its own.
        let niche = candidate_keys(&["Q21401869".into()], "Y", None);
        assert!(theme_score(&seed, &niche) < THEME_LINK_THRESHOLD);
    }

    #[test]
    fn profile_keys_keep_concepts_and_named_niche_themes_only() {
        let f = |qid: &str, label: Option<&str>, genre: bool| Facet {
            qid: qid.into(),
            label: label.map(str::to_owned),
            genre,
        };
        let keys = profile_keys(&[
            f("Q2137852", None, true),                    // vampire film: concept
            f("Q21401869", Some("flashback film"), true), // niche, named
            f("Q130232", Some("drama film"), true),       // generic
            f("Q999999", None, false),                    // name unknown yet
        ]);
        assert_eq!(sorted(keys), ["Q21401869", "vampire"]);
        assert!(is_concept_key("vampire") && !is_concept_key("Q21401869"));
        assert!(!is_concept_key("kw:9715"));
    }

    #[test]
    fn keyword_maps_to_concept_or_niche_key() {
        assert_eq!(
            keyword_theme(1, "vampire hunter").map(|t| t.0).as_deref(),
            Some("vampire")
        );
        assert_eq!(
            keyword_theme(2, "red balloon").map(|t| t.0).as_deref(),
            Some("kw:2")
        );
        assert_eq!(keyword_theme(3, "duringcreditsstinger"), None);
        assert_eq!(keyword_theme(4, "based on novel or book"), None);
        let seed =
            seed_themes_from_keywords([(1, "vampire hunter"), (2, "red balloon")], "Night", None);
        assert_eq!(seed[0].key, "vampire");
    }
}
