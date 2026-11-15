//! The History tab: the sessions and crashes the app recorded

use std::time::Duration;

use gpui::{
    Context, Div, EventEmitter, FontWeight, ScrollHandle, Stateful, UniformListScrollHandle,
    Window, div, prelude::*, px, uniform_list,
};
use history::{ArchiveCrash, SessionInfo, Stamp, Store, StoredCrash};

use crate::connection::ArchiveUpdate;
use crate::scrollbar::{Scrollbar, Scrolled};
use crate::theme;
use crate::widgets::{button, chip, empty_state, tooltip};

const REFRESH_INTERVAL: Duration = Duration::from_secs(3);
const SESSION_ROW_HEIGHT: f32 = 52.;
const CRASH_ROW_HEIGHT: f32 = 28.;
const SESSION_LIST_WIDTH: f32 = 460.;
const UNKNOWN_PROGRAM: &str = "Unknown";

#[derive(Clone)]
pub enum HistoryEvent {
    OpenCrash {
        session: String,
        n: u32,
        time: Stamp,
    },
    OpenLog {
        session: String,
        start: Stamp,
    },
    /// A crash of the console's fatal log archive fetched from `console`
    OpenArchiveCrash {
        console: String,
        file: String,
        when: Option<Stamp>,
    },
    FetchArchive,
}

impl EventEmitter<HistoryEvent> for HistoryView {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Sessions,
    Crashes,
    Archive,
}

/// A row of a list of crashes, whichever record it comes from
#[derive(Clone)]
struct Listed {
    when: String,
    program: String,
    title: String,
    detail: String,
    number: Option<u32>,
    open: HistoryEvent,
}

impl Listed {
    fn recorded(crash: &StoredCrash, number: Option<u32>) -> Listed {
        let record = &crash.record;
        Listed {
            when: record.time.date_and_clock(),
            program: record.program.clone(),
            title: record.title.clone(),
            detail: record.detail.clone(),
            number,
            open: HistoryEvent::OpenCrash {
                session: crash.session.clone(),
                n: record.n,
                time: record.time,
            },
        }
    }

    fn archived(crash: &ArchiveCrash, console: &str) -> Listed {
        Listed {
            when: crash.when().map(Stamp::date_and_clock).unwrap_or_default(),
            program: crash.program.clone(),
            title: crash.title.clone(),
            detail: crash.detail.clone(),
            number: Some(crash.lifetime_number),
            open: HistoryEvent::OpenArchiveCrash {
                console: console.to_string(),
                file: crash.file.clone(),
                when: crash.when(),
            },
        }
    }
}

/// How the fetch of the console's archive stands
#[derive(Debug, Clone, PartialEq, Eq)]
enum Fetch {
    Idle,
    Fetching { done: usize, total: usize },
    Done { changed: usize, total: usize },
    Failed(String),
}

pub struct HistoryView {
    store: Store,
    sessions: Vec<SessionInfo>,
    crashes: Vec<StoredCrash>,
    archive: Vec<ArchiveCrash>,
    /// The address the archive is fetched from and read for
    console: String,
    connected: bool,
    fetch: Fetch,
    page: Page,
    selected: Option<String>,
    compact_detail: bool,
    /// Only the crashes of this program
    program: Option<String>,
    sessions_scroll: UniformListScrollHandle,
    sessions_scrollbar: Scrollbar,
    crashes_scroll: UniformListScrollHandle,
    crashes_scrollbar: Scrollbar,
    detail_scroll: ScrollHandle,
    detail_scrollbar: Scrollbar,
}

/// `42s`, `4m 12s`, `1h 05m`
fn format_duration(millis: i64) -> String {
    let seconds = millis.max(0) / 1000;
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m {:02}s", seconds / 60, seconds % 60),
        _ => format!("{}h {:02}m", seconds / 3600, seconds / 60 % 60),
    }
}

fn program_label(program: &str) -> &str {
    if program.is_empty() {
        UNKNOWN_PROGRAM
    } else {
        program
    }
}

fn crashes_word(count: usize) -> String {
    format!("{count} {}", if count == 1 { "crash" } else { "crashes" })
}

