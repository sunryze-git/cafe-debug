use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gpui::{
    Context, Entity, Focusable, PathPromptOptions, UniformListScrollHandle, Window, div,
    prelude::*, px, uniform_list,
};
use protocol::{MAX_SD_PATH, SdEntry, SdList};

use crate::connection::{Connection, Request, SdChange};
use crate::scrollbar::{Scrollbar, Scrolled};
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme;
use crate::widgets::{
    Card, button, destructive, dimmed, primary_button, segment, segments, tooltip,
};

pub const SD_ROOT: &str = "/vol/external01";
const TYPE_WIDTH: f32 = 52.;
const SIZE_WIDTH: f32 = 92.;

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

/// Whether the console accepts changes in `directory`
fn writable(directory: &str) -> bool {
    mount_root(directory) == Some(SD_ROOT)
}

fn join(directory: &str, name: &str) -> String {
    format!("{directory}/{name}")
}

/// The path of a new entry called `name` in `directory`, if the console accepts it
fn child_path(directory: &str, name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter a name".into());
    }
    if matches!(name, "." | "..")
        || name
            .bytes()
            .any(|byte| !(0x20..=0x7e).contains(&byte) || byte == b'/' || byte == b'\\')
    {
        return Err(format!(
            "{name} is not a name the console accepts. Use plain ASCII characters without / or \\"
        ));
    }
    let path = join(directory, name);
    if path.len() > MAX_SD_PATH {
        return Err(format!(
            "{name} makes the path longer than {MAX_SD_PATH} characters"
        ));
    }
    Ok(path)
}

/// What a transfer or change in progress is doing
enum Busy {
    Download(Arc<AtomicBool>),
    Upload(Arc<AtomicBool>),
    Change,
}

impl Busy {
    fn cancel(&self) {
        if let Self::Download(cancel) | Self::Upload(cancel) = self {
            cancel.store(true, Ordering::Release);
        }
    }
}

/// A change that waits for the name or the confirmation in the bar below the path
#[derive(Clone)]
enum Pending {
    NewFolder,
    Rename(String),
    Delete(SdEntry),
}

