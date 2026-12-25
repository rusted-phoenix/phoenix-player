//! How alike titles are by what Wikidata says about them, for "More Like
//! This" without TMDB.
//!
//! Wikidata lists a title's fine genres ("vampire film") and main subjects,
//! about four in all. A shared one counts by how rare it is among the
//! candidates, so "drama film" says next to nothing without a list of words to
//! leave out. How many Wikipedias write about a title tells how well known it
//! is: Cinemeta's popularity only says what is watched this week.
//!
//! Titles of one media franchise belong together whatever their genres, also
//! when their names say nothing about it (Better Call Saul, Breaking Bad).
//!
//! Facts are fetched in the background, so some candidates have none yet.
//! Those count as average: titles whose facts happen to be here would
//! otherwise always win against the rest.

use crate::matching::ThemeEvidence;
use crate::similar::{Evidence, SERIES_LIKENESS, likeness};
use crate::themes;
use crate::wikidata::TitleFacts;
use std::collections::HashMap;

/// Wikipedia editions of the best-known titles, where fame ends.
const MOST_EDITIONS: f32 = 400.0;
/// Wikipedia editions assumed for a title nothing is known about: the facts
/// that come with the app start at ten.
pub(crate) const LITTLE_KNOWN: u32 = 5;
/// Fame of a title when that of no candidate is known.
const USUAL_FAME: f32 = 0.5;

/// What Wikidata says about a title, ready to compare.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Facts {
    /// Theme keys of its genres and subjects ([`themes::key_of_qid`]), sorted.
    keys: Vec<String>,
    /// Media franchises it belongs to.
    franchises: Vec<String>,
    /// Wikipedia editions with an article about it, if known.
    editions: Option<u32>,
}

impl Facts {
    /// The facts of a title that Wikidata's lists for the themes `listed` have:
    /// it has those themes even while its own facts are still on their way.
    /// `None` when nothing is known at all.
    pub(crate) fn new(known: Option<&TitleFacts>, listed: &[String]) -> Option<Self> {
        if known.is_none() && listed.is_empty() {
            return None;
        }
        let mut keys: Vec<String> = known
            .iter()
            .flat_map(|f| &f.facets)
            .map(|f| themes::key_of_qid(&f.qid))
            .chain(listed.iter().cloned())
            .collect();
        keys.sort_unstable();
        keys.dedup();
        Some(Self {
            keys,
            franchises: known.map_or_else(Vec::new, |f| f.franchises.clone()),
            editions: known.and_then(|f| f.editions),
        })
    }

    /// Whether Wikidata has answered for the title itself.
    pub(crate) fn complete(&self) -> bool {
        self.editions.is_some()
    }
}

/// How a candidate compares with the seed by its facts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FactFit {
    /// Shared genres and subjects by rarity, 0 (none) to 1 (the same).
    pub subjects: f32,
    /// How well known it is, 0 to 1.
    pub fame: f32,
    /// Part of the same media franchise.
    pub same_franchise: bool,
}

impl FactFit {
    /// How promising a title is by its facts alone.
    pub(crate) fn promise(&self) -> f32 {
        let alike = Evidence {
            likeness: likeness(self.subjects, 0.0)
                + if self.same_franchise {
                    SERIES_LIKENESS
                } else {
                    0.0
                },
            fame: self.fame,
            ..Evidence::default()
        };
        alike.score(0.8)
    }
}

impl Default for FactFit {
    /// Nothing is known about any candidate.
    fn default() -> Self {
        Self {
            subjects: 0.0,
            fame: USUAL_FAME,
            same_franchise: false,
        }
    }
}

/// How well known a title with articles in `editions` Wikipedias is, 0 to 1.
#[allow(clippy::cast_precision_loss)] // a few hundred
pub(crate) fn fame(editions: u32) -> f32 {
    ((editions as f32).ln_1p() / MOST_EDITIONS.ln_1p()).min(1.0)
}

/// The votes a title as well known as this has on TMDB, so that both sources
/// count popularity alike ([`crate::similar::fame`] of it is [`fame`]).
pub(crate) fn as_votes(editions: u32) -> f64 {
    (1.0 + f64::from(editions)).powi(2) - 1.0
}

/// How rare a fact is that `with` of `all` titles have: 1 when none has it, 0
/// when they all do.
pub(crate) fn rarity(with: f32, all: f32) -> f32 {
    if all > 0.0 {
        (1.0 - with.ln_1p() / all.ln_1p()).max(0.0)
    } else {
        0.0
    }
}

fn average(values: impl Iterator<Item = f32> + Clone) -> Option<f32> {
    #[allow(clippy::cast_precision_loss)] // a few hundred
    let n = values.clone().count() as f32;
    (n > 0.0).then(|| values.sum::<f32>() / n)
}