impl HistoryView {
    pub fn new(store: Store, console: String, cx: &mut Context<Self>) -> HistoryView {
        cx.spawn(async move |this, cx| {
            loop {
                if this.update(cx, |view, cx| view.reload(cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(REFRESH_INTERVAL).await;
            }
        })
        .detach();
        let (sessions_scroll, crashes_scroll) = (
            UniformListScrollHandle::new(),
            UniformListScrollHandle::new(),
        );
        let detail_scroll = ScrollHandle::new();
        HistoryView {
            store,
            sessions: Vec::new(),
            crashes: Vec::new(),
            archive: Vec::new(),
            console,
            connected: false,
            fetch: Fetch::Idle,
            page: Page::Sessions,
            selected: None,
            compact_detail: false,
            program: None,
            sessions_scrollbar: Scrollbar::new(Scrolled::List(sessions_scroll.clone())),
            sessions_scroll,
            crashes_scrollbar: Scrollbar::new(Scrolled::List(crashes_scroll.clone())),
            crashes_scroll,
            detail_scrollbar: Scrollbar::new(Scrolled::Area(detail_scroll.clone())),
            detail_scroll,
        }
    }

    pub fn console(&self) -> &str {
        &self.console
    }

    /// The archive of another console is listed
    pub fn set_console(&mut self, console: String, cx: &mut Context<Self>) {
        self.console = console;
        self.fetch = Fetch::Idle;
        self.reload(cx);
    }

    /// The fetch needs a connection, so the button is there only while there is one
    pub fn set_connected(&mut self, connected: bool, cx: &mut Context<Self>) {
        if self.connected != connected {
            self.connected = connected;
            cx.notify();
        }
    }

    /// The progress of the fetch the connection is making
    pub fn set_fetch(&mut self, update: ArchiveUpdate, cx: &mut Context<Self>) {
        self.fetch = match update {
            ArchiveUpdate::Progress { done, total } => Fetch::Fetching { done, total },
            ArchiveUpdate::Done { changed, total } => Fetch::Done { changed, total },
            ArchiveUpdate::Failed(reason) => Fetch::Failed(reason),
        };
        if matches!(self.fetch, Fetch::Done { .. }) {
            self.reload(cx);
        }
        cx.notify();
    }

    /// Reads the sessions and the archive again, off the interface's thread
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let (store, console) = (self.store.clone(), self.console.clone());
        cx.spawn(async move |this, cx| {
            let (sessions, archive) = cx
                .background_executor()
                .spawn(async move { (store.sessions(), store.archive_crashes(&console)) })
                .await;
            let _ = this.update(cx, |view, cx| view.set_loaded(sessions, archive, cx));
        })
        .detach();
    }

    fn set_loaded(
        &mut self,
        sessions: Vec<SessionInfo>,
        archive: Vec<ArchiveCrash>,
        cx: &mut Context<Self>,
    ) {
        if sessions == self.sessions && archive == self.archive {
            return;
        }
        self.crashes = StoredCrash::of_sessions(&sessions);
        self.sessions = sessions;
        self.archive = archive;
        if self.selected_session().is_none() {
            self.selected = None;
        }
        if self
            .program
            .as_ref()
            .is_some_and(|program| !self.programs().iter().any(|(name, _)| name == program))
        {
            self.program = None;
        }
        cx.notify();
    }

    /// The rows of the crash list of the page, before the program filter
    fn all_listed(&self) -> Vec<Listed> {
        match self.page {
            Page::Archive => self
                .archive
                .iter()
                .map(|crash| Listed::archived(crash, &self.console))
                .collect(),
            _ => self
                .crashes
                .iter()
                .map(|crash| Listed::recorded(crash, crash.record.lifetime_number))
                .collect(),
        }
    }

    /// The session picked, else the newest
    fn selected_session(&self) -> Option<&SessionInfo> {
        self.selected
            .as_ref()
            .and_then(|id| self.sessions.iter().find(|session| &session.id == id))
            .or_else(|| self.sessions.first())
    }

    /// The programs that crashed on the page, with how many times, the most first
    fn programs(&self) -> Vec<(String, usize)> {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for crash in self.all_listed() {
            let name = program_label(&crash.program);
            match counts.iter_mut().find(|(known, _)| known == name) {
                Some((_, count)) => *count += 1,
                None => counts.push((name.to_string(), 1)),
            }
        }
        counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        counts
    }

    /// The crashes of the page the program filter lets through
    fn shown_crashes(&self) -> Vec<Listed> {
        self.all_listed()
            .into_iter()
            .filter(|crash| {
                self.program
                    .as_deref()
                    .is_none_or(|program| program_label(&crash.program) == program)
            })
            .collect()
    }

    fn page_bar(&self, cx: &mut Context<Self>) -> Div {
        let page = |id: &'static str, label: String, page: Page| {
            chip(id, label, self.page == page, theme::heading()).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.page = page;
                    view.program = None;
                    cx.notify();
                },
            ))
        };
        let mut bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(page(
                "page-sessions",
                format!("Sessions {}", self.sessions.len()),
                Page::Sessions,
            ))
            .child(page(
                "page-crashes",
                format!("Crashes {}", self.crashes.len()),
                Page::Crashes,
            ))
            .child(page(
                "page-archive",
                "Console archive".to_string(),
                Page::Archive,
            ));
        if self.page != Page::Sessions && !self.all_listed().is_empty() {
            bar = bar.child(div().w(px(16.))).child(self.program_chip(
                "program-all",
                "All programs".to_string(),
                None,
                cx,
            ));
            for (index, (name, count)) in self.programs().into_iter().enumerate() {
                bar = bar.child(self.program_chip(
                    ("program", index),
                    format!("{name} {count}"),
                    Some(name),
                    cx,
                ));
            }
        }
        bar
    }

    fn program_chip(
        &self,
        id: impl Into<gpui::ElementId>,
        label: String,
        program: Option<String>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        chip(id, label, self.program == program, theme::cat()).on_click(cx.listener(
            move |view, _, _, cx| {
                view.program = program.clone();
                cx.notify();
            },
        ))
    }

    fn session_row(&self, index: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let session = &self.sessions[index];
        let id = session.id.clone();
        let selected = self
            .selected_session()
            .is_some_and(|picked| picked.id == session.id);
        let programs = session.program_names().join(", ");
        let crashes = session.crashes.len();
        div()
            .id(("session", index))
            .flex()
            .flex_col()
            .justify_center()
            .w_full()
            .h(px(SESSION_ROW_HEIGHT))
            .px_4()
            .cursor_pointer()
            .when(selected, |row| row.bg(theme::panel_hover()))
            .hover(|style| style.bg(theme::panel_hover()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .font_family(theme::data_font())
                    .text_size(theme::data_size())
                    .child(div().flex_1().child(session.start.date_and_clock()))
                    .when(crashes > 0, |row| {
                        row.child(div().text_color(theme::nose()).child(crashes_word(crashes)))
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .font_family(theme::data_small_font())
                    .text_size(theme::data_small_size())
                    .text_color(theme::muted())
                    .child(
                        div()
                            .flex_none()
                            .child(format_duration(session.duration_millis())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_color(theme::cat())
                            .child(programs),
                    ),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                view.selected = Some(id.clone());
                view.compact_detail = true;
                cx.notify();
            }))
    }

    fn session_list(&self, cx: &mut Context<Self>, compact: bool) -> Div {
        div()
            .relative()
            .flex_none()
            .when(compact, |list| list.flex_1().min_w_0())
            .when(!compact, |list| list.w(px(SESSION_LIST_WIDTH)))
            .py_2()
            .overflow_hidden()
            .rounded(px(theme::PANEL_RADIUS))
            .bg(theme::panel())
            .child(
                uniform_list(
                    "session-rows",
                    self.sessions.len(),
                    cx.processor(|view, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|index| view.session_row(index, cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(self.sessions_scroll.clone())
                .size_full(),
            )
            .child(self.sessions_scrollbar.element())
    }

    fn heading(text: &'static str) -> Div {
        div()
            .font_weight(FontWeight::BOLD)
            .text_color(theme::heading())
            .child(text)
    }

    fn fact(label: &'static str, value: String) -> Div {
        div()
            .flex()
            .gap_3()
            .child(div().w(px(80.)).text_color(theme::muted()).child(label))
            .child(div().child(value))
    }

    fn crash_line(
        &self,
        index: usize,
        session: &SessionInfo,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let crash = &session.crashes[index];
        let (id, n, time) = (session.id.clone(), crash.n, crash.time);
        div()
            .id(("session-crash", index))
            .flex()
            .gap_3()
            .px_2()
            .rounded(px(theme::CONTROL_RADIUS))
            .cursor_pointer()
            .font_family(theme::data_font())
            .text_size(theme::data_size())
            .hover(|style| style.bg(theme::panel_hover()))
            .child(
                div()
                    .flex_none()
                    .text_color(theme::muted())
                    .child(crash.time.clock()),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(theme::nose())
                    .child(crash.title.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(theme::cat())
                    .child(program_label(&crash.program).to_string()),
            )
            .when_some(crash.lifetime_number, |row, number| {
                row.child(
                    div()
                        .text_color(theme::muted())
                        .child(format!("Crash #{number}")),
                )
            })
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(HistoryEvent::OpenCrash {
                    session: id.clone(),
                    n,
                    time,
                });
            }))
    }

    fn session_detail(&self, cx: &mut Context<Self>, compact: bool) -> Div {
        let frame = || {
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .rounded(px(theme::PANEL_RADIUS))
                .bg(theme::panel())
        };
        let Some(session) = self.selected_session() else {
            return frame();
        };
        let (id, start) = (session.id.clone(), session.start);
        let mut detail = div()
            .id("session-detail")
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.detail_scroll)
            .gap_4()
            .p_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(compact, |header| {
                        header.child(button("history-back", "Sessions").on_click(cx.listener(
                            |view, _, _, cx| {
                                view.compact_detail = false;
                                cx.notify();
                            },
                        )))
                    })
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(theme::TITLE_SIZE))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::title())
                            .child(session.start.date_and_clock()),
                    )
                    .child(button("open-log", "Open log").on_click(cx.listener(
                        move |_, _, _, cx| {
                            cx.emit(HistoryEvent::OpenLog {
                                session: id.clone(),
                                start,
                            });
                        },
                    ))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(Self::fact(
                        "Duration",
                        format_duration(session.duration_millis()),
                    ))
                    .child(Self::fact("Console", session.console.clone())),
            );
        if !session.programs.is_empty() {
            detail = detail.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(Self::heading("Programs"))
                    .children(session.programs.iter().map(|program| {
                        div()
                            .flex()
                            .gap_3()
                            .px_2()
                            .font_family(theme::data_font())
                            .text_size(theme::data_size())
                            .child(div().text_color(theme::muted()).child(program.time.clock()))
                            .child(div().text_color(theme::cat()).child(program.name.clone()))
                    })),
            );
        }
        if !session.crashes.is_empty() {
            detail = detail.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(Self::heading("Crashes"))
                    .children(
                        (0..session.crashes.len()).map(|index| self.crash_line(index, session, cx)),
                    ),
            );
        }
        frame().child(detail).child(self.detail_scrollbar.element())
    }

    fn crash_row(crash: &Listed, index: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let open = crash.open.clone();
        div()
            .id(("crash", index))
            .w_full()
            .flex()
            .items_center()
            .gap_4()
            .h(px(CRASH_ROW_HEIGHT))
            .px_4()
            .cursor_pointer()
            .font_family(theme::data_font())
            .text_size(theme::data_size())
            .whitespace_nowrap()
            .hover(|style| style.bg(theme::panel_hover()))
            .child(
                div()
                    .flex_none()
                    .w(px(19. * theme::data_char_width()))
                    .text_color(theme::muted())
                    .child(crash.when.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(16. * theme::data_char_width()))
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(theme::cat())
                    .child(program_label(&crash.program).to_string()),
            )
            .child(
                div()
                    .id(("crash-title", index))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .tooltip(tooltip(format!("{}\n{}", crash.title, crash.detail)))
                    .font_family(theme::interface_font())
                    .text_size(px(theme::BODY_SIZE))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::nose())
                    .child(crash.title.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(12. * theme::data_char_width()))
                    .text_color(theme::muted())
                    .child(
                        crash
                            .number
                            .map_or_else(String::new, |number| format!("Crash #{number}")),
                    ),
            )
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(open.clone())))
    }

    fn crash_list(&self, id: &'static str, cx: &mut Context<Self>) -> Div {
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .py_2()
            .overflow_hidden()
            .rounded(px(theme::PANEL_RADIUS))
            .bg(theme::panel())
            .child(
                uniform_list(
                    id,
                    self.shown_crashes().len(),
                    cx.processor(|view, range: std::ops::Range<usize>, _, cx| {
                        let shown = view.shown_crashes();
                        range
                            .filter_map(|index| {
                                shown
                                    .get(index)
                                    .map(|crash| Self::crash_row(crash, index, cx))
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(self.crashes_scroll.clone())
                .size_full(),
            )
            .child(self.crashes_scrollbar.element())
    }

    fn fetch_status(&self) -> Option<Div> {
        let (text, tint) = match &self.fetch {
            Fetch::Idle => return None,
            Fetch::Fetching { done, total } => {
                (format!("Fetching {done} of {total}"), theme::muted())
            }
            Fetch::Done { changed, total } => (
                format!("Fetched {total} files, {changed} changed"),
                theme::muted(),
            ),
            Fetch::Failed(reason) => (format!("The fetch failed, {reason}"), theme::nose()),
        };
        Some(div().text_color(tint).child(text))
    }

    /// The button that fetches the archive, the progress of the fetch, and what the console keeps
    fn archive_bar(&self, cx: &mut Context<Self>) -> Div {
        let fetching = matches!(self.fetch, Fetch::Fetching { .. });
        let label = if self.archive.is_empty() {
            "Fetch archive"
        } else {
            "Fetch again"
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .when(self.connected && !fetching, |bar| {
                bar.child(
                    button("fetch-archive", label)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(HistoryEvent::FetchArchive))),
                )
            })
            .children(self.fetch_status())
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(theme::muted())
                    .child("The console keeps only its last 100 crashes"),
            )
    }
}

impl Render for HistoryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = f32::from(window.viewport_size().width) <= 1000.;
        let empty = match self.page {
            Page::Sessions => self
                .sessions
                .is_empty()
                .then_some("No sessions recorded yet"),
            Page::Crashes => self.crashes.is_empty().then_some("No crashes recorded yet"),
            Page::Archive => self
                .archive
                .is_empty()
                .then_some("The console archive has not been fetched"),
        };
        let body = match (self.page, empty) {
            (_, Some(_)) => div().flex_1(),
            (Page::Sessions, None) if compact && self.compact_detail => {
                self.session_detail(cx, true).flex_1().min_h_0()
            }
            (Page::Sessions, None) if compact => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(self.session_list(cx, true).flex_1().min_h_0()),
            (Page::Sessions, None) => div()
                .flex()
                .flex_1()
                .min_h_0()
                .gap_3()
                .child(self.session_list(cx, false))
                .child(self.session_detail(cx, false)),
            (Page::Crashes, None) => self.crash_list("crash-rows", cx),
            (Page::Archive, None) => self.crash_list("archive-rows", cx),
        };
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .p_4()
            .gap_3()
            .child(self.page_bar(cx))
            .when(self.page == Page::Archive, |view| {
                view.child(self.archive_bar(cx))
            })
            .child(body)
            .children(empty.map(empty_state))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_use_the_two_largest_units() {
        assert_eq!(format_duration(-5), "0s");
        assert_eq!(format_duration(42_900), "42s");
        assert_eq!(format_duration(252_000), "4m 12s");
        assert_eq!(format_duration(3_900_000), "1h 05m");
        assert_eq!(format_duration(90_000_000), "25h 00m");
    }

    #[test]
    fn a_program_without_a_name_is_unknown() {
        assert_eq!(program_label(""), "Unknown");
        assert_eq!(program_label("safe.rpx"), "safe.rpx");
    }

    #[test]
    fn crashes_are_counted_in_words() {
        assert_eq!(crashes_word(1), "1 crash");
        assert_eq!(crashes_word(3), "3 crashes");
    }
}
