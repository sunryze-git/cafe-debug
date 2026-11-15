use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use gpui::{Context, Entity, ScrollHandle, div, prelude::*, px};
use protocol::{BspAttribute, BspLedState, BspLedStatus};

use crate::connection::{Connection, Request};
use crate::scrollbar::{Scrollbar, Scrolled};
use crate::telemetry::{History, Metric, Sample, word};
use crate::text_field::TextField;
use crate::theme;
use crate::widgets::{button, dimmed, tooltip};

pub struct HardwareView {
    connection: Connection,
    connected: bool,
    generation: u64,
    remaining: Vec<BspAttribute>,
    reading: bool,
    values: BTreeMap<u32, Result<Vec<u8>, String>>,
    duration: Entity<TextField>,
    pulse_busy: bool,
    ticket: Option<u32>,
    message: String,
    history: History,
    metric: Metric,
    tracking: bool,
    telemetry_cycle: bool,
    details: bool,
    led_controls: bool,
    scroll: ScrollHandle,
    scrollbar: Scrollbar,
}

fn label(attribute: BspAttribute) -> &'static str {
    match attribute.id() {
        1 => "Board revision",
        2 => "Chip revision",
        3 => "Device presence",
        4 => "Power mode",
        5 => "IOSU clock words",
        6 => "IOSU utilization counter",
        7 => "Controller firmware revision",
        8 => "Notification LED",
        9 => "RTC revision",
        10 => "RTC counter",
        11 => "RTC low battery",
        12 => "PowerPC summary",
        13 => "Core 0 properties",
        14 => "Core 1 properties",
        15 => "Core 2 properties",
        16 => "IOSU version data",
        17 => "System clock words",
        18 => "Fan mode",
        19 => "Fan power",
        _ => "BSP value",
    }
}

