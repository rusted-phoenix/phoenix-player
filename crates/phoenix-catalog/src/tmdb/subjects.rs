//! What a viewer watches more of than others do. Superheroes turn up in every
//! large library, because the best-known films are full of them; fifteen heist
//! films don't. So the number of titles about a subject is compared with how
//! much is watched about it in general: its *fame*, from the votes of its
//! best-known titles.

use super::{TmdbProvider, keywords};
use crate::{CatalogError, themes};
use phoenix_tmdb::{Kind, ListItem, Page};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::time::{SystemTime, UNIX_EPOCH};

/// Keywords counted for one curated theme ("prison", "prison escape"…).
const THEME_KEYWORDS: usize = 3;
/// A count is looked up again after this.
const FRESH_SECS: i64 = 60 * 86_400;
/// Fame grows more slowly than votes: a viewer sees many smaller titles too.
const FAME_POWER: f32 = 0.6;
/// How fast votes fall from one title of a subject to the next, by place.
const FALL: f32 = 1.2;

/// What was counted for one keyword.
#[derive(Debug, Clone, Copy)]
pub(super) struct Counted {
    /// Known titles that have it.
    pub(super) titles: u32,
    fame: f32,
    at: i64,
}

/// A counted TMDB keyword, to be kept with the user's library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubjectFacts {
    show: bool,
    id: u64,
    name: String,
    titles: u32,
    fame: f32,
    /// When it was counted; 0 for a mood, which only its name is kept of.
    at: i64,
    /// Whether it stands for the curated subject its name belongs to, and not
    /// only for itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    subject: bool,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

/// How much people watch titles like these: the votes of the best-known ones
/// (`votes`, most first), and an estimate for the rest of `titles`.
#[allow(clippy::cast_precision_loss)] // an estimate
fn fame(votes: &[u32], titles: u32) -> f32 {
    let listed: f32 = votes
        .iter()
        .map(|v| (*v as f32).powf(FAME_POWER))
        .sum::<f32>();
    let Some(last) = votes.last().filter(|_| titles as usize > votes.len()) else {
        return listed;
    };
    let from = votes.len() as f32;
    let left = 1.0 - FALL * FAME_POWER;
    let rest = from / left * ((titles as f32 / from).powf(left) - 1.0);
    listed + (*last as f32).powf(FAME_POWER) * rest
}

impl TmdbProvider {
    /// Remembers the count of keyword `id` from its first list page.
    pub(super) fn remember_count(&self, kind: Kind, id: u64, page: &Page<ListItem>) {
        let votes: Vec<u32> = page
            .results
            .iter()
            .map(|r| r.vote_count.unwrap_or(0))
            .collect();
        if let Ok(mut counts) = self.keyword_counts.lock() {
            counts.insert(
                (kind, id),
                Counted {
                    titles: page.total_results,
                    fame: fame(&votes, page.total_results),
                    at: now(),
                },
            );
        }
    }

    /// The TMDB keywords seen for theme `key`.
    fn theme_ids(&self, key: &str) -> Vec<u64> {
        match key.strip_prefix(themes::KEYWORD_PREFIX) {
            Some(id) => id.parse().into_iter().collect(),
            None => self
                .theme_keywords
                .lock()
                .map_or_else(|_| Vec::new(), |c| c.get(key).cloned().unwrap_or_default()),
        }
    }

    /// The keywords that stand for theme `key`: the ones that were counted for
    /// it, or else the plainest names seen. None for moods and unknown keywords.
    pub(super) fn subject_keywords(&self, key: &str) -> Vec<u64> {
        let counted = self.counted_themes.lock();
        if let Some(ids) = counted.ok().and_then(|c| c.get(key).cloned()) {
            return ids;
        }
        let ids = self.theme_ids(key);
        let Ok(names) = self.keyword_names.lock() else {
            return Vec::new();
        };
        let mut named: Vec<(usize, u64)> = ids
            .into_iter()
            .filter_map(|id| {
                let name = names.get(&id)?;
                (keywords::relevance(name) >= 0.5).then_some((name.len(), id))
            })
            .collect();
        named.sort_unstable();
        named.truncate(THEME_KEYWORDS);
        named.into_iter().map(|(_, id)| id).collect()
    }

    /// The keywords of theme `key` that aren't counted yet, or long ago.
    fn uncounted(&self, kind: Kind, key: &str) -> Vec<u64> {
        let old = now() - FRESH_SECS;
        let ids = self.subject_keywords(key);
        let Ok(counts) = self.keyword_counts.lock() else {
            return Vec::new();
        };
        ids.into_iter()
            .filter(|id| counts.get(&(kind, *id)).is_none_or(|c| c.at < old))
            .collect()
    }

    /// Whether the keywords behind theme `key` were seen since the app started.
    fn knows_subject(&self, key: &str) -> bool {
        match key.strip_prefix(themes::KEYWORD_PREFIX) {
            Some(id) => id.parse().is_ok_and(|id| {
                self.keyword_names
                    .lock()
                    .is_ok_and(|names| names.contains_key(&id))
            }),
            None => self
                .theme_keywords
                .lock()
                .is_ok_and(|concepts| concepts.contains_key(key)),
        }
    }

