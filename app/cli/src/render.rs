use report::Report;
use report::symbols::SourceLine;

/// The report as the crash screen shows it: title, detail, where, facts, the stack and the registers
pub fn format_report(report: &Report, sources: &[Option<SourceLine>]) -> String {
    let mut text = String::new();
    text.push_str(&format!("{}\n", report.title()));
    let detail = report.detail();
    if !detail.is_empty() {
        text.push_str(&format!("{detail}\n"));
    }
    if let (Some(index), Some(place)) = (report.place_index(), report.place()) {
        let source = match sources.get(index) {
            Some(Some(line)) => format!("  {line}"),
            _ => String::new(),
        };
        text.push_str(&format!("in {}  {}{source}\n", place.label(), place.module));
    }
    let facts = report.facts();
    if !facts.is_empty() {
        text.push_str(&format!("{facts}\n"));
    }
    if let Some(count) = report.crash_count {
        text.push_str(&format!("Crash #{count}\n"));
    }
    if report.kind == report::Kind::Fatal {
        text.push_str(&format_log(report));
        return text;
    }
    text.push_str(&format_stack(report, sources));
    if let Some(registers) = &report.registers {
        text.push_str(&format_registers(registers));
    }
    text
}

fn format_log(report: &Report) -> String {
    let mut text = String::from("\nLog\n");
    for line in &report.log {
        text.push_str(&format!("  {line}\n"));
    }
    text
}

fn format_stack(report: &Report, sources: &[Option<SourceLine>]) -> String {
    if report.frames.is_empty() {
        return "\nNo stack trace\n".to_string();
    }
    let labels: Vec<String> = report.frames.iter().map(|frame| frame.label()).collect();
    let label_width = labels.iter().map(String::len).max().unwrap_or(0);
    let module_width = report
        .frames
        .iter()
        .map(|frame| frame.module.len())
        .max()
        .unwrap_or(0);
    let highlighted = report.first_program_frame();
    let mut text = String::from("\nStack trace\n");
    for (index, frame) in report.frames.iter().enumerate() {
        let marker = if Some(index) == highlighted { '>' } else { ' ' };
        let source = match sources.get(index) {
            Some(Some(line)) => format!("  {line}"),
            _ => String::new(),
        };
        let line = format!(
            "{marker} {:<label_width$}  {:<module_width$}{source}",
            labels[index], frame.module
        );
        text.push_str(line.trim_end());
        text.push('\n');
    }
    text
}

fn format_registers(registers: &[u32; 32]) -> String {
    let mut text = String::from("\nRegisters\n");
    for row in 0..16 {
        let (left, right) = (format!("r{row}"), format!("r{}", row + 16));
        text.push_str(&format!(
            "{left:<4}{:08x}   {right:<4}{:08x}\n",
            registers[row],
            registers[row + 16]
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory_crash() -> Report {
        let registers: Vec<String> = (0..16)
            .map(|row| {
                format!(
                    "00;00;47;100: r{row:<3}= 0x{:08x} (           0)  r{:<3}= 0x{:08x} (           0)",
                    row,
                    row + 16,
                    row + 16
                )
            })
            .collect();
        let text = [
            "Core1: Instruction at 0x0C000284 (from SRR0) invalid access of 0x000003A4 (value from DAR)",
            "--Proc15-Core1--------- OSContext 0x100457E0 ---",
            "00;00;47;100: SRR0  = 0x0C000284 safe|main+0x198",
            &registers.join("\n"),
            "Address:      Back Chain    LR Save",
            "00;00;47;102: 0x1052ccb0:   0x1052ccd8    0x0c000284 safe|main+0x198",
            "00;00;47;102: 0x1052ccd8:   0x1052cce8    0x0c000048 safe|init_core+0x10",
            "00;00;47;102: 0x1052cdb8:   0x00000000    0x0101c570 coreinit.rpl|$TEXT+0x170",
            "00;00;47;102: ",
            "00:00:47:314: COS encountered unrecoverable error...",
            "00:00:52:315: MCP: life time number of fatal errors - 12",
        ]
        .join("\n");
        Report::parse(&text)
    }

    #[test]
    fn a_memory_crash_is_laid_out_like_the_crash_screen() {
        let text = format_report(&memory_crash(), &[]);
        let expected = "\
Invalid memory access
Address 0x000003a4 (null + 0x3a4)
in main +0x198  safe
safe.rpx, core 1, pid 15, uptime 00:00:47
Crash #12

Stack trace
> main +0x198      safe
  init_core +0x10  safe
  $TEXT +0x170     coreinit.rpl

Registers
r0  00000000   r16 00000010
";
        assert!(text.starts_with(expected), "{text}");
        assert!(text.ends_with("r15 0000000f   r31 0000001f\n"), "{text}");
    }

    #[test]
    fn source_lines_follow_the_module() {
        let sources = vec![
            Some(SourceLine {
                file: "src/main.c".to_string(),
                line: 42,
            }),
            None,
            None,
        ];
        let text = format_report(&memory_crash(), &sources);
        assert!(
            text.contains("> main +0x198      safe          src/main.c:42\n"),
            "{text}"
        );
        assert!(text.contains("  init_core +0x10  safe\n"), "{text}");
        assert!(
            text.contains("\nin main +0x198  safe  src/main.c:42\n"),
            "{text}"
        );
    }

    #[test]
    fn a_fatal_error_shows_its_log() {
        let text = format_report(
            &Report::parse(
                "00;00;10;000: before\n00:00:11:000: COS encountered unrecoverable error...",
            ),
            &[],
        );
        assert_eq!(text, "Fatal error\nuptime 00:00:11\n\nLog\n  before\n");
    }
}
