//! The window: top bar, tabs, and the views behind them

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc::unbounded;
use gpui::{
    Context, Div, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, PathPromptOptions,
    ScrollHandle, Window, div, prelude::*, px,
};
use history::{Recorder, Stamp, Store};
use logs::{Event, Level, Status};
use protocol::{LedState, LedStatus, MemoryRegion};

use crate::connection::{Connection, Request, State, Update};
use crate::crash_view::CrashView;
use crate::history_view::{HistoryEvent, HistoryView};
use crate::launch_view::{LaunchEvent, LaunchView};
use crate::log_service::LogService;
use crate::log_view::{LogView, LogViewEvent};
use crate::memory_view::{MemoryEvent, MemoryView};
use crate::run_view::{RunEvent, RunView};
use crate::scrollbar::{Scrollbar, Scrolled};
use crate::settings::{Settings, data_directory};
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme;
use crate::widgets::{button, destructive, dimmed};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Console,
    Log,
    Crash,
    History,
    Memory,
    Runs,
    Launch,
}

const TABS: [(Tab, &str, &str); 7] = [
    (Tab::Console, "Console", "Agent and capture"),
    (Tab::Log, "Live log", "System and program"),
    (Tab::Crash, "Crash report", "Stack and registers"),
    (Tab::Memory, "Memory", "Bytes and snapshots"),
    (Tab::History, "History", "Sessions and archive"),
    (Tab::Runs, "Run results", "Saved test bundles"),
    (Tab::Launch, "Run and wait", "Upload and capture"),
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
            _ => Self::Console,
        }
    }
}

struct PendingRun {
    console: String,
    elf: Option<PathBuf>,
}

pub struct Toolkit {
    focus: FocusHandle,
    connection: Connection,
    receiver: Arc<LogService>,
    recorder: Arc<Recorder>,
    store: Store,
    state: State,
    /// The console's count of fatal errors over its life, from the last report
    lifetime_crashes: Option<u32>,
    tab: Tab,
    confirming_restart: bool,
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

