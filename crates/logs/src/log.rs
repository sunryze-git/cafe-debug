//! The log as the view shows it: lines grouped into entries

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use crate::clock::Clocks;
use crate::line::{Level, Line, Origin};
use crate::parse::is_crash_cause;

pub const DEFAULT_CAPACITY: usize = 100_000;
/// A crash report that has not ended after this many lines ends there
const MAX_CRASH_LINES: usize = 400;
/// Lines of the report kept after the line that says the system gave up: MCP's own lines about it
const CRASH_LINES_AFTER_END: usize = 12;
const CRASH_END: &str = "COS encountered unrecoverable error";
const CRASH_COUNT: &str = "life time number of fatal errors";
const SYSTEM_LOG_START: &str = "Starting System Log";

/// Lines shown as one row: a line, repeats of it, or a crash report
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub lines: Vec<Line>,
    pub crash: bool,
}

impl Entry {
    pub fn first(&self) -> &Line {
        &self.lines[0]
    }

    pub fn last(&self) -> &Line {
        &self.lines[self.lines.len() - 1]
    }

    pub fn count(&self) -> usize {
        self.lines.len()
    }

    pub fn level(&self) -> Level {
        if self.crash {
            Level::Error
        } else {
            self.first().level
        }
    }

    /// The report as syslog text, which `report::Report::parse` reads
    pub fn syslog_text(&self) -> String {
        self.lines
            .iter()
            .map(|line| line.syslog_text() + "\n")
            .collect()
    }
}

/// What kind of line a repeat is: the same origin and subsystem and the same message once its numbers
/// are left out
#[derive(Debug, Clone, PartialEq, Eq)]
struct Kind {
    origin: Origin,
    subsystem: Option<Arc<str>>,
    shape: String,
}

impl Kind {
    fn of(line: &Line) -> Kind {
        Kind {
            origin: line.origin.clone(),
            subsystem: line.subsystem.clone(),
            shape: shape(line.message()),
        }
    }
}

fn is_word_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

fn is_number(word: &str) -> bool {
    let digits = word
        .strip_prefix("0x")
        .or_else(|| word.strip_prefix("0X"))
        .unwrap_or(word);
    word.bytes().any(|byte| byte.is_ascii_digit())
        && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The message with each decimal or hexadecimal number written as `#`
fn shape(message: &str) -> String {
    let mut shape = String::with_capacity(message.len());
    let mut rest = message;

    while !rest.is_empty() {
        let word_end = rest
            .find(|c: char| !is_word_character(c))
            .unwrap_or(rest.len());
        if word_end > 0 {
            let word = &rest[..word_end];
            shape.push_str(if is_number(word) { "#" } else { word });
            rest = &rest[word_end..];
        } else {
            let character = rest.chars().next().unwrap_or_default();
            shape.push(character);
            rest = &rest[character.len_utf8()..];
        }
    }

    shape
}

struct OpenCrash {
    ended: bool,
    lines_after_end: usize,
}

/// What a `push` changed: the entries from `first_changed` on are new or have more lines
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub first_changed: u64,
}

pub struct Log {
    entries: VecDeque<Entry>,
    /// The id of `entries[0]`. Ids count entries from the start and do not change when old ones leave.
    first_id: u64,
    total_lines: usize,
    capacity: usize,
    clocks: Clocks,
    last_kind: Option<Kind>,
    open_crash: Option<OpenCrash>,
    origins: BTreeMap<Origin, usize>,
    subsystems: BTreeMap<Arc<str>, usize>,
    last_crash: Option<u64>,
    crashes: usize,
}

impl Default for Log {
    fn default() -> Self {
        Log::new(DEFAULT_CAPACITY)
    }
}

impl Log {
    pub fn new(capacity: usize) -> Log {
        Log {
            entries: VecDeque::new(),
            first_id: 0,
            total_lines: 0,
            capacity,
            clocks: Clocks::default(),
            last_kind: None,
            open_crash: None,
            origins: BTreeMap::new(),
            subsystems: BTreeMap::new(),
            last_crash: None,
            crashes: 0,
        }
    }

