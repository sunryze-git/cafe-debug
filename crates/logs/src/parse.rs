//! Raw syslog and program log text into [`Line`]s

use crate::line::{AnsiColor, Level, Line, Origin, Span};
use crate::time::{Time, Uptime};

/// `00;00;57;992:`
const UPTIME_LENGTH: usize = 13;
const MAX_TAG_LENGTH: usize = 20;
const TAB_WIDTH: usize = 4;
/// Words before a colon that are a level, not a subsystem
const LEVEL_WORDS: [&str; 7] = [
    "error", "warning", "warn", "info", "debug", "fatal", "trace",
];
/// The word after a subsystem that says how serious a line is: `UHS0 Trace:`
const TAG_QUALIFIERS: [&str; 5] = ["Trace", "Info", "Error", "Warning", "Debug"];
/// Name of Aroma's own lines, which no module wrote
const AROMA_LOADER: &str = "aroma";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Syslog,
    Program,
}

/// Parses lines in the order they arrive: a syslog line without an uptime belongs to the origin of the
/// line before it
pub struct Parser {
    console: Origin,
}

impl Default for Parser {
    fn default() -> Self {
        Parser::new()
    }
}

impl Parser {
    pub fn new() -> Parser {
        Parser {
            console: Origin::PowerPc,
        }
    }

    /// The lines in `raw`, which may be several glued together or have none to show
    pub fn parse(&mut self, source: Source, receive: Time, raw: &str) -> Vec<Line> {
        raw.split(['\r', '\n'])
            .flat_map(|piece| match source {
                Source::Syslog => split_at_prefixes(piece),
                Source::Program => vec![(None, piece)],
            })
            .filter_map(|(uptime, text)| self.line(source, receive, uptime, text))
            .collect()
    }

    /// A line of a log file the receiver wrote: `HH:MM:SS <line>`. The notes the receiver adds are
    /// toolkit lines.
    pub fn parse_file_line(&mut self, source: Source, line: &str) -> Vec<Line> {
        let Some((receive, text)) = split_receive_time(line) else {
            return Vec::new();
        };
        self.parse_recorded(source, receive, text)
    }

    /// A line as the receiver got it, or a note of the receiver (`==== connected from 192.168.1.20 ====`)
    pub fn parse_recorded(&mut self, source: Source, receive: Time, text: &str) -> Vec<Line> {
        match note_text(text) {
            Some(note) => vec![Line::note(receive, &note_phrase(note))],
            None => self.parse(source, receive, text),
        }
    }

    fn line(
        &mut self,
        source: Source,
        receive: Time,
        uptime: Option<Uptime>,
        raw: &str,
    ) -> Option<Line> {
        let (mut text, mut spans) = strip_ansi(raw);
        text.truncate(text.trim_end().len());
        if text.trim().is_empty() {
            return None;
        }

        spans.retain_mut(|span| {
            span.range.end = span.range.end.min(text.len());
            span.range.start < span.range.end
        });

        if let Some(uptime) = uptime {
            self.console = if uptime.powerpc {
                Origin::PowerPc
            } else {
                Origin::Iosu
            };
        }

        let mut line = Line {
            receive,
            wall: receive,
            uptime,
            origin: Origin::Program,
            subsystem: None,
            level: Level::Info,
            text: String::new(),
            function: None,
            body: 0,
            spans: Vec::new(),
        };
        let mut marker_level = None;

        if source == Source::Syslog {
            line.origin = self.console.clone();
        }

        if let Some(module) = parse_module(&text) {
            line.origin = Origin::Aroma(module.name.into());
            line.subsystem = Some(module.file.into());
            line.function = Some(module.function.into());
            let message_start = module.message_start;

            if let Some(marker) = find_marker(&text, message_start) {
                remove_range(&mut text, &mut spans, marker.range.clone());
                marker_level = Some(marker.level);
            }

            let spaces = text[message_start..].len() - text[message_start..].trim_start().len();
            remove_range(&mut text, &mut spans, 0..message_start + spaces);
        } else if source == Source::Syslog
            && let Some(tag) = parse_tag(&text)
        {
            line.subsystem = Some(tag.name.into());
            line.body = tag.body;
            marker_level = tag.level;
        }

        line.level = marker_level.unwrap_or_else(|| level_of(&text, line.body, &spans));
        line.text = text;
        line.spans = spans;

        Some(line)
    }
}