    /// Whether [`Self::count_subject`] has nothing to do.
    pub(crate) fn subject_counted(&self, kind: Kind, key: &str) -> bool {
        let settled = key.starts_with(themes::KEYWORD_PREFIX)
            || self
                .counted_themes
                .lock()
                .is_ok_and(|c| c.contains_key(key));
        settled && self.knows_subject(key) && self.uncounted(kind, key).is_empty()
    }

    /// Counts the titles about theme `key` unless that is known. `example` is
    /// a title (IMDb id) that has the theme.
    pub(crate) async fn count_subject(
        &self,
        kind: Kind,
        key: &str,
        example: &str,
    ) -> Result<(), CatalogError> {
        if !self.knows_subject(key) {
            let id = self.tmdb_id(kind, example).await?;
            self.details(kind, id).await?;
        }
        let ids = self.subject_keywords(key);
        for id in self.uncounted(kind, key) {
            self.keyword_page(kind, id).await?;
        }
        if themes::is_concept_key(key)
            && let Ok(mut counted) = self.counted_themes.lock()
        {
            counted.entry(key.to_owned()).or_insert(ids);
        }
        Ok(())
    }

    /// How much people watch titles about each theme, where it was counted.
    /// Only comparable with each other.
    pub(crate) fn theme_fame<'a>(
        &self,
        kind: Kind,
        keys: impl Iterator<Item = &'a String>,
    ) -> HashMap<String, f32> {
        keys.filter_map(|key| {
            let ids = self.subject_keywords(key);
            let counts = self.keyword_counts.lock().ok()?;
            let (sum, most) = ids
                .iter()
                .filter_map(|id| counts.get(&(kind, *id)))
                .fold((0.0, 0.0_f32), |(s, m), c| (s + c.fame, m.max(c.fame)));
            // The lists of related keywords share many titles.
            (most > 0.0).then(|| (key.clone(), f32::midpoint(most, sum)))
        })
        .collect()
    }

    /// What was counted for these themes. Moods are listed too, so that a later
    /// run of the app knows them without looking up a title that has them.
    pub(crate) fn subject_facts<'a>(
        &self,
        kind: Kind,
        keys: impl Iterator<Item = &'a String>,
    ) -> Vec<SubjectFacts> {
        // Each keyword once, though it may stand for itself and for a subject.
        let mut ids: BTreeMap<u64, (bool, bool)> = BTreeMap::new();
        for key in keys {
            let chosen = self.subject_keywords(key);
            let mood = chosen.is_empty();
            let subject = self
                .counted_themes
                .lock()
                .is_ok_and(|c| c.contains_key(key));
            for id in if mood { self.theme_ids(key) } else { chosen } {
                let known = ids.entry(id).or_insert((mood, subject));
                known.1 |= subject;
            }
        }
        // Names before counts, as in `theme_weights`: the other way round, the
        // two could wait for each other forever.
        let (Ok(names), Ok(counts)) = (self.keyword_names.lock(), self.keyword_counts.lock())
        else {
            return Vec::new();
        };
        ids.into_iter()
            .filter_map(|(id, (mood, subject))| {
                let (titles, fame, at) = if mood {
                    (0, 0.0, 0)
                } else {
                    let c = counts.get(&(kind, id))?;
                    (c.titles, c.fame, c.at)
                };
                Some(SubjectFacts {
                    show: kind == Kind::Tv,
                    id,
                    name: names.get(&id)?.clone(),
                    titles,
                    fame,
                    at,
                    subject,
                })
            })
            .collect()
    }

    /// Takes back what [`Self::subject_facts`] gave.
    pub(crate) fn learn_subjects(&self, facts: &[SubjectFacts]) {
        let names: Vec<phoenix_tmdb::Keyword> = facts
            .iter()
            .map(|f| phoenix_tmdb::Keyword {
                id: f.id,
                name: f.name.clone(),
            })
            .collect();
        self.learn_keywords(&names);
        if let Ok(mut counted) = self.counted_themes.lock() {
            for f in facts.iter().filter(|f| f.subject) {
                let Some((key, _)) = themes::keyword_theme(f.id, &f.name) else {
                    continue;
                };
                if themes::is_concept_key(&key) {
                    let ids = counted.entry(key).or_default();
                    if f.at > 0 && !ids.contains(&f.id) {
                        ids.push(f.id);
                    }
                }
            }
        }
        if let Ok(mut counts) = self.keyword_counts.lock() {
            for f in facts.iter().filter(|f| f.at > 0) {
                let kind = if f.show { Kind::Tv } else { Kind::Movie };
                counts.entry((kind, f.id)).or_insert(Counted {
                    titles: f.titles,
                    fame: f.fame,
                    at: f.at,
                });
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_subject_of_hits_is_more_famous_than_one_with_more_titles() {
        let hits = fame(&[30_000; 20], 120);
        let many = fame(&[1_500; 20], 700);
        assert!(hits > 2.0 * many, "{hits} {many}");
        // Titles beyond the listed ones count, each less than the last listed.
        let listed = fame(&[1_500; 20], 20);
        assert!(many > listed && many < listed * 35.0, "{many} {listed}");
        assert!(fame(&[], 0).abs() < f32::EPSILON);
    }

    fn offline() -> TmdbProvider {
        TmdbProvider::with_base(
            phoenix_tmdb::TmdbToken::new("eyJtest-token").unwrap(),
            reqwest::Client::new(),
            None,
            "http://127.0.0.1:9/3",
        )
    }

    /// Otherwise picks would depend on what else was on screen before.
    #[test]
    fn a_counted_subject_keeps_its_keywords_whatever_is_seen_later() {
        let fact = |id, name: &str| SubjectFacts {
            show: false,
            id,
            name: name.into(),
            titles: 80,
            fame: 1.0,
            at: now(),
            subject: true,
        };
        let seen = |id, name: &str| phoenix_tmdb::Keyword {
            id,
            name: name.into(),
        };
        let key = themes::keyword_theme(1, "bank heist").unwrap().0;
        for (id, name) in [(2, "heist gone wrong"), (3, "heist")] {
            assert_eq!(themes::keyword_theme(id, name).unwrap().0, key);
        }
        let p = offline();
        // Seen before the library was read, and after.
        p.learn_keywords(&[seen(3, "heist")]);
        p.learn_subjects(&[fact(1, "bank heist"), fact(2, "heist gone wrong")]);
        let chosen = p.subject_keywords(&key);
        assert_eq!(chosen, [1, 2]);
        let weight = p.theme_weights(Kind::Movie, [&key].into_iter());
        // One nobody counted, which weighs less than a rare one.
        p.learn_keywords(&[seen(4, "art heist")]);
        assert_eq!(p.subject_keywords(&key), chosen);
        assert_eq!(p.theme_weights(Kind::Movie, [&key].into_iter()), weight);
        assert!(weight[&key] > 0.7, "{weight:?}");
        assert!(p.subject_counted(Kind::Movie, &key));
        assert_eq!(p.subject_facts(Kind::Movie, [&key].into_iter()).len(), 2);
    }

    /// Keywords of a subject are saved for themselves too, when many titles of
    /// the library have them. They don't stand for the subject then.
    #[test]
    fn a_saved_subject_comes_back_with_the_keywords_it_was_counted_with() {
        let named = |id, name: &str| phoenix_tmdb::Keyword {
            id,
            name: name.into(),
        };
        let page = |titles| Page {
            page: 1,
            results: Vec::new(),
            total_pages: 1,
            total_results: titles,
        };
        let key = themes::keyword_theme(1, "heist").unwrap().0;
        let own = format!("{}9", themes::KEYWORD_PREFIX);
        let first = offline();
        first.learn_keywords(&[named(1, "heist"), named(9, "heist gone wrong")]);
        first.remember_count(Kind::Movie, 1, &page(80));
        first.remember_count(Kind::Movie, 9, &page(4_000));
        first
            .counted_themes
            .lock()
            .unwrap()
            .insert(key.clone(), vec![1]);
        let keys = [&key, &own];
        let saved = first.subject_facts(Kind::Movie, keys.into_iter());
        assert_eq!(saved.len(), 2);
        let next = offline();
        next.learn_subjects(&saved);
        assert_eq!(next.subject_keywords(&key), [1]);
        assert_eq!(
            next.theme_weights(Kind::Movie, keys.into_iter()),
            first.theme_weights(Kind::Movie, keys.into_iter())
        );
        assert_eq!(next.subject_facts(Kind::Movie, keys.into_iter()), saved);
    }

    /// Home ranks picks while the background lookup saves the library.
    #[test]
    fn weighing_and_saving_subjects_at_once_never_blocks() {
        let p = Arc::new(offline());
        let facts: Vec<SubjectFacts> = (1..=50)
            .map(|id| SubjectFacts {
                show: false,
                id,
                name: format!("subject {id}"),
                titles: 80,
                fame: 1.0,
                at: 1_800_000_000,
                subject: false,
            })
            .collect();
        p.learn_subjects(&facts);
        let keys: Arc<Vec<String>> = Arc::new((1..=50).map(|id| format!("kw:{id}")).collect());
        let (done, finished) = std::sync::mpsc::channel();
        for saves in [true, false, true, false] {
            let (p, keys, done) = (Arc::clone(&p), Arc::clone(&keys), done.clone());
            std::thread::spawn(move || {
                for _ in 0..5_000 {
                    if saves {
                        assert_eq!(p.subject_facts(Kind::Movie, keys.iter()).len(), 50);
                    } else {
                        assert_eq!(p.theme_weights(Kind::Movie, keys.iter()).len(), 50);
                    }
                }
                let _ = done.send(());
            });
        }
        for _ in 0..4 {
            finished
                .recv_timeout(std::time::Duration::from_secs(20))
                .expect("the lookups wait for each other");
        }
    }
}
