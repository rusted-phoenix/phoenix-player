//! What all answers of this run say about when movies come out.
//!
//! The same movie comes from several lists and its details, often with its day
//! in only one of them, and a day can be learned long after a row was put
//! together. So the evidence is kept per movie, the strongest of each kind, and
//! whoever leaves out upcoming movies asks here **when a row is read**, not only
//! when it is gathered. Nothing here makes a request.
//!
//! In this order (ADR 0068):
//! 1. An exact day in the full details, whether earlier or later than others.
//! 2. The latest exact day any list gives: films are put off far more often
//!    than brought forward.
//! 3. The latest of what status and year say.
//!
//! An answer that says less never takes back one that says more.

use crate::Title;
use phoenix_core::{Day, Movie, Release};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a list's word holds against an earlier day in a newer list.
const LIST_WORD: Duration = Duration::from_secs(24 * 3600);
/// Days longer past than this change nothing: no list calls such a movie
/// upcoming without its year giving it away as a rerun.
const RECENT_DAYS: i32 = 2 * 366;

/// How a catalog names a movie.
#[derive(Debug, Clone, Copy)]
pub(crate) enum MovieId<'a> {
    Imdb(&'a str),
    Tmdb(u64),
}

/// The strongest evidence for one movie.
#[derive(Debug, Clone, Copy, Default)]
struct Known {
    /// The exact day in its details.
    details: Option<Day>,
    /// What its details say without a day, if that is still ahead.
    vague: Option<Day>,
    /// The latest exact day of the lists, noted at.
    listed: Option<(Day, Instant)>,
    /// The latest start of a year to come that a list gives, noted at.
    year: Option<(Day, Instant)>,
}

/// Keeps the later of two days, or the newer once the old one is out of date.
fn keep_latest(slot: &mut Option<(Day, Instant)>, day: Day) {
    let now = Instant::now();
    if slot.is_none_or(|(old, at)| day >= old || now.duration_since(at) > LIST_WORD) {
        *slot = Some((day, now));
    }
}

impl Known {
    /// The exact day of a movie that says `own` about itself.
    fn day(&self, own: Release, year: Option<u16>) -> Option<Day> {
        let listed = self.listed.map(|(day, _)| day);
        let listed = listed.filter(|day| Release::fits(*day, year));
        self.details.or_else(|| own.day(year).max(listed))
    }

    /// The first day it counts as out.
    fn out_from(&self, own: Release, year: Option<u16>) -> Option<Day> {
        self.day(own, year).or_else(|| {
            let start = self.year.map(|(day, _)| day);
            let start = start.filter(|day| Release::fits(*day, year));
            own.out_from(year).max(start).max(self.vague)
        })
    }
}

#[derive(Debug, Default)]
struct Movies {
    /// By TMDB number, or by [`by_imdb`].
    known: HashMap<u64, Known>,
    /// IMDb number → TMDB number.
    tmdb: HashMap<u64, u64>,
}

/// Tells keys made of IMDb numbers from TMDB's.
const IMDB: u64 = 1 << 63;

fn by_imdb(imdb_id: &str) -> Option<u64> {
    let number: u64 = imdb_id.trim().strip_prefix("tt")?.parse().ok()?;
    Some(number | IMDB)
}

impl Movies {
    fn key(&self, id: MovieId<'_>) -> Option<u64> {
        match id {
            MovieId::Tmdb(id) => Some(id),
            MovieId::Imdb(id) => {
                let key = by_imdb(id)?;
                Some(self.tmdb.get(&key).copied().unwrap_or(key))
            }
        }
    }

    fn get(&self, id: MovieId<'_>) -> Known {
        let known = self.key(id).and_then(|key| self.known.get(&key));
        known.copied().unwrap_or_default()
    }
}

/// What one catalog's answers say about when its movies come out. Copies share
/// what they know, so a row that was put together earlier sees what was learned
/// since.
#[derive(Debug, Clone, Default)]
pub struct KnownReleases(Arc<Mutex<Movies>>);

