//! Reads the kernel's crash report out of the syslog text, as `console/agent/render.c` does for the crash screen

use crate::demangle::demangle;
use crate::lines::{self, Line};
use crate::report::{Frame, Kind, Report};

const MARKER: &str = "COS encountered unrecoverable";
const CRASH_COUNT_PREFIX: &str = "MCP: life time number of fatal errors - ";
const INVALID_ACCESS: &str = "invalid access of 0x";
const ILLEGAL_INSTRUCTION: &str = "Illegal instruction/operation at or around 0x";
const LOG_LINES: usize = 12;
const NOISE_PREFIXES: [&str; 3] = ["KiCbl", "Pending", "INFO"];

impl Report {
    /// Parses syslog text that holds MCP's "COS encountered unrecoverable error" and may go on after it
    pub fn parse(text: &str) -> Report {
        let lines = lines::split(text);
        let mut report = Report {
            kind: Kind::Fatal,
            address: 0,
            message: String::new(),
            program: String::new(),
            core: 0,
            process: 0,
            uptime: String::new(),
            crash_count: None,
            registers: None,
            crash: None,
            frames: Vec::new(),
            log: Vec::new(),
        };

        // A log can contain several reports. Only the lines between the last two
        // markers can hold the latest crash's cause, context and stack.
        let mut markers = lines.iter().enumerate().rev().filter_map(|(index, line)| {
            let uptime = line.uptime?;
            let text = line.text.strip_prefix("MCP: ").unwrap_or(line.text);
            text.starts_with(MARKER).then_some((index, uptime))
        });
        let mut end = lines.len();
        if let Some((marker, uptime)) = markers.next() {
            report.uptime = uptime[..8].replace(';', ":");
            report.crash_count = crash_count(&lines[marker + 1..]);
            end = marker;
        }
        let start = markers.next().map_or(0, |(marker, _)| marker + 1);
        let lines = &lines[start..end];

        match lines
            .iter()
            .rposition(|line| line.text.starts_with("--Proc"))
        {
            Some(context) => {
                parse_context(lines, context, &mut report);
                report.program = program_name(&report);
            }
            None => report.log = log_lines(lines),
        }

        report
    }
}

/// Printable characters only, without ANSI escape sequences
fn clean(text: &str) -> String {
    let mut cleaned = String::new();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\u{1b}' && characters.peek() == Some(&'[') {
            characters.next();

            for next in characters.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }

            continue;
        }

        cleaned.push(if (' '..='~').contains(&character) {
            character
        } else {
            '?'
        });
    }

    cleaned
}

/// The leading hexadecimal digits as a number, and what follows them
fn hex_prefix(text: &str) -> (u32, &str) {
    let digits = text
        .find(|c: char| !c.is_ascii_hexdigit())
        .unwrap_or(text.len());
    let value = text[..digits].chars().fold(0u32, |value, digit| {
        (value << 4) | digit.to_digit(16).unwrap_or(0)
    });

    (value, &text[digits..])
}

fn decimal_prefix(text: &str) -> (u32, &str) {
    let digits = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    (text[..digits].parse().unwrap_or(0), &text[digits..])
}

fn after<'a>(text: &'a str, needle: &str) -> Option<&'a str> {
    text.find(needle)
        .map(|position| &text[position + needle.len()..])
}

/// MCP prints the count a few seconds after the marker; the last one counts
fn crash_count(lines: &[Line]) -> Option<u32> {
    lines.iter().rev().find_map(|line| {
        let rest = line.text.strip_prefix(CRASH_COUNT_PREFIX)?;
        let digits = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        rest[..digits].parse().ok()
    })
}

/// The index of the last line before `before` that has text
fn previous_text(lines: &[Line], before: usize) -> Option<usize> {
    (0..before)
        .rev()
        .find(|&index| !lines[index].text.trim_end_matches(' ').is_empty())
}

/// Finds a nearby kernel cause without mistaking a previous thread's report for this one.
fn cause_before_context(lines: &[Line], before: usize, core: u32) -> Option<usize> {
    let mut nearest = None;
    let mut examined = 0;

    for index in (0..before).rev() {
        let text = lines[index].text.trim_end_matches(' ');
        if text.starts_with("--Proc") || text.starts_with("AppPanic ") {
            break;
        }

        if text.trim().is_empty() {
            continue;
        }

        if !logged_together(lines, index, before) {
            break;
        }

        examined += 1;
        let source = cause_core(text);
        if text.starts_with("OSPanic") {
            // AppPanic repeats the previous thread's panic, sometimes on a line of its own.
            if previous_text(lines, index).is_some_and(|i| lines[i].text.starts_with("AppPanic ")) {
                break;
            }
            return Some(index);
        }
        if source == Some(core) {
            return Some(index);
        }

        if !is_noise(text) {
            nearest.get_or_insert(index);
        }

        if examined == 16 {
            break;
        }
    }

    nearest.filter(|&index| {
        let text = lines[index].text;
        cause_core(text).is_none() && !is_diagnostic(text)
    })
}

fn cause_core(text: &str) -> Option<u32> {
    let (core, _) = text.strip_prefix("Core")?.split_once(':')?;
    core.parse().ok()
}

fn is_register_line(text: &str) -> bool {
    text.starts_with('r') && text[1..].starts_with(|c: char| c.is_ascii_digit())
}

fn is_noise(text: &str) -> bool {
    NOISE_PREFIXES.iter().any(|prefix| text.starts_with(prefix))
}

