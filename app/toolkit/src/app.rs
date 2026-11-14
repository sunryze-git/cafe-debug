//! The window: top bar, tabs, and the views behind them

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::unbounded;
use gpui::{
    Animation, AnimationExt, Context, Div, Entity, FocusHandle, Focusable, FontWeight,
    KeyDownEvent, PathPromptOptions, ScrollHandle, Window, div, prelude::*, px,
};
use history::{Recorder, Stamp, Store};
use logs::{Event, Level, Status};
use protocol::{LedState, LedStatus, MemoryRegion};

use crate::connection::{Connection, Request, State, Update};
use crate::crash_view::CrashView;
use crate::files_view::FilesView;
use crate::hardware_view::HardwareView;
use crate::history_view::{HistoryEvent, HistoryView};
use crate::launch_view::{LaunchEvent, LaunchView};
use crate::log_service::LogService;
use crate::log_view::{LogView, LogViewEvent};
use crate::memory_view::{MemoryEvent, MemoryView};
use crate::run_view::{RunEvent, RunView};
use crate::scrollbar::{Scrollbar, Scrolled};
use crate::settings::{Settings, data_directory};
use crate::text_field::{TextField, TextFieldEvent};
use crate::widgets::{button, destructive, dimmed};
use crate::{sound, system_assets, system_ui, theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Console,
    Log,
    Crash,
    History,
    Memory,
    Runs,
    Launch,
    Files,
    Hardware,
}

const TABS: [(Tab, &str, &str); 9] = [
    (Tab::Console, "Dashboard", "Connection and capture status"),
    (Tab::Log, "Terminal", "System and program logs"),
    (Tab::Crash, "Crash report", "Stack and registers"),
    (Tab::Memory, "Memory", "Bytes and snapshots"),
    (Tab::History, "History", "Sessions and archive"),
    (Tab::Runs, "Run results", "Saved test bundles"),
    (Tab::Launch, "Launch", "Upload and capture"),
    (Tab::Files, "Files", "Storage and downloads"),
    (Tab::Hardware, "Hardware", "Readings and LED preview"),
];

impl Tab {
    fn key(self) -> &'static str {
        match self {
            Self::Console => "console",
            Self::Log => "log",
            Self::Crash => "crash",
            Self::History => "history",
            Self::Memory => "memory",
            Self::Runs => "runs",
            Self::Launch => "launch",
            Self::Files => "files",
            Self::Hardware => "hardware",
        }
    }
    fn from_key(key: &str) -> Self {
        match key {
            "log" => Self::Log,
            "crash" => Self::Crash,
            "history" => Self::History,
            "memory" => Self::Memory,
            "runs" => Self::Runs,
            "launch" => Self::Launch,
            "files" => Self::Files,
            "hardware" => Self::Hardware,
            _ => Self::Console,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Confirmation {
    Reset,
    PowerOff,
    UpdateAgent,
    InstallerFinished,
}

impl Confirmation {
    fn title(self) -> &'static str {
        match self {
            Self::Reset => "Reset the console?",
            Self::PowerOff => "Power off the console?",
            Self::UpdateAgent => "Update the console agent?",
            Self::InstallerFinished => "Has the installer finished on the Wii U?",
        }
    }
    fn button(self) -> &'static str {
        match self {
            Self::Reset => "Reset console",
            Self::PowerOff => "Power off",
            Self::UpdateAgent => "Install agent update",
            Self::InstallerFinished => "The installer has finished",
        }
    }
    fn description(self) -> &'static str {
        match self {
            Self::Reset => {
                "This resets the entire Wii U and interrupts running software. Save your work first."
            }
            Self::PowerOff => {
                "This is a low-level power off, not a graceful shutdown. Save your work and stop storage activity first. The console must be powered on locally afterwards."
            }
            Self::InstallerFinished => {
                "Only continue after checking that the installer has stopped and the Wii U has returned to its menu. This unlocks power controls; it does not confirm that the update succeeded."
            }
            Self::UpdateAgent => {
                "The installer will interrupt running software and replace the Aroma setup module on SD. It verifies a backup and the replacement. Do not power off during installation. A separate reset is needed to activate the update. Aroma's network loader must be available."
            }
        }
    }
}

struct PendingRun {
    console: String,
    elf: Option<PathBuf>,
}

pub struct Toolkit {
    backdrop: Entity<system_ui::Backdrop>,
    focus: FocusHandle,
    connection: Connection,
    receiver: Arc<LogService>,
    recorder: Arc<Recorder>,
    store: Store,
    state: State,
    /// The console's count of fatal errors over its life, from the last report
    lifetime_crashes: Option<u32>,
    tab: Tab,
    menu_open: bool,
    confirmation: Option<Confirmation>,
    agent_update: Result<crate::agent_update::Package, String>,
    pending_agent_build: Option<(String, String)>,
    agent_update_target: Option<String>,
    view_generation: u64,
    overview_scroll: ScrollHandle,
    overview_scrollbar: Scrollbar,
    address: Entity<TextField>,
    elf: Entity<TextField>,
    log: Entity<LogView>,
    crash: Entity<CrashView>,
    history: Entity<HistoryView>,
    memory: Entity<MemoryView>,
    runs: Entity<RunView>,
    launch: Entity<LaunchView>,
    files: Entity<FilesView>,
    hardware: Entity<HardwareView>,
    pending_run: Option<PendingRun>,
    closing: bool,
    settings: Settings,
    notice: Option<String>,
    connection_error: Option<String>,
    agent: Option<(String, u16)>,
    regions: Option<Result<Vec<MemoryRegion>, String>>,
    led: Option<Result<LedStatus, String>>,
    crash_number: u32,
    log_status: Status,
    line_count: u64,
    warning_count: u64,
}

/// The events of one wake-up, with neighbouring lines in one batch
fn merge_lines(events: Vec<Event>) -> Vec<Event> {
    let mut merged: Vec<Event> = Vec::new();
    for event in events {
        match (event, merged.last_mut()) {
            (Event::Lines(lines), Some(Event::Lines(previous))) => previous.extend(lines),
            (event, _) => merged.push(event),
        }
    }
    merged
}

fn current_events(events: Vec<(u64, Event)>, generation: u64) -> Vec<Event> {
    merge_lines(
        events
            .into_iter()
            .filter_map(|(id, event)| (id == generation).then_some(event))
            .collect(),
    )
}

impl Toolkit {
    fn save_settings(&mut self) {
        if let Err(error) = self.settings.save() {
            self.notice = Some(format!("Preferences could not be saved. {error}"));
        }
    }

