//! What is kept of a title list, and searching it.

use super::matching::{Match, Query, fold};
use phoenix_core::ContentKind;
use phoenix_tmdb::images;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Changes with the file's layout; another number means loading again.
const VERSION: u32 = 1;

/// How much better one step of [`Match::Clean`] is than being well known. The
/// most famous title is about 6 above an unknown one, so a hit that starts with
/// the text comes before an unknown title that is exactly the text.
const PER_STEP: f32 = 3.0;

/// A title as the lists have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedTitle {
    /// Its IMDb id, when the list has it.
    pub imdb_id: Option<String>,
    /// Its TMDB id, in TMDB's list.
    pub tmdb_id: Option<u64>,
    /// Title.
    pub title: String,
    /// Year it came out.
    pub year: Option<u16>,
    /// Poster address.
    pub poster: Option<String>,
}

/// A title that fits a text.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundTitle {
    /// The title.
    pub title: ListedTitle,
    /// Higher is better.
    pub score: f32,
    /// Typed as it is written; otherwise only with a typo.
    pub exact: bool,
}

/// The titles that fit a text, best first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FoundTitles {
    /// Movies.
    pub movies: Vec<FoundTitle>,
    /// Series.
    pub shows: Vec<FoundTitle>,
}

impl FoundTitles {
    /// The ones of `kind`.
    #[must_use]
    pub fn of(self, kind: ContentKind) -> Vec<FoundTitle> {
        match kind {
            ContentKind::Movie => self.movies,
            ContentKind::Show => self.shows,
        }
    }
}

/// One title on disk. Short names: there are about 12,000.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Row {
    #[serde(rename = "i", default, skip_serializing_if = "Option::is_none")]
    pub imdb: Option<String>,
    #[serde(rename = "d", default, skip_serializing_if = "Option::is_none")]
    pub tmdb: Option<u64>,
    #[serde(rename = "t")]
    pub title: String,
    #[serde(rename = "y", default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,
    /// TMDB: the path on its image server. Cinemeta: the address.
    #[serde(rename = "p", default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    /// How well known it is.
    #[serde(rename = "f", default)]
    pub fame: f32,
    /// TMDB may have no IMDb id for it, and then it can't be opened. Not shown
    /// until that was asked.
    #[serde(rename = "u", default, skip_serializing_if = "std::ops::Not::not")]
    pub unsure: bool,
}

/// One request series of a list, such as the most voted movies.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Part {
    pub name: String,
    #[serde(default)]
    pub shows: bool,
    /// When it was last loaded to the end (Unix seconds).
    #[serde(default)]
    pub loaded: Option<i64>,
    #[serde(default)]
    pub rows: Vec<Row>,
    /// The load that is under way: the page it goes on with, and its rows.
    #[serde(default)]
    pub next_page: Option<u32>,
    #[serde(default)]
    pub coming: Vec<Row>,
}

impl Part {
    /// Every row, the newest first.
    pub(crate) fn all(&self) -> impl Iterator<Item = &Row> {
        self.coming.iter().chain(&self.rows)
    }
}

/// A list as it is kept on disk.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Kept {
    version: u32,
    pub parts: Vec<Part>,
}

impl Kept {
    /// `None` when `bytes` isn't a list of this version.
    pub(crate) fn parse(bytes: &[u8]) -> Option<Self> {
        let kept: Self = serde_json::from_slice(bytes).ok()?;
        (kept.version == VERSION).then_some(kept)
    }

    /// The part called `name`, added when it is new.
    pub(crate) fn part(&mut self, name: &str, shows: bool) -> &mut Part {
        self.version = VERSION;
        let at = self
            .parts
            .iter()
            .position(|p| p.name == name && p.shows == shows);
        let at = at.unwrap_or_else(|| {
            self.parts.push(Part {
                name: name.to_owned(),
                shows,
                ..Part::default()
            });
            self.parts.len() - 1
        });
        &mut self.parts[at]
    }

