//! The time as the lock screen shows it.

use jiff::ZonedDateTime;
use jiff::fmt::strtime;

const TIME: &str = "%H:%M";
const DATE: &str = "%a, %b %d";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Face {
    /// `06:59`
    pub time: String,
    /// `Fri, Dec 25`
    pub date: String,
}

impl Face {
    #[must_use]
    pub fn at(now: &ZonedDateTime) -> Self {
        let text = |format| strtime::format(format, now).unwrap_or_default();
        Self {
            time: text(TIME),
            date: text(DATE),
        }
    }

    /// The system's time zone, now.
    #[must_use]
    pub fn now() -> Self {
        Self::at(&ZonedDateTime::now())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use jiff::civil::date;
    use jiff::tz::TimeZone;

    use super::*;

    fn face(at: &ZonedDateTime) -> (String, String) {
        let Face { time, date } = Face::at(at);
        (time, date)
    }

    fn shown(time: &str, date: &str) -> (String, String) {
        (time.to_owned(), date.to_owned())
    }

    #[test]
    fn the_text_changes_with_the_minute_and_the_day() {
        let at = |hour, minute, second| {
            date(2026, 12, 25)
                .at(hour, minute, second, 0)
                .to_zoned_datetime(TimeZone::UTC)
                .unwrap()
        };
        assert_eq!(face(&at(6, 59, 0)), shown("06:59", "Fri, Dec 25"));
        assert_eq!(face(&at(6, 59, 59)), face(&at(6, 59, 0)));
        assert_eq!(face(&at(7, 0, 0)), shown("07:00", "Fri, Dec 25"));
        assert_eq!(face(&at(23, 59, 59)), shown("23:59", "Fri, Dec 25"));
        let midnight = date(2026, 12, 26).at(0, 0, 0, 0);
        let midnight = midnight.to_zoned_datetime(TimeZone::UTC).unwrap();
        assert_eq!(face(&midnight), shown("00:00", "Sat, Dec 26"));
    }

    #[test]
    fn the_clock_follows_daylight_saving() {
        let berlin = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        for (utc, local) in [("00:59", "01:59"), ("01:00", "03:00")] {
            let at: jiff::Timestamp = format!("2026-03-29T{utc}:00Z").parse().unwrap();
            let at = at.to_zoned_datetime(berlin.clone());
            assert_eq!(face(&at), shown(local, "Sun, Mar 29"));
        }
    }
}
