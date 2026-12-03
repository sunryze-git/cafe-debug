use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use gpui::{Context, Rgba, div, prelude::*, px, rgb};
use protocol::{BspAttribute, BspLedState, BspLedStatus};

use crate::connection::{Connection, Request};
use crate::telemetry::{History, Metric, Sample, word};
use crate::theme;
use crate::widgets::{Card, Pressed, button, dimmed, panel, segment, segments, tooltip};

/// How often the open monitor reads the console's hardware status
const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);
/// The notification LED's attribute; read with every sample so the panel shows the LED as it is
const LED_ATTRIBUTE: u32 = 8;

/// What one colour of the notification LED does
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lamp {
    Off,
    On,
    Blink,
}

/// The colours of the notification LED with their on and blink bits, as wiiubrew's /dev/bsp/SMC
/// page lists them. A blink bit shows only together with its colour bit.
const COLOURS: [(&str, u8, u8, u32); 3] = [
    ("Blue", 0x20, 0x10, 0x3d8bff),
    ("Red", 0x08, 0x04, 0xff3b3b),
    ("Orange", 0x02, 0x01, 0xffa020),
];

/// How long a new LED value stays; 0 keeps it until Restore original
const HOLDS: [(&str, u32); 3] = [("1 s", 1000), ("5 s", 5000), ("Until restored", 0)];

fn led_value(lamps: [Lamp; 3]) -> u8 {
    COLOURS
        .iter()
        .zip(lamps)
        .map(|(&(_, on, blink, _), lamp)| match lamp {
            Lamp::Off => 0,
            Lamp::On => on,
            Lamp::Blink => on | blink,
        })
        .fold(0, |value, bits| value | bits)
}

fn lamps(value: u8) -> [Lamp; 3] {
    COLOURS.map(
        |(_, on, blink, _)| match (value & on != 0, value & blink != 0) {
            (false, _) => Lamp::Off,
            (true, false) => Lamp::On,
            (true, true) => Lamp::Blink,
        },
    )
}

fn describe(lamps: [Lamp; 3]) -> String {
    let lit = COLOURS
        .iter()
        .zip(lamps)
        .filter(|(_, lamp)| *lamp != Lamp::Off)
        .map(|((name, ..), lamp)| match lamp {
            Lamp::Blink => format!("{name} blinking"),
            _ => (*name).to_string(),
        })
        .collect::<Vec<_>>();
    if lit.is_empty() {
        "Off".into()
    } else {
        lit.join(", ")
    }
}

/// A round lamp in a white bezel. Each lit colour takes its own slice of the face, so a mix stays
/// readable; a blinking colour is drawn faded. A value that was not read leaves the face hollow.
fn lamp(lamps: Option<[Lamp; 3]>, extent: f32) -> impl IntoElement {
    let lit = lamps.map(|lamps| {
        COLOURS
            .iter()
            .zip(lamps)
            .filter(|(_, lamp)| *lamp != Lamp::Off)
            .map(|(&(.., colour), lamp)| {
                let colour = rgb(colour);
                if lamp == Lamp::Blink {
                    Rgba { a: 0.45, ..colour }
                } else {
                    colour
                }
            })
            .collect::<Vec<Rgba>>()
    });
    let glow = lit.as_ref().and_then(|lit| lit.first().copied());

    let face = div()
        .relative()
        .size(px(extent * 0.62))
        .rounded_full()
        .overflow_hidden()
        .border_1();
    let face = match &lit {
        None => face.bg(theme::panel_sunken()).border_color(theme::border()),
        Some(lit) if lit.is_empty() => face.bg(rgb(0x4d5a60)).border_color(gpui::rgba(0x00000033)),
        Some(lit) => face
            .bg(rgb(0x4d5a60))
            .border_color(gpui::rgba(0x00000033))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .children(lit.iter().enumerate().map(|(index, &colour)| {
                        // GPUI clips children to a rectangle, so the outer slices round themselves
                        div()
                            .flex_1()
                            .h_full()
                            .bg(colour)
                            .when(index == 0, |slice| slice.rounded_l_full())
                            .when(index + 1 == lit.len(), |slice| slice.rounded_r_full())
                    })),
            ),
    };

    div()
        .flex_none()
        .size(px(extent))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(theme::control_surface())
        .border_1()
        .border_color(theme::border())
        .shadow(theme::control_shadow())
        .child(
            face.when_some(glow, |light, glow| {
                light.shadow(vec![gpui::BoxShadow {
                    color: Rgba { a: 1., ..glow }.into(),
                    offset: gpui::point(px(0.), px(0.)),
                    blur_radius: px(extent * 0.3),
                    spread_radius: px(0.),
                }])
            })
            .when(lit.is_some(), |light| {
                light.child(
                    div()
                        .absolute()
                        .top(px(extent * 0.06))
                        .left(px(extent * 0.16))
                        .w(px(extent * 0.3))
                        .h(px(extent * 0.16))
                        .rounded_full()
                        .bg(gpui::rgba(0xffffff8c)),
                )
            }),
        )
}

