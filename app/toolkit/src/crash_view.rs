//! The Crash tab: the last crash laid out like the crash screen

use std::path::Path;

use gpui::{Context, Div, FontWeight, SharedString, Window, div, prelude::*, px};
use report::symbols::{SourceLine, Symbols};
use report::{Frame, Kind, Report};

use crate::cat::{Mood, cat};
use crate::theme;
use crate::widgets::{self, button};

struct Shown {
    /// The agent's count of crashes since it started
    number: u32,
    text: String,
    report: Report,
    sources: Vec<Option<SourceLine>>,
}

pub struct CrashView {
    shown: Option<Shown>,
    symbols: Option<Symbols>,
    symbols_error: Option<String>,
    raw: bool,
    /// The cat's face in the empty view
    mood: Mood,
}

impl CrashView {
    pub fn new(mood: Mood) -> CrashView {
        CrashView {
            shown: None,
            symbols: None,
            symbols_error: None,
            raw: false,
            mood,
        }
    }

    pub fn set_mood(&mut self, mood: Mood, cx: &mut Context<Self>) {
        self.mood = mood;
        cx.notify();
    }

    pub fn set_crash(&mut self, number: u32, text: &str, cx: &mut Context<Self>) {
        self.shown = (number > 0).then(|| {
            let report = Report::parse(text);
            Shown {
                number,
                text: text.to_string(),
                sources: locate(self.symbols.as_ref(), &report),
                report,
            }
        });
        cx.notify();
    }

    /// An empty path means no symbols
    pub fn set_elf(&mut self, path: &str, cx: &mut Context<Self>) {
        let path = path.trim();
        self.symbols = None;
        self.symbols_error = None;
        if !path.is_empty() {
            match Symbols::load(Path::new(path)) {
                Ok(symbols) => self.symbols = Some(symbols),
                Err(error) => self.symbols_error = Some(error),
            }
        }
        if let Some(shown) = &mut self.shown {
            shown.sources = locate(self.symbols.as_ref(), &shown.report);
        }
        cx.notify();
    }
}

fn locate(symbols: Option<&Symbols>, report: &Report) -> Vec<Option<SourceLine>> {
    symbols.map_or_else(Vec::new, |symbols| symbols.locate_all(report))
}

fn panel(heading: &str) -> Div {
    widgets::panel(heading.to_string())
        .gap_1()
        .font_family(theme::data_font())
        .text_size(theme::data_size())
}

fn source_text(sources: &[Option<SourceLine>], index: usize) -> Option<SharedString> {
    sources
        .get(index)
        .and_then(Option::as_ref)
        .map(|source| source.to_string().into())
}

fn header_text(shown: &Shown) -> Div {
    let report = &shown.report;
    let mut block = div().flex().flex_col().gap_1().child(
        div()
            .text_size(px(theme::TITLE_SIZE + 8.))
            .font_weight(FontWeight::BOLD)
            .text_color(theme::title())
            .child(report.title()),
    );
    let data = || {
        div()
            .font_family(theme::data_font())
            .text_size(theme::data_size())
    };
    let detail = report.detail();
    if !detail.is_empty() {
        block = block.child(data().text_color(theme::value()).child(detail));
    }
    if let (Some(index), Some(place)) = (report.place_index(), report.place()) {
        let mut row = data()
            .flex()
            .gap_3()
            .child(div().child(format!("in {}", place.label())))
            .child(div().text_color(theme::muted()).child(place.module.clone()));
        if let Some(source) = source_text(&shown.sources, index) {
            row = row.child(div().text_color(theme::cat()).child(source));
        }
        block = block.child(row);
    }
    let facts = report.facts();
    if !facts.is_empty() {
        block = block.child(data().text_color(theme::muted()).child(facts));
    }
    block
}

fn header(shown: &Shown) -> Div {
    div()
        .flex()
        .items_center()
        .gap_6()
        .child(cat(Mood::Sad, 110.))
        .child(header_text(shown))
}

