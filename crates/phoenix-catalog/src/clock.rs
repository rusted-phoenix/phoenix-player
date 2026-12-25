//! Today's date where the viewer is.

use phoenix_core::Day;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// No day was set, so the device's clock counts.
const DEVICE: i32 = i32::MIN;

/// Minutes the device's clock is ahead of UTC.
static UTC_OFFSET: AtomicI32 = AtomicI32::new(0);

/// Tells how many minutes the device's clock is ahead of UTC (behind: negative).
/// The app knows the time zone on every platform and says so at the start, at
/// midnight and when it comes back to the front; until then it is UTC.
pub fn set_utc_offset(minutes: i32) {
    // No time zone is further away.
    UTC_OFFSET.store(minutes.clamp(-14 * 60, 14 * 60), Ordering::Release);
}

/// The calendar day `offset` minutes ahead of UTC, `seconds` after 1970-01-01.
fn day_at(seconds: i64, offset: i32) -> Day {
    let day = (seconds + i64::from(offset) * 60).div_euclid(86_400);
    Day::from_number(i32::try_from(day).unwrap_or_default())
}

/// Tells what day it is, by the device's clock and time zone. Copies share a
/// day that was [set](Self::set).
#[derive(Debug, Clone)]
pub struct Clock(Arc<AtomicI32>);

impl Default for Clock {
    fn default() -> Self {
        Self(Arc::new(AtomicI32::new(DEVICE)))
    }
}

impl Clock {
    /// Stops the clock at `day` (tests).
    pub fn set(&self, day: Day) {
        self.0.store(day.number(), Ordering::Release);
    }

    /// The calendar day where the viewer is.
    pub fn today(&self) -> Day {
        match self.0.load(Ordering::Acquire) {
            DEVICE => {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
                day_at(now, UTC_OFFSET.load(Ordering::Acquire))
            }
            set => Day::from_number(set),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn it_is_the_day_on_the_device_until_one_is_set() {
        let clock = Clock::default();
        assert!(clock.today() > Day::parse("2026-01-01").unwrap());
        let copy = clock.clone();
        clock.set(Day::from_number(20_000));
        assert_eq!(copy.today(), Day::from_number(20_000));
    }

    #[test]
    fn the_day_changes_at_midnight_where_the_viewer_is() {
        let day = |d| Day::parse(d).unwrap();
        // 2026-12-24 20:30 UTC.
        let evening = i64::from(day("2026-12-24").number()) * 86_400 + 20 * 3600 + 30 * 60;
        assert_eq!(day_at(evening, 0), day("2026-12-24"));
        assert_eq!(day_at(evening, 3 * 60), day("2026-12-24"));
        assert_eq!(day_at(evening, 3 * 60 + 30), day("2026-12-25"));
        assert_eq!(day_at(evening, -20 * 60 - 31), day("2026-12-23"));
    }
}
