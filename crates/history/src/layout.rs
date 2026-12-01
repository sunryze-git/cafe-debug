//! The names and line format of a session's files

use std::path::{Path, PathBuf};

use crate::stamp::Stamp;

pub const SYSLOG_FILE: &str = "syslog.log";
pub const PROGRAM_FILE: &str = "program.log";
pub const SESSION_FILE: &str = "session.json";
pub const CRASH_DIRECTORY: &str = "crashes";

/// The directory sessions are kept in: `<data home>/cafe-debug/sessions`
pub fn default_root() -> PathBuf {
    product_directory(&data_home()).join("sessions")
}

/// `$XDG_DATA_HOME`, else `%LOCALAPPDATA%` on Windows and `~/.local/share` elsewhere
pub fn data_home() -> PathBuf {
    base_directory("XDG_DATA_HOME", "LOCALAPPDATA", ".local/share")
}

/// `$XDG_CONFIG_HOME`, else `%APPDATA%` on Windows and `~/.config` elsewhere
pub fn config_home() -> PathBuf {
    base_directory("XDG_CONFIG_HOME", "APPDATA", ".config")
}

fn base_directory(xdg: &str, windows: &str, home_relative: &str) -> PathBuf {
    let variable = |name| std::env::var_os(name).filter(|path| !path.is_empty());
    if let Some(path) = variable(xdg) {
        return PathBuf::from(path);
    }
    if cfg!(windows)
        && let Some(path) = variable(windows)
    {
        return PathBuf::from(path);
    }
    PathBuf::from(variable("HOME").unwrap_or_default()).join(home_relative)
}

/// `parent/cafe-debug`. A `parent/wiiu-debug` left by releases before the rename is moved there
/// first, so recorded sessions and settings carry over.
pub fn product_directory(parent: &Path) -> PathBuf {
    let directory = parent.join("cafe-debug");
    let old = parent.join("wiiu-debug");
    if !directory.exists() && old.is_dir() {
        let _ = std::fs::rename(&old, &directory);
    }
    directory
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
    fn the_folder_from_before_the_rename_is_moved_once() {
        let parent = std::env::temp_dir().join(format!("cafe-debug-layout-{}", std::process::id()));
        std::fs::create_dir_all(parent.join("wiiu-debug/sessions")).unwrap();
        let directory = product_directory(&parent);
        assert_eq!(directory, parent.join("cafe-debug"));
        assert!(directory.join("sessions").is_dir());
        assert!(!parent.join("wiiu-debug").exists());
        std::fs::create_dir_all(parent.join("wiiu-debug")).unwrap();
        product_directory(&parent);
        assert!(parent.join("wiiu-debug").is_dir());
        std::fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn the_archive_is_kept_beside_the_sessions_by_console_address() {
        let root = Path::new("/data/cafe-debug/sessions");

        assert_eq!(
            archive_directory(root, "192.168.1.20"),
            Path::new("/data/cafe-debug/archive/192.168.1.20")
        );
        assert_eq!(
            archive_directory(root, " host:7970 "),
            Path::new("/data/cafe-debug/archive/host_7970")
        );
        assert_eq!(
            archive_directory(root, "../x"),
            Path::new("/data/cafe-debug/archive/_x")
        );
        assert_eq!(
            archive_directory(root, ""),
            Path::new("/data/cafe-debug/archive/console")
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