fn value_text(attribute: BspAttribute, bytes: &[u8]) -> String {
    if attribute.id() == 11 && bytes.len() == 4 {
        return match u32::from_be_bytes(bytes.try_into().unwrap()) {
            0 => "No".into(),
            1 => "Yes".into(),
            other => format!("0x{other:08x}"),
        };
    }
    if attribute.id() == 12 && bytes.len() == 16 {
        let cores = u32::from_be_bytes(bytes[..4].try_into().unwrap());
        let active = u32::from_be_bytes(bytes[4..8].try_into().unwrap());
        return format!("{cores} cores, active mask 0x{active:08x}");
    }
    bytes
        .chunks(4)
        .map(|word| {
            word.iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl HardwareView {
    pub fn new(connection: Connection, cx: &mut Context<Self>) -> Self {
        let duration = cx.new(|cx| TextField::new("1000", "100–5000", 100., true, cx).sunken());
        let scroll = ScrollHandle::new();
        Self {
            connection,
            connected: false,
            generation: 0,
            remaining: Vec::new(),
            reading: false,
            values: BTreeMap::new(),
            duration,
            pulse_busy: false,
            ticket: None,
            message: "Connect to read hardware status".into(),
            history: History::default(),
            metric: Metric::BusClock,
            tracking: false,
            telemetry_cycle: false,
            details: false,
            led_controls: false,
            scrollbar: Scrollbar::new(Scrolled::Area(scroll.clone())),
            scroll,
        }
    }

    pub fn set_connected(&mut self, connected: bool, cx: &mut Context<Self>) {
        if connected && !self.connected {
            self.message = "Read hardware status to query BSP".into();
        }
        self.connected = connected;
        if !connected {
            self.generation = self.generation.wrapping_add(1);
            self.tracking = false;
            self.telemetry_cycle = false;
            self.history.clear();
            self.remaining.clear();
            self.reading = false;
            self.pulse_busy = false;
            self.ticket = None;
            self.values.clear();
            self.message = "Connect to read hardware status".into();
        }
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.connected || self.reading || self.tracking || self.pulse_busy {
            return;
        }
        self.telemetry_cycle = true;
        self.generation = self.generation.wrapping_add(1);
        self.remaining = BspAttribute::ALL.iter().copied().rev().collect();
        self.next(cx);
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        if self.connected {
            if let Some(attribute) = self.remaining.pop() {
                self.reading = true;
                self.message = format!("Reading {}…", label(attribute).to_lowercase());
                self.connection.send(Request::ReadBsp {
                    id: self.generation,
                    attribute,
                });
                cx.notify();
                return;
            }
        }
        self.reading = false;
        if self.telemetry_cycle {
            let read = |id, offset| {
                self.values
                    .get(&id)
                    .and_then(|value| value.as_ref().ok())
                    .and_then(|bytes| word(bytes, offset))
            };
            self.history.push(Sample {
                at: Instant::now(),
                bus_hz: read(17, 0),
                timer_hz: read(17, 4),
                fan_mode: read(18, 0),
                fan_power: read(19, 0),
            });
            self.telemetry_cycle = false;
        }
        if self.tracking {
            self.message = format!("Monitoring hardware. {} samples", self.history.len());
            let generation = self.generation;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let _ = this.update(cx, |view, cx| {
                    if view.connected && view.tracking && view.generation == generation {
                        view.begin_sample(cx);
                    }
                });
            })
            .detach();
        } else {
            self.message = "Hardware status read. Values are separate observations".into();
        }
        cx.notify();
    }

    fn begin_sample(&mut self, cx: &mut Context<Self>) {
        self.telemetry_cycle = true;
        self.remaining = BspAttribute::ALL
            .iter()
            .copied()
            .filter(|attribute| matches!(attribute.id(), 17..=19))
            .rev()
            .collect();
        self.next(cx);
    }

    fn toggle_monitoring(&mut self, cx: &mut Context<Self>) {
        if self.tracking {
            self.tracking = false;
            self.telemetry_cycle = false;
            self.generation = self.generation.wrapping_add(1);
            self.remaining.clear();
            self.reading = false;
            self.message = "Monitoring paused".into();
        } else if self.connected && !self.reading && !self.pulse_busy {
            self.tracking = true;
            self.generation = self.generation.wrapping_add(1);
            self.begin_sample(cx);
        }
        cx.notify();
    }

    pub fn show(
        &mut self,
        id: u64,
        attribute: BspAttribute,
        result: Result<Vec<u8>, String>,
        cx: &mut Context<Self>,
    ) {
        if id != self.generation || !self.connected {
            return;
        }
        self.values.insert(attribute.id(), result);
        self.next(cx);
    }

    fn pulse(&mut self, color: u32, cx: &mut Context<Self>) {
        if !self.connected || self.pulse_busy || self.reading || self.tracking {
            return;
        }
        let duration = self.duration.read(cx).text().parse::<u32>();
        let Ok(duration_ms @ 100..=5000) = duration else {
            self.message = "Enter a preview duration from 100 to 5000 milliseconds".into();
            cx.notify();
            return;
        };
        self.pulse_busy = true;
        self.message = "Requesting LED preview…".into();
        self.connection.send(Request::PulseLed {
            id: self.generation,
            color,
            duration_ms,
        });
        cx.notify();
    }

    pub fn pulse_reply(&mut self, id: u64, result: Result<u32, String>, cx: &mut Context<Self>) {
        if id != self.generation || !self.connected {
            return;
        }
        match result {
            Ok(ticket) => {
                self.ticket = Some(ticket);
                self.message = "LED preview queued".into();
                self.poll(cx);
            }
            Err(error) => {
                self.pulse_busy = false;
                self.message = format!("LED preview refused. {error}");
            }
        }
        cx.notify();
    }

    fn poll(&mut self, _: &mut Context<Self>) {
        self.connection.send(Request::BspLedStatus {
            id: self.generation,
        });
    }

    pub fn pulse_status(
        &mut self,
        id: u64,
        result: Result<BspLedStatus, String>,
        cx: &mut Context<Self>,
    ) {
        if id != self.generation || !self.connected {
            return;
        }
        match result {
            Ok(status) => {
                let pending = matches!(status.state, BspLedState::Queued | BspLedState::Active);
                self.pulse_busy = pending;
                self.message = match status.state {
                    BspLedState::Idle => "No LED preview requested".into(),
                    BspLedState::Queued => "LED preview queued".into(),
                    BspLedState::Active => {
                        "LED preview active. The original value will be restored".into()
                    }
                    BspLedState::Restored => "Original LED value restored and verified".into(),
                    BspLedState::Failed => {
                        format!("LED preview failed. BSP status {}", status.error)
                    }
                    BspLedState::Cancelled => "LED preview stopped for crash handling".into(),
                };
                if self.ticket.is_some_and(|ticket| ticket != status.ticket) {
                    self.pulse_busy = false;
                    self.message = "LED preview status belongs to another request".into();
                    cx.notify();
                    return;
                }
                if pending {
                    let generation = self.generation;
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(250))
                            .await;
                        let _ = this.update(cx, |view, cx| {
                            if view.connected && view.generation == generation && view.pulse_busy {
                                view.poll(cx);
                            }
                        });
                    })
                    .detach();
                }
            }
            Err(error) => {
                self.pulse_busy = false;
                self.message = format!("Cannot read LED preview status. {error}");
            }
        }
        cx.notify();
    }
}

