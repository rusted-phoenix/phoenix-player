//! When a movie comes out, and whether that is still ahead.
//!
//! The one place that decides what "upcoming" means. Release dates are
//! calendar days without a time zone, so they are compared with the calendar
//! day where the viewer is: a movie counts as out from the start of its
//! release day there. Nothing stores the answer, only what it follows from.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// A calendar day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day(i32);

/// Days from 0000-03-01 to 1970-01-01 (years start in March below).
const EPOCH: i64 = 719_468;

impl Day {
    /// Later than any date: out one day, nobody knows when.
    pub const UNKNOWN: Self = Self(i32::MAX);

    /// The day `days` after 1970-01-01.
    #[must_use]
    pub const fn from_number(days: i32) -> Self {
        Self(days)
    }

    /// Days since 1970-01-01.
    #[must_use]
    pub const fn number(self) -> i32 {
        self.0
    }

    /// A day of the calendar, `None` if there is no such day.
    #[must_use]
    pub fn new(year: u16, month: u8, day: u8) -> Option<Self> {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let last = match month {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => return None,
        };
        if !(1..=last).contains(&day) {
            return None;
        }
        // Howard Hinnant's days_from_civil.
        let (y, m, d) = (i64::from(year), i64::from(month), i64::from(day));
        let y = y - i64::from(m <= 2);
        let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        i32::try_from(era * 146_097 + doe - EPOCH).ok().map(Self)
    }

    /// The day in `2027-12-17` or `2027-12-17T00:00:00.000Z`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let date = text.trim().split(['T', ' ']).next()?;
        let mut parts = date.split('-');
        let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
        if y.len() != 4 || parts.next().is_some() {
            return None;
        }
        let year = y.parse().ok().filter(|y| (1870..=2200).contains(y))?;
        Self::new(year, m.parse().ok()?, d.parse().ok()?)
    }

    /// Year, month and day.
    #[must_use]
    pub fn ymd(self) -> (i64, i64, i64) {
        let z = i64::from(self.0) + EPOCH;
        let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        (year, month, doy - (153 * mp + 2) / 5 + 1)
    }
}

impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (y, m, d) = self.ymd();
        write!(f, "{y:04}-{m:02}-{d:02}")
    }
}

/// A date this many years after the movie's own year is a rerun or a new
/// edition, not its release.
const RERUN_YEARS: i64 = 2;

/// What a catalog says about when a movie comes out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// The day people can first watch it, if the catalog has one.
    #[serde(default, serialize_with = "to_text", deserialize_with = "from_text")]
    pub date: Option<Day>,
    /// The catalog says it is still being made. Only counts without a date.
    #[serde(default)]
    pub in_the_making: bool,
}

impl Release {
    /// The first day a movie of `year` counts as out. `None` when nothing says
    /// it isn't: an unknown date alone makes no movie upcoming.
    ///
    /// A date decides, whatever the status says (that one is often behind).
    /// Without one, the year does: a movie of 2027 is out from New Year's Day,
    /// as nothing better is known, and one of this year already is unless it is
    /// still being made.
    #[must_use]
    pub fn out_from(self, year: Option<u16>) -> Option<Day> {
        if let Some(date) = self.date.filter(|day| Self::fits(*day, year)) {
            return Some(date);
        }
        if self.in_the_making {
            return Some(Day::UNKNOWN);
        }
        year.and_then(|y| Day::new(y, 1, 1))
    }

    /// Whether `day` can be the release of a movie of `year` and isn't a rerun.
    #[must_use]
    pub fn fits(day: Day, year: Option<u16>) -> bool {
        year.is_none_or(|y| day.ymd().0 <= i64::from(y) + RERUN_YEARS)
    }

