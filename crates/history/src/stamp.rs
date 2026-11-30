//! A local date and time to the millisecond, written in ISO 8601 as `2026-11-08T21:18:01.234+01:00`

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

const MILLIS_PER_SECOND: i64 = 1000;
const SECONDS_PER_DAY: i64 = 24 * 60 * 60;
const TEXT_LENGTH: usize = "2026-11-08T21:18:01.234+01:00".len();

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stamp {
    epoch_millis: i64,
    /// Seconds the local time is ahead of UTC
    offset_seconds: i32,
}

/// The calendar fields of a stamp in its own offset
struct Fields {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    millis: i64,
}

/// Days since 1970-01-01 of a date in the proleptic Gregorian calendar
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The date of a day counted from 1970-01-01, as year, month and day
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;

    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };

    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

impl Stamp {
    pub fn from_epoch_millis(epoch_millis: i64, offset_seconds: i32) -> Stamp {
        Stamp {
            epoch_millis,
            offset_seconds,
        }
    }

    /// The local date and time given as its calendar fields
    pub fn from_local(
        (year, month, day): (i64, i64, i64),
        (hour, minute, second, millis): (i64, i64, i64, i64),
        offset_seconds: i32,
    ) -> Stamp {
        let local_seconds = days_from_civil(year, month, day) * SECONDS_PER_DAY
            + hour * 3600
            + minute * 60
            + second;
        Stamp {
            epoch_millis: (local_seconds - i64::from(offset_seconds)) * MILLIS_PER_SECOND + millis,
            offset_seconds,
        }
    }

    pub fn now() -> Stamp {
        // SAFETY: both calls write only the structures they are given, which live through the calls
        unsafe {
            let mut now = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            libc::clock_gettime(libc::CLOCK_REALTIME, &mut now);
            let mut local: libc::tm = std::mem::zeroed();
            libc::localtime_r(&now.tv_sec, &mut local);
            Stamp {
                epoch_millis: now.tv_sec * MILLIS_PER_SECOND + now.tv_nsec / 1_000_000,
                offset_seconds: local.tm_gmtoff as i32,
            }
        }
    }

    /// Seconds the local time is ahead of UTC
    pub fn offset_seconds(self) -> i32 {
        self.offset_seconds
    }

    fn fields(self) -> Fields {
        let local_millis = self.epoch_millis + i64::from(self.offset_seconds) * MILLIS_PER_SECOND;
        let local_seconds = local_millis.div_euclid(MILLIS_PER_SECOND);
        let (year, month, day) = civil_from_days(local_seconds.div_euclid(SECONDS_PER_DAY));
        let second_of_day = local_seconds.rem_euclid(SECONDS_PER_DAY);

        Fields {
            year,
            month,
            day,
            hour: second_of_day / 3600,
            minute: second_of_day / 60 % 60,
            second: second_of_day % 60,
            millis: local_millis.rem_euclid(MILLIS_PER_SECOND),
        }
    }

    /// Milliseconds from `earlier` to this stamp, negative when it is later
    pub fn millis_since(self, earlier: Stamp) -> i64 {
        self.epoch_millis - earlier.epoch_millis
    }

    pub fn plus_millis(self, millis: i64) -> Stamp {
        Stamp {
            epoch_millis: self.epoch_millis + millis,
            ..self
        }
    }

    /// The time of day as the log files and the log view write it
    pub fn time_of_day(self) -> logs::Time {
        let fields = self.fields();
        logs::Time::from_seconds(fields.hour * 3600 + fields.minute * 60 + fields.second)
    }

    /// `2026-11-08`
    pub fn date(self) -> String {
        let fields = self.fields();
        format!("{:04}-{:02}-{:02}", fields.year, fields.month, fields.day)
    }

    /// `21:18:01`
    pub fn clock(self) -> String {
        self.time_of_day().to_string()
    }

    /// `2026-11-08 21:18:01`
    pub fn date_and_clock(self) -> String {
        format!("{} {}", self.date(), self.clock())
    }

    /// `2026-11-08_21-18-01`, the name of a session's directory
    pub fn directory_name(self) -> String {
        let fields = self.fields();
        format!(
            "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
            fields.year, fields.month, fields.day, fields.hour, fields.minute, fields.second
        )
    }

