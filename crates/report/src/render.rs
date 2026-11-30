use crate::symbols::SourceLine;
use crate::{Kind, Report};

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

    if report.kind == Kind::Fatal {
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
