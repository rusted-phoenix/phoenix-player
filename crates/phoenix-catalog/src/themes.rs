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
//! [`CONCEPTS`] folds them into one key. Ids outside the table keep their own
//! id as key, so two titles with the same niche genre still match.
//!
//! Everything here is pure; scoring uses [`theme_score`] in `similar.rs`.

use std::collections::{HashMap, HashSet};

/// One curated theme: the Wikidata ids that mean it and the words that
/// reveal it in a title or plot blurb.
pub(crate) struct Concept {
    /// Stable key ("vampire").
    pub key: &'static str,
    /// Wikidata ids (fine genres for films and series, and subjects).
    pub qids: &'static [&'static str],
    /// Lowercase words or phrases, matched as whole words.
    pub words: &'static [&'static str],
}

/// The curated themes. Wikidata ids were checked against live data
/// (2026-12-14): each is used as `P136` or `P921` on titles with an IMDb id.
pub(crate) const CONCEPTS: &[Concept] = &[
    // Text-only concepts never trigger a Wikidata request.
    Concept {
        key: "psychological-thriller",
        qids: &[],
        words: &[
            "psychological thriller",
            "psychological horror",
            "mind games",
            "psychological torment",
            "psychological manipulation",
        ],
    },
    Concept {
        key: "mind-bending",
        qids: &[],
        words: &[
            "mind bending",
            "altered memories",
            "distorted reality",
            "alternate timelines",
            "fractured memories",
            "memory loss",
            "unreliable narrator",
            "reality unravels",
        ],
    },
    Concept {
        key: "revenge",
        qids: &[],
        words: &[
            "revenge",
            "vengeance",
            "avenge",
            "avenging",
            "vendetta",
            "retribution",
        ],
    },
    Concept {
        key: "alien-invasion",
        qids: &[],
        words: &[
            "alien invasion",
            "alien invaders",
            "invading aliens",
            "invasion of earth",
            "earth is invaded",
        ],
    },
    Concept {
        key: "political-conspiracy",
        qids: &[],
        words: &[
            "political conspiracy",
            "government conspiracy",
            "government cover up",
            "political scandal",
            "presidential assassination",
            "political corruption",
        ],
    },
    Concept {
        key: "medieval-warfare",
        qids: &[],
        words: &[
            "medieval battle",
            "medieval war",
            "warring kingdoms",
            "crusades",
            "medieval siege",
            "knights in battle",
        ],
    },
    Concept {
        key: "simulated-reality",
        qids: &[],
        words: &[
            "artificial reality",
            "simulated reality",
            "virtual reality",
            "computer simulation",
            "simulated world",
            "virtual world",
            "dream within a dream",
        ],
    },
    Concept {
        key: "space-exploration",
        qids: &[],
        words: &[
            "space exploration",
            "explore space",
            "space mission",
            "interstellar travel",
            "deep space",
            "distant planet",
            "distant planets",
            "habitable planet",
            "habitable world",
            "wormhole",
            "solar system",
        ],
    },
    Concept {
        key: "time-dilation",
        qids: &[],
        words: &[
            "time dilation",
            "relativity",
            "time passes differently",
            "black hole",
            "space time",
            "spacetime",
        ],
    },
    Concept {
        key: "mythology",
        qids: &[],
        words: &[
            "greek mythology",
            "greek gods",
            "trojan war",
            "ancient greece",
            "norse mythology",
            "odysseus",
        ],
    },
    Concept {
        key: "courtroom",
        qids: &[],
        words: &[
            "courtroom",
            "murder trial",
            "defense attorney",
            "defence lawyer",
            "jury trial",
        ],
    },
    Concept {
        key: "undercover",
        qids: &[],
        words: &["undercover", "infiltrates", "double agent", "deep cover"],
    },
    Concept {
        key: "missing-person",
        qids: &[],
        words: &[
            "disappearance of",
            "goes missing",
            "missing child",
            "missing daughter",
            "missing girl",
            "missing boy",
        ],
    },
    Concept {
        key: "vampire",
        qids: &["Q2137852", "Q101893835", "Q46721", "Q1102110"],
        words: &[
            "vampire",
            "vampires",
            "vampiric",
            "dracula",
            "nosferatu",
            "bloodsucker",
            "bloodsuckers",
        ],
    },
    Concept {
        key: "zombie",
        qids: &["Q3072049", "Q101856615", "Q9406", "Q1747837"],
        words: &["zombie", "zombies", "undead"],
    },
    Concept {
        key: "werewolf",
        qids: &["Q5258881", "Q101761418", "Q9410"],
        words: &["werewolf", "werewolves", "lycan", "lycans", "lycanthrope"],
    },
    Concept {
        key: "ghost",
        qids: &["Q31888058", "Q45529", "Q545599", "Q2314375"],
        words: &[
            "ghost",
            "ghosts",
            "haunted house",
            "haunted mansion",
            "poltergeist",
        ],
    },
    Concept {
        key: "possession",
        qids: &["Q26155706", "Q172663", "Q177413", "Q133363"],
        words: &[
            "exorcism",
            "exorcist",
            "demon",
            "demons",
            "demonic",
            "satanic",
            "possessed by",
        ],
    },
    Concept {
        key: "witch",
        qids: &["Q1616828", "Q259745"],
        words: &["witch", "witches", "witchcraft", "coven"],
    },
    Concept {
        key: "slasher",
        qids: &["Q853630"],
        words: &["slasher", "masked killer"],
    },
    Concept {
        key: "serial-killer",
        qids: &["Q484188", "Q2273331"],
        words: &["serial killer", "serial killers"],
    },
    Concept {
        key: "time-travel",
        qids: &["Q104765957", "Q182154", "Q186610"],
        words: &[
            "time travel",
            "time traveler",
            "time traveller",
            "time travelers",
            "time machine",
            "time loop",
            "back in time",
        ],
    },
    Concept {
        key: "heist",
        qids: &["Q496523", "Q806824", "Q53706"],
        words: &["heist", "robbery", "bank robber", "bank robbers"],
    },
    Concept {
        key: "space",
        qids: &[
            "Q468478",
            "Q4235011",
            "Q66914288",
            "Q4169",
            "Q180046",
            "Q834826",
            "Q11631",
        ],
        words: &[
            "astronaut",
            "astronauts",
            "spaceship",
            "spacecraft",
            "space station",
            "outer space",
            "starship",
            "interstellar",
            "galactic",
        ],
    },
    Concept {
        key: "aliens",
        qids: &["Q2447078", "Q181508", "Q1307329"],
        words: &[
            "extraterrestrial",
            "extraterrestrials",
            "aliens",
            "first contact",
            "ufo",
        ],
    },
    Concept {
        key: "robots-ai",
        qids: &["Q11660", "Q11012", "Q181787"],
        words: &[
            "robot",
            "robots",
            "android",
            "androids",
            "cyborg",
            "cyborgs",
            "artificial intelligence",
        ],
    },
    Concept {
        key: "cyberpunk",
        qids: &["Q174526", "Q170519", "Q1487"],
        words: &["cyberpunk", "hacker", "hackers", "virtual reality"],
    },
    Concept {
        key: "dystopia",
        qids: &["Q20443008", "Q101071244", "Q180774"],
        words: &["dystopian", "dystopia", "totalitarian"],
    },
    Concept {
        key: "post-apocalyptic",
        qids: &["Q1341051", "Q104123273", "Q197949", "Q696203", "Q3042783"],
        words: &["post apocalyptic", "apocalypse", "apocalyptic", "wasteland"],
    },
    Concept {
        key: "superhero",
        qids: &["Q1535153", "Q101720774", "Q188784", "Q1047698"],
        words: &["superhero", "superheroes", "superpowers", "super powers"],
    },
    Concept {
        key: "organized-crime",
        qids: &["Q7444356", "Q33130924", "Q46952", "Q18550", "Q1458155"],
        words: &[
            "mafia",
            "mob boss",
            "mobster",
            "mobsters",
            "gangster",
            "gangsters",
            "crime family",
            "crime boss",
            "organized crime",
        ],
    },
    Concept {
        key: "drugs",
        qids: &["Q844924", "Q1260006"],
        words: &[
            "drug lord",
            "drug dealer",
            "drug dealers",
            "cartel",
            "cocaine",
            "heroin",
            "meth",
            "methamphetamine",
            "narcotics",
        ],
    },
    Concept {
        key: "spy",
        qids: &["Q2297927", "Q165950"],
        words: &["spy", "spies", "espionage", "secret agent", "double agent"],
    },
    Concept {
        key: "prison",
        qids: &["Q586250", "Q40357", "Q598041"],
        words: &[
            "prison",
            "prisoner",
            "prisoners",
            "inmate",
            "inmates",
            "penitentiary",
        ],
    },
    Concept {
        key: "martial-arts",
        qids: &["Q1033891", "Q3072042", "Q11417"],
        words: &[
            "kung fu",
            "martial arts",
            "martial artist",
            "karate",
            "ninja",
            "ninjas",
        ],
    },
    Concept {
        key: "dinosaur",
        qids: &["Q430"],
        words: &["dinosaur", "dinosaurs"],
    },
    Concept {
        key: "kaiju",
        qids: &["Q1065444"],
        words: &["kaiju", "giant monster", "giant monsters"],
    },
    Concept {
        key: "shark",
        qids: &["Q7372"],
        words: &["shark", "sharks"],
    },
    Concept {
        key: "pirate",
        qids: &["Q2096633", "Q10729326"],
        words: &["pirate", "pirates", "buccaneer", "buccaneers"],
    },
    Concept {
        key: "disaster",
        qids: &["Q846544"],
        words: &[
            "earthquake",
            "tsunami",
            "asteroid",
            "volcano",
            "natural disaster",
        ],
    },
    Concept {
        key: "boxing",
        qids: &["Q895583", "Q32112"],
        words: &["boxer", "boxing", "prizefighter"],
    },
    Concept {
        key: "found-footage",
        qids: &["Q3272147"],
        words: &["found footage"],
    },
    Concept {
        key: "cannibal",
        qids: &["Q1723850", "Q44595"],
        words: &["cannibal", "cannibals", "cannibalism"],
    },
    Concept {
        key: "parallel-worlds",
        qids: &["Q2051667", "Q12221140", "Q3327819"],
        words: &[
            "parallel universe",
            "alternate universe",
            "alternate reality",
            "parallel world",
            "multiverse",
        ],
    },
    Concept {
        key: "dreams",
        qids: &["Q4425624", "Q36348", "Q181078"],
        words: &[
            "lucid dream",
            "dreamscape",
            "dream world",
            "dream sharing",
            "inside dreams",
            "dream within a dream",
        ],
    },
    Concept {
        key: "coming-of-age",
        qids: &["Q102429885", "Q102430221", "Q681737"],
        words: &["coming of age"],
    },
    Concept {
        key: "survival",
        qids: &["Q15898171", "Q104482419"],
        words: &["castaway", "castaways", "stranded on", "deserted island"],
    },
    Concept {
        key: "psychic",
        qids: &["Q2917466", "Q6056134"],
        words: &["psychic", "telekinesis", "telekinetic", "clairvoyant"],
    },
];

