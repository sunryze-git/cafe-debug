//! A single-line text field

use gpui::{
    App, Bounds, ClipboardItem, Context, Element, ElementId, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextRun, Window, div,
    fill, point, prelude::*, px, relative, size,
};

use crate::theme;

pub enum TextFieldEvent {
    Changed,
    /// Enter was pressed
    Submitted,
}

#[derive(Clone, Debug, Default)]
struct EditModel {
    text: String,
    cursor: usize,
    anchor: Option<usize>,
}

impl EditModel {
    fn new(text: &str) -> Self {
        Self {
            text: text.to_string(),
            cursor: text.len(),
            anchor: None,
        }
    }

    fn set_text(&mut self, text: &str) {
        self.text.clear();
        self.text.push_str(text);
        self.cursor = self.text.len();
        self.anchor = None;
    }

    fn selection(&self) -> Option<std::ops::Range<usize>> {
        self.anchor
            .filter(|anchor| *anchor != self.cursor)
            .map(|anchor| anchor.min(self.cursor)..anchor.max(self.cursor))
    }

    fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.text.len();
    }

    fn previous_boundary(&self, from: usize) -> usize {
        self.text[..from]
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index)
    }

    fn next_boundary(&self, from: usize) -> usize {
        self.text[from..]
            .chars()
            .next()
            .map_or(from, |next| from + next.len_utf8())
    }

    fn previous_word_boundary(&self, from: usize) -> usize {
        let mut chars = self.text[..from].char_indices().rev();
        while let Some((_, ch)) = chars.next() {
            if !ch.is_whitespace() {
                for (word_index, word_ch) in chars {
                    if word_ch.is_whitespace() {
                        return word_index + word_ch.len_utf8();
                    }
                }
                return 0;
            }
        }

        0
    }

    fn next_word_boundary(&self, from: usize) -> usize {
        let iter = self.text[from..].char_indices();
        let mut saw_word = false;

        for (offset, ch) in iter {
            if ch.is_whitespace() {
                if saw_word {
                    return from + offset;
                }
            } else {
                saw_word = true;
            }
        }

        self.text.len()
    }

    fn move_to(&mut self, destination: usize, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = destination;
    }

    fn move_horizontal(&mut self, right: bool, by_word: bool, extend: bool) {
        if !extend && let Some(selection) = self.selection() {
            self.move_to(
                if right {
                    selection.end
                } else {
                    selection.start
                },
                false,
            );
            return;
        }

        let destination = match (right, by_word) {
            (false, true) => self.previous_word_boundary(self.cursor),
            (true, true) => self.next_word_boundary(self.cursor),
            (false, false) => self.previous_boundary(self.cursor),
            (true, false) => self.next_boundary(self.cursor),
        };

        self.move_to(destination, extend);
    }

    fn replace_selection(&mut self, inserted: &str) {
        if let Some(selection) = self.selection() {
            self.text.replace_range(selection.clone(), inserted);
            self.cursor = selection.start + inserted.len();
            self.anchor = None;
        } else {
            self.text.insert_str(self.cursor, inserted);
            self.cursor += inserted.len();
        }
    }

    fn delete_backward(&mut self, by_word: bool) -> bool {
        if let Some(selection) = self.selection() {
            self.text.replace_range(selection.clone(), "");
            self.cursor = selection.start;
            self.anchor = None;
            true
        } else if self.cursor > 0 {
            let start = if by_word {
                self.previous_word_boundary(self.cursor)
            } else {
                self.previous_boundary(self.cursor)
            };

            self.text.replace_range(start..self.cursor, "");
            self.cursor = start;
            true
        } else {
            false
        }
    }

    fn delete_forward(&mut self, by_word: bool) -> bool {
        if let Some(selection) = self.selection() {
            self.text.replace_range(selection.clone(), "");
            self.cursor = selection.start;
            self.anchor = None;
            true
        } else if self.cursor < self.text.len() {
            let end = if by_word {
                self.next_word_boundary(self.cursor)
            } else {
                self.next_boundary(self.cursor)
            };

            self.text.replace_range(self.cursor..end, "");
            true
        } else {
            false
        }
    }
}

