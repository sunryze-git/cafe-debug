//! The window: top bar, tabs, and the views behind them

use std::sync::Arc;

use futures::StreamExt;
use futures::channel::mpsc::unbounded;
use gpui::{Context, Div, Entity, FontWeight, Window, div, prelude::*, px};
use history::{Recorder, Stamp, Store};
use logs::{Config, Event, Paths, Ports, Receiver};
use protocol::DEFAULT_CONSOLE;

use crate::connection::{Connection, Request, State, Update};
use crate::crash_view::CrashView;
use crate::history_view::{HistoryEvent, HistoryView};
use crate::log_view::{LogView, LogViewEvent};
use crate::memory_view::MemoryView;
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme;
use crate::widgets::{button, destructive, dimmed};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Log,
    Crash,
    History,
    Memory,
}

const TABS: [(Tab, &str); 4] = [
    (Tab::Log, "Log"),
    (Tab::Crash, "Crash"),
    (Tab::History, "History"),
    (Tab::Memory, "Memory"),
];

pub struct Toolkit {
    connection: Connection,
    receiver: Arc<Receiver>,
    recorder: Arc<Recorder>,
    store: Store,
    state: State,
    /// The console's count of fatal errors over its life, from the last report
    lifetime_crashes: Option<u32>,
    tab: Tab,
    confirming_restart: bool,
    address: Entity<TextField>,
    elf: Entity<TextField>,
    log: Entity<LogView>,
    crash: Entity<CrashView>,
    history: Entity<HistoryView>,
    memory: Entity<MemoryView>,
}

