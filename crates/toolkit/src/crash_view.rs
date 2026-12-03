//! The Crash tab: the last crash laid out like the crash screen

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use gpui::{
    ClipboardItem, Context, Div, FontWeight, PathPromptOptions, ScrollHandle, SharedString, Window,
    div, prelude::*, px,
};
use report::symbols::{SourceLine, Symbols};
use report::{Frame, Kind, Report};

use crate::scrollbar::{Scrollbar, Scrolled};
use crate::theme;
use crate::widgets::{self, Card, button, notice_bar, primary_button, tooltip};

const MAX_IMPORT_SIZE: u64 = 1024 * 1024;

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

#[derive(Debug)]
struct ImportedReport {
    text: String,
    report: Report,
}

pub struct CrashView {
    /// The last crash the agent reported
    shown: Option<Shown>,
    recorded: Option<Recorded>,
    symbols: Option<Symbols>,
    symbols_error: Option<String>,
    raw: bool,
    more_actions: bool,
    action_status: Option<(String, bool)>,
    import_generation: u64,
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
            more_actions: false,
            action_status: None,
            import_generation: 0,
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

    /// A nonzero live crash ends the recorded view.
    pub fn set_crash(&mut self, number: u32, text: &str, cx: &mut Context<Self>) {
        self.shown = (number > 0).then(|| self.show(text));

        if number > 0 {
            self.recorded = None;
            self.raw = false;
            self.more_actions = false;
            self.action_status = None;
        }

        cx.notify();
    }

    /// Shows a crash from the history; `label` says which
    pub fn show_recorded(&mut self, label: String, text: &str, cx: &mut Context<Self>) {
        self.import_generation = self.import_generation.wrapping_add(1);
        self.recorded = Some(Recorded {
            label,
            shown: self.show(text),
        });

        self.raw = false;
        self.more_actions = false;
        self.action_status = None;
        cx.notify();
    }

