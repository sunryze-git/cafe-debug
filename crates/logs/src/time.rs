//! Time of day, as the receiver writes it, and the console's uptime as its lines show it

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

const SECONDS_PER_DAY: u32 = 24 * 60 * 60;

/// Seconds since local midnight
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time(u32);

impl Time {
    pub fn from_seconds(seconds: i64) -> Time {
        Time(seconds.rem_euclid(i64::from(SECONDS_PER_DAY)) as u32)
    }

    pub fn seconds(self) -> u32 {
        self.0
    }

    /// `HH:MM:SS`
    pub fn parse(text: &str) -> Option<Time> {
        let bytes = text.as_bytes();

        if bytes.len() != 8 || bytes[2] != b':' || bytes[5] != b':' {
            return None;
        }

        let field = |start: usize| -> Option<u32> {
            let digits = text.get(start..start + 2)?;
            digits
                .bytes()
                .all(|byte| byte.is_ascii_digit())
                .then(|| digits.parse().ok())?
        };

        let (hours, minutes, seconds) = (field(0)?, field(3)?, field(6)?);
        (hours < 24 && minutes < 60 && seconds < 60)
            .then(|| Time(hours * 3600 + minutes * 60 + seconds))
    }

    /// The local time now
    pub fn now() -> Time {
        let utc = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64);
        Time::from_seconds(utc + i64::from(local_offset_seconds()))
    }
}

/// Seconds the local time is ahead of UTC now
#[cfg(unix)]
pub fn local_offset_seconds() -> i32 {
    // SAFETY: `localtime_r` writes a `tm` for the time it is given and keeps no pointer
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut local: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut local);
        local.tm_gmtoff as i32
    }
}

/// Seconds the local time is ahead of UTC now
#[cfg(windows)]
pub fn local_offset_seconds() -> i32 {
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

    const TIME_ZONE_ID_STANDARD: u32 = 1;
    const TIME_ZONE_ID_DAYLIGHT: u32 = 2;

    // SAFETY: the call only writes the structure it is given, which lives through the call
    let (zone, info) = unsafe {
        let mut info: TIME_ZONE_INFORMATION = std::mem::zeroed();
        (GetTimeZoneInformation(&mut info), info)
    };
    let bias = match zone {
        TIME_ZONE_ID_DAYLIGHT => info.Bias + info.DaylightBias,
        TIME_ZONE_ID_STANDARD => info.Bias + info.StandardBias,
        _ => info.Bias,
    };
    -bias * 60
}

impl fmt::Display for Time {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Time(seconds) = *self;
        write!(
            formatter,
            "{:02}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    }
}

/// The console's uptime in a line's prefix. The PowerPC writes `00;00;57;992`, the IOSU `00:00:58:350`;
/// each counts from its own start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Uptime {
    pub millis: u32,
    pub powerpc: bool,
}

impl Uptime {
    pub fn seconds(self) -> u32 {
        self.millis / 1000
    }

    /// The prefix as the console wrote it, without the colon that ends it
    pub fn prefix(self) -> String {
        let separator = if self.powerpc { ';' } else { ':' };
        let (seconds, millis) = (self.millis / 1000, self.millis % 1000);
        format!(
            "{:02}{separator}{:02}{separator}{:02}{separator}{millis:03}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    }
}

impl fmt::Display for Uptime {
    /// `hh:mm:ss.mmm`
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (seconds, millis) = (self.millis / 1000, self.millis % 1000);
        write!(
            formatter,
            "{:02}:{:02}:{:02}.{millis:03}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_parse_and_print() {
        let time = Time::parse("07:05:09").unwrap();
        assert_eq!(time.seconds(), 7 * 3600 + 5 * 60 + 9);
        assert_eq!(time.to_string(), "07:05:09");
        assert_eq!(Time::parse("24:00:00"), None);
        assert_eq!(Time::parse("12:60:00"), None);
        assert_eq!(Time::parse("12:00"), None);
        assert_eq!(Time::parse("1a:00:00"), None);
        assert_eq!(Time::parse("+1:00:00"), None);
    }

    #[test]
    fn seconds_wrap_around_midnight() {
        assert_eq!(Time::from_seconds(-1).to_string(), "23:59:59");
        assert_eq!(Time::from_seconds(86_400 + 5).to_string(), "00:00:05");
    }

    #[test]
    fn uptimes_print_in_both_forms() {
        let powerpc = Uptime {
            millis: 57_992,
            powerpc: true,
        };

        let iosu = Uptime {
            millis: 3_723_350,
            powerpc: false,
        };

        assert_eq!(powerpc.prefix(), "00;00;57;992");
        assert_eq!(iosu.prefix(), "01:02:03:350");
        assert_eq!(iosu.to_string(), "01:02:03.350");
    }
}