    pub(crate) fn into_index(self) -> Index {
        let mut index = Index::default();
        let mut seen = HashSet::new();
        for part in &self.parts {
            for row in part.all().filter(|r| !r.unsure) {
                let id = (part.shows, row.tmdb, row.imdb.as_deref());
                // One id is enough: a title is once without and once with its
                // IMDb id when two parts have it.
                let id = if row.tmdb.is_some() {
                    (id.0, id.1, None)
                } else {
                    id
                };
                let folded = fold(&row.title);
                if folded.is_empty() || !seen.insert(id) {
                    continue;
                }
                let entry = Entry {
                    folded,
                    fame: row.fame,
                    title: ListedTitle {
                        imdb_id: row.imdb.clone(),
                        tmdb_id: row.tmdb,
                        title: row.title.clone(),
                        year: row.year,
                        poster: match row.tmdb {
                            Some(_) => images::poster(row.poster.as_deref()),
                            None => row.poster.clone(),
                        },
                    },
                };
                if part.shows {
                    index.shows.push(entry);
                } else {
                    index.movies.push(entry);
                }
            }
        }
        index
    }
}

#[derive(Debug)]
struct Entry {
    folded: String,
    fame: f32,
    title: ListedTitle,
}

/// A list in memory.
#[derive(Debug, Default)]
pub(crate) struct Index {
    movies: Vec<Entry>,
    shows: Vec<Entry>,
}

impl Index {
    pub(crate) fn search(&self, text: &str, limit: usize) -> FoundTitles {
        let Some(query) = Query::new(text) else {
            return FoundTitles::default();
        };
        FoundTitles {
            movies: best(&self.movies, &query, limit),
            shows: best(&self.shows, &query, limit),
        }
    }
}

/// How well a title found on the internet fits `text`, on the scale of
/// [`FoundTitle::score`], and whether it is typed as it is written.
pub(crate) fn rate(text: &str, title: &str, fame: f32) -> (f32, bool) {
    let step = Query::new(text).map_or(0, |q| q.clean(&fold(title)));
    (f32::from(step).mul_add(PER_STEP, fame), step > 0)
}

/// The `listed` titles a search without them lacks. `found` is its answer, IMDb
/// id and title each. Guesses at a typo count only when nothing in it fits
/// `text` as typed.
pub(crate) fn missing(
    text: Option<&str>,
    found: Vec<(String, String)>,
    listed: Vec<FoundTitle>,
) -> Vec<ListedTitle> {
    let Some(text) = text else { return Vec::new() };
    let fits = listed.iter().any(|f| f.exact) || found.iter().any(|(_, t)| rate(text, t, 0.0).1);
    let there: HashSet<String> = found.into_iter().map(|(id, _)| id).collect();
    let listed = listed.into_iter().filter(|f| f.exact || !fits);
    let new = |t: &ListedTitle| t.imdb_id.as_ref().is_some_and(|id| !there.contains(id));
    listed.map(|f| f.title).filter(new).collect()
}

/// How a title fits a text, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// It is the whole title.
    Whole,
    /// The title begins with it.
    Beginning,
    /// Its words are in the title.
    Words,
    /// Only with a typo.
    Guess,
}

/// The places in `titles` that fit `text`, and how, best first; of two that fit
/// alike the earlier one. For titles from elsewhere, such as the user's library.
#[must_use]
pub fn matching_titles(text: &str, titles: &[&str]) -> Vec<(Fit, usize)> {
    let Some(query) = Query::new(text) else {
        return Vec::new();
    };
    let fit = |title: &str| match query.rate(&fold(title)) {
        Match::Clean(3..) => Some(Fit::Whole),
        Match::Clean(2) => Some(Fit::Beginning),
        Match::Clean(_) => Some(Fit::Words),
        Match::Typo => Some(Fit::Guess),
        Match::No => None,
    };
    let mut found: Vec<(Fit, usize)> = titles
        .iter()
        .enumerate()
        .filter_map(|(i, t)| Some((fit(t)?, i)))
        .collect();
    found.sort_unstable();
    found
}

