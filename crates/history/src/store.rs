//! Reads the recorded sessions

use std::fs;
use std::path::{Path, PathBuf};

use logs::{Line, Parser, Source};

use crate::archive::{self, ArchiveCrash};
use crate::layout::{
    PROGRAM_FILE, SESSION_FILE, SYSLOG_FILE, archive_directory, crash_text_path, default_root,
    split_row,
};
use crate::record::{SessionInfo, StoredCrash};
use crate::stamp::Stamp;

#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
}

pub(crate) fn read_session(directory: &Path) -> Option<SessionInfo> {
    let text = fs::read_to_string(directory.join(SESSION_FILE)).ok()?;
    let mut info: SessionInfo = serde_json::from_str(&text).ok()?;
    info.id = directory.file_name()?.to_string_lossy().into_owned();
    Some(info)
}

/// The rows of one log file, parsed, each line with the stamp it was received at
fn read_log(path: &Path, source: Source) -> Vec<(Stamp, Line)> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };

    let text = String::from_utf8_lossy(&bytes);
    let mut parser = Parser::new();
    let mut lines = Vec::new();

    for row in text.split('\n') {
        if let Some((stamp, text)) = split_row(row) {
            for line in parser.parse_recorded(source, stamp.time_of_day(), text) {
                lines.push((stamp, line));
            }
        }
    }

    lines
}

impl Store {
    pub fn new(root: PathBuf) -> Store {
        Store { root }
    }

    /// The store in the default place (`$XDG_DATA_HOME/cafe-debug/sessions`)
    pub fn standard() -> Store {
        Store::new(default_root())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The sessions with a readable `session.json`, newest first
    pub fn sessions(&self) -> Vec<SessionInfo> {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return Vec::new();
        };

        let mut sessions: Vec<SessionInfo> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| read_session(&entry.path()))
            .collect();
        sessions.sort_by(|a, b| b.start.cmp(&a.start).then_with(|| b.id.cmp(&a.id)));
        sessions
    }

    /// Every recorded crash, newest first
    pub fn crashes(&self) -> Vec<StoredCrash> {
        StoredCrash::of_sessions(&self.sessions())
    }

    /// The raw text of a crash, as `report::Report::parse` reads it
    pub fn crash_text(&self, session: &str, n: u32) -> Option<String> {
        fs::read_to_string(crash_text_path(&self.root.join(session), n)).ok()
    }

    /// Where the console's fatal log archive is kept, next to the sessions, for the console at `address`
    pub fn archive_directory(&self, address: &str) -> PathBuf {
        archive_directory(&self.root, address)
    }

    /// The crashes of the archive fetched from the console at `address`, newest first
    pub fn archive_crashes(&self, address: &str) -> Vec<ArchiveCrash> {
        let offset = Stamp::now().offset_seconds();
        archive::read_crashes(&self.archive_directory(address), offset)
    }

    /// The text of a log of that archive
    pub fn archive_text(&self, address: &str, file: &str) -> Option<String> {
        if !archive::is_archive_name(file) {
            return None;
        }
        let bytes = fs::read(self.archive_directory(address).join(file)).ok()?;
        Some(archive::log_text(&bytes))
    }

    /// The lines of both logs of a session in the order they were received
    pub fn lines(&self, session: &str) -> Vec<Line> {
        let directory = self.root.join(session);
        let mut lines = read_log(&directory.join(SYSLOG_FILE), Source::Syslog);
        lines.extend(read_log(&directory.join(PROGRAM_FILE), Source::Program));
        lines.sort_by_key(|(stamp, _)| *stamp);
        lines.into_iter().map(|(_, line)| line).collect()
    }
}
