use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gpui::{Context, Entity, UniformListScrollHandle, div, prelude::*, px, uniform_list};
use protocol::{SdEntry, SdList};

use crate::connection::{Connection, Request};
use crate::scrollbar::{Scrollbar, Scrolled};
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme;
use crate::widgets::{button, dimmed, primary_button, segment, segments, tooltip};

pub const SD_ROOT: &str = "/vol/external01";

const MOUNTS: &[(&str, &str)] = &[
    ("SD card", SD_ROOT),
    ("Internal storage (MLC)", "/vol/storage_mlc01"),
    ("USB storage", "/vol/storage_usb01"),
    ("System files", "/vol/system"),
    ("System storage (SLC)", "/vol/system_slc"),
    ("Wii storage", "/vol/storage_slccmpt01"),
];

fn mount_root(path: &str) -> Option<&'static str> {
    MOUNTS.iter().find_map(|(_, root)| {
        (path == *root
            || path
                .strip_prefix(root)
                .is_some_and(|tail| tail.starts_with('/')))
        .then_some(*root)
    })
}

pub struct FilesView {
    connection: Connection,
    path: Entity<TextField>,
    directory: String,
    entries: Vec<SdEntry>,
    next: Option<u32>,
    generation: u64,
    loading: bool,
    connected: bool,
    message: String,
    transfer: Option<Arc<AtomicBool>>,
    scroll: UniformListScrollHandle,
    scrollbar: Scrollbar,
}