    fn select_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.view_generation = self.view_generation.wrapping_add(1);
        self.tab = tab;
        self.menu_open = false;
        sound::play(sound::Cue::Confirm);
        self.settings.tab = tab.key().into();
        self.save_settings();
        if tab == Tab::History {
            self.history.update(cx, |view, cx| view.reload(cx));
        }
        if tab == Tab::Runs {
            self.runs.update(cx, |view, cx| view.reload(cx));
        }
        cx.notify();
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        if self.closing || self.launch.read(cx).is_busy() {
            self.notice = Some("Finish or cancel the active run before connecting".into());
            cx.notify();
            return;
        }
        let console = self.address.read(cx).text().trim().to_string();
        if console.is_empty() {
            self.notice = Some("Enter a console address".into());
            cx.notify();
            return;
        }
        self.files
            .update(cx, |view, cx| view.set_connected(false, cx));
        self.hardware
            .update(cx, |view, cx| view.set_connected(false, cx));
        self.view_generation = self.view_generation.wrapping_add(1);
        self.receiver.stop();
        self.recorder.finish();
        self.recorder = Arc::new(Recorder::new(self.store.root().to_path_buf(), &console));
        let resume_paused = self.settings.console == console && self.state == State::Paused;
        self.settings.console = console.clone();
        self.settings.auto_connect = true;
        self.agent = None;
        self.regions = None;
        self.led = None;
        self.lifetime_crashes = None;
        self.crash_number = 0;
        self.line_count = 0;
        self.warning_count = 0;
        self.connection_error = None;
        self.state = State::Connecting;
        self.memory.update(cx, |view, cx| {
            view.clear(cx);
            view.set_connected(false, cx);
        });
        self.crash.update(cx, |view, cx| view.clear(cx));
        self.log.update(cx, |view, cx| view.clear(cx));
        self.history
            .update(cx, |view, cx| view.set_console(console.clone(), cx));
        self.receiver.start(&console, self.recorder.clone());
        self.connection.send(if resume_paused {
            Request::Reconnect
        } else {
            Request::SetAddress(console)
        });
        self.save_settings();
        cx.notify();
    }

    fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.hardware
            .update(cx, |view, cx| view.set_connected(false, cx));
        self.files
            .update(cx, |view, cx| view.set_connected(false, cx));
        self.connection.send(Request::Disconnect);
        self.view_generation = self.view_generation.wrapping_add(1);
        self.receiver.stop();
        self.recorder.finish();
        self.settings.auto_connect = false;
        self.state = State::Paused;
        self.log_status = Status::Receiving { connected: false };
        self.memory
            .update(cx, |view, cx| view.set_connected(false, cx));
        self.history
            .update(cx, |view, cx| view.set_connected(false, cx));
        self.log.update(cx, |view, cx| {
            view.set_status(Status::Receiving { connected: false }, cx)
        });
        self.save_settings();
        cx.notify();
    }

    fn start_run(&mut self, upload_only: bool, cx: &mut Context<Self>) {
        self.start_operation(upload_only, None, cx);
    }

    fn start_operation(
        &mut self,
        upload_only: bool,
        package: Option<crate::agent_update::Package>,
        cx: &mut Context<Self>,
    ) {
        if self.installation_uncertain()
            || (package.is_some() && self.settings.agent_installation.is_some())
        {
            self.notice = Some("Check that the previous agent installer has finished on the console before starting another operation.".into());
            cx.notify();
            return;
        }
        if self.files.read(cx).is_busy() {
            self.launch.update(cx, |view, cx| {
                view.preparation_failed(
                    "Finish or cancel the download before launching a program".into(),
                    cx,
                )
            });
            cx.notify();
            return;
        }
        if self.closing || self.launch.read(cx).is_busy() {
            return;
        }
        let console = if package.is_some() {
            self.settings.console.clone()
        } else {
            self.address.read(cx).text().trim().to_string()
        };
        if self.settings.agent_installation.as_ref() == Some(&console) {
            self.notice = Some("Check that the agent installer has finished on this console before launching another program.".into());
            cx.notify();
            return;
        }
        if console.is_empty() {
            self.launch.update(cx, |view, cx| {
                view.preparation_failed("Enter a console address".into(), cx)
            });
            return;
        }
        self.launch.update(cx, |view, cx| {
            if let Some(package) = &package {
                view.prepare_agent_update(package, cx);
            } else {
                view.prepare(upload_only, cx);
            }
        });
        if !self.launch.read(cx).is_busy() {
            return;
        }
        if package.is_some() {
            self.agent_update_target = Some(console.clone());
            self.settings.agent_installation = Some(console.clone());
            if let Err(error) = self.settings.save() {
                self.settings.agent_installation = None;
                self.agent_update_target = None;
                self.launch.update(cx, |view, cx| {
                    view.preparation_failed(
                        "Agent update did not start because its recovery state could not be saved."
                            .into(),
                        cx,
                    )
                });
                self.notice = Some(format!("Cannot save agent update recovery state: {error}"));
                cx.notify();
                return;
            }
        }
        let elf = self.elf.read(cx).text().trim();
        self.pending_run = Some(PendingRun {
            console,
            elf: (package.is_none() && !elf.is_empty()).then(|| PathBuf::from(elf)),
        });
        self.notice = None;
        self.disconnect(cx);
        let generation = self.connection.generation();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(8)).await;
            let _ = this.update(cx, |toolkit, cx| {
                if toolkit.connection.generation() == generation && toolkit.pending_run.take().is_some() {
                    toolkit.launch.update(cx, |view, cx| view.preparation_failed("The desktop connection did not close in time. Try again when the agent responds.".into(), cx));
                    if toolkit.agent_update_target.take().is_some() {
                        toolkit.settings.agent_installation = None;
                        toolkit.save_settings();
                    }
                }
            });
        }).detach();
        cx.notify();
    }

    pub fn request_close(&mut self, cx: &mut Context<Self>) {
        self.files.read(cx).cancel();
        if self.closing {
            return;
        }
        self.closing = true;
        self.pending_run = None;
        self.notice = Some("Stopping capture before closing".into());
        self.receiver.stop();
        self.recorder.finish();
        let cleanup = self.launch.update(cx, |view, cx| view.shutdown(cx));
        cx.spawn(async move |_, cx| {
            cleanup.await;
            // Leave the platform close callback before quitting GPUI.
            cx.background_executor()
                .timer(Duration::from_millis(1))
                .await;
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
        cx.notify();
    }

    fn choose_elf(&mut self, cx: &mut Context<Self>) {
        let choice = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose program ELF".into()),
        });
        cx.spawn(async move |this, cx| match choice.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.first() {
                    let path = path.display().to_string();
                    let _ = this.update(cx, |toolkit, cx| {
                        toolkit
                            .elf
                            .update(cx, |field, cx| field.set_text(&path, cx));
                        toolkit.settings.elf = path.clone();
                        toolkit.save_settings();
                        toolkit.crash.update(cx, |view, cx| view.set_elf(&path, cx));
                        cx.notify();
                    });
                }
            }
            Ok(Err(error)) => {
                let _ = this.update(cx, |toolkit, cx| {
                    toolkit.notice = Some(format!("File picker could not open. {error}"));
                    cx.notify();
                });
            }
            _ => {}
        })
        .detach();
    }

    pub fn new(cx: &mut Context<Self>) -> Toolkit {
        let (settings, notice) = Settings::load();
        sound::set_enabled(settings.ui_sounds);
        sound::play(sound::Cue::Startup);
        let console = settings.console.clone();
        let (connection, mut updates) = if settings.auto_connect {
            Connection::start(console.clone())
        } else {
            Connection::start_paused(console.clone())
        };
        let (sender, mut events) = unbounded();
        let store = Store::standard();
        let recorder = Arc::new(Recorder::new(store.root().to_path_buf(), &console));
        let receiver = Arc::new(LogService::new(
            data_directory().join("logs"),
            Arc::new(move |generation, event| {
                let _ = sender.unbounded_send((generation, event));
            }),
        ));
        if settings.auto_connect {
            receiver.start(&console, recorder.clone());
        }
        let state = if settings.auto_connect {
            State::Connecting
        } else {
            State::Paused
        };

        let address =
            cx.new(|cx| TextField::new(&console, "Console address", 210., true, cx).sunken());
        let elf = cx.new(|cx| {
            TextField::new(
                &settings.elf,
                "Choose a program ELF for source locations",
                300.,
                true,
                cx,
            )
            .sunken()
            .stretched()
        });
        let log = cx.new({
            let receiver = receiver.clone();
            |cx| LogView::new(receiver, cx)
        });
        let crash = cx.new(|_| CrashView::default());
        let history = cx.new({
            let (store, console) = (store.clone(), console.clone());
            |cx| HistoryView::new(store, console, cx)
        });
        let memory = cx.new({
            let connection = connection.clone();
            |cx| MemoryView::new(connection, cx)
        });
        let files = cx.new(|cx| FilesView::new(connection.clone(), cx));
        let hardware = cx.new(|cx| HardwareView::new(connection.clone(), cx));
        let runs = cx.new(|cx| RunView::new(settings.runs_directory.clone(), cx));
        let launch = cx.new(|cx| LaunchView::new(settings.launch.clone(), cx));
        memory.update(cx, |view, cx| {
            view.set_preferences(settings.memory.clone(), cx)
        });
        cx.subscribe(&memory, |toolkit, _, event: &MemoryEvent, _| {
            let MemoryEvent::PreferencesChanged(preferences) = event;
            toolkit.settings.memory = preferences.clone();
            toolkit.save_settings();
        })
        .detach();
        cx.subscribe(&launch, |toolkit, _, event: &LaunchEvent, cx| match event {
            LaunchEvent::AgentUpdateFinished { build_id, success } => {
                let target = toolkit.agent_update_target.take().unwrap_or_else(|| toolkit.settings.console.clone());
                if *success {
                    toolkit.settings.agent_installation = None;
                    toolkit.save_settings();
                    toolkit.pending_agent_build = Some((target.clone(), build_id.clone()));
                    toolkit.notice = Some("Agent update installed and verified. Reset the console from Dashboard to activate it.".into());
                } else {
                    toolkit.notice = Some("Agent update was not confirmed. Check the installer result in Launch before retrying or resetting.".into());
                }
                toolkit.address.update(cx, |field, cx| field.set_text(&target, cx));
                toolkit.connect(cx);
                cx.notify();
            }
            LaunchEvent::RequestStart => toolkit.start_run(false, cx),
            LaunchEvent::RequestUpload => toolkit.start_run(true, cx),
            LaunchEvent::CancelPreparation => {
                toolkit.pending_run = None;
                if toolkit.agent_update_target.take().is_some() {
                    toolkit.settings.agent_installation = None;
                    toolkit.save_settings();
                }
                cx.notify();
            }
            LaunchEvent::PreferencesChanged(preferences) => {
                toolkit.settings.launch = preferences.clone();
                toolkit.save_settings();
            }
            LaunchEvent::Finished { directory } => {
                toolkit.pending_run = None;
                if let Some(directory) = directory {
                    let parent = directory.parent().unwrap_or(directory).to_path_buf();
                    toolkit
                        .runs
                        .update(cx, |view, cx| view.set_directory(parent, cx));
                }
                cx.notify();
            }
            LaunchEvent::OpenResults(directory) => {
                toolkit
                    .runs
                    .update(cx, |view, cx| view.set_directory(directory.clone(), cx));
                toolkit.select_tab(Tab::Runs, cx);
            }
        })
        .detach();
        if !settings.elf.is_empty() {
            crash.update(cx, |crash, cx| crash.set_elf(&settings.elf, cx));
        }

        cx.subscribe(&address, |toolkit, field, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Submitted) {
                let _ = field;
                toolkit.connect(cx);
            }
        })
        .detach();
        cx.subscribe(&elf, |toolkit, field, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Submitted) {
                let path = field.read(cx).text().to_string();
                toolkit.settings.elf = path.clone();
                toolkit.save_settings();
                toolkit
                    .crash
                    .update(cx, |crash, cx| crash.set_elf(&path, cx));
            }
        })
        .detach();
        cx.subscribe(&runs, |toolkit, _, event: &RunEvent, cx| match event {
            RunEvent::DirectoryChanged(path) => {
                toolkit.settings.runs_directory = path.clone();
                toolkit.save_settings();
            }
            RunEvent::OpenCrash { label, text } => {
                toolkit
                    .crash
                    .update(cx, |crash, cx| crash.show_recorded(label.clone(), text, cx));
                toolkit.select_tab(Tab::Crash, cx);
            }
        })
        .detach();
        cx.subscribe(&log, |toolkit, _, event: &LogViewEvent, cx| {
            let LogViewEvent::OpenCrash = event;
            toolkit.select_tab(Tab::Crash, cx);
            cx.notify();
        })
        .detach();
        cx.subscribe(
            &history,
            |toolkit, _, event: &HistoryEvent, cx| match event {
                HistoryEvent::OpenCrash { session, n, time } => {
                    toolkit.open_recorded_crash(session, *n, *time, cx);
                }
                HistoryEvent::OpenLog { session, start } => {
                    toolkit.open_recorded_log(session.clone(), *start, cx);
                }
                HistoryEvent::OpenArchiveCrash {
                    console,
                    file,
                    when,
                } => toolkit.open_archive_crash(console, file, *when, cx),
                HistoryEvent::FetchArchive => toolkit.fetch_archive(cx),
            },
        )
        .detach();
        cx.on_app_quit(|toolkit, cx| {
            toolkit.receiver.stop();
            toolkit.recorder.finish();
            toolkit.pending_run = None;
            let cleanup = toolkit.launch.update(cx, |launch, cx| launch.shutdown(cx));
            async move { cleanup.await }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            while let Some(update) = updates.next().await {
                if this
                    .update(cx, |toolkit, cx| {
                        if update.generation == toolkit.connection.generation() {
                            toolkit.apply(update.update, cx);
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
            while let Some(event) = events.next().await {
                let mut batch = vec![event];
                for _ in 0..32 {
                    if let Ok(next) = events.try_recv() {
                        batch.push(next);
                    } else {
                        break;
                    }
                }
                let applied = this.update(cx, |toolkit, cx| {
                    let generation = toolkit.receiver.generation();
                    for event in current_events(batch, generation) {
                        match event {
                            Event::Lines(lines) => {
                                toolkit.line_count += lines.len() as u64;
                                toolkit.warning_count +=
                                    lines.iter().filter(|l| l.level != Level::Info).count() as u64;
                                toolkit.log.update(cx, |log, cx| log.push(lines, cx));
                            }
                            Event::Status(status) => {
                                toolkit.log_status = status.clone();
                                toolkit.log.update(cx, |log, cx| log.set_status(status, cx));
                            }
                        }
                    }
                    cx.notify();
                });
                if applied.is_err() {
                    break;
                }
            }
        })
        .detach();

        let overview_scroll = ScrollHandle::new();
        Toolkit {
            overview_scrollbar: Scrollbar::new(Scrolled::Area(overview_scroll.clone())),
            overview_scroll,
            backdrop: cx.new(|_| system_ui::Backdrop::default()),
            focus: cx.focus_handle(),
            connection,
            receiver,
            recorder,
            store,
            state,
            lifetime_crashes: None,
            tab: Tab::from_key(&settings.tab),
            menu_open: true,
            confirmation: None,
            agent_update: crate::agent_update::Package::load(),
            pending_agent_build: None,
            agent_update_target: None,
            view_generation: 0,
            address,
            elf,
            log,
            crash,
            history,
            memory,
            runs,
            launch,
            files,
            hardware,
            pending_run: None,
            closing: false,
            settings,
            notice,
            connection_error: None,
            agent: None,
            regions: None,
            led: None,
            crash_number: 0,
            log_status: Status::Receiving { connected: false },
            line_count: 0,
            warning_count: 0,
        }
    }

    fn open_recorded_crash(&mut self, session: &str, n: u32, time: Stamp, cx: &mut Context<Self>) {
        let Some(text) = self.store.crash_text(session, n) else {
            return;
        };
        let label = format!("Recorded crash from {}", time.date_and_clock());
        self.crash
            .update(cx, |crash, cx| crash.show_recorded(label, &text, cx));
        self.select_tab(Tab::Crash, cx);
        cx.notify();
    }

    fn open_archive_crash(
        &mut self,
        console: &str,
        file: &str,
        when: Option<Stamp>,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = self.store.archive_text(console, file) else {
            return;
        };
        let label = match when {
            Some(when) => format!(
                "Recorded crash from {}, console archive",
                when.date_and_clock()
            ),
            None => "Recorded crash from the console archive".to_string(),
        };
        self.crash
            .update(cx, |crash, cx| crash.show_recorded(label, &text, cx));
        self.select_tab(Tab::Crash, cx);
        cx.notify();
    }

    fn fetch_archive(&mut self, cx: &mut Context<Self>) {
        if self.closing || self.launch.read(cx).is_busy() {
            return;
        }
        let console = self.history.read(cx).console().to_string();
        self.connection.send(Request::FetchArchive {
            directory: self.store.archive_directory(&console),
        });
    }

    fn open_recorded_log(&mut self, session: String, start: Stamp, cx: &mut Context<Self>) {
        self.view_generation = self.view_generation.wrapping_add(1);
        let generation = self.view_generation;
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let lines = cx
                .background_executor()
                .spawn(async move { store.lines(&session) })
                .await;
            let label = format!("Recorded session {}", start.date_and_clock());
            let _ = this.update(cx, |toolkit, cx| {
                if toolkit.view_generation != generation {
                    return;
                }
                toolkit
                    .log
                    .update(cx, |log, cx| log.open_session(label, lines, cx));
                toolkit.select_tab(Tab::Log, cx);
            });
        })
        .detach();
    }

    fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        match update {
            Update::State(state, error) => {
                self.state = state;
                if state == State::Paused {
                    if let Some(pending) = self.pending_run.take() {
                        self.launch.update(cx, |view, cx| {
                            view.execute(pending.console, pending.elf, cx)
                        });
                    }
                }
                self.connection_error = error;
                if state == State::Crashed {
                    self.select_tab(Tab::Crash, cx);
                }
                if matches!(
                    state,
                    State::Connecting | State::Disconnected | State::Paused
                ) {
                    self.confirmation = None;
                }
                let connected = matches!(state, State::Connected | State::Crashed);
                self.history
                    .update(cx, |history, cx| history.set_connected(connected, cx));
                self.memory
                    .update(cx, |memory, cx| memory.set_connected(connected, cx));
                self.files
                    .update(cx, |files, cx| files.set_connected(connected, cx));
                self.hardware
                    .update(cx, |view, cx| view.set_connected(connected, cx));
            }
            Update::Agent { name, version } => {
                if self
                    .pending_agent_build
                    .as_ref()
                    .is_some_and(|(console, id)| {
                        console == &self.settings.console
                            && crate::agent_update::build_id(&name) == Some(id.as_str())
                    })
                {
                    self.pending_agent_build = None;
                    self.notice = Some("Agent update is active on the console.".into());
                }
                self.agent = Some((name, version));
            }
            Update::PoweringOff => {
                self.receiver.stop();
                self.recorder.finish();
                self.settings.auto_connect = false;
                self.save_settings();
                self.notice =
                    Some("Power off requested. Power the console on locally, then Connect.".into());
            }
            Update::Restarting => {
                self.notice = Some("Console restart requested".into());
            }
            Update::Regions(regions) => {
                self.regions = Some(regions.clone());
                self.memory
                    .update(cx, |memory, cx| memory.set_regions(regions, cx));
            }
            Update::SdList { id, result } => self
                .files
                .update(cx, |files, cx| files.show(id, result, cx)),
            Update::SdDownload(result) => self
                .files
                .update(cx, |files, cx| files.transfer_update(result, cx)),
            Update::BspRead {
                id,
                attribute,
                result,
            } => self
                .hardware
                .update(cx, |view, cx| view.show(id, attribute, result, cx)),
            Update::BspPulse { id, result } => self
                .hardware
                .update(cx, |view, cx| view.pulse_reply(id, result, cx)),
            Update::BspLedStatus { id, result } => self
                .hardware
                .update(cx, |view, cx| view.pulse_status(id, result, cx)),
            Update::Led(status) => self.led = Some(status),
            Update::Archive(update) => self
                .history
                .update(cx, |history, cx| history.set_fetch(update, cx)),
            Update::Crash { number, text } => {
                self.crash_number = number;
                self.lifetime_crashes = report::Report::parse(&text).crash_count;
                if number > 0 {
                    self.recorder.agent_crash(number, &text);
                }
                self.crash
                    .update(cx, |crash, cx| crash.set_crash(number, &text, cx));
            }
            Update::Memory {
                id,
                address,
                result,
            } => {
                self.memory
                    .update(cx, |memory, cx| memory.show(id, address, result, cx));
            }
        }
        cx.notify();
    }

    fn installation_uncertain(&self) -> bool {
        self.settings.agent_installation.as_ref() == Some(&self.settings.console)
    }

    fn can_restart(&self) -> bool {
        matches!(self.state, State::Connected | State::Crashed) && !self.installation_uncertain()
    }

    fn state_title(&self) -> (&'static str, gpui::Rgba) {
        match self.state {
            State::Connecting => ("Connecting", theme::value()),
            State::Connected => ("Connected", theme::title()),
            State::Crashed => ("The console crashed", theme::nose()),
            State::Disconnected => ("Disconnected", theme::muted()),
            State::Paused => ("Disconnected", theme::muted()),
        }
    }

    fn restart_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let action = self.confirmation.unwrap_or(Confirmation::Reset);
        let dialog = div()
            .w(px(680.))
            .max_w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_6()
            .p_8()
            .rounded(px(38.))
            .bg(theme::dialog_surface())
            .border_1()
            .border_color(gpui::rgb(0xffffff))
            .shadow_2xl()
            .child(
                div()
                    .text_size(px(27.))
                    .text_color(theme::title())
                    .child(action.title()),
            )
            .child(
                div()
                    .text_color(theme::muted())
                    .child(format!("Console: {}", self.settings.console)),
            )
            .child(
                div()
                    .text_size(px(17.))
                    .text_center()
                    .text_color(theme::text())
                    .child(action.description()),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(
                        destructive(button("confirm-restart", action.button()))
                            .h(px(62.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(22.))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.confirmation = None;
                                if (view.can_restart() || action == Confirmation::InstallerFinished)
                                    && !view.launch.read(cx).is_busy()
                                    && !view.files.read(cx).is_busy()
                                    && !view.closing
                                {
                                    match action {
                                        Confirmation::InstallerFinished => {
                                            view.settings.agent_installation = None;
                                            view.save_settings();
                                            view.notice = Some("Power controls unlocked. The agent update has not been verified after reset.".into());
                                        }
                                        Confirmation::Reset => {
                                            view.connection.send(Request::Restart)
                                        }
                                        Confirmation::PowerOff => {
                                            view.connection.send(Request::PowerOff)
                                        }
                                        Confirmation::UpdateAgent => {
                                            if let Ok(package) = view.agent_update.clone() {
                                                if let Err(error) = package.verify() {
                                                    view.notice = Some(error);
                                                } else {
                                                    view.select_tab(Tab::Launch, cx);
                                                    view.start_operation(false, Some(package), cx);
                                                }
                                            }
                                        }
                                    }
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        button("cancel-restart", "Cancel")
                            .h(px(58.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(22.))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.confirmation = None;
                                sound::play(sound::Cue::Back);
                                cx.notify();
                            })),
                    ),
            );
        let dialog = if self.settings.reduced_motion {
            dialog.into_any_element()
        } else {
            dialog
                .with_animation(
                    "restart-dialog",
                    Animation::new(Duration::from_millis(160)),
                    |element, progress| {
                        element
                            .opacity(progress)
                            .relative()
                            .top(px((1. - progress) * 18.))
                    },
                )
                .into_any_element()
        };
        div()
            .id("restart-curtain")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .bg(gpui::rgba(0x00000066))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .child(dialog)
    }

    fn import_assets(&mut self, cx: &mut Context<Self>) {
        let choice = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Import Wii U font and sound folder".into()),
        });
        cx.spawn(async move |this, cx| {
            let paths = match choice.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) => return,
                result => {
                    let _ = this.update(cx, |view, cx| {
                        view.notice = Some(format!("The asset picker could not open: {result:?}"));
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(source) = paths.into_iter().next() else { return; };
            let result = cx.background_executor().spawn(async move {
                system_assets::import_from(&source)
            }).await;
            let _ = this.update(cx, |view, cx| {
                view.notice = Some(match result {
                    Ok(report) => format!("Imported {} files; {} already present. Sounds are ready. Relaunch the desktop to apply an imported font.", report.imported.len(), report.unchanged.len()),
                    Err(error) => format!("Assets could not be imported. {error}"),
                });
                cx.notify();
            });
        }).detach();
    }

    fn symbols_bar(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_3()
            .min_w_0()
            .child(
                div()
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(theme::muted())
                    .child("Program ELF"),
            )
            .child(self.elf.clone())
            .child(
                button("browse-elf", "Browse")
                    .on_click(cx.listener(|view, _, _, cx| view.choose_elf(cx))),
            )
    }

    fn top_bar(&self, cx: &mut Context<Self>) -> Div {
        let connected = matches!(
            self.state,
            State::Connected | State::Crashed | State::Connecting
        );
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .min_w_0()
            .flex_none()
            .min_h(px(76.))
            .px_6()
            .py_3()
            .rounded_b(px(24.))
            .bg(theme::header_surface())
            .shadow_md()
            .text_color(gpui::rgb(0xffffff))
            .child(
                div().flex_1().min_w(px(180.)).child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(system_ui::icon_tinted(
                            TABS.iter()
                                .position(|(tab, _, _)| *tab == self.tab)
                                .unwrap_or(0),
                            36.,
                            gpui::rgb(0xffffff),
                        ))
                        .text_size(px(25.))
                        .child(if self.menu_open {
                            "Wii U Toolkit"
                        } else {
                            TABS.iter()
                                .find(|(tab, _, _)| *tab == self.tab)
                                .map(|(_, name, _)| *name)
                                .unwrap_or("Dashboard")
                        }),
                ),
            )
            .when(self.tab == Tab::Runs, |bar| {
                bar.child(
                    button("new-run", "Run a program")
                        .on_click(cx.listener(|view, _, _, cx| view.select_tab(Tab::Launch, cx))),
                )
            })
            .child(self.address.clone())
            .child(if self.launch.read(cx).is_busy() {
                dimmed(button("connection-in-use", "Run active"))
            } else if connected {
                button("disconnect", "Disconnect")
                    .on_click(cx.listener(|view, _, _, cx| view.disconnect(cx)))
            } else {
                button("connect", "Connect")
                    .bg(theme::cat())
                    .text_color(theme::ink())
                    .on_click(cx.listener(|view, _, _, cx| view.connect(cx)))
            })
    }

    fn show_menu(&mut self, cx: &mut Context<Self>) {
        if !self.menu_open {
            self.menu_open = true;
            self.view_generation = self.view_generation.wrapping_add(1);
            sound::play(sound::Cue::Back);
            cx.notify();
        }
    }

    fn system_menu(&self, compact: bool, cx: &mut Context<Self>) -> Div {
        let tile_size = if compact { 92. } else { 124. };
        let gap = if compact { 12. } else { 20. };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_4()
            .child(
                div()
                    .text_size(px(23.))
                    .text_color(theme::heading())
                    .child("Choose a tool"),
            )
            .children(TABS.chunks(5).enumerate().map(|(row, tabs)| {
                div()
                    .flex()
                    .gap(px(gap))
                    .children(
                        tabs.iter()
                            .enumerate()
                            .map(|(column, (tab, name, description))| {
                                let index = row * 5 + column;
                                {
                                    let tab = *tab;
                                    div()
                                        .id(("channel", index))
                                        .group("channel")
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .w(px(tile_size))
                                        .h(px(tile_size + 20.))
                                        .gap_2()
                                        .cursor_pointer()
                                        .child(
                                            div()
                                                .size(px(tile_size))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .rounded(px(22.))
                                                .border_2()
                                                .border_color(gpui::rgb(0xd6e0e4))
                                                .group_hover("channel", |style| {
                                                    style.border_color(theme::cat()).shadow_md()
                                                })
                                                .bg(theme::control_surface())
                                                .shadow(theme::control_shadow())
                                                .child(system_ui::icon(index, tile_size * 0.56)),
                                        )
                                        .child(div().text_size(px(theme::BODY_SIZE)).child(*name))
                                        .hover(|style| {
                                            style
                                                .text_color(theme::heading())
                                                .bg(gpui::rgb(0xe0f5fc))
                                                .rounded(px(22.))
                                        })
                                        .tooltip(crate::widgets::tooltip(*description))
                                        .on_hover(|hovered, _, _| {
                                            if *hovered {
                                                sound::play(sound::Cue::Navigate);
                                            }
                                        })
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.select_tab(tab, cx)
                                        }))
                                        .into_any_element()
                                }
                            }),
                    )
            }))
    }

    fn system_bar(&self, compact: bool, cx: &mut Context<Self>) -> Div {
        let (state, color) = self.state_title();
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap_3()
            .min_h(px(72.))
            .py_2()
            .flex_wrap()
            .px_5()
            .border_t_1()
            .border_color(gpui::rgb(0xcbd8df))
            .bg(gpui::white().opacity(0.96))
            .child(
                button("system-home", "Tools")
                    .on_click(cx.listener(|view, _, _, cx| view.show_menu(cx))),
            )
            .child(if self.menu_open {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().size(px(8.)).rounded_full().bg(color))
                    .child(state)
                    .child(
                        div()
                            .text_color(theme::muted())
                            .child("•  Ctrl 1–9 to open a tool"),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(TABS.iter().enumerate().map(|(index, (tab, label, _))| {
                        let tab = *tab;
                        div()
                            .id(("system-shortcut", index))
                            .cursor_pointer()
                            .size(px(if compact { 38. } else { 46. }))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(12.))
                            .border_2()
                            .border_color(if self.tab == tab {
                                theme::heading()
                            } else {
                                gpui::rgba(0x00000000)
                            })
                            .hover(|style| style.bg(gpui::rgb(0xe0f5fc)))
                            .tooltip(crate::widgets::tooltip(*label))
                            .child(system_ui::icon(index, if compact { 27. } else { 32. }))
                            .on_hover(|hovered, _, _| {
                                if *hovered {
                                    sound::play(sound::Cue::Navigate);
                                }
                            })
                            .on_click(cx.listener(move |view, _, _, cx| view.select_tab(tab, cx)))
                    }))
                    .into_any_element()
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button(
                            "system-sound",
                            if sound::enabled() {
                                "Sound: on"
                            } else {
                                "Sound: off"
                            },
                        )
                        .tooltip(crate::widgets::tooltip(if sound::playback_available() {
                            sound::source_status()
                        } else {
                            "No audio player available (pw-play, paplay or afplay)".into()
                        }))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.settings.ui_sounds = !view.settings.ui_sounds;
                            sound::set_enabled(view.settings.ui_sounds);
                            sound::play(sound::Cue::Confirm);
                            view.save_settings();
                            cx.notify();
                        })),
                    )
                    .child(
                        button(
                            "system-motion",
                            if self.settings.reduced_motion {
                                "Motion: off"
                            } else {
                                "Motion: on"
                            },
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.settings.reduced_motion = !view.settings.reduced_motion;
                            view.save_settings();
                            cx.notify();
                        })),
                    ),
            )
    }

    fn fact(label: &str, value: impl Into<String>) -> Div {
        div()
            .flex()
            .gap_4()
            .py_2()
            .min_w_0()
            .child(
                div()
                    .w(px(125.))
                    .flex_none()
                    .text_color(theme::muted())
                    .child(label.to_string()),
            )
            .child(div().flex_1().min_w_0().child(value.into()))
    }

    fn power_panel(&self, cx: &mut Context<Self>) -> Div {
        let available = self.can_restart()
            && !self.closing
            && !self.launch.read(cx).is_busy()
            && !self.files.read(cx).is_busy();
        let identified = self
            .agent
            .as_ref()
            .is_some_and(|(name, _)| crate::agent_update::build_id(name).is_some());
        let mut actions = div().flex().flex_wrap().gap_2();
        for (id, label, action, enabled) in [
            (
                "dashboard-reset",
                "Reset console",
                Confirmation::Reset,
                available,
            ),
            (
                "dashboard-power-off",
                "Power off",
                Confirmation::PowerOff,
                available && identified,
            ),
        ] {
            let control = button(id, label);
            actions = actions.child(if enabled {
                control.on_click(cx.listener(move |view, _, _, cx| {
                    view.confirmation = Some(action);
                    cx.notify();
                }))
            } else {
                dimmed(control).tooltip(crate::widgets::tooltip(if identified {
                    "Connect and finish active operations first."
                } else {
                    "Power off requires an updated console agent."
                }))
            });
        }
        actions = actions.child(
            dimmed(button("dashboard-wii-mode", "Reset to Wii Mode")).tooltip(
                crate::widgets::tooltip("Wii Mode launch is not supported by this agent yet."),
            ),
        );
        let update = button("dashboard-update-agent", "Update agent");
        let (status, can_update) = match (&self.agent_update, &self.agent) {
            (Ok(package), Some((name, _))) => (
                package.status(name).to_string(),
                available && package.can_update(name),
            ),
            (Err(error), _) => (error.clone(), false),
            _ => ("Connect to check the installed agent".into(), false),
        };
        let awaiting_reset = self
            .pending_agent_build
            .as_ref()
            .is_some_and(|(target, _)| target == &self.settings.console);
        let status = if awaiting_reset {
            "Update installed. Reset the console to activate it.".into()
        } else {
            status
        };
        actions = actions.child(
            if can_update && !awaiting_reset && self.settings.agent_installation.is_none() {
                update.on_click(cx.listener(|view, _, _, cx| {
                    view.confirmation = Some(Confirmation::UpdateAgent);
                    cx.notify();
                }))
            } else {
                dimmed(update)
            },
        );
        crate::widgets::panel("Console controls")
            .child(actions)
            .when(self.installation_uncertain() && !self.launch.read(cx).is_busy(), |panel| panel
                .child(div().text_color(theme::value()).child("Installation completion is unknown. Check the console before resetting or powering off."))
                .child(div().flex().child(button("installer-finished", "I've checked the installer has finished").on_click(cx.listener(|view, _, _, cx| {
                    view.confirmation = Some(Confirmation::InstallerFinished); cx.notify();
                })))))
            .child(
                div()
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(theme::muted())
                    .child(status),
            )
    }

    fn overview(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (heading, tint, description) = match self.state {
            State::Connected => (
                "Ready to inspect",
                theme::cat(),
                "The IOSU agent is connected. Logs and inspection remain available after a PowerPC crash.",
            ),
            State::Crashed => (
                "PowerPC crash captured",
                theme::nose(),
                "The IOSU agent is still available. Open the report or inspect memory before restarting.",
            ),
            State::Connecting => (
                "Connecting to your console",
                theme::value(),
                "The toolkit is waiting for the IOSU agent.",
            ),
            State::Paused => (
                "Your workspace is paused",
                theme::title(),
                "Connect when you are ready. Saved sessions and run results remain available.",
            ),
            State::Disconnected => (
                "Connection lost",
                theme::muted(),
                "The toolkit will reconnect when the agent is available.",
            ),
        };
        let capture_error = self.receiver.failure();
        let capture_state = if self.state == State::Paused {
            "Paused"
        } else if capture_error.is_some() {
            "Unavailable"
        } else {
            match self.log_status {
                Status::Receiving { connected: true } => "Receiving",
                Status::Receiving { connected: false } => "Waiting for system log",
                Status::Tailing => "Following files",
            }
        };
        let agent = self
            .agent
            .as_ref()
            .map(|(name, _)| name.split(" build:").next().unwrap_or(name).to_string())
            .unwrap_or_else(|| "Waiting for agent".into());
        let protocol = self
            .agent
            .as_ref()
            .map(|(_, v)| v.to_string())
            .unwrap_or_else(|| "-".into());
        let can_refresh = matches!(self.state, State::Connected | State::Crashed)
            && !self.launch.read(cx).is_busy()
            && !self.files.read(cx).is_busy();
        let refresh = button("refresh-diagnostics", "Refresh status");
        let mut diagnostics = crate::widgets::panel("Agent diagnostics")
            .child(div().flex().child(if can_refresh {
                refresh.on_click(cx.listener(|view, _, _, _| {
                    view.connection.send(Request::RefreshDiagnostics);
                }))
            } else {
                dimmed(refresh)
            }))
            .child(Self::fact("Agent", agent))
            .when_some(
                self.agent
                    .as_ref()
                    .and_then(|(name, _)| crate::agent_update::build_id(name)),
                |panel, id| panel.child(Self::fact("Build", id[..12].to_string())),
            )
            .child(Self::fact("Protocol", protocol))
            .child(Self::fact(
                "Crashes this boot",
                self.crash_number.to_string(),
            ))
            .when_some(self.lifetime_crashes, |p, count| {
                p.child(Self::fact("Lifetime crashes", count.to_string()))
            });
        diagnostics = match &self.led {
            Some(Ok(led)) => {
                let label = match led.state {
                    LedState::Waiting => "Waiting for a crash",
                    LedState::Starting => "Starting",
                    LedState::Alternating => "Alternating blue and red",
                    LedState::Failed => "Stopped after an error",
                };
                diagnostics
                    .child(Self::fact("Crash LED", label))
                    .when(led.transitions > 0, |p| {
                        p.child(Self::fact(
                            "Verified changes",
                            format!("{}    last byte {:#04x}", led.transitions, led.value),
                        ))
                    })
                    .when(led.last_error != 0, |p| {
                        p.child(
                            div()
                                .text_color(theme::nose())
                                .child(format!("LED service error {}", led.last_error)),
                        )
                    })
            }
            Some(Err(error)) => diagnostics.child(Self::fact("Crash LED", error.clone())),
            None => diagnostics.child(Self::fact("Crash LED", "Waiting for agent")),
        };
        let mut memory = crate::widgets::panel("Permitted memory ranges").child(
            div()
                .text_color(theme::muted())
                .child("IOSU addresses. End addresses are exclusive."),
        );
        match &self.regions {
            Some(Ok(regions)) => {
                let mut ranges = div().flex().flex_wrap().gap_3();
                for region in regions {
                    let name = match region.start {
                        0 => "MEM1",
                        0x14000000 => "System MEM2",
                        0x50000000 => "Application MEM2",
                        _ => "Memory",
                    };
                    ranges = ranges.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .py_2()
                            .min_w(px(216.))
                            .flex_1()
                            .child(div().text_color(theme::cat()).child(name))
                            .child(
                                div()
                                    .font_family(theme::data_font())
                                    .text_size(theme::data_size())
                                    .child(format!(
                                        "{:#010x} .. {:#010x}",
                                        region.start, region.end_exclusive
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(theme::SMALL_SIZE))
                                    .text_color(theme::muted())
                                    .child(match region.method {
                                        protocol::ReadMethod::KernelRead32 => "Kernel read32",
                                        protocol::ReadMethod::McpLoads => "MCP loads",
                                    }),
                            ),
                    );
                }
                memory = memory.child(ranges);
            }
            Some(Err(error)) => {
                memory = memory.child(div().text_color(theme::muted()).child(error.clone()))
            }
            None => {
                memory = memory.child(
                    div()
                        .text_color(theme::muted())
                        .child("Connect to discover the agent's read permissions"),
                )
            }
        }
        let content = div()
            .id("console-overview")
            .track_scroll(&self.overview_scroll)
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .gap_4()
            .pb_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .py_3()
                    .child(
                        div()
                            .text_size(px(29.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tint)
                            .child(heading),
                    )
                    .child(
                        div()
                            .max_w(px(740.))
                            .text_color(theme::muted())
                            .child(description),
                    )
                    .when_some(self.connection_error.clone(), |d, error| {
                        d.child(div().text_color(theme::nose()).child(error))
                    }),
            )
            .child(self.power_panel(cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_4()
                    .child(diagnostics.flex_1().min_w(px(300.)))
                    .child(
                        crate::widgets::panel("Capture activity")
                            .flex_1()
                            .min_w(px(300.))
                            .child(Self::fact("System log", capture_state))
                            .child(Self::fact("Received lines", self.line_count.to_string()))
                            .child(Self::fact(
                                "Warnings / errors",
                                self.warning_count.to_string(),
                            ))
                            .when_some(capture_error, |p, e| {
                                p.child(div().text_color(theme::nose()).child(e))
                            })
                            .child(button("open-live-log", "Open Terminal").on_click(
                                cx.listener(|view, _, _, cx| view.select_tab(Tab::Log, cx)),
                            ))
                            .child(
                                button("show-recordings", "Show recordings folder").on_click(
                                    cx.listener(|view, _, _, cx| cx.reveal_path(view.store.root())),
                                ),
                            ),
                    ),
            )
            .child(
                memory.child(
                    button("inspect-memory", "Open Memory")
                        .on_click(cx.listener(|view, _, _, cx| view.select_tab(Tab::Memory, cx))),
                ),
            )
            .child(crate::widgets::panel("Program symbols").child(self.symbols_bar(cx)))
            .child(crate::widgets::panel("Appearance")
                .child(div().text_color(theme::muted()).child(if theme::system_font_loaded() {
                    "Wii U system font loaded"
                } else {
                    "Using the bundled font. You can import a local Wii U font and sound folder."
                }))
                .child(button("import-system-assets", "Import font and sounds")
                    .on_click(cx.listener(|view, _, _, cx| view.import_assets(cx)))));
        div()
            .relative()
            .size_full()
            .child(content)
            .child(self.overview_scrollbar.element())
    }
}