fn metric_card(title: &str, value: String, detail: &str) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_1()
        .p_3()
        .rounded(px(theme::PANEL_RADIUS))
        .bg(theme::panel())
        .child(div().text_color(theme::muted()).child(title.to_string()))
        .child(
            div()
                .text_size(px(theme::TITLE_SIZE))
                .text_color(theme::title())
                .child(value),
        )
        .child(
            div()
                .text_size(px(theme::SMALL_SIZE))
                .text_color(theme::muted())
                .child(detail.to_string()),
        )
}

impl Render for HardwareView {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let available = self.connected && !self.reading && !self.pulse_busy && !self.tracking;
        let mut rows = div().flex().flex_col().gap_1();
        for attribute in BspAttribute::ALL {
            let (value, color) = match self.values.get(&attribute.id()) {
                Some(Ok(bytes)) => (value_text(attribute, bytes), theme::text()),
                Some(Err(error)) => (error.clone(), theme::nose()),
                None => ("Not read".into(), theme::muted()),
            };
            let read = button(("bsp-read", attribute.id() as usize), "Read");
            rows = rows.child(
                div()
                    .flex()
                    .gap_3()
                    .items_center()
                    .py_2()
                    .child(div().w(px(160.)).flex_shrink_0().child(label(attribute)))
                    .child(
                        div()
                            .id(("bsp-value", attribute.id() as usize))
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .font_family(theme::data_font())
                            .text_size(theme::data_size())
                            .text_color(color)
                            .tooltip(tooltip(value.clone()))
                            .child(value),
                    )
                    .child(if available {
                        read.on_click(cx.listener(move |view, _, _, cx| {
                            view.generation = view.generation.wrapping_add(1);
                            view.telemetry_cycle = false;
                            view.remaining = vec![attribute];
                            view.next(cx);
                        }))
                    } else {
                        dimmed(read)
                    }),
            );
        }
        let refresh = button("bsp-refresh", "Refresh readings");
        let monitor = button(
            "bsp-monitor",
            if self.tracking {
                "Pause monitoring"
            } else {
                "Start monitoring"
            },
        );
        let mut controls = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(div().child("LED preview duration"))
            .child(self.duration.clone())
            .child(div().text_color(theme::muted()).child("ms"));
        for (color, name) in [(0x20, "Blue"), (0x08, "Red"), (0x28, "Purple")] {
            let preview = button(
                ("bsp-led", color as usize),
                format!("Preview {}", name.to_lowercase()),
            );
            controls = controls.child(if available {
                preview.on_click(cx.listener(move |view, _, _, cx| view.pulse(color, cx)))
            } else {
                dimmed(preview)
            });
        }
        let latest = self.history.latest();
        let bus = latest
            .and_then(|sample| sample.bus_hz)
            .map(|hz| format!("{:.3} MHz", f64::from(hz) / 1_000_000.))
            .unwrap_or_else(|| "Not read".into());
        let fan = latest
            .and_then(|sample| sample.fan_mode)
            .map(|value| match value {
                0 => "Low".into(),
                1 => "High".into(),
                other => format!("Unknown ({other})"),
            })
            .unwrap_or_else(|| "Not read".into());
        let mut metrics = div().flex().flex_wrap().gap_2();
        for (index, (metric, name)) in [
            (Metric::BusClock, "Bus clock"),
            (Metric::TimerClock, "Timer reference"),
            (Metric::FanMode, "Fan mode"),
            (Metric::FanPower, "Fan power"),
        ]
        .into_iter()
        .enumerate()
        {
            metrics = metrics.child(
                button(("telemetry-metric", index), name)
                    .text_color(if self.metric == metric {
                        theme::heading()
                    } else {
                        theme::muted()
                    })
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.metric = metric;
                        cx.notify();
                    })),
            );
        }
        div().flex().flex_col().size_full().min_w_0().gap_3()
            .when(!self.connected, |view| view.child(
                div().p_3().rounded(px(theme::PANEL_RADIUS)).bg(theme::panel())
                    .child(div().text_size(px(theme::SMALL_SIZE)).text_color(theme::muted()).child("Connect to a console, then refresh readings to inspect hardware status."))
            ))
            .child(div().flex().items_center().flex_wrap().gap_2()
                .child(if self.tracking || available { monitor.on_click(cx.listener(|view, _, _, cx| view.toggle_monitoring(cx))) } else { dimmed(monitor) })
                .child(if available { refresh.on_click(cx.listener(|view, _, _, cx| view.refresh(cx))) } else { dimmed(refresh) })
                .child(button("hardware-details", if self.details { "Show graphs" } else { "Show raw readings" }).on_click(cx.listener(|view, _, _, cx| { view.details = !view.details; cx.notify(); }))))
            .when(!self.details, |view| view.child(div().flex().gap_3()
                .child(metric_card("System bus", bus, "BSP ClockInfo reference"))
                .child(metric_card("Fan mode", fan, "Control state; RPM unavailable"))))
            .child(div().text_color(theme::muted()).child(self.message.clone()))
            .child(div().relative().flex().flex_col().flex_1().min_h_0().overflow_hidden().rounded(px(theme::PANEL_RADIUS)).bg(theme::panel())
                .when(self.details, |panel| panel.child(div().id("bsp-readings").size_full().p_4().overflow_y_scroll().track_scroll(&self.scroll).child(rows)).child(self.scrollbar.element()))
                .when(!self.details, |panel| panel.p_3().gap_2().child(metrics)
                    .child(self.history.chart(self.metric, Instant::now()))
                    .when(self.history.len() == 0, |panel| panel.child(div().text_color(theme::muted()).text_size(px(theme::SMALL_SIZE)).child("Start monitoring to collect readings. Missing samples leave gaps.")))))
            .child(div().rounded(px(theme::PANEL_RADIUS)).p_3().bg(theme::panel()).flex().flex_col().gap_2()
                .child(button("hardware-led-toggle", if self.led_controls { "Hide LED preview" } else { "LED preview" })
                    .on_click(cx.listener(|view, _, _, cx| { view.led_controls = !view.led_controls; cx.notify(); })))
                .when(self.led_controls, |panel| panel.child(controls)
                    .child(div().text_size(px(theme::SMALL_SIZE)).text_color(theme::muted()).child("Temporarily changes the console's notification LED, then restores its original value. Crash handling takes priority."))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bsp_values_do_not_invent_units_or_decode_unresolved_fields() {
        let battery = BspAttribute::ALL
            .into_iter()
            .find(|attribute| attribute.id() == 11)
            .unwrap();
        assert_eq!(value_text(battery, &[0, 0, 0, 1]), "Yes");
        assert_eq!(value_text(battery, &[0, 0, 0, 2]), "0x00000002");
        let ppc = BspAttribute::ALL
            .into_iter()
            .find(|attribute| attribute.id() == 12)
            .unwrap();
        assert_eq!(
            value_text(ppc, &[0, 0, 0, 3, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0, 0]),
            "3 cores, active mask 0x00000007"
        );
    }
}
