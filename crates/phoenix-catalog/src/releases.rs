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
//! 3. The day the user's library had from an earlier run. If its details said
//!    so, or a list within the last day, it counts like a list's: the later of
//!    the two, until the details are here again or a newer list knows better.
//! 4. The latest of what status and year say.
//!
//! An answer that says less never takes back one that says more.
//!
//! This is the only place that weighs one answer against another. Whoever gets
//! a [`Verdict`] is told which news it already knows ([`Verdict::revision`]), so
//! an older one never has to be compared with a newer one by what it says.

use crate::Title;
use phoenix_core::{Day, Movie, Release, ReleaseSource};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::watch;

/// Seconds a list's word holds against an earlier day in a newer list, also
/// over a restart.
const LIST_WORD: i64 = 24 * 3600;
/// Days longer past than this change nothing: no list calls such a movie
/// upcoming without its year giving it away as a rerun.
const RECENT_DAYS: i32 = 2 * 366;

fn is_recent(day: Day, today: Day) -> bool {
    day.number() > today.number() - RECENT_DAYS
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

/// How a catalog names a movie.
#[derive(Debug, Clone, Copy)]
pub(crate) enum MovieId<'a> {
    Imdb(&'a str),
    Tmdb(u64),
}

/// Counts the news of all catalogs since the app started, so a verdict of the
/// one in use now is newer than those of the one before.
static NEWS: LazyLock<watch::Sender<u32>> = LazyLock::new(|| watch::Sender::new(0));

fn next_revision() -> u32 {
    let mut revision = 0;
    NEWS.send_modify(|news| {
        *news += 1;
        revision = *news;
    });
    revision
}

/// Changes with every piece of news about when a movie comes out; then
/// [`KnownReleases::retold`] may have something.
#[must_use]
pub fn release_news() -> watch::Receiver<u32> {
    NEWS.subscribe()
}

/// When a movie comes out, by everything known when it was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Verdict {
    /// Its day and status.
    pub release: Release,
    /// Its year; a later one than its own if that is what is known.
    pub year: Option<u16>,
    /// The higher, the newer: it goes up with every piece of news about this
    /// movie. Never 0.
    pub revision: u32,
    /// Who gave its day.
    pub from: ReleaseSource,
}

/// The strongest evidence for one movie.
#[derive(Debug, Clone, Copy, Default)]
struct Known {
    /// The exact day in its details.
    details: Option<Day>,
    /// What its details say without a day, if that is still ahead.
    vague: Option<Day>,
    /// The latest exact day of the lists, noted at (Unix seconds).
    listed: Option<(Day, i64)>,
    /// The latest start of a year to come that a list gives, noted at.
    year: Option<(Day, i64)>,
    /// What the user's library had.
    saved: Saved,
    /// [`Verdict::revision`] of the last change.
    revision: u32,
}

/// What a movie was saved with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Saved {
    /// Its exact day.
    day: Option<Day>,
    /// Who gave that; a list only as long as its word holds.
    from: ReleaseSource,
    /// Without one, the start of its year if that was still ahead.
    year: Option<Day>,
}

/// Keeps the later of two days, or the newer once the old one is out of date.
fn keep_latest(slot: &mut Option<(Day, i64)>, day: Day, now: i64) {
    if slot.is_none_or(|(old, at)| day >= old || now - at > LIST_WORD) {
        *slot = Some((day, now));
    }
}

/// `from` as it counts `now`: a list's word is good for [`LIST_WORD`].
fn still_said(from: ReleaseSource, now: i64) -> ReleaseSource {
    match from {
        ReleaseSource::List(at) if now - at > LIST_WORD => ReleaseSource::Unknown,
        // The clock was put back: don't wait for that time to come again.
        ReleaseSource::List(at) => ReleaseSource::List(at.min(now)),
        from => from,
    }
}

