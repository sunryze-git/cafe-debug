//! Browse the bounded result bundles produced by `cafe-debug run`.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use gpui::{
    ClipboardItem, Context, Entity, EventEmitter, FontWeight, PathPromptOptions, ScrollHandle,
    UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};
use serde::Deserialize;

use crate::scrollbar::{Scrollbar, Scrolled};
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme;
use crate::widgets::{Card, Pressed, button, chip, empty_state, tooltip};

const RESULT_LIMIT: u64 = 1024 * 1024;
const ARTIFACT_LIMIT: usize = 512 * 1024;
const BUNDLE_LIMIT: usize = 500;
const ROW_HEIGHT: f32 = 58.;

const ARTIFACTS: [(&str, &str); 6] = [
    ("aroma.log", "System log"),
    ("game.log", "Program log"),
    ("wiiload.stdout.log", "Uploader stdout"),
    ("wiiload.stderr.log", "Uploader stderr"),
    ("crash.txt", "Crash report"),
    ("crash-report.txt", "Readable crash"),
];

#[derive(Clone)]
pub enum RunEvent {
    DirectoryChanged(PathBuf),
    OpenCrash { label: String, text: String },
}

impl EventEmitter<RunEvent> for RunView {}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
struct RunRecord {
    schema_version: u32,
    started_unix_ms: Option<u64>,
    outcome: String,
    program: String,
    console: String,
    until: String,
    elapsed_ms: u64,
    timeout_seconds: f64,
    settle_seconds: f64,
    upload_completed: bool,
    matched_line: Option<String>,
    crash_number: Option<u32>,
    error: Option<String>,
    artifacts: Vec<String>,
}

impl Default for RunRecord {
    fn default() -> Self {
        Self {
            schema_version: 0,
            started_unix_ms: None,
            outcome: "unknown".to_string(),
            program: String::new(),
            console: String::new(),
            until: String::new(),
            elapsed_ms: 0,
            timeout_seconds: 0.,
            settle_seconds: 0.,
            upload_completed: false,
            matched_line: None,
            crash_number: None,
            error: None,
            artifacts: Vec::new(),
        }
    }
}

#[derive(Clone)]
struct RunBundle {
    path: PathBuf,
    record: RunRecord,
}

struct ScanResult {
    bundles: Vec<RunBundle>,
    errors: usize,
    truncated: bool,
    root_error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutcomeFilter {
    All,
    Matched,
    Crashed,
    Timeout,
    Failed,
    Cancelled,
}

impl OutcomeFilter {
    const ALL: [Self; 6] = [
        Self::All,
        Self::Matched,
        Self::Crashed,
        Self::Timeout,
        Self::Failed,
        Self::Cancelled,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Matched => "Matched",
            Self::Crashed => "Crashed",
            Self::Timeout => "Timeout",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }

