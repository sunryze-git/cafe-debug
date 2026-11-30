//! The log files, in the format the other tools read: `HH:MM:SS <line>` and `HH:MM:SS ==== note ====`

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;

use crate::time::Time;

/// A line that has not ended after this many characters is written as it is
const MAX_LINE: usize = 65536;

/// Cuts text that arrives in pieces into lines
pub struct Splitter {
    /// Each of these ends a line
    separators: &'static [char],
    partial: String,
}

impl Splitter {
    /// The syslog: lines end at `\r` or `\n`
    pub fn syslog() -> Splitter {
        Splitter::new(&['\r', '\n'])
    }

    /// The program's log: lines end at `\n`
    pub fn program() -> Splitter {
        Splitter::new(&['\n'])
    }

    fn new(separators: &'static [char]) -> Splitter {
        Splitter {
            separators,
            partial: String::new(),
        }
    }

    /// The lines `text` completes; empty lines are left out
    pub fn push(&mut self, text: &str) -> Vec<String> {
        self.partial.push_str(text);
        let mut lines: Vec<String> = self
            .partial
            .split(self.separators)
            .map(str::to_string)
            .collect();
        self.partial = lines.pop().unwrap_or_default();

        if self.partial.chars().count() > MAX_LINE {
            lines.push(std::mem::take(&mut self.partial));
        }

        lines.retain(|line| !line.is_empty());
        lines
    }

    pub fn finish(&mut self) -> Option<String> {
        let line = std::mem::take(&mut self.partial);
        (!line.is_empty()).then_some(line)
    }
}

pub struct LogFile {
    file: File,
}

impl LogFile {
    pub fn open(path: &Path) -> std::io::Result<LogFile> {
        let file = OpenOptions::new().append(true).create(true).open(path)?;
        Ok(LogFile { file })
    }

    pub fn write_line(&mut self, time: Time, line: &str) {
        self.write(&format!("{time} {line}\n"));
    }

    pub fn try_write_line(&mut self, time: Time, line: &str) -> std::io::Result<()> {
        self.file.write_all(format!("{time} {line}\n").as_bytes())
    }

    pub fn try_write_note(&mut self, time: Time, note: &str) -> std::io::Result<()> {
        self.file
            .write_all(format!("{time} ==== {note} ====\n").as_bytes())
    }

    pub fn write_note(&mut self, time: Time, note: &str) {
        self.write(&format!("{time} ==== {note} ====\n"));
    }

    fn write(&mut self, text: &str) {
        // A log that cannot be written must not stop the lines from reaching the view
        let _ = self.file.write_all(text.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_in_pieces_makes_whole_lines() {
        let mut splitter = Splitter::syslog();
        assert_eq!(splitter.push("one\rtw"), ["one"]);
        assert_eq!(splitter.push("o\r\n\nthree"), ["two"]);
        assert_eq!(splitter.push("\n"), ["three"]);
    }

    #[test]
    fn the_program_log_keeps_carriage_returns() {
        let mut splitter = Splitter::program();
        assert_eq!(splitter.push("a\rb\nc\n"), ["a\rb", "c"]);
    }

    #[test]
    fn a_very_long_line_is_written_as_it_is() {
        let mut splitter = Splitter::syslog();
        assert!(splitter.push(&"x".repeat(MAX_LINE)).is_empty());
        let lines = splitter.push("y");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].len(), MAX_LINE + 1);
        assert_eq!(splitter.push("z\n"), ["z"]);
    }

    #[test]
    fn lines_and_notes_are_written_as_the_python_receiver_wrote_them() {
        let path = std::env::temp_dir().join("logs-files-format-test");
        let _ = std::fs::remove_file(&path);
        let mut file = LogFile::open(&path).unwrap();
        let time = Time::parse("16:21:13").unwrap();
        file.write_line(time, "00;00;57;992: ProcUI: hi");
        file.write_note(time, "connected from 192.168.1.20");
        let written = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            written,
            "16:21:13 00;00;57;992: ProcUI: hi\n16:21:13 ==== connected from 192.168.1.20 ====\n"
        );
    }
}
