//! One session being written: its two log files, its crashes and `session.json`

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use logs::{Entry, Line, Log, Source};
use report::Report;

use crate::layout::{
    CRASH_DIRECTORY, PROGRAM_FILE, SESSION_FILE, SYSLOG_FILE, crash_json_path, crash_text_path, row,
};
use crate::record::{CrashRecord, ProgramRecord, SessionInfo};
use crate::stamp::Stamp;
use crate::store::read_session;

/// Lines the session keeps to find crash reports in
const LOG_LINES: usize = 5_000;
/// How often `session.json` is written when only its end time changed
const INFO_INTERVAL_MILLIS: i64 = 5_000;
/// Crashes this close in time with the same title and program are one crash
const SAME_CRASH_MILLIS: i64 = 120_000;
/// An IOSU uptime this much lower than the one before is a new boot
const RESTART_MARGIN_MILLIS: u32 = 5_000;
/// The line MCP prints when the system gave up
const FATAL_ERROR: &str = "COS encountered unrecoverable error";
/// Lines before the fatal error line that belong to a crash report which has no line naming its cause
const CONTEXT_LINES: usize = 300;

/// A line or note as it was received
pub struct Received {
    pub stamp: Stamp,
    pub source: Source,
    /// As written to the log file: the line, or a note between `====`
    pub text: String,
    pub lines: Vec<Line>,
}

impl Received {
    /// The IOSU uptime its newest line shows; the IOSU restarts only with the console
    pub fn iosu_uptime(&self) -> Option<u32> {
        self.lines
            .iter()
            .rev()
            .find_map(|line| line.uptime.filter(|uptime| !uptime.powerpc))
            .map(|uptime| uptime.millis)
    }
}

/// The crash report still taking lines
struct OpenCrash {
    index: usize,
    entry: u64,
    lines: usize,
}

pub struct Session {
    directory: PathBuf,
    pub info: SessionInfo,
    syslog: File,
    program: File,
    log: Log,
    scanned: u64,
    open_crash: Option<OpenCrash>,
    written: Stamp,
}

fn append_file(path: &Path) -> std::io::Result<File> {
    OpenOptions::new().append(true).create(true).open(path)
}

/// The program a line says MCP prepares
fn launched_program(line: &Line) -> Option<&str> {
    let name = line.message().strip_prefix("Preparing ")?.trim();
    (line.subsystem.as_deref() == Some("MCP") && name.ends_with(".rpx") && !name.contains(' '))
        .then_some(name)
}

fn summarize(n: u32, time: Stamp, text: &str) -> CrashRecord {
    let report = Report::parse(text);
    CrashRecord {
        n,
        time,
        title: report.title().to_string(),
        detail: report.detail(),
        program: report.program,
        lifetime_number: report.crash_count,
        agent_number: None,
    }
}

fn same_crash(a: &CrashRecord, b: &CrashRecord) -> bool {
    match (a.lifetime_number, b.lifetime_number) {
        (Some(a), Some(b)) => a == b,
        _ => {
            a.title == b.title
                && a.program == b.program
                && a.time.millis_since(b.time).abs() <= SAME_CRASH_MILLIS
        }
    }
}

/// Whether lines with `uptime`, received at `now`, belong to the boot whose last line had uptime `last` at
/// `end`: the uptime must have grown by about the time that passed
pub fn same_boot(last: Option<u32>, end: Stamp, uptime: u32, now: Stamp) -> bool {
    const SLACK_MILLIS: i64 = 90_000;
    let Some(last) = last else { return false };

    if uptime.saturating_add(RESTART_MARGIN_MILLIS) < last {
        return false;
    }

    let expected = i64::from(last) + now.millis_since(end);
    (i64::from(uptime) - expected).abs() <= SLACK_MILLIS
}

impl Session {
    pub fn create(root: &Path, start: Stamp, console: &str) -> std::io::Result<Session> {
        let name = start.directory_name();
        let mut directory = root.join(&name);
        let mut suffix = 1;

        while directory.exists() {
            suffix += 1;
            directory = root.join(format!("{name}-{suffix}"));
        }

        fs::create_dir_all(&directory)?;

        let info = SessionInfo {
            id: directory
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            start,
            end: start,
            console: console.to_string(),
            last_uptime_ms: None,
            programs: Vec::new(),
            crashes: Vec::new(),
        };

        let mut session = Session::open(directory, info, start)?;
        session.write_info();
        Ok(session)
    }