impl FilesView {
    pub fn new(connection: Connection, cx: &mut Context<Self>) -> Self {
        let path = cx.new(|cx| {
            TextField::new(SD_ROOT, "Folder path", 420., true, cx)
                .sunken()
                .stretched()
        });

        cx.subscribe(&path, |view, _, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Submitted) {
                view.list(0, cx);
            }
        })
        .detach();

        let scroll = UniformListScrollHandle::new();
        Self {
            connection,
            path,
            directory: SD_ROOT.into(),
            entries: Vec::new(),
            next: None,
            generation: 0,
            loading: false,
            connected: false,
            message: "Connect, then select a storage location".into(),
            transfer: None,
            scrollbar: Scrollbar::new(Scrolled::List(scroll.clone())),
            scroll,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.transfer.is_some()
    }

    pub fn cancel(&self) {
        if let Some(cancel) = &self.transfer {
            cancel.store(true, Ordering::Release);
        }
    }

    pub fn set_connected(&mut self, connected: bool, cx: &mut Context<Self>) {
        if connected && !self.connected {
            self.message = "Select a storage location to browse files".into();
        }

        self.connected = connected;

        if !connected {
            if let Some(cancel) = self.transfer.take() {
                cancel.store(true, Ordering::Release);
            }
            self.generation = self.generation.wrapping_add(1);
            self.loading = false;
            self.entries.clear();
            self.next = None;
            self.message = "Connect to browse storage".into();
        }

        cx.notify();
    }

    fn list(&mut self, offset: u32, cx: &mut Context<Self>) {
        if !self.connected || self.is_busy() || self.loading {
            return;
        }

        let path = if offset == 0 {
            self.path
                .read(cx)
                .text()
                .trim()
                .trim_end_matches('/')
                .to_string()
        } else {
            self.directory.clone()
        };

        if mount_root(&path).is_none() {
            self.message = "Select a supported storage location".into();
            cx.notify();
            return;
        }

        self.generation = self.generation.wrapping_add(1);

        if offset == 0 {
            self.entries.clear();
            self.next = None;
            self.scroll
                .0
                .borrow()
                .base_handle
                .set_offset(gpui::point(px(0.), px(0.)));
        }

        self.directory = path.clone();
        self.loading = true;
        self.message = "Reading folder…".into();
        self.connection.send(Request::ListSd {
            id: self.generation,
            path,
            offset,
        });

        cx.notify();
    }

    pub fn show(&mut self, id: u64, result: Result<SdList, String>, cx: &mut Context<Self>) {
        if id != self.generation {
            return;
        }

        self.loading = false;

        match result {
            Ok(SdList::Entries {
                next_offset,
                entries,
            }) => {
                self.entries.extend(entries);
                self.next = next_offset;
                self.message = if self.entries.is_empty() {
                    "This folder is empty".into()
                } else {
                    format!(
                        "{} entries{}",
                        self.entries.len(),
                        if self.next.is_some() { " loaded" } else { "" }
                    )
                };
            }
            Ok(SdList::Failed(1)) => {
                let message = "The agent did not allow this folder. Older agents only open SD card paths; the other storage locations need a newer agent, which you can install from Dashboard.";
                self.message = message.into();
            }
            Ok(SdList::Failed(status)) => {
                self.message = format!("Cannot read folder. Filesystem status 0x{status:08x}")
            }
            Err(error) => self.message = format!("Cannot read folder. {error}"),
        }

        cx.notify();
    }

    pub fn transfer_update(&mut self, result: Result<(u64, bool), String>, cx: &mut Context<Self>) {
        match result {
            Ok((bytes, done)) => {
                self.message = if done {
                    format!("Downloaded {bytes} bytes")
                } else {
                    format!("Downloading… {bytes} bytes")
                };
                if done {
                    self.transfer = None;
                }
            }
            Err(error) => {
                self.message = error;
                self.transfer = None;
            }
        }

        cx.notify();
    }

    fn open(&mut self, name: &str, cx: &mut Context<Self>) {
        let path = format!("{}/{name}", self.directory);
        self.path.update(cx, |field, cx| field.set_text(&path, cx));
        self.list(0, cx);
    }

    fn download(&mut self, entry: SdEntry, cx: &mut Context<Self>) {
        if !self.connected || self.is_busy() {
            return;
        }

        let remote = format!("{}/{}", self.directory, entry.name);
        let generation = self.generation;
        let prompt = cx.prompt_for_new_path(Path::new("."), Some(&entry.name));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(destination))) = prompt.await {
                let _ = this.update(cx, |view, cx| {
                    if view.generation != generation || !view.connected || view.is_busy() {
                        return;
                    }

                    let cancel = Arc::new(AtomicBool::new(false));
                    view.transfer = Some(cancel.clone());
                    view.message = format!("Downloading {}…", entry.name);
                    view.connection.send(Request::DownloadSd {
                        path: remote,
                        destination,
                        cancel,
                    });

                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Drop for FilesView {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl FilesView {
    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let entry = &self.entries[index];
        let available = self.connected && !self.loading && !self.is_busy();
        let item = entry.clone();

        let row = div()
            .id(("sd-entry", index))
            .w_full()
            .whitespace_nowrap()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .h(px(48.))
            .rounded(px(theme::CONTROL_RADIUS))
            .hover(|style| style.bg(theme::panel_hover()))
            .child(
                div()
                    .w(px(52.))
                    .text_color(theme::muted())
                    .child(if entry.directory { "Folder" } else { "File" }),
            )
            .child(
                div()
                    .id(("sd-name", index))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .tooltip(tooltip(entry.name.clone()))
                    .child(entry.name.clone()),
            )
            .child(
                div()
                    .font_family(theme::data_font())
                    .text_size(theme::data_small_size())
                    .text_color(theme::muted())
                    .child(if entry.directory {
                        String::new()
                    } else {
                        format!("{} B", entry.size)
                    }),
            );

        let action = button(
            ("sd-action", index),
            if entry.directory { "Open" } else { "Download" },
        );

        row.child(if available {
            action.on_click(cx.listener(move |view, _, _, cx| {
                if item.directory {
                    view.open(&item.name, cx);
                } else {
                    view.download(item.clone(), cx);
                }
            }))
        } else {
            dimmed(action)
        })
    }
}

impl Render for FilesView {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let available = self.connected && !self.loading && !self.is_busy();
        let rows = uniform_list(
            "files-list",
            self.entries.len(),
            cx.processor(|view, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| view.render_row(index, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.scroll.clone())
        .size_full();
        let mut mounts = segments();

        for (index, &(name, root)) in MOUNTS.iter().enumerate() {
            let selected = mount_root(&self.directory) == Some(root);
            let item = segment(("file-mount", index), name, selected).tooltip(tooltip(format!(
                "{root} • Availability checked when opened"
            )));
            mounts = mounts.child(if available {
                item.on_click(cx.listener(move |view, _, _, cx| {
                    view.path.update(cx, |field, cx| field.set_text(root, cx));
                    view.list(0, cx);
                }))
            } else {
                dimmed(item)
            });
        }

        let open = button("sd-open", "Open folder");
        let up = button("sd-up", "Up");
        let panel = if self.entries.is_empty() {
            let (heading, detail): (&str, String) = if !self.connected {
                (
                    "Connect to browse console storage",
                    "Once a console connects, you can browse its files and download them. Changing files is not supported.".into(),
                )
            } else if self.loading {
                (
                    "Reading folder",
                    "The folder contents will appear here.".into(),
                )
            } else if self.message == "This folder is empty" {
                (
                    "This folder is empty",
                    "Choose another storage location or go up one folder.".into(),
                )
            } else if self.message.starts_with("Cannot read folder")
                || self.message.starts_with("Folder not allowed")
            {
                ("Cannot open this folder", self.message.clone())
            } else {
                (
                    "Choose a storage location",
                    "Use the buttons above, or type a supported folder path.".into(),
                )
            };

            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    div()
                        .text_size(px(theme::BODY_SIZE + 2.))
                        .text_color(theme::text())
                        .child(heading),
                )
                .child(
                    div()
                        .text_size(px(theme::SMALL_SIZE))
                        .text_color(theme::muted())
                        .child(detail),
                )
                .when(
                    self.connected && !self.loading && self.message != "This folder is empty",
                    |empty| {
                        empty.child(
                            primary_button("sd-browse-default", "Browse SD card").on_click(
                                cx.listener(|view, _, _, cx| {
                                    view.path
                                        .update(cx, |field, cx| field.set_text(SD_ROOT, cx));
                                    view.list(0, cx);
                                }),
                            ),
                        )
                    },
                )
        } else {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_3()
                        .h(px(36.))
                        .text_size(px(theme::SMALL_SIZE))
                        .text_color(theme::muted())
                        .child(div().w(px(52.)).child("Type"))
                        .child(div().flex_1().child("Name"))
                        .child(div().w(px(92.)).child("Size"))
                        .child(div().w(px(80.)).child("Action")),
                )
                .child(rows)
        };

        let storage_note = "Older agents can only open the SD card. Other locations, such as USB storage, may not be present on this console.";
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_3()
            .child(div().flex().child(mounts))
            .child(
                div()
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(theme::muted())
                    .child(storage_note),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_3()
                    .child(self.path.clone())
                    .child(if available {
                        open.on_click(cx.listener(|view, _, _, cx| view.list(0, cx)))
                    } else {
                        dimmed(open)
                    })
                    .child(
                        if available
                            && mount_root(&self.directory)
                                .is_some_and(|root| self.directory != root)
                        {
                            up.on_click(cx.listener(|view, _, _, cx| {
                                let parent = Path::new(&view.directory)
                                    .parent()
                                    .and_then(Path::to_str)
                                    .unwrap_or(SD_ROOT)
                                    .to_string();
                                view.path
                                    .update(cx, |field, cx| field.set_text(&parent, cx));
                                view.list(0, cx);
                            }))
                        } else {
                            dimmed(up)
                        },
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_color(theme::muted())
                    .child(self.message.clone())
                    .when(self.is_busy(), |row| {
                        row.child(
                            button("sd-cancel", "Cancel download")
                                .on_click(cx.listener(|view, _, _, _| view.cancel())),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .rounded(px(theme::PANEL_RADIUS))
                    .bg(theme::panel())
                    .relative()
                    .overflow_hidden()
                    .child(panel)
                    .child(self.scrollbar.element()),
            )
            .when_some(self.next, |view, offset| {
                view.child(if available {
                    button("sd-more", "Load more")
                        .on_click(cx.listener(move |view, _, _, cx| view.list(offset, cx)))
                } else {
                    dimmed(button("sd-more", "Load more"))
                })
            })
            .child(
                div()
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(theme::muted())
                    .child("Files here are read-only. Downloads are saved on your computer."),
            )
    }
}