pub struct TextField {
    focus: FocusHandle,
    edit: EditModel,
    placeholder: SharedString,
    width: f32,
    /// Takes the width left in its row instead of `width`
    stretch: bool,
    /// Sits on a panel and so is darker than it, instead of lighter than the window
    sunken: bool,
    monospace: bool,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    visible_start: usize,
    selecting: bool,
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
            edit: EditModel::new(text),
            placeholder: placeholder.to_string().into(),
            width,
            stretch: false,
            sunken: false,
            monospace,
            last_layout: None,
            last_bounds: None,
            visible_start: 0,
            selecting: false,
        }
    }

    pub fn stretched(mut self) -> TextField {
        self.stretch = true;
        self
    }

    pub fn sunken(mut self) -> TextField {
        self.sunken = true;
        self
    }

    pub fn text(&self) -> &str {
        &self.edit.text
    }

    /// Replaces the text without telling anyone
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.edit.set_text(text);
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.edit.set_text("");
        cx.emit(TextFieldEvent::Changed);
        cx.notify();
    }

    fn emit_changed(&self, cx: &mut Context<Self>) {
        cx.emit(TextFieldEvent::Changed);
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(line)) = (&self.last_bounds, &self.last_layout) else {
            return self.edit.cursor;
        };
        let x = (position.x - bounds.left()).max(Pixels::ZERO);
        (self.visible_start + line.closest_index_for_x(x)).min(self.edit.text.len())
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(window);
        let target = self.index_for_mouse_position(event.position);
        self.edit.move_to(target, event.modifiers.shift);
        self.selecting = true;
        cx.notify();
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            let target = self.index_for_mouse_position(event.position);
            self.edit.move_to(target, true);
            cx.notify();
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let word_modifier = modifiers.control || modifiers.alt;
        let select_modifier = modifiers.control || modifiers.platform;
        let mut changed = false;

        match keystroke.key.as_str() {
            "enter" => cx.emit(TextFieldEvent::Submitted),
            "a" if select_modifier => self.edit.select_all(),
            "c" if select_modifier => {
                if let Some(selection) = self.edit.selection() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.edit.text[selection].to_string(),
                    ));
                }
            }
            "x" if select_modifier => {
                if let Some(selection) = self.edit.selection() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.edit.text[selection.clone()].to_string(),
                    ));
                    self.edit.text.replace_range(selection.clone(), "");
                    self.edit.cursor = selection.start;
                    self.edit.anchor = None;
                    changed = true;
                }
            }
            "v" if select_modifier => {
                if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    let pasted = flatten_newlines(&pasted);
                    if !pasted.is_empty() || self.edit.selection().is_some() {
                        self.edit.replace_selection(&pasted);
                        changed = true;
                    }
                }
            }
            "backspace" => changed = self.edit.delete_backward(word_modifier),
            "delete" => changed = self.edit.delete_forward(word_modifier),
            "left" => self
                .edit
                .move_horizontal(false, word_modifier, modifiers.shift),
            "right" => self
                .edit
                .move_horizontal(true, word_modifier, modifiers.shift),
            "home" => self.edit.move_to(0, modifiers.shift),
            "end" => self.edit.move_to(self.edit.text.len(), modifiers.shift),
            "u" if modifiers.control => {
                self.edit.set_text("");
                changed = true;
            }
            _ => {
                let typed = keystroke.key_char.as_deref();
                if let Some(typed) = typed
                    && !modifiers.control
                    && !modifiers.alt
                    && !modifiers.platform
                {
                    self.edit.replace_selection(typed);
                    changed = true;
                }
            }
        }

        if changed {
            self.emit_changed(cx);
        }

        cx.notify();
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        div()
            .id(self.placeholder.clone())
            .track_focus(&self.focus)
            .on_key_down(
                cx.listener(|field, event: &KeyDownEvent, _, cx| field.on_key_down(event, cx)),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .flex()
            .items_center()
            .when(self.stretch, |field| field.flex_1().min_w_0())
            .when(!self.stretch, |field| field.w(px(self.width)))
            .h(px(32.))
            .px_3()
            .cursor_text()
            .overflow_hidden()
            .whitespace_nowrap()
            .rounded_full()
            .border_1()
            .border_color(if focused {
                theme::cat()
            } else {
                theme::border()
            })
            .bg(match (focused, self.sunken) {
                (true, _) => theme::panel_hover(),
                (false, true) => theme::panel_sunken(),
                (false, false) => theme::panel(),
            })
            .when(!focused, |field| {
                field.hover(|style| style.border_color(theme::cat()))
            })
            .text_color(theme::text())
            .when(self.monospace, |field| {
                field
                    .font_family(theme::data_font())
                    .text_size(theme::data_size())
            })
            .when(!self.monospace, |field| {
                field.text_size(px(theme::body_size()))
            })
            .child(TextFieldText { field: cx.entity() })
    }
}

