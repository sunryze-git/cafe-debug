//! The Log tab: what the console and the program write, grouped, filtered and followed

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use gpui::{
    Context, Div, Entity, EventEmitter, FontWeight, HighlightStyle, Hsla, Rgba, ScrollStrategy,
    ScrollWheelEvent, Stateful, StyledText, UniformListScrollHandle, Window, div, prelude::*, px,
    uniform_list,
};
use logs::{AnsiColor, Filter, Level, LevelFilter, Line, Log, Origin, Status, find_matches};
use report::Report;

use crate::log_service::LogService;
use crate::scrollbar::{Scrollbar, Scrolled};
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme;
use crate::widgets::{Card, Pressed, button, chip, dimmed, notice_bar, primary_button, tooltip};

/// How near the end of the list counts as being at the end
const END_TOLERANCE: f32 = 2.;
const TIME_WIDTH: f32 = 84.;
const ORIGIN_WIDTH: f32 = 132.;
/// The most characters of a subsystem a row shows
const SUBSYSTEM_COLUMNS: usize = 24;
/// The gap between the columns of a row, and the padding of a count badge and of an expanded line
const ROW_GAP: f32 = 12.;
const BADGE_PADDING: f32 = 16.;
const INDENT: f32 = 16.;
/// Padding of the window, of the Log tab and of a row, on both sides
const WINDOW_MARGINS: f32 = 6. * 16.;
/// The widths in a crash report's row of what is not the facts: the button, the line count, a character of
/// the title
const CRASH_BUTTON_WIDTH: f32 = 130.;
const CRASH_COUNT_WIDTH: f32 = 100.;
const CRASH_TITLE_CHAR_WIDTH: f32 = 8.5;
const MIN_FACT_COLUMNS: f32 = 8.;

pub enum LogViewEvent {
    /// The button on a crash report was pressed
    OpenCrash,
}

impl EventEmitter<LogViewEvent> for LogView {}

/// A line of the list
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    /// An entry: a line, repeats of it collapsed, or a crash report
    Entry(u64),
    /// One of the lines of an expanded entry
    Member { entry: u64, line: usize },
}

/// An entry that passes the filter, and where its rows start
#[derive(Debug, Clone, Copy)]
struct Visible {
    id: u64,
    first_row: usize,
    lines: usize,
}

struct CrashTitle {
    lines: usize,
    title: &'static str,
    detail: String,
    facts: String,
}

/// What the list shows and how, which a recorded session replaces while it is open
struct Content {
    log: Log,
    filter: Filter,
    visible: Vec<Visible>,
    rows: Vec<Row>,
    visible_lines: usize,
    expanded: HashSet<u64>,
    crash_titles: HashMap<u64, CrashTitle>,
    following: bool,
    /// The text of the search field
    search: String,
}

impl Default for Content {
    fn default() -> Self {
        Content {
            log: Log::default(),
            filter: Filter::default(),
            visible: Vec::new(),
            rows: Vec::new(),
            visible_lines: 0,
            expanded: HashSet::new(),
            crash_titles: HashMap::new(),
            following: true,
            search: String::new(),
        }
    }
}

/// A recorded session shown in place of the live log
struct OpenedSession {
    label: String,
    /// The live log, set aside until the session is closed
    live: Content,
    /// Lines that came in meanwhile
    held: Vec<Line>,
}

pub struct LogView {
    receiver: Arc<LogService>,
    status: Status,
    log: Log,
    filter: Filter,
    visible: Vec<Visible>,
    rows: Vec<Row>,
    visible_lines: usize,
    expanded: HashSet<u64>,
    crash_titles: HashMap<u64, CrashTitle>,
    session: Option<OpenedSession>,
    search: Entity<TextField>,
    command: Entity<TextField>,
    command_error: Option<String>,
    scroll: UniformListScrollHandle,
    scrollbar: Scrollbar,
    following: bool,
    show_filters: bool,
    show_uptime: bool,
    /// The list was scrolled by a jump that the next render has not drawn yet, so it still shows the end
    jumped: bool,
    /// Width of the window as of the last render
    viewport_width: f32,
}

