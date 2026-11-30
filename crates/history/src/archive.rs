//! The console's fatal log archive (`/vol/system/logs`), fetched through the agent and kept as it is

use std::fs;
use std::path::Path;

use report::Report;

use crate::stamp::Stamp;

pub const META_FILE: &str = "meta.bin";
/// The console keeps the logs of its last 100 fatal errors
const RING: i64 = 100;

/// A crash the archive holds
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveCrash {
    /// MCP's count of fatal errors over the console's life, with this crash the one it was at
    pub lifetime_number: u32,
    /// The log's file, such as `17.log`
    pub file: String,
    /// The real-time clock's date and time at the boot, from the log's header
    pub boot: Option<Stamp>,
    /// The boot plus the uptime of the crash, when the report has one
    pub time: Option<Stamp>,
    pub title: String,
    pub detail: String,
    pub program: String,
}

impl ArchiveCrash {
    /// The crash time, else the boot
    pub fn when(&self) -> Option<Stamp> {
        self.time.or(self.boot)
    }
}

/// The files the agent reads, which are the only ones written
pub fn is_archive_name(name: &str) -> bool {
    if name == META_FILE {
        return true;
    }

    let Some((number, extension)) = name.split_once('.') else {
        return false;
    };

    (1..=3).contains(&number.len())
        && number.bytes().all(|byte| byte.is_ascii_digit())
        && matches!(extension, "log" | "dsc")
}

/// Writes a file of the archive into `directory`, which is made when it is missing. False when the file was
/// there already with the same bytes.
pub fn write_file(directory: &Path, name: &str, bytes: &[u8]) -> std::io::Result<bool> {
    if !is_archive_name(name) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("`{name}` is not a file of the archive"),
        ));
    }

    let path = directory.join(name);

    if fs::read(&path).is_ok_and(|kept| kept == bytes) {
        return Ok(false);
    }

    fs::create_dir_all(directory)?;
    fs::write(path, bytes)?;
    Ok(true)
}

/// The lifetime count of fatal errors: the first big-endian word of `meta.bin`
fn lifetime_count(meta: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(meta.get(..4)?.try_into().ok()?))
}

/// The count of the crash whose log is `<file_number>.log`: the newest log is the count modulo 100, and the
/// older ones count back from it. None for a number the ring has not reached yet.
fn lifetime_of(count: u32, file_number: u32) -> Option<u32> {
    let newest = i64::from(count) % RING;
    let back = (newest + RING - i64::from(file_number)) % RING;
    u32::try_from(i64::from(count) - back)
        .ok()
        .filter(|&lifetime| lifetime >= 1)
}

/// The log's text without the NULs of its padding
pub fn log_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace('\0', "")
}

/// `2026-11-08 21:18:01` on the log's first line, read as local time
fn boot_time(text: &str, offset_seconds: i32) -> Option<Stamp> {
    let line = text.lines().next()?.trim();
    let (date, clock) = line.split_once(' ')?;
    let number = |text: &str| text.parse::<i64>().ok();
    let mut date = date.split('-');
    let mut clock = clock.split(':');
    let (year, month, day) = (
        number(date.next()?)?,
        number(date.next()?)?,
        number(date.next()?)?,
    );

    let (hour, minute, second) = (
        number(clock.next()?)?,
        number(clock.next()?)?,
        number(clock.next()?)?,
    );

    let valid = (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..24).contains(&hour)
        && (0..60).contains(&minute)
        && (0..61).contains(&second)
        && date.next().is_none()
        && clock.next().is_none();
    valid.then(|| {
        Stamp::from_local(
            (year, month, day),
            (hour, minute, second, 0),
            offset_seconds,
        )
    })
}

/// `00:01:03` as milliseconds
fn uptime_millis(text: &str) -> Option<i64> {
    let mut parts = text.split(':').map(|part| part.parse::<i64>().ok());
    let (hours, minutes, seconds) = (parts.next()??, parts.next()??, parts.next()??);
    parts
        .next()
        .is_none()
        .then_some(((hours * 60 + minutes) * 60 + seconds) * 1000)
}

