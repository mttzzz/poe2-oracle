//! Moscow calendar time. The counters and the daily report limits follow the owner's clock, and
//! Moscow has kept UTC+3 all year since 2014: a fixed offset is exact, and no time-zone database
//! is needed.
//!
//! The day itself is [`oracle_protocol::Day`], which the app's usage reports use too: one type for
//! "the Moscow day" in the whole workspace. What is the service's own lives here: the clock, the
//! ISO week the weekly counts are kept by, and the two ways a moment is written.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use oracle_protocol::{Day, civil_from_days, days_from_civil};

/// Unix seconds, now.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

/// As it displays: `YYYY-Www`.
impl serde::Serialize for Week {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// One ISO week in Moscow, Monday to Sunday: what the weekly counts are kept by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Week {
    /// The year of the week's Thursday, which the ISO calendar numbers it in.
    year: i64,
    number: u32,
    monday: Day,
}

impl Week {
    /// The ISO week `day` is in: Monday to Sunday, numbered in the year of its Thursday.
    pub fn of(day: Day) -> Week {
        let monday = day.minus(day.weekday() as i64);
        let thursday = monday.minus(-3);
        let (year, _, _) = thursday.date();
        let number = (thursday.number() - days_from_civil(year, 1, 1)) / 7 + 1;
        Week {
            year,
            number: number as u32,
            monday,
        }
    }

    /// The week's Monday.
    pub fn monday(self) -> Day {
        self.monday
    }

    /// Midnight in Moscow that ends the week's Sunday, in Unix seconds.
    pub fn end(self) -> i64 {
        self.monday.start() + 7 * Day::SECS
    }

    /// `weeks` weeks earlier.
    pub fn minus(self, weeks: i64) -> Week {
        Week::of(self.monday.minus(7 * weeks))
    }
}

/// `YYYY-Www`, as the Redis keys and the readout carry it: `2026-W40`.
impl fmt::Display for Week {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-W{:02}", self.year, self.number)
    }
}

/// `YYYY-MM-DD-HHMMSS` in Moscow: names a report's files when it has no issue number.
pub fn stamp(unix: i64) -> String {
    let secs = (unix + Day::OFFSET_SECS).rem_euclid(Day::SECS);
    format!(
        "{}-{:02}{:02}{:02}",
        Day::of(unix),
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

/// `unix` in UTC as RFC 3339 writes it: `YYYY-MM-DDTHH:MM:SSZ`.
pub fn rfc3339(unix: i64) -> String {
    let secs = unix.rem_euclid(Day::SECS);
    let (year, month, day) = civil_from_days(unix.div_euclid(Day::SECS));
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-09-25 21:00:00 UTC: midnight of 2026-09-26 in Moscow.
    const MOSCOW_MIDNIGHT: i64 = 1_790_370_000;

    #[test]
    fn the_day_turns_at_moscow_midnight() {
        assert_eq!(Day::of(MOSCOW_MIDNIGHT - 1).to_string(), "2026-09-25");
        assert_eq!(Day::of(MOSCOW_MIDNIGHT).to_string(), "2026-09-26");
        assert_eq!(Day::of(MOSCOW_MIDNIGHT).start(), MOSCOW_MIDNIGHT);
        assert_eq!(Day::of(MOSCOW_MIDNIGHT - 1).end(), MOSCOW_MIDNIGHT);
        // 23:59 UTC on the 25th is already the 26th in Moscow.
        assert_eq!(
            Day::of(MOSCOW_MIDNIGHT + 3 * 3600 - 60).to_string(),
            "2026-09-26"
        );
    }

    #[test]
    fn dates_and_weekdays_across_months_and_leap_years() {
        assert_eq!(Day::of(0).to_string(), "1970-01-01");
        assert_eq!(Day::of(0).weekday(), 3, "a Thursday");
        let saturday = Day::of(MOSCOW_MIDNIGHT);
        assert_eq!(saturday.weekday(), 5);
        assert_eq!(saturday.minus(7).to_string(), "2026-09-19");
        assert_eq!(saturday.minus(7).weekday(), 5);
        assert_eq!(saturday.minus(26).to_string(), "2026-08-31");
        // 2024-03-01 00:00 MSK, the day after a leap day.
        let march = Day::of(1_709_240_400);
        assert_eq!(march.to_string(), "2024-03-01");
        assert_eq!(march.minus(1).to_string(), "2024-02-29");
        assert_eq!(march.minus(1).weekday(), 3, "2024-02-29 was a Thursday");
        assert_eq!(saturday.minus(268).to_string(), "2026-01-01");
    }

    #[test]
    fn stamps_are_moscow_time() {
        assert_eq!(
            stamp(MOSCOW_MIDNIGHT + 9 * 3600 + 5 * 60 + 7),
            "2026-09-26-090507"
        );
        assert_eq!(stamp(MOSCOW_MIDNIGHT - 1), "2026-09-25-235959");
    }

    #[test]
    fn moments_are_written_in_utc_as_rfc_3339() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        // The same moment as Moscow's midnight, three hours earlier by the clock in UTC.
        assert_eq!(rfc3339(MOSCOW_MIDNIGHT), "2026-09-25T21:00:00Z");
        assert_eq!(rfc3339(MOSCOW_MIDNIGHT - 1), "2026-09-25T20:59:59Z");
    }

    #[test]
    fn iso_weeks_run_monday_to_sunday_and_belong_to_the_year_of_their_thursday() {
        let week_of = |unix: i64| Week::of(Day::of(unix));
        // 2026-09-26 is a Saturday; its week began on Monday the 21st.
        let saturday = week_of(MOSCOW_MIDNIGHT);
        assert_eq!(saturday.to_string(), "2026-W39");
        assert_eq!(saturday.monday().to_string(), "2026-09-21");
        assert_eq!(saturday.end(), saturday.monday().start() + 7 * Day::SECS);
        // The Sunday after it ends the week; the next midnight is the next week's.
        assert_eq!(week_of(saturday.end() - 1), saturday);
        assert_eq!(week_of(saturday.end()).to_string(), "2026-W40");
        assert_eq!(saturday.minus(1).to_string(), "2026-W38");
        // 2026-01-01 is a Thursday: it makes 2025-12-29 to 2026-01-04 the first week of 2026.
        let new_year = Week::of(Day::of(MOSCOW_MIDNIGHT).minus(268));
        assert_eq!(new_year.to_string(), "2026-W01");
        assert_eq!(new_year.monday().to_string(), "2025-12-29");
        // 2027-01-01 is a Friday in the last week, the 53rd, of 2026.
        let friday = Week::of(Day::of(MOSCOW_MIDNIGHT).minus(268).minus(-365));
        assert_eq!(friday.to_string(), "2026-W53");
        // 2024-12-30, a Monday, opens 2025's first week.
        let monday = Day::of(1_735_506_000);
        assert_eq!(monday.to_string(), "2024-12-30");
        assert_eq!(Week::of(monday).to_string(), "2025-W01");
    }
}
