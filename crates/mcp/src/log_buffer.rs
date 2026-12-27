//! The console's newest log lines, received in the background between calls of `read_logs`
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use logs::{Capture, Config, Event, Level, Line, Origin, Paths, Ports, Status};
use serde_json::{Value, json};

use crate::console::lock;

const MAX_LINES: usize = 20_000;

#[derive(Default)]
struct Received {
    lines: VecDeque<Line>,
    dropped: usize,
    connected: bool,
}

pub struct LogBuffer {
    capture: Capture,
    received: Arc<Mutex<Received>>,
    pub last_read: Instant,
}

/// Which lines `read_logs` returns
pub struct Filter<'a> {
    pub source: Source,
    pub contains: Option<&'a str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Source {
    All,
    Program,
    System,
}

impl Filter<'_> {
    fn matches(&self, line: &Line) -> bool {
        let from_program = line.origin == Origin::Program;
        let source = match self.source {
            Source::All => true,
            Source::Program => from_program,
            Source::System => !from_program,
        };
        source && self.contains.is_none_or(|text| line.text.contains(text))
    }
}

impl LogBuffer {
    pub fn start(console: &str, ports: Ports) -> Result<LogBuffer, String> {
        // The capture always writes files; nobody reads these
        let null = PathBuf::from(if cfg!(windows) { "NUL" } else { "/dev/null" });
        let received = Arc::new(Mutex::new(Received::default()));
        let sink = received.clone();
        let capture = logs::capture(
            Config {
                console: console.to_owned(),
                paths: Paths {
                    syslog: null.clone(),
                    program: null.clone(),
                    commands: null,
                },
                ports,
                raw: None,
            },
            Arc::new(move |event| lock(&sink).add(event)),
        )
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AddrInUse {
                "the log ports are taken on this PC: the desktop app, `cafe-debug watch`, a run_program that is still going or another AI agent's MCP server is receiving the logs".into()
            } else {
                format!("cannot receive the logs: {error}")
            }
        })?;
        Ok(LogBuffer {
            capture,
            received,
            last_read: Instant::now(),
        })
    }

    pub fn failure(&self) -> Option<String> {
        self.capture.failure()
    }

    pub fn has(&self, filter: &Filter) -> bool {
        lock(&self.received)
            .lines
            .iter()
            .any(|line| filter.matches(line))
    }

    /// Takes everything received since the last call and returns the newest `max` lines that match
    pub fn take(&mut self, filter: &Filter, max: usize) -> Value {
        self.last_read = Instant::now();
        let mut received = lock(&self.received);
        let matching: Vec<_> = received
            .lines
            .drain(..)
            .filter(|line| filter.matches(line))
            .collect();
        let omitted = matching.len().saturating_sub(max);
        let lines: Vec<_> = matching[omitted..].iter().map(format_line).collect();
        json!({
            "connected": received.connected,
            "lines": lines,
            "matching_lines_omitted": omitted,
            "lines_lost": std::mem::take(&mut received.dropped)
        })
    }
}

fn format_line(line: &Line) -> String {
    let level = match line.level {
        Level::Info => "",
        Level::Warning => " WARNING",
        Level::Error => " ERROR",
    };
    let time = line.uptime.map(|uptime| uptime.prefix());
    format!(
        "{}[{}{level}] {}",
        time.map(|time| format!("{time} ")).unwrap_or_default(),
        line.origin.tag(),
        line.text
    )
}

impl Received {
    fn add(&mut self, event: Event) {
        match event {
            Event::Lines(lines) => self.lines.extend(lines),
            Event::Status(Status::Receiving { connected }) => self.connected = connected,
            Event::Status(Status::Tailing) => {}
        }
        let extra = self.lines.len().saturating_sub(MAX_LINES);
        self.lines.drain(..extra);
        self.dropped += extra;
    }
}

#[cfg(test)]
mod tests {
    use logs::Time;

    use super::*;

    fn line(origin: Origin, text: &str) -> Line {
        Line {
            origin,
            ..Line::note(Time::from_seconds(0), text)
        }
    }

    #[test]
    fn a_full_buffer_counts_what_it_lost() {
        let mut received = Received::default();
        let lines = (0..MAX_LINES + 3).map(|index| line(Origin::Program, &index.to_string()));
        received.add(Event::Lines(lines.collect()));
        assert_eq!((received.lines.len(), received.dropped), (MAX_LINES, 3));
        assert_eq!(received.lines[0].text, "3");
    }

    #[test]
    fn a_filter_needs_the_source_and_the_text() {
        let filter = |source, contains| Filter { source, contains };
        let program = line(Origin::Program, "ready");
        assert!(filter(Source::All, None).matches(&program));
        assert!(filter(Source::Program, Some("ead")).matches(&program));
        assert!(!filter(Source::Program, Some("Ready")).matches(&program));
        assert!(!filter(Source::System, None).matches(&program));
        assert!(filter(Source::System, None).matches(&line(Origin::Iosu, "x")));
    }
}
