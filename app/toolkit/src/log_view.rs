//! The Log tab: the console's syslog and the program's log, merged, with a filter

use std::collections::VecDeque;

use gpui::{
    Context, Div, Entity, ScrollStrategy, ScrollWheelEvent, UniformListScrollHandle, Window, div,
    prelude::*, px, uniform_list,
};

use crate::log_tail::{LogLine, Source};
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme;

const MAX_LINES: usize = 50_000;
const ROW_HEIGHT: f32 = 18.;
/// How near the end of the list counts as being at the end
const END_TOLERANCE: f32 = 2.;

struct Entry {
    line: LogLine,
    /// Lowercase source tag and text, which the filter looks in
    searchable: String,
}

pub struct LogView {
    entries: VecDeque<Entry>,
    filter: Entity<TextField>,
    /// Indices into `entries` of the lines that pass the filter
    visible: Vec<usize>,
    scroll: UniformListScrollHandle,
    following: bool,
}

impl LogView {
    pub fn new(cx: &mut Context<Self>) -> LogView {
        let filter = cx.new(|cx| TextField::new("", "Filter", 280., false, cx));
        cx.subscribe(&filter, |view, _, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Changed) {
                view.refilter(cx);
            }
        })
        .detach();
        LogView {
            entries: VecDeque::new(),
            filter,
            visible: Vec::new(),
            scroll: UniformListScrollHandle::new(),
            following: true,
        }
    }

    pub fn push(&mut self, lines: Vec<LogLine>, cx: &mut Context<Self>) {
        let filter = self.filter_text(cx);
        for line in lines {
            let searchable = format!("{} {}", line.source.tag(), line.text).to_lowercase();
            if searchable.contains(&filter) {
                self.visible.push(self.entries.len());
            }
            self.entries.push_back(Entry { line, searchable });
        }
        if self.entries.len() > MAX_LINES {
            let surplus = self.entries.len() - MAX_LINES;
            self.entries.drain(..surplus);
            self.refilter(cx);
        }
        cx.notify();
    }

    fn filter_text(&self, cx: &Context<Self>) -> String {
        self.filter.read(cx).text().trim().to_lowercase()
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let filter = self.filter_text(cx);
        self.visible = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.searchable.contains(&filter))
            .map(|(index, _)| index)
            .collect();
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

    fn render_row(&self, index: usize) -> Div {
        let line = &self.entries[self.visible[index]].line;
        let tag_color = match line.source {
            Source::Syslog => theme::accent(),
            Source::Program => theme::good(),
        };
        div()
            .flex()
            .gap_3()
            .h(px(ROW_HEIGHT))
            .px_3()
            .whitespace_nowrap()
            .child(
                div()
                    .w(px(48.))
                    .flex_none()
                    .text_color(tag_color)
                    .child(line.source.tag()),
            )
            .child(div().text_color(theme::text()).child(line.text.clone()))
    }
}

impl Render for LogView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.following && self.at_end() {
            self.following = true;
        }
        if self.following && !self.visible.is_empty() {
            self.scroll
                .scroll_to_item(self.visible.len() - 1, ScrollStrategy::Bottom);
        }
        let count = self.visible.len();
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .p_3()
                    .child(self.filter.clone())
                    .child(
                        div()
                            .text_color(theme::muted())
                            .child(format!("{count} of {} lines", self.entries.len())),
                    )
                    .child(div().flex_1())
                    .child(if self.following {
                        div()
                            .text_color(theme::good())
                            .child("Following")
                            .into_any_element()
                    } else {
                        div()
                            .id("jump-to-end")
                            .cursor_pointer()
                            .text_color(theme::warning())
                            .child("Paused, click to follow")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.following = true;
                                cx.notify();
                            }))
                            .into_any_element()
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .font_family(theme::MONO_FONT)
                    .text_size(px(12.))
                    .on_scroll_wheel(cx.listener(|view, event: &ScrollWheelEvent, _, cx| {
                        let upwards = event.delta.pixel_delta(px(ROW_HEIGHT)).y > px(0.);
                        if upwards && view.following {
                            view.following = false;
                            cx.notify();
                        }
                    }))
                    .child(
                        uniform_list(
                            "log-lines",
                            count,
                            cx.processor(|view, range: std::ops::Range<usize>, _, _| {
                                range
                                    .map(|index| view.render_row(index))
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(self.scroll.clone())
                        .size_full(),
                    ),
            )
    }
}
