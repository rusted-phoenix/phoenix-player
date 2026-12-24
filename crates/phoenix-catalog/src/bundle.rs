//! What Wikidata says about the best-known films and series, shipped with the
//! app: every title at least ten Wikipedias write about, with
//! its fine genres, main subjects and media franchises.
//!
//! So Cinemeta mode knows most titles' subjects at once, also offline, and
//! Wikidata isn't asked about them. That matters most for personal picks, which
//! never ask Wikidata anything because it would learn what someone watched.
//! Titles that aren't in here (new or little known) are asked about as before
//! where that is fine (`wikidata.rs`).
//!
//! The data is Wikidata's own (CC0). `data/title_facts.bin` is read in place:
//! nothing is unpacked but the names. To renew it before a release:
//! `cargo test -p phoenix-catalog renew_the_bundled_facts -- --ignored`.
//!
//! Layout, all numbers little endian: [`MAGIC`]; the counts of values `V`,
//! titles `N` and facts `M` (`u32`); `V` Wikidata numbers (`u32`); `V` English
//! names (length as `u8`, then UTF-8); `N` IMDb numbers, ascending (`u32`); `N`
//! heads (`u16`: series bit, 6 bits number of facts, 9 bits Wikipedia editions);
//! `M` facts in the order of the titles (`u16`: 2 bits kind, 14 bits value).

use crate::facts::{self, FactFit};
use crate::matching::{ThemeEvidence, ThemeWeights};
use crate::themes::{self, Facet};
use crate::wikidata::TitleFacts;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

const MAGIC: &[u8; 4] = b"PTF2";
/// Titles whose facts are found by adding up counts from the last known place.
const BLOCK: usize = 64;
const GENRE: u16 = 0;
const FRANCHISE: u16 = 2;

/// The bundled facts, read in place.
#[derive(Debug)]
pub(crate) struct Bundle {
    qids: &'static [u8],
    names: Vec<&'static str>,
    titles: &'static [u8],
    /// The number TMDB gives each title, as Wikidata has it; 0 if it doesn't.
    tmdb: &'static [u8],
    heads: &'static [u8],
    facts: &'static [u8],
    /// Where the facts of every [`BLOCK`]th title start.
    blocks: Vec<u32>,
    /// Wikidata number → value.
    values: HashMap<u32, u16>,
    themes: Themes,
}

/// What the genres and subjects say, counted over all titles here. Several can
/// mean the same ("heist film", "robbery"): they share a theme key.
#[derive(Debug, Default)]
struct Themes {
    /// Value → number of its theme.
    of_value: Vec<u16>,
    /// Theme key → number.
    numbers: HashMap<String, u16>,
    /// Theme number → how much sharing it says, among films and among series.
    rarity: Vec<[f32; 2]>,
    /// Theme number → Wikipedia editions of all titles with it, likewise.
    fame: Vec<[f32; 2]>,
}

fn u32_at(bytes: &[u8], i: usize) -> Option<u32> {
    let b = bytes.get(i * 4..i * 4 + 4)?;
    Some(u32::from_le_bytes(b.try_into().ok()?))
}

fn u16_at(bytes: &[u8], i: usize) -> Option<u16> {
    let b = bytes.get(i * 2..i * 2 + 2)?;
    Some(u16::from_le_bytes(b.try_into().ok()?))
}

/// The bits of a head that count Wikipedia editions.
const EDITIONS: u16 = 0x1ff;

fn facts_in(head: u16) -> usize {
    usize::from(head >> 9 & 0x3f)
}

/// "tt0068646" → 68646.
fn number(imdb_id: &str) -> Option<u32> {
    imdb_id.strip_prefix("tt")?.parse().ok()
}