fn frame_row(shown: &Shown, index: usize, frame: &Frame, highlighted: bool) -> Div {
    let color = if highlighted {
        theme::value()
    } else if frame.system {
        theme::muted()
    } else {
        theme::text()
    };
    let mut row = div()
        .flex()
        .gap_3()
        .child(
            div()
                .w(px(12.))
                .flex_none()
                .text_color(theme::value())
                .child(if highlighted { ">" } else { "" }),
        )
        .child(div().text_color(color).child(frame.label()))
        .child(div().text_color(theme::muted()).child(frame.module.clone()));
    if let Some(source) = source_text(&shown.sources, index) {
        row = row.child(div().text_color(theme::cat()).child(source));
    }
    row
}

fn stack_panel(shown: &Shown) -> impl IntoElement {
    let frames = &shown.report.frames;
    let highlighted = shown.report.first_program_frame();
    let mut rows = div().flex().flex_col();
    if frames.is_empty() {
        rows = rows.child(div().text_color(theme::muted()).child("No stack trace"));
    }
    for (index, frame) in frames.iter().enumerate() {
        rows = rows.child(frame_row(shown, index, frame, Some(index) == highlighted));
    }
    panel("Stack trace").flex_1().child(rows)
}

fn log_panel(report: &Report) -> impl IntoElement {
    let mut rows = div().flex().flex_col();
    for line in &report.log {
        rows = rows.child(div().child(line.clone()));
    }
    panel("Log").flex_1().child(rows)
}

fn registers_panel(registers: &[u32; 32]) -> impl IntoElement {
    let column = |first: usize| {
        div()
            .flex()
            .flex_col()
            .children((first..first + 16).map(|number| {
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .w(px(40.))
                            .text_color(theme::muted())
                            .child(format!("r{number}")),
                    )
                    .child(format!("{:08x}", registers[number]))
            }))
    };
    panel("Registers")
        .flex_none()
        .child(div().flex().gap_6().child(column(0)).child(column(16)))
}

fn parsed(shown: &Shown) -> impl IntoElement {
    let report = &shown.report;
    let mut panels = div().flex().items_start().gap_4();
    panels = if report.kind == Kind::Fatal {
        panels.child(log_panel(report).into_any_element())
    } else {
        panels.child(stack_panel(shown).into_any_element())
    };
    if let Some(registers) = &report.registers {
        panels = panels.child(registers_panel(registers));
    }
    let mut footer = format!("Agent crash {}", shown.number);
    if let Some(count) = report.crash_count {
        footer = format!("Crash #{count}, {footer}");
    }
    div()
        .id("crash-report")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .gap_4()
        .child(header(shown))
        .child(panels)
        .child(
            div()
                .font_family(theme::data_font())
                .text_size(theme::data_size())
                .text_color(theme::muted())
                .child(footer),
        )
}

fn raw_text(text: &str) -> impl IntoElement {
    div()
        .id("raw-text")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p_4()
        .rounded(px(theme::PANEL_RADIUS))
        .bg(theme::panel())
        .font_family(theme::data_font())
        .text_size(theme::data_size())
        .children(
            text.split(['\r', '\n'])
                .filter(|line| !line.is_empty())
                .map(|line| div().whitespace_nowrap().child(logs::plain_text(line))),
        )
}

impl Render for CrashView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut notes = div().flex().flex_col().gap_1();
        if let Some(error) = &self.symbols_error {
            notes = notes.child(
                div()
                    .text_color(theme::nose())
                    .child(format!("Program ELF: {error}")),
            );
        }
        let toggle = button("raw-toggle", "Raw text")
            .when(self.raw, |toggle| toggle.bg(theme::panel()))
            .on_click(cx.listener(|view, _, _, cx| {
                view.raw = !view.raw;
                cx.notify();
            }));
        let body = match &self.shown {
            None => widgets::empty_state(self.mood, "No crash since the agent started")
                .into_any_element(),
            Some(shown) if self.raw => raw_text(&shown.text).into_any_element(),
            Some(shown) => parsed(shown).into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .p_4()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_start()
                    .child(div().flex_1().child(notes))
                    .when(self.shown.is_some(), |row| row.child(toggle)),
            )
            .child(body)
    }
}
