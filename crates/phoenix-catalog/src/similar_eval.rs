//! Offline evaluation of Details "More Like This" (`similar::rank_similar`).
//!
//! Frozen synthetic seeds with hand-written 0/1/2 relevance judgments for
//! every candidate (2 = clearly more of the same, 1 = reasonable, 0 = should
//! not be shown) and realistic hard negatives. The report (ordered ids,
//! nDCG@10, where each judged-0 title lands) is checked against the blessed
//! baseline in `tests/fixtures/similar_eval_baseline.txt`; rewrite it with
//! `PHOENIX_EVAL_BLESS=1` after an intended change and review the diff.
//! Every title and person is invented.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

use crate::facts::{self, Facts};
use crate::similar::{
    Candidate, FROM_GENRE, FROM_PERSON, FROM_THEME, FROM_TITLE, SimilarPreferences, TitleProfile,
    rank_similar,
};
use crate::themes::SeedTheme;
use crate::wikidata::TitleFacts;
use std::collections::HashSet;
use std::fmt::Write as _;

const LIMIT: usize = 20;

struct T {
    id: &'static str,
    title: &'static str,
    year: u16,
    genres: &'static [&'static str],
    rating: Option<f32>,
    pop: f64,
    makers: &'static [&'static str],
    cast: &'static [&'static str],
    themes: &'static [&'static str],
    plot: &'static str,
}

impl T {
    fn profile(&self) -> TitleProfile {
        let v = |s: &[&str]| s.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>();
        TitleProfile {
            imdb_id: self.id.into(),
            title: self.title.into(),
            plot: crate::plot::Plot::new(self.plot),
            year: Some(self.year),
            genres: v(self.genres),
            rating: self.rating,
            popularity: Some(self.pop),
            directors: v(self.makers),
            writers: Vec::new(),
            cast: v(self.cast),
            countries: vec!["United States".into()],
            themes: v(self.themes),
        }
    }
}

struct Seed {
    name: &'static str,
    seed: T,
    /// (candidate, sources that found it, grade).
    pool: Vec<(T, u8, u8)>,
    exclude: &'static [&'static str],
    prefs: SimilarPreferences,
}

#[allow(clippy::too_many_arguments)]
const fn t(
    id: &'static str,
    title: &'static str,
    year: u16,
    genres: &'static [&'static str],
    rating: Option<f32>,
    pop: f64,
    makers: &'static [&'static str],
    cast: &'static [&'static str],
    themes: &'static [&'static str],
    plot: &'static str,
) -> T {
    T {
        id,
        title,
        year,
        genres,
        rating,
        pop,
        makers,
        cast,
        themes,
        plot,
    }
}

const G: u8 = FROM_GENRE;
const P: u8 = FROM_PERSON;
const N: u8 = FROM_TITLE;
const H: u8 = FROM_THEME;

/// Popular filler sharing only broad genres (grade 0), different per seed.
fn filler(prefix: &str, genres: &'static [&'static str], n: usize) -> Vec<(T, u8, u8)> {
    (0..n)
        .map(|i| {
            let id: &'static str = Box::leak(format!("{prefix}{i:03}").into_boxed_str());
            let title: &'static str =
                Box::leak(format!("{prefix} Common Story {i}").into_boxed_str());
            #[allow(clippy::cast_precision_loss)]
            let pop = 40.0 + i as f64 * 9.0;
            (
                t(
                    id,
                    title,
                    2010 + (i as u16 % 15),
                    genres,
                    Some(6.4),
                    pop,
                    &[],
                    &[],
                    &[],
                    "People argue at work and at home",
                ),
                G,
                0,
            )
        })
        .collect()
}

