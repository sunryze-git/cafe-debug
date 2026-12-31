//! The window: top bar, tabs, and the views behind them

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::unbounded;
use gpui::{
    Animation, AnimationExt, Context, Corner, Div, Entity, FocusHandle, Focusable, FontWeight,
    KeyDownEvent, PathPromptOptions, ScrollHandle, Window, anchored, deferred, div, prelude::*, px,
};
use history::{Recorder, Stamp, Store};
use logs::{Event, Level, Status};
use protocol::{LedState, LedStatus, MemoryRegion};

use crate::agent_settings::{AgentSettings, Feature};
use crate::connection::{Connection, Request, State, Update};
use crate::crash_view::CrashView;
use crate::files_view::FilesView;
use crate::hardware_view::HardwareView;
use crate::history_view::{HistoryEvent, HistoryView, Page as HistoryPage};
use crate::launch_view::{LaunchEvent, LaunchView};
use crate::log_service::LogService;
use crate::log_view::{LogView, LogViewEvent};
use crate::memory_view::{MemoryEvent, MemoryView};
use crate::performance_view::PerformanceView;
use crate::run_view::{RunEvent, RunView};
use crate::scrollbar::{Scrollbar, Scrolled};
use crate::settings::{Settings, data_directory};
use crate::text_field::{TextField, TextFieldEvent};
use crate::widgets::{
    Pressed, button, button_with, destructive, dimmed, primary_button, segment, segments,
};
use crate::{sound, system_assets, system_ui, theme};

/// The narrowest a dashboard panel gets before the panels stack
const DASHBOARD_COLUMN: f32 = 360.;
const CLOSE_TIMED_OUT: &str =
    "Could not close the console connection in time. Try again when the agent responds.";
const AGENT_UPDATE_UNCONFIRMED: &str = "Agent update was not confirmed. Check the installer result below before retrying or resetting.";
const WII_MODE_FAILED: &str = "Wii Mode did not start. The launcher's result is below.";
const POWER_CONTROLS_UNLOCKED: &str =
    "Power controls unlocked. Check that the new agent starts after a reset.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Dashboard,
    Terminal,
    Crash,
    Crashes,
    History,
    Archive,
    Memory,
    Monitor,
    Runs,
    Launch,
    Files,
    Settings,
}

const TABS: [(Tab, &str, &str); 6] = [
    (
        Tab::Dashboard,
        "Dashboard",
        "Connection, console controls and agent details",
    ),
    (
        Tab::Launch,
        "Launch",
        "Launch a program and review run results",
    ),
    (
        Tab::Terminal,
        "Terminal",
        "Live system log and console commands",
    ),
    (
        Tab::Memory,
        "Inspect",
        "Memory, plus live hardware and performance monitors",
    ),
    (Tab::Files, "Files", "Storage and downloads"),
    (
        Tab::History,
        "History",
        "Crash reports, recorded sessions and console archive",
    ),
];

impl Tab {
    fn area(self) -> Self {
        match self {
            Self::Monitor => Self::Memory,
            Self::Runs => Self::Launch,
            Self::Crash | Self::Crashes | Self::Archive => Self::History,
            tab => tab,
        }
    }

    fn title(self) -> &'static str {
        match self.area() {
            Self::Settings => "Settings",
            area => TABS
                .iter()
                .find(|(tab, _, _)| *tab == area)
                .map(|(_, title, _)| *title)
                .unwrap_or("Dashboard"),
        }
    }

    fn subviews(self) -> &'static [(Self, &'static str)] {
        match self.area() {
            Self::Launch => &[(Self::Launch, "New run"), (Self::Runs, "Run results")],
            Self::Memory => &[(Self::Memory, "Memory"), (Self::Monitor, "Monitor")],
            Self::History => &[
                (Self::Crash, "Crash report"),
                (Self::Crashes, "Crashes"),
                (Self::History, "Sessions"),
                (Self::Archive, "Console archive"),
            ],
            _ => &[],
        }
    }

    fn icon(self) -> usize {
        match self.area() {
            Self::Dashboard => 0,
            Self::Launch => 6,
            Self::Terminal => 1,
            Self::Memory => 3,
            Self::Files => 7,
            Self::History => 4,
            Self::Settings => 9,
            _ => 8,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Dashboard => "dashboard",
            Self::Terminal => "terminal",
            Self::Crash => "crash",
            Self::Crashes => "crashes",
            Self::History => "history",
            Self::Archive => "archive",
            Self::Memory => "memory",
            Self::Monitor => "monitor",
            Self::Runs => "runs",
            Self::Launch => "launch",
            Self::Files => "files",
            Self::Settings => "settings",
        }
    }

    /// Also reads the keys of earlier versions, which named some workspaces differently
    fn from_key(key: &str) -> Self {
        match key {
            "terminal" | "log" => Self::Terminal,
            "crash" => Self::Crash,
            "crashes" => Self::Crashes,
            "history" => Self::History,
            "archive" => Self::Archive,
            "memory" => Self::Memory,
            "monitor" | "hardware" | "performance" => Self::Monitor,
            "runs" => Self::Runs,
            "launch" => Self::Launch,
            "files" => Self::Files,
            "settings" => Self::Settings,
            _ => Self::Dashboard,
        }
    }

    /// The page of the history view this subview shows
    fn history_page(self) -> Option<HistoryPage> {
        match self {
            Self::Crashes => Some(HistoryPage::Crashes),
            Self::History => Some(HistoryPage::Sessions),
            Self::Archive => Some(HistoryPage::Archive),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Confirmation {
    Reset,
    ForceRestart,
    PowerOff,
    UpdateAgent,
    WiiMode,
    InstallerFinished,
}

enum Bundled {
    AgentUpdate(crate::agent_update::Package),
    WiiMode(PathBuf),
}

impl Confirmation {
    fn title(self) -> &'static str {
        match self {
            Self::Reset => "Reset the console?",
            Self::ForceRestart => "Force the console to restart?",
            Self::PowerOff => "Power off the console?",
            Self::UpdateAgent => "Update the agent?",
            Self::WiiMode => "Start Wii Mode?",
            Self::InstallerFinished => "Has the installer finished on the Wii U?",
        }
    }
    fn button(self) -> &'static str {
        match self {
            Self::Reset => "Reset console",
            Self::ForceRestart => "Force restart",
            Self::PowerOff => "Power off",
            Self::UpdateAgent => "Install agent update",
            Self::WiiMode => "Start Wii Mode",
            Self::InstallerFinished => "The installer has finished",
        }
    }
    fn description(self) -> &'static str {
        match self {
            Self::Reset => {
                "This resets the entire Wii U and interrupts running software. Save your work first."
            }
            Self::ForceRestart => {
                "The console restarts at once and does not finish writing to storage. Unsaved work is lost, and files that are being written can be damaged."
            }
            Self::PowerOff => {
                "The console finishes writing to storage, then turns off. The running program is interrupted, so save your work first. Afterwards, turn the console back on with its power button."
            }
            Self::InstallerFinished => {
                "Continue only after you have checked that the installer has stopped and the Wii U is back at its menu. This unlocks the power controls. It does not confirm that the update worked."
            }
            Self::WiiMode => {
                "This needs Aroma's network loader and a TV that the console has detected. It uploads a small launcher that starts the vWii System Menu and interrupts any running software. The agent does not run in Wii Mode, so the connection stays closed. To leave Wii Mode, open the Wii U Menu channel in the vWii menu. The console then reboots."
            }
            Self::UpdateAgent => {
                "The installer interrupts running software and replaces the Aroma setup module on the SD card. It backs up the old module and checks both the backup and the new copy. Do not power off during installation. When the installer reports success, the console is reset to start the new agent. Aroma's network loader must be available."
            }
        }
    }
}

/// A console operation the loading dialog shows while it runs, instead of a program run
#[derive(Clone, Copy, PartialEq, Eq)]
enum Activity {
    /// The agent installer is uploaded and runs on the console
    InstallingAgent,
    /// The installer succeeded; the console is reset once the agent answers again
    AwaitingReset,
    /// A reset was requested; `lost` once the connection dropped, `update` when the new agent
    /// build is expected back
    Resetting {
        lost: bool,
        update: bool,
    },
    StartingWiiMode,
}

struct PendingRun {
    console: String,
    elf: Option<PathBuf>,
}