struct TextFieldText {
    field: gpui::Entity<TextField>,
}

struct TextFieldTextPaint {
    line: ShapedLine,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    visible_start: usize,
}

impl IntoElement for TextFieldText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextFieldText {
    type RequestLayoutState = ();
    type PrepaintState = TextFieldTextPaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let field = self.field.read(cx);
        let focused = field.focus.is_focused(window);
        let placeholder = field.edit.text.is_empty() && !focused;
        let text = if placeholder {
            field.placeholder.to_string()
        } else {
            field.edit.text.clone()
        };

        let style = window.text_style();
        let (visible, visible_start, cursor_offset) = if placeholder {
            (&text[..], 0, 0)
        } else {
            visible_line(&text, field.edit.cursor, bounds.size.width, field.monospace)
        };

        let selected = if placeholder {
            None
        } else {
            field.edit.selection().and_then(|range| {
                let start = range.start.max(visible_start);
                let end = range.end.min(visible_start + visible.len());
                (start < end).then_some(start - visible_start..end - visible_start)
            })
        };

        let line_text = if visible.is_empty() { " " } else { visible };
        let base_color = if placeholder {
            theme::muted().into()
        } else {
            style.color
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let mut runs = Vec::new();

        if let Some(selection) = &selected {
            if selection.start > 0 {
                runs.push(TextRun {
                    len: selection.start,
                    font: style.font(),
                    color: base_color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                });
            }

            runs.push(TextRun {
                len: selection.end - selection.start,
                font: style.font(),
                color: theme::ink().into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            });

            if selection.end < line_text.len() {
                runs.push(TextRun {
                    len: line_text.len() - selection.end,
                    font: style.font(),
                    color: base_color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                });
            }
        } else {
            runs.push(TextRun {
                len: line_text.len(),
                font: style.font(),
                color: base_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            });
        }

        let line =
            window
                .text_system()
                .shape_line(line_text.to_string().into(), font_size, &runs, None);
        let selection = selected.map(|range| {
            fill(
                Bounds::new(
                    point(bounds.left() + line.x_for_index(range.start), bounds.top()),
                    size(
                        line.x_for_index(range.end) - line.x_for_index(range.start),
                        bounds.size.height,
                    ),
                ),
                theme::heading(),
            )
        });

        let cursor = (!placeholder && focused).then(|| {
            fill(
                Bounds::new(
                    point(
                        bounds.left() + line.x_for_index(cursor_offset),
                        bounds.top(),
                    ),
                    size(px(2.), bounds.size.height),
                ),
                theme::heading(),
            )
        });

        TextFieldTextPaint {
            line,
            cursor,
            selection,
            visible_start,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        paint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(selection) = paint.selection.take() {
            window.paint_quad(selection);
        }

        paint
            .line
            .paint(bounds.origin, window.line_height(), window, cx)
            .unwrap();
        if let Some(cursor) = paint.cursor.take() {
            window.paint_quad(cursor);
        }

        let line = paint.line.clone();
        let visible_start = paint.visible_start;
        self.field.update(cx, |field, _| {
            field.last_layout = Some(line);
            field.last_bounds = Some(bounds);
            field.visible_start = visible_start;
        });
    }
}

fn visible_line(
    text: &str,
    cursor: usize,
    available_width: Pixels,
    monospace: bool,
) -> (&str, usize, usize) {
    let char_width = if monospace {
        theme::data_char_width()
    } else {
        theme::body_size() * 0.55
    };

    let capacity = (available_width / px(char_width)).floor() as usize;
    let capacity = capacity.max(2);
    let boundaries = text
        .char_indices()
        .map(|(offset, _)| offset)
        .chain(std::iter::once(text.len()))
        .collect::<Vec<_>>();
    let cursor_index = boundaries.partition_point(|offset| *offset < cursor);
    let count = boundaries.len().saturating_sub(1);
    let mut start_index = cursor_index.saturating_sub(capacity.saturating_sub(1));
    if start_index + capacity > count {
        start_index = count.saturating_sub(capacity);
    }

    let end_index = (start_index + capacity).min(count);
    let start = boundaries[start_index];
    let end = boundaries[end_index];
    let visible = &text[start..end];
    let cursor_offset = cursor.saturating_sub(start).min(visible.len());
    (visible, start, cursor_offset)
}

fn flatten_newlines(text: &str) -> String {
    let mut flattened = String::with_capacity(text.len());
    let mut previous_was_newline = false;

    for ch in text.chars() {
        if matches!(ch, '\r' | '\n' | '\u{2028}' | '\u{2029}') {
            if !previous_was_newline {
                flattened.push(' ');
            }
            previous_was_newline = true;
        } else {
            flattened.push(ch);
            previous_was_newline = false;
        }
    }

    flattened
}

#[cfg(test)]
mod tests {
    use super::{EditModel, visible_line};
    use gpui::px;