/// Weight of a curated concept shared with the seed.
const CONCEPT_WEIGHT: f32 = 1.0;
/// Weight of a concept found only by the word list (blurbs can mislead).
const TEXT_CONCEPT_WEIGHT: f32 = 0.9;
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
    static MAP: std::sync::OnceLock<HashMap<&'static str, &'static Concept>> =
        std::sync::OnceLock::new();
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

/// Every concept's words, normalized once (`normalize_text`).
fn concept_phrases() -> &'static [(&'static Concept, Vec<String>)] {
    static PHRASES: std::sync::OnceLock<Vec<(&'static Concept, Vec<String>)>> =
        std::sync::OnceLock::new();
    PHRASES.get_or_init(|| {
        CONCEPTS
            .iter()
            .map(|c| (c, c.words.iter().map(|w| normalize_text(w)).collect()))
            .collect()
    })
}

/// Concepts whose words appear in `title` or `description`.
pub(crate) fn text_concepts(title: &str, description: Option<&str>) -> Vec<&'static Concept> {
    // Bound the work for malformed catalog descriptions. The double space
    // prevents a phrase from forming across the title/description boundary.
    fn prefix(s: &str, limit: usize) -> &str {
        let mut end = s.len().min(limit);
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        &s[..end]
    }
    let mut text = normalize_text(prefix(title, 512));
    text.push_str(&normalize_text(prefix(description.unwrap_or(""), 4096)));
    // More specific phrases precede broad ones. A span is evidence for one
    // concept only, but a separate occurrence can still support another.
    let mut spans = Vec::new();
    let mut result = Vec::new();
    for (concept, phrases) in concept_phrases() {
        let before = spans.len();
        for phrase in phrases {
            for (start, _) in text.match_indices(phrase.as_str()) {
                let range = start + 1..start + phrase.len() - 1;
                if !spans.iter().any(|used: &std::ops::Range<usize>| {
                    used.start < range.end && range.start < used.end
                }) {
                    spans.push(range);
                }
            }
        }
        if spans.len() > before {
            result.push(*concept);
        }
    }
    result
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
                CONCEPT_WEIGHT,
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
            TEXT_CONCEPT_WEIGHT,
            c.qids.iter().map(|q| (*q).to_owned()).collect(),
        );
    }
    by_key.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    by_key
}