    /// The id of the oldest entry kept
    pub fn first_id(&self) -> u64 {
        self.first_id
    }

    /// One past the id of the newest entry
    pub fn end_id(&self) -> u64 {
        self.first_id + self.entries.len() as u64
    }

    pub fn entry(&self, id: u64) -> Option<&Entry> {
        self.entries
            .get(usize::try_from(id.checked_sub(self.first_id)?).ok()?)
    }

    pub fn total_lines(&self) -> usize {
        self.total_lines
    }

    /// Each origin seen and how many lines it wrote
    pub fn origins(&self) -> &BTreeMap<Origin, usize> {
        &self.origins
    }

    pub fn subsystems(&self) -> &BTreeMap<Arc<str>, usize> {
        &self.subsystems
    }

    /// The id of the last crash report still kept
    pub fn last_crash(&self) -> Option<u64> {
        self.last_crash.filter(|&id| id >= self.first_id)
    }

    /// Crash reports found since the log started
    pub fn crashes(&self) -> usize {
        self.crashes
    }

    pub fn push(&mut self, lines: Vec<Line>) -> Change {
        // The entry that was last may take more lines
        let first_changed = self.end_id().saturating_sub(1);

        for line in lines {
            self.add(line);
        }

        self.evict();
        Change {
            first_changed: first_changed.max(self.first_id),
        }
    }

    fn add(&mut self, mut line: Line) {
        if let Some(uptime) = line.uptime {
            line.wall = self.clocks.wall(uptime, line.receive);
        }

        *self.origins.entry(line.origin.clone()).or_default() += 1;

        if let Some(subsystem) = &line.subsystem {
            *self.subsystems.entry(subsystem.clone()).or_default() += 1;
        }

        self.total_lines += 1;

        if self.add_to_crash(&line) {
            return;
        }

        if is_crash_cause(&line.text) || line.message().contains(CRASH_END) {
            self.start_crash(line);
            return;
        }

        let kind = Kind::of(&line);

        match self.entries.back_mut() {
            Some(last) if !last.crash && self.last_kind.as_ref() == Some(&kind) => {
                last.lines.push(line);
            }
            _ => {
                self.entries.push_back(Entry {
                    lines: vec![line],
                    crash: false,
                });
                self.last_kind = Some(kind);
            }
        }
    }

    fn start_crash(&mut self, line: Line) {
        let ended = line.message().contains(CRASH_END);
        self.last_crash = Some(self.end_id());
        self.crashes += 1;
        self.entries.push_back(Entry {
            lines: vec![line],
            crash: true,
        });

        self.last_kind = None;

        self.open_crash = Some(OpenCrash {
            ended,
            lines_after_end: 0,
        });
    }

    /// Adds the line to the crash report being read; false when the report ended before this line
    fn add_to_crash(&mut self, line: &Line) -> bool {
        let Some(open) = &mut self.open_crash else {
            return false;
        };

        let Some(report) = self.entries.back_mut() else {
            self.open_crash = None;
            return false;
        };

        if line.origin == Origin::Toolkit || line.text.contains(SYSTEM_LOG_START) {
            self.open_crash = None;
            return false;
        }

        report.lines.push(line.clone());

        if line.message().contains(CRASH_END) {
            open.ended = true;
        } else if open.ended {
            open.lines_after_end += 1;
        }

        if line.message().contains(CRASH_COUNT)
            || open.lines_after_end >= CRASH_LINES_AFTER_END
            || report.lines.len() >= MAX_CRASH_LINES
        {
            self.open_crash = None;
        }

        true
    }