impl LogView {
    pub fn new(receiver: Arc<LogService>, cx: &mut Context<Self>) -> LogView {
        let search = cx.new(|cx| TextField::new("", "Search", 260., false, cx));
        cx.subscribe(&search, |view, search, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Changed) {
                view.filter.set_search(search.read(cx).text());
                view.refilter(cx);
            }
        })
        .detach();

        let command = cx.new(|cx| TextField::new("", "Command", 0., true, cx).stretched());
        cx.subscribe(&command, |view, command, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Submitted) {
                let line = command.read(cx).text().trim().to_string();
                if !line.is_empty() && view.can_send() {
                    if view.send_command(&line) {
                        command.update(cx, |field, cx| field.clear(cx));
                    }
                    cx.notify();
                }
            }
        })
        .detach();

        let scroll = UniformListScrollHandle::new();
        let view = cx.weak_entity();
        let scrollbar = Scrollbar::new(Scrolled::List(scroll.clone())).on_drag(move |cx| {
            let _ = view.update(cx, |view, cx| {
                view.following = false;
                cx.notify();
            });
        });

        let content = Content::default();

        LogView {
            status: Status::Receiving { connected: false },
            receiver,
            log: content.log,
            filter: content.filter,
            visible: content.visible,
            rows: content.rows,
            visible_lines: content.visible_lines,
            expanded: content.expanded,
            crash_titles: content.crash_titles,
            session: None,
            search,
            command,
            command_error: None,
            scroll,
            scrollbar,
            following: content.following,
            show_filters: false,
            show_uptime: false,
            jumped: false,
            viewport_width: 1100.,
        }
    }

    pub fn set_status(&mut self, status: Status, cx: &mut Context<Self>) {
        self.status = status;
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.log = Log::default();
        self.visible.clear();
        self.rows.clear();
        self.visible_lines = 0;
        self.expanded.clear();
        self.crash_titles.clear();
        self.session = None;
        self.following = true;
        cx.notify();
    }

    fn copy_visible(&self, cx: &mut Context<Self>) {
        let text = self
            .visible
            .iter()
            .filter_map(|row| self.log.entry(row.id))
            .flat_map(|entry| entry.lines.iter())
            .map(Line::syslog_text)
            .collect::<Vec<_>>()
            .join("\n");
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
    }

    /// Lines of the live log; while a session is open they wait for it to close
    pub fn push(&mut self, lines: Vec<Line>, cx: &mut Context<Self>) {
        match &mut self.session {
            Some(opened) => opened.held.extend(lines),
            None => self.add_lines(lines),
        }
        cx.notify();
    }

    fn add_lines(&mut self, lines: Vec<Line>) {
        let change = self.log.push(lines);
        self.drop_evicted();
        self.rebuild_from(change.first_changed);
    }

    /// Exchanges what the list shows with `other`
    fn swap_content(&mut self, other: &mut Content, cx: &mut Context<Self>) {
        std::mem::swap(&mut self.log, &mut other.log);
        std::mem::swap(&mut self.filter, &mut other.filter);
        std::mem::swap(&mut self.visible, &mut other.visible);
        std::mem::swap(&mut self.rows, &mut other.rows);
        std::mem::swap(&mut self.visible_lines, &mut other.visible_lines);
        std::mem::swap(&mut self.expanded, &mut other.expanded);
        std::mem::swap(&mut self.crash_titles, &mut other.crash_titles);
        std::mem::swap(&mut self.following, &mut other.following);
        let search = self.search.read(cx).text().to_string();
        let incoming = std::mem::replace(&mut other.search, search);
        self.search
            .update(cx, |field, cx| field.set_text(&incoming, cx));
    }

    /// Shows the lines of a recorded session in place of the live log, until `close_session`
    pub fn open_session(&mut self, label: String, lines: Vec<Line>, cx: &mut Context<Self>) {
        let mut replaced = Content::default();
        self.swap_content(&mut replaced, cx);

        match &mut self.session {
            Some(opened) => opened.label = label,
            None => {
                self.session = Some(OpenedSession {
                    label,
                    live: replaced,
                    held: Vec::new(),
                });
            }
        }

        self.add_lines(lines);
        cx.notify();
    }

    fn close_session(&mut self, cx: &mut Context<Self>) {
        let Some(opened) = self.session.take() else {
            return;
        };

        let mut live = opened.live;
        self.swap_content(&mut live, cx);
        self.add_lines(opened.held);
        cx.notify();
    }

    /// Commands go through this app's receiver, which another receiver may hold the ports of
    fn can_send(&self) -> bool {
        self.session.is_none() && matches!(self.status, Status::Receiving { connected: true })
    }

    fn send_command(&mut self, line: &str) -> bool {
        let sent = self.receiver.send_command(line);
        self.command_error = (!sent).then(|| {
            "The command was not sent. Check the system log connection, and keep the command to 253 bytes or fewer."
                .into()
        });
        sent
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        self.visible.clear();
        self.rows.clear();
        self.visible_lines = 0;
        self.rebuild_from(self.log.first_id());
        cx.notify();
    }

    /// Leaves out the entries the log no longer keeps
    fn drop_evicted(&mut self) {
        let first_id = self.log.first_id();
        let evicted = self
            .visible
            .partition_point(|visible| visible.id < first_id);
        if evicted > 0 {
            let rows = self
                .visible
                .get(evicted)
                .map_or(self.rows.len(), |visible| visible.first_row);
            self.visible_lines -= self.visible[..evicted]
                .iter()
                .map(|visible| visible.lines)
                .sum::<usize>();
            self.visible.drain(..evicted);
            self.rows.drain(..rows);

            for visible in &mut self.visible {
                visible.first_row -= rows;
            }
        }

        self.expanded.retain(|&id| id >= first_id);
        self.crash_titles.retain(|&id, _| id >= first_id);
    }

    /// Lists again the rows of the entries from `from_id` on
    fn rebuild_from(&mut self, from_id: u64) {
        let from_id = from_id.max(self.log.first_id());
        let kept = self.visible.partition_point(|visible| visible.id < from_id);
        if let Some(first) = self.visible.get(kept) {
            self.rows.truncate(first.first_row);
        }

        self.visible_lines -= self.visible[kept..]
            .iter()
            .map(|visible| visible.lines)
            .sum::<usize>();
        self.visible.truncate(kept);

        for id in from_id..self.log.end_id() {
            let Some(entry) = self.log.entry(id) else {
                continue;
            };

            if !self.filter.matches(entry) {
                continue;
            }

            self.visible.push(Visible {
                id,
                first_row: self.rows.len(),
                lines: entry.count(),
            });

            self.visible_lines += entry.count();
            self.rows.push(Row::Entry(id));

            if self.expanded.contains(&id) {
                self.rows
                    .extend((0..entry.count()).map(|line| Row::Member { entry: id, line }));
            }
        }
    }

    fn toggle_expanded(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
        self.rebuild_from(id);
        cx.notify();
    }

    fn set_subsystem(&mut self, subsystem: Option<Arc<str>>, cx: &mut Context<Self>) {
        self.filter.subsystem = subsystem;
        self.refilter(cx);
    }

    fn toggle_origin(&mut self, origin: &Origin, cx: &mut Context<Self>) {
        if !self.filter.hidden_origins.remove(origin) {
            self.filter.hidden_origins.insert(origin.clone());
        }
        self.refilter(cx);
    }

    fn set_level(&mut self, level: LevelFilter, cx: &mut Context<Self>) {
        self.filter.level = level;
        self.refilter(cx);
    }

    fn jump_to_latest(&mut self, cx: &mut Context<Self>) {
        self.following = true;
        cx.notify();
    }

    /// Scrolls to the last crash report, clearing the filters when they hide it
    fn jump_to_last_crash(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.log.last_crash() else {
            return;
        };

        if self
            .visible
            .binary_search_by_key(&id, |visible| visible.id)
            .is_err()
        {
            self.filter = Filter::default();
            self.search.update(cx, |field, cx| field.clear(cx));
            self.refilter(cx);
        }

        if let Ok(index) = self.visible.binary_search_by_key(&id, |visible| visible.id) {
            self.following = false;
            self.jumped = true;
            self.scroll
                .scroll_to_item(self.visible[index].first_row, ScrollStrategy::Top);
        }

        cx.notify();
    }

    fn at_end(&self) -> bool {
        let state = self.scroll.0.borrow();
        match state.last_item_size {
            Some(size) => {
                let bottom = -state.base_handle.offset().y + size.item.height;
                bottom >= size.contents.height - px(END_TOLERANCE)
            }
            None => true,
        }
    }

    fn time_text(&self, line: &Line) -> String {
        if self.show_uptime {
            line.uptime
                .map_or_else(String::new, |uptime| uptime.to_string())
        } else {
            line.wall.to_string()
        }
    }

    /// Reads the crash report again when it has taken more lines since the title was made
    fn refresh_crash_title(&mut self, id: u64) {
        let Some(entry) = self.log.entry(id) else {
            return;
        };

        let stale = self
            .crash_titles
            .get(&id)
            .is_none_or(|title| title.lines != entry.count());
        if stale {
            let report = Report::parse(&entry.syslog_text());
            let title = CrashTitle {
                lines: entry.count(),
                title: report.title(),
                detail: report.detail(),
                facts: report.facts(),
            };
            self.crash_titles.insert(id, title);
        }
    }

    fn render_row(&mut self, index: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let element_id = ("log-row", index);
        let empty = || div().id(element_id).h(px(theme::ROW_HEIGHT));

        match self.rows[index] {
            Row::Entry(id) => {
                if self.log.entry(id).is_some_and(|entry| entry.crash) {
                    self.refresh_crash_title(id);
                    return self.crash_row(element_id, id, cx).unwrap_or_else(empty);
                }

                let Some(entry) = self.log.entry(id) else {
                    return empty();
                };

                let badge = (entry.count() > 1).then(|| Badge {
                    id,
                    count: entry.count(),
                    first: entry.first().wall.to_string(),
                    last: entry.last().wall.to_string(),
                    expanded: self.expanded.contains(&id),
                });

                self.line_row(element_id, entry.first(), badge, false, cx)
            }
            Row::Member { entry, line } => {
                let Some(line) = self
                    .log
                    .entry(entry)
                    .and_then(|entry| entry.lines.get(line))
                else {
                    return empty();
                };
                self.line_row(element_id, line, None, true, cx)
            }
        }
    }

    fn row_base(&self, element_id: (&'static str, usize)) -> Stateful<Div> {
        div()
            .id(element_id)
            .flex()
            .items_center()
            .gap_3()
            .w_full()
            .h(px(theme::ROW_HEIGHT))
            .px_4()
            .whitespace_nowrap()
            .hover(|style| style.bg(theme::panel_hover()))
    }

    fn line_row(
        &self,
        element_id: (&'static str, usize),
        line: &Line,
        badge: Option<Badge>,
        indented: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (index, tint) = (element_id.1, origin_tint(&line.origin));
        let full_message = line.message();
        let (message, kept) = fit(
            full_message,
            self.message_columns(line, badge.as_ref(), indented),
        );
        let runs = style_runs(
            kept,
            &message_spans(line),
            &find_matches(full_message, self.filter.search()),
        );

        let mut row = self
            .row_base(element_id)
            .child(
                div()
                    .w(px(TIME_WIDTH))
                    .flex_none()
                    .font_family(theme::data_small_font())
                    .text_size(theme::data_small_size())
                    .text_color(theme::muted())
                    .child(self.time_text(line)),
            )
            .child(
                div()
                    .w(px(ORIGIN_WIDTH))
                    .flex_none()
                    .overflow_hidden()
                    .text_ellipsis()
                    .font_family(theme::data_small_font())
                    .text_size(theme::data_small_size())
                    .text_color(tint)
                    .child(line.origin.tag().to_string()),
            );
        if let Some(cell) = self.subsystem_cell(index, line, cx) {
            row = row.child(cell);
        }

        let hover = match (&line.subsystem, &line.function) {
            (Some(file), Some(function)) => format!("{file}, {function}\n{full_message}"),
            _ => full_message.to_string(),
        };
        let mut text = div()
            .id(("log-text", index))
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .when(indented, |text| text.pl_4())
            .text_color(level_color(line.level))
            .tooltip(tooltip(hover))
            .child(StyledText::new(message).with_highlights(runs));
        if line.origin == Origin::Toolkit {
            text = text.text_color(theme::value());
        }

        row = row.child(text);
        if let Some(badge) = badge {
            row = row.child(badge_view(index, badge, cx));
        }

        row.font_family(theme::data_font())
            .text_size(theme::data_size())
    }

    /// How many characters of the message fit in a row, from the window's width and the columns beside it
    fn message_columns(&self, line: &Line, badge: Option<&Badge>, indented: bool) -> usize {
        let subsystem_width = line.subsystem.as_ref().map_or(0., |subsystem| {
            ROW_GAP
                + theme::data_small_char_width()
                    * subsystem.chars().count().min(SUBSYSTEM_COLUMNS) as f32
        });

        let badge_width = badge.map_or(0., |badge| {
            ROW_GAP
                + BADGE_PADDING
                + theme::data_small_char_width() * badge.label().chars().count() as f32
        });

        let indent = if indented { INDENT } else { 0. };
        let fixed = WINDOW_MARGINS
            + TIME_WIDTH
            + ORIGIN_WIDTH
            + subsystem_width
            + 2. * ROW_GAP
            + badge_width
            + indent;

        ((self.viewport_width - fixed) / theme::data_char_width())
            .floor()
            .max(8.) as usize
    }

    /// The subsystem as wide as its text, or nothing for a line without one
    fn subsystem_cell(
        &self,
        index: usize,
        line: &Line,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let subsystem = line.subsystem.clone()?;
        let shown = fit(&subsystem, SUBSYSTEM_COLUMNS).0;
        Some(
            div()
                .id(("log-subsystem", index))
                .flex_none()
                .font_family(theme::data_small_font())
                .text_size(theme::data_small_size())
                .text_color(theme::muted())
                .cursor_pointer()
                .hover(|style| style.text_color(theme::text()))
                .tooltip(tooltip(format!("Only {subsystem}")))
                .child(shown)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.set_subsystem(Some(subsystem.clone()), cx);
                })),
        )
    }

    fn crash_row(
        &self,
        element_id: (&'static str, usize),
        id: u64,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let entry = self.log.entry(id)?;
        let crash = self.crash_titles.get(&id)?;
        let expanded = self.expanded.contains(&id);
        let wall = entry.first().wall.to_string();
        let (detail, facts) = (crash.detail.clone(), crash.facts.clone());
        let lines = entry.count();
        let title = crash.title.to_string();

        let used = WINDOW_MARGINS
            + TIME_WIDTH
            + 5. * ROW_GAP
            + CRASH_BUTTON_WIDTH
            + CRASH_COUNT_WIDTH
            + CRASH_TITLE_CHAR_WIDTH * title.chars().count() as f32
            + theme::data_char_width() * detail.chars().count() as f32;
        let columns = ((self.viewport_width - used) / theme::data_char_width()).floor();
        let facts = if columns >= MIN_FACT_COLUMNS {
            fit(&facts, columns as usize).0
        } else {
            String::new()
        };

        let row = self
            .row_base(element_id)
            .cursor_pointer()
            .bg(theme::panel_hover())
            .child(
                div()
                    .w(px(TIME_WIDTH))
                    .flex_none()
                    .font_family(theme::data_small_font())
                    .text_size(theme::data_small_size())
                    .text_color(theme::muted())
                    .child(wall),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(theme::interface_font())
                    .text_size(px(theme::body_size()))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::nose())
                    .child(title),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(theme::data_font())
                    .text_size(theme::data_size())
                    .text_color(theme::value())
                    .child(detail),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .font_family(theme::data_font())
                    .text_size(theme::data_size())
                    .text_color(theme::muted())
                    .child(facts),
            )
            .child(
                button(("open-crash", id as usize), "Open crash report")
                    .bg(theme::panel())
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(LogViewEvent::OpenCrash);
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(theme::data_small_font())
                    .text_size(theme::data_small_size())
                    .text_color(theme::muted())
                    .child(format!(
                        "{lines} lines, {}",
                        if expanded { "hide" } else { "show" }
                    )),
            )
            .on_click(cx.listener(move |view, _, _, cx| view.toggle_expanded(id, cx)));

        Some(row)
    }

    fn filter_bar(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(self.search.clone())
            .child(
                button(
                    "log-filters",
                    if self.show_filters {
                        "Hide filters"
                    } else {
                        "Filters"
                    },
                )
                .pressed(self.show_filters)
                .on_click(cx.listener(|view, _, _, cx| {
                    view.show_filters = !view.show_filters;
                    cx.notify();
                })),
            )
            .child(
                button("copy-visible", "Copy matching")
                    .on_click(cx.listener(|view, _, _, cx| view.copy_visible(cx))),
            )
            .child(
                button("clear-log", "Clear")
                    .tooltip(crate::widgets::tooltip(
                        "Clears the lines shown here. Recorded sessions are not affected.",
                    ))
                    .on_click(cx.listener(|view, _, _, cx| view.clear(cx))),
            )
            .child(div().flex_1())
            .child(div().text_color(theme::muted()).child(format!(
                "{} of {} lines",
                self.visible_lines,
                self.log.total_lines()
            )))
            .child(self.crash_button(cx))
    }

    fn advanced_filters(&self, cx: &mut Context<Self>) -> Div {
        let level = |id: &'static str, label: &'static str, filter: LevelFilter, tint: Rgba| {
            chip(id, label, self.filter.level == filter, tint)
                .on_click(cx.listener(move |view, _, _, cx| view.set_level(filter, cx)))
        };

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(level("level-all", "All", LevelFilter::All, theme::text()))
                    .child(level(
                        "level-warnings",
                        "Warnings and errors",
                        LevelFilter::WarningsAndErrors,
                        theme::value(),
                    ))
                    .child(level(
                        "level-errors",
                        "Errors",
                        LevelFilter::Errors,
                        theme::nose(),
                    )),
            )
            .child(
                crate::widgets::segments().children([(false, "Time"), (true, "Uptime")].map(
                    |(uptime, label)| {
                        let selected = self.show_uptime == uptime;
                        let item = crate::widgets::segment(
                            ("time-column", uptime as usize),
                            label,
                            selected,
                        );
                        if selected {
                            item
                        } else {
                            item.on_click(cx.listener(move |view, _, _, cx| {
                                view.show_uptime = uptime;
                                cx.notify();
                            }))
                        }
                    },
                )),
            )
            .child(self.origin_bar(cx))
    }

    fn crash_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let jump = button("last-crash", "Jump to last crash");
        if self.log.last_crash().is_some() {
            jump.on_click(cx.listener(|view, _, _, cx| view.jump_to_last_crash(cx)))
        } else {
            dimmed(jump)
        }
    }

    fn origin_bar(&self, cx: &mut Context<Self>) -> Div {
        let mut bar = div().flex().flex_wrap().items_center().gap_2();

        for (index, (origin, count)) in self.log.origins().iter().enumerate() {
            let on = !self.filter.hidden_origins.contains(origin);
            let origin_for_click = origin.clone();
            bar = bar.child(
                chip(
                    ("origin", index),
                    format!("{} {count}", origin.tag()),
                    on,
                    origin_tint(origin),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.toggle_origin(&origin_for_click, cx);
                })),
            );
        }

        if let Some(subsystem) = self.filter.subsystem.clone() {
            bar = bar.child(
                chip(
                    "subsystem-filter",
                    format!("Only {subsystem} (click to clear)"),
                    true,
                    theme::heading(),
                )
                .on_click(cx.listener(|view, _, _, cx| view.set_subsystem(None, cx))),
            );
        }

        bar
    }

    fn status_text(&self) -> &'static str {
        match self.status {
            Status::Receiving { connected: true } => "Receiving",
            Status::Receiving { connected: false } => "Waiting",
            Status::Tailing => "Following files",
        }
    }

    fn command_bar(&self, cx: &mut Context<Self>) -> Div {
        let send = button("send-command", "Send").on_click(cx.listener(|view, _, _, cx| {
            let line = view.command.read(cx).text().trim().to_string();
            if !line.is_empty() {
                if view.send_command(&line) {
                    view.command.update(cx, |field, cx| field.clear(cx));
                }
                cx.notify();
            }
        }));

        div()
            .flex()
            .items_center()
            .gap_3()
            .child(self.command.clone())
            .child(send)
    }
}