fn describe(
    lifetime_number: u32,
    file: String,
    bytes: &[u8],
    offset_seconds: i32,
) -> Option<ArchiveCrash> {
    let text = log_text(bytes);
    if text.trim().is_empty() {
        return None;
    }
    let report = Report::parse(&text);
    let boot = boot_time(&text, offset_seconds);
    let time = boot.zip(uptime_millis(&report.uptime));
    Some(ArchiveCrash {
        lifetime_number,
        file,
        boot,
        time: time.map(|(boot, uptime)| boot.plus_millis(uptime)),
        title: report.title().to_string(),
        detail: report.detail(),
        program: report.program,
    })
}

/// The crashes of the archive in `directory`, newest first. `offset_seconds` is the local time's offset from
/// UTC, which the header's date and time are read in.
pub fn read_crashes(directory: &Path, offset_seconds: i32) -> Vec<ArchiveCrash> {
    let Some(count) = fs::read(directory.join(META_FILE))
        .ok()
        .and_then(|meta| lifetime_count(&meta))
    else {
        return Vec::new();
    };

    let mut crashes: Vec<ArchiveCrash> = (0..RING as u32)
        .filter_map(|number| {
            let lifetime = lifetime_of(count, number)?;
            let file = format!("{number}.log");
            let bytes = fs::read(directory.join(&file)).ok()?;
            describe(lifetime, file, &bytes, offset_seconds)
        })
        .collect();
    crashes.sort_by_key(|crash| std::cmp::Reverse(crash.lifetime_number));
    crashes
}

#[cfg(test)]
mod tests {
    use super::*;

    const CET: i32 = 3600;

    #[test]
    fn only_the_files_the_agent_reads_are_written() {
        for name in ["meta.bin", "0.log", "99.dsc", "316.log"] {
            assert!(is_archive_name(name), "{name}");
        }

        for name in [
            "", "meta", "1000.log", ".log", "a.log", "1.txt", "1/2.log", "../1.log", "1.log.x",
        ] {
            assert!(!is_archive_name(name), "{name:?}");
        }
    }

    #[test]
    fn the_newest_log_is_the_count_modulo_100_and_older_ones_count_back() {
        assert_eq!(lifetime_of(316, 16), Some(316));
        assert_eq!(lifetime_of(316, 15), Some(315));
        assert_eq!(lifetime_of(316, 0), Some(300));
        assert_eq!(lifetime_of(316, 99), Some(299));
        assert_eq!(lifetime_of(316, 17), Some(217));
        assert_eq!(lifetime_of(300, 0), Some(300));
        assert_eq!(lifetime_of(300, 1), Some(201));
    }

    #[test]
    fn a_ring_that_has_not_filled_has_no_older_logs() {
        assert_eq!(lifetime_of(5, 5), Some(5));
        assert_eq!(lifetime_of(5, 1), Some(1));
        assert_eq!(lifetime_of(5, 0), None);
        assert_eq!(lifetime_of(5, 6), None);
        assert_eq!(lifetime_of(5, 99), None);
    }

    #[test]
    fn meta_is_a_big_endian_word() {
        assert_eq!(lifetime_count(&[0, 0, 1, 0x3c]), Some(316));
        assert_eq!(lifetime_count(&[0, 0, 1]), None);
    }

    #[test]
    fn the_header_gives_the_boot_in_local_time() {
        let boot = boot_time("2025-01-09 02:18:39\nCafe OS SDK Version 2.13.01", CET);
        assert_eq!(
            boot,
            Some(Stamp::from_local((2025, 1, 9), (2, 18, 39, 0), CET))
        );

        for text in [
            "",
            "Cafe OS SDK",
            "2025-13-09 02:18:39",
            "2025-01-09 25:18:39",
            "2025-01-09",
        ] {
            assert_eq!(boot_time(text, CET), None, "{text:?}");
        }
    }

    #[test]
    fn uptimes_are_hours_minutes_seconds() {
        assert_eq!(uptime_millis("00:01:03"), Some(63_000));
        assert_eq!(uptime_millis("01:00:00"), Some(3_600_000));
        assert_eq!(uptime_millis(""), None);
        assert_eq!(uptime_millis("00:01"), None);
        assert_eq!(uptime_millis("00:01:03:350"), None);
    }

    fn log(header_time: &str, body: &str) -> Vec<u8> {
        let mut bytes =
            format!("{header_time}\nCafe OS SDK Version 2.13.01\nSerial: 1\n").into_bytes();
        bytes.extend(body.as_bytes());
        bytes.resize(32768, 0);
        bytes
    }

