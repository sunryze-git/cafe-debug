//! Reads the log files another receiver writes: their last lines, then each line added

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use crate::line::Line;
use crate::parse::{Parser, Source};

/// How far back from the end of a file the lines to start with are looked for
const HISTORY_BYTES: u64 = 4 * 1024 * 1024;

pub struct Tail {
    source: Source,
    path: PathBuf,
    /// Where the next read starts; `None` while the file does not exist
    position: Option<u64>,
    /// The start of a line whose end has not been written yet
    partial: Vec<u8>,
    parser: Parser,
}

impl Tail {
    /// The last `history_lines` lines of the file, and a tail that continues after them
    pub fn start(source: Source, path: PathBuf, history_lines: usize) -> (Tail, Vec<Line>) {
        let mut tail = Tail {
            source,
            path,
            position: None,
            partial: Vec::new(),
            parser: Parser::new(),
        };

        let history = tail.read_history(history_lines);
        (tail, history)
    }

    fn read_history(&mut self, history_lines: usize) -> Vec<Line> {
        let Ok(mut file) = File::open(&self.path) else {
            return Vec::new();
        };

        let Ok(length) = file.metadata().map(|metadata| metadata.len()) else {
            return Vec::new();
        };

        let start = length.saturating_sub(HISTORY_BYTES);
        let mut bytes = Vec::new();
        if file.seek(SeekFrom::Start(start)).is_err()
            || file.take(length - start).read_to_end(&mut bytes).is_err()
        {
            return Vec::new();
        }

        self.position = Some(start + bytes.len() as u64);

        if start > 0 {
            // The first line is cut
            let first_line = bytes
                .iter()
                .position(|&byte| byte == b'\n')
                .map_or(0, |i| i + 1);
            bytes.drain(..first_line);
        }

        let mut lines = self.complete_lines(&bytes);
        lines.drain(..lines.len().saturating_sub(history_lines));
        lines
            .iter()
            .flat_map(|line| self.parser.parse_file_line(self.source, line))
            .collect()
    }

    /// The lines added since the last call
    pub fn poll(&mut self) -> Vec<Line> {
        let Ok(mut file) = File::open(&self.path) else {
            self.position = None;
            return Vec::new();
        };

        let Ok(length) = file.metadata().map(|metadata| metadata.len()) else {
            return Vec::new();
        };
        // A file that is new, or shorter than before, is read from its start
        let start = match self.position {
            Some(position) if position <= length => position,
            _ => {
                self.partial.clear();
                0
            }
        };

        let mut bytes = Vec::new();

        if file.seek(SeekFrom::Start(start)).is_err() || file.read_to_end(&mut bytes).is_err() {
            return Vec::new();
        }

        self.position = Some(start + bytes.len() as u64);
        self.complete_lines(&bytes)
            .iter()
            .flat_map(|line| self.parser.parse_file_line(self.source, line))
            .collect()
    }

    /// Adds `bytes` to the unfinished line and returns the lines that are now whole
    fn complete_lines(&mut self, bytes: &[u8]) -> Vec<String> {
        self.partial.extend_from_slice(bytes);

        let Some(end) = self.partial.iter().rposition(|&byte| byte == b'\n') else {
            return Vec::new();
        };

        let complete: Vec<u8> = self.partial.drain(..=end).collect();
        complete[..end]
            .split(|&byte| byte == b'\n')
            .map(|line| String::from_utf8_lossy(line).into_owned())
            .collect()
    }
}

/// The lines of several files in the order they were received. Files carry the time of day only, so a
/// time that is much earlier than the one before it is the next day.
pub fn merge_by_time(files: Vec<Vec<Line>>) -> Vec<Line> {
    const HALF_DAY: i64 = 12 * 60 * 60;
    const DAY: i64 = 24 * 60 * 60;
    let mut keyed: Vec<(i64, Line)> = Vec::new();

    for lines in files {
        let (mut day, mut previous) = (0, 0);
        for line in lines {
            let seconds = i64::from(line.receive.seconds());
            if seconds < previous - HALF_DAY {
                day += 1;
            }
            previous = seconds;
            keyed.push((day * DAY + seconds, line));
        }
    }

    keyed.sort_by_key(|(key, _)| *key);
    keyed.into_iter().map(|(_, line)| line).collect()
}

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::Path;

    use super::*;
    use crate::time::Time;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let path = std::env::temp_dir().join(format!("logs-tail-{name}"));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            TempDir(path)
        }

        fn file(&self) -> PathBuf {
            self.0.join("log")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn append(path: &Path, text: &str) {
        let mut file = OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn texts(lines: &[Line]) -> Vec<&str> {
        lines.iter().map(|line| line.text.as_str()).collect()
    }

    #[test]
    fn the_last_lines_come_first_and_then_what_is_added() {
        let dir = TempDir::new("history");
        append(
            &dir.file(),
            "10:00:00 one\n10:00:01 two\n10:00:02 three\n10:00:03 par",
        );

        let (mut tail, history) = Tail::start(Source::Program, dir.file(), 2);
        assert_eq!(texts(&history), ["two", "three"]);
        assert!(tail.poll().is_empty());
        append(&dir.file(), "tial\n10:00:04 four\n");
        let added = tail.poll();
        assert_eq!(texts(&added), ["partial", "four"]);
        assert_eq!(added[1].receive.to_string(), "10:00:04");
    }

    #[test]
    fn a_file_that_appears_later_is_read_from_its_start() {
        let dir = TempDir::new("appears");
        let (mut tail, history) = Tail::start(Source::Program, dir.file(), 10);
        assert!(history.is_empty() && tail.poll().is_empty());
        append(&dir.file(), "10:00:00 a\n");
        assert_eq!(texts(&tail.poll()), ["a"]);
    }

    #[test]
    fn a_file_that_shrinks_is_read_again_from_its_start() {
        let dir = TempDir::new("shrinks");
        append(&dir.file(), "10:00:00 long line of text\n");
        let (mut tail, _) = Tail::start(Source::Program, dir.file(), 10);
        fs::write(dir.file(), "10:00:01 new\n").unwrap();
        assert_eq!(texts(&tail.poll()), ["new"]);
    }

    #[test]
    fn syslog_lines_are_parsed() {
        let dir = TempDir::new("syslog");
        append(&dir.file(), "10:00:00 00;00;57;992: ProcUI: hi\n");
        let (_, history) = Tail::start(Source::Syslog, dir.file(), 10);
        assert_eq!(history[0].subsystem.as_deref(), Some("ProcUI"));
    }

    #[test]
    fn files_merge_in_time_order_across_midnight() {
        let line = |time: &str, text: &str| Line::note(Time::parse(time).unwrap(), text);
        let first = vec![line("23:59:58", "a"), line("00:00:02", "c")];
        let second = vec![line("23:59:59", "b"), line("00:00:03", "d")];
        let merged = merge_by_time(vec![first, second]);
        assert_eq!(texts(&merged), ["a", "b", "c", "d"]);
    }
}