    /// What a movie's full details make of the release and year `known` before.
    ///
    /// Their exact day decides, earlier or later. Without one they take nothing
    /// back that says more: a day that was known, or else the later year.
    #[must_use]
    pub fn updated(
        known: (Self, Option<u16>),
        details: (Self, Option<u16>),
    ) -> (Self, Option<u16>) {
        let (release, year) = details;
        let year = year.or(known.1);
        if release.day(year).is_some() {
            return (release, year);
        }
        let day = known.0.day(known.1);
        if day.is_some_and(|day| Self::fits(day, year)) {
            return (known.0, known.1.or(year));
        }
        let later = known.1.filter(|y| {
            year.is_some_and(|d| *y > d && i64::from(*y) <= i64::from(d) + RERUN_YEARS)
        });
        (release, later.or(year))
    }

    /// The exact day of a movie of `year`, if the catalog knows it.
    #[must_use]
    pub fn day(self, year: Option<u16>) -> Option<Day> {
        self.date.filter(|day| self.out_from(year) == Some(*day))
    }

    /// Whether the catalog's fuller details could still say that a movie of
    /// `year` isn't out on `today`: it is of this year (or of none) and has no
    /// day. Lists leave the day out for some movies.
    #[must_use]
    pub fn is_open(self, year: Option<u16>, today: Day) -> bool {
        self.day(year).is_none()
            && !self.is_upcoming(year, today)
            && year.is_none_or(|y| i64::from(y) >= today.ymd().0)
    }

    /// Whether a movie of `year` isn't out yet on `today`.
    #[must_use]
    pub fn is_upcoming(self, year: Option<u16>, today: Day) -> bool {
        self.out_from(year).is_some_and(|day| day > today)
    }
}

#[allow(clippy::ref_option)] // the signature serde wants
fn to_text<S: Serializer>(day: &Option<Day>, s: S) -> Result<S::Ok, S::Error> {
    day.map(|d| d.to_string()).serialize(s)
}

/// Anything that is no date counts as none, so a saved title always loads.
fn from_text<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Day>, D::Error> {
    Ok(Option::<String>::deserialize(d)?.and_then(|t| Day::parse(&t)))
}