/// Adds a seed theme or strengthens the one with the same key.
fn push_theme(by_key: &mut Vec<SeedTheme>, key: String, weight: f32, qids: Vec<String>) {
    if let Some(t) = by_key.iter_mut().find(|t| t.key == key) {
        // A subject visible in the story as well as in the catalog is
        // more central than a background classification. Reward once.
        t.weight = if weight == TEXT_CONCEPT_WEIGHT && t.weight == CONCEPT_WEIGHT {
            1.35
        } else {
            t.weight.max(weight)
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
    if let Some(c) = text_concepts(name, None).into_iter().next() {
        return Some((c.key.to_owned(), CONCEPT_WEIGHT));
    }
    if is_generic(lower, false) {
        return None;
    }
    Some((format!("{KEYWORD_PREFIX}{id}"), OTHER_SUBJECT_WEIGHT))
}

/// Theme keys of a title's TMDB keywords.
pub(crate) fn keyword_keys<'a>(
    keywords: impl IntoIterator<Item = (u64, &'a str)>,
) -> HashSet<String> {
    keywords
        .into_iter()
        .filter_map(|(id, name)| keyword_theme(id, name).map(|(k, _)| k))
        .collect()
}

/// The seed's themes from its TMDB keywords plus the word list, strongest
/// first. A theme's `qids` hold the keyword handles (`kw:<id>`) that find
/// more titles with it.
pub(crate) fn seed_themes_from_keywords<'a>(
    keywords: impl IntoIterator<Item = (u64, &'a str)>,
    title: &str,
    description: Option<&str>,
) -> Vec<SeedTheme> {
    let mut by_key: Vec<SeedTheme> = Vec::new();
    for (id, name) in keywords {
        if let Some((key, weight)) = keyword_theme(id, name) {
            // A broad subject ("revenge") still scores, but its keyword list is
            // every popular film with it (Iron Man 2 and The Beekeeper for Dune:
            // Part Two), so it never fetches titles, as in Legacy mode.
            let handles = if GENERIC_SUBJECTS.contains(&key.as_str()) {
                Vec::new()
            } else {
                vec![format!("{KEYWORD_PREFIX}{id}")]
            };
            push_theme(&mut by_key, key, weight, handles);
        }
    }
    for c in text_concepts(title, description) {
        push_theme(
            &mut by_key,
            c.key.to_owned(),
            TEXT_CONCEPT_WEIGHT,
            Vec::new(),
        );
    }
    by_key.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    by_key
}

/// TMDB keyword ids among a theme's search handles.
pub(crate) fn keyword_ids(handles: &[String]) -> Vec<u64> {
    handles
        .iter()
        .filter_map(|h| h.strip_prefix(KEYWORD_PREFIX)?.parse().ok())
        .collect()
}

/// Seed themes worth a Wikidata search for more titles: concepts and niche
/// genres (not loose subjects), strongest first, at most [`MAX_SEARCH_THEMES`].
pub(crate) fn search_themes(themes: &[SeedTheme]) -> Vec<&SeedTheme> {
    themes
        .iter()
        .filter(|t| t.weight >= OTHER_GENRE_WEIGHT && !t.qids.is_empty())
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

/// Wikidata ids of a theme key: a concept's ids, or the key itself.
pub(crate) fn qids_of_key(key: &str) -> Vec<String> {
    CONCEPTS.iter().find(|c| c.key == key).map_or_else(
        || vec![key.to_owned()],
        |c| c.qids.iter().map(|q| (*q).to_owned()).collect(),
    )
}

/// Whether a theme key is a curated concept (vs. a niche Wikidata id or a
/// niche TMDB keyword, `kw:<id>`).
pub fn is_concept_key(key: &str) -> bool {
    !(key.starts_with(KEYWORD_PREFIX)
        || (key.starts_with('Q') && key[1..].bytes().all(|b| b.is_ascii_digit())))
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
            for w in c.words {
                assert_eq!(*w, w.to_lowercase(), "{w} must be lowercase");
            }
        }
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
            keys("Abraham Lincoln: Vampire Hunter", "A president hunts."),
            ["vampire"]
        );
        assert_eq!(
            keys(
                "Untitled",
                "A scientist builds a Time-Machine and goes back in time."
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
        let themes = seed_themes(&[], "Night Shift", Some("A nurse discovers zombies."));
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
            keyword_theme(2, "lighthouse keeper")
                .map(|t| t.0)
                .as_deref(),
            Some("kw:2")
        );
        assert_eq!(keyword_theme(3, "duringcreditsstinger"), None);
        assert_eq!(keyword_theme(4, "based on novel or book"), None);
        let seed = seed_themes_from_keywords(
            [(1, "vampire hunter"), (2, "lighthouse keeper")],
            "Night",
            None,
        );
        assert_eq!(seed[0].key, "vampire");
        assert_eq!(keyword_ids(&seed[0].qids), vec![1]);
        assert!(
            search_themes(&seed).iter().all(|t| t.key != "kw:2"),
            "niche keywords are not searched"
        );
        assert!(qids_of_key("vampire").contains(&"Q2137852".to_owned()));
        assert_eq!(qids_of_key("Q5"), ["Q5"]);
    }

    #[test]
    fn a_broad_keyword_scores_but_fetches_no_titles() {
        let seed = seed_themes_from_keywords(
            [(9748, "revenge"), (1, "vampire hunter")],
            "Dune: Part Two",
            Some("Paul Atreides on a path of revenge."),
        );
        let Some(revenge) = seed.iter().find(|t| t.key == "revenge") else {
            panic!("revenge is a seed theme: {seed:?}");
        };
        assert!(revenge.weight > 0.0, "it still counts as a shared theme");
        assert!(keyword_ids(&revenge.qids).is_empty());
        let searched: Vec<&str> = search_themes(&seed)
            .iter()
            .map(|t| t.key.as_str())
            .collect();
        assert!(!searched.contains(&"revenge"), "{searched:?}");
        assert!(searched.contains(&"vampire"), "{searched:?}");
    }
}