impl Known {
    /// The exact day of a movie that says `own` about itself. What it says was
    /// noted when it came, so this may know better by now.
    fn day(&self, own: Release, year: Option<u16>) -> Option<Day> {
        let fits = |day: &Day| Release::fits(*day, year);
        let listed = self.listed.map(|(day, _)| day).filter(fits);
        let saved = self.saved.day.filter(fits);
        let listed = listed.max(saved.filter(|_| self.saved.from != ReleaseSource::Unknown));
        self.details.or(listed).or(own.day(year)).or(saved)
    }

    /// Release and year of a movie that says `own` about itself.
    fn agreed(&self, own: Release, year: Option<u16>) -> (Release, Option<u16>) {
        if let Some(day) = self.day(own, year) {
            let date = Some(day);
            return (Release { date, ..own }, year);
        }
        let from = self.out_from(own, year);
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

    fn verdict(&self, own: Release, year: Option<u16>) -> Verdict {
        let (release, later) = self.agreed(own, year);
        Verdict {
            release,
            year: later,
            revision: self.revision,
            from: release.date.map(|day| self.source(day)).unwrap_or_default(),
        }
    }

    /// Who gave the day this goes by.
    fn source(&self, day: Day) -> ReleaseSource {
        if self.details.is_some() {
            return ReleaseSource::Details;
        }
        let listed = self.listed.filter(|(listed, _)| *listed == day);
        let listed = listed.map(|(_, at)| ReleaseSource::List(at));
        let saved = (self.saved.day == Some(day)).then_some(self.saved.from);
        listed.max(saved).unwrap_or_default()
    }

    /// Everything that can change a verdict.
    fn evidence(&self) -> ([Option<Day>; 4], Saved) {
        let day = |slot: Option<(Day, i64)>| slot.map(|(day, _)| day);
        let (listed, year) = (day(self.listed), day(self.year));
        let mut saved = self.saved;
        // Said once more is no news.
        if let ReleaseSource::List(at) = &mut saved.from {
            *at = 0;
        }
        ([self.details, self.vague, listed, year], saved)
    }

    /// The first day it counts as out.
    fn out_from(&self, own: Release, year: Option<u16>) -> Option<Day> {
        self.day(own, year).or_else(|| {
            let start = self.year.map(|(day, _)| day).max(self.saved.year);
            let start = start.filter(|day| Release::fits(*day, year));
            own.out_from(year).max(start).max(self.vague)
        })
    }
}

/// What someone was told about a movie that says `own` about itself.
#[derive(Debug, Clone, Copy)]
struct Told {
    own: (Release, Option<u16>),
    verdict: Verdict,
}

#[derive(Debug)]
struct Movies {
    /// By TMDB number, or by [`by_imdb`].
    known: HashMap<u64, Known>,
    /// IMDb number → TMDB number.
    tmdb: HashMap<u64, u64>,
    /// The revision of a movie nothing was heard about.
    since: u32,
    /// The revision of the latest news about any movie.
    latest: u32,
    /// Who was told what, by IMDb number (as in [`by_imdb`]).
    told: HashMap<u64, Told>,
}

impl Default for Movies {
    fn default() -> Self {
        let since = next_revision();
        Self {
            known: HashMap::new(),
            tmdb: HashMap::new(),
            since,
            latest: since,
            told: HashMap::new(),
        }
    }
}

/// Tells keys made of IMDb numbers from TMDB's.
const IMDB: u64 = 1 << 63;

fn by_imdb(imdb_id: &str) -> Option<u64> {
    let number: u64 = imdb_id.trim().strip_prefix("tt")?.parse().ok()?;
    Some(number | IMDB)
}

fn imdb_id_of(number: u64) -> String {
    format!("tt{:07}", number & !IMDB)
}

impl Movies {
    fn key(&self, id: MovieId<'_>) -> Option<u64> {
        match id {
            MovieId::Tmdb(id) => Some(id),
            MovieId::Imdb(id) => by_imdb(id).map(|number| self.linked(number)),
        }
    }

