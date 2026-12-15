//! Calendar dates without a dependency: a date is a day number, counted from 1970-01-01.
//!
//! GTFS gives dates as `YYYYMMDD` and services by weekday; this is all the arithmetic it needs
//! (the conversion is Howard Hinnant's `days_from_civil`).

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

/// A calendar day. `Copy` like an integer; ordered, so ranges of dates can be walked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date(i32);

impl Date {
    /// The date of a year, month (1–12) and day, or `None` when it does not exist.
    pub fn from_ymd(year: i32, month: u32, day: u32) -> Option<Date> {
        if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
            return None;
        }
        let y = if month <= 2 { year - 1 } else { year };
        let era = y.div_euclid(400);
        let year_of_era = y - era * 400;
        let month_from_march = (month as i32 + 9) % 12;
        let day_of_year = (153 * month_from_march + 2) / 5 + day as i32 - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        Some(Date(era * 146_097 + day_of_era - 719_468))
    }

    /// Parses GTFS's `YYYYMMDD`.
    pub fn parse(text: &str) -> Option<Date> {
        if text.len() != 8 || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let year = text[0..4].parse().ok()?;
        let month = text[4..6].parse().ok()?;
        let day = text[6..8].parse().ok()?;
        Date::from_ymd(year, month, day)
    }

    /// 0 for Monday … 6 for Sunday, the order of GTFS's `calendar.txt` columns.
    pub fn weekday(self) -> usize {
        // 1970-01-01 was a Thursday.
        (self.0 + 3).rem_euclid(7) as usize
    }

    /// The day it is, in UTC.
    pub fn today() -> Date {
        // A clock set before 1970 would give day 0
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Date::of_timestamp(since.as_secs() as i64)
    }

    /// The day of a time in seconds since 1970, in UTC.
    pub fn of_timestamp(seconds: i64) -> Date {
        Date(seconds.div_euclid(86_400) as i32)
    }

    pub fn next(self) -> Date {
        Date(self.0 + 1)
    }

    /// The date so many days later.
    pub fn plus(self, days: i32) -> Date {
        Date(self.0 + days)
    }

    pub fn previous(self) -> Date {
        Date(self.0 - 1)
    }

    /// Year, month, day (the inverse of `from_ymd`).
    pub fn ymd(self) -> (i32, u32, u32) {
        let z = self.0 + 719_468;
        let era = z.div_euclid(146_097);
        let day_of_era = z - era * 146_097;
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_from_march = (5 * day_of_year + 2) / 153;
        let day = (day_of_year - (153 * month_from_march + 2) / 5 + 1) as u32;
        let month = if month_from_march < 10 {
            month_from_march + 3
        } else {
            month_from_march - 9
        } as u32;
        let year = year_of_era + era * 400 + if month <= 2 { 1 } else { 0 };
        (year, month, day)
    }
}

/// Shown as GTFS writes it, `YYYYMMDD`.
impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (year, month, day) = self.ymd();
        write!(f, "{year:04}{month:02}{day:02}")
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_weekdays() {
        assert_eq!(Date::from_ymd(1970, 1, 1).unwrap().weekday(), 3); // Thursday
        assert_eq!(Date::parse("20261215").unwrap().weekday(), 1); // Tuesday
        assert_eq!(Date::parse("20000101").unwrap().weekday(), 5); // Saturday
    }

    #[test]
    fn invalid_dates_are_refused() {
        assert!(Date::parse("20260229").is_none());
        assert!(Date::parse("20240229").is_some());
        assert!(Date::parse("21000229").is_none());
        assert!(Date::parse("20261301").is_none());
        assert!(Date::parse("2026-12-1").is_none());
        assert!(Date::parse("+2026121").is_none());
    }

    #[test]
    fn round_trip_and_neighbours() {
        let mut date = Date::parse("20231225").unwrap();
        for _ in 0..1000 {
            assert_eq!(Date::parse(&date.to_string()), Some(date));
            assert_eq!(date.next().previous(), date);
            date = date.next();
        }
        assert_eq!(
            Date::parse("20261231").unwrap().next().to_string(),
            "20270101"
        );
        assert_eq!(
            Date::parse("20240301").unwrap().previous().to_string(),
            "20240229"
        );
    }
}
