//! A single-line text field

use gpui::{
    Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseButton, Pixels, SharedString,
    Window, div, prelude::*, px,
};

use crate::theme;

pub enum TextFieldEvent {
    Changed,
    /// Enter was pressed
    Submitted,
}

pub struct TextField {
    focus: FocusHandle,
    text: String,
    /// A byte offset on a character boundary
    cursor: usize,
    placeholder: SharedString,
    width: Pixels,
    monospace: bool,
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    pub fn new(
        text: &str,
        placeholder: &str,
        width: f32,
        monospace: bool,
        cx: &mut Context<Self>,
    ) -> TextField {
        TextField {
            focus: cx.focus_handle(),
            text: text.to_string(),
            cursor: text.len(),
            placeholder: placeholder.to_string().into(),
            width: px(width),
            monospace,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    fn insert(&mut self, inserted: &str, cx: &mut Context<Self>) {
        self.text.insert_str(self.cursor, inserted);
        self.cursor += inserted.len();
        cx.emit(TextFieldEvent::Changed);
    }

    fn previous_boundary(&self) -> usize {
        self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index)
    }

    fn next_boundary(&self) -> usize {
        self.text[self.cursor..]
            .chars()
            .next()
            .map_or(self.cursor, |next| self.cursor + next.len_utf8())
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        match keystroke.key.as_str() {
            "enter" => cx.emit(TextFieldEvent::Submitted),
            "backspace" if self.cursor > 0 => {
                let start = self.previous_boundary();
                self.text.replace_range(start..self.cursor, "");
                self.cursor = start;
                cx.emit(TextFieldEvent::Changed);
            }
            "delete" if self.cursor < self.text.len() => {
                let end = self.next_boundary();
                self.text.replace_range(self.cursor..end, "");
                cx.emit(TextFieldEvent::Changed);
            }
            "left" => self.cursor = self.previous_boundary(),
            "right" => self.cursor = self.next_boundary(),
            "home" => self.cursor = 0,
            "end" => self.cursor = self.text.len(),
            "v" if modifiers.control => {
                if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.insert(&pasted.replace(['\r', '\n'], ""), cx);
                }
            }
            "u" if modifiers.control => {
                self.text.clear();
                self.cursor = 0;
                cx.emit(TextFieldEvent::Changed);
            }
            _ => {
                let typed = keystroke.key_char.as_deref();
                if let Some(typed) = typed
                    && !modifiers.control
                    && !modifiers.alt
                    && !modifiers.platform
                {
                    self.insert(typed, cx);
                }
            }
        }
        cx.notify();
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        let (before, after) = self.text.split_at(self.cursor);
        div()
            .id(self.placeholder.clone())
            .track_focus(&self.focus)
            .on_key_down(
                cx.listener(|field, event: &KeyDownEvent, _, cx| field.on_key_down(event, cx)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|field, _, window, cx| {
                    field.focus.focus(window);
                    field.cursor = field.text.len();
                    cx.notify();
                }),
            )
            .flex()
            .items_center()
            .w(self.width)
            .h(px(28.))
            .px_2()
            .overflow_hidden()
            .whitespace_nowrap()
            .rounded_md()
            .border_1()
            .border_color(if focused {
                theme::accent()
            } else {
                theme::border()
            })
            .bg(theme::background())
            .text_color(theme::text())
            .when(self.monospace, |field| field.font_family(theme::MONO_FONT))
            .text_size(px(13.))
            .when(self.text.is_empty() && !focused, |field| {
                field.child(
                    div()
                        .text_color(theme::muted())
                        .child(self.placeholder.clone()),
                )
            })
            .when(!self.text.is_empty() || focused, |field| {
                field
                    .child(before.to_string())
                    .when(focused, |field| {
                        field.child(div().w(px(1.)).h(px(15.)).bg(theme::accent()))
                    })
                    .child(after.to_string())
            })
    }
}