    /// The key of the movie with this IMDb number (as in [`by_imdb`]).
    fn linked(&self, number: u64) -> u64 {
        self.tmdb.get(&number).copied().unwrap_or(number)
    }

    fn get(&self, id: MovieId<'_>) -> Known {
        self.by_key(self.key(id))
    }

    fn by_key(&self, key: Option<u64>) -> Known {
        let known = key.and_then(|key| self.known.get(&key));
        known.copied().unwrap_or(Known {
            revision: self.since,
            ..Known::default()
        })
    }

    /// Lets `learn` change what is known about the movie `key`; only what makes
    /// a difference counts as news.
    fn update(&mut self, key: u64, learn: impl FnOnce(&mut Known)) {
        let known = self.known.entry(key).or_insert(Known {
            revision: self.since,
            ..Known::default()
        });
        let before = known.evidence();
        learn(known);
        if known.evidence() != before {
            known.revision = next_revision();
            self.latest = known.revision;
        }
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
        self.note_list_at(id, release, year, today, now_unix());
    }

    fn note_list_at(
        &self,
        id: MovieId<'_>,
        release: Release,
        year: Option<u16>,
        today: Day,
        now: i64,
    ) {
        let day = release.day(year);
        let ahead = release.out_from(year);
        let ahead = ahead.filter(|day| *day > today && *day < Day::UNKNOWN);
        if day.is_none() && ahead.is_none() {
            return;
        }
        let Ok(mut movies) = self.0.lock() else {
            return;
        };
        let Some(key) = movies.key(id) else { return };
        // A day long past only matters where something else was said.
        let recent = day.is_none_or(|day| is_recent(day, today));
        if !recent && !movies.known.contains_key(&key) {
            return;
        }
        movies.update(key, |known| {
            if let Some(day) = day {
                keep_latest(&mut known.listed, day, now);
                known.saved.from = still_said(known.saved.from, now);
            } else if let Some(start) = ahead {
                keep_latest(&mut known.year, start, now);
            }
        });
    }

    /// Takes note of when a movie in the user's library was last said to come
    /// out, and by whom ([`Verdict::from`]): that is still known after a
    /// restart, when nothing else is.
    pub fn note_saved(
        &self,
        imdb_id: &str,
        (release, year): (Release, Option<u16>),
        from: ReleaseSource,
        today: Day,
    ) {
        self.note_saved_at(imdb_id, (release, year), from, today, now_unix());
    }

    fn note_saved_at(
        &self,
        imdb_id: &str,
        (release, year): (Release, Option<u16>),
        from: ReleaseSource,
        today: Day,
        now: i64,
    ) {
        let day = release.day(year);
        let ahead = release.out_from(year);
        let ahead = ahead.filter(|start| *start > today && *start < Day::UNKNOWN);
        let day = day.filter(|day| is_recent(*day, today));
        let saved = Saved {
            day,
            from: day.map(|_| still_said(from, now)).unwrap_or_default(),
            year: ahead.filter(|_| release.day(year).is_none()),
        };
        if saved == Saved::default() {
            return;
        }
        if let Ok(mut movies) = self.0.lock()
            && let Some(key) = movies.key(MovieId::Imdb(imdb_id))
        {
            movies.update(key, |known| known.saved = saved);
        }
    }

    /// Takes over what the library said to `stremio`, the record that names all
    /// movies by their IMDb id: it doesn't depend on the catalog in use.
    pub(crate) fn take_saved(&self, stremio: &Self) {
        let saved: Vec<(u64, Saved)> = stremio.0.lock().map_or_else(
            |_| Vec::new(),
            |movies| movies.known.iter().map(|(k, v)| (*k, v.saved)).collect(),
        );
        if let Ok(mut movies) = self.0.lock() {
            for (key, saved) in saved {
                if saved != Saved::default() {
                    movies.update(key, |known| known.saved = saved);
                }
            }
        }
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
        movies.update(key, |known| {
            known.details = day.or(known.details);
            known.vague = vague;
        });
    }