/// Compares every candidate with the seed. `None` is a title whose facts are
/// not known (yet); it is taken for average.
pub(crate) fn compare(seed: Option<&Facts>, candidates: &[Option<&Facts>]) -> Vec<FactFit> {
    let mut titles: HashMap<&str, u16> = HashMap::new();
    let mut described = 0_u16;
    for facts in candidates.iter().flatten().filter(|f| !f.keys.is_empty()) {
        described = described.saturating_add(1);
        for key in &facts.keys {
            let n = titles.entry(key).or_default();
            *n = n.saturating_add(1);
        }
    }
    let weight = |key: &str| {
        let with = titles.get(key).copied().unwrap_or(0);
        // The candidates were chosen for what they share with the seed, so
        // only the rarest facts tell them apart.
        rarity(f32::from(with), f32::from(described)).powi(2)
    };
    let mass = |facts: &Facts| facts.keys.iter().map(|k| weight(k)).sum::<f32>();
    let subjects: Vec<Option<f32>> = candidates
        .iter()
        .map(|c| {
            let (seed, own) = (seed?, (*c)?);
            let shared: f32 = own
                .keys
                .iter()
                .filter(|k| seed.keys.binary_search(k).is_ok())
                .map(|k| weight(k))
                .sum();
            Some(ThemeEvidence::FACTS.fit(shared, mass(seed), mass(own)))
        })
        .collect();
    // Likeness grows with the root of the subjects, so that is averaged.
    let usual = average(subjects.iter().flatten().map(|s| s.sqrt())).map_or(0.0, |s| s * s);
    let fames: Vec<Option<f32>> = candidates
        .iter()
        .map(|c| c.and_then(|f| f.editions).map(fame))
        .collect();
    let usual_fame = average(fames.iter().flatten().copied()).unwrap_or(USUAL_FAME);
    let franchises = seed.map_or(&[][..], |s| &s.franchises);
    candidates
        .iter()
        .zip(subjects)
        .zip(fames)
        .map(|((facts, subjects), fame)| FactFit {
            subjects: subjects.unwrap_or(usual),
            fame: fame.unwrap_or(usual_fame),
            same_franchise: facts
                .is_some_and(|f| f.franchises.iter().any(|q| franchises.contains(q))),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(keys: &[&str], editions: u32) -> Facts {
        let mut keys: Vec<String> = keys.iter().map(|k| (*k).to_owned()).collect();
        keys.sort_unstable();
        Facts {
            keys,
            franchises: Vec::new(),
            editions: Some(editions),
        }
    }

    /// Ten dramas, one of them about vampires, against a drama about vampires.
    fn dramas() -> (Facts, Vec<Facts>) {
        let mut all = vec![facts(&["drama", "vampire"], 40)];
        all.extend((0..9).map(|_| facts(&["drama"], 40)));
        (facts(&["drama", "vampire"], 40), all)
    }

    #[test]
    fn a_rare_shared_fact_says_more_than_one_they_all_have() {
        let (seed, all) = dramas();
        let fits = compare(Some(&seed), &all.iter().map(Some).collect::<Vec<_>>());
        assert!(fits[0].subjects > 0.3, "{fits:?}");
        assert!(fits[1].subjects < 0.01, "{fits:?}");
        // Sharing everything is still no proof when there is so little.
        assert!(fits[0].subjects < 0.9, "{fits:?}");
    }

    #[test]
    fn titles_whose_facts_are_not_here_yet_count_as_average() {
        let (seed, all) = dramas();
        let mut known: Vec<Option<&Facts>> = all.iter().map(Some).collect();
        known.push(None);
        let fits = compare(Some(&seed), &known);
        let (alike, plain, unknown) = (fits[0], fits[1], fits[10]);
        assert!(alike.subjects > unknown.subjects && unknown.subjects > plain.subjects);
        assert!((unknown.fame - plain.fame).abs() < 1e-6);
        // Nothing known about anyone: no one gains.
        let none = compare(Some(&seed), &[None, None]);
        assert_eq!(none, vec![FactFit::default(); 2]);
        assert_eq!(compare(None, &[Some(&all[0])])[0].subjects.to_bits(), 0);
    }

    #[test]
    fn editions_count_like_votes() {
        for editions in [0, 1, 12, 90, 300] {
            let as_votes = crate::similar::fame(as_votes(editions));
            assert!((fame(editions) - as_votes).abs() < 0.01, "{editions}");
        }
    }

    #[test]
    fn a_shared_media_franchise_is_recognised() {
        let part = |franchise: &str| Facts {
            franchises: vec![franchise.to_owned()],
            ..facts(&["drama"], 40)
        };
        let (seed, spin_off, other) = (part("Q1"), part("Q1"), part("Q2"));
        let fits = compare(Some(&seed), &[Some(&spin_off), Some(&other), None]);
        assert!(fits[0].same_franchise && !fits[1].same_franchise && !fits[2].same_franchise);
    }

    #[test]
    fn a_title_on_a_theme_list_has_that_theme_before_its_own_facts_arrive() {
        assert_eq!(Facts::new(None, &[]), None);
        let listed = Facts::new(None, &["vampire".to_owned()]).unwrap_or_default();
        assert!(!listed.complete());
        let (seed, all) = dramas();
        let mut known: Vec<Option<&Facts>> = all.iter().skip(1).map(Some).collect();
        known.extend([Some(&listed), None]);
        let fits = compare(Some(&seed), &known);
        assert!(fits[9].subjects > 4.0 * fits[10].subjects, "{fits:?}");
        let answered = TitleFacts {
            editions: Some(3),
            ..TitleFacts::default()
        };
        let both = Facts::new(Some(&answered), &["vampire".to_owned()]).unwrap_or_default();
        assert!(both.complete() && both.keys == ["vampire"]);
    }

    #[test]
    fn fame_grows_with_the_wikipedias_that_write_about_a_title() {
        assert!(fame(0) < fame(5) && fame(5) < fame(60) && fame(60) < 1.0);
        assert!((fame(5_000) - 1.0).abs() < 1e-6);
    }
}
