//! Launch a title with bounded log capture and wait for a matching program line.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures::StreamExt;
use futures::channel::{mpsc, oneshot};
use gpui::{
    Context, Entity, EventEmitter, FontWeight, PathPromptOptions, ScrollHandle, Task, Window, div,
    prelude::*, px,
};
use serde::{Deserialize, Serialize};

use crate::scrollbar::{Scrollbar, Scrolled};
use crate::settings;
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme;
use crate::widgets::{button, labelled, primary_button};

const MAX_TIMEOUT_SECONDS: f64 = 24. * 60. * 60.;
const PROGRESS_TEXT_LIMIT: usize = 180;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct LaunchPreferences {
    pub program: String,
    pub until: String,
    pub timeout: String,
    pub settle: String,
    pub wiiload: String,
    pub output_root: PathBuf,
}

impl Default for LaunchPreferences {
    fn default() -> Self {
        Self {
            program: String::new(),
            until: "SUCCESS".to_string(),
            timeout: "60".to_string(),
            settle: "3".to_string(),
            wiiload: "builtin".to_string(),
            output_root: settings::data_directory().join("runs"),
        }
    }
}

#[derive(Clone)]
pub enum LaunchEvent {
    RequestStart,
    AgentUpdateFinished { build_id: String, success: bool },
    RequestUpload,
    CancelPreparation,
    PreferencesChanged(LaunchPreferences),
    Finished { directory: Option<PathBuf> },
    OpenResults(PathBuf),
}

impl EventEmitter<LaunchEvent> for LaunchView {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Preparing,
    Running(runner::Stage),
}

#[derive(Clone)]
struct PreparedLaunch {
    upload_only: bool,
    program: PathBuf,
    until: String,
    timeout: Duration,
    settle: Duration,
    output: PathBuf,
    wiiload: PathBuf,
}

enum LaunchResult {
    Run(runner::RunResult),
    Upload(runner::LaunchReceipt),
}

struct RunSummary {
    directory: Option<PathBuf>,
    outcome: String,
    elapsed_ms: u64,
    matched_line: Option<String>,
    error: Option<String>,
}

#[derive(Clone, Copy)]
enum PickerTarget {
    Program,
    OutputRoot,
}

pub struct LaunchView {
    agent_update: Option<String>,
    preferences: LaunchPreferences,
    options_open: bool,
    program: Entity<TextField>,
    until: Entity<TextField>,
    timeout: Entity<TextField>,
    settle: Entity<TextField>,
    wiiload: Entity<TextField>,
    output_root: Entity<TextField>,
    phase: Option<Phase>,
    pending: Option<PreparedLaunch>,
    validation_error: Option<String>,
    status: Option<String>,
    latest_match: Option<String>,
    started_at: Option<Instant>,
    run_generation: u64,
    control: Option<runner::RunControl>,
    shutdown_waiter: Option<oneshot::Receiver<()>>,
    summary: Option<RunSummary>,
    form_scroll: ScrollHandle,
    form_scrollbar: Scrollbar,
    status_scroll: ScrollHandle,
    status_scrollbar: Scrollbar,
}

fn parse_seconds(field: &str, name: &str, minimum: f64, maximum: f64) -> Result<Duration, String> {
    let seconds = field
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("{name} must be a number of seconds"))?;
    if !seconds.is_finite() || seconds < minimum || seconds > maximum {
        return Err(format!(
            "{name} must be between {minimum} and {maximum} seconds"
        ));
    }

    Ok(Duration::from_secs_f64(seconds))
}

fn unique_output(root: &Path) -> Result<PathBuf, String> {
    if root.as_os_str().is_empty() {
        return Err("Choose the folder for new run results".to_string());
    }

    let root = if root.is_absolute() {
        root.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| {
                format!("Cannot find the current folder to place run results in: {error}")
            })?
            .join(root)
    };

    if root.exists() && !root.is_dir() {
        return Err("The run results location is not a folder".to_string());
    }

    let mut ancestor = root.as_path();
    while !ancestor.exists() {
        ancestor = ancestor
            .parent()
            .ok_or_else(|| "No part of the run results folder path exists".to_string())?;
    }

    if !ancestor.is_dir() {
        return Err("Part of the run results folder path is a file, not a folder".to_string());
    }

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let output = root.join(format!("run-{nanos}-{}", std::process::id()));
    if output.exists() {
        return Err("A run folder with this timestamp already exists. Try again.".to_string());
    }

    Ok(output)
}