    pub fn parse(text: &str) -> Option<Stamp> {
        let bytes = text.as_bytes();
        let separators = [
            (4, b'-'),
            (7, b'-'),
            (10, b'T'),
            (13, b':'),
            (16, b':'),
            (19, b'.'),
        ];

        if bytes.len() != TEXT_LENGTH
            || separators.iter().any(|&(at, byte)| bytes[at] != byte)
            || !matches!(bytes[23], b'+' | b'-')
            || bytes[26] != b':'
        {
            return None;
        }

        let number = |range: std::ops::Range<usize>| -> Option<i64> {
            let digits = text.get(range)?;
            digits
                .bytes()
                .all(|byte| byte.is_ascii_digit())
                .then(|| digits.parse().ok())?
        };

        let offset = number(24..26)? * 3600 + number(27..29)? * 60;
        let offset = if bytes[23] == b'-' { -offset } else { offset };
        let (month, day) = (number(5..7)?, number(8..10)?);
        let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);

        if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
            return None;
        }

        Some(Stamp::from_local(
            (number(0..4)?, month, day),
            (hour, minute, second.min(60), number(20..23)?),
            i32::try_from(offset).ok()?,
        ))
    }
}

impl fmt::Display for Stamp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fields = self.fields();
        let minutes = self.offset_seconds.abs() / 60;

        write!(
            formatter,
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}{}{:02}:{:02}",
            fields.year,
            fields.month,
            fields.day,
            fields.hour,
            fields.minute,
            fields.second,
            fields.millis,
            if self.offset_seconds < 0 { '-' } else { '+' },
            minutes / 60,
            minutes % 60
        )
    }
}

impl Serialize for Stamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Stamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Stamp, D::Error> {
        let text = String::deserialize(deserializer)?;
        Stamp::parse(&text).ok_or_else(|| de::Error::custom(format!("`{text}` is not a time")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CET: i32 = 3600;

    fn stamp() -> Stamp {
        Stamp::from_local((2026, 11, 8), (21, 18, 1, 234), CET)
    }

    #[test]
    fn a_stamp_is_written_in_iso_8601_to_the_millisecond() {
        assert_eq!(stamp().to_string(), "2026-11-08T21:18:01.234+01:00");
        let west = Stamp::from_local((2026, 1, 2), (3, 4, 5, 6), -(5 * 3600 + 1800));
        assert_eq!(west.to_string(), "2026-01-02T03:04:05.006-05:30");
    }

    #[test]
    fn a_stamp_reads_back_what_it_wrote() {
        for stamp in [
            stamp(),
            Stamp::from_local((2024, 2, 29), (23, 59, 59, 999), 7200),
            Stamp::from_local((1970, 1, 1), (0, 0, 0, 0), 0),
            Stamp::from_local((2026, 3, 1), (0, 0, 0, 1), -(8 * 3600)),
        ] {
            assert_eq!(Stamp::parse(&stamp.to_string()), Some(stamp));
        }
    }

    #[test]
    fn text_that_is_not_a_stamp_is_refused() {
        for text in [
            "",
            "2026-11-08",
            "2026-11-08T21:18:01.234",
            "2026-11-08 21:18:01.234+01:00",
            "2026-13-08T21:18:01.234+01:00",
            "2026-11-08T25:18:01.234+01:00",
            "2026-11-08T21:18:01.2x4+01:00",
        ] {
            assert_eq!(Stamp::parse(text), None, "{text}");
        }
    }

    #[test]
    fn the_names_follow_the_local_time() {
        assert_eq!(stamp().date(), "2026-11-08");
        assert_eq!(stamp().clock(), "21:18:01");
        assert_eq!(stamp().directory_name(), "2026-11-08_21-18-01");
        assert_eq!(stamp().time_of_day().seconds(), 21 * 3600 + 18 * 60 + 1);
    }

    #[test]
    fn stamps_in_different_offsets_compare_by_the_moment() {
        let utc = Stamp::from_local((2026, 11, 8), (20, 18, 1, 234), 0);
        assert_eq!(utc.millis_since(stamp()), 0);
        let later = Stamp::from_local((2026, 11, 8), (21, 18, 3, 0), CET);
        assert_eq!(later.millis_since(stamp()), 1766);
    }

    #[test]
    fn the_clock_now_is_a_plausible_stamp() {
        let now = Stamp::now();
        assert!(now.date().as_str() >= "2026-01-01");
        assert_eq!(Stamp::parse(&now.to_string()), Some(now));
    }

    #[test]
    fn a_stamp_is_a_string_in_json() {
        let json = serde_json::to_string(&stamp()).unwrap();
        assert_eq!(json, "\"2026-11-08T21:18:01.234+01:00\"");
        assert_eq!(serde_json::from_str::<Stamp>(&json).unwrap(), stamp());
        assert!(serde_json::from_str::<Stamp>("\"later\"").is_err());
    }
}