    /// Learns which movie on TMDB `imdb_id` is; what was said about either name
    /// counts for both.
    pub(crate) fn link(&self, imdb_id: &str, tmdb_id: u64) {
        if let (Some(key), Ok(mut movies)) = (by_imdb(imdb_id), self.0.lock()) {
            movies.tmdb.insert(key, tmdb_id);
            if let Some(old) = movies.known.remove(&key) {
                movies.update(tmdb_id, |known| {
                    known.details = known.details.or(old.details);
                    known.vague = known.vague.or(old.vague);
                    known.listed = known.listed.max(old.listed);
                    known.year = known.year.max(old.year);
                    if known.saved == Saved::default() {
                        known.saved = old.saved;
                    }
                });
                // Newer than any answer under either name.
                let revision = next_revision();
                movies.latest = revision;
                if let Some(known) = movies.known.get_mut(&tmdb_id) {
                    known.revision = revision;
                }
            }
        }
    }

    /// Forgets everything but what the library said (another catalog).
    pub(crate) fn clear(&self) {
        let old = Self::default();
        if let (Ok(mut movies), Ok(mut old)) = (self.0.lock(), old.0.lock()) {
            std::mem::swap(&mut *movies, &mut *old);
        }
        self.take_saved(&old);
    }

    fn get(&self, id: MovieId<'_>) -> Known {
        self.0.lock().map(|m| m.get(id)).unwrap_or_default()
    }

    /// A number that changes with every piece of news about any movie: a row
    /// with some left out can be put together again when it does.
    #[must_use]
    pub fn news(&self) -> u32 {
        self.0
            .lock()
            .map(|movies| movies.latest)
            .unwrap_or_default()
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
        self.get(id).agreed(own, year)
    }

    /// What everything known says about a movie that says `own` about itself.
    #[must_use]
    pub fn verdict(&self, imdb_id: &str, own: Release, year: Option<u16>) -> Verdict {
        self.get(MovieId::Imdb(imdb_id)).verdict(own, year)
    }

    /// The same for someone who keeps it: [`Self::retold`] has it again once it
    /// is no longer true.
    #[must_use]
    pub fn tell(&self, imdb_id: &str, own: Release, year: Option<u16>) -> Verdict {
        let Ok(mut movies) = self.0.lock() else {
            return self.verdict(imdb_id, own, year);
        };
        let verdict = movies.get(MovieId::Imdb(imdb_id)).verdict(own, year);
        if let Some(number) = by_imdb(imdb_id).filter(|n| imdb_id_of(*n) == imdb_id) {
            let own = (own, year);
            movies.told.insert(number, Told { own, verdict });
        }
        verdict
    }

    /// The movies [told about](Self::tell) that come out at another time by what
    /// is known now, each once per change.
    #[must_use]
    pub fn retold(&self) -> Vec<(String, Verdict)> {
        let Ok(mut movies) = self.0.lock() else {
            return Vec::new();
        };
        let mut told = std::mem::take(&mut movies.told);
        let mut news = Vec::new();
        for (number, told) in &mut told {
            let known = movies.by_key(Some(movies.linked(*number)));
            if known.revision == told.verdict.revision {
                continue;
            }
            let (own, year) = told.own;
            let before = std::mem::replace(&mut told.verdict, known.verdict(own, year));
            let now = told.verdict;
            if (before.release, before.year) != (now.release, now.year) {
                news.push((imdb_id_of(*number), now));
            }
        }
        movies.told = told;
        news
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
        let now = now_unix();
        let mut slot = Some((day("2027-03-05"), now));
        keep_latest(&mut slot, day("2026-12-26"), now);
        assert_eq!(slot.unwrap().0, day("2027-03-05"), "both are new");
        let tomorrow = now + LIST_WORD + 1;
        keep_latest(&mut slot, day("2026-12-29"), tomorrow);
        assert_eq!(slot.unwrap().0, day("2026-12-29"));
        keep_latest(&mut slot, day("2026-12-26"), tomorrow);
        assert_eq!(slot.unwrap().0, day("2026-12-29"), "both are new");
    }