pub struct HardwareView {
    connection: Connection,
    connected: bool,
    /// The monitor is on screen, so it samples
    active: bool,
    generation: u64,
    remaining: Vec<BspAttribute>,
    reading: bool,
    values: BTreeMap<u32, Result<Vec<u8>, String>>,
    history: History,
    metric: Metric,
    tracking: bool,
    telemetry_cycle: bool,
    details: bool,
    message: String,
    /// Separate from `generation`, so LED requests carry on while sampling restarts
    led_generation: u64,
    led_choice: [Lamp; 3],
    hold_ms: u32,
    pulse_busy: bool,
    ticket: Option<u32>,
    led_message: String,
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
        20 => "Power failure state",
        21 => "RTC SRAM",
        22 => "Controller system error",
        23 => "GamePad radio reset support",
        24 => "Wake timer",
        25 => "Wake timer enabled",
        26 => "Woken by timer",
        27 => "Off timer",
        28 => "Off timer enabled",
        29 => "Memory performance counters",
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

    if attribute.id() == 20
        && let [state] = bytes
    {
        return power_failure_text(*state);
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

/// The error bits MCP's event poller logs from `SMC/PowerFailureState`
fn power_failure_text(state: u8) -> String {
    const ERRORS: [&str; 4] = [
        "front USB error",
        "rear USB error",
        "POWER button error",
        "EJECT button error",
    ];
    let mut parts: Vec<String> = ERRORS
        .iter()
        .enumerate()
        .filter(|(bit, _)| state & (1 << bit) != 0)
        .map(|(_, error)| (*error).to_string())
        .collect();
    if state & 0xf0 != 0 {
        parts.push(format!("other bits 0x{:02x}", state & 0xf0));
    }
    if parts.is_empty() {
        "None".into()
    } else {
        parts.join(", ")
    }
}

impl HardwareView {
    pub fn new(connection: Connection, _: &mut Context<Self>) -> Self {
        Self {
            connection,
            connected: false,
            active: false,
            generation: 0,
            remaining: Vec::new(),
            reading: false,
            values: BTreeMap::new(),
            history: History::default(),
            metric: Metric::BusClock,
            tracking: false,
            telemetry_cycle: false,
            details: false,
            message: "Connect to a console to monitor its hardware".into(),
            led_generation: 0,
            led_choice: [Lamp::On, Lamp::Off, Lamp::Off],
            hold_ms: 1000,
            pulse_busy: false,
            ticket: None,
            led_message: String::new(),
        }
    }

    pub fn set_connected(&mut self, connected: bool, cx: &mut Context<Self>) {
        self.connected = connected;

        if connected {
            self.message = "Waiting for the first reading…".into();
            if self.active {
                self.start(cx);
            }
        } else {
            self.generation = self.generation.wrapping_add(1);
            self.led_generation = self.led_generation.wrapping_add(1);

            self.tracking = false;
            self.telemetry_cycle = false;
            self.history.clear();
            self.remaining.clear();
            self.reading = false;
            self.pulse_busy = false;
            self.ticket = None;

            self.values.clear();
            self.message = "Connect to a console to monitor its hardware".into();
            self.led_message.clear();
        }

        cx.notify();
    }

    /// Samples while the monitor is open and stops when it is left
    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.active == active {
            return;
        }

        self.active = active;

        if active {
            self.start(cx);
        } else if self.tracking {
            self.tracking = false;
            self.telemetry_cycle = false;
            self.generation = self.generation.wrapping_add(1);
            self.remaining.clear();
            self.reading = false;
        }

        cx.notify();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if self.connected && !self.tracking {
            self.tracking = true;
            self.generation = self.generation.wrapping_add(1);
            self.begin_sample(cx);
        }
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        if self.connected
            && let Some(attribute) = self.remaining.pop()
        {
            self.reading = true;
            self.connection.send(Request::ReadBsp {
                id: self.generation,
                attribute,
            });
            return;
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
            let samples = self.history.len();
            self.message = format!(
                "Live · every {} s · {samples} {}",
                SAMPLE_INTERVAL.as_secs(),
                if samples == 1 { "sample" } else { "samples" }
            );

            let generation = self.generation;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SAMPLE_INTERVAL).await;
                let _ = this.update(cx, |view, cx| {
                    if view.connected && view.tracking && view.generation == generation {
                        view.begin_sample(cx);
                    }
                });
            })
            .detach();
        }

        cx.notify();
    }

    /// Reads the graphed values and the LED, or every value while the raw readings are shown
    fn begin_sample(&mut self, cx: &mut Context<Self>) {
        self.telemetry_cycle = true;
        let details = self.details;
        self.remaining = BspAttribute::ALL
            .iter()
            .copied()
            .filter(|attribute| details || matches!(attribute.id(), LED_ATTRIBUTE | 17..=19))
            .rev()
            .collect();
        self.next(cx);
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

    fn current_led(&self) -> Option<u8> {
        self.values
            .get(&LED_ATTRIBUTE)
            .and_then(|value| value.as_ref().ok())
            .and_then(|bytes| bytes.first().copied())
    }

    fn set_led(&mut self, cx: &mut Context<Self>) {
        if !self.connected || self.pulse_busy {
            return;
        }

        self.pulse_busy = true;
        self.ticket = None;
        self.led_message = "Sending…".into();
        self.connection.send(Request::PulseLed {
            id: self.led_generation,
            color: u32::from(led_value(self.led_choice)),
            duration_ms: self.hold_ms,
        });

        cx.notify();
    }

    fn restore_led(&mut self, cx: &mut Context<Self>) {
        let Some(ticket) = self.ticket.filter(|_| self.connected && self.pulse_busy) else {
            return;
        };

        self.led_message = "Restoring the original value…".into();
        self.connection.send(Request::RestoreLed {
            id: self.led_generation,
            ticket,
        });

        cx.notify();
    }

    pub fn pulse_reply(&mut self, id: u64, result: Result<u32, String>, cx: &mut Context<Self>) {
        if id != self.led_generation || !self.connected {
            return;
        }

        match result {
            Ok(ticket) => {
                self.ticket = Some(ticket);
                self.led_message = "Queued".into();
                self.poll(cx);
            }
            Err(error) => {
                self.pulse_busy = false;

                let legacy = matches!(led_value(self.led_choice), 0x20 | 0x08 | 0x28);
                self.led_message = if legacy && self.hold_ms != 0 {
                    format!("The console did not accept the LED value. {error}")
                } else {
                    format!(
                        "The console did not accept the LED value. Older agents only accept blue, red or purple for up to 5 seconds; update the agent from Dashboard to use the other options. {error}"
                    )
                };
            }
        }

        cx.notify();
    }

    pub fn restore_reply(&mut self, id: u64, result: Result<(), String>, cx: &mut Context<Self>) {
        if id != self.led_generation || !self.connected {
            return;
        }

        if let Err(error) = result {
            self.led_message = format!(
                "Restoring early needs a newer agent. A timed value still goes back on its own when the time runs out. {error}"
            );
            cx.notify();
        }
    }

    fn poll(&mut self, _: &mut Context<Self>) {
        self.connection.send(Request::BspLedStatus {
            id: self.led_generation,
        });
    }

    pub fn pulse_status(
        &mut self,
        id: u64,
        result: Result<BspLedStatus, String>,
        cx: &mut Context<Self>,
    ) {
        if id != self.led_generation || !self.connected {
            return;
        }

        match result {
            Ok(status) => {
                if self.ticket.is_some_and(|ticket| ticket != status.ticket) {
                    self.pulse_busy = false;
                    self.led_message = "The LED was changed by another request".into();
                    cx.notify();
                    return;
                }

                let pending = matches!(status.state, BspLedState::Queued | BspLedState::Active);
                self.pulse_busy = pending;

                self.led_message = match status.state {
                    BspLedState::Idle => String::new(),
                    BspLedState::Queued => "Queued".into(),
                    BspLedState::Active if status.duration_ms == 0 => {
                        format!(
                            "Showing until restored. Original value {:#04x}",
                            status.original
                        )
                    }
                    BspLedState::Active => format!(
                        "Showing for {:.1} s. Original value {:#04x}",
                        f64::from(status.duration_ms) / 1000.,
                        status.original
                    ),
                    BspLedState::Restored => "Original value restored and read back".into(),
                    BspLedState::Failed => {
                        format!("The LED write failed. BSP status {}", status.error)
                    }
                    BspLedState::Cancelled => {
                        "Stopped because the console crashed; the LED now shows the crash pattern"
                            .into()
                    }
                };

                if pending {
                    let generation = self.led_generation;
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(250))
                            .await;
                        let _ = this.update(cx, |view, cx| {
                            if view.connected
                                && view.led_generation == generation
                                && view.pulse_busy
                            {
                                view.poll(cx);
                            }
                        });
                    })
                    .detach();
                }
            }
            Err(error) => {
                self.pulse_busy = false;
                self.led_message = format!("Could not read the status of the LED request. {error}");
            }
        }

        cx.notify();
    }

    fn led_panel(&self, cx: &mut Context<Self>) -> gpui::Div {
        let current = self.current_led();
        let choice = self.led_choice;
        let mut rows = div().flex().flex_col().gap_2();

        for (index, &(name, ..)) in COLOURS.iter().enumerate() {
            let mut modes = segments();

            for (mode_index, (mode, label)) in
                [(Lamp::Off, "Off"), (Lamp::On, "On"), (Lamp::Blink, "Blink")]
                    .into_iter()
                    .enumerate()
            {
                modes = modes.child(
                    segment(
                        ("led-mode", index * 3 + mode_index),
                        label,
                        choice[index] == mode,
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.led_choice[index] = mode;
                        cx.notify();
                    })),
                );
            }

            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(72.)).child(name))
                    .child(modes),
            );
        }

        let mut holds = segments();

        for (index, (label, ms)) in HOLDS.into_iter().enumerate() {
            holds = holds.child(
                segment(("led-hold", index), label, self.hold_ms == ms).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.hold_ms = ms;
                        cx.notify();
                    },
                )),
            );
        }

        let set = button("led-set", "Set LED");
        let restore = button("led-restore", "Restore original");
        let can_set = self.connected && !self.pulse_busy;
        let can_restore = self.connected && self.pulse_busy && self.ticket.is_some();
        let indicator = |title: &'static str, value: Option<u8>| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(lamp(value.map(lamps), 44.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(theme::small_size()))
                                .text_color(theme::muted())
                                .child(title),
                        )
                        .child(value.map_or_else(
                            || "Not read".to_string(),
                            |value| format!("{}  ·  {value:#04x}", describe(lamps(value))),
                        )),
                )
        };

        let led_note = "The LED goes back to its original value when the time runs out or when you choose Restore original. A crash replaces it with the crash pattern. The bit meanings come from wiiubrew and have not been checked on a console yet.";
        panel("Notification LED")
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_6()
                    .child(indicator("Now", current))
                    .child(indicator("New value", Some(led_value(choice)))),
            )
            .child(rows)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(72.)).child("Keep for"))
                    .child(holds),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(if can_set {
                        set.on_click(cx.listener(|view, _, _, cx| view.set_led(cx)))
                    } else {
                        dimmed(set).tooltip(tooltip(if self.connected {
                            "Restore the original value before setting another."
                        } else {
                            "Connect to a console first."
                        }))
                    })
                    .child(if can_restore {
                        restore.on_click(cx.listener(|view, _, _, cx| view.restore_led(cx)))
                    } else {
                        dimmed(restore)
                    })
                    .child(
                        div()
                            .text_color(theme::muted())
                            .child(self.led_message.clone()),
                    ),
            )
            .child(
                div()
                    .text_size(px(theme::small_size()))
                    .text_color(theme::muted())
                    .child(led_note),
            )
    }
}

