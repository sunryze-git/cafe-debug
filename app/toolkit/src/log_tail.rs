//! Follows the two log files the console receiver writes, from their current end

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use futures::channel::mpsc::{UnboundedReceiver, unbounded};

const POLL_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The console's syslog
    Syslog,
    /// The program's own UDP log
    Program,
}

impl Source {
    pub fn tag(self) -> &'static str {
        match self {
            Source::Syslog => "aroma",
            Source::Program => "game",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    pub source: Source,
    pub text: String,
}

/// Where the receiver writes the logs
pub fn log_files() -> Vec<(Source, PathBuf)> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let console = home.join("workspace/celeste-wiiu/build/console");
    vec![
        (Source::Syslog, console.join("aroma.log")),
        (Source::Program, console.join("game.log")),
    ]
}

/// Lines appended to a file, found by polling
struct Tail {
    source: Source,
    path: PathBuf,
    /// Where the next read starts; `None` until the file has been seen
    position: Option<u64>,
    /// The start of a line whose end has not been written yet
    partial: Vec<u8>,
}

impl Tail {
    /// Starts at the end of the file as it is now
    fn new(source: Source, path: PathBuf) -> Tail {
        let position = std::fs::metadata(&path).ok().map(|metadata| metadata.len());
        Tail {
            source,
            path,
            position,
            partial: Vec::new(),
        }
    }

    fn poll(&mut self) -> Vec<LogLine> {
        let Ok(mut file) = File::open(&self.path) else {
            self.position = None;
            return Vec::new();
        };
        let Ok(length) = file.metadata().map(|metadata| metadata.len()) else {
            return Vec::new();
        };
        // A file that appears later, or is emptied, is read from its start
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
        self.lines(&bytes)
    }

    fn lines(&mut self, bytes: &[u8]) -> Vec<LogLine> {
        self.partial.extend_from_slice(bytes);
        let Some(end) = self.partial.iter().rposition(|&byte| byte == b'\n') else {
            return Vec::new();
        };
        let complete: Vec<u8> = self.partial.drain(..=end).collect();
        complete[..end]
            .split(|&byte| byte == b'\n')
            .map(|line| LogLine {
                source: self.source,
                text: readable(&String::from_utf8_lossy(line)),
            })
            .collect()
    }
}

/// Without a trailing carriage return and ANSI escape sequences; tabs become spaces
pub fn readable(line: &str) -> String {
    let mut text = String::new();
    let mut characters = line.trim_end_matches('\r').chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\u{1b}' && characters.peek() == Some(&'[') {
            characters.next();
            for next in characters.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
        } else if character == '\t' {
            text.push_str("    ");
        } else if !character.is_control() {
            text.push(character);
        }
    }
    text
}

/// A thread that follows the files and sends their new lines, merged in the order they were found
pub fn follow(files: Vec<(Source, PathBuf)>) -> UnboundedReceiver<LogLine> {
    let (sender, lines) = unbounded();
    let mut tails: Vec<Tail> = files
        .into_iter()
        .map(|(source, path)| Tail::new(source, path))
        .collect();
    thread::spawn(move || {
        loop {
            for tail in &mut tails {
                for line in tail.poll() {
                    if sender.unbounded_send(line).is_err() {
                        return;
                    }
                }
            }
            thread::sleep(POLL_INTERVAL);
        }
    });
    lines
}

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::io::Write;

    use futures::channel::mpsc::TryRecvError;

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let path = std::env::temp_dir().join(format!("toolkit-log-tail-{name}"));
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

    fn append(path: &PathBuf, text: &str) {
        let mut file = OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn texts(lines: Vec<LogLine>) -> Vec<String> {
        lines.into_iter().map(|line| line.text).collect()
    }

    #[test]
    fn only_lines_written_after_the_start_are_followed() {
        let dir = TempDir::new("start");
        append(&dir.file(), "old one\nold two\n");
        let mut tail = Tail::new(Source::Syslog, dir.file());
        assert!(tail.poll().is_empty());
        append(&dir.file(), "new one\nnew two\n");
        let lines = tail.poll();
        assert_eq!(texts(lines.clone()), ["new one", "new two"]);
        assert!(lines.iter().all(|line| line.source == Source::Syslog));
        assert!(tail.poll().is_empty());
    }

    #[test]
    fn a_line_is_held_until_its_end_is_written() {
        let dir = TempDir::new("partial");
        append(&dir.file(), "");
        let mut tail = Tail::new(Source::Program, dir.file());
        append(&dir.file(), "first\nsecond is lo");
        assert_eq!(texts(tail.poll()), ["first"]);
        append(&dir.file(), "ng\n");
        assert_eq!(texts(tail.poll()), ["second is long"]);
    }

    #[test]
    fn a_file_that_appears_later_is_read_from_its_start() {
        let dir = TempDir::new("later");
        let mut tail = Tail::new(Source::Program, dir.file());
        assert!(tail.poll().is_empty());
        append(&dir.file(), "hello\n");
        assert_eq!(texts(tail.poll()), ["hello"]);
    }

    #[test]
    fn a_file_that_was_emptied_is_read_from_its_start() {
        let dir = TempDir::new("emptied");
        append(&dir.file(), "a long line that is dropped\n");
        let mut tail = Tail::new(Source::Syslog, dir.file());
        fs::write(dir.file(), "short\n").unwrap();
        assert_eq!(texts(tail.poll()), ["short"]);
    }

    #[test]
    fn escape_sequences_and_carriage_returns_are_removed() {
        assert_eq!(readable("\u{1b}[36mcyan\u{1b}[0m text\r"), "cyan text");
        assert_eq!(readable("a\tb"), "a    b");
    }

    #[test]
    fn lines_from_both_files_arrive_in_the_order_they_were_found() {
        let dir = TempDir::new("merged");
        let syslog = dir.0.join("syslog");
        let program = dir.0.join("program");
        append(&syslog, "");
        append(&program, "");
        let mut lines = follow(vec![
            (Source::Syslog, syslog.clone()),
            (Source::Program, program.clone()),
        ]);
        append(&syslog, "from the syslog\n");
        let first = next(&mut lines);
        assert_eq!(
            (first.source, first.text.as_str()),
            (Source::Syslog, "from the syslog")
        );
        append(&program, "from the program\n");
        let second = next(&mut lines);
        assert_eq!(second.source, Source::Program);
    }

    fn next(lines: &mut UnboundedReceiver<LogLine>) -> LogLine {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            match lines.try_recv() {
                Ok(line) => return line,
                Err(TryRecvError::Closed) => panic!("the thread ended"),
                Err(TryRecvError::Empty) => {
                    assert!(std::time::Instant::now() < deadline, "no line came");
                    thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
}