    fn evict(&mut self) {
        while self.total_lines > self.capacity && self.entries.len() > 1 {
            if let Some(entry) = self.entries.pop_front() {
                self.total_lines -= entry.count();
                self.first_id += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{Parser, Source};
    use crate::time::Time;

    fn lines(raw: &str) -> Vec<Line> {
        Parser::new().parse(Source::Syslog, Time::from_seconds(0), raw)
    }

    fn log_of(raw: &str) -> Log {
        let mut log = Log::default();
        log.push(lines(raw));
        log
    }

    #[test]
    fn numbers_do_not_make_lines_differ() {
        assert_eq!(
            shape("Pre=F200. S=0F800000 A=00007880 P=1050776C *(1050776C)=HI(FF300114) FF30"),
            "Pre=#. S=# A=# P=# *(#)=HI(#) #"
        );
        assert_eq!(
            shape("Added 3 threads at 0x4C606540"),
            "Added # threads at #"
        );
        assert_eq!(shape("face decade bad"), "face decade bad");
        assert_eq!(shape("naïve 12"), "naïve #");
    }

    #[test]
    fn repeats_of_one_kind_become_one_entry_with_a_count() {
        let log = log_of(
            "00;00;10;447: Pre=F200. S=0F800000 A=00007880\n\
             00;00;10;448: Pre=F201. S=0F800000 A=00007884\n\
             00;00;10;449: Pre=F202. S=0F800000 A=00007888\n\
             00;00;10;450: ProcUI: other\n\
             00;00;10;451: Pre=F200. S=0F800000 A=00007880\n",
        );

        assert_eq!(log.end_id(), 3);
        assert_eq!(log.entry(0).unwrap().count(), 3);
        assert_eq!(log.entry(1).unwrap().count(), 1);
        assert_eq!(log.entry(2).unwrap().count(), 1);
        assert_eq!(log.total_lines(), 5);
        let group = log.entry(0).unwrap();
        assert_eq!(group.first().uptime.unwrap().millis, 10_447);
        assert_eq!(group.last().uptime.unwrap().millis, 10_449);
    }

    #[test]
    fn the_same_text_from_another_origin_or_subsystem_is_not_a_repeat() {
        let log = log_of(
            "00;00;10;447: MCP: same 1\n\
             00;00;10;448: FSA: same 2\n\
             00:00:10:449: FSA: same 3\n",
        );
        assert_eq!(log.end_id(), 3);
    }

    #[test]
    fn the_new_clock_gives_each_line_a_wall_time() {
        let mut log = Log::default();
        let mut parsed = lines("00;00;10;000: a\n00;00;40;000: b");
        parsed[0].receive = Time::parse("10:00:00").unwrap();
        parsed[1].receive = Time::parse("10:00:30").unwrap();
        log.push(parsed);
        assert_eq!(log.entry(1).unwrap().first().wall.to_string(), "10:00:30");
    }

    fn crash_report() -> String {
        let mut text = String::from("00;41;47;063: \n");
        let fault = "Core0: Instruction at 0x022B4E00 (from SRR0) invalid access of 0x00000004 (value from DAR)\n";
        text.push_str(fault);
        text.push_str(
            "00;41;47;063: \n--Proc15-Core0--------- OSContext 0x1DFD2358 --------------------\n",
        );
        text.push_str("00;41;47;063: tag1  = 0x4F53436F (expecting 0x4F53436F)\n");
        let registers = "00;41;47;074: r0   = 0x022b4e00 (      36392448)  r16  = 0x18bd6eb0 (     415067824)\n";
        text.push_str(registers);
        text.push_str("00;41;47;223: 0x1e1dcf48:   0x1e1dcfc0    0x022b4e00 program|main+0x314\n");
        text.push_str(
            "00;41;47;353: \n00;41;48;595: KiCblRegisterBlocks() completed with status 0:-4.\n",
        );

        text.push_str("00:41:48:799: COS encountered unrecoverable error...\n");
        text.push_str("Pending Resource Request for COS processes...\n");
        text.push_str("00:41:53:806: MCP: life time number of fatal errors - 314\n");
        text.push_str("00:41:53:808: MCP: storing current logs\n");
        text
    }

    #[test]
    fn a_crash_report_is_one_entry_up_to_the_fatal_error_count() {
        let mut raw = String::from("00;41;40;000: ProcUI: before\n");
        raw.push_str(&crash_report());
        let log = log_of(&raw);

        assert_eq!(log.end_id(), 3);

        let report = log.entry(1).unwrap();
        assert!(report.crash);
        assert_eq!(report.level(), Level::Error);
        assert!(report.first().text.starts_with("Core0: Instruction"));
        assert!(report.last().text.contains("life time number"));
        assert_eq!(log.crashes(), 1);
        assert_eq!(log.last_crash(), Some(1));
        assert!(!log.entry(2).unwrap().crash);
    }

    #[test]
    fn a_crash_report_reads_back_as_syslog_text() {
        let log = log_of(&crash_report());
        let text = log.entry(0).unwrap().syslog_text();
        assert!(text.contains("00:41:48:799: COS encountered unrecoverable error..."));
        assert!(text.contains("00:41:53:806: MCP: life time number of fatal errors - 314"));
    }

    #[test]
    fn a_report_without_a_cause_line_starts_at_the_fatal_error() {
        let log = log_of(
            "00:41:48:799: COS encountered unrecoverable error...\n\
             00:41:53:806: MCP: life time number of fatal errors - 5\n\
             00:41:53:808: MCP: next\n",
        );

        assert_eq!(log.end_id(), 2);
        assert_eq!(log.entry(0).unwrap().count(), 2);
    }

    #[test]
    fn a_report_ends_a_few_lines_after_the_fatal_error_when_there_is_no_count() {
        let mut raw = String::from("Core1: Instruction at 0x1 (from SRR0) invalid access of 0x0\n");
        raw.push_str("00:41:48:799: COS encountered unrecoverable error...\n");

        for number in 0..30 {
            raw.push_str(&format!("00:41:49:{number:03}: MCP: line {number}\n"));
        }

        let log = log_of(&raw);
        let report = log.entry(0).unwrap();
        assert_eq!(report.count(), 2 + CRASH_LINES_AFTER_END);
        assert!(log.end_id() > 1);
    }

    #[test]
    fn a_new_connection_ends_an_open_report() {
        let mut log = Log::default();
        log.push(lines(
            "Core1: Instruction at 0x1 (from SRR0) invalid access of 0x0",
        ));

        log.push(vec![Line::note(Time::from_seconds(0), "disconnected")]);
        assert_eq!(log.end_id(), 2);
        assert!(log.entry(0).unwrap().crash);
        assert!(!log.entry(1).unwrap().crash);
    }

    #[test]
    fn push_says_which_entries_changed() {
        let mut log = Log::default();
        assert_eq!(log.push(lines("00;00;01;000: MCP: a 1")).first_changed, 0);
        // joins the entry that was last
        assert_eq!(log.push(lines("00;00;01;001: MCP: a 2")).first_changed, 0);
        assert_eq!(log.push(lines("00;00;01;002: MCP: b")).first_changed, 0);
        assert_eq!(log.push(lines("00;00;01;003: MCP: c")).first_changed, 1);
        assert_eq!(log.entry(0).unwrap().count(), 2);
    }

    #[test]
    fn the_oldest_entries_leave_when_the_log_is_full() {
        let mut log = Log::new(10);

        for number in 0..30 {
            log.push(lines(&format!(
                "00;00;01;000: MCP: line {number} text{number:x}z"
            )));
        }

        assert!(log.total_lines() <= 10);
        assert!(log.first_id() > 0);
        assert!(log.entry(0).is_none());
        let newest = log.entry(log.end_id() - 1).unwrap();
        assert!(newest.first().text.contains("line 29"));
    }

    #[test]
    fn origins_and_subsystems_are_counted() {
        let log = log_of(
            "00;00;01;000: MCP: a\n00:00:01:000: FSA: b\n00:00:01:001: FSA: c\n\
             00;00;01;002: [(M)m][f.c] go@L0001: ##INFO ## x\n",
        );

        assert_eq!(log.origins()[&Origin::Iosu], 2);
        assert_eq!(log.origins()[&Origin::Aroma("m".into())], 1);
        assert_eq!(log.subsystems()["FSA"], 2);
        assert_eq!(log.subsystems()["f.c"], 1);
    }
}
