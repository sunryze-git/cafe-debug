//! The window: top bar, tabs, and the views behind them

use std::sync::Arc;

use futures::StreamExt;
use futures::channel::mpsc::unbounded;
use gpui::{Context, Div, Entity, FontWeight, Window, div, prelude::*, px};
use logs::{Config, Event, Paths, Ports, Receiver};
use protocol::DEFAULT_CONSOLE;

use crate::cat::{Mood, cat};
use crate::connection::{Connection, Request, State, Update};
use crate::crash_view::CrashView;
use crate::log_view::{LogView, LogViewEvent};
use crate::memory_view::MemoryView;
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme;
use crate::widgets::{button, destructive, dimmed};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Log,
    Crash,
    Memory,
}

const TABS: [(Tab, &str); 3] = [
    (Tab::Log, "Log"),
    (Tab::Crash, "Crash"),
    (Tab::Memory, "Memory"),
];

pub struct Toolkit {
    connection: Connection,
    receiver: Arc<Receiver>,
    state: State,
    /// Why the connection is down
    reason: Option<String>,
    /// The agent's count of crashes since it started
    crash_count: u32,
    /// The console's count of fatal errors over its life, from the last report
    lifetime_crashes: Option<u32>,
    tab: Tab,
    confirming_restart: bool,
    address: Entity<TextField>,
    elf: Entity<TextField>,
    log: Entity<LogView>,
    crash: Entity<CrashView>,
    memory: Entity<MemoryView>,
}

fn console_address() -> String {
    std::env::var("WIIU_CONSOLE")
        .ok()
        .filter(|address| !address.is_empty())
        .unwrap_or_else(|| DEFAULT_CONSOLE.to_string())
}

fn mood(state: State) -> Mood {
    match state {
        State::Connecting => Mood::Curious,
        State::Connected => Mood::Content,
        State::Crashed => Mood::Sad,
        State::Disconnected => Mood::Asleep,
    }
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
        let receiver = Arc::new(logs::start(
            Config {
                console: console.clone(),
                paths: Paths::default(),
                ports: Ports::default(),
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
            |cx| LogView::new(receiver, mood(state), cx)
        });
        let crash = cx.new(|_| CrashView::new(mood(state)));
        let memory = cx.new({
            let connection = connection.clone();
            |cx| MemoryView::new(connection, mood(state), cx)
        });

        cx.subscribe(&address, |toolkit, field, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Submitted) {
                let console = field.read(cx).text().to_string();
                toolkit.receiver.set_console(&console);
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
            state,
            reason: None,
            crash_count: 0,
            lifetime_crashes: None,
            tab: Tab::Log,
            confirming_restart: false,
            address,
            elf,
            log,
            crash,
            memory,
        }
    }

    fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        match update {
            Update::State(state, reason) => {
                self.state = state;
                self.reason = reason;
                self.show_mood(cx);
                if state == State::Crashed {
                    self.tab = Tab::Crash;
                }
                if matches!(state, State::Connecting | State::Disconnected) {
                    self.confirming_restart = false;
                }
            }
            Update::Agent { .. } | Update::Restarting => {}
            Update::Crash { number, text } => {
                self.crash_count = number;
                self.lifetime_crashes = report::Report::parse(&text).crash_count;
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

    fn show_mood(&self, cx: &mut Context<Self>) {
        let mood = mood(self.state);
        self.log.update(cx, |log, cx| log.set_mood(mood, cx));
        self.crash.update(cx, |crash, cx| crash.set_mood(mood, cx));
        self.memory
            .update(cx, |memory, cx| memory.set_mood(mood, cx));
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

    fn state_detail(&self) -> String {
        match (self.state, &self.reason) {
            (State::Disconnected, Some(reason)) => reason.clone(),
            (State::Connecting, _) => "Looking for the agent".to_string(),
            _ => {
                let since_start = match self.crash_count {
                    0 => "No crash since the agent started".to_string(),
                    1 => "1 crash since the agent started".to_string(),
                    count => format!("{count} crashes since the agent started"),
                };
                match self.lifetime_crashes {
                    Some(count) => format!("Crash #{count}, {since_start}"),
                    None => since_start,
                }
            }
        }
    }

    fn state_indicator(&self) -> Div {
        let (title, color) = self.state_title();
        div()
            .flex()
            .items_center()
            .gap_4()
            .child(cat(mood(self.state), 52.))
            .child(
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
                    .child(
                        div()
                            .text_size(px(theme::SMALL_SIZE))
                            .text_color(theme::muted())
                            .child(self.state_detail()),
                    ),
            )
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