fn console_address() -> String {
    std::env::var("WIIU_CONSOLE")
        .ok()
        .filter(|address| !address.is_empty())
        .unwrap_or_else(|| DEFAULT_CONSOLE.to_string())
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

impl Toolkit {
    pub fn new(cx: &mut Context<Self>) -> Toolkit {
        let console = console_address();
        let (connection, mut updates) = Connection::start(console.clone());
        let (sender, mut events) = unbounded();
        let store = Store::standard();
        let recorder = Arc::new(Recorder::new(store.root().to_path_buf(), &console));
        let receiver = Arc::new(logs::start(
            Config {
                console: console.clone(),
                paths: Paths::default(),
                ports: Ports::default(),
                raw: Some({
                    let recorder = recorder.clone();
                    Arc::new(move |raw| recorder.record(raw))
                }),
            },
            Arc::new(move |event| {
                let _ = sender.unbounded_send(event);
            }),
        ));
        let state = State::Connecting;

        let address =
            cx.new(|cx| TextField::new(&console, "Console address", 150., true, cx).sunken());
        let elf = cx.new(|cx| TextField::new("", "Program ELF path", 260., true, cx).sunken());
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

        cx.subscribe(&address, |toolkit, field, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Submitted) {
                let console = field.read(cx).text().to_string();
                toolkit.receiver.set_console(&console);
                toolkit
                    .history
                    .update(cx, |history, cx| history.set_console(console.clone(), cx));
                toolkit.connection.send(Request::SetAddress(console));
            }
        })
        .detach();
        cx.subscribe(&elf, |toolkit, field, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Submitted) {
                let path = field.read(cx).text().to_string();
                toolkit
                    .crash
                    .update(cx, |crash, cx| crash.set_elf(&path, cx));
            }
        })
        .detach();
        cx.subscribe(&log, |toolkit, _, event: &LogViewEvent, cx| {
            let LogViewEvent::OpenCrash = event;
            toolkit.tab = Tab::Crash;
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
        cx.on_app_quit(|toolkit, _| {
            toolkit.recorder.finish();
            async {}
        })
        .detach();

        cx.spawn(async move |this, cx| {
            while let Some(update) = updates.next().await {
                if this
                    .update(cx, |toolkit, cx| toolkit.apply(update, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let log_view = log.clone();
        cx.spawn(async move |_, cx| {
            while let Some(event) = events.next().await {
                let mut batch = vec![event];
                while let Ok(next) = events.try_recv() {
                    batch.push(next);
                }
                let applied = log_view.update(cx, |log, cx| {
                    for event in merge_lines(batch) {
                        match event {
                            Event::Lines(lines) => log.push(lines, cx),
                            Event::Status(status) => log.set_status(status, cx),
                        }
                    }
                });
                if applied.is_err() {
                    break;
                }
            }
        })
        .detach();

        Toolkit {
            connection,
            receiver,
            recorder,
            store,
            state,
            lifetime_crashes: None,
            tab: Tab::Log,
            confirming_restart: false,
            address,
            elf,
            log,
            crash,
            history,
            memory,
        }
    }

    fn open_recorded_crash(&mut self, session: &str, n: u32, time: Stamp, cx: &mut Context<Self>) {
        let Some(text) = self.store.crash_text(session, n) else {
            return;
        };
        let label = format!("Recorded crash from {}", time.date_and_clock());
        self.crash
            .update(cx, |crash, cx| crash.show_recorded(label, &text, cx));
        self.tab = Tab::Crash;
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
        self.tab = Tab::Crash;
        cx.notify();
    }

    fn fetch_archive(&mut self, cx: &mut Context<Self>) {
        let console = self.history.read(cx).console().to_string();
        self.connection.send(Request::FetchArchive {
            directory: self.store.archive_directory(&console),
        });
    }

    fn open_recorded_log(&mut self, session: String, start: Stamp, cx: &mut Context<Self>) {
        let store = self.store.clone();
        let log = self.log.clone();
        cx.spawn(async move |this, cx| {
            let lines = cx
                .background_executor()
                .spawn(async move { store.lines(&session) })
                .await;
            let label = format!("Recorded session {}", start.date_and_clock());
            let _ = log.update(cx, |log, cx| log.open_session(label, lines, cx));
            let _ = this.update(cx, |toolkit, cx| {
                toolkit.tab = Tab::Log;
                cx.notify();
            });
        })
        .detach();
    }

    fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        match update {
            Update::State(state, _) => {
                self.state = state;
                if state == State::Crashed {
                    self.tab = Tab::Crash;
                }
                if matches!(state, State::Connecting | State::Disconnected) {
                    self.confirming_restart = false;
                }
                let connected = matches!(state, State::Connected | State::Crashed);
                self.history
                    .update(cx, |history, cx| history.set_connected(connected, cx));
            }
            Update::Agent { .. } | Update::Restarting => {}
            Update::Archive(update) => self
                .history
                .update(cx, |history, cx| history.set_fetch(update, cx)),
            Update::Crash { number, text } => {
                self.lifetime_crashes = report::Report::parse(&text).crash_count;
                if number > 0 {
                    self.recorder.agent_crash(number, &text);
                }
                self.crash
                    .update(cx, |crash, cx| crash.set_crash(number, &text, cx));
            }
            Update::Memory { address, result } => {
                self.memory
                    .update(cx, |memory, cx| memory.show(address, result, cx));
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
        }
    }

    fn state_indicator(&self) -> Div {
        let (title, color) = self.state_title();
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .text_size(px(theme::TITLE_SIZE))
                    .font_weight(FontWeight::BOLD)
                    .text_color(color)
                    .child(title),
            )
            .when_some(self.lifetime_crashes, |indicator, count| {
                indicator.child(
                    div()
                        .text_size(px(theme::SMALL_SIZE))
                        .text_color(theme::muted())
                        .child(format!("Crash #{count}")),
                )
            })
    }

    fn restart_control(&self, cx: &mut Context<Self>) -> Div {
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

    fn labelled(label: &'static str, field: &Entity<TextField>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(theme::muted())
                    .child(label),
            )
            .child(field.clone())
    }

    fn top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_6()
            .px_5()
            .py_3()
            .rounded(px(theme::PANEL_RADIUS))
            .bg(theme::panel())
            .child(self.state_indicator())
            .child(div().flex_1())
            .child(Self::labelled("Console", &self.address))
            .child(Self::labelled("Program ELF", &self.elf))
            .child(self.restart_control(cx))
    }

    fn tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div().flex().gap_2().children(TABS.map(|(tab, label)| {
            let active = tab == self.tab;
            div()
                .id(label)
                .cursor_pointer()
                .px_4()
                .py_1()
                .rounded(px(theme::CONTROL_RADIUS))
                .when(active, |tab| {
                    tab.bg(theme::panel())
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme::heading())
                })
                .when(!active, |tab| {
                    tab.text_color(theme::muted())
                        .hover(|style| style.text_color(theme::text()))
                })
                .child(label)
                .on_click(cx.listener(move |toolkit, _, _, cx| {
                    toolkit.tab = tab;
                    if tab == Tab::History {
                        toolkit.history.update(cx, |history, cx| history.reload(cx));
                    }
                    cx.notify();
                }))
        }))
    }
}

impl Render for Toolkit {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.tab {
            Tab::Log => self.log.clone().into_any_element(),
            Tab::Crash => self.crash.clone().into_any_element(),
            Tab::History => self.history.clone().into_any_element(),
            Tab::Memory => self.memory.clone().into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .p_4()
            .gap_3()
            .bg(theme::background())
            .text_color(theme::text())
            .font_family(theme::interface_font())
            .text_size(px(theme::BODY_SIZE))
            .child(self.top_bar(cx))
            .child(self.tab_bar(cx))
            .child(div().flex_1().min_h_0().child(content))
    }
}