    fn start_run(&mut self, cx: &mut Context<Self>) {
        if self.closing || self.launch.read(cx).is_busy() {
            return;
        }
        let console = self.address.read(cx).text().trim().to_string();
        if console.is_empty() {
            self.launch.update(cx, |view, cx| {
                view.preparation_failed("Enter a console address".into(), cx)
            });
            return;
        }
        self.launch.update(cx, |view, cx| view.prepare(cx));
        if !self.launch.read(cx).is_busy() {
            return;
        }
        let elf = self.elf.read(cx).text().trim();
        self.pending_run = Some(PendingRun {
            console,
            elf: (!elf.is_empty()).then(|| PathBuf::from(elf)),
        });
        self.notice = None;
        self.disconnect(cx);
        let generation = self.connection.generation();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(8)).await;
            let _ = this.update(cx, |toolkit, cx| {
                if toolkit.connection.generation() == generation && toolkit.pending_run.take().is_some() {
                    toolkit.launch.update(cx, |view, cx| view.preparation_failed("The desktop connection did not close in time. Try again when the agent responds.".into(), cx));
                }
            });
        }).detach();
        cx.notify();
    }

    pub fn request_close(&mut self, cx: &mut Context<Self>) {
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
            cx.new(|cx| TextField::new(&console, "Console address", 150., true, cx).sunken());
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
            LaunchEvent::RequestStart => toolkit.start_run(cx),
            LaunchEvent::CancelPreparation => {
                toolkit.pending_run = None;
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
            focus: cx.focus_handle(),
            connection,
            receiver,
            recorder,
            store,
            state,
            lifetime_crashes: None,
            tab: Tab::from_key(&settings.tab),
            confirming_restart: false,
            view_generation: 0,
            address,
            elf,
            log,
            crash,
            history,
            memory,
            runs,
            launch,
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
                    self.confirming_restart = false;
                }
                let connected = matches!(state, State::Connected | State::Crashed);
                self.history
                    .update(cx, |history, cx| history.set_connected(connected, cx));
                self.memory
                    .update(cx, |memory, cx| memory.set_connected(connected, cx));
            }
            Update::Agent { name, version } => self.agent = Some((name, version)),
            Update::Restarting => {
                self.notice = Some("Console restart requested".into());
            }
            Update::Regions(regions) => {
                self.regions = Some(regions.clone());
                self.memory
                    .update(cx, |memory, cx| memory.set_regions(regions, cx));
            }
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

    fn can_restart(&self) -> bool {
        matches!(self.state, State::Connected | State::Crashed)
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

    fn restart_control(&self, cx: &mut Context<Self>) -> Div {
        if self.closing || self.launch.read(cx).is_busy() {
            return div().child(dimmed(button("restart-busy", "Restart")));
        }
        if self.confirming_restart {
            return div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_color(theme::value())
                        .child("Restart the console?"),
                )
                .child(
                    destructive(button("confirm-restart", "Restart")).on_click(cx.listener(
                        |toolkit, _, _, cx| {
                            toolkit.connection.send(Request::Restart);
                            toolkit.confirming_restart = false;
                            cx.notify();
                        },
                    )),
                )
                .child(button("cancel-restart", "Cancel").on_click(cx.listener(
                    |toolkit, _, _, cx| {
                        toolkit.confirming_restart = false;
                        cx.notify();
                    },
                )));
        }
        let restart = button("restart", "Restart");
        div().child(if self.can_restart() {
            restart.on_click(cx.listener(|toolkit, _, _, cx| {
                toolkit.confirming_restart = true;
                cx.notify();
            }))
        } else {
            dimmed(restart)
        })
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
            .child(
                div().flex_1().min_w(px(180.)).child(
                    div()
                        .text_size(px(theme::TITLE_SIZE))
                        .font_weight(FontWeight::BOLD)
                        .child(
                            TABS.iter()
                                .find(|(tab, _, _)| *tab == self.tab)
                                .map(|(_, name, _)| *name)
                                .unwrap_or("Console"),
                        ),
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
            .child(self.restart_control(cx))
    }

    fn sidebar(&self, compact: bool, cx: &mut Context<Self>) -> Div {
        let (state, color) = if self.launch.read(cx).is_busy() {
            ("Run active", theme::value())
        } else {
            self.state_title()
        };
        div()
            .flex()
            .flex_col()
            .w(px(204.))
            .flex_none()
            .p_4()
            .gap_5()
            .bg(theme::background_bottom())
            .rounded(px(theme::PANEL_RADIUS))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pt_2()
                    .pb_3()
                    .child(
                        div()
                            .text_size(px(27.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::cat())
                            .child("Wii U"),
                    )
                    .child(
                        div()
                            .text_size(px(theme::BODY_SIZE))
                            .text_color(theme::title())
                            .child("Development Toolkit"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(
                        TABS.iter()
                            .enumerate()
                            .map(|(index, (tab, label, subtitle))| {
                                let tab = *tab;
                                div()
                                    .id(("navigation", index))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .px_3()
                                    .py_2()
                                    .rounded(px(theme::CONTROL_RADIUS))
                                    .cursor_pointer()
                                    .bg(if self.tab == tab {
                                        theme::panel()
                                    } else {
                                        theme::background_bottom()
                                    })
                                    .hover(|s| s.bg(theme::panel()))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(if self.tab == tab {
                                                theme::heading()
                                            } else {
                                                theme::text()
                                            })
                                            .child(*label),
                                    )
                                    .when(!compact, |entry| {
                                        entry.child(
                                            div()
                                                .text_size(px(theme::SMALL_SIZE))
                                                .text_color(theme::muted())
                                                .child(*subtitle),
                                        )
                                    })
                                    .on_click(
                                        cx.listener(move |view, _, _, cx| view.select_tab(tab, cx)),
                                    )
                            }),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().size(px(7.)).rounded_full().bg(color))
                            .child(div().text_color(color).child(state)),
                    )
                    .child(
                        div()
                            .font_family(theme::data_small_font())
                            .text_size(theme::data_small_size())
                            .text_color(theme::muted())
                            .child(self.settings.console.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(theme::SMALL_SIZE))
                            .text_color(theme::muted())
                            .child("Ctrl 1-7 to switch views"),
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
            .map(|(name, _)| name.clone())
            .unwrap_or_else(|| "Waiting for agent".into());
        let protocol = self
            .agent
            .as_ref()
            .map(|(_, v)| v.to_string())
            .unwrap_or_else(|| "-".into());
        let mut diagnostics = crate::widgets::panel("Agent diagnostics")
            .child(Self::fact("Agent", agent))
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
                            .child(button("open-live-log", "Open live log").on_click(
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
                    button("inspect-memory", "Open memory inspector")
                        .on_click(cx.listener(|view, _, _, cx| view.select_tab(Tab::Memory, cx))),
                ),
            )
            .child(crate::widgets::panel("Program symbols").child(self.symbols_bar(cx)));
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
        let content = match self.tab {
            Tab::Console => self.overview(cx).into_any_element(),
            Tab::Log => self.log.clone().into_any_element(),
            Tab::Crash => self.crash.clone().into_any_element(),
            Tab::History => self.history.clone().into_any_element(),
            Tab::Memory => self.memory.clone().into_any_element(),
            Tab::Runs => self.runs.clone().into_any_element(),
            Tab::Launch => self.launch.clone().into_any_element(),
        };
        div()
            .track_focus(&self.focus)
            .flex()
            .size_full()
            .p_3()
            .gap_5()
            .bg(theme::background())
            .text_color(theme::text())
            .font_family(theme::interface_font())
            .text_size(px(theme::BODY_SIZE))
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, _, cx| {
                if event.keystroke.modifiers.control || event.keystroke.modifiers.platform {
                    if let Ok(index) = event.keystroke.key.parse::<usize>() {
                        if let Some((tab, _, _)) = index.checked_sub(1).and_then(|i| TABS.get(i)) {
                            view.select_tab(*tab, cx);
                        }
                    }
                }
            }))
            .child(self.sidebar(f32::from(window.viewport_size().height) < 780., cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap_4()
                    .py_2()
                    .pr_2()
                    .child(self.top_bar(cx))
                    .when_some(self.notice.clone(), |d, notice| {
                        d.child(
                            div()
                                .px_3()
                                .py_2()
                                .rounded(px(theme::CONTROL_RADIUS))
                                .bg(theme::panel())
                                .text_color(theme::value())
                                .child(notice),
                        )
                    })
                    .when(self.tab == Tab::Crash, |d| d.child(self.symbols_bar(cx)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_hidden()
                            .child(content),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(theme::SMALL_SIZE))
                            .text_color(theme::muted())
                            .child("IOSU agent on Starbuck")
                            .child(
                                button("refresh-diagnostics", "Refresh diagnostics").on_click(
                                    cx.listener(|view, _, _, cx| {
                                        if !view.launch.read(cx).is_busy() {
                                            view.connection.send(Request::RefreshDiagnostics);
                                        }
                                    }),
                                ),
                            ),
                    ),
            )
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