pub struct FilesView {
    connection: Connection,
    path: Entity<TextField>,
    name: Entity<TextField>,
    pending: Option<Pending>,
    directory: String,
    entries: Vec<SdEntry>,
    next: Option<u32>,
    generation: u64,
    loading: bool,
    /// Whether the last folder read worked
    listed: bool,
    connected: bool,
    message: String,
    busy: Option<Busy>,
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
        let name = cx.new(|cx| TextField::new("", "Name", 280., true, cx).sunken());
        cx.subscribe(&name, |view, _, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Submitted) {
                view.confirm(cx);
            }
        })
        .detach();
        let scroll = UniformListScrollHandle::new();
        Self {
            connection,
            path,
            name,
            pending: None,
            directory: SD_ROOT.into(),
            entries: Vec::new(),
            next: None,
            generation: 0,
            loading: false,
            listed: false,
            connected: false,
            message: "Connect, then select a storage location".into(),
            busy: None,
            scrollbar: Scrollbar::new(Scrolled::List(scroll.clone())),
            scroll,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.busy.is_some()
    }

    pub fn cancel(&self) {
        if let Some(busy) = &self.busy {
            busy.cancel();
        }
    }

    /// Whether the buttons that change the SD card are shown
    fn changeable(&self) -> bool {
        self.connected && self.listed && writable(&self.directory)
    }

    /// The Action column fits Download, or Download, Rename and Delete where files can change
    fn action_width(&self) -> f32 {
        if self.changeable() { 260. } else { 100. }
    }

    pub fn set_connected(&mut self, connected: bool, cx: &mut Context<Self>) {
        if connected && !self.connected {
            self.message = "Select a storage location to browse files".into();
        }

        self.connected = connected;

        if !connected {
            if let Some(busy) = self.busy.take() {
                busy.cancel();
            }
            self.pending = None;
            self.generation = self.generation.wrapping_add(1);
            self.loading = false;
            self.listed = false;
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
            self.pending = None;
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
        self.listed = matches!(result, Ok(SdList::Entries { .. }));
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
                    self.busy = None;
                }
            }
            Err(error) => {
                self.message = error;
                self.busy = None;
            }
        }

        cx.notify();
    }

    pub fn upload_update(&mut self, result: Result<(u64, bool), String>, cx: &mut Context<Self>) {
        match result {
            Ok((bytes, false)) => self.message = format!("Uploading… {bytes} bytes"),
            Ok((bytes, true)) => {
                self.busy = None;
                self.message = format!("Uploaded {bytes} bytes");
                self.refresh(cx);
                return;
            }
            Err(error) => {
                self.message = error;
                self.busy = None;
            }
        }
        cx.notify();
    }

    pub fn change_update(&mut self, result: Result<(), String>, cx: &mut Context<Self>) {
        self.busy = None;
        match result {
            Ok(()) => self.refresh(cx),
            Err(error) => {
                self.message = format!("Cannot change the SD card. {error}");
                cx.notify();
            }
        }
    }

    /// Reads the shown folder again, for example to show what a change did
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let directory = self.directory.clone();
        self.path
            .update(cx, |field, cx| field.set_text(&directory, cx));
        self.list(0, cx);
    }

    fn open(&mut self, name: &str, cx: &mut Context<Self>) {
        let path = join(&self.directory, name);
        self.path.update(cx, |field, cx| field.set_text(&path, cx));
        self.list(0, cx);
    }

    fn download(&mut self, entry: SdEntry, cx: &mut Context<Self>) {
        if !self.connected || self.is_busy() {
            return;
        }
        let remote = join(&self.directory, &entry.name);
        let generation = self.generation;
        let prompt = cx.prompt_for_new_path(Path::new("."), Some(&entry.name));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(destination))) = prompt.await {
                let _ = this.update(cx, |view, cx| {
                    if view.generation != generation || !view.connected || view.is_busy() {
                        return;
                    }

                    let cancel = Arc::new(AtomicBool::new(false));
                    view.busy = Some(Busy::Download(cancel.clone()));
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

    fn upload(&mut self, cx: &mut Context<Self>) {
        if !self.changeable() || self.loading || self.is_busy() {
            return;
        }
        let generation = self.generation;
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose a file to upload".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = prompt.await
                && let Some(source) = paths.into_iter().next()
            {
                let _ = this.update(cx, |view, cx| {
                    if view.generation == generation
                        && view.changeable()
                        && !view.loading
                        && !view.is_busy()
                    {
                        view.start_upload(source, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn start_upload(&mut self, source: PathBuf, cx: &mut Context<Self>) {
        let name = source
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        match child_path(&self.directory, &name) {
            Ok(path)
                if self
                    .entries
                    .iter()
                    .any(|entry| join(&self.directory, &entry.name) == path) =>
            {
                self.message =
                    format!("{name} is already in this folder. Delete or rename it first");
            }
            Ok(path) => {
                let cancel = Arc::new(AtomicBool::new(false));
                self.busy = Some(Busy::Upload(cancel.clone()));
                self.message = format!("Uploading {name}…");
                self.connection.send(Request::UploadSd {
                    source,
                    path,
                    cancel,
                });
            }
            Err(error) => self.message = format!("Cannot upload. {error}"),
        }
        cx.notify();
    }

    fn begin(&mut self, pending: Pending, window: &mut Window, cx: &mut Context<Self>) {
        if !self.changeable() || self.loading || self.is_busy() {
            return;
        }
        let name = match &pending {
            Pending::Rename(name) => name.clone(),
            _ => String::new(),
        };
        self.name.update(cx, |field, cx| field.set_text(&name, cx));
        if !matches!(pending, Pending::Delete(_)) {
            self.name.focus_handle(cx).focus(window);
        }
        self.pending = Some(pending);
        cx.notify();
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if !self.changeable() || self.loading || self.is_busy() {
            return;
        }
        let Some(pending) = self.pending.clone() else {
            return;
        };
        let name = self.name.read(cx).text().to_string();
        let prepared = match pending {
            Pending::NewFolder => child_path(&self.directory, &name)
                .map(|path| (SdChange::MakeDirectory { path }, "Creating folder…")),
            Pending::Rename(old) => child_path(&self.directory, &name).map(|to| {
                let from = join(&self.directory, &old);
                (SdChange::Rename { from, to }, "Renaming…")
            }),
            Pending::Delete(entry) => Ok((
                SdChange::Remove {
                    path: join(&self.directory, &entry.name),
                },
                "Deleting…",
            )),
        };
        match prepared {
            Ok((change, message)) => {
                self.pending = None;
                self.busy = Some(Busy::Change);
                self.message = message.into();
                self.connection.send(Request::ChangeSd(change));
            }
            Err(error) => self.message = error,
        }
        cx.notify();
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
            .rounded(px(theme::INNER_RADIUS))
            .hover(|style| style.bg(theme::panel_hover()))
            .child(
                div()
                    .flex_none()
                    .w(px(TYPE_WIDTH))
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
                    .flex_none()
                    .w(px(SIZE_WIDTH))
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
        let action = if available {
            action.on_click(cx.listener(move |view, _, _, cx| {
                if item.directory {
                    view.open(&item.name, cx);
                } else {
                    view.download(item.clone(), cx);
                }
            }))
        } else {
            dimmed(action)
        };
        let mut actions = div()
            .flex_none()
            .w(px(self.action_width()))
            .flex()
            .items_center()
            .gap_2()
            .child(action);
        if self.changeable() {
            let renamed = entry.name.clone();
            let removed = entry.clone();
            let rename = button(("sd-rename", index), "Rename");
            let delete = destructive(button(("sd-delete", index), "Delete"));
            actions = actions
                .child(if available {
                    rename.on_click(cx.listener(move |view, _, window, cx| {
                        view.begin(Pending::Rename(renamed.clone()), window, cx)
                    }))
                } else {
                    dimmed(rename)
                })
                .child(if available {
                    delete.on_click(cx.listener(move |view, _, window, cx| {
                        view.begin(Pending::Delete(removed.clone()), window, cx)
                    }))
                } else {
                    dimmed(delete)
                });
        }
        row.child(actions)
    }

    fn render_changes(&self, available: bool, cx: &mut Context<Self>) -> gpui::Div {
        let upload = button("sd-upload", "Upload");
        let new_folder = button("sd-new-folder", "New folder");
        let bar = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_3()
            .child(if available {
                upload.on_click(cx.listener(|view, _, _, cx| view.upload(cx)))
            } else {
                dimmed(upload)
            })
            .child(if available {
                new_folder.on_click(
                    cx.listener(|view, _, window, cx| view.begin(Pending::NewFolder, window, cx)),
                )
            } else {
                dimmed(new_folder)
            });
        let cancel =
            button("sd-change-cancel", "Cancel").on_click(cx.listener(|view, _, _, cx| {
                view.pending = None;
                cx.notify();
            }));
        match &self.pending {
            None => bar,
            Some(Pending::Delete(entry)) => bar
                .child(div().child(if entry.directory {
                    format!("Delete the folder {}? It must be empty.", entry.name)
                } else {
                    format!("Delete {}? This cannot be undone.", entry.name)
                }))
                .child(
                    destructive(button("sd-confirm-delete", "Delete"))
                        .on_click(cx.listener(|view, _, _, cx| view.confirm(cx))),
                )
                .child(cancel),
            Some(pending) => bar
                .child(self.name.clone())
                .child(
                    primary_button(
                        "sd-confirm-name",
                        if matches!(pending, Pending::NewFolder) {
                            "Create"
                        } else {
                            "Rename"
                        },
                    )
                    .on_click(cx.listener(|view, _, _, cx| view.confirm(cx))),
                )
                .child(cancel),
        }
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
                    "Once a console connects, you can browse its files and download them. On the SD card you can also upload files, create folders, and rename or delete entries.".into(),
                )
            } else if self.loading {
                (
                    "Reading folder",
                    "The folder contents will appear here.".into(),
                )
            } else if self.listed {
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
                        .text_size(px(theme::body_size() + 2.))
                        .text_color(theme::text())
                        .child(heading),
                )
                .child(
                    div()
                        .text_size(px(theme::small_size()))
                        .text_color(theme::muted())
                        .child(detail),
                )
                .when(self.connected && !self.loading && !self.listed, |empty| {
                    empty.child(
                        primary_button("sd-browse-default", "Browse SD card").on_click(
                            cx.listener(|view, _, _, cx| {
                                view.path
                                    .update(cx, |field, cx| field.set_text(SD_ROOT, cx));
                                view.list(0, cx);
                            }),
                        ),
                    )
                })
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
                        .text_size(px(theme::small_size()))
                        .text_color(theme::muted())
                        .child(div().flex_none().w(px(TYPE_WIDTH)).child("Type"))
                        .child(div().flex_1().child("Name"))
                        .child(div().flex_none().w(px(SIZE_WIDTH)).child("Size"))
                        .child(div().flex_none().w(px(self.action_width())).child("Action")),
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
                    .text_size(px(theme::small_size()))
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
                    .when_some(
                        match self.busy {
                            Some(Busy::Download(_)) => Some("Cancel download"),
                            Some(Busy::Upload(_)) => Some("Cancel upload"),
                            _ => None,
                        },
                        |row, label| {
                            row.child(
                                button("sd-cancel", label)
                                    .on_click(cx.listener(|view, _, _, _| view.cancel())),
                            )
                        },
                    ),
            )
            .when(self.changeable(), |view| {
                view.child(self.render_changes(available, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .card()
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
                    .text_size(px(theme::small_size()))
                    .text_color(theme::muted())
                    .child(if self.changeable() {
                        "Changes on the SD card cannot be undone. Downloads are saved on your computer."
                    } else {
                        "Files here are read-only. Downloads are saved on your computer."
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_sd_card_is_writable() {
        assert!(writable("/vol/external01"));
        assert!(writable("/vol/external01/apps"));
        for directory in [
            "/vol/storage_mlc01",
            "/vol/system/logs",
            "/vol/external010",
            "",
        ] {
            assert!(!writable(directory), "{directory}");
        }
    }

    #[test]
    fn child_paths_join_and_trim() {
        assert_eq!(
            child_path(SD_ROOT, " new folder ").as_deref(),
            Ok("/vol/external01/new folder")
        );
        assert_eq!(
            child_path("/vol/external01/apps", "a.rpx").as_deref(),
            Ok("/vol/external01/apps/a.rpx")
        );
    }

    #[test]
    fn child_names_the_console_would_refuse_are_rejected() {
        for name in ["", "  ", ".", "..", "a/b", "a\\b", "café", "tab\there"] {
            assert!(child_path(SD_ROOT, name).is_err(), "{name:?}");
        }
        let longest = "x".repeat(MAX_SD_PATH - SD_ROOT.len() - 1);
        assert!(child_path(SD_ROOT, &longest).is_ok());
        assert!(child_path(SD_ROOT, &format!("{longest}x")).is_err());
    }
}
