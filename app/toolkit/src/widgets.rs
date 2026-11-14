//! Pieces the views share: buttons, chips, panels and the empty state

use gpui::{
    AnyView, App, Context, Div, ElementId, FontWeight, IntoElement, Rgba, SharedString, Stateful,
    Window, div, prelude::*, px,
};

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
            .bg(theme::panel())
            .border_1()
            .border_color(theme::border())
            .shadow_xs()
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
        .flex_none()
        .min_h(px(32.))
        .px_3()
        .py_1()
        .rounded(px(theme::CONTROL_RADIUS))
        .bg(theme::control_surface())
        .border_1()
        .border_color(theme::border())
        .shadow(theme::control_shadow())
        .text_color(theme::text())
        .hover(|style| {
            style
                .bg(theme::control_hover_surface())
                .border_color(theme::cat())
                .shadow_sm()
                .text_color(theme::ink())
        })
        .active(|style| {
            style
                .bg(theme::panel_sunken())
                .border_color(theme::heading())
                .shadow_2xs()
        })
        .relative()
        .child(
            div()
                .absolute()
                .top(px(2.))
                .left(px(2.))
                .right(px(2.))
                .bottom(px(3.))
                .rounded(px(theme::CONTROL_RADIUS - 2.))
                .bg(gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(gpui::rgba(0xffffff9a), 0.),
                    gpui::linear_color_stop(gpui::rgba(0xffffff00), 1.),
                )),
        )
        .child(div().relative().child(label.into()))
}

/// A button that cannot be pressed now; the caller leaves its click handler off
pub fn dimmed(button: Stateful<Div>) -> Stateful<Div> {
    button.opacity(0.45).cursor_default()
}

/// A button for what cannot be undone
pub fn destructive(button: Stateful<Div>) -> Stateful<Div> {
    button.border_color(theme::nose()).text_color(theme::nose())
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
        .border_1()
        .border_color(if on { theme::cat() } else { theme::border() })
        .hover(|style| style.bg(theme::panel_hover()).border_color(theme::cat()))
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
        .border_1()
        .border_color(theme::border())
        .shadow_2xs()
        .child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_color(theme::heading())
                .child(heading.into()),
        )
}

/// One plain sentence in the middle of the tab. It covers the whole tab, so every view puts it in the same
/// place, and lets the controls under it take the pointer. The view that holds it is `relative` and fills
/// the tab.
pub fn empty_state(sentence: impl Into<SharedString>) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(theme::BODY_SIZE + 2.))
        .text_color(theme::muted())
        .child(sentence.into())
}

/// A label above a field, a small muted word
pub fn labelled(label: &'static str, field: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(px(theme::SMALL_SIZE))
                .text_color(theme::muted())
                .child(label),
        )
        .child(field)
}

/// A line above a view that says what it shows instead of the live data; the caller adds the button that
/// goes back
pub fn notice_bar(text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .px_4()
        .py_2()
        .rounded(px(theme::CONTROL_RADIUS))
        .bg(theme::panel())
        .child(div().text_color(theme::value()).child(text.into()))
        .child(div().flex_1())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destructive_button_can_be_constructed() {
        let _ = destructive(button("remove-bookmark", "Remove"));
    }
}