#[rustfmt::skip]
fn seeds() -> Vec<Seed> {
    let mut out = vec![
        Seed {
            name: "space-drama",
            seed: t("tt9700000", "Starfall", 2016, &["Sci-Fi", "Adventure", "Drama"], Some(8.1), 300.0, &["Ava Lund"], &["Mara Quill", "Jon Pell"], &["space", "Q90000"], "A pilot answers a distress call from a derelict ship orbiting a dead star and meets an alien voice"),
            pool: vec![
                (t("tt9700001", "Starfall II", 2022, &["Sci-Fi", "Action", "Adventure"], Some(6.6), 250.0, &["Ben Kade"], &["Jon Pell"], &["space"], "The crew returns to the dead star to fight an alien armada"), N | G, 2),
                (t("tt9700002", "Orbit of Silence", 2019, &["Sci-Fi", "Drama", "Mystery"], Some(7.8), 120.0, &["Ava Lund"], &["Theo Banks"], &["space", "Q90000"], "Astronauts decode a silent alien signal while their orbit decays"), P | G | H, 2),
                (t("tt9700003", "Signal Lost", 2014, &["Sci-Fi", "Mystery", "Drama"], Some(7.9), 20.0, &["Rafe Collins"], &[], &["Q90000"], "A radio astronomer hears an alien signal from a distant star"), H, 2),
                (t("tt9700004", "The Long Dark Between", 2021, &["Sci-Fi", "Thriller"], Some(7.5), 60.0, &["Ilse Varga"], &["Mara Quill"], &["space"], "A cargo crew drifts between stars after the engine fails"), G | P | H, 1),
                // Wrong remake: same title, unrelated subject.
                (t("tt9700005", "Starfall", 1978, &["Western", "Drama"], Some(6.8), 8.0, &["Hal Brody"], &[], &[], "A drifter rides into a mining town the night a meteor falls"), N, 0),
                // Same cast, different subject.
                (t("tt9700006", "Seaside Diary", 2020, &["Romance", "Comedy"], Some(6.7), 70.0, &["Lucy Fenn"], &["Mara Quill"], &[], "A travel writer and a fisherman swap diaries for a summer"), P, 0),
                // Big hit sharing one broad genre.
                (t("tt9700007", "Titan Force", 2019, &["Action", "Adventure"], Some(6.9), 2_000.0, &["Max Rourke"], &["Chad Steele"], &[], "Armored heroes stop a giant robot from flattening the city"), G, 0),
                // Format mismatch: animated kids' space film.
                (t("tt9700008", "Puddle Planet", 2023, &["Animation", "Sci-Fi", "Family"], Some(6.9), 50.0, &["Elin Barr"], &[], &["space"], "Two frogs build a rocket to visit a planet made of puddles"), G | H, 1),
            ],
            exclude: &[],
            prefs: SimilarPreferences::default(),
        },
        Seed {
            name: "heist-thriller",
            seed: t("tt9710000", "Glass Vault", 2015, &["Crime", "Thriller"], Some(7.7), 200.0, &["Leo Marsh"], &["Dex Rowan", "Ana Petrov"], &["heist"], "A crew of thieves plans to empty a glass vault under a casino during a blackout"),
            pool: vec![
                (t("tt9710001", "The Night Exchange", 2018, &["Crime", "Thriller", "Drama"], Some(7.4), 100.0, &["Leo Marsh"], &["Ana Petrov"], &["heist"], "A safecracker robs the stock exchange at night"), P | G | H, 2),
                (t("tt9710002", "Six Locks", 2020, &["Crime", "Comedy"], Some(7.0), 130.0, &["Pia Sorel"], &["Dex Rowan"], &["heist"], "Six amateur thieves try to rob a museum"), P | H, 2),
                (t("tt9710003", "Copper Line", 2022, &["Crime", "Action"], Some(6.8), 80.0, &["Pia Sorel"], &[], &["heist"], "A train heist crew hijacks a freight line"), H, 2),
                (t("tt9710004", "Glass Vault 2", 2019, &["Crime", "Thriller"], Some(6.1), 150.0, &["Leo Marsh"], &["Dex Rowan"], &["heist"], "The thieves return for a second vault"), N | P, 1),
                // Same-name unrelated romance.
                (t("tt9710005", "Glass Vault", 2024, &["Romance", "Drama"], Some(6.2), 20.0, &["Ines Valo"], &[], &[], "A glassblower and a widowed architect slowly fall in love"), N, 0),
                // Shares only a broad keyword.
                (t("tt9710006", "Iron Vengeance", 2021, &["Action", "Thriller"], Some(6.3), 900.0, &["Dana Vey"], &[], &["kw:revenge"], "A soldier takes revenge on the men who killed his family"), G | H, 0),
                // Crew-only noise: same actor, unrelated subject.
                (t("tt9710007", "Paper Hearts", 2016, &["Comedy", "Romance"], Some(7.0), 140.0, &["Lucy Fenn"], &["Ana Petrov"], &[], "Two rival shop owners fall in love by letter"), P, 0),
                // Unrated small heist film (missing field).
                (t("tt9710008", "Ledger", 2017, &["Crime", "Drama"], None, 6.0, &["Tomas Ek"], &[], &["heist"], "A con artist robs a bank from inside without a gun"), H, 1),
            ],
            exclude: &[],
            prefs: SimilarPreferences::default(),
        },
        Seed {
            name: "vampire-horror-with-taste",
            seed: t("tt9720000", "Pale Hours", 2014, &["Horror", "Drama"], Some(7.3), 90.0, &["Edda Krane"], &["Lio Varn"], &["vampire", "Q90002"], "A lonely nurse falls for a vampire who visits the hospital before dawn"),
            pool: vec![
                (t("tt9720001", "Blood Orchard", 2019, &["Horror", "Thriller"], Some(6.9), 60.0, &["Edda Krane"], &["Sun Hae"], &["vampire"], "Apple pickers discover their employer feeds on blood"), P | H, 2),
                (t("tt9720002", "The Hollow Bride", 2017, &["Horror", "Fantasy"], Some(7.1), 25.0, &["Mats Orel"], &[], &["vampire", "Q90002"], "A bride in a gothic castle learns her groom is a vampire"), H, 2),
                (t("tt9720003", "Red Meridian", 2021, &["Horror", "Western"], Some(7.4), 15.0, &["Gus Tarr"], &[], &["vampire"], "Settlers are stalked by vampires who ride at night"), H, 2),
                (t("tt9720004", "Nocturne Hill", 2022, &["Horror", "Mystery"], Some(6.7), 45.0, &["Mats Orel"], &["Lio Varn"], &["haunted house", "Q90002"], "A family inherits a haunted house where the piano plays at night"), P | G | H, 1),
                (t("tt9720005", "Screamfest Weekend", 2023, &["Horror", "Comedy"], Some(5.6), 300.0, &["Ty Bale"], &[], &["slasher"], "Teenagers at a festival are picked off by a masked killer"), G, 0),
                (t("tt9720006", "Hospital Nights", 2020, &["Drama", "Romance"], Some(6.9), 150.0, &["Liv Pratt"], &[], &[], "The night staff of a hospital fall in and out of love"), G, 0),
            ],
            exclude: &["tt9720001"],
            prefs: SimilarPreferences {
                genres: HashSet::from(["western".to_owned()]),
                themes: HashSet::from(["vampire".to_owned()]),
                ..SimilarPreferences::default()
            },
        },
    ];
    out[0].pool.extend(filler("tt97009", &["Adventure", "Drama"], 14));
    out[1].pool.extend(filler("tt97109", &["Crime", "Drama"], 14));
    out[2].pool.extend(filler("tt97209", &["Horror"], 14));
    out
}