impl Bundle {
    /// The bundle of this build; `None` (and nothing breaks) if it is damaged.
    pub(crate) fn get() -> Option<&'static Self> {
        static BUNDLE: OnceLock<Option<Bundle>> = OnceLock::new();
        BUNDLE
            .get_or_init(|| Bundle::read(include_bytes!("../data/title_facts.bin")))
            .as_ref()
    }

    fn read(data: &'static [u8]) -> Option<Self> {
        let body = data.strip_prefix(MAGIC)?;
        let count = |i| u32_at(body, i).and_then(|n| usize::try_from(n).ok());
        let (values, titles, facts) = (count(0)?, count(1)?, count(2)?);
        let (qids, mut rest) = body.get(12..)?.split_at_checked(values.checked_mul(4)?)?;
        let mut names = Vec::with_capacity(values);
        for _ in 0..values {
            let (len, after) = rest.split_first()?;
            let (name, after) = after.split_at_checked(usize::from(*len))?;
            names.push(std::str::from_utf8(name).ok()?);
            rest = after;
        }
        let (ids, rest) = rest.split_at_checked(titles.checked_mul(4)?)?;
        let (tmdb, rest) = rest.split_at_checked(titles.checked_mul(4)?)?;
        let (heads, rest) = rest.split_at_checked(titles.checked_mul(2)?)?;
        if rest.len() != facts.checked_mul(2)? {
            return None;
        }
        let mut blocks = Vec::with_capacity(titles / BLOCK + 1);
        let mut start = 0;
        for i in 0..titles {
            if i % BLOCK == 0 {
                blocks.push(u32::try_from(start).ok()?);
            }
            start += facts_in(u16_at(heads, i)?);
        }
        let by_number = (0..values)
            .filter_map(|v| Some((u32_at(qids, v)?, u16::try_from(v).ok()?)))
            .collect();
        let mut bundle = Self {
            qids,
            names,
            titles: ids,
            tmdb,
            heads,
            facts: rest,
            blocks,
            values: by_number,
            themes: Themes::default(),
        };
        bundle.themes = bundle.count_themes()?;
        (start == facts).then_some(bundle)
    }

    fn count_themes(&self) -> Option<Themes> {
        let mut t = Themes::default();
        for value in 0..self.names.len() {
            let next = u16::try_from(t.numbers.len()).ok()?;
            let key = themes::key_of_qid(&self.qid(value));
            t.of_value.push(*t.numbers.entry(key).or_insert(next));
        }
        t.rarity = vec![[0.0; 2]; t.numbers.len()];
        t.fame = t.rarity.clone();
        let mut described = [0.0; 2];
        let mut own = Vec::new();
        for (head, facts) in self.each() {
            let kind = usize::from(head >> 15);
            t.of(facts, &mut own);
            if !own.is_empty() {
                described[kind] += 1.0;
            }
            for theme in &own {
                t.rarity[usize::from(*theme)][kind] += 1.0;
                t.fame[usize::from(*theme)][kind] += f32::from(head & EDITIONS);
            }
        }
        for with in &mut t.rarity {
            *with = [0, 1].map(|k| facts::rarity(with[k], described[k]));
        }
        Some(t)
    }

    /// Head and facts of every title, in order.
    fn each(&self) -> impl Iterator<Item = (u16, &'static [u8])> + '_ {
        let mut at = 0;
        (0..self.len()).map(move |title| {
            let head = self.head(title);
            let from = at;
            at += facts_in(head) * 2;
            (head, self.facts.get(from..at).unwrap_or_default())
        })
    }

    fn len(&self) -> usize {
        self.heads.len() / 2
    }

    fn head(&self, title: usize) -> u16 {
        u16_at(self.heads, title).unwrap_or(0)
    }

    /// (kind, value) of every fact of the title at `title`.
    fn facts_of(&self, title: usize) -> impl Iterator<Item = (u16, usize)> + '_ {
        let block = title / BLOCK;
        let before: usize = (block * BLOCK..title).map(|i| facts_in(self.head(i))).sum();
        let start = self.blocks.get(block).map_or(0, |b| *b as usize) + before;
        (start..start + facts_in(self.head(title)))
            .filter_map(|i| u16_at(self.facts, i))
            .map(|f| (f >> 14, usize::from(f & 0x3fff)))
    }

    fn qid(&self, value: usize) -> String {
        format!("Q{}", u32_at(self.qids, value).unwrap_or(0))
    }

    /// What Wikidata says about a title, if it is in the bundle.
    pub(crate) fn facts(&self, imdb_id: &str) -> Option<TitleFacts> {
        let wanted = number(imdb_id)?;
        let (mut from, mut to) = (0, self.len());
        while from < to {
            let mid = (from + to) / 2;
            match u32_at(self.titles, mid)?.cmp(&wanted) {
                std::cmp::Ordering::Less => from = mid + 1,
                std::cmp::Ordering::Greater => to = mid,
                std::cmp::Ordering::Equal => {
                    let mut out = TitleFacts {
                        editions: Some(u32::from(self.head(mid) & EDITIONS)),
                        ..TitleFacts::default()
                    };
                    for (kind, value) in self.facts_of(mid) {
                        if kind == FRANCHISE {
                            out.franchises.push(self.qid(value));
                        } else {
                            out.facets.push(Facet {
                                qid: self.qid(value),
                                label: self
                                    .names
                                    .get(value)
                                    .filter(|n| !n.is_empty())
                                    .map(|n| (*n).to_owned()),
                                genre: kind == GENRE,
                            });
                        }
                    }
                    return Some(out);
                }
            }
        }
        None
    }

    /// The English name of a genre or subject, if any title here has it.
    pub(crate) fn name(&self, qid: &str) -> Option<&'static str> {
        let value = self.values.get(&qid.strip_prefix('Q')?.parse().ok()?)?;
        self.names.get(usize::from(*value)).copied()
    }

    /// The names of the genres of every film (or with `series` series) at least
    /// `editions` Wikipedias write about.
    #[cfg(test)]
    pub(crate) fn genre_names(
        &self,
        series: bool,
        editions: u16,
    ) -> impl Iterator<Item = Vec<&'static str>> + '_ {
        let known = move |head: u16| (head >> 15 == 1) == series && head & EDITIONS >= editions;
        let titles = self.each().filter(move |(head, _)| known(*head));
        titles.map(|(_, facts)| {
            let genres = pairs(facts).filter(|(kind, _)| *kind == GENRE);
            genres
                .filter_map(|(_, v)| self.names.get(usize::from(v)).copied())
                .collect()
        })
    }

    /// The best-known titles (most Wikipedia editions) with any of `qids` as
    /// genre or subject, at most `limit`: films, or with `series` series.
    pub(crate) fn titles_with(&self, qids: &[String], series: bool, limit: usize) -> Vec<String> {
        let wanted: Vec<u16> = qids
            .iter()
            .filter_map(|q| self.values.get(&q.strip_prefix('Q')?.parse().ok()?))
            .copied()
            .collect();
        if wanted.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(u16, usize)> = Vec::new();
        for (title, (head, facts)) in self.each().enumerate() {
            if (head >> 15 == 1) == series
                && pairs(facts).any(|(kind, v)| kind != FRANCHISE && wanted.contains(&v))
            {
                found.push((head & EDITIONS, title));
            }
        }
        found.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        found
            .into_iter()
            .take(limit)
            .filter_map(|(_, t)| self.imdb_id(t))
            .collect()
    }

    fn imdb_id(&self, title: usize) -> Option<String> {
        Some(format!("tt{:07}", u32_at(self.titles, title)?))
    }

    /// How telling each theme is among films (or `series`), 0 to 1. One that
    /// hardly any title here has is rare.
    pub(crate) fn theme_weights<'a>(
        &self,
        series: bool,
        keys: impl Iterator<Item = &'a String>,
    ) -> ThemeWeights {
        let weights = keys.map(|key| {
            let known = self.themes.numbers.get(key);
            let weight = known.map_or(UNKNOWN_THEME, |t| self.themes.weight(*t, series));
            (key.clone(), weight)
        });
        ThemeWeights::new(weights.collect(), ThemeEvidence::FACTS)
    }

    /// How well known the films (or `series`) about each theme are together.
    pub(crate) fn theme_fame<'a>(
        &self,
        series: bool,
        keys: impl Iterator<Item = &'a String>,
    ) -> HashMap<String, f32> {
        keys.filter_map(|key| {
            let theme = usize::from(*self.themes.numbers.get(key)?);
            let fame = self.themes.fame[theme][usize::from(series)];
            (fame > 0.0).then(|| (key.clone(), fame))
        })
        .collect()
    }

    fn liked(&self, facts: &TitleFacts, series: bool) -> Liked {
        let value = |qid: &String| {
            let number = qid.strip_prefix('Q')?.parse().ok()?;
            self.values.get(&number).copied()
        };
        let own = facts.facets.iter().filter_map(|f| value(&f.qid));
        let mut themes: Vec<u16> = own
            .filter_map(|v| self.themes.of_value.get(usize::from(v)).copied())
            .collect();
        themes.sort_unstable();
        themes.dedup();
        Liked {
            mass: themes.iter().map(|t| self.themes.weight(*t, series)).sum(),
            themes,
            franchises: facts.franchises.iter().filter_map(value).collect(),
        }
    }

    /// For each of the `liked` titles the [`CLOSEST`] ones that aren't `seen`,
    /// by how alike and how well known they are: (score, place).
    fn closest(
        &self,
        liked: &[TitleFacts],
        series: bool,
        seen: &HashSet<String>,
    ) -> Vec<Vec<(f32, usize)>> {
        let liked: Vec<Liked> = liked.iter().map(|f| self.liked(f, series)).collect();
        let seen: HashSet<u32> = seen
            .iter()
            .filter_map(|id| id.strip_prefix("tt")?.parse().ok())
            .collect();
        let mut found = self.related(&liked, series, &seen);
        for found in &mut found {
            if found.len() > CLOSEST {
                found.select_nth_unstable_by(CLOSEST, best_first);
                found.truncate(CLOSEST);
            }
            found.sort_unstable_by(best_first);
        }
        found
    }

    /// For each of the `liked` titles every one that shares a fact with it and
    /// isn't `seen`: (how promising, place).
    fn related(
        &self,
        liked: &[Liked],
        series: bool,
        seen: &HashSet<u32>,
    ) -> Vec<Vec<(f32, usize)>> {
        let mut found: Vec<Vec<(f32, usize)>> = vec![Vec::new(); liked.len()];
        let mut own = Vec::new();
        for (title, (head, facts)) in self.each().enumerate() {
            let id = u32_at(self.titles, title);
            if (head >> 15 == 1) != series || id.is_none_or(|id| seen.contains(&id)) {
                continue;
            }
            self.themes.of(facts, &mut own);
            let mass = own.iter().map(|t| self.themes.weight(*t, series)).sum();
            for (liked, found) in liked.iter().zip(&mut found) {
                let shared: f32 = own
                    .iter()
                    .filter(|t| liked.themes.binary_search(t).is_ok())
                    .map(|t| self.themes.weight(*t, series))
                    .sum();
                let same_franchise = !liked.franchises.is_empty()
                    && pairs(facts).any(|(k, v)| k == FRANCHISE && liked.franchises.contains(&v));
                if shared > 0.0 || same_franchise {
                    let fit = FactFit {
                        subjects: ThemeEvidence::FACTS.fit(shared, liked.mass, mass),
                        fame: facts::fame(u32::from(head & EDITIONS)),
                        same_franchise,
                    };
                    found.push((fit.promise(), title));
                }
            }
        }
        found
    }

    /// The films (or `series`) that share facts with `imdb_id`, most promising
    /// first, as TMDB numbers them. Empty when nothing is known about it.
    pub(crate) fn alike_on_tmdb(&self, imdb_id: &str, series: bool) -> Vec<Alike> {
        let Some((number, facts)) = number(imdb_id).zip(self.facts(imdb_id)) else {
            return Vec::new();
        };
        let liked = [self.liked(&facts, series)];
        let mut found = self
            .related(&liked, series, &HashSet::from([number]))
            .swap_remove(0);
        found.sort_unstable_by(best_first);
        let on_tmdb = |(_, title): (f32, usize)| {
            let tmdb_id = u32_at(self.tmdb, title).filter(|id| *id > 0)?;
            Some(Alike {
                tmdb_id: u64::from(tmdb_id),
                title,
            })
        };
        found.into_iter().filter_map(on_tmdb).collect()
    }

    /// The IMDb id of a title found here.
    pub(crate) fn imdb_id_of(&self, title: &Alike) -> Option<String> {
        self.imdb_id(title.title)
    }

    /// The films (or `series`) most like the `liked` titles, strongest liking
    /// first, without `seen`: each one's closest, then the best overall.
    pub(crate) fn like_favourites(
        &self,
        liked: &[TitleFacts],
        series: bool,
        seen: &HashSet<String>,
        limit: usize,
    ) -> Vec<String> {
        let each = self.closest(liked, series, seen);
        // Per title how alike it is to the closest and the second closest.
        let mut best: HashMap<usize, (f32, f32)> = HashMap::new();
        for (score, title) in each.iter().flatten() {
            let e = best.entry(*title).or_default();
            *e = (e.0.max(*score), e.0.min(*score).max(e.1));
        }
        let mut overall: Vec<(f32, usize)> = best
            .into_iter()
            .map(|(title, (first, second))| (first + 0.2 * second, title))
            .collect();
        overall.sort_unstable_by(best_first);
        let mut picked = HashSet::new();
        (0..EACH)
            .flat_map(|i| each.iter().filter_map(move |own| own.get(i)))
            .chain(&overall)
            .filter(|(_, title)| picked.insert(*title))
            .take(limit)
            .filter_map(|(_, title)| self.imdb_id(*title))
            .collect()
    }
}