fn validate_preferences(preferences: &LaunchPreferences) -> Result<PreparedLaunch, String> {
    validate_launch(preferences, false)
}

fn validate_launch(
    preferences: &LaunchPreferences,
    upload_only: bool,
) -> Result<PreparedLaunch, String> {
    let program_text = preferences.program.trim();
    if program_text.is_empty() {
        return Err("Choose a .rpx or .wuhb program".to_string());
    }
    let program = PathBuf::from(program_text)
        .canonicalize()
        .map_err(|error| format!("Program could not be opened: {error}"))?;
    if !program.is_file()
        || !matches!(
            program.extension().and_then(|extension| extension.to_str()),
            Some(extension) if extension.eq_ignore_ascii_case("rpx") || extension.eq_ignore_ascii_case("wuhb")
        )
    {
        return Err("Program must be a regular .rpx or .wuhb file".to_string());
    }

    let until = preferences.until.trim();
    if until.is_empty() && !upload_only {
        return Err("Enter the program log text to wait for".to_string());
    }

    let timeout = parse_seconds(
        &preferences.timeout,
        "Timeout",
        1.,
        if upload_only {
            600.
        } else {
            MAX_TIMEOUT_SECONDS
        },
    )?;
    let settle = if upload_only {
        Duration::ZERO
    } else {
        parse_seconds(
            &preferences.settle,
            "Settle time",
            0.,
            timeout.as_secs_f64(),
        )?
    };
    if settle >= timeout {
        return Err("Capture after match must be shorter than the timeout".to_string());
    }

    let output = if upload_only {
        PathBuf::new()
    } else {
        unique_output(&preferences.output_root)?
    };
    let wiiload = if preferences.wiiload.trim().is_empty() {
        PathBuf::from("builtin")
    } else {
        PathBuf::from(preferences.wiiload.trim())
    };

    Ok(PreparedLaunch {
        upload_only,
        program,
        until: until.to_string(),
        timeout,
        settle,
        output,
        wiiload,
    })
}

fn bounded_text(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let mut output = chars.by_ref().take(limit).collect::<String>();
    if chars.next().is_some() {
        output.push('…');
    }
    output
}

fn stage_text(stage: runner::Stage) -> &'static str {
    match stage {
        runner::Stage::Resolving => "Resolving console",
        runner::Stage::Connecting => "Connecting to agent",
        runner::Stage::Capturing => "Starting log capture",
        runner::Stage::Uploading => "Uploading program",
        runner::Stage::Waiting => "Waiting for program output",
    }
}

fn outcome_text(outcome: runner::Outcome) -> &'static str {
    match outcome {
        runner::Outcome::Matched => "Marker matched",
        runner::Outcome::Crashed => "Program crashed",
        runner::Outcome::Timeout => "Timed out",
        runner::Outcome::UploadFailed => "Upload failed",
        runner::Outcome::ConnectionLost => "Connection lost",
        runner::Outcome::Failed => "Run failed",
        runner::Outcome::Cancelled => "Capture cancelled",
    }
}

fn elapsed_text(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds < 60 {
        format!("{seconds}s")
    } else {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    }
}