struct Badge {
    id: u64,
    count: usize,
    first: String,
    last: String,
    expanded: bool,
}

impl Badge {
    fn label(&self) -> String {
        format!("\u{d7}{}", self.count)
    }
}

/// The message cut to `columns` characters with an ellipsis, and how many bytes of the message are kept
fn fit(message: &str, columns: usize) -> (String, usize) {
    if message.chars().count() <= columns {
        return (message.to_string(), message.len());
    }

    let kept = message
        .char_indices()
        .nth(columns.saturating_sub(1))
        .map_or(message.len(), |(index, _)| index);
    (format!("{}\u{2026}", &message[..kept]), kept)
}

fn badge_view(index: usize, badge: Badge, cx: &mut Context<LogView>) -> Stateful<Div> {
    let id = badge.id;
    div()
        .id(("log-badge", index))
        .flex_none()
        .cursor_pointer()
        .px_2()
        .rounded_full()
        .font_family(theme::data_small_font())
        .text_size(theme::data_small_size())
        .bg(if badge.expanded {
            theme::heading()
        } else {
            theme::panel_sunken()
        })
        .text_color(if badge.expanded {
            theme::ink()
        } else {
            theme::text()
        })
        .tooltip(tooltip(format!(
            "{} repeats, {} to {}. Click to {} them",
            badge.count,
            badge.first,
            badge.last,
            if badge.expanded { "hide" } else { "show" }
        )))
        .child(badge.label())
        .on_click(cx.listener(move |view, _, _, cx| view.toggle_expanded(id, cx)))
}

