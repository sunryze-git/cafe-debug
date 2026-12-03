//! Read and inspect memory ranges exposed by the connected Wii U agent.

use std::{fs::OpenOptions, io::Write, ops::Range, path::Path};

use gpui::{
    ClipboardItem, Context, Div, Entity, EventEmitter, UniformListScrollHandle, Window, div,
    prelude::*, px, uniform_list,
};
use protocol::{MAX_READ, MemoryRegion};
use serde::{Deserialize, Serialize};

use crate::connection::{Connection, Request};
use crate::scrollbar::{Scrollbar, Scrolled};
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme;
use crate::widgets::{
    Card, Pressed, button, chip, destructive, dimmed, empty_state, labelled, primary_button,
};

const BYTES_PER_ROW: usize = 16;
const DEFAULT_ADDRESS: &str = "0x50000000";
const DEFAULT_LENGTH: &str = "0x100";
const MAX_BOOKMARKS: usize = 32;
const MAX_BOOKMARK_LABEL_CHARS: usize = 80;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct MemoryPreferences {
    pub bookmarks: Vec<MemoryBookmark>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct MemoryBookmark {
    pub label: String,
    pub address: u32,
    pub length: u32,
}

pub enum MemoryEvent {
    PreferencesChanged(MemoryPreferences),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ByteOrder {
    #[default]
    Big,
    Little,
}

struct Dump {
    address: u32,
    bytes: Vec<u8>,
}

/// A byte the inspector shows is filled with the accent, and bytes of a find match are tinted, so
/// neither looks like the cyan address column
fn byte_state(cell: gpui::Stateful<Div>, found: bool, selected: bool) -> gpui::Stateful<Div> {
    let cell = cell.cursor_pointer().rounded(px(2.));
    if selected {
        cell.bg(theme::cat()).text_color(gpui::white())
    } else if found {
        cell.bg(theme::panel_hover())
            .hover(|style| style.bg(theme::control_hover_surface()))
    } else {
        cell.hover(|style| style.bg(theme::panel_hover()))
    }
}

/// The line under the controls: what the last action did, or why it failed
enum Message {
    Info(String),
    Error(String),
}

pub struct MemoryView {
    connection: Connection,
    address: Entity<TextField>,
    length: Entity<TextField>,
    find: Entity<TextField>,
    bookmark_label: Entity<TextField>,
    dump: Option<Dump>,
    baseline: Option<Dump>,
    compare_enabled: bool,
    bookmarks: Vec<MemoryBookmark>,
    byte_order: ByteOrder,
    inspect_offset: Option<usize>,
    find_text_mode: bool,
    regions: Option<Vec<MemoryRegion>>,
    connected: bool,
    tools_expanded: bool,
    request_id: u64,
    pending_id: Option<u64>,
    message: Option<Message>,
    find_match: Option<Range<usize>>,
    scroll: UniformListScrollHandle,
    scrollbar: Scrollbar,
}

impl EventEmitter<MemoryEvent> for MemoryView {}

fn parse_number(text: &str) -> Option<u32> {
    let text = text.trim();
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

fn parse_range(address: &str, length: &str) -> Result<(u32, u32), String> {
    let address =
        parse_number(address).ok_or_else(|| format!("`{}` is not an address", address.trim()))?;
    let length =
        parse_number(length).ok_or_else(|| format!("`{}` is not a size", length.trim()))?;
    if length == 0 || length > MAX_READ {
        return Err(format!("A read is 1 to {MAX_READ:#x} bytes"));
    }

    if u64::from(address) + u64::from(length) > u64::from(u32::MAX) + 1 {
        return Err("The range passes the end of the address space".into());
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

fn parse_find_pattern(text: &str) -> Result<Vec<u8>, String> {
    let trimmed = text.trim();
    let trimmed = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    let compact: String = trimmed
        .chars()
        .filter(|ch| !ch.is_ascii_whitespace())
        .collect();
    if compact.is_empty() {
        return Err("Enter bytes such as `de ad be ef`".into());
    }

    if !compact.len().is_multiple_of(2) {
        return Err("Hex byte patterns need an even number of digits".into());
    }

    if compact.len() > MAX_READ as usize * 2 {
        return Err("The search pattern is too long".into());
    }

    (0..compact.len())
        .step_by(2)
        .map(|offset| {
            u8::from_str_radix(&compact[offset..offset + 2], 16)
                .map_err(|_| "Use hexadecimal byte pairs, for example `de ad be ef`".into())
        })
        .collect()
}

fn parse_text_pattern(text: &str) -> Result<Vec<u8>, String> {
    if text.is_empty() {
        return Err("Enter text to search for".into());
    }

    if text.len() > MAX_READ as usize {
        return Err("The search text is too long".into());
    }

    Ok(text.as_bytes().to_vec())
}

fn valid_bookmark(bookmark: &MemoryBookmark) -> bool {
    !bookmark.label.trim().is_empty()
        && bookmark.label.chars().count() <= MAX_BOOKMARK_LABEL_CHARS
        && !bookmark.label.chars().any(char::is_control)
        && parse_range(&bookmark.address.to_string(), &bookmark.length.to_string()).is_ok()
}

fn normalize_bookmarks(bookmarks: Vec<MemoryBookmark>) -> Vec<MemoryBookmark> {
    let mut normalized = Vec::new();

    for mut bookmark in bookmarks {
        bookmark.label = bookmark.label.trim().to_string();

        if !valid_bookmark(&bookmark)
            || normalized
                .iter()
                .any(|saved: &MemoryBookmark| saved.label.eq_ignore_ascii_case(&bookmark.label))
        {
            continue;
        }

        normalized.push(bookmark);

        if normalized.len() == MAX_BOOKMARKS {
            break;
        }
    }

    normalized
}

fn ordered_u16(bytes: &[u8], order: ByteOrder) -> u16 {
    let bytes = [bytes[0], bytes[1]];
    match order {
        ByteOrder::Big => u16::from_be_bytes(bytes),
        ByteOrder::Little => u16::from_le_bytes(bytes),
    }
}

fn ordered_u32(bytes: &[u8], order: ByteOrder) -> u32 {
    let bytes = [bytes[0], bytes[1], bytes[2], bytes[3]];
    match order {
        ByteOrder::Big => u32::from_be_bytes(bytes),
        ByteOrder::Little => u32::from_le_bytes(bytes),
    }
}

fn ordered_u64(bytes: &[u8], order: ByteOrder) -> u64 {
    let bytes = [
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ];

    match order {
        ByteOrder::Big => u64::from_be_bytes(bytes),
        ByteOrder::Little => u64::from_le_bytes(bytes),
    }
}

fn format_float(value: f64) -> String {
    if value.is_nan() {
        "NaN".into()
    } else if value == f64::INFINITY {
        "+∞".into()
    } else if value == f64::NEG_INFINITY {
        "−∞".into()
    } else {
        format!("{value:?}")
    }
}

fn format_float32(value: f32) -> String {
    if value.is_nan() {
        "NaN".into()
    } else if value == f32::INFINITY {
        "+∞".into()
    } else if value == f32::NEG_INFINITY {
        "−∞".into()
    } else {
        format!("{value:?}")
    }
}

fn decode_values(bytes: &[u8], offset: usize, order: ByteOrder) -> Vec<(&'static str, String)> {
    let Some(tail) = bytes.get(offset..) else {
        return Vec::new();
    };

    if tail.is_empty() {
        return Vec::new();
    }

    let mut values = vec![
        ("u8", format!("{}", tail[0])),
        ("i8", format!("{}", tail[0] as i8)),
    ];

    if tail.len() >= 2 {
        let value = ordered_u16(tail, order);
        values.push(("u16", value.to_string()));
        values.push(("i16", (value as i16).to_string()));
    }

    if tail.len() >= 4 {
        let value = ordered_u32(tail, order);
        values.push(("u32", value.to_string()));
        values.push(("i32", (value as i32).to_string()));
        values.push(("f32", format_float32(f32::from_bits(value))));
    }

    if tail.len() >= 8 {
        values.push((
            "f64",
            format_float(f64::from_bits(ordered_u64(tail, order))),
        ));
    }

    values
}

fn find_match(bytes: &[u8], pattern: &[u8], from: usize) -> Option<Range<usize>> {
    if pattern.is_empty() || pattern.len() > bytes.len() {
        return None;
    }

    let mut prefix = vec![0; pattern.len()];
    let mut matched = 0;

    for index in 1..pattern.len() {
        while matched > 0 && pattern[index] != pattern[matched] {
            matched = prefix[matched - 1];
        }
        if pattern[index] == pattern[matched] {
            matched += 1;
            prefix[index] = matched;
        }
    }

    let mut matched = 0;

    for (index, byte) in bytes.iter().enumerate().skip(from) {
        while matched > 0 && *byte != pattern[matched] {
            matched = prefix[matched - 1];
        }

        if *byte == pattern[matched] {
            matched += 1;
            if matched == pattern.len() {
                let start = index + 1 - pattern.len();
                return Some(start..index + 1);
            }
        }
    }

    None
}

fn changed_bytes(current: &[u8], baseline: &[u8]) -> Vec<bool> {
    current
        .iter()
        .enumerate()
        .map(|(index, byte)| baseline.get(index) != Some(byte))
        .collect()
}

fn range_in_regions(address: u32, length: u32, regions: &[MemoryRegion]) -> bool {
    let end = u64::from(address) + u64::from(length);
    regions.iter().any(|region| {
        address >= region.start
            && end <= u64::from(region.end_exclusive)
            && end > u64::from(address)
    })
}

fn write_new_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                format!("{} already exists; choose another path", path.display())
            } else {
                format!("Could not create {}: {error}", path.display())
            }
        })?;
    file.write_all(bytes)
        .map_err(|error| format!("Could not write {}: {error}", path.display()))
}

impl MemoryView {
    pub fn new(connection: Connection, cx: &mut Context<Self>) -> MemoryView {
        let address =
            cx.new(|cx| TextField::new(DEFAULT_ADDRESS, "IOSU address", 140., true, cx).sunken());
        let length = cx.new(|cx| TextField::new(DEFAULT_LENGTH, "Bytes", 80., true, cx).sunken());
        let find = cx.new(|cx| TextField::new("", "Find hex bytes", 180., true, cx).sunken());
        let bookmark_label =
            cx.new(|cx| TextField::new("", "Bookmark name", 120., false, cx).sunken());
        for field in [&address, &length] {
            cx.subscribe(field, |view, _, event: &TextFieldEvent, cx| {
                if matches!(event, TextFieldEvent::Submitted) {
                    view.read(cx);
                }
            })
            .detach();
        }

        cx.subscribe(&find, |view, _, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Submitted) {
                view.find_next(cx);
            }
        })
        .detach();

        cx.subscribe(&bookmark_label, |view, _, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Submitted) {
                view.save_bookmark(cx);
            }
        })
        .detach();

        let scroll = UniformListScrollHandle::new();
        MemoryView {
            connection,
            address,
            length,
            find,
            bookmark_label,
            dump: None,
            baseline: None,
            compare_enabled: true,
            bookmarks: Vec::new(),
            byte_order: ByteOrder::Big,
            inspect_offset: None,
            find_text_mode: false,
            regions: None,
            connected: false,
            tools_expanded: false,
            request_id: 0,
            pending_id: None,
            message: None,
            find_match: None,
            scrollbar: Scrollbar::new(Scrolled::List(scroll.clone())),
            scroll,
        }
    }

    pub fn set_preferences(&mut self, preferences: MemoryPreferences, cx: &mut Context<Self>) {
        self.bookmarks = normalize_bookmarks(preferences.bookmarks);
        cx.notify();
    }

    fn preferences(&self) -> MemoryPreferences {
        MemoryPreferences {
            bookmarks: self.bookmarks.clone(),
        }
    }

    fn emit_preferences_changed(&self, cx: &mut Context<Self>) {
        cx.emit(MemoryEvent::PreferencesChanged(self.preferences()));
    }

    fn save_bookmark(&mut self, cx: &mut Context<Self>) {
        let label = self.bookmark_label.read(cx).text().trim().to_owned();
        let (address, length) =
            match parse_range(self.address.read(cx).text(), self.length.read(cx).text()) {
                Ok(range) => range,
                Err(error) => {
                    self.message = Some(Message::Error(error));
                    cx.notify();
                    return;
                }
            };

        let bookmark = MemoryBookmark {
            label,
            address,
            length,
        };

        if !valid_bookmark(&bookmark) {
            self.message = Some(Message::Error(format!(
                "Use a bookmark name of 1 to {MAX_BOOKMARK_LABEL_CHARS} printable characters"
            )));
            cx.notify();
            return;
        }

        if let Some(existing) = self
            .bookmarks
            .iter_mut()
            .find(|saved| saved.label.eq_ignore_ascii_case(&bookmark.label))
        {
            *existing = bookmark;
        } else if self.bookmarks.len() < MAX_BOOKMARKS {
            self.bookmarks.push(bookmark);
        } else {
            self.message = Some(Message::Error(format!(
                "You can save up to {MAX_BOOKMARKS} addresses"
            )));
            cx.notify();
            return;
        }

        self.message = Some(Message::Info("Address saved".into()));
        self.emit_preferences_changed(cx);
        cx.notify();
    }

    fn select_bookmark(&mut self, bookmark: &MemoryBookmark, cx: &mut Context<Self>) {
        self.address.update(cx, |field, cx| {
            field.set_text(&format!("0x{:08x}", bookmark.address), cx)
        });

        self.length.update(cx, |field, cx| {
            field.set_text(&format!("0x{:x}", bookmark.length), cx)
        });

        self.inspect_offset = None;
        self.message = Some(Message::Info(
            "Bookmark address filled in. Choose Read to fetch its bytes.".into(),
        ));
        cx.notify();
    }

    fn remove_bookmark(&mut self, bookmark: &MemoryBookmark, cx: &mut Context<Self>) {
        self.bookmarks.retain(|saved| saved != bookmark);
        self.emit_preferences_changed(cx);
        cx.notify();
    }

    pub fn set_connected(&mut self, connected: bool, cx: &mut Context<Self>) {
        self.connected = connected;
        if !connected {
            self.pending_id = None;
        }
        cx.notify();
    }

    pub fn set_regions(
        &mut self,
        result: Result<Vec<MemoryRegion>, String>,
        cx: &mut Context<Self>,
    ) {
        self.regions = result.ok();
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.request_id = self.request_id.wrapping_add(1);
        self.pending_id = None;
        self.dump = None;
        self.baseline = None;
        self.regions = None;
        self.compare_enabled = true;
        self.find_match = None;
        self.inspect_offset = None;
        self.message = None;
        cx.notify();
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        if !self.connected || self.pending_id.is_some() {
            return;
        }

        match parse_range(self.address.read(cx).text(), self.length.read(cx).text()) {
            Ok((address, length)) => {
                if self
                    .regions
                    .as_ref()
                    .is_some_and(|regions| !range_in_regions(address, length, regions))
                {
                    self.message = Some(Message::Error(
                        "The agent does not allow reads from that range".into(),
                    ));
                } else {
                    self.request_id = self.request_id.wrapping_add(1);
                    self.pending_id = Some(self.request_id);
                    self.connection.send(Request::ReadMemory {
                        id: self.request_id,
                        address,
                        length,
                    });
                    self.message = None;
                }
            }
            Err(message) => self.message = Some(Message::Error(message)),
        }

        cx.notify();
    }

    pub fn show(
        &mut self,
        id: u64,
        address: u32,
        result: Result<Vec<u8>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.pending_id != Some(id) {
            return;
        }

        self.pending_id = None;

        match result {
            Ok(bytes) => {
                if self.baseline.as_ref().is_some_and(|baseline| {
                    baseline.address != address || baseline.bytes.len() != bytes.len()
                }) {
                    self.baseline = None;
                }

                self.dump = Some(Dump { address, bytes });
                self.message = None;
                self.find_match = None;
                self.inspect_offset = None;
                self.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
            }
            Err(message) => self.message = Some(Message::Error(message)),
        }
        cx.notify();
    }

    fn find_next(&mut self, cx: &mut Context<Self>) {
        let pattern = match if self.find_text_mode {
            parse_text_pattern(self.find.read(cx).text())
        } else {
            parse_find_pattern(self.find.read(cx).text())
        } {
            Ok(pattern) => pattern,
            Err(message) => {
                self.message = Some(Message::Error(message));
                cx.notify();
                return;
            }
        };

        let Some(dump) = &self.dump else {
            self.message = Some(Message::Error("Read a range before searching".into()));
            cx.notify();
            return;
        };

        let next = self.find_match.as_ref().map_or(0, |range| range.start + 1);
        self.find_match = find_match(&dump.bytes, &pattern, next)
            .or_else(|| find_match(&dump.bytes, &pattern, 0));
        if let Some(found) = &self.find_match {
            self.scroll
                .scroll_to_item(found.start / BYTES_PER_ROW, gpui::ScrollStrategy::Center);
            self.message = Some(Message::Info(format!(
                "Found at 0x{:08x}",
                u64::from(dump.address) + found.start as u64
            )));
        } else {
            self.message = Some(Message::Info("No match in this read range".into()));
        }

        cx.notify();
    }

    fn page(&mut self, direction: i64, cx: &mut Context<Self>) {
        if !self.connected || self.pending_id.is_some() {
            return;
        }

        let Ok((address, length)) =
            parse_range(self.address.read(cx).text(), self.length.read(cx).text())
        else {
            return;
        };

        let next = i64::from(address) + direction * i64::from(length);
        if !(0..=i64::from(u32::MAX)).contains(&next) {
            self.message = Some(Message::Info(
                "This is the last page of the readable region".into(),
            ));
            cx.notify();
            return;
        }

        let next = next as u32;

        if let Some(regions) = &self.regions {
            let current_region = regions.iter().find(|region| {
                address >= region.start
                    && u64::from(address) + u64::from(length) <= u64::from(region.end_exclusive)
            });

            if !current_region.is_some_and(|region| {
                next >= region.start
                    && u64::from(next) + u64::from(length) <= u64::from(region.end_exclusive)
            }) {
                self.message = Some(Message::Info(
                    "This is the last page of the readable region".into(),
                ));
                cx.notify();
                return;
            }
        }

        self.address
            .update(cx, |field, cx| field.set_text(&format!("0x{next:08x}"), cx));
        self.read(cx);
    }

    fn save_baseline(&mut self, cx: &mut Context<Self>) {
        if let Some(dump) = &self.dump {
            self.baseline = Some(Dump {
                address: dump.address,
                bytes: dump.bytes.clone(),
            });
            self.compare_enabled = true;
            self.message = Some(Message::Info(
                "Snapshot saved. Read again to compare changes.".into(),
            ));
            cx.notify();
        }
    }

    fn copy_hex(&self, cx: &mut Context<Self>) {
        if let Some(dump) = &self.dump {
            let text = dump
                .bytes
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<Vec<_>>()
                .join(" ");
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let Some(dump) = &self.dump else {
            return;
        };

        let bytes = dump.bytes.clone();
        let length = bytes.len();
        let prompt = cx.prompt_for_new_path(Path::new("."), Some("memory.bin"));

        cx.spawn(async move |this, cx| match prompt.await {
            Ok(Ok(Some(path))) => {
                let path_for_write = path.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { write_new_file(&path_for_write, &bytes) })
                    .await;
                let message = match result {
                    Ok(()) => {
                        Message::Info(format!("Exported {length} bytes to {}", path.display()))
                    }
                    Err(error) => Message::Error(error),
                };

                let _ = this.update(cx, |view, cx| {
                    view.message = Some(message);
                    cx.notify();
                });
            }
            Ok(Ok(None)) => {}
            Ok(Err(error)) => {
                let message = Message::Error(format!("Could not open save dialog: {error}"));
                let _ = this.update(cx, |view, cx| {
                    view.message = Some(message);
                    cx.notify();
                });
            }
            Err(_) => {}
        })
        .detach();
    }

    fn render_rows(&self, range: Range<usize>, view_entity: Entity<Self>) -> Vec<Div> {
        let Some(dump) = &self.dump else {
            return Vec::new();
        };

        let changes = self
            .compare_enabled
            .then_some(())
            .and(self.baseline.as_ref())
            .map(|baseline| changed_bytes(&dump.bytes, &baseline.bytes));
        range
            .map(|index| {
                let start = index * BYTES_PER_ROW;
                let row = &dump.bytes[start..(start + BYTES_PER_ROW).min(dump.bytes.len())];
                let address = u64::from(dump.address) + start as u64;
                let mut line = div()
                    .flex()
                    .gap_4()
                    .h(px(theme::ROW_HEIGHT))
                    .px_4()
                    .whitespace_nowrap()
                    .child(
                        div()
                            .text_color(theme::heading())
                            .child(format!("{address:08x}")),
                    );
                let mut hex = div().flex().text_color(theme::text());

                for (column, byte) in row.iter().enumerate() {
                    if column == 8 {
                        hex = hex.child(div().w(px(theme::data_char_width())));
                    }

                    let offset = start + column;
                    let changed = changes.as_ref().is_some_and(|flags| flags[offset]);
                    let found = self
                        .find_match
                        .as_ref()
                        .is_some_and(|matched| matched.contains(&offset));
                    let mut byte_cell = div()
                        .id(("memory-hex-byte", offset))
                        .text_color(if found {
                            theme::heading()
                        } else if changed {
                            theme::value()
                        } else {
                            theme::text()
                        })
                        .child(format!("{byte:02x} "));
                    byte_cell = byte_state(byte_cell, found, self.inspect_offset == Some(offset));

                    let entity = view_entity.clone();
                    hex = hex.child(byte_cell.on_click(move |_, _, cx| {
                        entity.update(cx, |view, cx| {
                            view.inspect_offset = Some(offset);
                            cx.notify();
                        });
                    }));
                }

                for column in row.len()..BYTES_PER_ROW {
                    if column == 8 {
                        hex = hex.child(div().w(px(theme::data_char_width())));
                    }
                    hex = hex.child("   ");
                }

                let mut ascii = div().flex().text_color(theme::muted());

                for (column, byte) in row.iter().enumerate() {
                    let offset = start + column;
                    let found = self
                        .find_match
                        .as_ref()
                        .is_some_and(|matched| matched.contains(&offset));
                    let mut byte_cell = div()
                        .id(("memory-ascii-byte", offset))
                        .text_color(if found {
                            theme::heading()
                        } else {
                            theme::muted()
                        })
                        .child(printable(*byte).to_string());
                    byte_cell = byte_state(byte_cell, found, self.inspect_offset == Some(offset));

                    let entity = view_entity.clone();
                    ascii = ascii.child(byte_cell.on_click(move |_, _, cx| {
                        entity.update(cx, |view, cx| {
                            view.inspect_offset = Some(offset);
                            cx.notify();
                        });
                    }));
                }

                line = line.child(hex).child(ascii);
                line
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
        let enabled = self.connected && self.pending_id.is_none();
        let tint = theme::mint();

        let mut read_controls = div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_end()
            .gap_2()
            .p_3()
            .card()
            .child(labelled("IOSU address", self.address.clone()))
            .child(labelled("Size", self.length.clone()))
            .child(
                primary_button(
                    "memory-read",
                    if enabled {
                        "Read"
                    } else if self.pending_id.is_some() {
                        "Reading…"
                    } else {
                        "Read"
                    },
                )
                .when(!enabled, dimmed)
                .when(enabled, |button| {
                    button.on_click(cx.listener(|view, _, _, cx| view.read(cx)))
                }),
            );

        read_controls = read_controls
            .child(
                button("memory-prev", "Previous page")
                    .when(!enabled, dimmed)
                    .when(enabled, |button| {
                        button.on_click(cx.listener(|view, _, _, cx| view.page(-1, cx)))
                    }),
            )
            .child(
                button("memory-next", "Next page")
                    .when(!enabled, dimmed)
                    .when(enabled, |button| {
                        button.on_click(cx.listener(|view, _, _, cx| view.page(1, cx)))
                    }),
            )
            .child(
                button(
                    "memory-tools-toggle",
                    if self.tools_expanded {
                        "Hide tools"
                    } else {
                        "More tools"
                    },
                )
                .pressed(self.tools_expanded)
                .on_click(cx.listener(|view, _, _, cx| {
                    view.tools_expanded = !view.tools_expanded;
                    cx.notify();
                })),
            );

        let mut controls = div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_end()
            .gap_2()
            .p_3()
            .card()
            .child(labelled("Find pattern", self.find.clone()))
            .child(
                button(
                    "memory-find-mode",
                    if self.find_text_mode { "Text" } else { "Hex" },
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.find_text_mode = !view.find_text_mode;
                    view.find_match = None;
                    view.message = None;
                    cx.notify();
                })),
            )
            .child(
                button("memory-find-next", "Find next")
                    .when(self.dump.is_none(), dimmed)
                    .when(self.dump.is_some(), |button| {
                        button.on_click(cx.listener(|view, _, _, cx| view.find_next(cx)))
                    }),
            )
            .child(
                button("memory-copy-hex", "Copy hex")
                    .when(self.dump.is_none(), dimmed)
                    .when(self.dump.is_some(), |button| {
                        button.on_click(cx.listener(|view, _, _, cx| view.copy_hex(cx)))
                    }),
            )
            .child(
                button("memory-snapshot", "Save snapshot")
                    .when(self.dump.is_none(), dimmed)
                    .when(self.dump.is_some(), |button| {
                        button.on_click(cx.listener(|view, _, _, cx| view.save_baseline(cx)))
                    }),
            )
            .child(
                button(
                    "memory-compare",
                    if self.compare_enabled && self.baseline.is_some() {
                        "Compare: on"
                    } else {
                        "Compare: off"
                    },
                )
                .pressed(self.compare_enabled && self.baseline.is_some())
                .when(self.baseline.is_none(), dimmed)
                .when(self.baseline.is_some(), |button| {
                    button.on_click(cx.listener(|view, _, _, cx| {
                        view.compare_enabled = !view.compare_enabled;
                        cx.notify();
                    }))
                }),
            )
            .child(
                button("memory-export", "Export binary")
                    .when(self.dump.is_none(), dimmed)
                    .when(self.dump.is_some(), |button| {
                        button.on_click(cx.listener(|view, _, _, cx| view.export(cx)))
                    }),
            )
            .child(labelled("Save address", self.bookmark_label.clone()))
            .child(
                button("memory-save-bookmark", "Save")
                    .on_click(cx.listener(|view, _, _, cx| view.save_bookmark(cx))),
            );

        if let Some(regions) = &self.regions {
            for (index, region) in regions.iter().enumerate() {
                let start = region.start;
                let length = region
                    .end_exclusive
                    .saturating_sub(region.start)
                    .min(MAX_READ);
                controls = controls.child(
                    chip(
                        ("memory-region", index),
                        format!("0x{start:08x} + {length:#x}"),
                        false,
                        tint,
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.address.update(cx, |field, cx| {
                            field.set_text(&format!("0x{start:08x}"), cx)
                        });
                        view.length
                            .update(cx, |field, cx| field.set_text(&format!("0x{length:x}"), cx));
                        view.read(cx);
                    })),
                );
            }
        }

        let mut content = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .gap_3()
            .child(read_controls)
            .when(self.tools_expanded, |view| {
                view.child(crate::widgets::reveal("memory-tools-panel", controls))
            });
        if let Some(dump) = &self.dump {
            let changed = self
                .compare_enabled
                .then_some(())
                .and(self.baseline.as_ref())
                .filter(|baseline| {
                    baseline.address == dump.address && baseline.bytes.len() == dump.bytes.len()
                })
                .map(|baseline| {
                    changed_bytes(&dump.bytes, &baseline.bytes)
                        .into_iter()
                        .filter(|changed| *changed)
                        .count()
                });

            let state = format!(
                "{} bytes at 0x{:08x}{}",
                dump.bytes.len(),
                dump.address,
                changed.map_or(String::new(), |count| format!(" · {count} changed"))
            );
            content = content.child(
                div()
                    .flex()
                    .gap_3()
                    .text_size(px(theme::small_size()))
                    .text_color(theme::muted())
                    .child(state),
            );
        }

        if let Some(message) = &self.message {
            let (text, tint) = match message {
                Message::Info(text) => (text, theme::muted()),
                Message::Error(text) => (text, theme::nose()),
            };
            content = content.child(
                div()
                    .text_size(px(theme::small_size()))
                    .text_color(tint)
                    .child(text.clone()),
            );
        }

        if self.tools_expanded && !self.bookmarks.is_empty() {
            content =
                content.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(theme::small_size()))
                                .text_color(theme::muted())
                                .child("Saved addresses"),
                        )
                        .children(self.bookmarks.iter().enumerate().flat_map(
                            |(index, bookmark)| {
                                let selected = bookmark.clone();
                                let removed = bookmark.clone();
                                let entity = cx.entity();
                                [
                                    chip(
                                        ("memory-bookmark", index),
                                        format!(
                                            "{} · 0x{:08x} + {:#x}",
                                            bookmark.label, bookmark.address, bookmark.length
                                        ),
                                        false,
                                        tint,
                                    )
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.select_bookmark(&selected, cx)
                                    }))
                                    .into_any_element(),
                                    destructive(button(("memory-bookmark-remove", index), "×"))
                                        .on_click(move |_, _, cx| {
                                            entity.update(cx, |view, cx| {
                                                view.remove_bookmark(&removed, cx)
                                            });
                                        })
                                        .into_any_element(),
                                ]
                            },
                        )),
                );
        }

        if self.tools_expanded
            && let Some(regions) = &self.regions
        {
            let description = format!(
                "{} permitted IOSU memory region{} · reads are limited to agent-reported ranges",
                regions.len(),
                if regions.len() == 1 { "" } else { "s" }
            );
            content = content.child(
                div()
                    .text_size(px(theme::small_size()))
                    .text_color(theme::muted())
                    .child(description),
            );
        } else if self.tools_expanded {
            let tools_note = "Enter IOSU addresses only. Which ranges can be read depends on the agent and on the console's state.";
            content = content.child(
                div()
                    .text_size(px(theme::small_size()))
                    .text_color(theme::muted())
                    .child(tools_note),
            );
        }

        if let (Some(dump), Some(offset)) = (&self.dump, self.inspect_offset)
            && offset < dump.bytes.len()
        {
            let address = u64::from(dump.address) + offset as u64;
            let order = match self.byte_order {
                ByteOrder::Big => "Big-endian",
                ByteOrder::Little => "Little-endian",
            };
            let values = decode_values(&dump.bytes, offset, self.byte_order);

            content = content.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .rounded(px(theme::INNER_RADIUS))
                    .bg(theme::panel())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_color(theme::heading())
                                    .child(format!("Selected byte · 0x{address:08x}")),
                            )
                            .child(button("memory-byte-order", order).on_click(cx.listener(
                                |view, _, _, cx| {
                                    view.byte_order = match view.byte_order {
                                        ByteOrder::Big => ByteOrder::Little,
                                        ByteOrder::Little => ByteOrder::Big,
                                    };
                                    cx.notify();
                                },
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_3()
                            .children(values.into_iter().map(|(kind, value)| {
                                div()
                                    .flex()
                                    .gap_1()
                                    .child(div().text_color(theme::muted()).child(kind))
                                    .child(div().text_color(theme::text()).child(value))
                            })),
                    ),
            );
        } else if self.dump.is_some() {
            content = content.child(
                div()
                    .text_size(px(theme::small_size()))
                    .text_color(theme::muted())
                    .child("Click a byte in the dump to inspect its values."),
            );
        }

        if self.dump.is_none() {
            let guidance = if self.connected {
                "Enter an IOSU address and size that the agent allows, then choose Read."
            } else {
                "Connect to a console to read an IOSU memory range."
            };

            return content.child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(empty_state(guidance)),
            );
        }

        content.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .py_2()
                .overflow_hidden()
                .card()
                .font_family(theme::data_font())
                .text_size(theme::data_size())
                .child(
                    uniform_list(
                        "memory-rows",
                        rows,
                        cx.processor({
                            let memory = cx.entity();
                            move |view, range, _, _| view.render_rows(range, memory.clone())
                        }),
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
    fn ranges_are_bounded_by_address_space_and_protocol_limit() {
        assert_eq!(parse_range("0x50000000", "0x100"), Ok((0x5000_0000, 0x100)));
        assert_eq!(parse_range("0", "65536"), Ok((0, 0x10000)));
        assert!(parse_range("0", "0").is_err());
        assert!(parse_range("0", "0x10001").is_err());
        assert!(parse_range("0xfffffff0", "0x20").is_err());
        assert!(parse_range("0xfffffff0", "0x10").is_ok());
    }

    #[test]
    fn finds_hex_byte_patterns_from_a_bounded_offset() {
        let pattern = parse_find_pattern("0xDE ad\tbe ef").unwrap();
        assert_eq!(pattern, [0xde, 0xad, 0xbe, 0xef]);
        assert_eq!(
            find_match(&[1, 0xde, 0xad, 0xbe, 0xef], &pattern, 0),
            Some(1..5)
        );
        assert_eq!(find_match(&[1, 0xde, 0xad, 0xbe, 0xef], &pattern, 2), None);
        assert!(parse_find_pattern("f").is_err());
        assert!(parse_find_pattern("gg").is_err());
    }

    #[test]
    fn searches_literal_utf8_text_as_bytes() {
        let pattern = parse_text_pattern("Wii U 🐈").unwrap();
        let bytes = b"prefix Wii U \xf0\x9f\x90\x88 suffix";
        let found = find_match(bytes, &pattern, 0).unwrap();
        assert_eq!(&bytes[found.clone()], "Wii U 🐈".as_bytes());
        assert_eq!(find_match(b"nothing here", &pattern, 0), None);
        assert!(parse_text_pattern("").is_err());
    }

    #[test]
    fn search_handles_overlapping_matches_and_the_full_read_limit() {
        assert_eq!(
            find_match(&[0xaa, 0xaa, 0xaa], &[0xaa, 0xaa], 1),
            Some(1..3)
        );
        let bytes = vec![0x55; MAX_READ as usize];
        assert_eq!(find_match(&bytes, &[0x55; 32], 0), Some(0..32));
        assert_eq!(
            find_match(&bytes, &[0x55; 32], 65_000),
            Some(65_000..65_032)
        );
    }

    #[test]
    fn compares_snapshots_and_checks_entire_range_containment() {
        assert_eq!(changed_bytes(&[1, 2, 4], &[1, 2, 3]), [false, false, true]);
        let region = MemoryRegion {
            start: 0x1000,
            end_exclusive: 0x1100,
            method: protocol::ReadMethod::KernelRead32,
        };

        assert!(range_in_regions(0x1000, 0x100, &[region]));
        assert!(!range_in_regions(0x1000, 1, &[]));
        assert!(range_in_regions(0x10f0, 0x10, &[region]));
        assert!(!range_in_regions(0x10f0, 0x20, &[region]));
        assert!(!range_in_regions(0x1100, 1, &[region]));
    }

    #[test]
    fn typed_values_use_big_endian_by_default_and_respect_short_tails() {
        let big = decode_values(&[0x01, 0x02, 0x03, 0x04], 0, ByteOrder::Big);
        assert_eq!(big[0], ("u8", "1".into()));
        assert_eq!(big[1], ("i8", "1".into()));
        assert_eq!(big[2], ("u16", "258".into()));
        assert_eq!(big[4], ("u32", "16909060".into()));
        assert!(!big.iter().any(|(kind, _)| *kind == "f64"));

        let little = decode_values(&[0x01, 0x02, 0x03, 0x04], 0, ByteOrder::Little);
        assert_eq!(little[2], ("u16", "513".into()));
        assert_eq!(little[4], ("u32", "67305985".into()));
        assert_eq!(
            decode_values(&[0x80], 0, ByteOrder::Big)[1],
            ("i8", "-128".into())
        );
        assert_eq!(decode_values(&[1], 2, ByteOrder::Big), []);
    }

    #[test]
    fn float_values_are_decoded_and_non_finite_values_are_named() {
        assert_eq!(
            decode_values(&[0x3f, 0x80, 0, 0], 0, ByteOrder::Big)[6],
            ("f32", "1.0".into())
        );
        assert_eq!(
            decode_values(&[0x3d, 0xcc, 0xcc, 0xcd], 0, ByteOrder::Big)[6],
            ("f32", "0.1".into())
        );
        assert_eq!(
            decode_values(&[0x3f, 0xf0, 0, 0, 0, 0, 0, 0], 0, ByteOrder::Big)[7],
            ("f64", "1.0".into())
        );

        assert_eq!(format_float(f64::NAN), "NaN");
        assert_eq!(format_float(f64::INFINITY), "+∞");
        assert_eq!(format_float(f64::NEG_INFINITY), "−∞");

        assert_eq!(format_float32(f32::NAN), "NaN");
        assert_eq!(format_float32(f32::INFINITY), "+∞");
        assert_eq!(format_float32(f32::NEG_INFINITY), "−∞");
    }

    #[test]
    fn bookmark_preferences_reject_invalid_and_duplicate_entries() {
        let prefs: MemoryPreferences = serde_json::from_str("{}").unwrap();
        assert!(prefs.bookmarks.is_empty());
        let valid = MemoryBookmark {
            label: "Heap".into(),
            address: 0x1000,
            length: 0x100,
        };

        assert!(valid_bookmark(&valid));
        assert!(!valid_bookmark(&MemoryBookmark {
            label: " ".into(),
            ..valid.clone()
        }));

        assert!(!valid_bookmark(&MemoryBookmark {
            length: 0,
            ..valid.clone()
        }));

        assert!(!valid_bookmark(&MemoryBookmark {
            length: MAX_READ + 1,
            ..valid.clone()
        }));

        assert!(!valid_bookmark(&MemoryBookmark {
            address: u32::MAX,
            length: 2,
            ..valid.clone()
        }));

        assert!(!valid_bookmark(&MemoryBookmark {
            label: "bad\nname".into(),
            ..valid.clone()
        }));

        let normalized = normalize_bookmarks(vec![
            valid.clone(),
            MemoryBookmark {
                label: "heap".into(),
                address: 2,
                length: 4,
            },
            MemoryBookmark {
                label: "Bad".into(),
                address: u32::MAX,
                length: 2,
            },
        ]);
        assert_eq!(normalized, [valid]);
    }

    #[test]
    fn export_never_overwrites_an_existing_path() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("wiiu-memory-export-{nonce}"));
        write_new_file(&path, &[1, 2, 3]).unwrap();
        assert!(
            write_new_file(&path, &[4])
                .unwrap_err()
                .contains("already exists")
        );
        assert_eq!(std::fs::read(&path).unwrap(), [1, 2, 3]);
        std::fs::remove_file(path).unwrap();
    }
}
