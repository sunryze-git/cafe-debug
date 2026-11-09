//! The Memory tab: reads a range through the agent and shows it as a hex dump

use std::ops::Range;

use gpui::{
    Context, Div, Entity, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};
use protocol::MAX_READ;

use crate::connection::{Connection, Request};
use crate::scrollbar::{Scrollbar, Scrolled};
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme;
use crate::widgets::{button, empty_state, labelled};

const BYTES_PER_ROW: usize = 16;
const DEFAULT_ADDRESS: &str = "0x50000000";
const DEFAULT_LENGTH: &str = "0x100";

struct Dump {
    address: u32,
    bytes: Vec<u8>,
}

pub struct MemoryView {
    connection: Connection,
    address: Entity<TextField>,
    length: Entity<TextField>,
    dump: Option<Dump>,
    /// Why there is nothing to show, or what went wrong with the last read
    message: Option<String>,
    waiting: bool,
    scroll: UniformListScrollHandle,
    scrollbar: Scrollbar,
}

/// Decimal or `0x` hexadecimal
fn parse_number(text: &str) -> Option<u32> {
    let text = text.trim();
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// The range to ask for, or what is wrong with the fields
fn parse_range(address: &str, length: &str) -> Result<(u32, u32), String> {
    let address =
        parse_number(address).ok_or_else(|| format!("`{}` is not an address", address.trim()))?;
    let length =
        parse_number(length).ok_or_else(|| format!("`{}` is not a size", length.trim()))?;
    if length == 0 || length > MAX_READ {
        return Err(format!("A read is 1 to {MAX_READ:#x} bytes"));
    }
    if u64::from(address) + u64::from(length) > u64::from(u32::MAX) + 1 {
        return Err("The range passes the end of the address space".to_string());
    }
    Ok((address, length))
}

fn printable(byte: u8) -> char {
    if byte.is_ascii_graphic() || byte == b' ' {
        char::from(byte)
    } else {
        '.'
    }
}

/// Two groups of eight bytes
fn hex_column(row: &[u8]) -> String {
    let mut text = String::new();
    for column in 0..BYTES_PER_ROW {
        if column == 8 {
            text.push(' ');
        }
        match row.get(column) {
            Some(byte) => text.push_str(&format!("{byte:02x} ")),
            None => text.push_str("   "),
        }
    }
    text
}

impl MemoryView {
    pub fn new(connection: Connection, cx: &mut Context<Self>) -> MemoryView {
        let address =
            cx.new(|cx| TextField::new(DEFAULT_ADDRESS, "Address", 140., true, cx).sunken());
        let length = cx.new(|cx| TextField::new(DEFAULT_LENGTH, "Size", 100., true, cx).sunken());
        for field in [&address, &length] {
            cx.subscribe(field, |view, _, event: &TextFieldEvent, cx| {
                if matches!(event, TextFieldEvent::Submitted) {
                    view.read(cx);
                }
            })
            .detach();
        }
        let scroll = UniformListScrollHandle::new();
        MemoryView {
            connection,
            address,
            length,
            dump: None,
            message: None,
            waiting: false,
            scrollbar: Scrollbar::new(Scrolled::List(scroll.clone())),
            scroll,
        }
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let range = parse_range(self.address.read(cx).text(), self.length.read(cx).text());
        match range {
            Ok((address, length)) => {
                self.connection
                    .send(Request::ReadMemory { address, length });
                self.waiting = true;
                self.message = None;
            }
            Err(message) => self.message = Some(message),
        }
        cx.notify();
    }

    pub fn show(&mut self, address: u32, result: Result<Vec<u8>, String>, cx: &mut Context<Self>) {
        self.waiting = false;
        match result {
            Ok(bytes) => {
                self.dump = Some(Dump { address, bytes });
                self.message = None;
            }
            Err(message) => self.message = Some(message),
        }
        cx.notify();
    }

    fn render_rows(&self, range: Range<usize>) -> Vec<Div> {
        let Some(dump) = &self.dump else {
            return Vec::new();
        };
        range
            .map(|index| {
                let start = index * BYTES_PER_ROW;
                let row = &dump.bytes[start..(start + BYTES_PER_ROW).min(dump.bytes.len())];
                let address = u64::from(dump.address) + start as u64;
                div()
                    .flex()
                    .gap_4()
                    .h(px(theme::ROW_HEIGHT))
                    .px_4()
                    .whitespace_nowrap()
                    .child(
                        div()
                            .text_color(theme::heading())
                            .child(format!("{address:08x}")),
                    )
                    .child(div().text_color(theme::text()).child(hex_column(row)))
                    .child(
                        div()
                            .text_color(theme::muted())
                            .child(row.iter().map(|&byte| printable(byte)).collect::<String>()),
                    )
            })
            .collect()
    }
}

impl Render for MemoryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self
            .dump
            .as_ref()
            .map_or(0, |dump| dump.bytes.len().div_ceil(BYTES_PER_ROW));
        let mut controls = div()
            .flex()
            .flex_none()
            .items_end()
            .gap_3()
            .p_3()
            .rounded(px(theme::PANEL_RADIUS))
            .bg(theme::panel())
            .child(labelled("Address", self.address.clone()))
            .child(labelled("Size", self.length.clone()))
            .child(div().h(px(30.)).flex().items_center().child(
                button("read", "Read").on_click(cx.listener(|view, _, _, cx| view.read(cx))),
            ));
        if self.waiting {
            controls = controls.child(
                div()
                    .h(px(30.))
                    .flex()
                    .items_center()
                    .text_color(theme::muted())
                    .child("Reading"),
            );
        }
        if let Some(message) = &self.message {
            controls = controls.child(
                div()
                    .h(px(30.))
                    .flex()
                    .items_center()
                    .text_color(theme::nose())
                    .child(message.clone()),
            );
        }
        let view = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .p_4()
            .gap_3()
            .child(controls);
        if self.dump.is_none() {
            return view.child(empty_state("No bytes read yet"));
        }
        view.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .py_2()
                .overflow_hidden()
                .rounded(px(theme::PANEL_RADIUS))
                .bg(theme::panel())
                .font_family(theme::data_font())
                .text_size(theme::data_size())
                .child(
                    uniform_list(
                        "memory-rows",
                        rows,
                        cx.processor(|view, range, _, _| view.render_rows(range)),
                    )
                    .track_scroll(self.scroll.clone())
                    .size_full(),
                )
                .child(self.scrollbar.element()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_decimal_or_hexadecimal() {
        assert_eq!(parse_number("16"), Some(16));
        assert_eq!(parse_number(" 0x10 "), Some(16));
        assert_eq!(parse_number("0XFFFFFFFF"), Some(u32::MAX));
        assert_eq!(parse_number("0x100000000"), None);
        assert_eq!(parse_number("0x"), None);
        assert_eq!(parse_number("ten"), None);
    }

    #[test]
    fn ranges() {
        assert_eq!(parse_range("0x50000000", "0x100"), Ok((0x5000_0000, 0x100)));
        assert_eq!(parse_range("0", "65536"), Ok((0, 0x10000)));
        assert!(parse_range("0", "0").is_err());
        assert!(parse_range("0", "0x10001").is_err());
        assert!(parse_range("0xfffffff0", "0x20").is_err());
        assert!(parse_range("0xfffffff0", "0x10").is_ok());
        assert!(parse_range("x", "1").unwrap_err().contains("address"));
        assert!(parse_range("1", "x").unwrap_err().contains("size"));
    }

    #[test]
    fn a_short_row_is_padded_to_the_width_of_a_full_one() {
        let full = hex_column(&[0x41; 16]);
        let short = hex_column(&[0x41; 3]);
        assert_eq!(full.len(), short.len());
        assert!(full.starts_with("41 41 41 41 41 41 41 41  41 "));
        assert!(short.starts_with("41 41 41    "));
    }

    #[test]
    fn unprintable_bytes_are_dots() {
        let shown: String = [0, 0x20, 0x41, 0x7f, 0xff]
            .iter()
            .map(|&b| printable(b))
            .collect();
        assert_eq!(shown, ". A..");
    }
}