/// The best `limit` entries: those typed as written, then those with a typo.
fn best(entries: &[Entry], query: &Query, limit: usize) -> Vec<FoundTitle> {
    let mut found: Vec<(bool, f32, &Entry)> = entries
        .iter()
        .filter_map(|e| match query.rate(&e.folded) {
            Match::Clean(step) => Some((true, f32::from(step).mul_add(PER_STEP, e.fame), e)),
            Match::Typo => Some((false, e.fame, e)),
            Match::No => None,
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.total_cmp(&a.1)));
    found
        .into_iter()
        .take(limit)
        .map(|(exact, score, e)| FoundTitle {
            title: e.title.clone(),
            score,
            exact,
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn row(id: u64, title: &str, fame: f32) -> Row {
        Row {
            tmdb: Some(id),
            title: title.into(),
            fame,
            ..Row::default()
        }
    }

    fn index(movies: Vec<Row>, shows: Vec<Row>) -> Index {
        let mut kept = Kept::default();
        kept.part("a", false).rows = movies;
        kept.part("a", true).rows = shows;
        kept.into_index()
    }

    fn titles(found: &[FoundTitle]) -> Vec<&str> {
        found.iter().map(|f| f.title.title.as_str()).collect()
    }

    #[test]
    fn a_better_match_comes_before_a_better_known_title() {
        let i = index(
            vec![
                row(1, "The Heat", 2.0),
                row(2, "Heat Wave", 1.0),
                row(3, "In the Heat of the Night", 4.0),
                row(4, "Head Hunters", 5.0),
                row(5, "Dune", 6.0),
            ],
            Vec::new(),
        );
        let found = i.search("heat", 10).movies;
        assert_eq!(
            titles(&found),
            [
                "The Heat",
                "Heat Wave",
                "In the Heat of the Night",
                "Head Hunters"
            ]
        );
        assert_eq!(
            found.iter().map(|f| f.exact).collect::<Vec<_>>(),
            [true, true, true, false]
        );
        assert_eq!(i.search("heat", 2).movies.len(), 2);
    }

    #[test]
    fn a_far_better_known_title_can_win_over_a_slightly_better_match() {
        let i = index(vec![row(1, "It", 0.2), row(2, "Italian Job", 5.0)], vec![]);
        assert_eq!(titles(&i.search("it", 5).movies), ["Italian Job", "It"]);
        assert_eq!(titles(&i.search("ita", 5).movies), ["Italian Job"]);
    }

    #[test]
    fn a_title_in_two_parts_shows_once_and_unsure_ones_never() {
        let mut kept = Kept::default();
        kept.part("votes", false).rows = vec![row(1, "Dune", 5.0)];
        kept.part("popular", false).coming = vec![
            Row {
                imdb: Some("tt1".into()),
                ..row(1, "Dune", 5.0)
            },
            Row {
                unsure: true,
                ..row(2, "Dune World", 1.0)
            },
        ];
        // The same number is another title among series.
        kept.part("votes", true).rows = vec![row(1, "Dune: Prophecy", 3.0)];
        let found = kept.into_index().search("dune", 9);
        assert_eq!(titles(&found.movies), ["Dune"]);
        assert_eq!(titles(&found.shows), ["Dune: Prophecy"]);
    }

    #[test]
    fn a_file_of_another_version_or_kind_is_not_read() {
        let mut kept = Kept::default();
        kept.part("votes", false).rows = vec![row(1, "Dune", 5.0)];
        let bytes = serde_json::to_vec(&kept).unwrap();
        assert_eq!(Kept::parse(&bytes).unwrap().parts.len(), 1);
        let half = &bytes[..bytes.len() / 2];
        assert!(Kept::parse(half).is_none(), "cut off");
        assert!(Kept::parse(br#"{"version":99,"parts":[]}"#).is_none());
        assert!(Kept::parse(b"").is_none());
    }

    #[test]
    fn library_titles_keep_their_order_within_a_kind_of_match() {
        let titles = ["Dark Matter", "Dune", "The Dark", "Dork", "Dark City"];
        let fits = matching_titles("dark", &titles);
        let places: Vec<usize> = fits.iter().map(|(_, i)| *i).collect();
        assert_eq!(places, [2, 0, 4, 3]);
        assert_eq!((fits[0].0, fits[3].0), (Fit::Whole, Fit::Guess));
        assert!(matching_titles("  ", &titles).is_empty());
    }

    #[test]
    fn posters_become_addresses() {
        let mut kept = Kept::default();
        kept.part("a", false).rows = vec![
            Row {
                poster: Some("/p.jpg".into()),
                ..row(1, "Sintel", 1.0)
            },
            Row {
                tmdb: None,
                imdb: Some("tt2".into()),
                poster: Some("https://img.example.test/2".into()),
                ..row(2, "Sintel Two", 0.5)
            },
        ];
        let found = kept.into_index().search("sintel", 9).movies;
        let posters: Vec<_> = found.iter().map(|f| f.title.poster.clone()).collect();
        assert_eq!(
            posters,
            [
                Some("https://image.tmdb.org/t/p/w500/p.jpg".to_owned()),
                Some("https://img.example.test/2".to_owned())
            ]
        );
    }
}