impl LaunchView {
    pub fn new(mut preferences: LaunchPreferences, cx: &mut Context<Self>) -> Self {
        if preferences.wiiload == "wiiload" {
            preferences.wiiload = "builtin".into();
        }

        let program = cx.new(|cx| {
            TextField::new(
                &preferences.program,
                "Program .rpx or .wuhb",
                420.,
                true,
                cx,
            )
            .stretched()
            .sunken()
        });

        let until = cx.new(|cx| {
            TextField::new(&preferences.until, "Log text", 260., false, cx)
                .stretched()
                .sunken()
        });

        let timeout =
            cx.new(|cx| TextField::new(&preferences.timeout, "60", 100., true, cx).sunken());
        let settle = cx.new(|cx| TextField::new(&preferences.settle, "3", 100., true, cx).sunken());
        let wiiload = cx.new(|cx| {
            TextField::new(&preferences.wiiload, "builtin", 280., true, cx)
                .stretched()
                .sunken()
        });

        let output_root = cx.new(|cx| {
            TextField::new(
                &preferences.output_root.to_string_lossy(),
                "Run results folder",
                360.,
                true,
                cx,
            )
            .stretched()
            .sunken()
        });

        for field in [&program, &until, &timeout, &settle, &wiiload, &output_root] {
            cx.subscribe(field, |view, _, event: &TextFieldEvent, cx| {
                if matches!(event, TextFieldEvent::Changed) && view.phase.is_none() {
                    view.sync_preferences(cx);
                }
            })
            .detach();
        }

        let form_scroll = ScrollHandle::new();
        let status_scroll = ScrollHandle::new();

        Self {
            agent_update: None,
            preferences,
            options_open: false,
            program,
            until,
            timeout,
            settle,
            wiiload,
            output_root,
            phase: None,
            pending: None,
            validation_error: None,
            status: None,
            latest_match: None,
            started_at: None,
            run_generation: 0,
            control: None,
            shutdown_waiter: None,
            summary: None,
            form_scrollbar: Scrollbar::new(Scrolled::Area(form_scroll.clone())),
            form_scroll,
            status_scrollbar: Scrollbar::new(Scrolled::Area(status_scroll.clone())),
            status_scroll,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.phase.is_some()
    }

    /// The stage of the program run in progress; None while it is preparing or idle
    pub fn stage(&self) -> Option<runner::Stage> {
        match self.phase {
            Some(Phase::Running(stage)) => Some(stage),
            _ => None,
        }
    }

    /// The last run saw its success marker
    pub fn matched(&self) -> bool {
        self.summary
            .as_ref()
            .is_some_and(|summary| summary.matched_line.is_some())
    }

    pub fn set_output_root(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let display = path.to_string_lossy().into_owned();
        self.output_root
            .update(cx, |field, cx| field.set_text(&display, cx));
        self.sync_preferences(cx);
        cx.notify();
    }

    fn read_preferences(&self, cx: &Context<Self>) -> LaunchPreferences {
        LaunchPreferences {
            program: self.program.read(cx).text().trim().to_string(),
            until: self.until.read(cx).text().to_string(),
            timeout: self.timeout.read(cx).text().to_string(),
            settle: self.settle.read(cx).text().to_string(),
            wiiload: self.wiiload.read(cx).text().trim().to_string(),
            output_root: PathBuf::from(self.output_root.read(cx).text().trim()),
        }
    }

    fn sync_preferences(&mut self, cx: &mut Context<Self>) {
        let preferences = self.read_preferences(cx);
        if preferences != self.preferences {
            self.preferences = preferences.clone();
            cx.emit(LaunchEvent::PreferencesChanged(preferences));
        }
    }

    /// Validates and freezes the form before the parent pauses the console session.
    pub fn prepare(&mut self, upload_only: bool, cx: &mut Context<Self>) {
        if self.phase.is_some() {
            return;
        }

        self.agent_update = None;
        self.sync_preferences(cx);
        self.summary = None;
        self.status = None;
        let prepared = if upload_only {
            validate_launch(&self.preferences, true)
        } else {
            validate_preferences(&self.preferences)
        };

        match prepared {
            Ok(prepared) => {
                self.pending = Some(prepared);
                self.phase = Some(Phase::Preparing);
                self.validation_error = None;
                self.status =
                    Some("Waiting for the toolkit to close its console connection".to_string());
                self.latest_match = None;
                self.summary = None;
            }
            Err(error) => {
                self.options_open = true;
                self.validation_error = Some(error);
                self.status = None;
            }
        }

        cx.notify();
    }

    pub fn prepare_agent_update(
        &mut self,
        package: &crate::agent_update::Package,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy() {
            return;
        }

        let installer = match package.snapshot() {
            Ok(installer) => installer,
            Err(error) => {
                self.validation_error = Some(error);
                cx.notify();
                return;
            }
        };

        let preferences = LaunchPreferences {
            program: installer.to_string_lossy().into_owned(),
            until: package.marker(),
            timeout: "120".into(),
            settle: "3".into(),
            wiiload: "builtin".into(),
            output_root: settings::data_directory().join("agent-updates"),
        };

        self.prepare_bundled(
            preferences,
            "Preparing agent installer",
            Some(package.build_id.clone()),
            cx,
        );
    }

    pub fn prepare_wii_mode(&mut self, launcher: &Path, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }

        let preferences = LaunchPreferences {
            program: launcher.to_string_lossy().into_owned(),
            until: crate::wii_mode::MARKER.into(),
            timeout: "30".into(),
            settle: "3".into(),
            wiiload: "builtin".into(),
            output_root: settings::data_directory().join("wii-mode"),
        };

        self.prepare_bundled(preferences, "Preparing the Wii Mode launcher", None, cx);
    }