    /// Clears crash content when the selected console changes.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.import_generation = self.import_generation.wrapping_add(1);
        self.shown = None;
        self.recorded = None;
        self.raw = false;
        self.more_actions = false;
        self.action_status = None;
        cx.notify();
    }

    fn copy_report(&mut self, raw: bool, cx: &mut Context<Self>) {
        let Some(shown) = self.current() else { return };
        let text = if raw {
            shown.text.clone()
        } else {
            readable_report(shown)
        };

        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.action_status = Some((
            if raw {
                "Raw report copied"
            } else {
                "Readable report copied"
            }
            .to_string(),
            false,
        ));
        cx.notify();
    }

    fn export_report(&mut self, raw: bool, cx: &mut Context<Self>) {
        let Some(shown) = self.current() else { return };
        let text = if raw {
            shown.text.clone()
        } else {
            readable_report(shown)
        };

        let filename = if raw {
            "crash-report-raw.txt"
        } else {
            "crash-report.txt"
        };

        let receiver = cx.prompt_for_new_path(Path::new("."), Some(filename));
        self.action_status = Some(("Choose where to save the report".to_string(), false));
        cx.notify();

        cx.spawn(async move |this, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(path))) => {
                    let write_path = path.clone();
                    cx.background_executor()
                        .spawn(async move {
                            std::fs::write(&write_path, text).map_err(|error| error.to_string())
                        })
                        .await
                        .map(|()| path)
                }
                Ok(Ok(None)) => {
                    let _ = this.update(cx, |view, cx| {
                        view.action_status = Some(("Export cancelled".to_string(), false));
                        cx.notify();
                    });
                    return;
                }
                Ok(Err(error)) => Err(error.to_string()),
                Err(_) => Err("The save dialog closed unexpectedly".to_string()),
            };

            let _ = this.update(cx, |view, cx| {
                view.action_status = Some(match result {
                    Ok(path) => (format!("Saved {}", path.display()), false),
                    Err(error) => (format!("Could not save report: {error}"), true),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_report(&mut self, cx: &mut Context<Self>) {
        self.import_generation = self.import_generation.wrapping_add(1);
        let generation = self.import_generation;
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open Wii U crash log".into()),
        });

        cx.spawn(async move |this, cx| match receiver.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |view, cx| {
                        if generation == view.import_generation {
                            view.open_report_path(path, cx);
                        }
                    });
                }
            }
            Ok(Err(error)) => {
                let _ = this.update(cx, |view, cx| {
                    if generation == view.import_generation {
                        view.action_status =
                            Some((format!("Could not open report: {error}"), true));
                        cx.notify();
                    }
                });
            }
            Ok(Ok(None)) => {}
            Err(_) => {
                let _ = this.update(cx, |view, cx| {
                    if generation == view.import_generation {
                        view.action_status =
                            Some(("The open dialog closed unexpectedly".into(), true));
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub fn open_report_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.import_generation = self.import_generation.wrapping_add(1);
        let generation = self.import_generation;
        self.action_status = Some(("Opening report".into(), false));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let read_path = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move { read_imported_report(&read_path) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if generation != view.import_generation {
                    return;
                }

                match result {
                    Ok(imported) => {
                        let filename = path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("report");
                        let label = format!("Imported crash log: {filename}");
                        let shown = Shown {
                            text: imported.text,
                            sources: locate(view.symbols.as_ref(), &imported.report),
                            report: imported.report,
                        };

                        view.recorded = Some(Recorded { label, shown });
                        view.raw = false;
                        view.more_actions = false;
                        view.action_status = None;
                    }
                    Err(error) => {
                        view.action_status =
                            Some((format!("Could not open report: {error}"), true));
                    }
                }

                cx.notify();
            });
        })
        .detach();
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

fn read_imported_report(path: &Path) -> Result<ImportedReport, String> {
    let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("the selected path is not a regular file".into());
    }

    if metadata.len() > MAX_IMPORT_SIZE {
        return Err("the report is larger than 1 MiB".into());
    }

    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|error| error.to_string())?
        .take(MAX_IMPORT_SIZE + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_IMPORT_SIZE {
        return Err("the report is larger than 1 MiB".into());
    }

    let text = String::from_utf8(bytes).map_err(|_| "the report is not UTF-8 text".to_string())?;
    if text.trim().is_empty() {
        return Err("the report file is empty".into());
    }

    if text.contains("COS encountered unrecoverable") {
        let report = Report::parse(&text);
        return Ok(ImportedReport { text, report });
    }

    Err("choose a raw Wii U crash log such as crash.txt or a .log file".into())
}

fn locate(symbols: Option<&Symbols>, report: &Report) -> Vec<Option<SourceLine>> {
    symbols.map_or_else(Vec::new, |symbols| symbols.locate_all(report))
}

fn readable_report(shown: &Shown) -> String {
    let report = &shown.report;
    let mut text = format!("{}\n", report.title());
    let detail = report.detail();
    if !detail.is_empty() {
        text.push_str(&detail);
        text.push('\n');
    }

    if !report.program.is_empty() {
        text.push_str(&format!("Program: {}\n", report.program));
    }

    if report.kind != Kind::Fatal {
        text.push_str(&format!(
            "Thread: {}\nCore: {}\n",
            report.process, report.core
        ));
    }

    if !report.uptime.is_empty() {
        text.push_str(&format!("Uptime: {}\n", report.uptime));
    }

    if let Some(count) = report.crash_count {
        text.push_str(&format!("Crash: #{count}\n"));
    }

    if report.kind == Kind::Fatal {
        if !report.log.is_empty() {
            text.push_str("\nLog\n");
            for line in &report.log {
                text.push_str(line);
                text.push('\n');
            }
        }
        return text;
    }

    if !report.frames.is_empty() {
        let labels: Vec<_> = report.frames.iter().map(Frame::label).collect();
        let width = labels.iter().map(String::len).max().unwrap_or(0);
        text.push_str("\nStack trace\n");
        let highlighted = report.first_program_frame();

        for (index, (frame, label)) in report.frames.iter().zip(labels).enumerate() {
            let marker = if Some(index) == highlighted { '>' } else { ' ' };
            text.push_str(&format!("{marker} {label:<width$}  {}", frame.module));
            if let Some(Some(source)) = shown.sources.get(index) {
                text.push_str(&format!("  {source}"));
            }
            text.push('\n');
        }
    } else {
        text.push_str("\nNo stack trace\n");
    }

    if let Some(registers) = &report.registers {
        text.push_str("\nRegisters\n");

        for row in 0..16 {
            text.push_str(&format!(
                "r{row:<2} {:08x}   r{:<2} {:08x}\n",
                registers[row],
                row + 16,
                registers[row + 16]
            ));
        }
    }

    text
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
            .text_size(px(theme::PAGE_TITLE_SIZE))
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
        block = block.child(
            data()
                .text_size(px(theme::body_size() + 4.))
                .text_color(theme::value())
                .child(detail),
        );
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

    if !report.program.is_empty() {
        block = block.child(
            data()
                .text_color(theme::cat())
                .child(format!("Program {}", report.program)),
        );
    }

    if report.kind != Kind::Fatal {
        block = block.child(
            data()
                .text_color(theme::muted())
                .child(format!("Thread {}   Core {}", report.process, report.core)),
        );
    }

    if !report.uptime.is_empty() {
        block = block.child(
            data()
                .text_color(theme::muted())
                .child(format!("Uptime {}", report.uptime)),
        );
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
        .card()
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

        let view = div().relative().flex().flex_col().size_full().gap_3();
        let Some(shown) = self.current() else {
            let status = self.action_status.as_ref().map(|(text, failed)| {
                div()
                    .id("crash-action-status")
                    .text_size(px(theme::small_size()))
                    .text_color(if *failed {
                        theme::nose()
                    } else {
                        theme::muted()
                    })
                    .child(text.clone())
            });

            return view
                .child(notes)
                .child(
                    widgets::panel("Crash report")
                        .child(div().text_color(theme::muted()).child(
                            "Review the latest console crash or open a saved raw crash log.",
                        ))
                        .child(
                            div()
                                .flex()
                                .child(primary_button("open-report", "Open crash log").on_click(
                                    cx.listener(|view, _, _, cx| view.choose_report(cx)),
                                )),
                        ),
                )
                .when_some(status, |view, status| view.child(status))
                .child(widgets::empty_state("No crash report loaded"));
        };

        let open_report = button("open-report", "Open crash log")
            .on_click(cx.listener(|view, _, _, cx| view.choose_report(cx)));
        let body = if self.raw {
            raw_text(&shown.text, &self.raw_scroll, &self.raw_scrollbar).into_any_element()
        } else {
            parsed(shown, &self.report_scroll, &self.report_scrollbar).into_any_element()
        };

        let toggle_actions = button(
            "crash-more-actions",
            if self.more_actions {
                "Fewer actions"
            } else {
                "More actions"
            },
        )
        .on_click(cx.listener(|view, _, _, cx| {
            view.more_actions = !view.more_actions;
            cx.notify();
        }));

        let actions = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(open_report)
            .child(
                button("copy-readable", "Copy report")
                    .on_click(cx.listener(|view, _, _, cx| view.copy_report(false, cx))),
            )
            .child(toggle_actions)
            .when(self.more_actions, |actions| {
                actions.child(widgets::reveal(
                    "copy-raw-reveal",
                    button("copy-raw", "Copy raw")
                        .on_click(cx.listener(|view, _, _, cx| view.copy_report(true, cx))),
                ))
            })
            .when(self.more_actions, |actions| {
                actions.child(widgets::reveal(
                    "export-readable-reveal",
                    button("export-readable", "Export report")
                        .on_click(cx.listener(|view, _, _, cx| view.export_report(false, cx))),
                ))
            })
            .when(self.more_actions, |actions| {
                actions.child(widgets::reveal(
                    "export-raw-reveal",
                    button("export-raw", "Export raw")
                        .on_click(cx.listener(|view, _, _, cx| view.export_report(true, cx))),
                ))
            })
            .when(self.more_actions, |actions| {
                actions.child(widgets::reveal(
                    "raw-toggle-reveal",
                    widgets::segments().children(
                        [(false, "Parsed report"), (true, "Raw text")].map(|(raw, label)| {
                            let item = widgets::segment(
                                ("raw-toggle", raw as usize),
                                label,
                                self.raw == raw,
                            );
                            if self.raw == raw {
                                item
                            } else {
                                item.on_click(cx.listener(move |view, _, _, cx| {
                                    view.raw = raw;
                                    cx.notify();
                                }))
                            }
                        }),
                    ),
                ))
            });

        let status = self.action_status.as_ref().map(|(text, failed)| {
            div()
                .id("crash-action-status")
                .text_size(px(theme::small_size()))
                .text_color(if *failed {
                    theme::nose()
                } else {
                    theme::muted()
                })
                .child(text.clone())
        });

        view.when_some(self.recorded.as_ref(), |view, recorded| {
            view.child(notice_bar(recorded.label.clone()).child(
                button("live-crash", "Back to live").on_click(cx.listener(|view, _, _, cx| {
                    view.recorded = None;
                    view.raw = false;
                    view.action_status = None;
                    cx.notify();
                })),
            ))
        })
        .when(self.recorded.is_none(), |view| {
            view.child(notice_bar("Live console report"))
        })
        .child(
            div()
                .flex()
                .flex_none()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_start()
                        .child(div().flex_1().child(notes))
                        .when_some(status, |bar, status| bar.child(status)),
                )
                .child(actions),
        )
        .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "wiiu-crash-import-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn reads_a_raw_crash_log() {
        let path = scratch_path("valid");
        let raw = "00;00;47;100: Core1: Instruction at 0x0C000284 (from SRR0) invalid access of 0x000003A4 (value from DAR)\n00;00;47;100: --Proc15-Core1--------- OSContext 0x100457E0 --------------------\n00;00;47;100: SRR0  = 0x0C000284\n00:00:47:314: COS encountered unrecoverable error...\n";
        std::fs::write(&path, raw).unwrap();
        let imported = read_imported_report(&path).unwrap();
        assert_eq!(imported.text, raw);
        assert_eq!(imported.report.kind, Kind::Memory);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn rejects_empty_and_unrecognized_files() {
        for (name, contents, expected) in [
            ("empty", "", "empty"),
            ("unknown", "just a random text file", "raw Wii U crash log"),
        ] {
            let path = scratch_path(name);
            std::fs::write(&path, contents).unwrap();
            assert!(read_imported_report(&path).unwrap_err().contains(expected));
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn rejects_oversized_and_nonregular_paths() {
        let oversized = scratch_path("oversized");
        std::fs::write(&oversized, vec![b'x'; MAX_IMPORT_SIZE as usize + 1]).unwrap();
        assert!(
            read_imported_report(&oversized)
                .unwrap_err()
                .contains("larger than 1 MiB")
        );
        let _ = std::fs::remove_file(oversized);

        let directory = scratch_path("directory");
        std::fs::create_dir(&directory).unwrap();
        assert!(
            read_imported_report(&directory)
                .unwrap_err()
                .contains("not a regular file")
        );
        let _ = std::fs::remove_dir(directory);
    }
}