fn is_diagnostic(text: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "ProcUI:",
        "MCP:",
        "FSA:",
        "FS:",
        "IM:",
        "AppPanic ",
        "--Proc",
        "--Stack Trace",
        "SRR0 ",
        "SRR1 ",
        "Address:",
    ];
    is_noise(text)
        || PREFIXES.iter().any(|prefix| text.starts_with(prefix))
        || is_register_line(text)
        || (text.starts_with("0x") && text.contains(": "))
        || text.contains(INVALID_ACCESS)
        || text.contains(ILLEGAL_INSTRUCTION)
}

fn log_lines(lines: &[Line]) -> Vec<String> {
    let mut log: Vec<String> = lines
        .iter()
        .rev()
        .map(|line| line.text.trim_end_matches(' '))
        .filter(|text| !text.is_empty())
        .filter(|text| !text.starts_with(CRASH_COUNT_PREFIX))
        .filter(|text| !is_noise(text))
        .take(LOG_LINES)
        .map(clean)
        .collect();
    log.reverse();
    log
}

/// The kernel's line above the context: what kind of crash it is
fn parse_cause(lines: &[Line], index: usize, report: &mut Report) {
    let line = lines[index].text.trim_end_matches(' ');
    report.kind = Kind::Exception;
    report.message = clean(line);

    if line.starts_with("OSPanic") {
        report.kind = Kind::Abort;
        report.message = match previous_text(lines, index) {
            Some(previous) if panic_message(lines, previous, index) => {
                clean(lines[previous].text.trim_end_matches(' '))
            }
            _ => panic_place(line),
        };
    } else if cause_core(line).is_some() {
        if let Some(address) = fault_address(line, INVALID_ACCESS) {
            report.kind = Kind::Memory;
            report.address = address;
        } else if let Some(address) = fault_address(line, ILLEGAL_INSTRUCTION) {
            report.kind = Kind::Illegal;
            report.address = address;
        }
    }
}

fn fault_address(line: &str, prefix: &str) -> Option<u32> {
    let hex = after(line, prefix)?;
    hex.starts_with(|c: char| c.is_ascii_hexdigit())
        .then(|| hex_prefix(hex).0)
}

/// A prefix on its own line also timestamps the following text.
fn uptime_millis(lines: &[Line], index: usize) -> Option<u32> {
    let uptime = lines[index].uptime.or_else(|| {
        lines[..index]
            .last()
            .filter(|line| line.text.trim().is_empty())?
            .uptime
    })?;
    let seconds = uptime[..8].split([';', ':']).try_fold(0, |total, part| {
        Some(total * 60 + part.parse::<u32>().ok()?)
    })?;
    Some(seconds * 1000 + uptime[9..].parse::<u32>().ok()?)
}

fn panic_message(lines: &[Line], message: usize, panic: usize) -> bool {
    let text = lines[message].text;
    !is_diagnostic(text)
        && !text.starts_with("OSPanic")
        && cause_core(text).is_none()
        && logged_together(lines, message, panic)
}

fn logged_together(lines: &[Line], first: usize, second: usize) -> bool {
    match (uptime_millis(lines, first), uptime_millis(lines, second)) {
        (Some(first), Some(second)) => first.abs_diff(second) <= 1000,
        _ => true,
    }
}

/// `OSPanic in "D:/.../seadAssertCafe.cpp" at line 23 on thread ...` as `OSPanic in seadAssertCafe.cpp at line 23`
fn panic_place(line: &str) -> String {
    let Some((path, rest)) = after(line, "OSPanic in \"").and_then(|rest| rest.split_once('"'))
    else {
        return clean(line);
    };

    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match after(rest, " at line ") {
        Some(number) => format!(
            "OSPanic in {} at line {}",
            clean(file),
            decimal_prefix(number).0
        ),
        None => format!("OSPanic in {}", clean(file)),
    }
}

/// `safe|main+0x198`, `coreinit.rpl|$TEXT+0x170` or `<unknown>+0x0`
fn parse_frame(location: &str, address: u32) -> Frame {
    let bar = location.find('|');
    let plus = location
        .rmatch_indices('+')
        .map(|(position, _)| position)
        .find(|&position| location[position + 1..].starts_with("0x"));
    let module_end = bar.or(plus).unwrap_or(location.len());
    let function_end = plus.unwrap_or(location.len());
    let module = clean(&location[..module_end]);
    let symbol = bar
        .and_then(|bar| location.get(bar + 1..function_end))
        .map(clean)
        .unwrap_or_default();
    let (function, offset) = if symbol.is_empty() {
        (format!("{address:#010x}"), None)
    } else {
        (
            demangle(&symbol),
            plus.map(|plus| hex_prefix(&location[plus + 3..]).0),
        )
    };

    let system = module.is_empty() || module == "<unknown>" || module.ends_with(".rpl");
    Frame {
        address,
        function,
        symbol,
        module,
        offset,
        system,
    }
}

/// `SRR0  = 0x0C000C18 safe|run_core2+0x6C`. Another core's print can cut the line after the address
/// and push the location onto the next line.
fn parse_crash_site(text: &str, next: Option<&str>, report: &mut Report) {
    let rest = text[4..].trim_start_matches([' ', '=']);
    let Some(hex) = rest.strip_prefix("0x") else {
        return;
    };

    // Another print may start with a hex digit immediately after the 32-bit address.
    let digits = hex
        .bytes()
        .take(8)
        .take_while(u8::is_ascii_hexdigit)
        .count();
    let Ok(address) = u32::from_str_radix(&hex[..digits], 16) else {
        return;
    };
    let location = [Some(&hex[digits..]), next]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|text| is_location(text))
        .unwrap_or_default();

    let frame = parse_frame(location, address);
    report.frames.push(frame.clone());
    report.crash = Some(frame);
}