    /// Continues a session that was written before
    pub fn resume(root: &Path, id: &str, now: Stamp) -> std::io::Result<Session> {
        let directory = root.join(id);

        let info = read_session(&directory).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "session.json is unreadable",
            )
        })?;
        Session::open(directory, info, now)
    }

    fn open(directory: PathBuf, info: SessionInfo, now: Stamp) -> std::io::Result<Session> {
        Ok(Session {
            syslog: append_file(&directory.join(SYSLOG_FILE))?,
            program: append_file(&directory.join(PROGRAM_FILE))?,
            directory,
            info,
            log: Log::new(LOG_LINES),
            scanned: 0,
            open_crash: None,
            written: now,
        })
    }

    pub fn went_back(&self, uptime: u32) -> bool {
        self.info
            .last_uptime_ms
            .is_some_and(|last| uptime.saturating_add(RESTART_MARGIN_MILLIS) < last)
    }

    pub fn is_same_boot(&self, uptime: u32, now: Stamp) -> bool {
        same_boot(self.info.last_uptime_ms, self.info.end, uptime, now)
    }

    pub fn append(&mut self, received: Received) {
        let file = match received.source {
            Source::Syslog => &mut self.syslog,
            Source::Program => &mut self.program,
        };
        // A log that cannot be written must not stop the recording of the rest
        let _ = file.write_all(row(received.stamp, &received.text).as_bytes());
        let stamp = received.stamp;
        self.info.end = stamp;

        if let Some(uptime) = received.iosu_uptime() {
            self.info.last_uptime_ms = Some(uptime);
        }

        let mut changed = false;

        for line in &received.lines {
            if let Some(name) = launched_program(line) {
                self.info.programs.push(ProgramRecord {
                    name: name.to_string(),
                    time: stamp,
                });
                changed = true;
            }
        }

        self.log.push(received.lines);
        changed |= self.find_crashes(stamp);

        if changed || stamp.millis_since(self.written) >= INFO_INTERVAL_MILLIS {
            self.write_info();
        }
    }

    /// Records the crash reports the log has found since the last call, and the new lines of the last one
    fn find_crashes(&mut self, stamp: Stamp) -> bool {
        let mut changed = false;

        if let Some(OpenCrash {
            index,
            entry: id,
            lines,
        }) = self.open_crash
        {
            match self.log.entry(id) {
                Some(entry) if entry.count() != lines => {
                    let text = self.crash_text(id, entry);
                    let known = &self.info.crashes[index];
                    let record = summarize(known.n, known.time, &text);

                    self.open_crash = Some(OpenCrash {
                        index,
                        entry: id,
                        lines: entry.count(),
                    });
                    self.store_crash(index, record, &text);
                    changed = true;
                }
                Some(_) => {}
                None => self.open_crash = None,
            }
        }

        for id in self.scanned.max(self.log.first_id())..self.log.end_id() {
            let Some(entry) = self.log.entry(id).filter(|entry| entry.crash) else {
                continue;
            };

            let (text, lines) = (self.crash_text(id, entry), entry.count());
            let record = summarize(self.info.crashes.len() as u32 + 1, stamp, &text);

            if self
                .info
                .crashes
                .iter()
                .any(|known| known.agent_number.is_some() && same_crash(known, &record))
            {
                continue;
            }

            self.info.crashes.push(record.clone());
            let index = self.info.crashes.len() - 1;
            self.store_crash(index, record, &text);
            self.open_crash = Some(OpenCrash {
                index,
                entry: id,
                lines,
            });
            changed = true;
        }

        self.scanned = self.log.end_id();
        changed
    }

    /// The text of a crash report the log found. An abort has no line that names its cause, so its report
    /// starts at MCP's fatal error line, after the registers and the stack trace: the lines before come along.
    fn crash_text(&self, id: u64, entry: &Entry) -> String {
        let text = entry.syslog_text();

        if !entry.first().message().contains(FATAL_ERROR) {
            return text;
        }

        let mut before: Vec<String> = Vec::new();

        for earlier in (self.log.first_id()..id).rev() {
            let Some(entry) = self.log.entry(earlier).filter(|entry| !entry.crash) else {
                break;
            };
            before.extend(entry.lines.iter().rev().map(Line::syslog_text));
            if before.len() >= CONTEXT_LINES {
                break;
            }
        }

        before.truncate(CONTEXT_LINES);
        before.reverse();
        before
            .iter()
            .map(|line| format!("{line}\n"))
            .collect::<String>()
            + &text
    }

    /// Replaces the crash at `index` of the list and writes its files
    fn store_crash(&mut self, index: usize, record: CrashRecord, text: &str) {
        let _ = fs::create_dir_all(self.directory.join(CRASH_DIRECTORY));

        if let Ok(json) = serde_json::to_string_pretty(&record) {
            let _ = fs::write(crash_json_path(&self.directory, record.n), json + "\n");
        }

        let _ = fs::write(crash_text_path(&self.directory, record.n), text);

        match self.info.crashes.get_mut(index) {
            Some(slot) => *slot = record,
            None => self.info.crashes.push(record),
        }
    }

    /// Records the crash report the agent sent. It replaces the text found in the log for the same crash.
    pub fn agent_crash(&mut self, stamp: Stamp, number: u32, text: &str) {
        if self
            .info
            .crashes
            .iter()
            .any(|known| known.agent_number == Some(number))
        {
            return;
        }

        let mut record = summarize(self.info.crashes.len() as u32 + 1, stamp, text);
        record.agent_number = Some(number);

        let same = self
            .info
            .crashes
            .iter()
            .rposition(|known| known.agent_number.is_none() && same_crash(known, &record));
        let index = match same {
            Some(index) => {
                let known = &self.info.crashes[index];
                record.n = known.n;
                record.time = known.time;
                record.lifetime_number = record.lifetime_number.or(known.lifetime_number);

                if self
                    .open_crash
                    .as_ref()
                    .is_some_and(|open| open.index == index)
                {
                    self.open_crash = None;
                }

                index
            }
            None => self.info.crashes.len(),
        };

        self.store_crash(index, record, text);
        self.write_info();
    }

    pub fn write_info(&mut self) {
        let Ok(json) = serde_json::to_string_pretty(&self.info) else {
            return;
        };

        let temporary = self.directory.join(format!("{SESSION_FILE}.tmp"));

        if fs::write(&temporary, json + "\n").is_ok() {
            let _ = fs::rename(&temporary, self.directory.join(SESSION_FILE));
        }

        self.written = self.info.end;
    }
}