    fn matches(self, outcome: &str) -> bool {
        match self {
            Self::All => true,
            Self::Matched => outcome == "matched",
            Self::Crashed => outcome == "crashed",
            Self::Timeout => outcome == "timeout",
            Self::Failed => matches!(outcome, "failed" | "upload_failed" | "connection_lost"),
            Self::Cancelled => outcome == "cancelled",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArtifactTab {
    ProgramLog,
    SystemLog,
    CrashReport,
    UploaderOutput,
}

impl ArtifactTab {
    const ALL: [Self; 4] = [
        Self::ProgramLog,
        Self::SystemLog,
        Self::CrashReport,
        Self::UploaderOutput,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::ProgramLog => "Program log",
            Self::SystemLog => "System log",
            Self::CrashReport => "Crash report",
            Self::UploaderOutput => "Uploader output",
        }
    }
}

struct ArtifactText {
    tab: ArtifactTab,
    text: String,
    truncated: bool,
    error: Option<String>,
}

pub struct RunView {
    directory: PathBuf,
    directory_field: Entity<TextField>,
    search_field: Entity<TextField>,
    query: String,
    outcome_filter: OutcomeFilter,
    bundles: Vec<RunBundle>,
    selected: Option<PathBuf>,
    compact_detail: bool,
    location_open: bool,
    filters_open: bool,
    active_artifact: ArtifactTab,
    artifact: Option<ArtifactText>,
    loading_artifact: bool,
    loading: bool,
    errors: usize,
    truncated: bool,
    root_error: Option<String>,
    generation: u64,
    artifact_generation: u64,
    list_scroll: UniformListScrollHandle,
    list_scrollbar: Scrollbar,
    detail_scroll: ScrollHandle,
    detail_scrollbar: Scrollbar,
}

fn format_duration(millis: u64) -> String {
    let seconds = millis / 1000;
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m {:02}s", seconds / 60, seconds % 60),
        _ => format!("{}h {:02}m", seconds / 3600, seconds / 60 % 60),
    }
}

fn outcome_tint(outcome: &str) -> gpui::Rgba {
    match outcome {
        "matched" => theme::mint(),
        "crashed" => theme::nose(),
        "timeout" => theme::value(),
        _ => theme::muted(),
    }
}

fn scan_directory(directory: &Path) -> ScanResult {
    let root = match directory.canonicalize() {
        Ok(root) => root,
        Err(error) => {
            return ScanResult {
                bundles: Vec::new(),
                errors: 0,
                truncated: false,
                root_error: (error.kind() != std::io::ErrorKind::NotFound)
                    .then(|| format!("Cannot open {}: {error}", directory.display())),
            };
        }
    };

    if !root.is_dir() {
        return ScanResult {
            bundles: Vec::new(),
            errors: 0,
            truncated: false,
            root_error: Some(format!("{} is not a folder", directory.display())),
        };
    }

    let mut candidates = Vec::new();

    if root.join("result.json").exists() {
        candidates.push(root.clone());
    } else {
        let entries = match fs::read_dir(&root) {
            Ok(entries) => entries,
            Err(error) => {
                return ScanResult {
                    bundles: Vec::new(),
                    errors: 0,
                    truncated: false,
                    root_error: Some(format!("Cannot read folder: {error}")),
                };
            }
        };

        let mut seen = 0usize;
        let mut truncated = false;

        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => continue,
            };

            if !entry.file_type().is_ok_and(|file_type| file_type.is_dir()) {
                continue;
            }

            if seen == BUNDLE_LIMIT {
                truncated = true;
                break;
            }

            seen += 1;
            let path = entry.path();
            if path.join("result.json").exists() {
                candidates.push(path);
            }
        }

        return load_candidates(&root, candidates, truncated);
    }

    load_candidates(&root, candidates, false)
}

fn load_candidates(root: &Path, candidates: Vec<PathBuf>, truncated: bool) -> ScanResult {
    let mut bundles = Vec::new();
    let mut errors = 0;

    for directory in candidates {
        match read_record(root, &directory) {
            Ok(record) => bundles.push(RunBundle {
                path: directory,
                record,
            }),
            Err(()) => errors += 1,
        }
    }

    bundles.sort_by(|left, right| {
        right
            .record
            .started_unix_ms()
            .cmp(&left.record.started_unix_ms())
            .then_with(|| right.path.cmp(&left.path))
    });

    ScanResult {
        bundles,
        errors,
        truncated,
        root_error: None,
    }
}

impl RunRecord {
    fn started_unix_ms(&self) -> u64 {
        self.started_unix_ms.unwrap_or(0)
    }
}

fn read_record(root: &Path, directory: &Path) -> Result<RunRecord, ()> {
    let bundle = directory.canonicalize().map_err(|_| ())?;
    if !bundle.starts_with(root) {
        return Err(());
    }

    let path = bundle.join("result.json");
    let canonical = path.canonicalize().map_err(|_| ())?;
    if !canonical.starts_with(&bundle) {
        return Err(());
    }

    let metadata = fs::metadata(&canonical).map_err(|_| ())?;
    if !metadata.is_file() || metadata.len() > RESULT_LIMIT {
        return Err(());
    }

    let mut bytes = Vec::new();
    File::open(canonical)
        .map_err(|_| ())?
        .take(RESULT_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    if bytes.len() as u64 > RESULT_LIMIT {
        return Err(());
    }

    parse_record(&bytes)
}

fn parse_record(bytes: &[u8]) -> Result<RunRecord, ()> {
    let record: RunRecord = serde_json::from_slice(bytes).map_err(|_| ())?;
    (record.schema_version == 1).then_some(record).ok_or(())
}

fn artifact_names(tab: ArtifactTab) -> &'static [&'static str] {
    match tab {
        ArtifactTab::ProgramLog => &["game.log"],
        ArtifactTab::SystemLog => &["aroma.log"],
        ArtifactTab::CrashReport => &["crash-report.txt", "crash.txt"],
        ArtifactTab::UploaderOutput => &["wiiload.stdout.log", "wiiload.stderr.log"],
    }
}

