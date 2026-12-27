//! Pieces the views share: buttons, chips, panels and the empty state

use gpui::{
    Animation, AnimationExt, AnyElement, AnyView, App, ClickEvent, Context, Div, ElementId,
    FontWeight, IntoElement, Rgba, SharedString, Stateful, Window, div, prelude::*, px,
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
            .rounded(px(theme::INNER_RADIUS))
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
    face(id, label.into(), false)
}

/// A button whose face holds any content, such as a status dot beside its label
pub fn button_with(id: impl Into<ElementId>, content: impl IntoElement) -> Stateful<Div> {
    face(id, content, false)
}

/// The main action of a view, filled with the system cyan
pub fn primary_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    face(id, label.into(), true)
}

/// The group a button's face layers follow for hover and press; `dimmed` renames it so they stop
const FACE: &str = "button-face";

fn face(id: impl Into<ElementId>, content: impl IntoElement, primary: bool) -> Stateful<Div> {
    let face = div()
        .id(id)
        .group(FACE)
        .cursor_pointer()
        .flex_none()
        .min_h(px(32.))
        .px_3()
        .py_1()
        .rounded_full()
        .border_1()
        .shadow(theme::control_shadow());
    let (face, layer, content) = if primary {
        (
            face.bg(theme::primary_surface())
                .border_color(theme::primary_edge())
                .text_color(gpui::white())
                .font_weight(FontWeight::MEDIUM),
            face_layer()
                .group_hover(FACE, |style| style.bg(theme::primary_hover_surface()))
                .group_active(FACE, |style| style.bg(theme::primary_edge())),
            div().relative().child(content),
        )
    } else {
        (
            face.bg(theme::control_surface())
                .border_color(theme::border())
                .text_color(theme::text()),
            face_layer()
                .group_hover(FACE, |style| {
                    style
                        .bg(theme::control_hover_surface())
                        .border_color(theme::cat())
                })
                .group_active(FACE, |style| {
                    style
                        .bg(theme::panel_sunken())
                        .border_color(theme::heading())
                }),
            div()
                .relative()
                .group_hover(FACE, |style| style.text_color(theme::ink()))
                .child(content),
        )
    };

    face.relative()
        .child(layer)
        .child(
            div()
                .absolute()
                .top(px(2.))
                .left(px(2.))
                .right(px(2.))
                .bottom(px(3.))
                .rounded_full()
                .bg(gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(theme::gloss(), 0.),
                    gpui::linear_color_stop(gpui::rgba(0xffffff00), 1.),
                )),
        )
        .child(content)
}

/// Covers the face, border included, and takes the hover and press look. An element's own hover
/// style cannot be removed later, but a group can be renamed, so `dimmed` can switch this layer off.
fn face_layer() -> Stateful<Div> {
    div()
        .id("face-layer")
        .absolute()
        .top(px(-1.))
        .left(px(-1.))
        .right(px(-1.))
        .bottom(px(-1.))
        .rounded_full()
        .border_1()
        .border_color(gpui::transparent_black())
}

/// A button that cannot be pressed now; the caller leaves its click handler off
pub fn dimmed(button: Stateful<Div>) -> Stateful<Div> {
    // Flat, without the raised edge, so it reads as switched off rather than out of focus
    button
        .group("dimmed")
        .opacity(0.5)
        .shadow(Vec::new())
        .cursor_default()
}

pub trait Pressed {
    /// Draws a button that opens or switches something on pressed in while it is on
    fn pressed(self, on: bool) -> Self;
}

impl Pressed for Stateful<Div> {
    fn pressed(self, on: bool) -> Self {
        if on {
            // Off the face group, so the hover layer cannot cover the pressed look
            self.group("pressed")
                .bg(theme::panel_sunken())
                .border_color(theme::heading())
                .text_color(theme::heading())
                .shadow_2xs()
                .hover(|style| style.bg(theme::panel_hover()))
        } else {
            self
        }
    }
}

/// Eases an element in where it appears, such as a panel that opens, unless Animations is off.
/// The animation plays again each time the element comes back.
pub fn reveal(id: impl Into<ElementId>, element: impl IntoElement) -> AnyElement {
    eased(id, div().child(element))
}

/// `reveal` for a pane that fills the rest of a flex container, such as a compact detail view
pub fn reveal_fill(id: impl Into<ElementId>, element: impl IntoElement) -> AnyElement {
    eased(
        id,
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(element),
    )
}

fn eased(id: impl Into<ElementId>, wrapper: Div) -> AnyElement {
    if theme::reduced_motion() {
        wrapper.into_any_element()
    } else {
        wrapper
            .with_animation(
                id,
                Animation::new(theme::MOTION).with_easing(theme::ease),
                |wrapper, progress| {
                    wrapper
                        .opacity(progress)
                        .relative()
                        .top(px((1. - progress) * 6.))
                },
            )
            .into_any_element()
    }
}