fn seed_themes(seed: &T) -> Vec<SeedTheme> {
    seed.themes
        .iter()
        .map(|k| SeedTheme {
            key: (*k).to_owned(),
            weight: if crate::themes::is_concept_key(k) {
                1.0
            } else {
                0.6
            },
            qids: Vec::new(),
        })
        .collect()
}

fn report() -> String {
    let mut out = String::new();
    let mut ndcgs = Vec::new();
    for s in seeds() {
        let grade = |id: &str| {
            s.pool
                .iter()
                .find(|(c, _, _)| c.id == id)
                .map_or(0, |(_, _, g)| *g)
        };
        // The pool's themes are what Wikidata would say about its titles.
        let known = |c: &T| {
            let themes: Vec<String> = c.themes.iter().map(|k| (*k).to_owned()).collect();
            Facts::new(
                Some(&TitleFacts {
                    editions: Some(20),
                    ..TitleFacts::default()
                }),
                &themes,
            )
        };
        let facts: Vec<Option<Facts>> = s.pool.iter().map(|(c, _, _)| known(c)).collect();
        let facts: Vec<Option<&Facts>> = facts.iter().map(Option::as_ref).collect();
        let candidates: Vec<Candidate<String>> = s
            .pool
            .iter()
            .zip(facts::compare(known(&s.seed).as_ref(), &facts))
            .map(|((c, sources, _), facts)| Candidate {
                profile: c.profile(),
                sources: *sources,
                themes: c.themes.iter().map(|k| (*k).to_owned()).collect(),
                fit: None,
                facts,
                item: c.id.to_owned(),
            })
            .collect();
        let exclude: HashSet<String> = s.exclude.iter().map(|x| (*x).to_owned()).collect();
        let result = rank_similar(
            &s.seed.profile(),
            &seed_themes(&s.seed),
            candidates,
            &exclude,
            LIMIT,
            &s.prefs,
        );
        for id in &result {
            assert!(
                !exclude.contains(id) && id != s.seed.id,
                "{}: {id} leaked",
                s.name
            );
        }
        let gain = |g: u8| f64::from((1u32 << g) - 1);
        #[allow(clippy::cast_precision_loss)]
        let dcg: f64 = result
            .iter()
            .take(10)
            .enumerate()
            .map(|(i, id)| gain(grade(id)) / ((i + 2) as f64).log2())
            .sum();
        let mut ideal: Vec<u8> = s
            .pool
            .iter()
            .filter(|(c, _, _)| !exclude.contains(c.id))
            .map(|(_, _, g)| *g)
            .collect();
        ideal.sort_unstable_by(|a, b| b.cmp(a));
        #[allow(clippy::cast_precision_loss)]
        let idcg: f64 = ideal
            .iter()
            .take(10)
            .enumerate()
            .map(|(i, g)| gain(*g) / ((i + 2) as f64).log2())
            .sum();
        let ndcg = if idcg > 0.0 { dcg / idcg } else { 0.0 };
        ndcgs.push(ndcg);
        let negatives: Vec<String> = s
            .pool
            .iter()
            .filter(|(c, _, g)| {
                *g == 0
                    && !c.id.starts_with("tt97009")
                    && !c.id.starts_with("tt97109")
                    && !c.id.starts_with("tt97209")
            })
            .map(|(c, _, _)| {
                let at = result.iter().position(|r| r == c.id);
                format!(
                    "{}@{}",
                    c.id,
                    at.map_or("-".to_owned(), |p| (p + 1).to_string())
                )
            })
            .collect();
        let _ = writeln!(
            out,
            "{}: ndcg10 {ndcg:.3} shown {} hard-negatives {}",
            s.name,
            result.len(),
            negatives.join(" ")
        );
        for (i, id) in result.iter().take(10).enumerate() {
            let _ = writeln!(out, "  {:>2}. {id} [g{}]", i + 1, grade(id));
        }
    }
    #[allow(clippy::cast_precision_loss)]
    let mean = ndcgs.iter().sum::<f64>() / ndcgs.len() as f64;
    let _ = writeln!(out, "\nmacro ndcg10 {mean:.3} over {} seeds", ndcgs.len());
    out
}