impl KnownReleases {
    /// Takes note of what a list says about a movie of `year`.
    pub(crate) fn note_list(
        &self,
        id: MovieId<'_>,
        release: Release,
        year: Option<u16>,
        today: Day,
    ) {
        let day = release.day(year);
        let ahead = release.out_from(year);
        let ahead = ahead.filter(|day| *day > today && *day < Day::UNKNOWN);
        let recent = day.filter(|day| day.number() > today.number() - RECENT_DAYS);
        if recent.is_none() && (day.is_some() || ahead.is_none()) {
            return;
        }
        let Ok(mut movies) = self.0.lock() else {
            return;
        };
        let Some(key) = movies.key(id) else { return };
        let known = movies.known.entry(key).or_default();
        if let Some(day) = recent {
            keep_latest(&mut known.listed, day);
        } else if let Some(start) = ahead {
            keep_latest(&mut known.year, start);
        }
    }

    /// Takes note of when a movie in the user's library was last said to come
    /// out: that is still known after a restart, when nothing else is.
    pub fn note_saved(&self, imdb_id: &str, release: Release, year: Option<u16>, today: Day) {
        self.note_list(MovieId::Imdb(imdb_id), release, year, today);
    }

    /// Takes note of what a movie's full details say.
    pub(crate) fn note_details(
        &self,
        id: MovieId<'_>,
        release: Release,
        year: Option<u16>,
        today: Day,
    ) {
        let day = release.day(year);
        let vague = release.out_from(year).filter(|from| *from > today);
        let Ok(mut movies) = self.0.lock() else {
            return;
        };
        let Some(key) = movies.key(id) else { return };
        if day.is_none() && vague.is_none() && !movies.known.contains_key(&key) {
            return;
        }
        let known = movies.known.entry(key).or_default();
        known.details = day.or(known.details);
        known.vague = vague;
    }

    /// Learns which movie on TMDB `imdb_id` is; what was said about either name
    /// counts for both.
    pub(crate) fn link(&self, imdb_id: &str, tmdb_id: u64) {
        if let (Some(key), Ok(mut movies)) = (by_imdb(imdb_id), self.0.lock()) {
            movies.tmdb.insert(key, tmdb_id);
            if let Some(old) = movies.known.remove(&key) {
                let known = movies.known.entry(tmdb_id).or_default();
                known.details = known.details.or(old.details);
                known.vague = known.vague.or(old.vague);
                known.listed = known.listed.max(old.listed);
                known.year = known.year.max(old.year);
            }
        }
    }

    /// Forgets everything (another catalog).
    pub(crate) fn clear(&self) {
        if let Ok(mut movies) = self.0.lock() {
            *movies = Movies::default();
        }
    }

    fn get(&self, id: MovieId<'_>) -> Known {
        self.0.lock().map(|m| m.get(id)).unwrap_or_default()
    }

    /// The first day a movie counts as out that says `own` about itself.
    pub(crate) fn out_from(&self, id: MovieId<'_>, own: Release, year: Option<u16>) -> Option<Day> {
        self.get(id).out_from(own, year)
    }

    /// Release and year of a movie that says `own` about itself, going by
    /// everything known.
    pub(crate) fn agreed(
        &self,
        id: MovieId<'_>,
        own: Release,
        year: Option<u16>,
    ) -> (Release, Option<u16>) {
        let known = self.get(id);
        if let Some(day) = known.day(own, year) {
            let date = Some(day);
            return (Release { date, ..own }, year);
        }
        let from = known.out_from(own, year);
        if from <= own.out_from(year) {
            return (own, year);
        }
        match from {
            Some(Day::UNKNOWN) => {
                let in_the_making = true;
                let own = Release {
                    in_the_making,
                    ..own
                };
                (own, year)
            }
            Some(day) => (own, u16::try_from(day.ymd().0).ok().or(year)),
            None => (own, year),
        }
    }

    /// Gives `movie` the release everything known agrees on.
    pub(crate) fn settle(&self, movie: &mut Movie) {
        let id = MovieId::Imdb(&movie.imdb_id);
        (movie.release, movie.year) = self.agreed(id, movie.release, movie.year);
    }