/// The track that holds a row of `segment`s, one of which is selected
pub fn segments() -> Div {
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_1()
        .p(px(3.))
        .rounded_full()
        .bg(theme::panel_sunken())
        .border_1()
        .border_color(theme::border())
}

/// One choice in `segments`, such as a page or subview; the caller adds its click handler
pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    let item = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .min_h(px(28.))
        .px_4()
        .rounded_full()
        .border_1()
        .child(label.into());
    if selected {
        item.bg(theme::panel())
            .border_color(theme::cat())
            .shadow(theme::control_shadow())
            .text_color(theme::heading())
    } else {
        item.cursor_pointer()
            .border_color(gpui::transparent_black())
            .text_color(theme::muted())
            .hover(|style| style.bg(theme::panel_hover()).text_color(theme::ink()))
    }
}

/// An Off/On choice drawn as a track with a raised thumb over the chosen side, so its state shows
/// without reading the label; `toggle` runs when the other side is clicked. The thumb slides when the
/// value changes.
pub fn switch(
    id: &'static str,
    on: bool,
    enabled: bool,
    toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    const SIDE: f32 = 48.;
    let toggle = std::rc::Rc::new(toggle);
    let thumb = div()
        .absolute()
        .top_0()
        .bottom_0()
        .w(px(SIDE))
        .rounded_full()
        .bg(theme::panel())
        .border_1()
        .border_color(theme::cat())
        .shadow(theme::control_shadow());
    let left = |on: bool| if on { SIDE } else { 0. };
    // Counting flips keeps a switch still when it first appears and restarts the slide on each change
    let flips = SWITCH_FLIPS.with(|flips| {
        let mut flips = flips.borrow_mut();
        let entry = flips.entry(id).or_insert((on, 0));
        if entry.0 != on {
            *entry = (on, entry.1 + 1);
        }
        entry.1
    });
    let thumb = if flips == 0 || theme::reduced_motion() {
        thumb.left(px(left(on))).into_any_element()
    } else {
        thumb
            .with_animation(
                (id, flips),
                Animation::new(theme::MOTION).with_easing(theme::ease),
                move |thumb, progress| {
                    thumb.left(px(left(!on) + (left(on) - left(!on)) * progress))
                },
            )
            .into_any_element()
    };

    segments().when(!enabled, |track| track.opacity(0.5)).child(
        div()
            .relative()
            .flex()
            .child(thumb)
            .children([false, true].map(|value| {
                let item = div()
                    .id((id, value as usize))
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(SIDE))
                    .min_h(px(28.))
                    .rounded_full()
                    .child(if value { "On" } else { "Off" });
                if on == value {
                    item.text_color(theme::heading())
                } else if !enabled {
                    item.text_color(theme::muted())
                } else {
                    let toggle = toggle.clone();
                    item.cursor_pointer()
                        .text_color(theme::muted())
                        .hover(|style| style.text_color(theme::ink()))
                        .on_click(move |event, window, cx| toggle(event, window, cx))
                }
            })),
    )
}

thread_local! {
    /// Each switch's last value and how often it has changed
    static SWITCH_FLIPS: std::cell::RefCell<std::collections::HashMap<&'static str, (bool, usize)>> =
        Default::default();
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
        .text_size(px(theme::small_size()))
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
    div().flex().flex_col().gap_2().p_4().card().child(
        div()
            .font_weight(FontWeight::BOLD)
            .text_color(theme::heading())
            .child(heading.into()),
    )
}

pub trait Card {
    /// The surface every panel and card shares: rounded, white, with an edge and a low shadow
    fn card(self) -> Self;
}

impl<E: Styled> Card for E {
    fn card(self) -> Self {
        self.rounded(px(theme::PANEL_RADIUS))
            .bg(theme::panel())
            .border_1()
            .border_color(theme::border())
            .shadow_2xs()
    }
}

/// One row of a list the user picks from. The selected row keeps an outline, so it stays distinct
/// from a row under the pointer.
pub fn list_row(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    let row = div()
        .id(id)
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .rounded(px(theme::INNER_RADIUS))
        .border_1()
        .cursor_pointer();
    if selected {
        row.bg(theme::panel_hover()).border_color(theme::cat())
    } else {
        row.border_color(gpui::transparent_black())
            .hover(|style| style.bg(theme::panel_hover()))
    }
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
        .text_size(px(theme::body_size() + 2.))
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
                .text_size(px(theme::small_size()))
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
        .card()
        .child(
            div()
                .min_w_0()
                .text_color(theme::value())
                .child(text.into()),
        )
        .child(div().flex_1())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destructive_button_can_be_constructed() {
        let _ = destructive(button("remove-bookmark", "Remove"));
    }

    #[test]
    fn primary_buttons_and_segments_set_their_styles_once() {
        let _ = dimmed(primary_button("run", "Run"));
        let _ = segment("selected", "Memory", true);
        let _ = dimmed(segment("other", "Hardware", false));
        let _ = button("filters", "Filters").pressed(true);
        let _ = list_row("row", true);
    }
}
