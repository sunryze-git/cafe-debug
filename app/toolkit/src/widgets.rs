//! Pieces the views share: buttons, chips, panels and the empty state

use gpui::{
    AnyView, App, Context, Div, ElementId, FontWeight, IntoElement, Rgba, SharedString, Stateful,
    Window, div, prelude::*, px,
};

use crate::cat::{Mood, cat};
use crate::theme;

/// The full text of something a row had to cut short
pub struct TextTooltip(SharedString);

impl Render for TextTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(720.))
            .px_3()
            .py_2()
            .rounded(px(theme::CONTROL_RADIUS))
            .bg(theme::ink())
            .text_color(theme::text())
            .font_family(theme::data_font())
            .text_size(theme::data_size())
            .child(self.0.clone())
    }
}

pub fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |_, cx| cx.new(|_| TextTooltip(text.clone())).into()
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .cursor_pointer()
        .px_3()
        .py_1()
        .rounded(px(theme::CONTROL_RADIUS))
        .bg(theme::panel_hover())
        .text_color(theme::text())
        .hover(|style| style.bg(theme::panel()))
        .child(label.into())
}

/// A button that cannot be pressed now; the caller leaves its click handler off
pub fn dimmed(button: Stateful<Div>) -> Stateful<Div> {
    button.opacity(0.45).cursor_default()
}

/// A button for what cannot be undone
pub fn destructive(button: Stateful<Div>) -> Stateful<Div> {
    button
        .bg(theme::nose())
        .text_color(theme::ink())
        .hover(|style| style.opacity(0.85))
}

/// A switch in a row of filters; `tint` colours the label while it is on
pub fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    tint: Rgba,
) -> Stateful<Div> {
    div()
        .id(id)
        .cursor_pointer()
        .px_3()
        .py(px(2.))
        .rounded_full()
        .text_size(px(theme::SMALL_SIZE))
        .bg(if on {
            theme::panel_hover()
        } else {
            theme::panel_sunken()
        })
        .text_color(if on { tint } else { theme::muted() })
        .hover(|style| style.bg(theme::panel_hover()))
        .child(label.into())
}

/// A panel with its heading
pub fn panel(heading: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .rounded(px(theme::PANEL_RADIUS))
        .bg(theme::panel())
        .child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_color(theme::heading())
                .child(heading.into()),
        )
}

/// The cat and one plain sentence
pub fn empty_state(mood: Mood, sentence: impl Into<SharedString>) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .size_full()
        .child(cat(mood, 96.))
        .child(
            div()
                .text_size(px(theme::BODY_SIZE + 2.))
                .text_color(theme::muted())
                .child(sentence.into()),
        )
}