    fn prepare_bundled(
        &mut self,
        preferences: LaunchPreferences,
        status: &str,
        agent_update: Option<String>,
        cx: &mut Context<Self>,
    ) {
        match validate_preferences(&preferences) {
            Ok(prepared) => {
                self.pending = Some(prepared);
                self.agent_update = agent_update;
                self.phase = Some(Phase::Preparing);
                self.validation_error = None;
                self.summary = None;
                self.latest_match = None;
                self.status = Some(status.into());
            }
            Err(error) => self.validation_error = Some(error),
        }

        cx.notify();
    }

    /// Called when the parent cannot pause the console session in time.
    pub fn preparation_failed(&mut self, message: String, cx: &mut Context<Self>) {
        if self.phase == Some(Phase::Preparing) {
            self.phase = None;
            self.pending = None;
        }

        self.summary = None;
        self.status = Some(message);
        cx.notify();
    }

    /// Starts the runner after the parent has disconnected the competing live session.
    pub fn execute(&mut self, console: String, elf: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.phase != Some(Phase::Preparing) {
            return;
        }

        let Some(prepared) = self.pending.take() else {
            self.preparation_failed("The run could not start. Try again.".to_string(), cx);
            return;
        };

        let (progress_sender, mut progress_receiver) = mpsc::unbounded();
        let control = runner::RunControl::new(Arc::new(move |progress| {
            let _ = progress_sender.unbounded_send(progress);
        }));

        let run_control = control.clone();
        let (result_sender, result_receiver) = oneshot::channel();
        let (shutdown_sender, shutdown_receiver) = oneshot::channel();

        self.shutdown_waiter = Some(shutdown_receiver);
        self.control = Some(control);
        self.phase = Some(Phase::Running(runner::Stage::Resolving));
        self.started_at = Some(Instant::now());
        self.run_generation = self.run_generation.wrapping_add(1);
        let generation = self.run_generation;

        self.status = Some(
            if prepared.upload_only {
                "Starting upload"
            } else {
                "Starting the run"
            }
            .to_string(),
        );
        self.latest_match = None;
        self.validation_error = None;
        self.summary = None;

        let upload_only = prepared.upload_only;
        let options = runner::RunOptions {
            program: prepared.program,
            until: prepared.until,
            timeout: prepared.timeout,
            settle: prepared.settle,
            out: prepared.output,
            wiiload: prepared.wiiload,
            elf,
            ports: logs::Ports::default(),
        };

        let spawn_result = std::thread::Builder::new()
            .name("wiiu-launch-runner".to_string())
            .spawn(move || {
                let result = if upload_only {
                    runner::launch(&console, &options.program, options.timeout, run_control)
                        .map(LaunchResult::Upload)
                } else {
                    runner::execute(&console, options, run_control).map(LaunchResult::Run)
                };

                let _ = shutdown_sender.send(());
                let _ = result_sender.send(result);
            });

        if let Err(error) = spawn_result {
            self.finish(Err(format!("Could not start the run: {error}")), cx);
            return;
        }

        cx.spawn(async move |this, cx| {
            while let Some(progress) = progress_receiver.next().await {
                if this
                    .update(cx, |view, cx| {
                        if view.run_generation == generation {
                            view.update_progress(progress, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            let result = result_receiver
                .await
                .unwrap_or_else(|_| Err("The run ended without a result".to_string()));
            let _ = this.update(cx, |view, cx| {
                if view.run_generation == generation {
                    view.finish(result, cx);
                }
            });
        })
        .detach();

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;

                let keep_running = this
                    .update(cx, |view, cx| {
                        if view.run_generation == generation && view.started_at.is_some() {
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep_running {
                    break;
                }
            }
        })
        .detach();

        cx.notify();
    }

    fn update_progress(&mut self, progress: runner::Progress, cx: &mut Context<Self>) {
        if !matches!(self.phase, Some(Phase::Running(_))) {
            return;
        }

        self.phase = Some(Phase::Running(progress.stage));

        if let Some(line) = progress.matched_line {
            self.latest_match = Some(bounded_text(&line, PROGRESS_TEXT_LIMIT));
        }

        cx.notify();
    }

    fn finish(&mut self, result: Result<LaunchResult, String>, cx: &mut Context<Self>) {
        let agent_update = self.agent_update.take();
        let install_success = matches!(&result, Ok(LaunchResult::Run(run))
            if run.exit_code == 0 && run.error.is_none()
                && agent_update.as_ref().is_some_and(|id| run.matched_line.as_ref()
                    .is_some_and(|line| line.contains(&format!("RESULT: install success build:{id}")))));

        self.run_generation = self.run_generation.wrapping_add(1);
        self.phase = None;
        self.pending = None;
        self.started_at = None;
        self.control = None;
        self.shutdown_waiter = None;

        match result {
            Ok(LaunchResult::Upload(receipt)) => {
                self.status = Some(
                    "Upload complete. The toolkit cannot tell whether the program started".into(),
                );

                self.summary = Some(RunSummary {
                    directory: None,
                    outcome: format!(
                        "Uploaded {} bytes. The toolkit cannot tell whether the program started",
                        receipt.bytes
                    ),
                    elapsed_ms: receipt.elapsed_ms,
                    matched_line: None,
                    error: None,
                });

                cx.emit(LaunchEvent::Finished { directory: None });
            }
            Ok(LaunchResult::Run(result)) => {
                let directory = result.out.clone();
                let outcome = outcome_text(result.outcome).to_string();

                self.status = Some(format!(
                    "{outcome} after {}",
                    elapsed_text(Duration::from_millis(result.elapsed_ms))
                ));

                self.summary = Some(RunSummary {
                    directory: Some(result.out),
                    outcome,
                    elapsed_ms: result.elapsed_ms,
                    matched_line: result.matched_line,
                    error: result.error,
                });

                cx.emit(LaunchEvent::Finished {
                    directory: Some(directory),
                });
            }
            Err(error) => {
                self.status = Some(format!("Launch ended. {error}"));
                self.summary = None;
                cx.emit(LaunchEvent::Finished { directory: None });
            }
        }

        if let Some(build_id) = agent_update {
            cx.emit(LaunchEvent::AgentUpdateFinished {
                build_id,
                success: install_success,
            });
        }

        cx.notify();
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        match self.phase {
            Some(Phase::Preparing) => {
                self.phase = None;
                self.pending = None;
                self.status = Some("Run preparation cancelled".to_string());
                cx.emit(LaunchEvent::CancelPreparation);
            }
            Some(Phase::Running(_)) => {
                if let Some(control) = &self.control {
                    control.cancel();
                }
                self.status = Some("Stopping the log capture and the upload".to_string());
            }
            None => return,
        }

        cx.notify();
    }

    /// Cancels the host run and waits for its worker to drop capture and uploader resources.
    pub fn shutdown(&mut self, cx: &mut Context<Self>) -> Task<()> {
        self.cancel(cx);

        match self.shutdown_waiter.take() {
            Some(receiver) => cx.background_executor().spawn(async move {
                let _ = receiver.await;
            }),
            None => Task::ready(()),
        }
    }

    fn choose_path(&mut self, target: PickerTarget, cx: &mut Context<Self>) {
        let (files, directories, prompt) = match target {
            PickerTarget::Program => (true, false, "Choose a .rpx or .wuhb program"),
            PickerTarget::OutputRoot => (false, true, "Choose the run results folder"),
        };

        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files,
            directories,
            multiple: false,
            prompt: Some(prompt.into()),
        });

        cx.spawn(async move |this, cx| match receiver.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |view, cx| {
                        let display = path.to_string_lossy().into_owned();

                        match target {
                            PickerTarget::Program => view
                                .program
                                .update(cx, |field, cx| field.set_text(&display, cx)),
                            PickerTarget::OutputRoot => view
                                .output_root
                                .update(cx, |field, cx| field.set_text(&display, cx)),
                        };

                        view.sync_preferences(cx);
                        cx.notify();
                    });
                }
            }
            Ok(Err(error)) => {
                let _ = this.update(cx, |view, cx| {
                    view.validation_error =
                        Some(format!("The file picker could not open: {error}"));
                    cx.notify();
                });
            }
            _ => {}
        })
        .detach();
    }

    fn run_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        primary_button("launch-run", "Run and wait")
            .min_h(px(40.))
            .px_5()
            .on_click(cx.listener(|_, _, _, cx| cx.emit(LaunchEvent::RequestStart)))
    }

    fn form(&self, cx: &mut Context<Self>) -> impl IntoElement {
        if self.phase.is_some() {
            let installing_note = "Installing the agent. Keep the Wii U powered on. Closing this window stops the toolkit from watching, but the installer keeps running.";
            return div()
                .flex()
                .flex_col()
                .gap_3()
                .child(div().text_color(theme::muted()).child(
                    "You can edit these fields again when the run finishes or is cancelled.",
                ))
                .when(self.phase == Some(Phase::Preparing), |panel| {
                    panel.child(
                        button("launch-cancel-prepare", "Cancel")
                            .on_click(cx.listener(|view, _, _, cx| view.cancel(cx))),
                    )
                })
                .when(
                    matches!(self.phase, Some(Phase::Running(_))) && self.agent_update.is_none(),
                    |panel| {
                        panel.child(
                            button("launch-cancel-run", "Cancel")
                                .on_click(cx.listener(|view, _, _, cx| view.cancel(cx))),
                        )
                    },
                )
                .when(self.agent_update.is_some(), |panel| {
                    panel.child(div().text_color(theme::muted()).child(installing_note))
                })
                .into_any_element();
        }

        let intro =
            "Choose a Wii U program, then choose Launch only, or Run and wait to record its log.";
        let marker_note = "Run and wait records the console log until this text appears, and for the capture time after it. Launch only sends the program.";
        let options_label = if self.options_open {
            "Hide run options"
        } else {
            "Run options"
        };

        let limits = format!(
            "Timeout {}s, capture {}s after match",
            self.preferences.timeout, self.preferences.settle
        );
        let uploader_label = "Uploader (\"builtin\", or the path to an uploader program)";

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(22.))
                    .text_color(theme::heading())
                    .child("Launch a program"),
            )
            .child(div().text_color(theme::muted()).child(intro))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_2()
                    .child(
                        labelled("Program (.wuhb or .rpx)", self.program.clone())
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(button("launch-program-browse", "Choose program").on_click(
                        cx.listener(|view, _, _, cx| view.choose_path(PickerTarget::Program, cx)),
                    )),
            )
            .child(labelled(
                "Success marker for Run and wait",
                self.until.clone(),
            ))
            .child(
                div()
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(theme::muted())
                    .child(marker_note),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        button("launch-options", options_label).on_click(cx.listener(
                            |view, _, _, cx| {
                                view.options_open = !view.options_open;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        div()
                            .text_size(px(theme::SMALL_SIZE))
                            .text_color(theme::muted())
                            .child(limits),
                    ),
            )
            .when(self.options_open, |form| {
                form.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .pt_3()
                        .border_t_1()
                        .border_color(theme::border())
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_3()
                                .child(labelled("Timeout (seconds)", self.timeout.clone()))
                                .child(labelled(
                                    "Capture after match (seconds)",
                                    self.settle.clone(),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .items_end()
                                .gap_2()
                                .child(
                                    labelled("Save new run results in", self.output_root.clone())
                                        .flex_1()
                                        .min_w_0(),
                                )
                                .child(button("launch-output-browse", "Choose folder").on_click(
                                    cx.listener(|view, _, _, cx| {
                                        view.choose_path(PickerTarget::OutputRoot, cx)
                                    }),
                                )),
                        )
                        .child(labelled(uploader_label, self.wiiload.clone())),
                )
            })
            .into_any_element()
    }

    fn status_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let running = matches!(self.phase, Some(Phase::Running(_)));
        let preparing = self.phase == Some(Phase::Preparing);
        let stage = match self.phase {
            Some(Phase::Preparing) => "Preparing run",
            Some(Phase::Running(stage)) => stage_text(stage),
            None => "Ready",
        };

        let elapsed = self
            .started_at
            .map(|started| elapsed_text(started.elapsed()))
            .unwrap_or_else(|| "0s".to_string());
        div()
            .flex()
            .flex_col()
            .gap_3()
            .rounded(px(theme::PANEL_RADIUS))
            .bg(theme::panel())
            .p_4()
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::heading())
                    .child(if running || preparing {
                        stage.to_string()
                    } else if let Some(summary) = &self.summary {
                        summary.outcome.clone()
                    } else {
                        "Capture status".to_string()
                    }),
            )
            .when(running, |panel| {
                panel.child(
                    div()
                        .text_color(theme::value())
                        .child(format!("Elapsed {elapsed}")),
                )
            })
            .when(self.summary.is_none(), |panel| {
                panel.when_some(self.status.as_ref(), |panel, status| {
                    panel.child(div().text_color(theme::text()).child(status.clone()))
                })
            })
            .when(running, |panel| {
                panel.when_some(self.latest_match.as_ref(), |panel, line| {
                panel.child(
                    div()
                        .rounded(px(theme::CONTROL_RADIUS))
                        .bg(theme::panel_sunken())
                        .p_2()
                        .text_color(theme::mint())
                        .child(format!("Matched: {line}")),
                )
                })
            })
            .when_some(self.validation_error.as_ref(), |panel, error| {
                panel.child(
                    div()
                        .rounded(px(theme::CONTROL_RADIUS))
                        .bg(theme::panel_sunken())
                        .p_2()
                        .text_color(theme::nose())
                        .child(error.clone()),
                )
            })
            .when_some(self.summary.as_ref(), |panel, summary| {
                panel
                    .child(div().text_color(theme::muted()).child(format!(
                        "{} · {}",
                        summary.outcome,
                        elapsed_text(Duration::from_millis(summary.elapsed_ms))
                    )))
                    .when_some(summary.matched_line.as_ref(), |panel, line| {
                        panel.child(
                            div()
                                .text_size(px(theme::SMALL_SIZE))
                                .text_color(theme::mint())
                                .child(bounded_text(line, PROGRESS_TEXT_LIMIT)),
                        )
                    })
                    .when_some(summary.error.as_ref(), |panel, error| {
                        panel.child(div().text_color(theme::nose()).child(error.clone()))
                    })
                    .when_some(summary.directory.as_ref(), |panel, directory| panel.child(
                        div()
                            .flex()
                            .gap_2()
                            .child(button("launch-open-results", "Open results").on_click(
                                cx.listener({
                                    let path = directory.clone();
                                    move |_, _, _, cx| {
                                        cx.emit(LaunchEvent::OpenResults(path.clone()))
                                    }
                                }),
                            ))
                            .child(button("launch-show-folder", "Show folder").on_click(
                                cx.listener({
                                    let path = directory.clone();
                                    move |_, _, _, cx| cx.reveal_path(&path)
                                }),
                            )),
                    ))
            })
            .when(!running && !preparing && self.summary.is_none(), |panel| {
                panel.child(
                    div()
                        .text_size(px(theme::SMALL_SIZE))
                        .text_color(theme::muted())
                        .child(
                            "Run and wait stops recording when the marker has appeared and the capture time has passed, when the program crashes, or when the timeout runs out. Cancel stops the recording and the upload, but the program on the console may keep running.",
                        ),
                )
            })
    }
}