fn read_artifact(directory: &Path, tab: ArtifactTab) -> ArtifactText {
    read_artifact_files(directory, tab, artifact_names(tab))
}

fn read_artifact_files(directory: &Path, tab: ArtifactTab, names: &[&str]) -> ArtifactText {
    let Ok(bundle) = directory.canonicalize() else {
        return ArtifactText {
            tab,
            text: String::new(),
            truncated: false,
            error: Some("The selected run folder is unavailable".to_string()),
        };
    };

    let mut contents: Vec<u8> = Vec::new();
    let mut truncated = false;

    for name in names {
        if !ARTIFACTS.iter().any(|(allowed, _)| allowed == name) {
            continue;
        }

        let path = bundle.join(name);
        let Ok(canonical) = path.canonicalize() else {
            continue;
        };

        if !canonical.starts_with(&bundle) {
            continue;
        }

        let Ok(metadata) = fs::metadata(&canonical) else {
            continue;
        };

        if !metadata.is_file() {
            continue;
        }

        let Ok(file) = File::open(canonical) else {
            continue;
        };

        let separator_len = usize::from(!contents.is_empty()) * 2;
        let available = ARTIFACT_LIMIT.saturating_sub(contents.len());
        if available <= separator_len {
            truncated = true;
            break;
        }

        let remaining = available - separator_len;
        let mut bytes = Vec::new();

        if file
            .take(remaining as u64 + 1)
            .read_to_end(&mut bytes)
            .is_err()
        {
            continue;
        }

        if bytes.len() > remaining {
            bytes.truncate(remaining);
            truncated = true;
        }

        if separator_len > 0 {
            contents.extend_from_slice(b"\n\n");
        }

        contents.extend_from_slice(&bytes);

        if tab != ArtifactTab::UploaderOutput {
            break;
        }

        if truncated {
            break;
        }
    }

    let text = String::from_utf8_lossy(&contents).into_owned();
    ArtifactText {
        tab,
        text,
        truncated,
        error: None,
    }
}

fn choose_visible_selection(visible: &[PathBuf], selected: Option<&PathBuf>) -> Option<PathBuf> {
    selected
        .filter(|selected| visible.iter().any(|path| path == *selected))
        .cloned()
        .or_else(|| visible.first().cloned())
}