    /// `title` with the release everything known agrees on, if it says
    /// something else itself. Series never wait.
    #[must_use]
    pub fn settled(&self, title: &Title) -> Option<Title> {
        let Title::Movie(movie) = title else {
            return None;
        };
        let id = MovieId::Imdb(&movie.imdb_id);
        let (release, year) = self.agreed(id, movie.release, movie.year);
        ((release, year) != (movie.release, movie.year)).then(|| {
            let movie = movie.clone();
            Title::Movie(Movie {
                release,
                year,
                ..movie
            })
        })
    }

    /// Whether `title` is a movie nobody can watch yet on `today`, by
    /// everything known.
    #[must_use]
    pub fn is_upcoming(&self, title: &Title, today: Day) -> bool {
        let Title::Movie(movie) = title else {
            return false;
        };
        self.is_ahead(movie, today)
    }

    /// [`Self::is_upcoming`] of a movie.
    #[must_use]
    pub fn is_ahead(&self, movie: &Movie, today: Day) -> bool {
        let id = MovieId::Imdb(&movie.imdb_id);
        let from = self.out_from(id, movie.release, movie.year);
        from.is_some_and(|day| day > today)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const ID: MovieId<'static> = MovieId::Imdb("tt0000002");

    fn day(text: &str) -> Day {
        Day::parse(text).unwrap()
    }

    /// What one answer says: a day, a year or a status.
    #[derive(Debug, Clone, Copy)]
    struct Says(&'static str);

    impl Says {
        fn read(self) -> (Release, Option<u16>) {
            let release = Release {
                date: Day::parse(self.0),
                in_the_making: self.0 == "in the making",
            };
            (release, self.0.get(..4).and_then(|y| y.parse().ok()))
        }
    }

    #[derive(Debug, Clone, Copy)]
    enum Answer {
        List,
        Details,
    }
    use Answer::{Details, List};
    type Answers = &'static [(Answer, &'static str)];

    fn orders<T: Copy>(all: &[T]) -> Vec<Vec<T>> {
        if all.is_empty() {
            return vec![Vec::new()];
        }
        let mut found = Vec::new();
        for (i, first) in all.iter().enumerate() {
            let rest = [&all[..i], &all[i + 1..]].concat();
            for mut order in orders(&rest) {
                order.insert(0, *first);
                found.push(order);
            }
        }
        found
    }

    /// Whatever arrives first, the strongest evidence decides.
    #[test]
    fn the_strongest_evidence_decides_in_any_order() {
        let today = day("2026-12-24");
        let next_year = Some("2027-01-01");
        // What the answers say, and from when on the movie counts as out if
        // that is still ahead.
        let cases: &[(Answers, Option<&str>)] = &[
            (&[], None),
            (&[(List, "")], None),
            (&[(List, "2026"), (Details, "2026")], None),
            (&[(List, "2027"), (List, ""), (Details, "")], next_year),
            (
                &[(List, "2027"), (List, "2026"), (Details, "2026")],
                next_year,
            ),
            (&[(List, ""), (Details, "2027")], next_year),
            // Days: the latest of the lists, unless the details have one.
            (&[(List, "2026-12-29"), (List, "2026")], Some("2026-12-29")),
            (
                &[(List, "2026-02-01"), (List, "2026-12-29"), (List, "2027")],
                Some("2026-12-29"),
            ),
            (&[(List, "2026-02-01"), (List, "2027")], None),
            (
                &[
                    (List, "2026-12-29"),
                    (List, "2027"),
                    (Details, "2026-12-01"),
                ],
                None,
            ),
            (
                &[(List, "2026-12-01"), (Details, "2027-03-05"), (List, "")],
                Some("2027-03-05"),
            ),
            (
                &[(List, "2027-03-05"), (Details, "2026"), (List, "2027")],
                Some("2027-03-05"),
            ),
            // A day says more than a status, a status more than nothing.
            (
                &[(Details, "in the making"), (List, "2027-03-05")],
                Some("2027-03-05"),
            ),
        ];
        for (answers, expected) in cases {
            for order in orders(answers) {
                let releases = KnownReleases::default();
                let copy = releases.clone();
                for (from, says) in &order {
                    let (release, year) = Says(says).read();
                    match from {
                        List => releases.note_list(ID, release, year, today),
                        Details => releases.note_details(ID, release, year, today),
                    }
                }
                // As a row sees it that was put together before all that, with
                // nothing but this year or none.
                for own in ["", "2026"] {
                    let (release, year) = Says(own).read();
                    let from = copy.out_from(ID, release, year);
                    let from = from.filter(|day| *day > today);
                    assert_eq!(from, expected.map(day), "{order:?}, own {own:?}");
                    // And what it is given says the same.
                    let (release, year) = copy.agreed(ID, release, year);
                    let agreed = release.out_from(year).filter(|day| *day > today);
                    assert_eq!(agreed, from, "{order:?}, own {own:?}");
                }
            }
        }
    }

