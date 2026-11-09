//! The window: top bar, tabs, and the views behind them

use futures::StreamExt;
use gpui::{Context, Div, Entity, Window, div, prelude::*, px};
use protocol::DEFAULT_CONSOLE;

use crate::connection::{Connection, Request, State, Update};
use crate::crash_view::CrashView;
use crate::log_tail;
use crate::log_view::LogView;
use crate::memory_view::MemoryView;
use crate::text_field::{TextField, TextFieldEvent};
use crate::theme;
use crate::widgets::button;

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
    state: State,
    /// Why the connection is down
    reason: Option<String>,
    crash_count: u32,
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

impl Toolkit {
    pub fn new(cx: &mut Context<Self>) -> Toolkit {
        let console = console_address();
        let (connection, mut updates) = Connection::start(console.clone());
        let mut log_lines = log_tail::follow(log_tail::log_files());

        let address = cx.new(|cx| TextField::new(&console, "Console address", 150., true, cx));
        let elf = cx.new(|cx| TextField::new("", "Program ELF path", 300., true, cx));
        let log = cx.new(LogView::new);
        let crash = cx.new(|_| CrashView::default());
        let memory = cx.new({
            let connection = connection.clone();
            |cx| MemoryView::new(connection, cx)
        });

        cx.subscribe(&address, |toolkit, field, event: &TextFieldEvent, cx| {
            if matches!(event, TextFieldEvent::Submitted) {
                let console = field.read(cx).text().to_string();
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
            while let Some(line) = log_lines.next().await {
                let mut batch = vec![line];
                while let Ok(next) = log_lines.try_recv() {
                    batch.push(next);
                }
                if log_view.update(cx, |log, cx| log.push(batch, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        Toolkit {
            connection,
            state: State::Connecting,
            reason: None,
            crash_count: 0,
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

    fn state_label(&self) -> (&'static str, gpui::Rgba) {
        match self.state {
            State::Connecting => ("Connecting", theme::warning()),
            State::Connected => ("Connected", theme::good()),
            State::Crashed => ("The console crashed", theme::bad()),
            State::Disconnected => ("Disconnected", theme::muted()),
        }
    }

    fn state_indicator(&self) -> Div {
        let (label, color) = self.state_label();
        let mut indicator = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().size(px(9.)).rounded_full().bg(color))
            .child(div().text_color(color).child(label));
        if let (State::Disconnected, Some(reason)) = (self.state, &self.reason) {
            indicator = indicator.child(div().text_color(theme::muted()).child(reason.clone()));
        }
        indicator
    }

    fn restart_control(&self, cx: &mut Context<Self>) -> Div {
        if self.confirming_restart {
            return div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_color(theme::warning())
                        .child("Restart the console?"),
                )
                .child(
                    button("confirm-restart", "Restart")
                        .border_color(theme::bad())
                        .text_color(theme::bad())
                        .on_click(cx.listener(|toolkit, _, _, cx| {
                            toolkit.connection.send(Request::Restart);
                            toolkit.confirming_restart = false;
                            cx.notify();
                        })),
                )
                .child(button("cancel-restart", "Cancel").on_click(cx.listener(
                    |toolkit, _, _, cx| {
                        toolkit.confirming_restart = false;
                        cx.notify();
                    },
                )));
        }
        let enabled = self.can_restart();
        div().child(
            button("restart", "Restart")
                .when(!enabled, |button| button.opacity(0.4))
                .when(enabled, |button| {
                    button.on_click(cx.listener(|toolkit, _, _, cx| {
                        toolkit.confirming_restart = true;
                        cx.notify();
                    }))
                }),
        )
    }

    fn top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_4()
            .px_4()
            .py_3()
            .bg(theme::surface())
            .border_b_1()
            .border_color(theme::border())
            .child(div().text_color(theme::muted()).child("Console"))
            .child(self.address.clone())
            .child(self.state_indicator())
            .child(
                div()
                    .text_color(theme::muted())
                    .child(format!("Crashes {}", self.crash_count)),
            )
            .child(div().flex_1())
            .child(div().text_color(theme::muted()).child("Program ELF"))
            .child(self.elf.clone())
            .child(self.restart_control(cx))
    }

    fn tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .gap_1()
            .px_4()
            .pt_2()
            .border_b_1()
            .border_color(theme::border())
            .children(TABS.map(|(tab, label)| {
                let active = tab == self.tab;
                div()
                    .id(label)
                    .cursor_pointer()
                    .px_4()
                    .py_2()
                    .border_b_2()
                    .border_color(if active {
                        theme::accent().into()
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if active {
                        theme::text()
                    } else {
                        theme::muted()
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
            .bg(theme::background())
            .text_color(theme::text())
            .text_size(px(14.))
            .child(self.top_bar(cx))
            .child(self.tab_bar(cx))
            .child(div().flex_1().min_h_0().child(content))
    }
}