/// `safe|main+0x198` or `<unknown>+0x0`
fn is_location(text: &str) -> bool {
    !text.contains(' ')
        && (text.contains('|')
            || text.rsplit_once("+0x").is_some_and(|(module, offset)| {
                !module.is_empty()
                    && !offset.is_empty()
                    && offset.bytes().all(|b| b.is_ascii_hexdigit())
            }))
}

/// `--Proc15-Core2--------- OSContext 0x10507DA0 ----`
fn parse_thread(text: &str, report: &mut Report) {
    let (process, rest) = decimal_prefix(&text[6..]);
    report.process = process;
    if let Some(rest) = rest.strip_prefix("-Core") {
        report.core = decimal_prefix(rest).0;
    }
}

fn parse_registers(text: &str, report: &mut Report) {
    let bytes = text.as_bytes();
    for i in 0..bytes.len().saturating_sub(1) {
        if bytes[i] != b'r' || !bytes[i + 1].is_ascii_digit() || (i > 0 && bytes[i - 1] != b' ') {
            continue;
        }

        let (number, rest) = decimal_prefix(&text[i + 1..]);
        let rest = rest.trim_start_matches([' ', '=']);
        if let Some(hex) = rest.strip_prefix("0x")
            && number < 32
        {
            report.registers.get_or_insert([0; 32])[number as usize] = hex_prefix(hex).0;
        }
    }
}

/// `0x1052ccb0:   0x1052ccd8    0x0c000284 safe|main+0x198`: the third field on
fn parse_stack_line(text: &str, first: bool, report: &mut Report) {
    let mut rest = text;

    for _ in 0..2 {
        rest = rest
            .trim_start_matches(|c: char| c != ' ')
            .trim_start_matches(' ');
    }

    let Some(hex) = rest.strip_prefix("0x") else {
        return;
    };

    let (address, rest) = hex_prefix(hex);

    if address == 0 {
        return;
    }

    let frame = parse_frame(rest.trim_start_matches(' '), address);
    let repeats_crash_site = report
        .crash
        .as_ref()
        .is_some_and(|crash| crash.module == frame.module && crash.function == frame.function);
    if first && repeats_crash_site {
        return;
    }

    report.frames.push(frame);
}

fn parse_context(lines: &[Line], context: usize, report: &mut Report) {
    parse_thread(lines[context].text, report);
    match cause_before_context(lines, context, report.core) {
        Some(cause) => parse_cause(lines, cause, report),
        None => report.kind = Kind::Exception,
    }

    let mut in_stack = false;
    let mut stack_lines = 0;

    for (index, line) in lines.iter().enumerate().skip(context + 1) {
        let text = line.text;
        if text.starts_with("SRR0") {
            let next = lines
                .get(index + 1)
                .filter(|next| next.uptime.is_none())
                .map(|next| next.text);
            parse_crash_site(text, next, report);
        } else if is_register_line(text) {
            parse_registers(text, report);
        } else if text.starts_with("Address:") {
            in_stack = true;
        } else if in_stack && text.starts_with("0x") {
            parse_stack_line(text, stack_lines == 0, report);
            stack_lines += 1;
        } else if in_stack && !text.starts_with("INFO") {
            break;
        }
    }
}