enum AgentPanel {
    Loading,
    Ready(AgentSettings),
    Saving(AgentSettings),
    Failed(String),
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
    focus_workspace: bool,
    inspect_tab: Tab,
    launch_tab: Tab,
    history_tab: Tab,
    menu_open: bool,
    confirmation: Option<Confirmation>,
    connection_dialog_open: bool,
    console_picker_open: bool,
    /// Settings opened from the console picker, before any connection
    picker_settings_open: bool,
    /// Set while the picker was opened from the app: whether Back reconnects to the console it left
    picker_return: Option<bool>,
    console_menu_open: bool,
    /// Where the press that last closed the console menu was, so the same press on its button does
    /// not open it again
    console_menu_dismissed: Option<gpui::Point<gpui::Pixels>>,
    activity: Option<Activity>,
    agent_settings: AgentPanel,
    agent_update: Result<crate::agent_update::Package, String>,
    wii_mode: Result<PathBuf, String>,
    pending_agent_build: Option<(String, String)>,
    agent_update_target: Option<String>,
    view_generation: u64,
    overview_scroll: ScrollHandle,
    preferences_scrollbar: Scrollbar,
    preferences_scroll: ScrollHandle,
    picker_scrollbar: Scrollbar,
    picker_scroll: ScrollHandle,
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
    performance: Entity<PerformanceView>,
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
            self.notice = Some(format!("Settings could not be saved. {error}"));
        }
    }

    fn select_area(&mut self, area: Tab, cx: &mut Context<Self>) {
        let tab = match area {
            Tab::Memory => self.inspect_tab,
            Tab::Launch => self.launch_tab,
            Tab::History => self.history_tab,
            tab => tab,
        };

        self.select_tab(tab, cx);
    }

    fn select_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab == tab && !self.menu_open {
            return;
        }

        match tab.area() {
            Tab::Memory => self.inspect_tab = tab,
            Tab::Launch => self.launch_tab = tab,
            Tab::History => self.history_tab = tab,
            _ => {}
        }

        self.view_generation = self.view_generation.wrapping_add(1);
        self.tab = tab;
        self.focus_workspace = true;
        self.menu_open = false;
        sound::play(sound::Cue::Confirm);
        self.settings.tab = tab.key().into();
        self.save_settings();

        if let Some(page) = tab.history_page() {
            self.history.update(cx, |view, cx| {
                view.set_page(page, cx);
                view.reload(cx);
            });
        }

        if tab == Tab::Settings && !matches!(self.agent_settings, AgentPanel::Saving(_)) {
            self.load_agent_settings();
        }

        if tab == Tab::Runs {
            self.runs.update(cx, |view, cx| view.reload(cx));
        }

        self.sync_monitor(cx);
        cx.notify();
    }

    /// The console is monitored only while the Monitor page is on screen
    fn sync_monitor(&mut self, cx: &mut Context<Self>) {
        let active = self.tab == Tab::Monitor && !self.menu_open && !self.console_picker_open;
        self.performance
            .update(cx, |view, cx| view.set_active(active, cx));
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
        self.performance
            .update(cx, |view, cx| view.set_console(None, cx));

        self.view_generation = self.view_generation.wrapping_add(1);
        self.receiver.stop();
        self.recorder.finish();
        self.recorder = Arc::new(Recorder::new(self.store.root().to_path_buf(), &console));

        let resume_paused = self.settings.console == console && self.state == State::Paused;
        self.settings.console = console.clone();
        self.settings.auto_connect = true;

        self.agent = None;
        self.agent_settings = AgentPanel::Loading;
        self.regions = None;
        self.led = None;
        self.lifetime_crashes = None;
        self.crash_number = 0;
        self.line_count = 0;
        self.warning_count = 0;
        self.connection_error = None;

        self.state = State::Connecting;
        self.console_picker_open = false;
        self.picker_settings_open = false;
        self.picker_return = None;
        self.connection_dialog_open = true;
        sound::set_waiting(true);
        sound::play(sound::Cue::Dialog);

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

    fn set_picker_settings(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.picker_settings_open == open {
            return;
        }

        self.picker_settings_open = open;
        self.view_generation = self.view_generation.wrapping_add(1);
        self.focus_workspace = true;
        sound::play(if open {
            sound::Cue::Confirm
        } else {
            sound::Cue::Back
        });
        cx.notify();
    }

    fn choose_console(&mut self, cx: &mut Context<Self>) {
        if self.launch.read(cx).is_busy() || self.files.read(cx).is_busy() {
            self.notice = Some("Finish the current operation before changing consoles".into());
            cx.notify();
            return;
        }

        self.activity = None;
        self.picker_return = Some(self.state != State::Paused);
        self.pause_connection(cx);
        self.console_picker_open = true;
        self.menu_open = true;
        self.focus_workspace = true;
        self.sync_monitor(cx);
        cx.notify();
    }

    /// Leaves the picker for the app it was opened from, reconnecting if it was connected
    fn leave_picker(&mut self, cx: &mut Context<Self>) {
        let Some(reconnect) = self.picker_return.take() else {
            return;
        };

        sound::play(sound::Cue::Back);
        if reconnect {
            let console = self.settings.console.clone();
            self.address
                .update(cx, |field, cx| field.set_text(&console, cx));
            self.connect(cx);
        } else {
            self.console_picker_open = false;
            self.view_generation = self.view_generation.wrapping_add(1);
            self.focus_workspace = true;
            self.sync_monitor(cx);
            cx.notify();
        }
    }

    fn pause_connection(&mut self, cx: &mut Context<Self>) {
        self.performance
            .update(cx, |view, cx| view.set_console(None, cx));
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
        self.connection_dialog_open = false;
        sound::set_waiting(false);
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

    /// Runs a bundled program behind the loading dialog; the Launch view keeps its details
    fn start_activity(&mut self, activity: Activity, bundled: Bundled, cx: &mut Context<Self>) {
        self.activity = Some(activity);
        self.start_operation(false, Some(bundled), cx);
        if !self.launch.read(cx).is_busy() {
            self.activity = None;
            self.select_tab(Tab::Launch, cx);
        }
    }

    fn start_run(&mut self, upload_only: bool, cx: &mut Context<Self>) {
        self.start_operation(upload_only, None, cx);
    }

    fn start_operation(
        &mut self,
        upload_only: bool,
        bundled: Option<Bundled>,
        cx: &mut Context<Self>,
    ) {
        let agent_update = matches!(bundled, Some(Bundled::AgentUpdate(_)));
        if self.installation_uncertain()
            || (agent_update && self.settings.agent_installation.is_some())
        {
            let message = "Check that the previous agent installer has finished on the console before starting another operation.";
            self.notice = Some(message.into());
            cx.notify();
            return;
        }

        if self.files.read(cx).is_busy() {
            self.launch.update(cx, |view, cx| {
                view.preparation_failed(
                    "Finish or cancel the file transfer before launching a program".into(),
                    cx,
                )
            });
            cx.notify();
            return;
        }

        if self.closing || self.launch.read(cx).is_busy() {
            return;
        }

        let console = if bundled.is_some() {
            self.settings.console.clone()
        } else {
            self.address.read(cx).text().trim().to_string()
        };

        if self.settings.agent_installation.as_ref() == Some(&console) {
            let message = "Check that the agent installer has finished on this console before launching another program.";
            self.notice = Some(message.into());
            cx.notify();
            return;
        }

        if console.is_empty() {
            self.launch.update(cx, |view, cx| {
                view.preparation_failed("Enter a console address".into(), cx)
            });
            return;
        }

        self.launch.update(cx, |view, cx| match &bundled {
            Some(Bundled::AgentUpdate(package)) => view.prepare_agent_update(package, cx),
            Some(Bundled::WiiMode(launcher)) => view.prepare_wii_mode(launcher, cx),
            None => view.prepare(upload_only, cx),
        });

        if !self.launch.read(cx).is_busy() {
            return;
        }

        if agent_update {
            self.agent_update_target = Some(console.clone());
            self.settings.agent_installation = Some(console.clone());

            if let Err(error) = self.settings.save() {
                self.settings.agent_installation = None;
                self.agent_update_target = None;
                self.launch.update(cx, |view, cx| {
                    view.preparation_failed(
                        "The agent update did not start because settings could not be saved. They are needed to recover from an interrupted install."
                            .into(),
                        cx,
                    )
                });

                self.notice = Some(format!(
                    "Could not save settings before the agent update: {error}"
                ));
                cx.notify();
                return;
            }
        }

        let elf = self.elf.read(cx).text().trim();
        self.pending_run = Some(PendingRun {
            console,
            elf: (bundled.is_none() && !elf.is_empty()).then(|| PathBuf::from(elf)),
        });

        self.notice = None;
        self.pause_connection(cx);
        let generation = self.connection.generation();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(8)).await;
            let _ = this.update(cx, |toolkit, cx| {
                if toolkit.connection.generation() == generation
                    && toolkit.pending_run.take().is_some()
                {
                    toolkit.launch.update(cx, |view, cx| {
                        view.preparation_failed(CLOSE_TIMED_OUT.into(), cx)
                    });

                    if toolkit.activity.take().is_some() {
                        toolkit.select_tab(Tab::Launch, cx);
                    }

                    if toolkit.agent_update_target.take().is_some() {
                        toolkit.settings.agent_installation = None;
                        toolkit.save_settings();
                    }
                }
            });
        })
        .detach();

        cx.notify();
    }

    pub fn request_close(&mut self, cx: &mut Context<Self>) {
        self.files.read(cx).cancel();
        if self.closing {
            return;
        }

        self.closing = true;
        sound::set_waiting(false);
        self.pending_run = None;
        self.notice = Some("Stopping capture before closing".into());

        self.receiver.stop();
        self.recorder.finish();

        let cleanup = self.launch.update(cx, |view, cx| view.shutdown(cx));
        cx.spawn(async move |_, cx| {
            cleanup.await;

            cx.background_executor()
                .spawn(async {
                    sound::shutdown();
                })
                .await;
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
            prompt: Some("Choose the program's ELF".into()),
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
                    toolkit.notice = Some(format!("The file picker could not open. {error}"));
                    cx.notify();
                });
            }
            _ => {}
        })
        .detach();
    }

    pub fn new(cx: &mut Context<Self>) -> Toolkit {
        let (settings, notice) = Settings::load();
        theme::set_reduced_motion(settings.reduced_motion);
        theme::set_text_size(settings.text_size);

        sound::set_enabled(settings.ui_sounds);
        sound::start();
        sound::play(sound::Cue::Startup);
        sound::set_waiting(false);

        let console = settings.console.clone();
        let (connection, mut updates) = Connection::start_paused(console.clone());
        let (sender, mut events) = unbounded();
        let store = Store::standard();
        let recorder = Arc::new(Recorder::new(store.root().to_path_buf(), &console));
        let receiver = Arc::new(LogService::new(
            data_directory().join("logs"),
            Arc::new(move |generation, event| {
                let _ = sender.unbounded_send((generation, event));
            }),
        ));
        let state = State::Paused;

        let address =
            cx.new(|cx| TextField::new(&console, "Console address", 210., true, cx).sunken());
        let elf = cx.new(|cx| {
            TextField::new(
                &settings.elf,
                "Choose the program's ELF to show source files and lines in crash reports",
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
            let page = Tab::from_key(&settings.tab).history_page();
            move |cx| {
                let mut view = HistoryView::new(store, console, cx);
                if let Some(page) = page {
                    view.set_page(page, cx);
                }
                view
            }
        });
        let memory = cx.new({
            let connection = connection.clone();
            |cx| MemoryView::new(connection, cx)
        });
        let files = cx.new(|cx| FilesView::new(connection.clone(), cx));
        let hardware = cx.new(|cx| HardwareView::new(connection.clone(), cx));
        let performance =
            cx.new(|cx| PerformanceView::new(connection.clone(), hardware.clone(), cx));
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
                let target = toolkit
                    .agent_update_target
                    .take()
                    .unwrap_or_else(|| toolkit.settings.console.clone());

                if *success {
                    toolkit.settings.agent_installation = None;
                    toolkit.save_settings();
                    toolkit.pending_agent_build = Some((target.clone(), build_id.clone()));
                    toolkit.activity = Some(Activity::AwaitingReset);
                } else {
                    toolkit.activity = None;
                    toolkit.select_tab(Tab::Launch, cx);
                    toolkit.notice = Some(AGENT_UPDATE_UNCONFIRMED.into());
                }

                toolkit
                    .address
                    .update(cx, |field, cx| field.set_text(&target, cx));
                toolkit.connect(cx);
                cx.notify();
            }
            LaunchEvent::RequestStart => toolkit.start_run(false, cx),
            LaunchEvent::RequestUpload => toolkit.start_run(true, cx),
            LaunchEvent::CancelPreparation => {
                toolkit.pending_run = None;
                toolkit.activity = None;

                if toolkit.state == State::Paused && !toolkit.console_picker_open {
                    toolkit.connect(cx);
                }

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

                if toolkit.activity == Some(Activity::StartingWiiMode) {
                    toolkit.activity = None;
                    if !toolkit.launch.read(cx).matched() {
                        toolkit.select_tab(Tab::Launch, cx);
                        toolkit.notice = Some(WII_MODE_FAILED.into());
                    }
                }

                if toolkit.state == State::Paused && !toolkit.console_picker_open {
                    toolkit.connect(cx);
                }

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

            toolkit.launch.update(cx, |launch, cx| launch.shutdown(cx))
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
        let preferences_scroll = ScrollHandle::new();
        let picker_scroll = ScrollHandle::new();

        Toolkit {
            overview_scrollbar: Scrollbar::new(Scrolled::Area(overview_scroll.clone())),
            overview_scroll,
            preferences_scrollbar: Scrollbar::new(Scrolled::Area(preferences_scroll.clone())),
            preferences_scroll,
            picker_scrollbar: Scrollbar::new(Scrolled::Area(picker_scroll.clone())),
            picker_scroll,
            backdrop: cx.new(|_| system_ui::Backdrop::default()),
            focus: cx.focus_handle(),
            connection,
            receiver,
            recorder,
            store,
            state,
            lifetime_crashes: None,
            tab: Tab::from_key(&settings.tab),
            focus_workspace: false,
            inspect_tab: match Tab::from_key(&settings.tab) {
                tab @ (Tab::Memory | Tab::Monitor) => tab,
                _ => Tab::Memory,
            },
            history_tab: match Tab::from_key(&settings.tab) {
                tab if tab.area() == Tab::History => tab,
                _ => Tab::Crash,
            },
            launch_tab: if settings.tab == "runs" {
                Tab::Runs
            } else {
                Tab::Launch
            },
            menu_open: true,
            confirmation: None,
            connection_dialog_open: false,
            console_picker_open: true,
            picker_settings_open: false,
            picker_return: None,
            console_menu_open: false,
            console_menu_dismissed: None,
            activity: None,
            agent_settings: AgentPanel::Loading,
            agent_update: crate::agent_update::Package::load(),
            wii_mode: crate::wii_mode::launcher(),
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
            performance,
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
                toolkit.select_tab(Tab::Terminal, cx);
            });
        })
        .detach();
    }

    fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        match update {
            Update::State(state, error) => {
                let was_connected = matches!(self.state, State::Connected | State::Crashed);
                let connected = matches!(state, State::Connected | State::Crashed);

                if !self.console_picker_open
                    && matches!(state, State::Connecting | State::Disconnected)
                {
                    if !self.connection_dialog_open {
                        sound::play(sound::Cue::Dialog);
                    }
                    self.connection_dialog_open = true;
                }

                if connected {
                    self.connection_dialog_open = false;
                    if !was_connected {
                        let console = self.settings.console.clone();
                        self.settings.remember_console(&console);
                        self.save_settings();
                        sound::play(sound::Cue::Connected);
                    }
                }

                sound::set_waiting(
                    matches!(state, State::Connecting | State::Disconnected) && !self.closing,
                );
                self.state = state;
                if !connected {
                    if matches!(self.agent_settings, AgentPanel::Saving(_)) {
                        self.notice = Some("The connection closed before the agent confirmed the save. Check Settings after reconnecting.".into());
                    }
                    self.agent_settings = AgentPanel::Loading;
                } else if !was_connected && self.tab == Tab::Settings && !self.menu_open {
                    self.load_agent_settings();
                }

                match self.activity {
                    Some(Activity::AwaitingReset) if connected && self.can_restart() => {
                        self.activity = Some(Activity::Resetting {
                            lost: false,
                            update: true,
                        });
                        self.connection.send(Request::Restart);
                    }
                    Some(Activity::Resetting { update, .. })
                        if matches!(state, State::Connecting | State::Disconnected) =>
                    {
                        self.activity = Some(Activity::Resetting { lost: true, update });
                    }
                    Some(Activity::Resetting {
                        lost: true,
                        update: false,
                    }) if connected => self.activity = None,
                    _ => {}
                }

                if state == State::Paused {
                    if let Some(pending) = self.pending_run.take() {
                        self.launch.update(cx, |view, cx| {
                            view.execute(pending.console, pending.elf, cx)
                        });
                    }

                    if !self.console_picker_open && !self.launch.read(cx).is_busy() && !self.closing
                    {
                        self.connect(cx);
                    }
                }

                if state != State::Connecting || error.is_some() {
                    self.connection_error = error;
                }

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

                let performance_console = connected.then(|| self.settings.console.clone());
                self.performance
                    .update(cx, |view, cx| view.set_console(performance_console, cx));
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

                if self.activity
                    == Some(Activity::Resetting {
                        lost: true,
                        update: true,
                    })
                {
                    self.activity = None;
                    if self.pending_agent_build.is_some() {
                        let message = "The console reset, but it still runs the previous agent build. Reset it again from Dashboard, or retry the update.";
                        self.notice = Some(message.into());
                    }
                }

                self.agent = Some((name, version));
            }
            Update::PoweringOff => {
                self.receiver.stop();
                self.recorder.finish();
                self.settings.auto_connect = false;
                self.save_settings();
                self.notice =
                    Some("Power off requested. Waiting for the console to power on again.".into());
            }
            Update::Restarting => {
                if self.activity.is_none() {
                    self.notice = Some("Console restart requested".into());
                }
            }
            Update::ForceRestartUnsupported => {
                self.activity = None;
                self.notice =
                    Some("Force restart needs a newer agent. Update it from the Dashboard.".into());
            }
            Update::Regions(regions) => {
                self.regions = Some(regions.clone());
                self.memory
                    .update(cx, |memory, cx| memory.set_regions(regions, cx));
            }
            Update::AgentSettings(result) => {
                self.agent_settings = match result {
                    Ok(settings) => AgentPanel::Ready(settings),
                    Err(error) => AgentPanel::Failed(error),
                };
            }
            Update::SdList { id, result } => self
                .files
                .update(cx, |files, cx| files.show(id, result, cx)),
            Update::SdDownload(result) => self
                .files
                .update(cx, |files, cx| files.transfer_update(result, cx)),
            Update::SdUpload(result) => self
                .files
                .update(cx, |files, cx| files.upload_update(result, cx)),
            Update::SdChange(result) => self
                .files
                .update(cx, |files, cx| files.change_update(result, cx)),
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
            Update::BspRestore { id, result } => self
                .hardware
                .update(cx, |view, cx| view.restore_reply(id, result, cx)),
            Update::BspLedStatus { id, result } => self
                .hardware
                .update(cx, |view, cx| view.pulse_status(id, result, cx)),
            Update::CpuTimes {
                id,
                received,
                result,
            } => self
                .performance
                .update(cx, |view, cx| view.cpu_reply(id, received, result, cx)),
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
            State::Connected => ("Connected", theme::online()),
            State::Crashed => ("The console crashed", theme::nose()),
            State::Disconnected => ("Reconnecting", theme::value()),
            State::Paused => ("Disconnected", theme::muted()),
        }
    }

    fn console_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let intro = "Connect to a console to open the toolkit. Your Wii U must be on with the agent running.";
        let empty = "Consoles you have connected to are listed here.";

        let content = div()
            .id("console-picker")
            .size_full()
            .track_scroll(&self.picker_scroll)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .gap_5()
            .py_6()
            .child(
                div()
                    .w_full()
                    .max_w(px(640.))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_4()
                                    .when(self.picker_return.is_some(), |row| {
                                        row.child(button("console-picker-back", "Back").on_click(
                                            cx.listener(|view, _, _, cx| view.leave_picker(cx)),
                                        ))
                                    })
                                    .child(
                                        div()
                                            .text_size(px(theme::PAGE_TITLE_SIZE))
                                            .text_color(theme::heading())
                                            .child("Choose your Wii U"),
                                    ),
                            )
                            .child(button("console-picker-settings", "Settings").on_click(
                                cx.listener(|view, _, _, cx| view.set_picker_settings(true, cx)),
                            )),
                    )
                    .child(div().text_color(theme::muted()).child(intro))
                    .child(
                        crate::widgets::panel("Console address").child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap_3()
                                .child(self.address.clone())
                                .child(
                                    primary_button("console-picker-connect", "Connect")
                                        .on_click(cx.listener(|view, _, _, cx| view.connect(cx))),
                                ),
                        ),
                    )
                    .child(
                        crate::widgets::panel("Recent consoles")
                            .when(self.settings.recent_consoles.is_empty(), |panel| {
                                panel.child(div().text_color(theme::muted()).child(empty))
                            })
                            .children(self.settings.recent_consoles.iter().enumerate().map(
                                |(index, console)| {
                                    let target = console.clone();
                                    button(("recent-console", index), console.clone()).on_click(
                                        cx.listener(move |view, _, _, cx| {
                                            view.address.update(cx, |field, cx| {
                                                field.set_text(&target, cx)
                                            });
                                            view.connect(cx);
                                        }),
                                    )
                                },
                            )),
                    ),
            );

        div()
            .relative()
            .size_full()
            .child(content)
            .child(self.picker_scrollbar.element())
    }

    /// The loading dialog's title, status line and guidance for what the console is doing
    fn dialog_text(&self, cx: &mut Context<Self>) -> (&'static str, &'static str, &'static str) {
        let retrying = self.connection_error.is_some();
        match self.activity {
            Some(Activity::InstallingAgent) => (
                "Updating the agent",
                match self.launch.read(cx).stage() {
                    Some(runner::Stage::Uploading) => "Sending the installer…",
                    Some(runner::Stage::Waiting) => "Installing the update…",
                    _ => "Preparing the installer…",
                },
                "The installer replaces the Aroma setup module and checks the new copy. Do not power off your Wii U.",
            ),
            Some(Activity::AwaitingReset) => (
                "Updating the agent",
                "Installed. Reconnecting to reset your Wii U…",
                "The reset starts the new agent. Do not power off your Wii U.",
            ),
            Some(Activity::Resetting { update: true, .. }) => (
                "Updating the agent",
                "Resetting your Wii U…",
                "The new agent starts when your Wii U has restarted. This can take a minute.",
            ),
            Some(Activity::Resetting { update: false, .. }) => (
                "Resetting the console",
                "Resetting your Wii U…",
                "Reconnecting once the agent is running again.",
            ),
            Some(Activity::StartingWiiMode) => (
                "Starting Wii Mode",
                "Sending the launcher…",
                "The vWii System Menu opens on the TV. The connection drops because the agent does not run in Wii Mode.",
            ),
            None if retrying => (
                "Connecting to the console",
                "Waiting for your Wii U…",
                "Check that your Wii U is on, the agent is running, and both devices are on the same network. Still trying to connect.",
            ),
            None => (
                "Connecting to the console",
                "Connecting to your Wii U…",
                "Keep your Wii U on with the agent running. Retrying until connected.",
            ),
        }
    }

    fn connection_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let indicator = div()
            .relative()
            .size(px(64.))
            .children((0_u32..8).map(|index| {
                let angle = index as f32 * std::f32::consts::TAU / 8.;
                let dot = div()
                    .absolute()
                    .left(px(27. + angle.sin() * 24.))
                    .top(px(27. - angle.cos() * 24.))
                    .size(px(10.))
                    .rounded_full()
                    .bg(theme::cat());
                if theme::reduced_motion() {
                    dot.opacity(0.35 + index as f32 * 0.08).into_any_element()
                } else {
                    dot.with_animation(
                        ("connection-dot", index),
                        Animation::new(Duration::from_millis(1200)).repeat(),
                        move |dot, progress| {
                            let phase = (progress - index as f32 / 8.).rem_euclid(1.);
                            dot.opacity(0.18 + 0.82 * (1. - phase).powi(3))
                        },
                    )
                    .into_any_element()
                }
            }));

        let (title, status, guidance) = self.dialog_text(cx);
        // A program run on the console cannot be abandoned from here; waiting for a connection can
        let can_leave = !matches!(
            self.activity,
            Some(Activity::InstallingAgent | Activity::StartingWiiMode)
        );
        let offline = button("connection-change-console", "Choose another console")
            .border_color(theme::heading())
            .flex_1()
            .h(px(54.))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|view, _, _, cx| {
                view.choose_console(cx);
                sound::play(sound::Cue::Back);
            }));

        let dialog = div()
            .w(px(620.))
            .max_w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_5()
            .p_8()
            .rounded(px(theme::LARGE_RADIUS))
            .bg(theme::dialog_surface())
            .border_1()
            .border_color(theme::panel())
            .shadow_2xl()
            .child(
                div()
                    .text_size(px(27.))
                    .text_color(theme::title())
                    .child(title),
            )
            .child(indicator)
            .child(div().text_size(px(18.)).text_center().child(status))
            .child(
                div()
                    .text_color(theme::heading())
                    .child(self.settings.console.clone()),
            )
            .child(
                div()
                    .text_center()
                    .text_color(theme::muted())
                    .child(guidance),
            )
            .when(can_leave, |dialog| {
                dialog.child(div().flex().w_full().gap_4().child(offline))
            });

        let dialog = if theme::reduced_motion() {
            dialog.into_any_element()
        } else {
            dialog
                .with_animation(
                    ("connection-dialog", self.connection.generation()),
                    Animation::new(theme::MOTION).with_easing(theme::ease),
                    |element, progress| {
                        element
                            .opacity(progress)
                            .relative()
                            .top(px((1. - progress) * 16.))
                    },
                )
                .into_any_element()
        };

        curtain(
            "connection-curtain",
            ("connection-backdrop", self.connection.generation()),
            dialog,
        )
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
            .rounded(px(theme::LARGE_RADIUS))
            .bg(theme::dialog_surface())
            .border_1()
            .border_color(theme::panel())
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
                            .h(px(58.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(22.))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.confirmation = None;
                                sound::play(sound::Cue::Confirm);
                                if (view.can_restart() || action == Confirmation::InstallerFinished)
                                    && !view.launch.read(cx).is_busy()
                                    && !view.files.read(cx).is_busy()
                                    && !view.closing
                                {
                                    match action {
                                        Confirmation::InstallerFinished => {
                                            view.settings.agent_installation = None;
                                            view.save_settings();
                                            view.notice = Some(POWER_CONTROLS_UNLOCKED.into());
                                        }
                                        Confirmation::Reset => {
                                            view.activity = Some(Activity::Resetting {
                                                lost: false,
                                                update: false,
                                            });
                                            view.connection.send(Request::Restart)
                                        }
                                        Confirmation::ForceRestart => {
                                            view.activity = Some(Activity::Resetting {
                                                lost: false,
                                                update: false,
                                            });
                                            view.connection.send(Request::ForceRestart)
                                        }
                                        Confirmation::PowerOff => {
                                            view.connection.send(Request::PowerOff)
                                        }
                                        Confirmation::UpdateAgent => {
                                            if let Ok(package) = view.agent_update.clone() {
                                                if let Err(error) = package.verify() {
                                                    view.notice = Some(error);
                                                } else {
                                                    view.start_activity(
                                                        Activity::InstallingAgent,
                                                        Bundled::AgentUpdate(package),
                                                        cx,
                                                    );
                                                }
                                            }
                                        }
                                        Confirmation::WiiMode => {
                                            if let Ok(launcher) = view.wii_mode.clone() {
                                                view.start_activity(
                                                    Activity::StartingWiiMode,
                                                    Bundled::WiiMode(launcher),
                                                    cx,
                                                );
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

        let dialog = if theme::reduced_motion() {
            dialog.into_any_element()
        } else {
            dialog
                .with_animation(
                    "restart-dialog",
                    Animation::new(theme::MOTION).with_easing(theme::ease),
                    |element, progress| {
                        element
                            .opacity(progress)
                            .relative()
                            .top(px((1. - progress) * 18.))
                    },
                )
                .into_any_element()
        };

        curtain("restart-curtain", "restart-backdrop", dialog)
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
                        view.notice = Some(match result {
                            Ok(Err(error)) => format!("The folder picker could not open: {error}"),
                            _ => "The folder picker closed unexpectedly".into(),
                        });
                        cx.notify();
                    });
                    return;
                }
            };

            let Some(source) = paths.into_iter().next() else {
                return;
            };

            let result = cx
                .background_executor()
                .spawn(async move { system_assets::import_from(&source) })
                .await;

            let _ = this.update(cx, |view, cx| {
                view.notice = Some(match result {
                    Ok(report) => format!(
                        "Imported {} files ({} were already there). \
                         New sounds play now. Restart the toolkit to use an imported font.",
                        report.imported.len(),
                        report.unchanged.len()
                    ),
                    Err(error) => format!("Could not import the font and sounds. {error}"),
                });

                cx.notify();
            });
        })
        .detach();
    }

    fn symbols_bar(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_3()
            .min_w_0()
            .child(
                div()
                    .text_size(px(theme::small_size()))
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
        let (state, tint) = self.state_title();
        let state = if self.launch.read(cx).is_busy() {
            "Run active"
        } else {
            state
        };

        div()
            .flex()
            .items_center()
            .gap_3()
            .min_w_0()
            .flex_none()
            .min_h(px(76.))
            .px_6()
            .py_3()
            .rounded_b(px(theme::LARGE_RADIUS))
            .bg(theme::header_surface())
            .shadow_md()
            .text_color(gpui::white())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(system_ui::icon_tinted(
                        if self.menu_open { 0 } else { self.tab.icon() },
                        32.,
                        gpui::rgb(0xffffff),
                    ))
                    .child(div().text_size(px(25.)).child(if self.menu_open {
                        "Cafe Debug"
                    } else {
                        self.tab.title()
                    })),
            )
            .when(!self.console_picker_open, |bar| {
                bar.child(
                    div()
                        .relative()
                        .flex_none()
                        .child(
                            button_with(
                                "console-connection",
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .whitespace_nowrap()
                                    .child(div().flex_none().size(px(9.)).rounded_full().bg(tint))
                                    .child(div().flex_none().child(state))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .text_color(theme::muted())
                                            .child(self.settings.console.clone()),
                                    ),
                            )
                            .pressed(self.console_menu_open)
                            .max_w(px(360.))
                            .overflow_hidden()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|view, event: &gpui::MouseDownEvent, _, cx| {
                                    if view.console_menu_dismissed.take() == Some(event.position) {
                                        return;
                                    }

                                    view.console_menu_open = !view.console_menu_open;
                                    sound::play(if view.console_menu_open {
                                        sound::Cue::Dialog
                                    } else {
                                        sound::Cue::Back
                                    });

                                    cx.notify();
                                }),
                            ),
                        )
                        .when(self.console_menu_open, |pill| {
                            pill.child(
                                div().absolute().top_full().right_0().child(deferred(
                                    anchored()
                                        .anchor(Corner::TopRight)
                                        .snap_to_window_with_margin(px(8.))
                                        .child(crate::widgets::reveal(
                                            "console-menu-reveal",
                                            self.console_menu(cx),
                                        )),
                                )),
                            )
                        }),
                )
            })
    }

    /// The list that opens under the header's console button: switch to a recent console, choose
    /// another or disconnect
    fn console_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (state, tint) = self.state_title();
        let busy = self.launch.read(cx).is_busy() || self.files.read(cx).is_busy();
        let connected = self.state != State::Paused;
        let item = |id: gpui::ElementId, label: String| {
            div()
                .id(id)
                .flex()
                .items_center()
                .min_h(px(36.))
                .px_3()
                .rounded(px(theme::INNER_RADIUS))
                .text_color(theme::text())
                .when(busy, |item| item.opacity(0.45))
                .when(!busy, |item| {
                    item.cursor_pointer()
                        .hover(|style| style.bg(theme::panel_hover()).text_color(theme::ink()))
                })
                .child(label)
        };

        let recent = self
            .settings
            .recent_consoles
            .iter()
            .filter(|console| **console != self.settings.console)
            .cloned()
            .enumerate()
            .map(|(index, console)| {
                item(
                    ("console-menu-recent", index).into(),
                    format!("Switch to {console}"),
                )
                .when(!busy, |item| {
                    item.on_click(cx.listener(move |view, _, _, cx| {
                        view.console_menu_open = false;
                        view.address
                            .update(cx, |field, cx| field.set_text(&console, cx));
                        view.connect(cx);
                    }))
                })
            })
            .collect::<Vec<_>>();
        let has_recent = !recent.is_empty();

        div()
            .id("console-menu")
            .occlude()
            .mt_2()
            .w(px(300.))
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded(px(theme::PANEL_RADIUS))
            .bg(theme::dialog_surface())
            .border_1()
            .border_color(theme::border())
            .shadow_xl()
            .text_color(theme::text())
            .on_mouse_down_out(cx.listener(|view, event: &gpui::MouseDownEvent, _, cx| {
                view.console_menu_open = false;
                view.console_menu_dismissed = Some(event.position);
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .child(div().flex_none().size(px(10.)).rounded_full().bg(tint))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(
                                div()
                                    .text_color(theme::title())
                                    .child(self.settings.console.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(theme::small_size()))
                                    .text_color(theme::muted())
                                    .child(state),
                            ),
                    ),
            )
            .child(div().h(px(1.)).mx_2().bg(theme::border()))
            .children(recent)
            .when(has_recent, |menu| {
                menu.child(div().h(px(1.)).mx_2().bg(theme::border()))
            })
            .child(
                item("console-menu-change".into(), "Change console…".into()).when(!busy, |item| {
                    item.on_click(cx.listener(|view, _, _, cx| {
                        view.console_menu_open = false;
                        view.choose_console(cx);
                    }))
                }),
            )
            .child(
                item(
                    "console-menu-connection".into(),
                    if connected { "Disconnect" } else { "Connect" }.into(),
                )
                .when(!busy, |item| {
                    item.on_click(cx.listener(move |view, _, _, cx| {
                        view.console_menu_open = false;
                        if connected {
                            view.pause_connection(cx);
                        } else {
                            view.connect(cx);
                        }
                    }))
                }),
            )
            .child(
                div()
                    .id("console-menu-dashboard")
                    .flex()
                    .items_center()
                    .min_h(px(36.))
                    .px_3()
                    .rounded(px(theme::INNER_RADIUS))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::panel_hover()).text_color(theme::ink()))
                    .child("Open dashboard")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.console_menu_open = false;
                        view.select_tab(Tab::Dashboard, cx);
                        view.focus.focus(window);
                    })),
            )
    }

    fn show_menu(&mut self, cx: &mut Context<Self>) {
        if !self.menu_open {
            self.menu_open = true;
            self.focus_workspace = true;
            self.view_generation = self.view_generation.wrapping_add(1);
            sound::play(sound::Cue::Back);
            self.sync_monitor(cx);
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
                    .text_size(px(theme::TITLE_SIZE))
                    .text_color(theme::heading())
                    .child("Choose a workspace"),
            )
            .children(TABS.chunks(3).enumerate().map(|(row, tabs)| {
                div()
                    .flex()
                    .gap(px(gap))
                    .children(
                        tabs.iter()
                            .enumerate()
                            .map(|(column, (tab, name, description))| {
                                let index = row * 3 + column;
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
                                                .rounded(px(theme::LARGE_RADIUS))
                                                .border_2()
                                                .border_color(theme::border())
                                                .group_hover("channel", |style| {
                                                    style.border_color(theme::cat()).shadow_md()
                                                })
                                                .bg(theme::control_surface())
                                                .shadow(theme::control_shadow())
                                                .child(system_ui::icon(
                                                    tab.icon(),
                                                    tile_size * 0.56,
                                                )),
                                        )
                                        .child(div().text_size(px(theme::body_size())).child(*name))
                                        .hover(|style| {
                                            style
                                                .text_color(theme::heading())
                                                .bg(theme::panel_hover())
                                                .rounded(px(theme::LARGE_RADIUS))
                                        })
                                        .tooltip(crate::widgets::tooltip(*description))
                                        .on_hover(|hovered, _, _| {
                                            if *hovered {
                                                sound::play(sound::Cue::Navigate);
                                            }
                                        })
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.select_area(tab, cx)
                                        }))
                                        .into_any_element()
                                }
                            }),
                    )
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .when(!self.settings.launch.program.is_empty(), |row| {
                        let name = std::path::Path::new(&self.settings.launch.program)
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "Last program".into());
                        row.child(
                            button("resume-program", format!("Continue: {name}")).on_click(
                                cx.listener(|view, _, _, cx| view.select_tab(Tab::Launch, cx)),
                            ),
                        )
                    })
                    .child(
                        button("home-sessions", "Recorded sessions").on_click(
                            cx.listener(|view, _, _, cx| view.select_tab(Tab::History, cx)),
                        ),
                    ),
            )
    }

    fn bottom_bar() -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap_2()
            .min_h(px(76.))
            .py_2()
            .px_4()
            .border_t_1()
            .border_color(theme::border())
            .bg(gpui::Hsla::from(theme::panel()).opacity(0.96))
    }

    /// The bottom bar of Settings opened from the console picker: Back where Home sits, and no dock
    /// since nothing is connected
    fn picker_settings_bar(&self, cx: &mut Context<Self>) -> Div {
        Self::bottom_bar()
            .child(
                button("picker-settings-back", "Back")
                    .on_click(cx.listener(|view, _, _, cx| view.set_picker_settings(false, cx))),
            )
            .child(button("picker-settings-settings", "Settings").pressed(true))
    }

    fn system_bar(&self, compact: bool, cx: &mut Context<Self>) -> Div {
        Self::bottom_bar()
            .child(
                button("system-home", "Home")
                    .pressed(self.menu_open)
                    .on_click(cx.listener(|view, _, _, cx| view.show_menu(cx))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(
                        TABS.iter()
                            .enumerate()
                            .map(|(index, (tab, label, description))| {
                                let tab = *tab;
                                let selected = !self.menu_open && self.tab.area() == tab;
                                div()
                                    .id(("system-shortcut", index))
                                    .cursor_pointer()
                                    .w(px(if compact { 72. } else { 96. }))
                                    .min_h(px(56.))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap_1()
                                    .rounded(px(theme::PANEL_RADIUS))
                                    .border_2()
                                    .border_color(if selected {
                                        theme::heading()
                                    } else {
                                        gpui::rgba(0x00000000)
                                    })
                                    .when(selected, |tile| tile.bg(theme::panel_hover()))
                                    .hover(|style| style.bg(theme::panel_hover()))
                                    .text_size(px(12.))
                                    .text_color(if selected {
                                        theme::heading()
                                    } else {
                                        theme::text()
                                    })
                                    .tooltip(crate::widgets::tooltip(format!(
                                        "{description} (Ctrl+{})",
                                        index + 1
                                    )))
                                    .child(system_ui::icon(tab.icon(), 25.))
                                    .child(*label)
                                    .on_hover(|hovered, _, _| {
                                        if *hovered {
                                            sound::play(sound::Cue::Navigate);
                                        }
                                    })
                                    .on_click(
                                        cx.listener(move |view, _, _, cx| {
                                            view.select_area(tab, cx)
                                        }),
                                    )
                            }),
                    ),
            )
            .child(
                button("system-settings", "Settings")
                    .pressed(!self.menu_open && self.tab == Tab::Settings)
                    .tooltip(crate::widgets::tooltip(
                        "Appearance, audio and folders (Ctrl+,)",
                    ))
                    .on_click(cx.listener(|view, _, _, cx| view.select_tab(Tab::Settings, cx))),
            )
    }

    fn workspace_tabs(&self, cx: &mut Context<Self>) -> Div {
        let tabs = self.tab.subviews();
        div()
            .flex()
            .child(segments().children(tabs.iter().map(|(tab, label)| {
                let tab = *tab;
                segment(tab.key(), *label, self.tab == tab)
                    .min_h(px(32.))
                    .px_5()
                    .on_click(cx.listener(move |view, _, _, cx| view.select_tab(tab, cx)))
            })))
    }

    fn choose_folder(&mut self, results: bool, cx: &mut Context<Self>) {
        let choice = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                if results {
                    "Choose the run results folder to browse"
                } else {
                    "Choose the folder for new run results"
                }
                .into(),
            ),
        });

        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = choice.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |view, cx| {
                    if results {
                        view.runs
                            .update(cx, |runs, cx| runs.set_directory(path, cx));
                    } else {
                        view.launch
                            .update(cx, |launch, cx| launch.set_output_root(path, cx));
                    }

                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn folder_setting(
        label: &'static str,
        path: &std::path::Path,
        action: impl IntoElement,
    ) -> Div {
        let path = path.display().to_string();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .py_2()
            .child(
                div()
                    .flex_1()
                    .min_w(px(240.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_color(theme::text()).child(label))
                    .child(
                        div()
                            .id(label)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(theme::small_size()))
                            .text_color(theme::muted())
                            .tooltip(crate::widgets::tooltip(path.clone()))
                            .child(path),
                    ),
            )
            .child(action)
    }

    fn load_agent_settings(&mut self) {
        if matches!(self.state, State::Connected | State::Crashed) {
            self.agent_settings = AgentPanel::Loading;
            self.connection.send(Request::AgentSettings(None));
        }
    }

    fn agent_panel(&self, cx: &mut Context<Self>) -> Div {
        let panel = crate::widgets::panel("Agent").gap_4();
        let hint = div()
            .text_size(px(theme::small_size()))
            .text_color(theme::muted());
        if !matches!(self.state, State::Connected | State::Crashed) {
            return panel.child(hint.child("Connect to a console to change its agent settings."));
        }
        let settings =
            match &self.agent_settings {
                AgentPanel::Loading => {
                    return panel.child(hint.child("Reading settings from the SD card..."));
                }
                AgentPanel::Failed(error) => {
                    return panel.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(
                                hint.flex_1()
                                    .min_w_0()
                                    .text_color(theme::nose())
                                    .child(error.clone()),
                            )
                            .child(button("reload-agent-settings", "Reload").on_click(
                                cx.listener(|view, _, _, cx| {
                                    view.load_agent_settings();
                                    cx.notify();
                                }),
                            )),
                    );
                }
                AgentPanel::Ready(settings) | AgentPanel::Saving(settings) => *settings,
            };
        let saving = matches!(self.agent_settings, AgentPanel::Saving(_));
        let rows = [
            (
                Feature::Handler,
                "agent-handler",
                "Crash handler",
                "Capture program crashes and send a report to the PC.",
                settings.handler,
            ),
            (
                Feature::Screen,
                "agent-screen",
                "Crash screen",
                if settings.handler {
                    "Show the report on the TV and GamePad."
                } else {
                    "Turn on the crash handler to use the crash screen."
                },
                settings.screen,
            ),
            (
                Feature::Led,
                "agent-led",
                "Crash LED",
                if settings.handler {
                    "Flash the LED blue and red after a crash."
                } else {
                    "Only the IOSU fault screen can trigger the LED while the handler is off."
                },
                settings.led,
            ),
            (
                Feature::Loading,
                "agent-loading",
                "Verbose loading screens",
                "Show the system log while switching programs.",
                settings.loading,
            ),
        ];
        panel
            .child(hint.child(if saving {
                "Saving to the SD card..."
            } else {
                "Settings are saved on the SD card. Changes take effect the next time the agent starts."
            }))
            .children(
                rows.into_iter()
                    .map(|(feature, id, label, description, on)| {
                        let available = feature != Feature::Screen || settings.handler;
                        div()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(label)
                                    .child(
                                        div()
                                            .text_size(px(theme::small_size()))
                                            .text_color(theme::muted())
                                            .child(description),
                                    ),
                            )
                            .child(crate::widgets::switch(
                                id,
                                on,
                                available && !saving,
                                cx.listener(move |view, _, _, cx| {
                                    if let AgentPanel::Ready(settings) = view.agent_settings {
                                        view.agent_settings = AgentPanel::Saving(settings);
                                        view.connection
                                            .send(Request::AgentSettings(Some((feature, !on))));
                                        sound::play(sound::Cue::Confirm);
                                        cx.notify();
                                    }
                                }),
                            ))
                    }),
            )
    }

    fn preferences(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let appearance_row =
            div()
                .flex()
                .items_center()
                .gap_4()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child("Theme")
                        .child(
                            div()
                                .text_size(px(theme::small_size()))
                                .text_color(theme::muted())
                                .child("System follows your desktop's light or dark setting."),
                        ),
                )
                .child(crate::widgets::segments().children(
                    theme::Appearance::ALL.into_iter().map(|appearance| {
                        let selected = self.settings.appearance == appearance;
                        crate::widgets::segment(
                            ("system-appearance", appearance as usize),
                            appearance.label(),
                            selected,
                        )
                        .when(!selected, |segment| {
                            segment.on_click(cx.listener(move |view, _, window, cx| {
                                view.settings.appearance = appearance;
                                sound::play(sound::Cue::Confirm);
                                view.save_settings();
                                window.refresh();
                                cx.notify();
                            }))
                        })
                    }),
                ));

        let text_size_row = div()
            .flex()
            .items_center()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child("Text size")
                    .child(
                        div()
                            .text_size(px(theme::small_size()))
                            .text_color(theme::muted())
                            .child("Body text, labels and descriptions. Titles and data keep their size."),
                    ),
            )
            .child(crate::widgets::segments().children(
                theme::TextSize::ALL.into_iter().map(|size| {
                    let selected = self.settings.text_size == size;
                    crate::widgets::segment(("system-text-size", size as usize), size.label(), selected)
                        .when(!selected, |segment| {
                            segment.on_click(cx.listener(move |view, _, window, cx| {
                                view.settings.text_size = size;
                                theme::set_text_size(size);
                                sound::play(sound::Cue::Confirm);
                                view.save_settings();
                                window.refresh();
                                cx.notify();
                            }))
                        })
                }),
            ));

        let accent_row = div()
            .flex()
            .items_center()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child("Accent colour")
                    .child(
                        div()
                            .text_size(px(theme::small_size()))
                            .text_color(theme::muted())
                            .child(
                                "Used for selection, headings and the main action of each view.",
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_2()
                    .children(theme::Accent::ALL.into_iter().map(|accent| {
                        let selected = self.settings.accent == accent;
                        div()
                            .id(("system-accent", accent as usize))
                            .size(px(30.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .border_2()
                            .border_color(if selected {
                                theme::title()
                            } else {
                                gpui::transparent_black().into()
                            })
                            .child(
                                div()
                                    .size(px(20.))
                                    .rounded_full()
                                    .bg(accent.swatch())
                                    .shadow(theme::control_shadow()),
                            )
                            .tooltip(crate::widgets::tooltip(accent.label()))
                            .when(!selected, |swatch| {
                                swatch
                                    .cursor_pointer()
                                    .hover(|style| style.border_color(theme::border()))
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.settings.accent = accent;
                                        sound::play(sound::Cue::Confirm);
                                        view.save_settings();
                                        window.refresh();
                                        cx.notify();
                                    }))
                            })
                    })),
            );

        let sound_row = div()
            .flex()
            .items_center()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child("Interface sounds")
                    .child(
                        div()
                            .text_size(px(theme::small_size()))
                            .text_color(theme::muted())
                            .child("Sounds for navigation, actions and connection status."),
                    ),
            )
            .child(crate::widgets::switch(
                "system-sound",
                sound::enabled(),
                true,
                cx.listener(|view, _, _, cx| {
                    view.settings.ui_sounds = !view.settings.ui_sounds;
                    sound::set_enabled(view.settings.ui_sounds);
                    sound::play(sound::Cue::Confirm);
                    view.save_settings();
                    cx.notify();
                }),
            ));

        let motion_row = div()
            .flex()
            .items_center()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child("Animations")
                    .child(
                        div()
                            .text_size(px(theme::small_size()))
                            .text_color(theme::muted())
                            .child("Turn off movement and use a static connection indicator."),
                    ),
            )
            .child(crate::widgets::switch(
                "system-motion",
                !self.settings.reduced_motion,
                true,
                cx.listener(|view, _, _, cx| {
                    view.settings.reduced_motion = !view.settings.reduced_motion;
                    theme::set_reduced_motion(view.settings.reduced_motion);
                    sound::play(sound::Cue::Confirm);
                    view.save_settings();
                    cx.notify();
                }),
            ));

        let no_audio = "No audio output is available. Check your system sound settings.";
        let assets_hint = "Choose a folder that holds CafeStd.ttf or Wii U menu sounds. An imported font takes effect after you restart the toolkit.";

        let column = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .pb_4()
            .child(
                crate::widgets::panel("Appearance")
                    .gap_4()
                    .child(appearance_row)
                    .child(text_size_row)
                    .child(accent_row),
            )
            .child(
                crate::widgets::panel("Sound and motion")
                    .gap_4()
                    .child(sound_row)
                    .child(motion_row),
            )
            .child(self.agent_panel(cx))
            .child(
                crate::widgets::panel("Wii U assets")
                    .gap_4()
                    .child(
                        div()
                            .text_color(theme::muted())
                            .child(if theme::system_font_loaded() {
                                "Wii U system font loaded"
                            } else {
                                "Using the bundled interface font"
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(theme::small_size()))
                            .text_color(theme::muted())
                            .child(if sound::playback_available() {
                                sound::source_status()
                            } else {
                                no_audio.into()
                            }),
                    )
                    .child(
                        div().flex().child(
                            button("import-system-assets", "Import font and sounds")
                                .on_click(cx.listener(|view, _, _, cx| view.import_assets(cx))),
                        ),
                    )
                    .child(
                        div()
                            .text_size(px(theme::small_size()))
                            .text_color(theme::muted())
                            .child(assets_hint),
                    ),
            )
            .child(
                crate::widgets::panel("Folders")
                    .gap_4()
                    .child(Self::folder_setting(
                        "Save new run results in",
                        &self.settings.launch.output_root,
                        button("choose-run-output", "Change")
                            .on_click(cx.listener(|view, _, _, cx| view.choose_folder(false, cx))),
                    ))
                    .child(Self::folder_setting(
                        "Browse run results in",
                        &self.settings.runs_directory,
                        button("choose-saved-results", "Change")
                            .on_click(cx.listener(|view, _, _, cx| view.choose_folder(true, cx))),
                    ))
                    .child(Self::folder_setting(
                        "Recorded sessions",
                        self.store.root(),
                        button("show-recordings", "Show folder").on_click(
                            cx.listener(|view, _, _, cx| cx.reveal_path(view.store.root())),
                        ),
                    )),
            );

        let content = div()
            .id("toolkit-preferences")
            .size_full()
            .track_scroll(&self.preferences_scroll)
            .overflow_y_scroll()
            .pr_4()
            .child(column);

        div()
            .relative()
            .size_full()
            .child(content)
            .child(self.preferences_scrollbar.element())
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

    /// A row of dashboard panels that wraps into one column when the window is narrow
    fn columns() -> Div {
        div().flex().flex_wrap().gap_4()
    }

    fn connection_panel(&self, cx: &mut Context<Self>) -> Div {
        let (state, tint) = self.state_title();
        let busy = self.launch.read(cx).is_busy();
        let connected = self.state != State::Paused;
        let change = button("dashboard-change-console", "Change console");
        let toggle = if connected {
            button("dashboard-connection", "Disconnect")
        } else {
            primary_button("dashboard-connection", "Connect")
        };

        crate::widgets::panel("Console")
            .flex_1()
            .min_w(px(DASHBOARD_COLUMN))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().flex_none().size(px(12.)).rounded_full().bg(tint))
                    .child(
                        div()
                            .text_size(px(theme::body_size() + 6.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::title())
                            .child(self.settings.console.clone()),
                    )
                    .child(div().text_color(theme::muted()).child(state)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(if busy {
                        dimmed(change).tooltip(crate::widgets::tooltip(
                            "Finish the active run before changing consoles.",
                        ))
                    } else {
                        change.on_click(cx.listener(|view, _, _, cx| view.choose_console(cx)))
                    })
                    .child(if busy {
                        dimmed(toggle)
                    } else if connected {
                        toggle.on_click(cx.listener(|view, _, _, cx| view.pause_connection(cx)))
                    } else {
                        toggle.on_click(cx.listener(|view, _, _, cx| view.connect(cx)))
                    }),
            )
    }

    /// A small tile with a muted label above a prominent value
    fn stat(label: &str, value: impl Into<String>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .min_w(px(180.))
            .px_4()
            .py_3()
            .rounded(px(theme::INNER_RADIUS))
            .bg(theme::panel_sunken())
            .child(
                div()
                    .text_size(px(theme::small_size()))
                    .text_color(theme::muted())
                    .child(label.to_string()),
            )
            .child(
                div()
                    .text_size(px(theme::body_size() + 4.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::title())
                    .child(value.into()),
            )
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
                "dashboard-force-restart",
                "Force restart",
                Confirmation::ForceRestart,
                available && identified,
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
                    sound::play(sound::Cue::Dialog);
                    view.confirmation = Some(action);
                    cx.notify();
                }))
            } else {
                dimmed(control).tooltip(crate::widgets::tooltip(if identified {
                    "Connect, and wait for the current operation to finish."
                } else {
                    "This needs a newer agent. Update it from this panel."
                }))
            });
        }

        let wii_mode = button("dashboard-wii-mode", "Start Wii Mode");
        actions = actions.child(match (&self.wii_mode, available) {
            (Ok(_), true) => wii_mode.on_click(cx.listener(|view, _, _, cx| {
                sound::play(sound::Cue::Dialog);
                view.confirmation = Some(Confirmation::WiiMode);
                cx.notify();
            })),
            (Ok(_), false) => dimmed(wii_mode).tooltip(crate::widgets::tooltip(
                "Connect, and wait for the current operation to finish.",
            )),
            (Err(error), _) => dimmed(wii_mode).tooltip(crate::widgets::tooltip(error.clone())),
        });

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
                    sound::play(sound::Cue::Dialog);
                    view.confirmation = Some(Confirmation::UpdateAgent);
                    cx.notify();
                }))
            } else {
                dimmed(update)
            },
        );

        let uncertain = "Could not confirm that the installer finished. Check the console before you reset or power it off.";

        crate::widgets::panel("Console controls")
            .flex_1()
            .min_w(px(DASHBOARD_COLUMN))
            .child(actions)
            .when(
                self.installation_uncertain() && !self.launch.read(cx).is_busy(),
                |panel| {
                    panel
                        .child(div().text_color(theme::value()).child(uncertain))
                        .child(
                            div().flex().child(
                                button(
                                    "installer-finished",
                                    "I've checked that the installer finished",
                                )
                                .on_click(cx.listener(
                                    |view, _, _, cx| {
                                        sound::play(sound::Cue::Dialog);
                                        view.confirmation = Some(Confirmation::InstallerFinished);
                                        cx.notify();
                                    },
                                )),
                            ),
                        )
                },
            )
            .child(
                div()
                    .text_size(px(theme::small_size()))
                    .text_color(theme::muted())
                    .child(status),
            )
    }

    fn overview(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (heading, tint, description) = match self.state {
            State::Connected => (
                "Ready to inspect",
                theme::cat(),
                "The IOSU agent is connected. You can still read logs and memory if the PowerPC side crashes.",
            ),
            State::Crashed => (
                "PowerPC crash captured",
                theme::nose(),
                "The IOSU agent is still available. Open the report or inspect memory before restarting.",
            ),
            State::Connecting => (
                "Connecting to your console",
                theme::value(),
                "Waiting for the IOSU agent.",
            ),
            State::Paused => (
                "Disconnected",
                theme::title(),
                "Connect when you are ready. Saved sessions and run results are still available.",
            ),
            State::Disconnected => (
                "Connection lost",
                theme::muted(),
                "Reconnecting when the agent is available.",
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
        let mut diagnostics = crate::widgets::panel("Agent details")
            .flex_1()
            .min_w(px(DASHBOARD_COLUMN))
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
                    LedState::Disabled => "Off in agent.cfg",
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

        let content = div()
            .id("console-overview")
            .track_scroll(&self.overview_scroll)
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .gap_4()
            .pb_4()
            .pr_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .py_3()
                    .child(
                        div()
                            .text_size(px(theme::PAGE_TITLE_SIZE))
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
            .child(
                Self::columns()
                    .child(self.connection_panel(cx))
                    .child(self.power_panel(cx)),
            )
            .child(
                Self::columns().child(diagnostics).child(
                    crate::widgets::panel("Capture activity")
                        .flex_1()
                        .min_w(px(DASHBOARD_COLUMN))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_3()
                                .child(Self::stat("System log", capture_state))
                                .child(Self::stat("Received lines", self.line_count.to_string()))
                                .child(Self::stat(
                                    "Warnings and errors",
                                    self.warning_count.to_string(),
                                )),
                        )
                        .when_some(capture_error, |panel, error| {
                            panel.child(div().text_color(theme::nose()).child(error))
                        }),
                ),
            )
            .child(
                crate::widgets::panel("Start working").child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_3()
                        .child(
                            if self.state == State::Paused {
                                button("console-launch", "Launch a program")
                            } else {
                                primary_button("console-launch", "Launch a program")
                            }
                            .on_click(
                                cx.listener(|view, _, _, cx| view.select_tab(Tab::Launch, cx)),
                            ),
                        )
                        .child(button("console-terminal", "Open terminal").on_click(
                            cx.listener(|view, _, _, cx| view.select_tab(Tab::Terminal, cx)),
                        ))
                        .child(button("console-crash", "Open crash report").on_click(
                            cx.listener(|view, _, _, cx| view.select_tab(Tab::Crash, cx)),
                        ))
                        .child(button("console-monitor", "Monitor the console").on_click(
                            cx.listener(|view, _, _, cx| view.select_tab(Tab::Monitor, cx)),
                        )),
                ),
            );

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

/// The dim layer under a dialog that blocks the view behind it; it fades in with the dialog
fn curtain(
    id: &'static str,
    animation: impl Into<gpui::ElementId>,
    dialog: gpui::AnyElement,
) -> gpui::AnyElement {
    let curtain = div()
        .id(id)
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .p_6()
        .bg(theme::backdrop())
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .child(dialog);
    if theme::reduced_motion() {
        curtain.into_any_element()
    } else {
        curtain
            .with_animation(
                animation,
                Animation::new(theme::MOTION).with_easing(theme::ease),
                |curtain, progress| {
                    let dim = theme::backdrop();
                    curtain.bg(gpui::Rgba {
                        a: dim.a * progress,
                        ..dim
                    })
                },
            )
            .into_any_element()
    }
}

impl Render for Toolkit {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        theme::apply(self.settings.appearance, self.settings.accent, window);
        if self.focus_workspace {
            self.focus.focus(window);
            self.focus_workspace = false;
        }

        let compact = f32::from(window.viewport_size().width) < 1120.
            || f32::from(window.viewport_size().height) < 780.;
        let content = if self.console_picker_open && self.picker_settings_open {
            self.preferences(cx).into_any_element()
        } else if self.console_picker_open {
            self.console_picker(cx).into_any_element()
        } else if self.menu_open {
            self.system_menu(compact, cx).into_any_element()
        } else {
            match self.tab {
                Tab::Dashboard => self.overview(cx).into_any_element(),
                Tab::Terminal => self.log.clone().into_any_element(),
                Tab::Crash => self.crash.clone().into_any_element(),
                Tab::Crashes | Tab::History | Tab::Archive => {
                    self.history.clone().into_any_element()
                }
                Tab::Memory => self.memory.clone().into_any_element(),
                Tab::Runs => self.runs.clone().into_any_element(),
                Tab::Launch => self.launch.clone().into_any_element(),
                Tab::Files => self.files.clone().into_any_element(),
                Tab::Monitor => self.performance.clone().into_any_element(),
                Tab::Settings => self.preferences(cx).into_any_element(),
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
            .text_size(px(theme::body_size()))
            .capture_key_down(cx.listener(|view, event: &KeyDownEvent, _, cx| {
                if view.connection_dialog_open || view.activity.is_some() {
                    let running = matches!(
                        view.activity,
                        Some(Activity::InstallingAgent | Activity::StartingWiiMode)
                    );
                    if !running
                        && matches!(event.keystroke.key.as_str(), "escape" | "enter" | "space")
                    {
                        view.choose_console(cx);
                    }

                    cx.notify();
                    cx.stop_propagation();
                } else if view.console_picker_open
                    && event.keystroke.modifiers.control
                    && matches!(
                        event.keystroke.key.as_str(),
                        "1" | "2" | "3" | "4" | "5" | "6" | "tab" | ","
                    )
                {
                    if event.keystroke.key == "," {
                        view.set_picker_settings(true, cx);
                    }
                    cx.stop_propagation();
                } else if view.confirmation.is_some() {
                    if matches!(event.keystroke.key.as_str(), "escape" | "enter") {
                        view.confirmation = None;
                        sound::play(sound::Cue::Back);
                        cx.notify();
                    }
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, _, cx| {
                if view.console_picker_open {
                    match event.keystroke.key.as_str() {
                        "escape" if view.picker_settings_open => {
                            view.set_picker_settings(false, cx)
                        }
                        "enter" if !view.picker_settings_open => view.connect(cx),
                        "escape" => view.leave_picker(cx),
                        _ => {}
                    }
                    return;
                }

                if event.keystroke.key == "escape" {
                    if view.console_menu_open {
                        view.console_menu_open = false;
                        cx.notify();
                        return;
                    }
                    view.show_menu(cx);
                }

                if event.keystroke.modifiers.control || event.keystroke.modifiers.platform {
                    if event.keystroke.key == "," {
                        view.select_tab(Tab::Settings, cx);
                    }

                    if event.keystroke.key == "tab" && !view.menu_open {
                        let tabs = view.tab.subviews();
                        if let Some(index) = tabs.iter().position(|(tab, _)| *tab == view.tab) {
                            let step = if event.keystroke.modifiers.shift {
                                tabs.len() - 1
                            } else {
                                1
                            };
                            view.select_tab(tabs[(index + step) % tabs.len()].0, cx);
                        }
                    }

                    if let Ok(index) = event.keystroke.key.parse::<usize>()
                        && let Some((tab, _, _)) = index.checked_sub(1).and_then(|i| TABS.get(i))
                    {
                        view.select_area(*tab, cx);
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
                        d.child(crate::widgets::reveal(
                            "notice",
                            crate::widgets::notice_bar(notice).child(
                                button("dismiss-notice", "Dismiss").on_click(cx.listener(
                                    |view, _, _, cx| {
                                        view.notice = None;
                                        cx.notify();
                                    },
                                )),
                            ),
                        ))
                    })
                    .when(
                        !self.console_picker_open
                            && !self.menu_open
                            && !self.tab.subviews().is_empty(),
                        |d| d.child(self.workspace_tabs(cx)),
                    )
                    .when(
                        !self.console_picker_open && !self.menu_open && self.tab == Tab::Crash,
                        |d| d.child(self.symbols_bar(cx)),
                    )
                    .child(if theme::reduced_motion() {
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_hidden()
                            // Room for the drop shadow of controls along the bottom edge
                            .pb_1()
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
                            // Room for the drop shadow of controls along the bottom edge
                            .pb_1()
                            .child(content)
                            .with_animation(
                                ("workspace", self.view_generation),
                                Animation::new(theme::MOTION).with_easing(theme::ease),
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
            .when(!self.console_picker_open, |root| {
                root.child(self.system_bar(compact, cx))
            })
            .when(
                self.console_picker_open && self.picker_settings_open,
                |root| root.child(self.picker_settings_bar(cx)),
            )
            .when(
                (self.connection_dialog_open || self.activity.is_some()) && !self.closing,
                |root| root.child(self.connection_dialog(cx)),
            )
            .when(self.confirmation.is_some(), |root| {
                root.child(self.restart_dialog(cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_workspaces_restore_their_group_and_subview() {
        for (saved, area) in [
            ("runs", Tab::Launch),
            ("launch", Tab::Launch),
            ("memory", Tab::Memory),
            ("monitor", Tab::Memory),
            ("crash", Tab::History),
            ("crashes", Tab::History),
            ("history", Tab::History),
            ("archive", Tab::History),
        ] {
            let tab = Tab::from_key(saved);
            assert_eq!(tab.key(), saved);
            assert_eq!(tab.area(), area);
            assert!(tab.subviews().iter().any(|(subview, _)| *subview == tab));
        }
    }

    #[test]
    fn workspaces_saved_under_earlier_names_still_open() {
        for (saved, tab) in [
            ("console", Tab::Dashboard),
            ("log", Tab::Terminal),
            ("hardware", Tab::Monitor),
            ("performance", Tab::Monitor),
        ] {
            assert_eq!(Tab::from_key(saved), tab);
        }
    }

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