impl Focusable for Toolkit {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Toolkit {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = f32::from(window.viewport_size().width) < 1120.
            || f32::from(window.viewport_size().height) < 780.;
        let content = if self.menu_open {
            self.system_menu(compact, cx).into_any_element()
        } else {
            match self.tab {
                Tab::Console => self.overview(cx).into_any_element(),
                Tab::Log => self.log.clone().into_any_element(),
                Tab::Crash => self.crash.clone().into_any_element(),
                Tab::History => self.history.clone().into_any_element(),
                Tab::Memory => self.memory.clone().into_any_element(),
                Tab::Runs => self.runs.clone().into_any_element(),
                Tab::Launch => self.launch.clone().into_any_element(),
                Tab::Files => self.files.clone().into_any_element(),
                Tab::Hardware => self.hardware.clone().into_any_element(),
            }
        };
        div()
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme::background())
            .text_color(theme::text())
            .font_family(theme::interface_font())
            .text_size(px(theme::BODY_SIZE))
            .capture_key_down(cx.listener(|view, event: &KeyDownEvent, _, cx| {
                if view.confirmation.is_some() {
                    if matches!(event.keystroke.key.as_str(), "escape" | "enter") {
                        view.confirmation = None;
                        sound::play(sound::Cue::Back);
                        cx.notify();
                    }
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    view.show_menu(cx);
                }
                if event.keystroke.modifiers.control || event.keystroke.modifiers.platform {
                    if let Ok(index) = event.keystroke.key.parse::<usize>() {
                        if let Some((tab, _, _)) = index.checked_sub(1).and_then(|i| TABS.get(i)) {
                            view.select_tab(*tab, cx);
                        }
                    }
                }
            }))
            .child(self.backdrop.clone())
            .child(self.top_bar(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .gap_4()
                    .p_5()
                    .when_some(self.notice.clone(), |d, notice| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .px_3()
                                .py_2()
                                .rounded(px(theme::CONTROL_RADIUS))
                                .bg(theme::panel())
                                .text_color(theme::value())
                                .child(div().flex_1().min_w_0().child(notice))
                                .child(button("dismiss-notice", "Dismiss").on_click(cx.listener(
                                    |view, _, _, cx| {
                                        view.notice = None;
                                        cx.notify();
                                    },
                                ))),
                        )
                    })
                    .when(!self.menu_open && self.tab == Tab::Crash, |d| {
                        d.child(self.symbols_bar(cx))
                    })
                    .child(if self.settings.reduced_motion {
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_hidden()
                            .child(content)
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_hidden()
                            .child(content)
                            .with_animation(
                                ("workspace", self.view_generation),
                                Animation::new(Duration::from_millis(180))
                                    .with_easing(|t| 1. - (1. - t).powi(3)),
                                |element, progress| {
                                    element
                                        .opacity(progress)
                                        .relative()
                                        .top(px((1. - progress) * 12.))
                                },
                            )
                            .into_any_element()
                    }),
            )
            .child(self.system_bar(compact, cx))
            .when(self.confirmation.is_some(), |root| {
                root.child(self.restart_dialog(cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_events_from_an_old_target_cannot_change_current_capture() {
        let disconnected = Event::Status(Status::Receiving { connected: false });
        let connected = Event::Status(Status::Receiving { connected: true });
        let events = vec![
            (4, Event::Lines(Vec::new())),
            (5, disconnected.clone()),
            (4, connected),
        ];
        assert_eq!(current_events(events, 5), vec![disconnected]);
        assert!(current_events(vec![(4, Event::Lines(Vec::new()))], 5).is_empty());
    }
}