/// The program that crashed: SRR0's module, or the first module of the stack that is not a system library
fn program_name(report: &Report) -> String {
    let module = match &report.crash {
        Some(crash) if !crash.system => crash.module.as_str(),
        _ => report
            .frames
            .iter()
            .find(|frame| !frame.system)
            .map_or("", |frame| frame.module.as_str()),
    };

    match module {
        "safe" => "safe.rpx".to_string(),
        "hbm" => "Home Menu".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamped(lines: &[&str]) -> String {
        lines.join("\n")
    }

    fn registers_block(value: u32) -> Vec<String> {
        (0..16)
            .map(|row| {
                format!(
                    "00;00;47;100: r{row:<3}= {value:#010x} (           0)  r{:<3}= 0x{:08x} (           0)",
                    row + 16,
                    row + 16
                )
            })
            .collect()
    }

    fn crash_text(cause: &str, srr0: &str, stack: &[&str]) -> String {
        let mut lines = vec![
            "00;00;40;000: ProcUI: Releasing foreground".to_string(),
            "00;00;47;100: ".to_string(),
            cause.to_string(),
            "00;00;47;100: ".to_string(),
            "--Proc15-Core1--------- OSContext 0x100457E0 --------------------".to_string(),
            "00;00;47;100: tag1  = 0x4F53436F (expecting 0x4F53436F)".to_string(),
            format!("00;00;47;100: LR    = {srr0}"),
            format!("00;00;47;100: SRR0  = {srr0}"),
            "00;00;47;100: SRR1  = 0x0000D072".to_string(),
        ];

        lines.extend(registers_block(0x1052_ccb0));

        lines.push("00;00;47;101: ".to_string());
        lines.push("--Stack Trace--------------------------".to_string());
        lines.push("00;00;47;101: ".to_string());
        lines.push("Address:      Back Chain    LR Save".to_string());

        lines.extend(stack.iter().map(|line| format!("00;00;47;102: {line}")));

        lines.push("00;00;47;102: ".to_string());
        lines.push("00;00;47;110: KiCblRegisterBlocks() completed with status 0:-4.".to_string());
        lines.push("00:00:47:314: COS encountered unrecoverable error...".to_string());

        lines.join("\n")
    }

    const MEMORY_CAUSE: &str = "Core1: Instruction at 0x0C000284 (from SRR0) invalid access of 0x000003A4 (value from DAR)";
    const STACK: [&str; 4] = [
        "0x1052ccb0:   0x1052ccd8    0x0c000284 safe|main+0x198",
        "0x1052ccd8:   0x1052cce8    0x0c000048 safe|init_core+0x10",
        "0x1052cce8:   0x1052cdb8    0x00801d90 <unknown>+0x0",
        "0x1052cdb8:   0x00000000    0x0101c570 coreinit.rpl|$TEXT+0x170",
    ];

    #[test]
    fn invalid_memory_access() {
        let text = crash_text(MEMORY_CAUSE, "0x0C000284 safe|main+0x198", &STACK);
        let report = Report::parse(&text);

        assert_eq!(report.kind, Kind::Memory);
        assert_eq!(report.title(), "Invalid memory access");
        assert_eq!(report.detail(), "Address 0x000003a4 (null + 0x3a4)");
        assert_eq!(report.program, "safe.rpx");
        assert_eq!((report.core, report.process), (1, 15));
        assert_eq!(report.uptime, "00:00:47");
        assert_eq!(report.facts(), "safe.rpx, core 1, pid 15, uptime 00:00:47");
        assert_eq!(report.crash_count, None);
        assert!(report.log.is_empty());
    }

    #[test]
    fn memory_cause_preceding_foreground_bucket_diagnostics_is_preserved() {
        let text = stamped(&[
            "00;00;47;100: Core1: Instruction at 0x01032314 (from SRR0) invalid access of 0xE2800000 (value from DAR)",
            "00;00;47;100: ***",
            "00;00;47;100: *** Illegal access of Foreground Bucket (0xE0000000 - 0xE4000000)",
            "00;00;47;100: *** while current process is in Background.",
            "00;00;47;100: ***",
            "00;00;47;100: --Proc15-Core1--------- OSContext 0x100457E0 --------------------",
            "00;00;47;100: SRR0  = 0x01032314 coreinit.rpl|$TEXT+0x32314",
            "00:00:47:314: COS encountered unrecoverable error...",
        ]);
        let report = Report::parse(&text);

        assert_eq!(report.kind, Kind::Memory);
        assert_eq!(report.address, 0xe280_0000);
        assert!(report.message.starts_with("Core1: Instruction"));
        assert_eq!(report.crash.as_ref().unwrap().module, "coreinit.rpl");
    }

    #[test]
    fn a_cause_from_an_earlier_thread_or_crash_marker_is_not_reused() {
        let text = stamped(&[
            "00;00;46;000: Core1: Instruction at 0x01000000 (from SRR0) invalid access of 0xDEADBEEF (value from DAR)",
            "00;00;46;001: --Proc14-Core1--------- OSContext 0x10000000 --------------------",
            "00;00;46;002: prior report ended",
            "00:00:46:003: COS encountered unrecoverable error...",
            "00;00;47;100: Current thread diagnostics",
            "00;00;47;100: --Proc15-Core1--------- OSContext 0x100457E0 --------------------",
            "00;00;47;100: SRR0  = 0x01032314 coreinit.rpl|$TEXT+0x32314",
            "00:00:47:314: COS encountered unrecoverable error...",
        ]);
        let report = Report::parse(&text);

        assert_eq!(report.kind, Kind::Exception);
        assert_eq!(report.message, "Current thread diagnostics");
    }

    #[test]
    fn an_interleaved_fault_on_another_core_is_not_this_threads_cause() {
        let text = stamped(&[
            "00;00;47;100: Core1: Instruction at 0x0C000284 (from SRR0) invalid access of 0x000003A4 (value from DAR)",
            "00;00;47;101: Core2: Illegal instruction/operation at or around 0x0C000C18 (from SRR0)",
            "00;00;47;101: --Proc15-Core1--------- OSContext 0x100457E0 ----",
            "00;00;47;101: SRR0  = 0x0C000284 safe|main+0x198",
            "00:00:47:314: COS encountered unrecoverable error...",
        ]);
        let report = Report::parse(&text);
        assert_eq!(report.kind, Kind::Memory);
        assert_eq!(report.address, 0x3a4);
    }

    #[test]
    fn a_context_without_a_cause_does_not_take_one_from_other_log_entries() {
        for previous in [
            "00;00;05;100: Core1: Instruction at 0x0C000284 (from SRR0) invalid access of 0x000003A4",
            "00;00;47;099: Core2: Illegal instruction/operation at or around 0x0C000C18 (from SRR0)",
            "00;00;47;099: ProcUI: Received Acquire Foreground message",
            "00;00;47;099: INFO: nn::ipc avoided busy close from pid = 21",
            "00;00;47;099: FSA: *WARNING!* Data buffer is not aligned",
            "00;00;47;099: SRR1  = 0x0000D072",
            "00;00;47;099: r31  = 0x1052ccb0 (           0)",
            "00;00;47;099: --Stack Trace--------------------------",
            "00;00;47;099: 0x1052ccb0:   0x1052ccd8    0x0c000284 safe|main+0x198",
            "00;00;47;099: AppPanic 0x00060000 \nOSPanic in \"OSFatal.c\" at line 103 on thread = 0x12414420.",
        ] {
            let text = stamped(&[
                "00;00;04;999: --Proc14-Core2--------- OSContext 0x10000000 ----",
                previous,
                "00;00;47;100: --Proc15-Core1--------- OSContext 0x100457E0 ----",
                "00;00;47;100: SRR0  = 0x01032314 coreinit.rpl|$TEXT+0x32314",
                "00:00:47:314: COS encountered unrecoverable error...",
            ]);
            let report = Report::parse(&text);
            assert_eq!(report.kind, Kind::Exception, "{previous}");
            assert_eq!(report.detail(), "", "{previous}");
        }
    }

    #[test]
    fn an_interleaved_info_line_does_not_hide_the_kernel_diagnostic() {
        let text = stamped(&[
            "00;00;47;099: Current thread diagnostics",
            "00;00;47;100: INFO: nn::ipc avoided busy close from pid = 21",
            "00;00;47;100: --Proc15-Core1--------- OSContext 0x100457E0 ----",
        ]);
        assert_eq!(Report::parse(&text).detail(), "Current thread diagnostics");
    }

    #[test]
    fn a_truncated_fault_does_not_invent_a_null_access() {
        let text = stamped(&[
            "00;00;47;099: Core1: Instruction at 0x01032314 (from SRR0) invalid access of 0x",
            "00;00;47;100: --Proc15-Core1--------- OSContext 0x100457E0 ----",
        ]);
        let report = Report::parse(&text);
        assert_eq!(report.kind, Kind::Exception);
        assert!(report.detail().ends_with("invalid access of 0x"));
    }

    #[test]
    fn a_truncated_illegal_instruction_does_not_invent_an_address() {
        let text = stamped(&[
            "00;00;47;100: Core2: Illegal instruction/operation at or around 0x",
            "00;00;47;100: --Proc15-Core2--------- OSContext 0x100457E0 ----",
        ]);
        let report = Report::parse(&text);
        assert_eq!(report.kind, Kind::Exception);
        assert!(report.detail().ends_with("at or around 0x"));
    }

    #[test]
    fn a_diagnostic_that_quotes_a_fault_is_not_a_kernel_cause() {
        let text = stamped(&[
            "00;00;47;099: Last exception: Core1: Instruction at 0x01032314 (from SRR0) invalid access of 0xE2800000",
            "00;00;47;100: --Proc15-Core1--------- OSContext 0x100457E0 ----",
        ]);
        let report = Report::parse(&text);
        assert_eq!(report.kind, Kind::Exception);
        assert_eq!(report.detail(), "");
    }

    #[test]
    fn a_print_cutting_the_crash_site_line_leaves_its_location_on_the_next_line() {
        let srr0 = "0x0C000284INFO: nn::ipc avoided busy close from pid = 21\n safe|main+0x198";
        let report = Report::parse(&crash_text(MEMORY_CAUSE, srr0, &STACK));
        assert_eq!(report.program, "safe.rpx");
        assert_eq!(report.frames[0].label(), "main +0x198");
    }

    #[test]
    fn a_print_joined_to_srr0_cannot_extend_the_address_or_supply_a_module() {
        for interrupted in [
            "00;00;47;100: SRR0  = 0x01032314IM: Standby",
            "00;00;47;100: SRR0  = 0x01032314FS: media error",
        ] {
            let text = stamped(&[
                "00;00;47;100: --Proc15-Core1--------- OSContext 0x100457E0 ----",
                interrupted,
                "00;00;47;101: SRR1  = 0x0000D072",
            ]);
            let report = Report::parse(&text);
            assert_eq!(report.place().unwrap().address, 0x01032314);
            assert_eq!(report.program, "");
        }
    }

    #[test]
    fn an_unnamed_crash_location_keeps_its_module() {
        let report = Report::parse(&crash_text(
            MEMORY_CAUSE,
            "0x00801D90 <unknown>+0x0",
            &STACK,
        ));
        assert_eq!(report.place().unwrap().module, "<unknown>");
        assert_eq!(report.place().unwrap().label(), "0x00801d90");
    }

    #[test]
    fn an_interrupted_crash_site_cannot_take_a_program_from_another_entry() {
        for next in [
            "00;00;47;101: SRR1  = 0x0000D072",
            "00;00;47;101: plugin|draw+0x54",
        ] {
            let text = stamped(&[
                "00;00;47;100: --Proc15-Core1--------- OSContext 0x100457E0 ----",
                "00;00;47;100: SRR0  = 0x01032314INFO: nn::ipc avoided busy close from pid = 21",
                next,
                "00;00;47;102: Address:      Back Chain    LR Save",
                "00;00;47;102: 0x1052ccb0:   0x1052ccd8    0x0c000284 safe|main+0x198",
                "00:00:47:314: COS encountered unrecoverable error...",
            ]);
            let report = Report::parse(&text);
            assert_eq!(report.program, "safe.rpx", "{next}");
            assert_eq!(report.place().unwrap().label(), "0x01032314");
            assert_eq!(report.place().unwrap().module, "");
        }
    }

    #[test]
    fn frames_skip_the_repeated_crash_site() {
        let report = Report::parse(&crash_text(
            MEMORY_CAUSE,
            "0x0C000284 safe|main+0x198",
            &STACK,
        ));
        let labels: Vec<String> = report.frames.iter().map(Frame::label).collect();

        assert_eq!(
            labels,
            [
                "main +0x198",
                "init_core +0x10",
                "0x00801d90",
                "$TEXT +0x170"
            ]
        );
        assert_eq!(report.frames[0].address, 0x0c00_0284);
        assert_eq!(report.frames[0].module, "safe");
        assert_eq!(report.crash.as_ref(), report.frames.first());
        let system: Vec<bool> = report.frames.iter().map(|f| f.system).collect();

        assert_eq!(system, [false, false, true, true]);
        assert_eq!(report.frames[2].module, "<unknown>");
        assert_eq!(report.frames[2].offset, None);
        assert_eq!(report.frames[3].module, "coreinit.rpl");
        assert_eq!(report.first_program_frame(), Some(0));
        assert_eq!(report.place().map(|f| f.function.as_str()), Some("main"));
    }

    #[test]
    fn a_stack_without_the_crash_site_keeps_every_frame() {
        let stack = [
            "0x1052ccb0:   0x1052ccd8    0x0c000290 safe|other+0x8",
            "0x1052ccd8:   0x00000000    0x00000000 safe|zero+0x0",
        ];
        let report = Report::parse(&crash_text(
            MEMORY_CAUSE,
            "0x0C000284 safe|main+0x198",
            &stack,
        ));
        let functions: Vec<&str> = report.frames.iter().map(|f| f.function.as_str()).collect();

        assert_eq!(functions, ["main", "other"]);
    }

    #[test]
    fn registers_cover_both_columns() {
        let report = Report::parse(&crash_text(
            MEMORY_CAUSE,
            "0x0C000284 safe|main+0x198",
            &STACK,
        ));
        let registers = report.registers.unwrap();

        assert_eq!(registers[0], 0x1052_ccb0);
        assert_eq!(registers[15], 0x1052_ccb0);
        assert_eq!(registers[16], 16);
        assert_eq!(registers[31], 31);
    }

    #[test]
    fn a_string_used_as_a_pointer() {
        let cause = "Core1: Instruction at 0x802D53F8 (from SRR0) invalid access of 0x69746E3D (value from DAR)";
        let report = Report::parse(&crash_text(cause, "0x802D53F8 safe|copy_name+0x24", &STACK));
        assert_eq!(report.detail(), "Address 0x69746e3d (\"itn=\")");
    }

    #[test]
    fn illegal_instruction() {
        let text = stamped(&[
            "00;00;47;100: Core2: Illegal instruction/operation at or around 0x0C000C18 (from SRR0)",
            "00;00;47;100: --Proc15-Core2--------- OSContext 0x100457E0 ----",
            "00;00;47;100: SRR0  = 0x0C000C18 safe|run_core2+0x6C",
        ]);
        let report = Report::parse(&text);
        assert_eq!(report.core, 2);
        assert_eq!(report.kind, Kind::Illegal);
        assert_eq!(report.title(), "Illegal instruction");
        assert_eq!(report.detail(), "Address 0x0c000c18");
        assert_eq!(report.crash.as_ref().unwrap().offset, Some(0x6c));
    }

    #[test]
    fn abort_takes_the_message_above_the_panic_line() {
        let text = stamped(&[
            "00;02;35;287: Abort called.",
            "00;02;35;287: ",
            "OSPanic in \"OSFatal.c\" at line 103 on thread = 0x12414420.",
            "00;02;35;287: ",
            "--Proc15-Core1--------- OSContext 0x12414420 --------------------",
            "00;02;35;288: SRR0  = 0x0103D2FC coreinit.rpl|__OSUnlockScheduler+0x81C",
            "00;02;35;289: ",
            "Address:      Back Chain    LR Save",
            "00;02;35;289: 0x10082064:   0x10082084    0x01031790 coreinit.rpl|OSFatal+0x178",
            "00;02;35;289: 0x12c14168:   0x12c14170    0x0c6eb108 safe|__wut__abort+0x30",
            "00;02;35;298: 0x12c14170:   0x12c14178    0x0c6eb308 safe|worker_loop+0x0",
            "00;02;35;386: ",
            "AppPanic 0x00060000 ",
            "OSPanic in \"OSFatal.c\" at line 103 on thread = 0x12414420.",
            "00:02:36:131: COS encountered unrecoverable error...",
        ]);

        let report = Report::parse(&text);

        assert_eq!(report.kind, Kind::Abort);
        assert_eq!(report.title(), "Abort");
        assert_eq!(report.detail(), "Abort called.");
        assert_eq!(report.program, "safe.rpx");
        assert_eq!(report.crash.as_ref().unwrap().module, "coreinit.rpl");
        assert_eq!(report.frames.len(), 4);
        assert_eq!(report.first_program_frame(), Some(2));
        assert_eq!(
            report.place().map(Frame::label),
            Some("__wut__abort +0x30".to_string())
        );
        assert_eq!(report.registers, None);
    }

    #[test]
    fn a_panic_without_its_own_message_names_its_source() {
        let cause = "OSPanic in \"D:/home/Cafe/Barista_SdkUpdate/Library/Sead/engine/library/modules/src/basis/cafe/seadAssertCafe.cpp\" at line 23 o";
        let report = Report::parse(&crash_text(cause, "0x0DD99FF8 men|.text+0x99FD8", &STACK));
        assert_eq!(report.kind, Kind::Abort);
        assert_eq!(report.detail(), "OSPanic in seadAssertCafe.cpp at line 23");
    }

    #[test]
    fn a_panic_line_joined_to_an_older_entry_is_still_its_own() {
        let text = stamped(&[
            "00;19;52;429: ProcUI: Received Acquire Foreground message00;20;34;584: OSPanic in \"D:/home/Cafe/Barista_SdkUpdate/Library/Sead/engine/library/modules/src/basis/cafe/seadAssertCafe.cpp\" at line 23 o",
            "00;20;34;584: --Proc2-Core1--------- OSContext 0x100457E0 --------------------",
            "00;20;34;584: SRR0  = 0x0DD99FF8 men|.text+0x99FD8",
            "00;20;34;586: Address:      Back Chain    LR Save",
            "00;20;34;586: 0x10698940:   0x10698948    0x0e12ce50 men|.text+0x42ce30",
            "AppPanic 0x00060000 OSPanic in \"D:/home/Cafe/.../seadAssertCafe.cpp\" at line 23 o",
            "00:20:35:020: COS encountered unrecoverable error...",
        ]);

        let report = Report::parse(&text);

        assert_eq!(report.kind, Kind::Abort);
        assert_eq!(report.detail(), "OSPanic in seadAssertCafe.cpp at line 23");
        assert_eq!((report.process, report.core), (2, 1));
        assert_eq!(report.program, "men");
        assert_eq!(report.place().unwrap().label(), ".text +0x99fd8");
    }

    #[test]
    fn a_panic_ignores_system_messages_and_lines_more_than_a_second_old() {
        for previous in [
            "00;20;34;583: ProcUI: Releasing foreground",
            "00;20;34;584: INFO: nn::ipc avoided busy close from pid = 21",
            "00;20;34;584: FSA: *WARNING!* Data buffer is not aligned",
            "00;20;33;001: Finished loading the course",
        ] {
            let text = stamped(&[
                previous,
                "00;20;34;584: OSPanic in \"seadAssertCafe.cpp\" at line 23 o",
                "00;20;34;584: --Proc2-Core1--------- OSContext 0x100457E0 ----",
            ]);
            assert_eq!(
                Report::parse(&text).detail(),
                "OSPanic in seadAssertCafe.cpp at line 23",
                "{previous}"
            );
        }
    }

    #[test]
    fn a_panic_keeps_a_message_just_before_the_minute_changed() {
        let text = stamped(&[
            "00;19;59;999: Assertion failed: heap != NULL",
            "00;20;00;001: OSPanic in \"heap.cpp\" at line 23",
            "00;20;00;001: --Proc2-Core1--------- OSContext 0x100457E0 ----",
        ]);
        assert_eq!(
            Report::parse(&text).detail(),
            "Assertion failed: heap != NULL"
        );
    }

    #[test]
    fn an_unknown_cause_is_an_exception_with_the_kernels_words() {
        let text = stamped(&[
            "00;00;47;100: Core0: Something else went wrong",
            "00;00;47;100: --Proc15-Core0--------- OSContext 0x100457E0 ----",
        ]);
        let report = Report::parse(&text);
        assert_eq!(report.core, 0);
        assert_eq!(report.kind, Kind::Exception);
        assert_eq!(report.title(), "Exception");
        assert_eq!(report.detail(), "Core0: Something else went wrong");
    }

    #[test]
    fn the_home_menu_is_named() {
        let stack = ["0x10000000:   0x10000010    0x0e000100 hbm|my_Draw+0x4"];
        let report = Report::parse(&crash_text(
            MEMORY_CAUSE,
            "0x0E000100 hbm|my_Draw+0x4",
            &stack,
        ));

        assert_eq!(report.program, "Home Menu");
    }

    #[test]
    fn a_system_crash_site_takes_the_program_from_the_stack() {
        let stack = [
            "0x10000000:   0x10000010    0x01031790 coreinit.rpl|OSFatal+0x178",
            "0x10000010:   0x10000020    0x0c000100 safe|caller+0x4",
        ];
        let report = Report::parse(&crash_text(
            MEMORY_CAUSE,
            "0x01031790 coreinit.rpl|OSFatal+0x178",
            &stack,
        ));

        assert_eq!(report.program, "safe.rpx");
    }

    #[test]
    fn names_are_demangled() {
        let stack = ["0x10000000:   0x10000010    0x0c000100 safe|tick__11SceneObjectFv+0x4"];
        let report = Report::parse(&crash_text(
            MEMORY_CAUSE,
            "0x0C000100 safe|tick__11SceneObjectFv+0x4",
            &stack,
        ));

        assert_eq!(report.frames[0].function, "SceneObject::tick");
        assert_eq!(report.frames[0].symbol, "tick__11SceneObjectFv");
        assert_eq!(report.frames[0].label(), "SceneObject::tick +0x4");
    }

    #[test]
    fn a_second_fatal_error_without_context_does_not_reuse_the_first_crash() {
        let first = crash_text(MEMORY_CAUSE, "0x0C000284 safe|main+0x198", &STACK);
        let text = stamped(&[
            &first,
            "00:00:52:315: MCP: life time number of fatal errors - 286",
            "00;10;41;012: FS: media error",
            "00:10:42:044: COS encountered unrecoverable error...",
            "00:10:47:049: MCP: life time number of fatal errors - 287",
        ]);
        let report = Report::parse(&text);
        assert_eq!(report.kind, Kind::Fatal);
        assert_eq!(report.log, ["FS: media error"]);
        assert_eq!(report.uptime, "00:10:42");
        assert_eq!(report.crash_count, Some(287));
        assert!(report.frames.is_empty());
        assert!(report.registers.is_none());
    }

    #[test]
    fn a_previous_fatal_error_is_not_a_panic_message() {
        let text = stamped(&[
            "00:20:34:001: COS encountered unrecoverable error...",
            "00;20;34;584: OSPanic in \"seadAssertCafe.cpp\" at line 23 o",
            "00;20;34;584: --Proc2-Core1--------- OSContext 0x100457E0 ----",
            "00:20:35:020: COS encountered unrecoverable error...",
        ]);
        assert_eq!(
            Report::parse(&text).detail(),
            "OSPanic in seadAssertCafe.cpp at line 23"
        );
    }

    #[test]
    fn messages_quoting_mcp_do_not_change_the_crash_time_or_count() {
        let text = stamped(&[
            "00:00:47:314: COS encountered unrecoverable error...",
            "00:00:52:315: MCP: life time number of fatal errors - 286",
            "00;00;53;400: INFO: last error: COS encountered unrecoverable error...",
            "00;00;53;401: INFO: previous MCP: life time number of fatal errors - 285",
        ]);
        let report = Report::parse(&text);
        assert_eq!(report.uptime, "00:00:47");
        assert_eq!(report.crash_count, Some(286));
    }

    #[test]
    fn the_last_crash_count_after_the_marker_counts() {
        let text = format!(
            "{}\n00:00:52:315: MCP: life time number of fatal errors - 286\n00:00:53:315: MCP: life time number of fatal errors - 287",
            crash_text(MEMORY_CAUSE, "0x0C000284 safe|main+0x198", &STACK)
        );
        assert_eq!(Report::parse(&text).crash_count, Some(287));
    }

    #[test]
    fn a_count_before_the_marker_is_not_the_crashs() {
        let text = format!(
            "00:00:01:000: MCP: life time number of fatal errors - 5\n{}",
            crash_text(MEMORY_CAUSE, "0x0C000284 safe|main+0x198", &STACK)
        );
        assert_eq!(Report::parse(&text).crash_count, None);
    }

    #[test]
    fn carriage_returns_separate_lines() {
        let text = crash_text(MEMORY_CAUSE, "0x0C000284 safe|main+0x198", &STACK);
        let expected = Report::parse(&text);
        assert_eq!(Report::parse(&text.replace('\n', "\r")), expected);
        assert_eq!(Report::parse(&text.replace('\n', "\r\n")), expected);
    }

    #[test]
    fn uptime_prefixes_separate_lines_without_any_line_break() {
        let text = stamped(&[
            "00;00;47;099: ",
            "Core1: Instruction at 0x0C000284 (from SRR0) invalid access of 0x00000000 (value from DAR)",
            "00;00;47;100: ",
            "--Proc15-Core1--------- OSContext 0x100457E0 ---",
            "00;00;47;100: SRR0  = 0x0C000284 safe|main+0x198",
            "00;00;47;101: ",
            "Address:      Back Chain    LR Save",
            "00;00;47;102: 0x1052ccb0:   0x1052ccd8    0x0c000048 safe|init_core+0x10",
            "00:00:47:314: COS encountered unrecoverable error...",
        ]);

        let joined = text.replace('\n', "");
        let report = Report::parse(&joined);

        assert_eq!(report.kind, Kind::Memory);
        assert_eq!(report.detail(), "Address 0x00000000 (null)");
        assert_eq!((report.core, report.process), (1, 15));
        assert_eq!(report.frames.len(), 2);
        assert_eq!(report.uptime, "00:00:47");
    }

    #[test]
    fn a_fatal_error_without_a_context_keeps_the_last_lines() {
        let mut lines: Vec<String> = (1..=20)
            .map(|n| format!("00;00;10;{n:03}: line {n}"))
            .collect();
        lines.insert(18, "INFO: nn::ipc avoided busy close".to_string());
        lines.insert(
            19,
            "00;00;10;999: KiCblRegisterBlocks() completed".to_string(),
        );
        lines.push("00;00;10;500: Pending reset".to_string());
        lines.push("00;00;10;501: ".to_string());
        lines.push("00:00:11:000: COS encountered unrecoverable error...".to_string());
        let report = Report::parse(&lines.join("\n"));

        assert_eq!(report.kind, Kind::Fatal);
        assert_eq!(report.title(), "Fatal error");
        assert_eq!(report.log.len(), 12);
        assert_eq!(report.log[0], "line 9");
        assert_eq!(report.log[11], "line 20");
        assert_eq!(report.facts(), "uptime 00:00:11");
        assert_eq!(report.detail(), "");
        assert!(report.place().is_none());
        assert!(report.frames.is_empty());
    }

    #[test]
    fn text_without_the_marker_is_parsed_to_its_end() {
        let text = crash_text(MEMORY_CAUSE, "0x0C000284 safe|main+0x198", &STACK);
        let without_marker = text.replace("COS encountered unrecoverable", "something else");
        let report = Report::parse(&without_marker);
        assert_eq!(report.kind, Kind::Memory);
        assert_eq!(report.uptime, "");
    }

    #[test]
    fn a_marker_without_an_uptime_is_not_the_marker() {
        let text = format!(
            "{}\nCOS encountered unrecoverable error in a message",
            crash_text(MEMORY_CAUSE, "0x0C000284 safe|main+0x198", &STACK)
        );
        let report = Report::parse(&text);
        assert_eq!(report.uptime, "00:00:47");
    }

    #[test]
    fn empty_text_is_a_fatal_error_with_nothing_in_it() {
        let report = Report::parse("");
        assert_eq!(report.kind, Kind::Fatal);
        assert_eq!(report.facts(), "");
        assert!(report.log.is_empty());
    }

    #[test]
    fn escape_sequences_and_unprintable_characters_are_cleaned() {
        assert_eq!(
            clean("\u{1b}[36m[(M) x]\u{1b}[0m ok\u{7}\u{e9}"),
            "[(M) x] ok??"
        );
    }

    #[test]
    fn hex_and_decimal_prefixes() {
        assert_eq!(hex_prefix("1aF,"), (0x1af, ","));
        assert_eq!(hex_prefix(""), (0, ""));
        assert_eq!(hex_prefix("123456789"), (0x2345_6789, ""));
        assert_eq!(decimal_prefix("15-Core"), (15, "-Core"));
        assert_eq!(decimal_prefix("x"), (0, "x"));
    }
}
