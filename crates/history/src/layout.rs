//! The names and line format of a session's files

use std::path::{Path, PathBuf};

use crate::stamp::Stamp;

pub const SYSLOG_FILE: &str = "syslog.log";
pub const PROGRAM_FILE: &str = "program.log";
pub const SESSION_FILE: &str = "session.json";
pub const CRASH_DIRECTORY: &str = "crashes";

/// The directory sessions are kept in: `$XDG_DATA_HOME/wiiu-debug/sessions`, else
/// `~/.local/share/wiiu-debug/sessions`
pub fn default_root() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default();
            home.join(".local/share")
        });
    data.join("wiiu-debug/sessions")
}

/// The console's fatal log archive is kept beside the sessions, in `archive/<console address>`
pub fn archive_directory(root: &Path, address: &str) -> PathBuf {
    let name: String = address
        .trim()
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '-') {
                character
            } else {
                '_'
            }
        })
        .collect();
    let name = name.trim_start_matches('.');
    root.parent()
        .unwrap_or(root)
        .join("archive")
        .join(if name.is_empty() { "console" } else { name })
}

pub fn crash_text_path(session: &Path, n: u32) -> PathBuf {
    session.join(CRASH_DIRECTORY).join(format!("{n}.txt"))
}

pub fn crash_json_path(session: &Path, n: u32) -> PathBuf {
    session.join(CRASH_DIRECTORY).join(format!("{n}.json"))
}

/// A row of `syslog.log` or `program.log`: the stamp, a space, and the line as received
pub fn row(stamp: Stamp, text: &str) -> String {
    format!("{stamp} {text}\n")
}

/// A note of the receiver, as the log files of the receiver write it
pub fn note_text(note: &str) -> String {
    format!("==== {note} ====")
}

pub fn split_row(row: &str) -> Option<(Stamp, &str)> {
    let (stamp, text) = row.split_once(' ')?;
    Some((Stamp::parse(stamp)?, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_is_the_stamp_and_the_line() {
        let stamp = Stamp::from_local((2026, 11, 8), (21, 18, 1, 234), 3600);
        let written = row(stamp, "00;00;57;992: ProcUI: hi there");
        assert_eq!(
            written,
            "2026-11-08T21:18:01.234+01:00 00;00;57;992: ProcUI: hi there\n"
        );
        assert_eq!(
            split_row(written.trim_end()),
            Some((stamp, "00;00;57;992: ProcUI: hi there"))
        );
        assert_eq!(split_row("not a row"), None);
        assert_eq!(split_row(""), None);
    }

    #[test]
    fn the_archive_is_kept_beside_the_sessions_by_console_address() {
        let root = Path::new("/data/wiiu-debug/sessions");
        assert_eq!(
            archive_directory(root, "192.168.1.20"),
            Path::new("/data/wiiu-debug/archive/192.168.1.20")
        );
        assert_eq!(
            archive_directory(root, " host:7970 "),
            Path::new("/data/wiiu-debug/archive/host_7970")
        );
        assert_eq!(
            archive_directory(root, "../x"),
            Path::new("/data/wiiu-debug/archive/_x")
        );
        assert_eq!(
            archive_directory(root, ""),
            Path::new("/data/wiiu-debug/archive/console")
        );
    }

    #[test]
    fn crash_files_are_numbered() {
        let session = Path::new("/data/2026-11-08_21-18-01");
        assert_eq!(
            crash_text_path(session, 3),
            Path::new("/data/2026-11-08_21-18-01/crashes/3.txt")
        );
        assert_eq!(
            crash_json_path(session, 3),
            Path::new("/data/2026-11-08_21-18-01/crashes/3.json")
        );
    }
}