impl RunView {
    pub fn new(directory: PathBuf, cx: &mut Context<Self>) -> Self {
        let directory_field = cx.new(|cx| {
            TextField::new(
                &directory.to_string_lossy(),
                "Run results folder",
                360.,
                true,
                cx,
            )
            .stretched()
            .sunken()
        });

        let search_field = cx.new(|cx| TextField::new("", "Search runs", 220., false, cx).sunken());
        cx.subscribe(&search_field, |view, field, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Changed) {
                view.query = field.read(cx).text().to_lowercase();
                view.keep_selection_visible(cx);
                cx.notify();
            }
        })
        .detach();

        let list_scroll = UniformListScrollHandle::new();
        let detail_scroll = ScrollHandle::new();

        let mut view = Self {
            directory,
            directory_field,
            search_field,
            query: String::new(),
            outcome_filter: OutcomeFilter::All,
            bundles: Vec::new(),
            selected: None,
            compact_detail: false,
            location_open: false,
            filters_open: false,
            active_artifact: ArtifactTab::ProgramLog,
            artifact: None,
            loading_artifact: false,
            loading: false,
            errors: 0,
            truncated: false,
            root_error: None,
            generation: 0,
            artifact_generation: 0,
            list_scrollbar: Scrollbar::new(Scrolled::List(list_scroll.clone())),
            list_scroll,
            detail_scrollbar: Scrollbar::new(Scrolled::Area(detail_scroll.clone())),
            detail_scroll,
        };

        view.reload(cx);
        view
    }

    pub fn set_directory(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.directory = path.clone();
        let display = path.to_string_lossy().into_owned();
        self.directory_field
            .update(cx, |field, cx| field.set_text(&display, cx));
        cx.emit(RunEvent::DirectoryChanged(path));
        self.reload(cx);
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let directory = self.directory.clone();
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { scan_directory(&directory) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if generation != view.generation {
                    return;
                }
                view.set_scan(result, cx);
            });
        })
        .detach();
    }

    fn set_scan(&mut self, result: ScanResult, cx: &mut Context<Self>) {
        let previous = self.selected.clone();
        self.bundles = result.bundles;
        self.errors = result.errors;
        self.truncated = result.truncated;
        self.root_error = result.root_error;
        self.loading = false;
        let visible = self.visible_paths();
        self.selected = choose_visible_selection(&visible, previous.as_ref());
        self.load_active_artifact(cx);
        cx.notify();
    }

    fn visible_paths(&self) -> Vec<PathBuf> {
        self.visible_indices()
            .into_iter()
            .map(|index| self.bundles[index].path.clone())
            .collect()
    }

    fn keep_selection_visible(&mut self, cx: &mut Context<Self>) {
        let visible = self.visible_paths();
        let selected = choose_visible_selection(&visible, self.selected.as_ref());
        if selected != self.selected {
            self.selected = selected;
            self.load_active_artifact(cx);
        }
    }

    fn visible_indices(&self) -> Vec<usize> {
        self.bundles
            .iter()
            .enumerate()
            .filter_map(|(index, bundle)| {
                let record = &bundle.record;
                let fields = format!(
                    "{} {} {} {} {}",
                    record.program,
                    record.until,
                    record.console,
                    record.error.as_deref().unwrap_or_default(),
                    record.matched_line.as_deref().unwrap_or_default()
                );
                (self.outcome_filter.matches(&record.outcome)
                    && (self.query.is_empty() || fields.to_lowercase().contains(&self.query)))
                .then_some(index)
            })
            .collect()
    }

    fn select(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.selected.as_ref() == Some(&path) {
            self.compact_detail = true;
            cx.notify();
            return;
        }

        self.selected = Some(path);
        self.compact_detail = true;
        self.load_active_artifact(cx);
        cx.notify();
    }

    fn load_active_artifact(&mut self, cx: &mut Context<Self>) {
        self.artifact_generation = self.artifact_generation.wrapping_add(1);
        let generation = self.artifact_generation;
        let Some(directory) = self.selected.clone() else {
            self.artifact = None;
            self.loading_artifact = false;
            return;
        };

        let tab = self.active_artifact;
        self.loading_artifact = true;
        self.artifact = None;
        cx.spawn(async move |this, cx| {
            let artifact = cx
                .background_executor()
                .spawn(async move { read_artifact(&directory, tab) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if generation == view.artifact_generation {
                    view.artifact = Some(artifact);
                    view.loading_artifact = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn set_artifact(&mut self, tab: ArtifactTab, cx: &mut Context<Self>) {
        if self.active_artifact != tab {
            self.active_artifact = tab;
            self.detail_scroll.set_offset(gpui::point(px(0.), px(0.)));
            self.load_active_artifact(cx);
        }
    }

    fn choose_directory(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose the run results folder".into()),
        });

        cx.spawn(async move |this, cx| match receiver.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |view, cx| view.set_directory(path, cx));
                }
            }
            Ok(Err(error)) => {
                let _ = this.update(cx, |view, cx| {
                    view.root_error = Some(format!("The folder picker could not open: {error}"));
                    cx.notify();
                });
            }
            Err(_) => {
                let _ = this.update(cx, |view, cx| {
                    view.root_error = Some("The folder picker closed unexpectedly".to_string());
                    cx.notify();
                });
            }
            _ => {}
        })
        .detach();
    }

    fn open_crash(&mut self, cx: &mut Context<Self>) {
        let Some(directory) = self.selected.clone() else {
            return;
        };

        let label = self
            .bundles
            .iter()
            .find(|bundle| bundle.path == directory)
            .map(|bundle| bundle.record.program.clone())
            .unwrap_or_else(|| directory.display().to_string());
        cx.spawn(async move |this, cx| {
            let artifact = cx
                .background_executor()
                .spawn(async move {
                    read_artifact_files(&directory, ArtifactTab::CrashReport, &["crash.txt"])
                })
                .await;
            let _ = this.update(cx, |_, cx| {
                if !artifact.text.is_empty() {
                    cx.emit(RunEvent::OpenCrash {
                        label,
                        text: artifact.text,
                    });
                }
            });
        })
        .detach();
    }

    fn copy_artifact(&mut self, cx: &mut Context<Self>) {
        let Some(artifact) = &self.artifact else {
            return;
        };

        if artifact.text.is_empty() {
            return;
        }

        cx.write_to_clipboard(ClipboardItem::new_string(artifact.text.clone()));
    }

    fn reveal_bundle(&self, cx: &mut Context<Self>) {
        if let Some(path) = &self.selected
            && let Ok(canonical) = path.canonicalize()
            && canonical.is_dir()
        {
            cx.reveal_path(&canonical);
        }
    }

    fn bundle_row(&self, index: usize, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let bundle = &self.bundles[index];
        let path = bundle.path.clone();
        let selected = self.selected.as_ref() == Some(&path);
        let record = &bundle.record;

        crate::widgets::list_row(("run-row", index), selected)
            .w_full()
            .flex_col()
            .items_start()
            .justify_center()
            .gap(px(3.))
            .h(px(ROW_HEIGHT))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_color(outcome_tint(&record.outcome))
                            .child(record.outcome.replace('_', " ")),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .font_family(theme::data_small_font())
                            .text_size(theme::data_small_size())
                            .text_color(theme::muted())
                            .child(format_duration(record.elapsed_ms)),
                    ),
            )
            .child(
                div()
                    .text_size(px(theme::small_size()))
                    .text_color(theme::text())
                    .overflow_hidden()
                    .child(if record.program.is_empty() {
                        "Unknown program".to_string()
                    } else {
                        Path::new(&record.program)
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or(&record.program)
                            .to_string()
                    }),
            )
            .on_click(cx.listener(move |view, _, _, cx| view.select(path.clone(), cx)))
    }

    fn selected_bundle(&self) -> Option<&RunBundle> {
        self.bundles
            .iter()
            .find(|bundle| self.selected.as_ref() == Some(&bundle.path))
    }

    fn directory_controls(&self, cx: &mut Context<Self>, compact: bool) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .when(compact, |row| row.flex_col())
            .gap_2()
            .child(self.directory_field.clone())
            .child(
                button("run-directory-load", "Load").on_click(cx.listener(|view, _, _, cx| {
                    let path = view.directory_field.read(cx).text().trim().to_string();
                    if !path.is_empty() {
                        view.set_directory(PathBuf::from(path), cx);
                    }
                })),
            )
            .child(
                button("run-directory-choose", "Choose folder")
                    .on_click(cx.listener(|view, _, _, cx| view.choose_directory(cx))),
            )
            .child(
                button("run-directory-refresh", "Refresh")
                    .on_click(cx.listener(|view, _, _, cx| view.reload(cx))),
            )
    }

    fn filters(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_1()
            .child(div().text_color(theme::muted()).child("Outcome"))
            .children(
                OutcomeFilter::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(index, filter)| {
                        chip(
                            ("run-filter", index),
                            filter.label(),
                            filter == self.outcome_filter,
                            theme::heading(),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.outcome_filter = filter;
                            view.keep_selection_visible(cx);
                            cx.notify();
                        }))
                    }),
            )
            .child(div().w(px(10.)))
            .child(self.search_field.clone())
    }

    fn run_list(&self, cx: &mut Context<Self>, compact: bool) -> impl IntoElement {
        let indices = self.visible_indices();
        let empty = indices.is_empty();
        div()
            .relative()
            .flex_1()
            .when(compact, |list| list.min_w_0())
            .when(!compact, |list| list.min_w(px(240.)).max_w(px(300.)))
            .min_h_0()
            .overflow_hidden()
            .card()
            .child(
                uniform_list(
                    "run-bundle-list",
                    indices.len(),
                    cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|visible_index| view.bundle_row(indices[visible_index], cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(self.list_scroll.clone())
                .size_full(),
            )
            .when(empty && !self.loading, |list| {
                list.child(empty_state(if self.bundles.is_empty() {
                    "Saved runs will appear here"
                } else {
                    "No runs match these filters"
                }))
            })
            .child(self.list_scrollbar.element())
    }

    fn detail(&self, cx: &mut Context<Self>, compact: bool) -> impl IntoElement {
        let Some(bundle) = self.selected_bundle() else {
            return div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .card()
                .child(empty_state("Select a saved run to inspect its result"))
                .into_any_element();
        };

        let record = &bundle.record;
        let has_crash = record.outcome == "crashed"
            && record
                .artifacts
                .iter()
                .any(|artifact| artifact == "crash.txt");
        let directory = bundle.path.clone();
        let program = if record.program.is_empty() {
            "Unknown program".to_string()
        } else {
            Path::new(&record.program)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(&record.program)
                .to_string()
        };

        let program_path = record.program.clone();
        let directory_label = middle_truncate(&directory.display().to_string(), 64);
        let directory_tooltip = directory.display().to_string();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .gap_3()
            .card()
            .p_4()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .when(compact, |header| {
                        header.child(button("run-back", "Runs").on_click(cx.listener(
                            |view, _, _, cx| {
                                view.compact_detail = false;
                                cx.notify();
                            },
                        )))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .id("run-program-name")
                                    .text_size(px(theme::TITLE_SIZE))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::title())
                                    .tooltip(tooltip(program_path))
                                    .child(program),
                            )
                            .child(
                                div()
                                    .id("run-bundle-path")
                                    .font_family(theme::data_small_font())
                                    .text_size(theme::data_small_size())
                                    .text_color(theme::muted())
                                    .tooltip(tooltip(directory_tooltip))
                                    .child(directory_label),
                            ),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_color(outcome_tint(&record.outcome))
                            .child(record.outcome.replace('_', " ")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x_5()
                    .gap_y_1()
                    .text_size(px(theme::small_size()))
                    .child(fact("Console", record.console.clone()))
                    .child(fact("Wait for", record.until.clone()))
                    .child(fact("Elapsed", format_duration(record.elapsed_ms)))
                    .child(fact("Timeout", format!("{}s", record.timeout_seconds)))
                    .child(fact("Settle", format!("{}s", record.settle_seconds)))
                    .child(fact(
                        "Upload",
                        if record.upload_completed {
                            "Completed".to_string()
                        } else {
                            "Not completed".to_string()
                        },
                    )),
            )
            .when_some(record.crash_number, |detail, number| {
                detail.child(fact("Crash", format!("#{number}")))
            })
            .when_some(record.matched_line.as_ref(), |detail, line| {
                detail.child(
                    div()
                        .id("run-match-line")
                        .text_color(theme::mint())
                        .text_size(px(theme::small_size()))
                        .tooltip(tooltip(line.clone()))
                        .child(format!("Matched: {}", middle_truncate(line, 100))),
                )
            })
            .when_some(record.error.as_ref(), |detail, error| {
                detail.child(
                    div()
                        .rounded(px(theme::INNER_RADIUS))
                        .bg(theme::panel_sunken())
                        .p_2()
                        .text_color(theme::nose())
                        .child(error.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_x_2()
                    .gap_y_2()
                    .child(
                        crate::widgets::segments().children(
                            ArtifactTab::ALL
                                .into_iter()
                                .enumerate()
                                .map(|(index, tab)| {
                                    let selected = tab == self.active_artifact;
                                    let item = crate::widgets::segment(
                                        ("run-artifact", index),
                                        tab.label(),
                                        selected,
                                    );
                                    if selected {
                                        item
                                    } else {
                                        item.on_click(cx.listener(move |view, _, _, cx| {
                                            view.set_artifact(tab, cx)
                                        }))
                                    }
                                }),
                        ),
                    )
                    .child(
                        button("run-copy-artifact", "Copy")
                            .on_click(cx.listener(|view, _, _, cx| view.copy_artifact(cx))),
                    )
                    .child(
                        button("run-reveal-bundle", "Show folder")
                            .on_click(cx.listener(|view, _, _, cx| view.reveal_bundle(cx))),
                    )
                    .when(has_crash, |bar| {
                        bar.child(
                            button("run-open-crash", "Open crash")
                                .on_click(cx.listener(|view, _, _, cx| view.open_crash(cx))),
                        )
                    }),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .rounded(px(theme::PANEL_RADIUS))
                    .bg(theme::panel_sunken())
                    .child(
                        div()
                            .id("run-artifact-content")
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .track_scroll(&self.detail_scroll)
                            .overflow_y_scroll()
                            .p_3()
                            .font_family(theme::data_font())
                            .text_size(theme::data_size())
                            .text_color(theme::text())
                            .child(if self.loading_artifact {
                                "Loading artifact…".to_string()
                            } else if let Some(artifact) = &self.artifact {
                                if let Some(error) = &artifact.error {
                                    error.clone()
                                } else if artifact.text.is_empty() {
                                    format!("No {} was saved for this run", artifact.tab.label())
                                } else {
                                    let mut text = artifact.text.clone();
                                    if artifact.truncated {
                                        text.push_str("\n\n[Output truncated at 512 KiB]");
                                    }
                                    text
                                }
                            } else {
                                "No artifact selected".to_string()
                            }),
                    )
                    .child(self.detail_scrollbar.element()),
            )
            .into_any_element()
    }
}

fn fact(label: &'static str, value: String) -> impl IntoElement {
    div()
        .flex()
        .gap_2()
        .child(div().text_color(theme::muted()).child(label))
        .child(div().text_color(theme::text()).child(value))
}

fn middle_truncate(text: &str, max_chars: usize) -> String {
    let chars = text.chars().collect::<Vec<_>>();
    if chars.len() <= max_chars || max_chars < 3 {
        return text.to_string();
    }

    let tail_len = max_chars / 2;
    let head_len = max_chars - tail_len - 1;
    let head = chars[..head_len].iter().copied().collect::<String>();
    let tail = chars[chars.len() - tail_len..]
        .iter()
        .copied()
        .collect::<String>();
    format!("{head}…{tail}")
}

impl Render for RunView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = f32::from(window.viewport_size().width) <= 1000.;
        let count = self.visible_indices().len();
        let location_label = if self.location_open {
            "Hide folder"
        } else {
            "Run folder"
        };

        let filter_label = if self.filters_open {
            "Hide filters"
        } else {
            "Filter and search"
        };

        let message = match (self.errors, self.truncated) {
            (errors, true) if errors > 0 => format!(
                "Skipped {errors} run results that could not be read. The scan stopped at {BUNDLE_LIMIT} folders."
            ),
            (errors, false) if errors > 0 => {
                format!("Skipped {errors} run results that could not be read")
            }
            _ => format!("The scan stopped at {BUNDLE_LIMIT} folders"),
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        button("run-location-toggle", location_label)
                            .pressed(self.location_open)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.location_open = !view.location_open;
                                cx.notify();
                            })),
                    )
                    .child(
                        button("run-filter-toggle", filter_label)
                            .pressed(self.filters_open)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.filters_open = !view.filters_open;
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .child(div().text_color(theme::muted()).child(if self.loading {
                        "Scanning…".to_string()
                    } else {
                        format!("{count} runs")
                    })),
            )
            .when(self.location_open, |view| {
                view.child(crate::widgets::reveal(
                    "run-location-panel",
                    self.directory_controls(cx, compact),
                ))
            })
            .when(self.filters_open, |view| {
                view.child(crate::widgets::reveal(
                    "run-filters-panel",
                    self.filters(cx),
                ))
            })
            .when_some(self.root_error.as_ref(), |view, error| {
                view.child(
                    div()
                        .card()
                        .px_3()
                        .py_2()
                        .text_color(theme::nose())
                        .child(error.clone()),
                )
            })
            .when(self.errors > 0 || self.truncated, |view| {
                view.child(
                    div()
                        .text_size(px(theme::small_size()))
                        .text_color(theme::value())
                        .child(message),
                )
            })
            .when(
                count == 0 && !self.loading && self.root_error.is_none(),
                |view| {
                    view.child(div().flex().items_center().gap_3().child(
                        div().flex_1().text_color(theme::muted()).child(
                            if self.bundles.is_empty() {
                                "Choose a run results folder or load one by path"
                            } else {
                                "No runs match these filters"
                            },
                        ),
                    ))
                },
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .gap_3()
                    .when(
                        compact && self.compact_detail && self.selected_bundle().is_some(),
                        |row| {
                            row.child(crate::widgets::reveal_fill(
                                "run-compact-detail",
                                self.detail(cx, true),
                            ))
                        },
                    )
                    .when(
                        compact && !self.compact_detail
                            || compact && self.selected_bundle().is_none(),
                        |row| {
                            row.child(crate::widgets::reveal_fill(
                                "run-compact-list",
                                self.run_list(cx, true),
                            ))
                        },
                    )
                    .when(!compact, |row| {
                        row.child(self.run_list(cx, false))
                            .child(self.detail(cx, false))
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ARTIFACT_LIMIT, ArtifactTab, OutcomeFilter, RunRecord, choose_visible_selection,
        middle_truncate, parse_record, read_artifact, scan_directory,
    };
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn a_missing_results_folder_is_an_empty_library() {
        let missing = std::env::temp_dir().join(format!(
            "wiiu-no-results-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let scan = scan_directory(&missing);
        assert!(scan.bundles.is_empty());
        assert!(scan.root_error.is_none());
        assert_eq!(scan.errors, 0);
    }

    #[test]
    fn parses_schema_one_and_rejects_unknown_schema() {
        let record: RunRecord = serde_json::from_str(
            r#"{"schema_version":1,"outcome":"matched","program":"game.rpx","elapsed_ms":12}"#,
        )
        .unwrap();
        assert_eq!(record.outcome, "matched");
        assert_eq!(record.elapsed_ms, 12);
        assert_eq!(record.console, "");
        assert!(parse_record(br#"{"schema_version":2}"#).is_err());
    }

    #[test]
    fn scans_only_immediate_bundles_and_sorts_newest_first() {
        let temporary = std::env::temp_dir().join(format!(
            "wiiu-run-view-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let old = temporary.join("old");
        let new = temporary.join("new");
        let nested = old.join("nested");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir_all(&new).unwrap();

        fs::write(
            old.join("result.json"),
            r#"{"schema_version":1,"outcome":"matched","started_unix_ms":10}"#,
        )
        .unwrap();
        fs::write(
            new.join("result.json"),
            r#"{"schema_version":1,"outcome":"crashed","started_unix_ms":20}"#,
        )
        .unwrap();
        fs::write(
            nested.join("result.json"),
            r#"{"schema_version":1,"outcome":"timeout","started_unix_ms":30}"#,
        )
        .unwrap();

        let scan = scan_directory(&temporary);
        assert_eq!(scan.bundles.len(), 2);
        assert!(scan.bundles[0].path.ends_with("new"));
        assert!(scan.bundles[1].path.ends_with("old"));

        fs::remove_dir_all(temporary).unwrap();
    }

    #[test]
    fn failed_filter_includes_upload_and_connection_failures() {
        assert!(OutcomeFilter::Failed.matches("failed"));
        assert!(OutcomeFilter::Failed.matches("upload_failed"));
        assert!(OutcomeFilter::Failed.matches("connection_lost"));
        assert!(!OutcomeFilter::Failed.matches("timeout"));
    }

    #[test]
    fn long_paths_keep_the_start_and_filename_visible() {
        let shown = middle_truncate("/home/user/workspace/project/build/run-results", 24);
        assert_eq!(shown.chars().count(), 24);
        assert!(shown.starts_with("/home/user/"));
        assert!(shown.ends_with("run-results"));
    }

    #[test]
    fn selection_moves_to_a_visible_run_or_clears_when_none_match() {
        let hidden = PathBuf::from("panic-reset");
        let first = PathBuf::from("runner-timeout");
        let second = PathBuf::from("runner-matched");
        let visible = vec![first.clone(), second.clone()];

        assert_eq!(
            choose_visible_selection(&visible, Some(&hidden)),
            Some(first.clone())
        );
        assert_eq!(
            choose_visible_selection(&visible, Some(&second)),
            Some(second)
        );
        assert_eq!(choose_visible_selection(&[], Some(&hidden)), None);
    }

    #[test]
    fn uploader_artifacts_reserve_space_for_the_separator_at_the_limit() {
        let temporary = std::env::temp_dir().join(format!(
            "wiiu-run-artifact-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&temporary).unwrap();
        fs::write(
            temporary.join("wiiload.stdout.log"),
            vec![b'a'; ARTIFACT_LIMIT - 1],
        )
        .unwrap();
        fs::write(temporary.join("wiiload.stderr.log"), b"b").unwrap();

        let artifact = read_artifact(&temporary, ArtifactTab::UploaderOutput);
        assert!(artifact.truncated);
        assert_eq!(artifact.text.len(), ARTIFACT_LIMIT - 1);
        fs::remove_dir_all(temporary).unwrap();
    }
}