fn metric_card(title: &str, value: String, detail: &str) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(200.))
        .gap_1()
        .p_3()
        .card()
        .child(div().text_color(theme::muted()).child(title.to_string()))
        .child(
            div()
                .text_size(px(theme::TITLE_SIZE))
                .text_color(theme::title())
                .child(value),
        )
        .child(
            div()
                .text_size(px(theme::small_size()))
                .text_color(theme::muted())
                .child(detail.to_string()),
        )
}

impl Render for HardwareView {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let fan_power = latest
            .and_then(|sample| sample.fan_power)
            .map(|value| match value {
                0 => "Off".into(),
                1 => "On".into(),
                other => format!("Unknown ({other})"),
            })
            .unwrap_or_else(|| "Not read".into());
        let mut metrics = segments();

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
                segment(("telemetry-metric", index), name, self.metric == metric).on_click(
                    cx.listener(move |view, _, _, cx| {
                        view.metric = metric;
                        cx.notify();
                    }),
                ),
            );
        }

        let mut rows = div().flex().flex_col();

        for attribute in BspAttribute::ALL {
            let (value, color) = match self.values.get(&attribute.id()) {
                Some(Ok(bytes)) => (value_text(attribute, bytes), theme::text()),
                Some(Err(error)) => (error.clone(), theme::nose()),
                None => ("Not read".into(), theme::muted()),
            };

            rows = rows.child(
                div()
                    .flex()
                    .gap_3()
                    .items_center()
                    .py_1()
                    .child(div().w(px(200.)).flex_shrink_0().child(label(attribute)))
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
                    ),
            );
        }

        let details = button(
            "hardware-details",
            if self.details {
                "Hide all values"
            } else {
                "Show all values"
            },
        )
        .pressed(self.details)
        .on_click(cx.listener(|view, _, _, cx| {
            view.details = !view.details;
            cx.notify();
        }));

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(metric_card("System bus", bus, "BSP ClockInfo reference"))
                    .child(metric_card(
                        "Fan",
                        fan,
                        "GPIO control latch; RPM unavailable",
                    ))
                    .child(metric_card("Fan power", fan_power, "GPIO control latch")),
            )
            .child(
                panel("Hardware")
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_3()
                            .child(metrics)
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_size(px(theme::small_size()))
                                    .text_color(theme::muted())
                                    .child(self.message.clone()),
                            )
                            .child(details),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .h(px(200.))
                            .child(self.history.chart(self.metric, Instant::now())),
                    )
                    .when(self.details, |panel| {
                        panel.child(
                            div()
                                .pt_2()
                                .border_t_1()
                                .border_color(theme::border())
                                .child(rows),
                        )
                    }),
            )
            .child(self.led_panel(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_failure_state_names_each_error_bit() {
        assert_eq!(power_failure_text(0), "None");
        assert_eq!(
            power_failure_text(0x05),
            "front USB error, POWER button error"
        );
        assert_eq!(
            power_failure_text(0x1a),
            "rear USB error, EJECT button error, other bits 0x10"
        );
    }

    #[test]
    fn led_choices_map_to_the_colour_and_blink_bits() {
        assert_eq!(led_value([Lamp::On, Lamp::Off, Lamp::Off]), 0x20);
        assert_eq!(led_value([Lamp::On, Lamp::On, Lamp::Off]), 0x28);
        assert_eq!(led_value([Lamp::Blink, Lamp::Blink, Lamp::Blink]), 0x3f);
        assert_eq!(led_value([Lamp::Off, Lamp::Off, Lamp::Off]), 0);

        for value in 0..=0x3f_u8 {
            let decoded = lamps(value);
            // A blink bit without its colour bit shows nothing, so only valid bytes round trip
            if COLOURS
                .iter()
                .all(|&(_, on, blink, _)| value & blink == 0 || value & on != 0)
            {
                assert_eq!(led_value(decoded), value);
            }
        }

        assert_eq!(describe(lamps(0x2c)), "Blue, Red blinking");
        assert_eq!(describe(lamps(0)), "Off");
    }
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