fn origin_tint(origin: &Origin) -> Rgba {
    match origin {
        Origin::PowerPc => theme::muted(),
        Origin::Iosu => theme::heading(),
        Origin::Aroma(_) => theme::mint(),
        Origin::Program => theme::cat(),
        Origin::Toolkit => theme::value(),
    }
}

fn level_color(level: Level) -> Rgba {
    match level {
        Level::Info => theme::text(),
        Level::Warning => theme::value(),
        Level::Error => theme::nose(),
    }
}

fn ansi_color(color: AnsiColor) -> Rgba {
    match color {
        AnsiColor::Black | AnsiColor::Blue => theme::muted(),
        AnsiColor::Red => theme::nose(),
        AnsiColor::Green | AnsiColor::Cyan => theme::mint(),
        AnsiColor::Yellow => theme::value(),
        AnsiColor::Magenta => theme::heading(),
        AnsiColor::White => theme::text(),
    }
}

/// The coloured stretches of the message, which starts at `line.body` in the line's text
fn message_spans(line: &Line) -> Vec<(Range<usize>, Rgba)> {
    line.spans
        .iter()
        .filter_map(|span| {
            let start = span.range.start.saturating_sub(line.body);
            let end = span.range.end.saturating_sub(line.body);
            (end > start).then(|| (start..end, ansi_color(span.color)))
        })
        .collect()
}