    #[test]
    fn visible_slice_uses_the_actual_field_width_and_preserves_utf8_boundaries() {
        let text = "0123456789abcdef";
        let (narrow, narrow_start, _) = visible_line(text, text.len(), px(40.), true);
        let (wide, wide_start, _) = visible_line(text, text.len(), px(120.), true);
        assert!(wide.len() > narrow.len());
        assert_eq!(&text[narrow_start..narrow_start + narrow.len()], narrow);
        assert_eq!(&text[wide_start..wide_start + wide.len()], wide);

        let unicode = "a🐈bcdef";
        let cursor = "a🐈".len();
        let (visible, start, cursor_offset) = visible_line(unicode, cursor, px(32.), true);
        assert!(unicode.is_char_boundary(start));
        assert!(unicode.is_char_boundary(start + visible.len()));
        assert!(visible.is_char_boundary(cursor_offset));
        assert_eq!(&unicode[start + cursor_offset..], "bcdef");
    }

    #[test]
    fn selection_and_replacement_preserve_unicode_boundaries() {
        let mut edit = EditModel::new("café 🐈");
        edit.move_to("café ".len(), false);
        edit.move_horizontal(true, false, true);
        assert_eq!(edit.selection(), Some("café ".len().."café 🐈".len()));
        edit.replace_selection("猫");
        assert_eq!(edit.text, "café 猫");
        assert_eq!(edit.cursor, "café 猫".len());
        assert!(edit.text.is_char_boundary(edit.cursor));
    }

    #[test]
    fn shift_navigation_and_backspace_delete_selected_range() {
        let mut edit = EditModel::new("alpha βeta");
        edit.move_to("alpha ".len(), false);
        edit.move_horizontal(true, false, true);
        assert_eq!(edit.selection(), Some("alpha ".len().."alpha β".len()));
        assert!(edit.delete_backward(false));
        assert_eq!(edit.text, "alpha eta");
        assert_eq!(edit.cursor, "alpha ".len());
    }

    #[test]
    fn word_navigation_uses_unicode_whitespace_boundaries() {
        let edit = EditModel::new("one 日本語  two");
        assert_eq!(edit.next_word_boundary(0), "one".len());
        assert_eq!(edit.next_word_boundary("one ".len()), "one 日本語".len());
        assert_eq!(
            edit.previous_word_boundary("one 日本語  two".len()),
            "one 日本語  ".len()
        );
        assert_eq!(
            edit.previous_word_boundary("one 日本語".len()),
            "one ".len()
        );
    }

    #[test]
    fn select_all_and_word_deletion_stay_on_character_boundaries() {
        let mut edit = EditModel::new("🧪 file name");
        edit.select_all();
        assert_eq!(edit.selection(), Some(0..edit.text.len()));
        assert!(edit.delete_backward(true));
        assert!(edit.text.is_empty());

        edit.set_text("éclair path");
        edit.move_to(edit.text.len(), false);
        assert!(edit.delete_backward(true));
        assert_eq!(edit.text, "éclair ");
        assert!(edit.text.is_char_boundary(edit.cursor));
    }

    #[test]
    fn flatten_newlines_turns_paragraph_breaks_into_single_spaces() {
        assert_eq!(
            super::flatten_newlines("first\r\n\nsecond\u{2028}third"),
            "first second third"
        );
    }
}