fn is_uptime(bytes: &[u8]) -> bool {
    bytes.len() >= UPTIME_LENGTH
        && [0, 1, 3, 4, 6, 7, 9, 10, 11]
            .iter()
            .all(|&i| bytes[i].is_ascii_digit())
        && [2, 5, 8].iter().all(|&i| matches!(bytes[i], b';' | b':'))
        && bytes[12] == b':'
}

fn read_uptime(bytes: &[u8]) -> Uptime {
    let number = |start: usize, length: usize| {
        bytes[start..start + length]
            .iter()
            .fold(0u32, |total, digit| total * 10 + u32::from(digit - b'0'))
    };

    Uptime {
        millis: ((number(0, 2) * 60 + number(3, 2)) * 60 + number(6, 2)) * 1000 + number(9, 3),
        powerpc: bytes[2] == b';',
    }
}

/// Cuts a line where another uptime prefix begins, and takes the prefix off each piece
fn split_at_prefixes(segment: &str) -> Vec<(Option<Uptime>, &str)> {
    let bytes = segment.as_bytes();
    let mut starts: Vec<usize> = (1..bytes.len())
        .filter(|&i| segment.is_char_boundary(i) && is_uptime(&bytes[i..]))
        .collect();
    starts.insert(0, 0);
    starts.push(bytes.len());
    starts
        .windows(2)
        .map(|bounds| strip_prefix(&segment[bounds[0]..bounds[1]]))
        .collect()
}

fn strip_prefix(piece: &str) -> (Option<Uptime>, &str) {
    let bytes = piece.as_bytes();

    if !is_uptime(bytes) {
        return (None, piece);
    }

    let skip = if bytes.get(UPTIME_LENGTH) == Some(&b' ') {
        UPTIME_LENGTH + 1
    } else {
        UPTIME_LENGTH
    };

    (Some(read_uptime(bytes)), &piece[skip..])
}

/// `20:00:14 text` into the time and the text
fn split_receive_time(line: &str) -> Option<(Time, &str)> {
    let time = Time::parse(line.get(..8)?)?;
    let rest = line.get(8..)?;
    Some((time, rest.strip_prefix(' ').unwrap_or(rest)))
}

/// The words of a note the receiver wrote: `==== connected from 192.168.1.20 ====`
fn note_text(text: &str) -> Option<&str> {
    text.strip_prefix("==== ")?.strip_suffix(" ====")
}

/// A note of the log files as the view shows it, a short phrase without colons
pub(crate) fn note_phrase(note: &str) -> String {
    if let Some(peer) = note.strip_prefix("connected from ") {
        format!("Connected from {peer}")
    } else if note == "disconnected" {
        "Disconnected".to_string()
    } else if let Some(command) = note.strip_prefix("command sent: ") {
        format!("Command {command} sent")
    } else if let Some(command) = note.strip_prefix("command dropped, not connected: ") {
        format!("Command {command} dropped")
    } else if note.starts_with("connection error: ") {
        "Connection ended".to_string()
    } else {
        note.to_string()
    }
}

/// `raw` without escape sequences and control characters
pub fn plain_text(raw: &str) -> String {
    strip_ansi(raw).0
}