#[test]
fn details_report_matches_the_blessed_baseline() {
    let text = report();
    println!("{text}");
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/similar_eval_baseline.txt"
    );
    if std::env::var_os("PHOENIX_EVAL_BLESS").is_some() {
        std::fs::write(path, &text).unwrap();
        return;
    }
    let blessed = std::fs::read_to_string(path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        blessed == text,
        "the Details report changed; review it and bless with PHOENIX_EVAL_BLESS=1"
    );
}

/// D3 ablation: proves `FROM_TMDB_RECS` candidate retrieval adds zero unearned
/// scoring bonus to `rank_similar` (a grade-0 noisy `/recommendations` hit
/// cannot outrank genuine content matches simply by carrying the source bit).
#[test]
fn tmdb_recs_source_bit_adds_no_unearned_scoring_bonus() {
    let seed_list = seeds();
    let base_report = report();
    for s in &seed_list {
        let seed_prof = s.seed.profile();
        let st = seed_themes(&s.seed);
        let exclude: HashSet<String> = s.exclude.iter().map(|id| (*id).to_owned()).collect();
        let make = |extra_flag: u8| -> Vec<String> {
            let candidates: Vec<Candidate<String>> = s
                .pool
                .iter()
                .map(|(c, src, _)| {
                    let p = c.profile();
                    Candidate {
                        themes: p.themes.iter().cloned().collect(),
                        sources: *src | extra_flag,
                        fit: None,
                        facts: crate::facts::FactFit::default(),
                        item: p.imdb_id.clone(),
                        profile: p,
                    }
                })
                .collect();
            rank_similar(&seed_prof, &st, candidates, &exclude, LIMIT, &s.prefs)
        };
        assert_eq!(
            make(0),
            make(crate::similar::FROM_TMDB_RECS),
            "FROM_TMDB_RECS must not distort ranking order without a proven bonus ({})",
            s.name
        );
    }
    assert!(!base_report.is_empty());
}
