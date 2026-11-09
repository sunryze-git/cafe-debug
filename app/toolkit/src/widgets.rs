use gpui::{Div, Stateful, div, prelude::*};

use crate::theme;

pub fn button(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .cursor_pointer()
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(theme::border())
        .bg(theme::raised())
        .hover(|style| style.border_color(theme::accent()))
        .child(label)
}
