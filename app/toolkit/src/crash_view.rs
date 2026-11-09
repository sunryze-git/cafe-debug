//! The Crash tab: the last crash laid out like the crash screen

use std::path::Path;

use gpui::{Context, Div, FontWeight, ScrollHandle, SharedString, Window, div, prelude::*, px};
use report::symbols::{SourceLine, Symbols};
use report::{Frame, Kind, Report};

use crate::scrollbar::{Scrollbar, Scrolled};
use crate::theme;
use crate::widgets::{self, button, notice_bar, tooltip};

struct Shown {
    text: String,
    report: Report,
    sources: Vec<Option<SourceLine>>,
}

/// A crash taken from the history, shown in place of the live one
struct Recorded {
    label: String,
    shown: Shown,
}

pub struct CrashView {
    /// The last crash the agent reported
    shown: Option<Shown>,
    recorded: Option<Recorded>,
    symbols: Option<Symbols>,
    symbols_error: Option<String>,
    raw: bool,
    report_scroll: ScrollHandle,
    report_scrollbar: Scrollbar,
    raw_scroll: ScrollHandle,
    raw_scrollbar: Scrollbar,
}

impl Default for CrashView {
    fn default() -> Self {
        let (report_scroll, raw_scroll) = (ScrollHandle::new(), ScrollHandle::new());
        CrashView {
            shown: None,
            recorded: None,
            symbols: None,
            symbols_error: None,
            raw: false,
            report_scrollbar: Scrollbar::new(Scrolled::Area(report_scroll.clone())),
            report_scroll,
            raw_scrollbar: Scrollbar::new(Scrolled::Area(raw_scroll.clone())),
            raw_scroll,
        }
    }
}

impl CrashView {
    fn show(&self, text: &str) -> Shown {
        let report = Report::parse(text);
        Shown {
            text: text.to_string(),
            sources: locate(self.symbols.as_ref(), &report),
            report,
        }
    }

    /// `number` is the agent's count of crashes, 0 when there was none. A different crash than the one shown
    /// before ends the view of a recorded crash.
    pub fn set_crash(&mut self, number: u32, text: &str, cx: &mut Context<Self>) {
        let changed = number > 0 && self.shown.as_ref().is_none_or(|shown| shown.text != text);
        self.shown = (number > 0).then(|| self.show(text));
        if changed {
            self.recorded = None;
        }
        cx.notify();
    }

    /// Shows a crash from the history; `label` says which
    pub fn show_recorded(&mut self, label: String, text: &str, cx: &mut Context<Self>) {
        self.recorded = Some(Recorded {
            label,
            shown: self.show(text),
        });
        self.raw = false;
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
        let symbols = self.symbols.as_ref();
        let recorded = self.recorded.as_mut().map(|recorded| &mut recorded.shown);
        for shown in self.shown.iter_mut().chain(recorded) {
            shown.sources = locate(symbols, &shown.report);
        }
        cx.notify();
    }

    fn current(&self) -> Option<&Shown> {
        match &self.recorded {
            Some(recorded) => Some(&recorded.shown),
            None => self.shown.as_ref(),
        }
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
    let mut block = div().flex().flex_none().flex_col().gap_1().child(
        div()
            .flex_none()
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

fn parsed(shown: &Shown, scroll: &ScrollHandle, scrollbar: &Scrollbar) -> impl IntoElement {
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
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .id("crash-report")
                .flex()
                .flex_col()
                .size_full()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .gap_4()
                .pr_4()
                .child(header_text(shown))
                .child(panels)
                .when_some(report.crash_count, |view, count| {
                    view.child(
                        div()
                            .font_family(theme::data_font())
                            .text_size(theme::data_size())
                            .text_color(theme::muted())
                            .child(format!("Crash #{count}")),
                    )
                }),
        )
        .child(scrollbar.element())
}

fn raw_text(text: &str, scroll: &ScrollHandle, scrollbar: &Scrollbar) -> impl IntoElement {
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .rounded(px(theme::PANEL_RADIUS))
        .bg(theme::panel())
        .child(
            div()
                .id("raw-text")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .p_4()
                .font_family(theme::data_font())
                .text_size(theme::data_size())
                .children(
                    text.split(['\r', '\n'])
                        .filter(|line| !line.is_empty())
                        .map(|line| div().whitespace_nowrap().child(logs::plain_text(line))),
                ),
        )
        .child(scrollbar.element())
}

impl Render for CrashView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut notes = div().flex().flex_col().gap_1();
        if let Some(error) = &self.symbols_error {
            notes = notes.child(
                div()
                    .id("elf-error")
                    .text_color(theme::nose())
                    .tooltip(tooltip(error.clone()))
                    .child("The program's ELF could not be read"),
            );
        }
        let toggle = button("raw-toggle", "Raw text")
            .when(self.raw, |toggle| toggle.bg(theme::panel()))
            .on_click(cx.listener(|view, _, _, cx| {
                view.raw = !view.raw;
                cx.notify();
            }));
        let view = div().relative().flex().flex_col().size_full().p_4().gap_3();
        let Some(shown) = self.current() else {
            return view
                .child(notes)
                .child(widgets::empty_state("No crash yet"));
        };
        let body = if self.raw {
            raw_text(&shown.text, &self.raw_scroll, &self.raw_scrollbar).into_any_element()
        } else {
            parsed(shown, &self.report_scroll, &self.report_scrollbar).into_any_element()
        };
        view.when_some(self.recorded.as_ref(), |view, recorded| {
            view.child(notice_bar(recorded.label.clone()).child(
                button("live-crash", "Back to live").on_click(cx.listener(|view, _, _, cx| {
                    view.recorded = None;
                    cx.notify();
                })),
            ))
        })
        .child(
            div()
                .flex()
                .flex_none()
                .items_start()
                .child(div().flex_1().child(notes))
                .child(toggle),
        )
        .child(body)
    }
}