impl Render for LaunchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = f32::from(window.viewport_size().width) <= 1000.;
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .when(compact, |layout| layout.flex_col())
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .gap_3()
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .when(compact && self.phase.is_some(), |panel| {
                                panel.flex_basis(px(112.)).flex_none().h(px(112.))
                            })
                            .min_w_0()
                            .min_h_0()
                            .overflow_hidden()
                            .rounded(px(theme::PANEL_RADIUS))
                            .bg(theme::panel())
                            .child(
                                div()
                                    .id("launch-form-scroll")
                                    .size_full()
                                    .track_scroll(&self.form_scroll)
                                    .overflow_y_scroll()
                                    .p_4()
                                    .child(self.form(cx)),
                            )
                            .child(self.form_scrollbar.element()),
                    )
                    .when(
                        !compact
                            || self.phase.is_some()
                            || self.summary.is_some()
                            || self.validation_error.is_some(),
                        |layout| {
                            layout.child(
                                div()
                                    .relative()
                                    .when(compact, |panel| panel.flex_1().min_w_0())
                                    .when(
                                        compact
                                            && self.phase.is_none()
                                            && self.summary.is_none()
                                            && self.validation_error.is_none(),
                                        |panel| panel.flex_basis(px(112.)).flex_none().h(px(112.)),
                                    )
                                    .when(!compact, |panel| {
                                        panel
                                            .flex_none()
                                            .w(px(280.))
                                            .min_w(px(240.))
                                            .max_w(px(300.))
                                    })
                                    .min_h_0()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .id("launch-status-scroll")
                                            .size_full()
                                            .track_scroll(&self.status_scroll)
                                            .overflow_y_scroll()
                                            .child(self.status_panel(cx)),
                                    )
                                    .child(self.status_scrollbar.element()),
                            )
                        },
                    ),
            )
            .when(self.phase.is_none(), |view| {
                view.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_end()
                        .gap_3()
                        .pt_3()
                        .child(
                            button("launch-upload-only", "Launch only")
                                .min_h(px(40.))
                                .on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(LaunchEvent::RequestUpload)),
                                ),
                        )
                        .child(self.run_button(cx)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        LaunchPreferences, parse_seconds, unique_output, validate_launch, validate_preferences,
    };
    use std::fs;
    use std::path::Path;

    #[test]
    fn durations_reject_nan_bad_values_and_deadlines_beyond_day() {
        assert!(parse_seconds("nan", "Timeout", 1., 86400.).is_err());
        assert!(parse_seconds("0", "Timeout", 1., 86400.).is_err());
        assert!(parse_seconds("86401", "Timeout", 1., 86400.).is_err());
        assert!(parse_seconds("3.5", "Settle", 0., 60.).is_ok());
    }

    #[test]
    fn preparation_requires_a_program_marker_and_valid_duration_order() {
        let temporary = std::env::temp_dir().join(format!(
            "wiiu-launch-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&temporary).unwrap();

        let program = temporary.join("sample.rpx");
        fs::write(&program, b"rpx").unwrap();

        let mut preferences = LaunchPreferences {
            program: program.to_string_lossy().into_owned(),
            output_root: temporary.join("runs"),
            ..LaunchPreferences::default()
        };

        assert!(validate_preferences(&preferences).is_ok());
        preferences.until.clear();
        assert!(validate_preferences(&preferences).is_err());

        let mut upload = preferences.clone();
        upload.output_root = std::path::PathBuf::new();
        upload.settle = "invalid".into();
        assert!(validate_launch(&upload, true).is_ok());
        upload.timeout = "601".into();
        assert!(validate_launch(&upload, true).is_err());

        preferences.until = "READY".to_string();
        preferences.timeout = "2".to_string();
        preferences.settle = "3".to_string();
        assert!(validate_preferences(&preferences).is_err());

        fs::remove_dir_all(temporary).unwrap();
    }

    #[test]
    fn output_names_are_unique_and_existing_files_are_rejected_as_roots() {
        let temporary = std::env::temp_dir().join(format!(
            "wiiu-launch-output-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&temporary).unwrap();

        let first = unique_output(&temporary).unwrap();
        let second = unique_output(&temporary).unwrap();
        assert_ne!(first, second);
        assert!(
            unique_output(Path::new("relative-run-root"))
                .unwrap()
                .is_absolute()
        );

        let file = temporary.join("file");
        fs::write(&file, b"x").unwrap();
        assert!(unique_output(&file).is_err());

        fs::remove_dir_all(temporary).unwrap();
    }
}