/// Weight of a theme no title here has twice.
const UNKNOWN_THEME: f32 = 0.6;
/// Titles considered for each favourite.
const CLOSEST: usize = 200;
/// Titles every favourite brings of its own.
const EACH: usize = 2;

/// A title that shares facts with another.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Alike {
    pub tmdb_id: u64,
    /// Its place here.
    title: usize,
}

/// What there is to compare of a title the viewer likes.
struct Liked {
    /// Numbers of its themes, sorted, and what they weigh together.
    themes: Vec<u16>,
    mass: f32,
    franchises: Vec<u16>,
}

fn best_first(a: &(f32, usize), b: &(f32, usize)) -> std::cmp::Ordering {
    b.0.total_cmp(&a.0).then(a.1.cmp(&b.1))
}

/// (kind, value) of packed facts.
fn pairs(facts: &[u8]) -> impl Iterator<Item = (u16, u16)> + '_ {
    facts
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .map(|f| (f >> 14, f & 0x3fff))
}

impl Themes {
    /// How telling a theme is among films (or `series`), 0 to 1.
    fn weight(&self, theme: u16, series: bool) -> f32 {
        self.rarity[usize::from(theme)][usize::from(series)]
    }

    /// Puts the themes of packed facts into `out`, each once.
    fn of(&self, facts: &[u8], out: &mut Vec<u16>) {
        out.clear();
        let own = pairs(facts).filter(|(kind, _)| *kind != FRANCHISE);
        out.extend(own.filter_map(|(_, v)| self.of_value.get(usize::from(v)).copied()));
        out.sort_unstable();
        out.dedup();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use std::fmt::Write as _;

    /// Fewest Wikipedia editions with an article about a title in the bundle.
    const FEWEST_EDITIONS: u32 = 10;
    const MOST_FACTS: usize = 63;
    const MOST_EDITIONS: u32 = 511;
    const SUBJECT: u16 = 1;

    /// One title on its way into the bundle.
    #[derive(Default)]
    struct Entry {
        editions: u32,
        series: bool,
        /// TMDB's numbers for it as a film and as a series.
        tmdb: [u32; 2],
        /// (kind, Wikidata number).
        facts: BTreeSet<(u16, u32)>,
    }

    /// Writes the layout [`Bundle::read`] reads. Facts only one title has are
    /// left out: they connect it with nothing.
    fn pack(titles: &BTreeMap<u32, Entry>, names: &HashMap<u32, String>) -> Vec<u8> {
        let mut uses: BTreeMap<u32, u32> = BTreeMap::new();
        for (_, qid) in titles.values().flat_map(|t| &t.facts) {
            *uses.entry(*qid).or_default() += 1;
        }
        uses.retain(|_, n| *n > 1);
        let values: HashMap<u32, u16> = uses.keys().copied().zip(0..).collect();
        assert!(values.len() < 1 << 14);
        let (mut ids, mut tmdb) = (Vec::new(), Vec::new());
        let (mut heads, mut facts) = (Vec::new(), Vec::new());
        for (id, t) in titles {
            let own: Vec<u16> = t
                .facts
                .iter()
                .filter_map(|(kind, qid)| Some(kind << 14 | values.get(qid)?))
                .take(MOST_FACTS)
                .collect();
            let head = u16::from(t.series) << 15
                | u16::try_from(own.len()).unwrap() << 9
                | u16::try_from(t.editions.min(MOST_EDITIONS)).unwrap();
            ids.extend(id.to_le_bytes());
            tmdb.extend(t.tmdb[usize::from(t.series)].to_le_bytes());
            heads.extend(head.to_le_bytes());
            facts.extend(own.iter().flat_map(|f| f.to_le_bytes()));
        }
        let mut out = MAGIC.to_vec();
        for n in [uses.len(), titles.len(), facts.len() / 2] {
            out.extend(u32::try_from(n).unwrap().to_le_bytes());
        }
        out.extend(uses.keys().flat_map(|q| q.to_le_bytes()));
        for qid in uses.keys() {
            let name = names.get(qid).map_or("", String::as_str);
            let end = (0..=name.len().min(255))
                .rev()
                .find(|i| name.is_char_boundary(*i))
                .unwrap();
            out.push(u8::try_from(end).unwrap());
            out.extend(&name.as_bytes()[..end]);
        }
        out.extend(ids);
        out.extend(tmdb);
        out.extend(heads);
        out.extend(facts);
        out
    }

    /// Item types of films and of series, wider than those of the theme lists.
    const FILMS: &[&str] = &[
        "Q11424",
        "Q24869",
        "Q202866",
        "Q29168811",
        "Q506240",
        "Q20650540",
        "Q24862",
        "Q17517379",
        "Q226730",
    ];
    const SERIES: &[&str] = &[
        "Q5398426",
        "Q1259759",
        "Q581714",
        "Q526877",
        "Q117467246",
        "Q63952888",
    ];

    /// Reads "imdb id, editions, kind, value" rows; `t` is the type of an item.
    fn collect(csv: &str, titles: &mut BTreeMap<u32, (Entry, bool)>) {
        for row in csv.lines().skip(1) {
            let cells: Vec<&str> = row.split(',').collect();
            let [imdb, editions, kind, value] = cells[..] else {
                continue;
            };
            let value = value.rsplit('/').next().unwrap_or(value);
            let (Some(id), Ok(editions)) = (number(imdb), editions.parse()) else {
                continue;
            };
            let (entry, known) = titles.entry(id).or_default();
            entry.editions = entry.editions.max(editions);
            let kind = match kind {
                "t" => {
                    let (film, series) = (FILMS.contains(&value), SERIES.contains(&value));
                    *known |= film || series;
                    entry.series |= series;
                    continue;
                }
                "m" | "v" => {
                    let known = &mut entry.tmdb[usize::from(kind == "v")];
                    if let Ok(id) = value.parse::<u32>()
                        && (*known == 0 || id < *known)
                    {
                        *known = id;
                    }
                    continue;
                }
                "g" => GENRE,
                "s" => SUBJECT,
                _ => FRANCHISE,
            };
            if let Some(qid) = value.strip_prefix('Q').and_then(|q| q.parse().ok()) {
                entry.facts.insert((kind, qid));
            }
        }
    }

    /// A small bundle: two space films, a space series, a film about cooking.
    fn sample() -> Bundle {
        let title = |editions, series, facts: &[(u16, u32)]| Entry {
            editions,
            series,
            tmdb: [editions * 10, editions * 100],
            facts: facts.iter().copied().collect(),
        };
        let titles = BTreeMap::from([
            (5, title(12, false, &[(GENRE, 100), (SUBJECT, 7)])),
            (900, title(600, false, &[(GENRE, 100), (FRANCHISE, 8)])),
            (1_000, title(40, true, &[(SUBJECT, 100), (FRANCHISE, 8)])),
            (30_000_001, title(20, false, &[(GENRE, 9), (SUBJECT, 7)])),
        ]);
        let names = HashMap::from([(100, "space".to_owned()), (7, "cooking".to_owned())]);
        Bundle::read(pack(&titles, &names).leak()).unwrap()
    }

    #[test]
    fn facts_come_back_as_they_were_packed() {
        let bundle = sample();
        let facts = bundle.facts("tt0001000").unwrap();
        assert_eq!(facts.editions, Some(40));
        assert_eq!(facts.franchises, ["Q8"]);
        assert_eq!(facts.facets.len(), 1);
        assert_eq!(facts.facets[0].qid, "Q100");
        assert_eq!(facts.facets[0].label.as_deref(), Some("space"));
        assert!(!facts.facets[0].genre);
        assert_eq!(bundle.facts("tt0000900").unwrap().editions, Some(511));
        // Only one title has Q9, so it says nothing.
        assert_eq!(bundle.facts("tt30000001").unwrap().facets.len(), 1);
        assert!(bundle.facts("tt0000006").is_none() && bundle.facts("nm0000005").is_none());
        assert_eq!(bundle.name("Q7"), Some("cooking"));
        assert_eq!(bundle.name("Q9"), None);
    }

    #[test]
    fn titles_with_a_subject_come_best_known_first() {
        let bundle = sample();
        let with = |q: &str, series| bundle.titles_with(&[q.to_owned()], series, 5);
        assert_eq!(with("Q100", false), ["tt0000900", "tt0000005"]);
        assert_eq!(with("Q100", true), ["tt0001000"]);
        assert!(with("Q8", false).is_empty() && with("Q12345", false).is_empty());
    }

    #[test]
    fn titles_alike_come_as_tmdb_numbers_them() {
        let bundle = sample();
        let alike = |id: &str, series| -> Vec<(u64, Option<String>)> {
            let found = bundle.alike_on_tmdb(id, series);
            found
                .iter()
                .map(|a| (a.tmdb_id, bundle.imdb_id_of(a)))
                .collect()
        };
        // Both films about space or cooking, never the title itself.
        let found = alike("tt0000005", false);
        assert_eq!(found.len(), 2);
        assert!(found.contains(&(6_000, Some("tt0000900".into()))));
        assert!(found.contains(&(200, Some("tt30000001".into()))));
        // Films and series have numbers of their own.
        assert_eq!(
            alike("tt0000900", true),
            [(4_000, Some("tt0001000".into()))]
        );
        assert!(alike("tt0000006", false).is_empty());
    }

    #[test]
    fn a_damaged_bundle_is_no_bundle() {
        let whole = pack(&BTreeMap::from([(5, Entry::default())]), &HashMap::new());
        assert!(Bundle::read(whole.clone().leak()).is_some());
        for cut in 0..whole.len() {
            assert!(Bundle::read(whole[..cut].to_vec().leak()).is_none());
        }
    }

    #[test]
    fn the_shipped_bundle_is_whole() {
        let bundle = Bundle::get().unwrap();
        assert!(bundle.len() > 25_000, "{}", bundle.len());
        let mut last = 0;
        for i in 0..bundle.len() {
            let id = u32_at(bundle.titles, i).unwrap();
            assert!(id > last);
            last = id;
        }
        let on_tmdb = (0..bundle.len()).filter(|i| u32_at(bundle.tmdb, *i) > Some(0));
        assert!(on_tmdb.count() > bundle.len() / 10 * 9);
        // Jaws (1975): a horror film about a shark.
        let jaws = bundle.facts("tt0073195").unwrap();
        assert!(jaws.editions.unwrap() > 50 && jaws.facets.len() > 2);
    }

    /// Renews `data/title_facts.bin` from Wikidata: about 100 requests in ten
    /// minutes. With `PHOENIX_FACTS_DIR` answers are kept there and reused, so
    /// a broken run can go on.
    #[tokio::test]
    #[ignore = "live: asks Wikidata for a new bundle"]
    async fn renew_the_bundled_facts() {
        use std::time::Duration;
        let kept = std::env::var_os("PHOENIX_FACTS_DIR").map(std::path::PathBuf::from);
        let http = reqwest::Client::builder()
            .user_agent(crate::wikidata::USER_AGENT)
            .timeout(Duration::from_secs(70))
            .build()
            .unwrap();
        let ask = async |file: String, query: String| -> String {
            let path = kept.as_ref().map(|d| d.join(file));
            if let Some(text) = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()) {
                return text;
            }
            for attempt in 1..=4_u64 {
                tokio::time::sleep(Duration::from_millis(1500 * attempt * attempt)).await;
                let sent = http
                    .post("https://query.wikidata.org/sparql")
                    .header(reqwest::header::ACCEPT, "text/csv")
                    .form(&[("query", &query)])
                    .send()
                    .await;
                if let Ok(answer) = sent.and_then(reqwest::Response::error_for_status)
                    && let Ok(text) = answer.text().await
                    && !text.contains("TimeoutException")
                {
                    if let Some(p) = &path {
                        std::fs::write(p, &text).unwrap();
                    }
                    return text;
                }
            }
            panic!("Wikidata didn't answer: {query}");
        };

        let mut groups: Vec<Vec<u32>> = (FEWEST_EDITIONS..=60).map(|n| vec![n]).collect();
        groups.extend(
            (61..=120)
                .collect::<Vec<_>>()
                .chunks(5)
                .map(<[u32]>::to_vec),
        );
        groups.extend(
            (121..=400)
                .collect::<Vec<_>>()
                .chunks(20)
                .map(<[u32]>::to_vec),
        );
        let mut found = BTreeMap::new();
        for group in groups {
            let list = group.iter().fold(String::new(), |mut s, n| {
                let _ = write!(s, "{n} ");
                s
            });
            let query = format!(
                "SELECT ?i ?n ?p ?v WHERE {{ VALUES ?n {{ {list}}} ?x wikibase:sitelinks ?n ; \
                 wdt:P345 ?i . FILTER(STRSTARTS(?i, \"tt\")) VALUES (?q ?p) {{ (wdt:P136 \"g\") \
                 (wdt:P921 \"s\") (wdt:P8345 \"f\") (wdt:P31 \"t\") \
                 (wdt:P4947 \"m\") (wdt:P4983 \"v\") }} ?x ?q ?v }}"
            );
            collect(
                &ask(format!("{}.csv", group[group.len() - 1]), query).await,
                &mut found,
            );
        }
        let titles: BTreeMap<u32, Entry> = found
            .into_iter()
            .filter_map(|(id, (entry, known))| known.then_some((id, entry)))
            .collect();

        let qids: BTreeSet<u32> = titles
            .values()
            .flat_map(|t| &t.facts)
            .filter(|(kind, _)| *kind != FRANCHISE)
            .map(|(_, qid)| *qid)
            .collect();
        let mut names = HashMap::new();
        for (i, some) in qids.into_iter().collect::<Vec<_>>().chunks(300).enumerate() {
            let list = some.iter().fold(String::new(), |mut s, q| {
                let _ = write!(s, "wd:Q{q} ");
                s
            });
            let query = format!(
                "SELECT ?x ?l WHERE {{ VALUES ?x {{ {list}}} ?x rdfs:label ?l . \
                 FILTER(LANG(?l) = \"en\") }}"
            );
            for row in ask(format!("names{i}.csv"), query).await.lines().skip(1) {
                if let Some((qid, name)) = row.split_once(',')
                    && let Some(qid) = qid.rsplit("/Q").next().and_then(|q| q.parse().ok())
                {
                    names.insert(qid, name.trim_matches('"').replace("\"\"", "\""));
                }
            }
        }
        let packed = pack(&titles, &names);
        println!(
            "{} titles, {} names, {} bytes",
            titles.len(),
            names.len(),
            packed.len()
        );
        assert!(titles.len() > 25_000 && names.len() > 3_000);
        let to = concat!(env!("CARGO_MANIFEST_DIR"), "/data/title_facts.bin");
        std::fs::write(to, packed).unwrap();
    }

    #[test]
    #[ignore = "offline benchmark, run in release mode"]
    #[allow(clippy::print_stdout)]
    fn ranking_by_facts_cost() {
        let start = std::time::Instant::now();
        let bundle = Bundle::get().unwrap();
        println!("reading the bundle: {:?}", start.elapsed());
        for id in ["tt0034583", "tt1375666", "tt0804503", "tt7366338"] {
            let start = std::time::Instant::now();
            let series = bundle.alike_on_tmdb(id, true).len();
            let films = bundle.alike_on_tmdb(id, false).len();
            println!(
                "{id}: {films} films, {series} series, {:?}",
                start.elapsed()
            );
        }
    }

    #[test]
    fn a_large_library_never_uses_up_the_search() {
        let bundle = Bundle::get().unwrap();
        let dracula = [bundle.facts("tt0021814").unwrap()];
        // Everything the search finds first, then again and again.
        let mut seen = HashSet::new();
        for _ in 0..10 {
            let found = bundle.like_favourites(&dracula, false, &seen, 40);
            assert_eq!(found.len(), 40);
            assert!(found.iter().all(|id| !seen.contains(id)));
            seen.extend(found);
        }
        assert_eq!(seen.len(), 10 * 40);
    }
}