/// Who said when a movie comes out, from the least to the most reliable.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseSource {
    /// Nobody knows any more.
    #[default]
    Unknown,
    /// A list, last at this time (Unix seconds).
    List(i64),
    /// The movie's full details.
    Details,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn day(text: &str) -> Day {
        Day::parse(text).unwrap()
    }

    /// Christmas Eve 2026.
    fn today() -> Day {
        day("2026-12-24")
    }

    fn dated(text: &str) -> Release {
        Release {
            date: Day::parse(text),
            in_the_making: false,
        }
    }

    const MAKING: Release = Release {
        date: None,
        in_the_making: true,
    };

    #[test]
    fn days_are_read_and_written() {
        assert_eq!(day("1970-01-01").number(), 0);
        assert_eq!(day("2027-12-17T00:00:00.000Z"), day("2027-12-17"));
        for text in ["1895-12-28", "1999-12-31", "2000-02-29", "2027-03-01"] {
            assert_eq!(day(text).to_string(), text);
        }
        for text in [
            "",
            "2027",
            "2027-13-01",
            "2027-02-29",
            "2026-04-31",
            "2027-00-10",
            "0000-00-00",
            "soon",
            "27-01-01",
            "2027-1-1-1",
            "9999-01-01",
        ] {
            assert_eq!(Day::parse(text), None, "{text}");
        }
    }

    #[test]
    fn a_movie_is_upcoming_until_its_release_day() {
        let on = |date: &str| dated(date).is_upcoming(Some(2026), today());
        assert!(on("2026-12-31"), "later this year");
        assert!(on("2026-12-25"), "tomorrow");
        assert!(!on("2026-12-24"), "today");
        assert!(!on("2026-12-23"), "yesterday");
        assert!(dated("2027-12-17").is_upcoming(Some(2027), today()));
        // The same facts, a day later: nothing was stored that has to change.
        assert!(!dated("2026-12-25").is_upcoming(Some(2026), day("2026-12-25")));
    }

    #[test]
    fn an_unknown_date_alone_makes_no_movie_upcoming() {
        let none = Release::default();
        assert!(!none.is_upcoming(None, today()));
        assert!(!none.is_upcoming(Some(2026), today()), "this year");
        assert!(!none.is_upcoming(Some(1999), today()));
        assert!(!dated("2026-02-31").is_upcoming(Some(2026), today()));
        // A later year is enough, until it begins.
        assert!(none.is_upcoming(Some(2027), today()));
        assert!(!none.is_upcoming(Some(2027), day("2027-01-01")));
    }

    #[test]
    fn a_movie_still_being_made_is_upcoming_without_a_date() {
        assert!(MAKING.is_upcoming(None, today()));
        assert!(MAKING.is_upcoming(Some(2026), today()));
        assert_eq!(MAKING.out_from(Some(2026)), Some(Day::UNKNOWN));
        // A date says more than the status, both ways.
        let made = |date| Release {
            in_the_making: true,
            ..dated(date)
        };
        assert!(!made("2026-12-01").is_upcoming(Some(2026), today()));
        assert_eq!(
            made("2027-05-01").out_from(Some(2027)),
            Some(day("2027-05-01"))
        );
    }

    #[test]
    fn conflicting_dates_are_judged_by_the_year() {
        // A classic back in cinemas next month is out.
        assert!(!dated("2027-01-20").is_upcoming(Some(1942), today()));
        // Shown at a festival last year, in cinemas next month: not yet.
        assert!(dated("2027-01-20").is_upcoming(Some(2025), today()));
        // An exact date in the past wins over a later year.
        assert!(!dated("2026-11-05").is_upcoming(Some(2027), today()));
    }

    #[test]
    fn old_and_broken_saved_data_still_loads() {
        let read = |json: &str| serde_json::from_str::<Release>(json).unwrap();
        assert_eq!(read("{}"), Release::default());
        assert_eq!(read(r#"{"date":"soon"}"#), Release::default());
        assert_eq!(read(r#"{"date":null}"#), Release::default());
        let known = dated("2027-12-17");
        let json = serde_json::to_string(&known).unwrap();
        assert!(json.contains("2027-12-17"), "{json}");
        assert_eq!(read(&json), known);
    }

    #[test]
    fn only_a_new_movie_without_a_day_is_open() {
        let none = Release::default();
        assert!(none.is_open(Some(2026), today()));
        assert!(none.is_open(None, today()));
        assert!(!none.is_open(Some(2025), today()), "an old movie is out");
        assert!(
            !none.is_open(Some(2027), today()),
            "not out, that is settled"
        );
        assert!(!dated("2026-03-05").is_open(Some(2026), today()));
        assert!(!dated("2027-03-05").is_open(Some(2027), today()));
        assert_eq!(dated("2026-03-05").day(Some(2026)), Some(day("2026-03-05")));
        assert_eq!(dated("2027-03-05").day(Some(1999)), None, "a rerun");
    }

    #[test]
    fn details_correct_a_day_but_never_take_one_back() {
        let none = Release::default();
        let known = (dated("2026-12-18"), Some(2026));
        // Put off and brought forward.
        for moved in ["2027-03-05", "2026-11-20"] {
            let details = (dated(moved), Some(2026));
            assert_eq!(Release::updated(known, details), details);
        }
        // Weaker answers: the year only, nothing at all, only a status.
        for (weak, year) in [(none, Some(2026)), (none, None), (MAKING, Some(2026))] {
            let (release, year) = Release::updated(known, (weak, year));
            assert_eq!(release.day(year), Some(day("2026-12-18")));
        }
        // Without any day the later year stays, unless it is a rerun's.
        let year = |known, details| Release::updated((none, known), (none, details)).1;
        assert_eq!(year(Some(2027), Some(2026)), Some(2027));
        assert_eq!(year(Some(2026), Some(2027)), Some(2027));
        assert_eq!(year(Some(2027), None), Some(2027));
        assert_eq!(year(None, Some(2027)), Some(2027));
        assert_eq!(year(Some(2027), Some(1942)), Some(1942));
        // A status is as new as the details that have it.
        let made = Release::updated((MAKING, Some(2026)), (none, Some(2026)));
        assert_eq!(made.0, none);
        // The date of a rerun is no day to keep.
        let classic = Release::updated((dated("2027-01-20"), None), (none, Some(1942)));
        assert!(!classic.0.is_upcoming(classic.1, today()));
    }
}