    const MEMORY_CRASH: &str = "00;00;47;100: ProcUI: x\n\
        Core1: Instruction at 0x0C000284 (from SRR0) invalid access of 0x000003A4 (value from DAR)\n\
        --Proc15-Core1--------- OSContext 0x100457E0 --------------------\n\
        00;00;47;100: SRR0  = 0x0C000284 safe|main+0x198\n\
        00;00;47;101: 0x1052ccb0:   0x1052ccd8    0x0c000284 safe|main+0x198\n\
        00:01:03:314: COS encountered unrecoverable error...\n";

    #[test]
    fn a_log_is_described_by_its_header_and_report() {
        let crash = describe(
            316,
            "16.log".into(),
            &log("2026-11-08 21:00:00", MEMORY_CRASH),
            CET,
        )
        .unwrap();

        assert_eq!(crash.lifetime_number, 316);
        assert_eq!(crash.title, "Invalid memory access");
        assert_eq!(crash.program, "safe.rpx");
        assert_eq!(
            crash.boot,
            Some(Stamp::from_local((2026, 11, 8), (21, 0, 0, 0), CET))
        );
        assert_eq!(
            crash.time,
            Some(Stamp::from_local((2026, 11, 8), (21, 1, 3, 0), CET))
        );
        assert_eq!(crash.when(), crash.time);
    }

    #[test]
    fn a_log_without_an_uptime_is_dated_by_its_boot() {
        let crash = describe(
            3,
            "3.log".into(),
            &log("2026-11-08 21:00:00", "00;00;47;100: nothing\n"),
            CET,
        )
        .unwrap();
        assert_eq!(crash.title, "Fatal error");
        assert_eq!(crash.time, None);
        assert_eq!(crash.when(), crash.boot);
    }

    #[test]
    fn an_empty_log_is_no_crash() {
        assert!(describe(3, "3.log".into(), &[0; 32768], CET).is_none());
    }

    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let path =
                std::env::temp_dir().join(format!("history-archive-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Scratch(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_file_is_written_again_only_when_it_changed() {
        let scratch = Scratch::new("write");
        let directory = scratch.0.join("192.168.1.20");
        assert!(write_file(&directory, "1.log", b"one").unwrap());
        assert!(!write_file(&directory, "1.log", b"one").unwrap());
        assert!(write_file(&directory, "1.log", b"two").unwrap());
        assert_eq!(fs::read(directory.join("1.log")).unwrap(), b"two");
        assert!(write_file(&directory, "../x.log", b"x").is_err());
        assert!(write_file(&directory, "notes.txt", b"x").is_err());
    }

    #[test]
    fn the_archive_is_read_newest_first_with_counts_from_meta() {
        let scratch = Scratch::new("read");
        let directory = &scratch.0;

        write_file(directory, "meta.bin", &[0, 0, 1, 0x2e]).unwrap();
        write_file(
            directory,
            "2.log",
            &log("2026-11-08 21:00:00", MEMORY_CRASH),
        )
        .unwrap();
        write_file(
            directory,
            "1.log",
            &log("2026-11-07 10:00:00", "00;00;47;100: nothing\n"),
        )
        .unwrap();
        write_file(directory, "0.log", &[0; 32768]).unwrap();
        write_file(
            directory,
            "99.log",
            &log("2026-11-01 10:00:00", MEMORY_CRASH),
        )
        .unwrap();

        let crashes = read_crashes(directory, CET);
        let numbers: Vec<(u32, &str)> = crashes
            .iter()
            .map(|crash| (crash.lifetime_number, crash.file.as_str()))
            .collect();
        assert_eq!(numbers, [(302, "2.log"), (301, "1.log"), (299, "99.log")]);
    }

    #[test]
    fn an_archive_without_meta_has_no_crashes() {
        let scratch = Scratch::new("nometa");
        write_file(
            &scratch.0,
            "1.log",
            &log("2026-11-08 21:00:00", MEMORY_CRASH),
        )
        .unwrap();
        assert!(read_crashes(&scratch.0, CET).is_empty());
        assert!(read_crashes(&scratch.0.join("missing"), CET).is_empty());
    }
}