/// The text without escape sequences and control characters, and the stretches the console coloured
fn strip_ansi(raw: &str) -> (String, Vec<Span>) {
    let mut text = String::with_capacity(raw.len());
    let mut spans = Vec::new();
    let mut color: Option<AnsiColor> = None;
    let mut span_start = 0;
    let mut characters = raw.chars().peekable();

    let mut close_span = |text: &String, start: usize, color: Option<AnsiColor>| {
        if let Some(color) = color
            && text.len() > start
        {
            spans.push(Span {
                range: start..text.len(),
                color,
            });
        }
    };

    while let Some(character) = characters.next() {
        match character {
            '\u{1b}' => {
                if characters.peek() != Some(&'[') {
                    continue;
                }
                characters.next();

                let mut parameters = String::new();
                let mut last = None;
                for next in characters.by_ref() {
                    if ('@'..='~').contains(&next) {
                        last = Some(next);
                        break;
                    }
                    parameters.push(next);
                }

                if last == Some('m') {
                    let next_color = apply_sgr(&parameters, color);
                    if next_color != color {
                        close_span(&text, span_start, color);
                        color = next_color;
                        span_start = text.len();
                    }
                }
            }
            '\t' => text.push_str(&" ".repeat(TAB_WIDTH)),
            character if character.is_control() => {}
            character => text.push(character),
        }
    }

    close_span(&text, span_start, color);
    (text, spans)
}

/// The colour after a select graphic rendition sequence
fn apply_sgr(parameters: &str, mut color: Option<AnsiColor>) -> Option<AnsiColor> {
    let mut numbers = parameters
        .split(';')
        .map(|number| number.parse::<u32>().unwrap_or(0));
    if parameters.is_empty() {
        return None;
    }

    while let Some(number) = numbers.next() {
        match number {
            0 | 39 => color = None,
            30..=37 => color = ansi_color(number - 30),
            90..=97 => color = ansi_color(number - 90),
            38 | 48 => {
                let skipped = match numbers.next() {
                    Some(5) => 1,
                    Some(2) => 3,
                    _ => 0,
                };

                for _ in 0..skipped {
                    numbers.next();
                }
            }
            _ => {}
        }
    }

    color
}

fn ansi_color(index: u32) -> Option<AnsiColor> {
    Some(match index {
        0 => AnsiColor::Black,
        1 => AnsiColor::Red,
        2 => AnsiColor::Green,
        3 => AnsiColor::Yellow,
        4 => AnsiColor::Blue,
        5 => AnsiColor::Magenta,
        6 => AnsiColor::Cyan,
        7 => AnsiColor::White,
        _ => return None,
    })
}

/// Takes `range` out of the text and moves the spans with it
fn remove_range(text: &mut String, spans: &mut Vec<Span>, range: std::ops::Range<usize>) {
    let removed = range.len();
    text.replace_range(range.clone(), "");

    let moved = |position: usize| {
        if position <= range.start {
            position
        } else if position >= range.end {
            position - removed
        } else {
            range.start
        }
    };

    spans.retain_mut(|span| {
        span.range = moved(span.range.start)..moved(span.range.end);
        !span.range.is_empty()
    });
}

struct Module<'a> {
    name: &'a str,
    file: &'a str,
    /// `function@L0012`
    function: &'a str,
    /// Where the text after `function@L0012:` starts
    message_start: usize,
}

/// `[(M)name][file] function@L0012: text`, and Aroma's own `[file] function@L0012: text`
fn parse_module(text: &str) -> Option<Module<'_>> {
    let rest = text.strip_prefix('[')?;
    let (first, after_first) = rest.split_once(']')?;

    let (name, file, after) = match first.strip_prefix("(M)") {
        Some(name) => {
            let (file, after) = after_first.strip_prefix('[')?.split_once(']')?;
            (name.trim(), file.trim(), after)
        }
        None => (AROMA_LOADER, first.trim(), after_first),
    };

    let token = after.split_whitespace().next()?;
    let (_, line) = token.rsplit_once("@L")?;
    let digits = line.strip_suffix(':')?;

    if file.is_empty() || digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    let token_start = text.len() - after.trim_start().len();
    Some(Module {
        name,
        file,
        function: &token[..token.len() - 1],
        message_start: token_start + token.len(),
    })
}

struct Marker {
    range: std::ops::Range<usize>,
    level: Level,
}