    #[test]
    fn newer_details_replace_older_ones_both_ways() {
        let today = day("2026-12-24");
        let releases = KnownReleases::default();
        let (own, year) = Says("2026-12-18").read();
        let from = |says: &'static str| {
            let (release, year) = Says(says).read();
            releases.note_details(ID, release, year, today);
            releases.out_from(ID, own, Some(2026))
        };
        assert_eq!(from("2026-12-18"), Some(day("2026-12-18")));
        assert_eq!(from("2027-03-05"), Some(day("2027-03-05")), "put off");
        assert_eq!(from("2026-12-20"), Some(day("2026-12-20")), "forward");
        assert_eq!(from("2026"), Some(day("2026-12-20")), "nothing lost");
        assert_eq!(from(""), Some(day("2026-12-20")));
        // A status is as new as its details.
        let other = MovieId::Tmdb(7);
        for (says, waits) in [("in the making", true), ("", false)] {
            let (release, _) = Says(says).read();
            releases.note_details(other, release, None, today);
            let from = releases.out_from(other, Release::default(), Some(2026));
            assert_eq!(from == Some(Day::UNKNOWN), waits, "{says:?}");
        }
        assert_eq!(releases.out_from(other, own, year), own.date);
    }

    #[test]
    fn reruns_and_other_movies_stay_apart() {
        let today = day("2026-12-24");
        let releases = KnownReleases::default();
        for says in ["2027-01-20", "2027"] {
            let (release, _) = Says(says).read();
            let year = says.get(..4).and_then(|y| y.parse().ok());
            releases.note_list(ID, release, year, today);
        }
        // Back in cinemas: a movie of 1942 is out.
        let classic = releases.out_from(ID, Release::default(), Some(1942));
        assert_eq!(classic, Some(day("1942-01-01")));
        assert!(
            releases
                .out_from(ID, Release::default(), Some(2026))
                .is_some_and(|from| from > today)
        );
        // Another movie, also the one with the same number on TMDB.
        for other in [
            MovieId::Imdb("tt0000003"),
            MovieId::Tmdb(2),
            MovieId::Imdb("x"),
        ] {
            assert_eq!(releases.out_from(other, Release::default(), None), None);
        }
        // Once it is known which one it is on TMDB, that says the same.
        let release = Release {
            date: Some(day("2027-03-05")),
            in_the_making: false,
        };
        releases.note_list(MovieId::Tmdb(9), release, None, today);
        releases.link("tt0000003", 9);
        let third = releases.out_from(MovieId::Imdb("tt0000003"), Release::default(), None);
        assert_eq!(third, release.date);
        // Whatever was said about it before that, too.
        let fourth = MovieId::Imdb("tt0000004");
        releases.note_details(fourth, release, None, today);
        releases.link("tt0000004", 10);
        for id in [fourth, MovieId::Tmdb(10)] {
            let from = releases.out_from(id, Release::default(), None);
            assert_eq!(from, release.date);
        }
        releases.clear();
        assert_eq!(releases.out_from(ID, Release::default(), None), None);
    }

    #[test]
    fn an_old_word_of_a_list_gives_way_to_a_newer_one() {
        let Some(yesterday) = Instant::now().checked_sub(LIST_WORD + Duration::from_secs(1)) else {
            return; // Started less than a day ago.
        };
        let mut slot = Some((day("2027-03-05"), yesterday));
        keep_latest(&mut slot, day("2026-12-29"));
        assert_eq!(slot.unwrap().0, day("2026-12-29"));
        keep_latest(&mut slot, day("2026-12-26"));
        assert_eq!(slot.unwrap().0, day("2026-12-29"), "both are new");
    }
}