    /// One thing heard about a movie, and whether that was a day later than the
    /// one before.
    #[derive(Debug, Clone, Copy)]
    enum Heard {
        List(&'static str),
        NextDay(&'static str),
        Details(&'static str),
        Library(&'static str),
        /// The library, which had it from the movie's own page.
        SavedPage(&'static str),
        /// The library, which had it from a list just before the restart.
        SavedList(&'static str),
    }

    /// What is heard one after another, and when the movie comes out by that:
    /// a day, or "2027" for its first day without the day being known.
    const NEWS: &[(&str, &[Heard], &str)] = {
        use Heard::{Details, Library, List, NextDay, SavedList, SavedPage};
        &[
            (
                "a page without a day takes the list's, and the next list's after that",
                &[List("2026-12-01"), Details(""), List("2027-03-05")],
                "2027-03-05",
            ),
            (
                "brought forward: a day later the lists are believed",
                &[List("2027-03-05"), Details(""), NextDay("2026-12-18")],
                "2026-12-18",
            ),
            (
                "two lists of one day: the later counts",
                &[List("2027-03-05"), List("2026-12-18")],
                "2027-03-05",
            ),
            (
                "a day this year puts right that it was next year",
                &[List("2027"), Details(""), List("2026-12-18")],
                "2026-12-18",
            ),
            (
                "a year takes back no day",
                &[List("2026-12-18"), List("2027"), Details("2027")],
                "2026-12-18",
            ),
            (
                "January 1 can be a real day",
                &[List("2027"), List("2027-01-01")],
                "2027-01-01",
            ),
            ("or just a year", &[List("2026"), List("2027")], "2027"),
            (
                "no list changes the day of the details",
                &[
                    List("2026-12-01"),
                    Details("2026-12-20"),
                    List("2027-03-05"),
                ],
                "2026-12-20",
            ),
            (
                "details put it off",
                &[Details("2026-12-18"), Details("2027-03-05"), Details("")],
                "2027-03-05",
            ),
            (
                "details bring it forward",
                &[
                    Details("2027-03-05"),
                    List("2027-03-05"),
                    Details("2026-12-18"),
                ],
                "2026-12-18",
            ),
            (
                "a status takes back no day",
                &[List("2027-03-05"), Details("in the making"), List("2026")],
                "2027-03-05",
            ),
            (
                "a day ends the waiting for some day",
                &[
                    Details("in the making"),
                    List("2027-03-05"),
                    NextDay("2026-12-11"),
                ],
                "2026-12-11",
            ),
            (
                "no longer in the making",
                &[Details("in the making"), Details("2026")],
                "2026",
            ),
            (
                "the library's day holds until someone knows better",
                &[Library("2027-03-05"), List("2026"), Details("")],
                "2027-03-05",
            ),
            (
                "and gives way to an earlier one",
                &[Library("2027-03-05"), Details(""), List("2026-12-18")],
                "2026-12-18",
            ),
            (
                "or a later one",
                &[
                    Library("2026-12-18"),
                    Details("2027-03-05"),
                    List("2026-12-18"),
                ],
                "2027-03-05",
            ),
            (
                "unless it was the page's: no old list brings that forward",
                &[SavedPage("2027-03-05"), List("2026-12-18")],
                "2027-03-05",
            ),
            (
                "but the page itself does",
                &[
                    SavedPage("2027-03-05"),
                    List("2026-12-18"),
                    Details("2026-12-18"),
                ],
                "2026-12-18",
            ),
            (
                "and a list still puts it off",
                &[SavedPage("2026-12-18"), Details(""), List("2027-03-05")],
                "2027-03-05",
            ),
            (
                "or a list's from today: the lists hold to that over a restart",
                &[SavedList("2027-03-05"), List("2026-12-18"), Details("")],
                "2027-03-05",
            ),
            (
                "for a day",
                &[
                    SavedList("2027-03-05"),
                    List("2026-12-18"),
                    NextDay("2026-12-18"),
                ],
                "2026-12-18",
            ),
            (
                "or until the page says so",
                &[
                    SavedList("2027-03-05"),
                    List("2026-12-18"),
                    Details("2026-12-18"),
                ],
                "2026-12-18",
            ),
            (
                "and a later list puts it off once more",
                &[SavedList("2027-03-05"), List("2027-06-04")],
                "2027-06-04",
            ),
            (
                "a year in the library says less than any day",
                &[Library("2027"), List("2026-12-18")],
                "2026-12-18",
            ),
            (
                "long out after all",
                &[List("2027"), Details("2026-02-06"), List("2027")],
                "2026-02-06",
            ),
        ]
    };

    /// The answers for every step of `heard`, each for what that step itself
    /// says about the movie, as whoever asked then is given it.
    fn answers(heard: &[Heard]) -> Vec<Verdict> {
        let today = day("2026-12-24");
        let mut now = now_unix();
        let releases = KnownReleases::default();
        let MovieId::Imdb(id) = ID else {
            unreachable!()
        };
        let mut given = Vec::new();
        for heard in heard {
            let (Heard::List(says)
            | Heard::NextDay(says)
            | Heard::Details(says)
            | Heard::Library(says)
            | Heard::SavedPage(says)
            | Heard::SavedList(says)) = *heard;
            let (release, year) = Says(says).read();
            let saved = |from| releases.note_saved_at(id, (release, year), from, today, now);
            match heard {
                Heard::List(_) => releases.note_list_at(ID, release, year, today, now),
                Heard::NextDay(_) => {
                    now += LIST_WORD + 1;
                    releases.note_list_at(ID, release, year, today, now);
                }
                Heard::Details(_) => releases.note_details(ID, release, year, today),
                Heard::Library(_) => saved(ReleaseSource::Unknown),
                Heard::SavedPage(_) => saved(ReleaseSource::Details),
                Heard::SavedList(_) => saved(ReleaseSource::List(now)),
            }
            given.push(releases.verdict(id, release, year));
        }
        given
    }

    #[test]
    fn a_newer_answer_has_the_higher_number() {
        for (case, heard, expected) in NEWS {
            let given = answers(heard);
            let last = given.last().unwrap();
            let expected = Says(expected).read();
            assert_eq!(last.release.date, expected.0.date, "{case}");
            assert_eq!(
                last.release.out_from(last.year),
                expected.0.out_from(expected.1),
                "{case}"
            );
            assert!(given[0].revision > 0, "{case}");
            for two in given.windows(2) {
                assert!(two[0].revision <= two[1].revision, "{case}");
                // The same number: the same answer.
                let from = |v: &Verdict| {
                    v.release
                        .out_from(v.year)
                        .filter(|d| *d > day("2026-12-24"))
                };
                if two[0].revision == two[1].revision {
                    assert_eq!(from(&two[0]), from(&two[1]), "{case}");
                }
            }
        }
    }

    #[test]
    fn only_news_change_the_number() {
        let today = day("2026-12-24");
        let releases = KnownReleases::default();
        let revision = || {
            let own = Release::default();
            releases.verdict("tt0000002", own, Some(2026)).revision
        };
        let (told, year) = Says("2027-03-05").read();
        let mut last = revision();
        let mut changed = |expected: bool, what: &str| {
            let now = revision();
            assert_eq!(now > last, expected, "{what}");
            assert!(now >= last, "{what}");
            last = now;
        };
        changed(false, "nothing was said");
        releases.note_list(ID, told, year, today);
        changed(true, "a day");
        releases.note_list(ID, told, year, today);
        releases.note_list(ID, Release::default(), Some(2026), today);
        releases.note_list(MovieId::Imdb("tt0000003"), told, year, today);
        changed(false, "the same, nothing, and another movie");
        releases.note_details(ID, told, year, today);
        changed(true, "the details agree: from now on no list changes it");
        releases.link("tt0000002", 7);
        changed(true, "whatever was said about either name");
        releases.link("tt0000002", 7);
        changed(false, "known already");
        // Another catalog: its answers are newer than any of the last one, and
        // the library is still the same.
        releases.note_saved("tt0000002", (told, year), ReleaseSource::Unknown, today);
        let other = KnownReleases::default();
        other.take_saved(&releases);
        releases.clear();
        changed(true, "another catalog");
        let own = Release::default();
        let kept = releases.verdict("tt0000002", own, Some(2026));
        assert_eq!(kept.release.date, None, "it went by TMDB's number");
        for record in [&releases, &other] {
            record.note_saved("tt0000002", (told, year), ReleaseSource::Unknown, today);
            let known = record.verdict("tt0000002", own, Some(2026));
            assert_eq!(known.release.date, told.date);
        }
        other.clear();
        let known = other.verdict("tt0000002", own, Some(2026));
        assert_eq!(known.release.date, told.date, "the library keeps its day");
    }

    /// What is saved says who said so and when, and is read like that.
    #[test]
    fn a_saved_day_counts_as_long_as_whoever_gave_it() {
        let today = day("2026-12-24");
        let ((later, next), (earlier, this)) =
            (Says("2027-03-05").read(), Says("2026-12-18").read());
        let own = Release::default();
        let now = now_unix();
        let from = |r: &KnownReleases| r.verdict("tt0000002", own, Some(2026)).from;

        let releases = KnownReleases::default();
        assert_eq!(from(&releases), ReleaseSource::Unknown);
        releases.note_list_at(ID, later, next, today, now - 100);
        assert_eq!(from(&releases), ReleaseSource::List(now - 100));
        releases.note_list_at(ID, later, next, today, now);
        assert_eq!(from(&releases), ReleaseSource::List(now), "said again");
        releases.note_details(ID, Release::default(), Some(2026), today);
        assert_eq!(from(&releases), ReleaseSource::List(now), "borrowed");

        // After a restart. The time of the first word counts, however often the
        // library is read again.
        let after = |hours: i64| now + hours * 3600;
        let releases = KnownReleases::default();
        let save = |hours| {
            let said = ReleaseSource::List(now);
            releases.note_saved_at("tt0000002", (later, next), said, today, after(hours));
        };
        for (hours, expected) in [
            (1, later),
            (20, later),
            (23, later),
            (25, earlier),
            (30, earlier),
        ] {
            save(hours);
            releases.note_list_at(ID, earlier, this, today, after(hours));
            let known = releases.verdict("tt0000002", own, Some(2026));
            assert_eq!(known.release.date, expected.date, "{hours} hours later");
            save(hours);
            let known = releases.verdict("tt0000002", own, Some(2026));
            assert_eq!(known.release.date, expected.date, "read again, {hours}");
            assert!(matches!(known.from, ReleaseSource::List(_)));
        }
        // The library read again after a list said the same: no news.
        let releases = KnownReleases::default();
        let revision = |at| {
            let said = ReleaseSource::List(at);
            releases.note_saved_at("tt0000002", (later, next), said, today, now);
            releases.verdict("tt0000002", own, Some(2026)).revision
        };
        assert_eq!(revision(now - 100), revision(now));
        // Said tomorrow, by a clock that was put back since.
        let releases = KnownReleases::default();
        let said = ReleaseSource::List(after(1000));
        releases.note_saved_at("tt0000002", (later, next), said, today, now);
        assert_eq!(from(&releases), ReleaseSource::List(now));
    }

    #[test]
    fn whoever_was_told_hears_when_it_is_no_longer_true() {
        let today = day("2026-12-24");
        let releases = KnownReleases::default();
        let nothing = Release::default();
        let ids = |news: &[(String, Verdict)]| -> Vec<String> {
            news.iter().map(|(id, _)| id.clone()).collect()
        };
        let mut heard = release_news();
        for id in ["tt0000002", "tt10000003", "tt0000004"] {
            let first = releases.tell(id, nothing, Some(2026));
            assert!(!first.release.is_upcoming(first.year, today));
        }
        // An old film, and an id that no catalog writes like that.
        let _ = releases.tell("tt0000005", nothing, Some(1942));
        let _ = releases.tell("tt6", nothing, Some(2026));
        assert!(releases.retold().is_empty());

        let (later, year) = Says("2027-03-05").read();
        for id in ["tt0000002", "tt0000005", "tt6", "tt0000007"] {
            releases.note_list(MovieId::Imdb(id), later, year, today);
        }
        assert!(heard.has_changed().unwrap());
        heard.mark_unchanged();
        let news = releases.retold();
        // Not the old one: that is a rerun. Nor the one nobody was told about.
        assert_eq!(ids(&news), ["tt0000002"]);
        assert_eq!(news[0].1.release.date, later.date);
        assert_eq!(
            news[0].1,
            releases.verdict("tt0000002", nothing, Some(2026))
        );
        assert!(matches!(news[0].1.from, ReleaseSource::List(_)));
        assert!(releases.retold().is_empty(), "once");

        // The page agrees, which is no news, then puts it off once more.
        releases.note_details(ID, later, year, today);
        assert!(releases.retold().is_empty());
        let (put_off, year) = Says("2027-06-04").read();
        releases.note_details(ID, put_off, year, today);
        let news = releases.retold();
        assert_eq!(ids(&news), ["tt0000002"]);
        assert_eq!(news[0].1.from, ReleaseSource::Details, "its own page");
        // By TMDB's number, once it is known which movie that is.
        releases.note_list(MovieId::Tmdb(3), later, year, today);
        assert!(releases.retold().is_empty());
        releases.link("tt10000003", 3);
        assert_eq!(ids(&releases.retold()), ["tt10000003"]);
        // Whoever was told by another catalog asks again anyway.
        releases.clear();
        assert!(releases.retold().is_empty());
    }

    /// Every case as the app gets it: `app/test/release_answers_test.dart` plays
    /// it in any order and has to come to the same end.
    fn as_the_app_gets_it() -> serde_json::Value {
        let cases = NEWS.iter().map(|(case, heard, _)| {
            let given = answers(heard);
            let mut numbers: Vec<u32> = given.iter().map(|v| v.revision).collect();
            numbers.dedup();
            let given = given.iter().map(|v| {
                let from = v.release.out_from(v.year);
                from.map(|from| {
                    serde_json::json!({
                        "date": v.release.date.map(|d| d.to_string()),
                        "in_the_making": v.release.in_the_making,
                        "out_from": from.number(),
                        // From 1 on: other tests have news at the same time.
                        "revision": numbers.iter().position(|n| *n == v.revision).unwrap() + 1,
                    })
                })
            });
            serde_json::json!({ "case": case, "answers": given.collect::<Vec<_>>() })
        });
        serde_json::json!({ "today": "2026-12-24", "cases": cases.collect::<Vec<_>>() })
    }

    fn app_fixture() -> std::path::PathBuf {
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        here.join("../../app/test/fixtures/release_answers.json")
    }

    /// `cargo test -p phoenix-catalog write_the_apps_release_answers -- --ignored`
    #[test]
    #[ignore = "writes the file the app's test reads"]
    fn write_the_apps_release_answers() {
        let text = serde_json::to_string_pretty(&as_the_app_gets_it()).unwrap();
        std::fs::create_dir_all(app_fixture().parent().unwrap()).unwrap();
        std::fs::write(app_fixture(), text + "\n").unwrap();
    }

    #[test]
    fn the_app_is_tested_with_these_answers() {
        let text = std::fs::read_to_string(app_fixture()).unwrap();
        let written: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            written,
            as_the_app_gets_it(),
            "write it again, see write_the_apps_release_answers"
        );
    }
}