/// Aroma's level marker after the function name: `## INFO##`, `##WARN ##`, `##ERROR##`
fn find_marker(text: &str, from: usize) -> Option<Marker> {
    let start = from + text[from..].find("##")?;
    let end = start + 2 + text[start + 2..].find("##")?;
    let word = text[start + 2..end].trim();

    let level = match word {
        "INFO" | "DEBUG" => Level::Info,
        "WARN" => Level::Warning,
        "ERROR" => Level::Error,
        _ => return None,
    };

    let after = end + 2;

    let range_end = if text[after..].starts_with(' ') {
        after + 1
    } else {
        after
    };

    Some(Marker {
        range: start..range_end,
        level,
    })
}

struct Tag<'a> {
    name: &'a str,
    body: usize,
    /// The level the tag itself carries: `UHS0 Error:`
    level: Option<Level>,
}

fn is_tag_word(word: &str) -> bool {
    (2..=MAX_TAG_LENGTH).contains(&word.len())
        && word.starts_with(|first: char| first.is_ascii_uppercase())
        && word
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && !LEVEL_WORDS.contains(&word.to_ascii_lowercase().as_str())
}

/// `MCP: text`, `UHS0 Trace: text`, `DIAG:text` and `VPADInit()`: the subsystem a line starts with
fn parse_tag(text: &str) -> Option<Tag<'_>> {
    let start = text.len() - text.trim_start().len();
    let rest = &text[start..];
    let word_end = rest
        .find(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .unwrap_or(rest.len());
    let word = &rest[..word_end];

    if !is_tag_word(word) {
        return None;
    }

    let after_word = &rest[word_end..];

    if after_word.starts_with("()") {
        return Some(Tag {
            name: word,
            body: start,
            level: None,
        });
    }

    let (qualifier, after_qualifier) = match after_word.strip_prefix(' ') {
        Some(after_space) => {
            let qualifier_end = after_space
                .find(|character: char| !character.is_ascii_alphabetic())
                .unwrap_or(after_space.len());
            let qualifier = &after_space[..qualifier_end];
            if !TAG_QUALIFIERS.contains(&qualifier) {
                return None;
            }
            (Some(qualifier), &after_space[qualifier_end..])
        }
        None => (None, after_word),
    };

    let after_colon = after_qualifier.strip_prefix(':')?;
    let consumed = text.len() - after_colon.len();
    let body = consumed + usize::from(after_colon.starts_with(' '));
    Some(Tag {
        name: word,
        body,
        level: match qualifier {
            Some("Error") => Some(Level::Error),
            Some("Warning") => Some(Level::Warning),
            _ => None,
        },
    })
}

/// The cause line of a crash report: `Core1: Instruction at ...`
pub(crate) fn is_crash_cause(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() > 7 && bytes.starts_with(b"Core") && bytes[4].is_ascii_digit() && bytes[5] == b':'
}

fn level_of(text: &str, body: usize, spans: &[Span]) -> Level {
    let message = &text[body..];
    let trimmed = message.trim_start();
    if starts_with_ignore_case(trimmed, "error:")
        || message.contains("unrecoverable error")
        || is_crash_cause(text)
    {
        return Level::Error;
    }

    if message.contains("WARNING")
        || starts_with_ignore_case(trimmed, "warning:")
        || starts_with_ignore_case(trimmed, "warn:")
    {
        return Level::Warning;
    }

    match spans.first().map(|span| span.color) {
        Some(AnsiColor::Red) => Level::Error,
        Some(AnsiColor::Yellow) => Level::Warning,
        _ => Level::Info,
    }
}

fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> Time {
        Time::from_seconds(0)
    }

    fn parse(source: Source, raw: &str) -> Vec<Line> {
        Parser::new().parse(source, now(), raw)
    }

    fn syslog(raw: &str) -> Vec<Line> {
        parse(Source::Syslog, raw)
    }

    fn only(raw: &str) -> Line {
        let mut lines = syslog(raw);
        assert_eq!(lines.len(), 1, "{lines:?}");
        lines.remove(0)
    }

    #[test]
    fn a_powerpc_line_has_its_uptime_and_origin() {
        let line = only("00;00;57;992: ProcUI: Releasing foreground");
        assert_eq!(line.origin, Origin::PowerPc);
        assert_eq!(
            line.uptime,
            Some(Uptime {
                millis: 57_992,
                powerpc: true
            })
        );

        assert_eq!(line.subsystem.as_deref(), Some("ProcUI"));
        assert_eq!(line.message(), "Releasing foreground");
        assert_eq!(line.level, Level::Info);
    }

    #[test]
    fn an_iosu_line_is_written_with_colons() {
        let line = only("00:00:58:350: MCP: PID 7 requested to enable power transitions");
        assert_eq!(line.origin, Origin::Iosu);
        assert_eq!(line.uptime.unwrap().millis, 58_350);
        assert!(!line.uptime.unwrap().powerpc);
        assert_eq!(line.subsystem.as_deref(), Some("MCP"));
    }

    #[test]
    fn a_qualifier_after_the_subsystem_is_not_part_of_its_name() {
        let line = only("00:00:00:256: UHS0 Trace: DevFsm: Creating device");
        assert_eq!(line.subsystem.as_deref(), Some("UHS0"));
        assert_eq!(line.message(), "DevFsm: Creating device");
        let error = only("00:00:11:554: UHS0 Error: file x.c, line 3, status 3");
        assert_eq!(error.subsystem.as_deref(), Some("UHS0"));
        assert_eq!(error.level, Level::Error);
    }

    #[test]
    fn a_tag_without_a_space_after_the_colon() {
        let line = only("00;00;12;000: DIAG:Result PrepareTitle(0x1) done");
        assert_eq!(line.subsystem.as_deref(), Some("DIAG"));
        assert_eq!(line.message(), "Result PrepareTitle(0x1) done");
    }

    #[test]
    fn a_function_call_is_a_subsystem_and_stays_in_the_text() {
        let line = only("00;00;12;000: KiCblRegisterBlocks() completed with status 0:-4.");
        assert_eq!(line.subsystem.as_deref(), Some("KiCblRegisterBlocks"));
        assert_eq!(
            line.message(),
            "KiCblRegisterBlocks() completed with status 0:-4."
        );
    }

    #[test]
    fn sentences_and_level_words_are_not_subsystems() {
        assert_eq!(
            only("00;00;06;196: UserMode OS library build date: Feb 4").subsystem,
            None
        );
        assert_eq!(only("00;00;06;196: __AppFlags: 0x00000200").subsystem, None);
        assert_eq!(
            only("00;00;06;196: Error: Could not load RPL").subsystem,
            None
        );
        assert_eq!(
            only("00;00;06;196: INFO: nn::ipc avoided busy close").subsystem,
            None
        );
        assert_eq!(only("00;00;06;196: x(15, 1)\"INPT\" 0 ms").subsystem, None);
    }

    #[test]
    fn glued_lines_are_split_at_each_prefix() {
        let lines = syslog(
            "FSA: It should be 64-byte aligned.00:00:23:682: FSA: *WARNING!* buffer\
             00;00;23;700: ProcUI: next",
        );

        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].uptime, None);
        assert_eq!(lines[0].subsystem.as_deref(), Some("FSA"));
        assert_eq!(lines[1].origin, Origin::Iosu);
        assert_eq!(lines[1].level, Level::Warning);
        assert_eq!(lines[2].origin, Origin::PowerPc);
        assert_eq!(lines[2].uptime.unwrap().millis, 23_700);
    }

    #[test]
    fn carriage_returns_and_newlines_end_lines() {
        let lines = syslog("00;00;01;000: one\r00;00;01;001: two\n\n00;00;01;002: three\r\n");
        let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["one", "two", "three"]);
    }

    #[test]
    fn a_line_without_a_prefix_belongs_to_the_line_before_it() {
        let mut parser = Parser::new();
        parser.parse(Source::Syslog, now(), "00:00:58:350: MCP: hello");
        let lines = parser.parse(Source::Syslog, now(), "continued text");
        assert_eq!(lines[0].origin, Origin::Iosu);
        assert_eq!(lines[0].uptime, None);
    }

    #[test]
    fn empty_lines_and_empty_prefixes_are_dropped() {
        assert!(syslog("00;41;47;063: ").is_empty());
        assert!(syslog("   \r\n").is_empty());
    }

    #[test]
    fn an_aroma_module_line_has_its_name_file_and_level() {
        let line = only(
            "00;00;13;429: \u{1b}[33m[(M)  content_redirect][    FSAReplacements.cpp]        \
             processFSAShimInThread@L0053: ##WARN ## Threads are not running yet\u{1b}[0m",
        );

        assert_eq!(line.origin, Origin::Aroma("content_redirect".into()));
        assert_eq!(line.subsystem.as_deref(), Some("FSAReplacements.cpp"));
        assert_eq!(line.level, Level::Warning);
        assert_eq!(
            line.function.as_deref(),
            Some("processFSAShimInThread@L0053")
        );
        assert_eq!(line.message(), "Threads are not running yet");
        assert_eq!(line.text, "Threads are not running yet");
    }

    #[test]
    fn module_lines_of_the_program_log_are_modules_too() {
        let lines = parse(
            Source::Program,
            "[(M)             Inkay][  game_peertopeer.cpp]   generic_patch@L0062: ##WARN ## Patched it",
        );

        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].origin, Origin::Aroma("Inkay".into()));
        assert_eq!(lines[0].subsystem.as_deref(), Some("game_peertopeer.cpp"));
        assert_eq!(lines[0].function.as_deref(), Some("generic_patch@L0062"));
        assert_eq!(lines[0].text, "Patched it");
        assert_eq!(lines[0].level, Level::Warning);
    }

    #[test]
    fn module_markers_of_each_level() {
        let info = only("00;00;14;926: [(M)splash][main.cpp]   main@L0012: ## INFO## Running");
        assert_eq!(info.level, Level::Info);
        assert_eq!(info.message(), "Running");
        let info_after =
            only("00;00;14;926: [(M)splash][main.cpp]   main@L0012: ##INFO ## Running");
        assert_eq!(info_after.message(), "Running");
        let error = only("00;00;14;926: [(M)splash][main.cpp]   main@L0012: ##ERROR## Failed");
        assert_eq!(error.level, Level::Error);
    }

    #[test]
    fn aroma_lines_without_a_module_belong_to_aroma() {
        let line = only("[    main.cpp]    main@L0087: We need the kernel exploit");
        assert_eq!(line.origin, Origin::Aroma("aroma".into()));
        assert_eq!(line.subsystem.as_deref(), Some("main.cpp"));
    }

    #[test]
    fn brackets_without_a_function_are_not_a_module() {
        let line = only("00:00:11:000: [         mcp_loader.c]            MCP_Load: text");
        assert_eq!(line.origin, Origin::Iosu);
    }

    #[test]
    fn colour_spans_keep_their_place_in_the_stripped_text() {
        let line = only("00;00;01;000: plain \u{1b}[31mred\u{1b}[0m and \u{1b}[36mcyan\u{1b}[0m");
        assert_eq!(line.text, "plain red and cyan");
        assert_eq!(
            line.spans,
            [
                Span {
                    range: 6..9,
                    color: AnsiColor::Red
                },
                Span {
                    range: 14..18,
                    color: AnsiColor::Cyan
                }
            ]
        );
    }

    #[test]
    fn spans_follow_a_removed_marker() {
        let line = only("00;00;01;000: \u{1b}[36m[(M)m][f.c] go@L0001: ##INFO ## text\u{1b}[0m");
        assert_eq!(line.text, "text");
        assert_eq!(line.spans.len(), 1);
        assert_eq!(line.spans[0].range, 0..line.text.len());
    }

    #[test]
    fn other_escape_sequences_and_control_characters_are_dropped() {
        let line = only("00;00;01;000: a\u{1b}[2Kb\tc\u{7}d\u{1b}[38;5;31mE\u{1b}[0m");
        assert_eq!(line.text, "ab    cdE");
        assert!(line.spans.is_empty());
    }

    #[test]
    fn levels_come_from_the_markers_of_the_console() {
        assert_eq!(
            only("00;00;11;000: !!WARNING - main() exited with an active thread").level,
            Level::Warning
        );
        assert_eq!(
            only("00:00:20:032: FSA: *WARNING!* Data buffer is not aligned").level,
            Level::Warning
        );
        assert_eq!(
            only("00;00;11;642: Error: Could not load acquired RPL").level,
            Level::Error
        );
        assert_eq!(
            only("00:41:48:799: COS encountered unrecoverable error...").level,
            Level::Error
        );
        assert_eq!(
            only("Core1: Instruction at 0x0C000284 (from SRR0) invalid access of 0x00000000").level,
            Level::Error
        );
        assert_eq!(
            only("00;00;11;000: Core 1 Complete, MSR 0x2000").level,
            Level::Info
        );
    }

    #[test]
    fn a_colour_sets_the_level_when_the_text_does_not() {
        assert_eq!(
            only("00;00;01;000: \u{1b}[31mbad\u{1b}[0m").level,
            Level::Error
        );
        assert_eq!(
            only("00;00;01;000: \u{1b}[33mcareful\u{1b}[0m").level,
            Level::Warning
        );
        assert_eq!(
            only("00;00;01;000: \u{1b}[36mfine\u{1b}[0m").level,
            Level::Info
        );
    }

    #[test]
    fn program_lines_are_one_line_each_without_syslog_rules() {
        let lines = parse(
            Source::Program,
            "Error: no texture\n[Info] 00:00:01:000: MCP: x",
        );

        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|line| line.origin == Origin::Program));
        assert_eq!(lines[0].level, Level::Error);
        assert_eq!(lines[1].subsystem, None);
    }

    #[test]
    fn file_lines_carry_the_receive_time() {
        let mut parser = Parser::new();
        let lines = parser.parse_file_line(Source::Syslog, "20:00:14 00;41;47;063: ProcUI: x");
        assert_eq!(lines[0].receive.to_string(), "20:00:14");
        assert_eq!(lines[0].subsystem.as_deref(), Some("ProcUI"));
        assert!(parser.parse_file_line(Source::Syslog, "garbage").is_empty());
    }

    #[test]
    fn notes_of_the_receiver_are_toolkit_lines() {
        let mut parser = Parser::new();
        let lines = parser.parse_file_line(
            Source::Syslog,
            "16:21:13 ==== connected from 192.168.1.20 ====",
        );

        assert_eq!(lines[0].origin, Origin::Toolkit);
        assert_eq!(lines[0].text, "Connected from 192.168.1.20");
        let console =
            parser.parse_file_line(Source::Syslog, "16:21:13 00;00;22;408: ==== sysapp ====");
        assert_eq!(console[0].origin, Origin::PowerPc);
    }

    #[test]
    fn notes_read_as_short_phrases() {
        assert_eq!(note_phrase("disconnected"), "Disconnected");
        assert_eq!(
            note_phrase("command sent: cos threads"),
            "Command cos threads sent"
        );
        assert_eq!(
            note_phrase("command dropped, not connected: ls"),
            "Command ls dropped"
        );
        assert_eq!(
            note_phrase("connection error: Connection timed out (os error 110)"),
            "Connection ended"
        );
        assert_eq!(note_phrase("something else"), "something else");
    }

    #[test]
    fn crash_cause_lines() {
        assert!(is_crash_cause("Core0: Instruction at 0x1 (from SRR0)"));
        assert!(!is_crash_cause("  Core 0 Complete"));
        assert!(!is_crash_cause("Core0"));
    }
}