/// Text runs for the colours of the console and the places the search matched, which win
fn style_runs(
    length: usize,
    colours: &[(Range<usize>, Rgba)],
    matches: &[Range<usize>],
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut cuts = vec![0, length];
    cuts.extend(
        colours
            .iter()
            .flat_map(|(range, _)| [range.start, range.end]),
    );
    cuts.extend(matches.iter().flat_map(|range| [range.start, range.end]));
    cuts.retain(|&cut| cut <= length);
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .filter_map(|bounds| {
            let range = bounds[0]..bounds[1];
            let colour = colours
                .iter()
                .find(|(span, _)| span.start <= range.start && range.end <= span.end)
                .map(|(_, colour)| *colour);
            let matched = matches
                .iter()
                .any(|found| found.start <= range.start && range.end <= found.end);
            if colour.is_none() && !matched {
                return None;
            }

            let style = if matched {
                HighlightStyle {
                    color: Some(Hsla::from(theme::ink())),
                    background_color: Some(Hsla::from(theme::value())),
                    ..HighlightStyle::default()
                }
            } else {
                HighlightStyle {
                    color: colour.map(Hsla::from),
                    ..HighlightStyle::default()
                }
            };

            Some((range, style))
        })
        .collect()
}

impl Render for LogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.viewport_width = (f32::from(window.viewport_size().width) - 236.).max(240.);

        if self.jumped {
            self.jumped = false;
        } else if !self.following && self.at_end() {
            self.following = true;
        }

        if self.following && !self.rows.is_empty() {
            self.scroll
                .scroll_to_item(self.rows.len() - 1, ScrollStrategy::Bottom);
        }

        let rows = self.rows.len();
        let empty_heading = if self.log.total_lines() > 0 {
            "No lines match these filters"
        } else if matches!(self.status, Status::Receiving { connected: true }) {
            "Waiting for the first log line"
        } else {
            "Waiting for system logs"
        };

        let empty_detail = if self.log.total_lines() > 0 {
            "Try another search or adjust the filters to see more output."
        } else if matches!(self.status, Status::Receiving { connected: true }) {
            "Console output appears here as it arrives."
        } else {
            "System logs use a separate connection. Output appears when the console starts sending it."
        };

        let mut list = div()
            .relative()
            .flex_1()
            .min_h_0()
            .py_2()
            .overflow_hidden()
            .card()
            .on_scroll_wheel(cx.listener(|view, event: &ScrollWheelEvent, _, cx| {
                let upwards = event.delta.pixel_delta(px(theme::ROW_HEIGHT)).y > px(0.);
                if upwards && view.following {
                    view.following = false;
                    cx.notify();
                }
            }))
            .when(rows > 0, |list| {
                list.child(
                    uniform_list(
                        "log-rows",
                        rows,
                        cx.processor(|view, range: Range<usize>, _, cx| {
                            range
                                .map(|index| view.render_row(index, cx))
                                .collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(self.scroll.clone())
                    .size_full(),
                )
            })
            .when(rows > 0, |list| list.child(self.scrollbar.element()))
            .when(rows == 0, |list| {
                list.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(theme::body_size() + 2.))
                                .text_color(theme::text())
                                .child(empty_heading),
                        )
                        .child(
                            div()
                                .text_size(px(theme::small_size()))
                                .text_color(theme::muted())
                                .child(empty_detail),
                        ),
                )
            });

        if rows > 0 && !self.following {
            list = list.child(
                div().absolute().bottom_3().right_6().child(
                    primary_button("jump-to-latest", "Jump to latest")
                        .on_click(cx.listener(|view, _, _, cx| view.jump_to_latest(cx))),
                ),
            );
        }

        let body = list;
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .gap_3()
            .when_some(self.session.as_ref(), |view, opened| {
                view.child(
                    notice_bar(format!("{}, read only", opened.label)).child(
                        button("live-log", "Back to live")
                            .on_click(cx.listener(|view, _, _, cx| view.close_session(cx))),
                    ),
                )
            })
            .child(self.filter_bar(cx))
            .when(self.show_filters, |view| {
                view.child(crate::widgets::reveal(
                    "log-filters-panel",
                    self.advanced_filters(cx),
                ))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .text_color(theme::muted())
                            .child("System log"),
                    )
                    .when(self.session.is_none(), |row| {
                        row.child(
                            div()
                                .flex_none()
                                .text_size(px(theme::small_size()))
                                .text_color(theme::muted())
                                .child(self.status_text()),
                        )
                    }),
            )
            .child(body)
            .when(self.can_send(), |view| view.child(self.command_bar(cx)))
            .when_some(self.command_error.clone(), |view, error| {
                view.child(div().text_color(theme::nose()).child(error))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_ranges(runs: &[(Range<usize>, HighlightStyle)]) -> Vec<Range<usize>> {
        runs.iter().map(|(range, _)| range.clone()).collect()
    }

    #[test]
    fn a_message_that_fits_is_kept_whole() {
        assert_eq!(fit("short", 5), ("short".to_string(), 5));
    }

    #[test]
    fn a_long_message_ends_in_an_ellipsis_at_the_width() {
        let (shown, kept) = fit("abcdefghij", 6);
        assert_eq!(shown, "abcde\u{2026}");
        assert_eq!(kept, 5);
        assert_eq!(shown.chars().count(), 6);
    }

    #[test]
    fn a_cut_never_splits_a_character() {
        let (shown, kept) = fit("ä\u{1f408}öüx", 3);
        assert_eq!(shown, "ä\u{1f408}\u{2026}");
        assert_eq!(kept, "ä\u{1f408}".len());
    }

    #[test]
    fn plain_text_has_no_runs() {
        assert!(style_runs(10, &[], &[]).is_empty());
    }

    #[test]
    fn colours_and_matches_are_cut_into_runs_that_do_not_overlap() {
        let colours = [(2..8, theme::nose())];
        let matched: Vec<Range<usize>> = std::iter::once(4..6).collect();
        let runs = style_runs(10, &colours, &matched);
        assert_eq!(run_ranges(&runs), [2..4, 4..6, 6..8]);
        assert_eq!(runs[0].1.color, Some(Hsla::from(theme::nose())));
        assert_eq!(runs[1].1.background_color, Some(Hsla::from(theme::value())));
        assert_eq!(runs[2].1.color, Some(Hsla::from(theme::nose())));
    }

    #[test]
    fn a_match_outside_the_colours_is_its_own_run() {
        let matched: Vec<Range<usize>> = std::iter::once(5..7).collect();
        let runs = style_runs(10, &[(0..2, theme::mint())], &matched);
        assert_eq!(run_ranges(&runs), [0..2, 5..7]);
    }

    #[test]
    fn spans_move_to_the_start_of_the_message() {
        let mut parsed = logs::Parser::new().parse(
            logs::Source::Syslog,
            logs::Time::from_seconds(0),
            "00;00;01;000: \u{1b}[31mMCP: all of it\u{1b}[0m",
        );
        let line = parsed.remove(0);
        assert_eq!(line.message(), "all of it");
        let spans = message_spans(&line);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].0, 0..9);
    }
}
