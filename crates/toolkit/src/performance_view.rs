//! Live and saved frame captures, with an explicitly labeled synthetic demo.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use gpui::{
    Bounds, Context, Entity, PathBuilder, PathPromptOptions, ScrollHandle, Window, canvas, div,
    fill, point, prelude::*, px, rgb, size,
};

use crate::connection::{Connection, Request};
use crate::cpu_monitor::CpuMonitor;
use crate::hardware_view::HardwareView;
use crate::performance::{Capture, Frame, ResourceSample, ZoneStat};
use crate::scrollbar::{Scrollbar, Scrolled};
use crate::theme;
use crate::widgets::{button, dimmed, panel, primary_button, segment, segments};

const MAX_CAPTURE_BYTES: u64 = 8 * 1024 * 1024;
const CHART_FRAMES: usize = 120;
const MAX_ZONE_ROWS: usize = 160;
const MAX_THREAD_ROWS: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Overview,
    Resources,
    Frames,
    Zones,
    Threads,
}

impl Page {
    const ALL: [Self; 5] = [
        Self::Overview,
        Self::Resources,
        Self::Frames,
        Self::Zones,
        Self::Threads,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Resources => "CPU & memory",
            Self::Frames => "Frames",
            Self::Zones => "Zones",
            Self::Threads => "Threads",
        }
    }
}

struct LoadedCapture {
    capture: Capture,
    zone_stats: Vec<ZoneStat>,
    thread_zone_ms: Vec<f64>,
    thread_zones: Vec<Vec<usize>>,
    average_ms: f64,
    p95_ms: f64,
    duration_ms: f64,
    over_30_fps: usize,
    over_60_fps: usize,
    source: String,
    resources: ResourceGraphs,
}

impl LoadedCapture {
    fn new(capture: Capture, source: String) -> Self {
        let zone_stats = capture.zone_stats();
        let average_ms = capture.average_frame_ms();
        let p95_ms = capture.p95_frame_ms();
        let duration_ms = capture.duration_ms();
        let over_30_fps = capture
            .frames
            .iter()
            .filter(|frame| frame_exceeds_target(frame, capture.tick_hz, 30.))
            .count();
        let over_60_fps = capture
            .frames
            .iter()
            .filter(|frame| frame_exceeds_target(frame, capture.tick_hz, 60.))
            .count();
        let mut thread_zone_ms = vec![0.; capture.threads.len()];
        let thread_indices: HashMap<_, _> = capture
            .threads
            .iter()
            .enumerate()
            .map(|(index, thread)| (thread.id, index))
            .collect();
        let mut thread_zones = vec![Vec::new(); capture.threads.len()];

        for (zone_index, zone) in capture.zones.iter().enumerate() {
            if let Some(&index) = thread_indices.get(&zone.thread_id) {
                thread_zone_ms[index] += capture.milliseconds(zone.end.saturating_sub(zone.start));
                thread_zones[index].push(zone_index);
            }
        }

        let resources = ResourceGraphs::new(&capture);

        Self {
            capture,
            zone_stats,
            thread_zone_ms,
            thread_zones,
            average_ms,
            p95_ms,
            duration_ms,
            over_30_fps,
            over_60_fps,
            source,
            resources,
        }
    }
}

pub struct PerformanceView {
    loaded: Option<LoadedCapture>,
    scroll: ScrollHandle,
    scrollbar: Scrollbar,
    page: Page,
    target_ms: f64,
    selected_frame: Option<usize>,
    chart_start: usize,
    generation: u64,
    loading: bool,
    error: Option<String>,
    console: Option<String>,
    live_cancel: Option<Arc<AtomicBool>>,
    live_status: Option<String>,
    connection: Connection,
    cpu: CpuMonitor,
    cpu_generation: u64,
    hardware: Entity<HardwareView>,
    /// The monitor is on screen, so it samples
    active: bool,
    /// The live subscription is waiting for an instrumented application to send its first frames
    listening: bool,
}

impl PerformanceView {
    pub fn new(
        connection: Connection,
        hardware: Entity<HardwareView>,
        _: &mut Context<Self>,
    ) -> Self {
        let scroll = ScrollHandle::new();
        Self {
            scrollbar: Scrollbar::new(Scrolled::Area(scroll.clone())),
            scroll,
            loaded: None,
            page: Page::Overview,
            target_ms: 1000. / 60.,
            selected_frame: None,
            chart_start: 0,
            generation: 0,
            loading: false,
            error: None,
            console: None,
            live_cancel: None,
            live_status: None,
            connection,
            cpu: CpuMonitor::default(),
            cpu_generation: 0,
            hardware,
            active: false,
            listening: false,
        }
    }

    pub fn set_console(&mut self, console: Option<String>, cx: &mut Context<Self>) {
        if self.console != console {
            self.stop_live();
            if self.cpu.running() {
                self.cpu.stop(None);
            }
            self.console = console;
            self.sync(cx);
            cx.notify();
        }
    }

    /// Monitors the console while the page is open and stops when it is left
    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.active != active {
            self.active = active;
            self.hardware
                .update(cx, |view, cx| view.set_active(active, cx));
            self.sync(cx);
        }
    }

    /// CPU monitoring runs while the page is open; so does listening for an instrumented
    /// application, unless a capture is open
    fn sync(&mut self, cx: &mut Context<Self>) {
        let wanted = self.active && self.console.is_some();
        if wanted && !self.cpu.running() {
            self.start_cpu(cx);
        } else if !wanted && self.cpu.running() {
            self.cpu.stop(None);
            cx.notify();
        }

        if wanted && self.loaded.is_none() && !self.loading && self.live_cancel.is_none() {
            self.start_live_with(true, cx);
        } else if !wanted && self.listening {
            self.stop_live();
            cx.notify();
        }
    }

    fn start_cpu(&mut self, cx: &mut Context<Self>) {
        self.cpu.start();
        self.cpu_generation = self.cpu_generation.wrapping_add(1);
        let generation = self.cpu_generation;
        self.poll_cpu();

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(CPU_INTERVAL).await;

                let alive = this.update(cx, |view, cx| {
                    if view.cpu_generation != generation || !view.cpu.running() {
                        return false;
                    }
                    view.poll_cpu();
                    cx.notify();
                    true
                });

                if !matches!(alive, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn poll_cpu(&mut self) {
        if let Some(id) = self.cpu.next_request() {
            self.connection.send(Request::CpuTimes { id });
        }
    }

    pub fn cpu_reply(
        &mut self,
        id: u64,
        received: Instant,
        result: Result<[protocol::CpuCoreTime; protocol::CPU_CORES], String>,
        cx: &mut Context<Self>,
    ) {
        self.cpu.accept(id, received, result);
        cx.notify();
    }

    fn cpu_panel(&self, compact: bool) -> gpui::Div {
        let now = Instant::now();
        let latest = self.cpu.latest();
        let mut graphs = div().flex().flex_wrap().gap_2();

        for core in 0..3 {
            graphs = graphs.child(resource_graph(
                &format!("Core {core}"),
                latest.map_or_else(|| "—".into(), |busy| format!("{:.0}%", busy[core])),
                "Busy · 0–100% · last 60 s".into(),
                &self.cpu.series(core, now),
                [theme::cat(), rgb(0x5e86c6), rgb(0x9b71c3)][core],
                compact,
            ));
        }

        let note = self.cpu.message().map(str::to_owned).unwrap_or_else(|| {
            "How much of each core's time is spent outside its idle loop, sampled once a second. It covers the whole system, including the system menu and other processes, not only one application. Time is measured by this computer's clock.".into()
        });

        panel("System CPU")
            .when(self.console.is_none(), |panel| {
                panel.child(
                    div()
                        .text_color(theme::muted())
                        .child("Connect to a console to monitor its CPU."),
                )
            })
            .child(graphs)
            .child(
                div()
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(theme::muted())
                    .child(note),
            )
    }

    /// The live view of the console while no capture is open: CPU, hardware and the notification
    /// LED, then the ways to open a frame capture
    fn monitor(&self, cpu_panel: gpui::Div, cx: &mut Context<Self>) -> impl IntoElement {
        let recording = self.live_cancel.is_some();
        let live = primary_button(
            "perf-live",
            if recording {
                "Stop capture"
            } else {
                "Start live capture"
            },
        )
        .on_click(cx.listener(move |view, _, _, cx| {
            if recording {
                view.stop_live();
                cx.notify();
            } else {
                view.start_live(cx);
            }
        }));

        let live_note = "Live capture supports instrumented GX2 quad and Celeste builds. Frames include rendering waits; zone durations are elapsed time, not CPU use or GPU timing.";
        let captures = panel("Frame captures")
            .child(div().text_color(theme::muted()).child(
                "Frames from an instrumented application are recorded while this page is open. You can also open a saved trace or view the demo.",
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .when(
                        !self.listening && (self.console.is_some() || recording),
                        |row| row.child(live),
                    )
                    .child(
                        button("perf-open", "Open capture")
                            .on_click(cx.listener(|view, _, _, cx| view.open_capture(cx))),
                    )
                    .child(
                        button("perf-demo", "View demo")
                            .on_click(cx.listener(|view, _, _, cx| view.show_demo(cx))),
                    ),
            )
            .when_some(self.live_status.clone(), |panel, status| {
                panel.child(
                    div()
                        .text_color(if self.listening {
                            theme::muted()
                        } else {
                            theme::value()
                        })
                        .child(status),
                )
            })
            .when(self.loading, |panel| {
                panel.child(div().text_color(theme::muted()).child("Opening capture…"))
            })
            .when_some(self.error.clone(), |panel, error| {
                panel.child(div().text_color(theme::nose()).child(error))
            })
            .child(
                div()
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(theme::muted())
                    .child(live_note),
            );
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("monitor")
                    .track_scroll(&self.scroll)
                    .size_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .pr_4()
                    .pb_4()
                    .child(cpu_panel)
                    .child(self.hardware.clone())
                    .child(captures),
            )
            .child(self.scrollbar.element())
    }

    fn stop_live(&mut self) {
        if let Some(cancel) = self.live_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
            self.live_status =
                (!self.listening).then(|| "Capture stopped. The recorded frames are kept.".into());
            self.listening = false;
        }
    }

    fn start_live(&mut self, cx: &mut Context<Self>) {
        self.start_live_with(false, cx);
    }

    /// Subscribes to an instrumented application's frames. While `listening`, an application that
    /// is not running or sends nothing is waited for instead of reported, until frames arrive.
    fn start_live_with(&mut self, listening: bool, cx: &mut Context<Self>) {
        let Some(console) = self.console.clone() else {
            return;
        };

        self.stop_live();
        self.listening = listening;
        self.generation = self.generation.wrapping_add(1);
        self.loading = false;
        self.error = None;
        self.live_status = Some(if listening {
            "Listening on UDP 7971. Recording starts when an instrumented application sends frames."
                .into()
        } else {
            "Waiting for the instrumented application on UDP 7971…".into()
        });

        let cancel = Arc::new(AtomicBool::new(false));
        self.live_cancel = Some(cancel.clone());
        let latest = Arc::new(Mutex::new(None));
        let output = latest.clone();
        let worker_cancel = cancel.clone();
        std::thread::spawn(move || {
            let mut received = false;
            let result = loop {
                let attempt = (|| {
                    let mut receiver = crate::performance_live::LiveReceiver::connect(&console)?;

                    while !worker_cancel.load(Ordering::Relaxed) {
                        if let Some(capture) = receiver.poll()? {
                            received = true;
                            *output.lock().unwrap() = Some(Ok(LoadedCapture::new(
                                capture,
                                format!("Live capture · {console} · latest 600 frames"),
                            )));
                        }
                    }

                    Ok::<(), String>(())
                })();
                if attempt.is_ok() || !listening || received {
                    break attempt;
                }
                // Nothing is sending yet: subscribe again shortly
                std::thread::sleep(LISTEN_RETRY);
                if worker_cancel.load(Ordering::Relaxed) {
                    break Ok(());
                }
            };

            if let Err(error) = result {
                *output.lock().unwrap() = Some(Err(error));
            }
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if cancel.load(Ordering::Relaxed) {
                    break;
                }

                let result = latest.lock().unwrap().take();
                let keep_running = this.update(cx, |view, cx| {
                    if let Some(result) = result {
                        match result {
                            Ok(loaded) => {
                                view.listening = false;
                                view.loaded = Some(loaded);

                                let count = view.loaded.as_ref().unwrap().capture.frames.len();
                                view.selected_frame = count.checked_sub(1);
                                view.chart_start = count.saturating_sub(CHART_FRAMES);
                                view.live_status = Some(
                                    "Recording. Choose Stop capture to inspect or save the frames."
                                        .into(),
                                );
                            }
                            Err(error) => {
                                view.stop_live();
                                view.error = Some(error);
                            }
                        }

                        cx.notify();
                    }

                    view.live_cancel.is_some()
                });

                if !matches!(keep_running, Ok(true)) {
                    cancel.store(true, Ordering::Relaxed);
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn save_capture(&mut self, cx: &mut Context<Self>) {
        let Some(loaded) = self.loaded.as_ref() else {
            return;
        };

        let capture = loaded.capture.clone();
        let prompt = cx.prompt_for_new_path(std::path::Path::new("."), Some("performance.json"));

        cx.spawn(async move |this, cx| {
            let choice = match prompt.await {
                Ok(result) => {
                    result.map_err(|error| format!("Could not open save dialog: {error}"))
                }
                Err(_) => Err("The save dialog closed unexpectedly.".into()),
            };

            if let Ok(Some(path)) = choice {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        serde_json::to_vec_pretty(&capture)
                            .map_err(|e| e.to_string())
                            .and_then(|bytes| {
                                std::fs::write(path, bytes).map_err(|e| e.to_string())
                            })
                    })
                    .await;

                let _ = this.update(cx, |view, cx| {
                    match result {
                        Ok(()) => {
                            view.error = None;
                            view.live_status = Some("Capture saved.".into());
                        }
                        Err(error) => view.error = Some(format!("Could not save capture: {error}")),
                    }
                    cx.notify();
                });
            } else if let Err(error) = choice {
                let _ = this.update(cx, |view, cx| {
                    view.error = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_capture(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open performance capture".into()),
        });

        cx.spawn(async move |this, cx| match receiver.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |view, cx| view.load_path(path, cx));
                }
            }
            Ok(Err(error)) => {
                let _ = this.update(cx, |view, cx| {
                    view.error = Some(format!("Could not open capture: {error}"));
                    cx.notify();
                });
            }
            Ok(Ok(None)) => {}
            Err(_) => {
                let _ = this.update(cx, |view, cx| {
                    view.error = Some("The open dialog closed unexpectedly".into());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn load_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.stop_live();
        self.live_status = None;

        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.loading = true;
        self.error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let read_path = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let capture = read_capture(&read_path)?;
                    let filename = read_path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("capture");
                    Ok(LoadedCapture::new(
                        capture,
                        format!("Imported capture · {filename}"),
                    ))
                })
                .await;

            let _ = this.update(cx, |view, cx| {
                if view.generation != generation {
                    return;
                }

                view.loading = false;

                match replace_loaded_capture(&mut view.loaded, result) {
                    Ok(()) => view.reset_loaded_view(),
                    Err(error) => view.error = Some(error),
                }

                cx.notify();
            });
        })
        .detach();
    }

    fn install_capture(&mut self, loaded: LoadedCapture) {
        let result = replace_loaded_capture(&mut self.loaded, Ok(loaded));
        debug_assert!(result.is_ok());
        self.reset_loaded_view();
    }

    fn reset_loaded_view(&mut self) {
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));

        if let Some(loaded) = self.loaded.as_ref() {
            self.selected_frame = loaded.capture.frames.len().checked_sub(1);
            self.chart_start = loaded.capture.frames.len().saturating_sub(CHART_FRAMES);
        }

        self.page = Page::Overview;
        self.error = None;
    }

    fn show_demo(&mut self, cx: &mut Context<Self>) {
        self.stop_live();
        self.live_status = None;
        self.generation = self.generation.wrapping_add(1);
        self.loading = false;
        self.install_capture(LoadedCapture::new(
            Capture::demo(),
            "Demo capture · synthetic data".into(),
        ));
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.stop_live();
        self.live_status = None;
        self.generation = self.generation.wrapping_add(1);
        self.loaded = None;
        self.selected_frame = None;
        self.chart_start = 0;
        self.loading = false;
        self.error = None;
        self.sync(cx);
        cx.notify();
    }

    fn move_chart_window(&mut self, older: bool, cx: &mut Context<Self>) {
        let Some(loaded) = self.loaded.as_ref() else {
            return;
        };

        let max_start = loaded.capture.frames.len().saturating_sub(CHART_FRAMES);
        let next_start = if older {
            self.chart_start.saturating_sub(CHART_FRAMES)
        } else {
            self.chart_start.saturating_add(CHART_FRAMES).min(max_start)
        };

        if next_start == self.chart_start {
            return;
        }

        self.chart_start = next_start;
        let end = next_start
            .saturating_add(CHART_FRAMES)
            .min(loaded.capture.frames.len());
        if self
            .selected_frame
            .is_none_or(|index| index < next_start || index >= end)
        {
            self.selected_frame = end.checked_sub(1).or(Some(next_start));
        }

        cx.notify();
    }
}

fn replace_loaded_capture(
    current: &mut Option<LoadedCapture>,
    result: Result<LoadedCapture, String>,
) -> Result<(), String> {
    match result {
        Ok(loaded) => {
            *current = Some(loaded);
            Ok(())
        }
        Err(error) => Err(error),
    }
}

fn read_capture(path: &std::path::Path) -> Result<Capture, String> {
    let metadata =
        std::fs::metadata(path).map_err(|error| format!("Could not inspect file: {error}"))?;
    if !metadata.is_file() {
        return Err("Choose a regular JSON capture file".into());
    }

    if metadata.len() > MAX_CAPTURE_BYTES {
        return Err("The capture is larger than 8 MiB".into());
    }

    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|error| format!("Could not read capture: {error}"))?
        .take(MAX_CAPTURE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Could not read capture: {error}"))?;
    if bytes.len() as u64 > MAX_CAPTURE_BYTES {
        return Err("The capture is larger than 8 MiB".into());
    }

    let text =
        std::str::from_utf8(&bytes).map_err(|_| "The capture is not UTF-8 JSON".to_string())?;
    Capture::parse(text).map_err(|error| format!("Could not open capture: {error}"))
}

const CPU_INTERVAL: Duration = Duration::from_secs(1);
/// How long listening waits before subscribing again when no instrumented application answered
const LISTEN_RETRY: Duration = Duration::from_secs(1);
const RESOURCE_HISTORY_SECONDS: f64 = 60.;

#[derive(Default)]
struct ResourceGraphs {
    latest: Option<ResourceSample>,
    series: [Vec<Option<(f32, f32)>>; 5],
    stale: bool,
}

impl ResourceGraphs {
    fn new(capture: &Capture) -> Self {
        let end = capture.frames.last().map_or(0, |frame| frame.end);
        let span = capture.tick_hz as f64 * RESOURCE_HISTORY_SECONDS;
        let mut result = Self::default();
        let mut previous = None;

        for sample in capture.resources.iter().rev().take(240).rev() {
            let age = end.saturating_sub(sample.at) as f64;
            if age > span {
                continue;
            }

            if previous.is_some_and(|at| sample.at.saturating_sub(at) > capture.tick_hz) {
                for series in &mut result.series {
                    series.push(None);
                }
            }

            let x = (1. - age / span) as f32;

            for core in 0..3 {
                result.series[core].push(sample.cpu_percent.map(|cpu| (x, cpu[core] / 100.)));
            }

            for (index, used, total) in [
                (3, sample.mem1_used, sample.mem1_total),
                (4, sample.mem2_used, sample.mem2_total),
            ] {
                result.series[index]
                    .push((total > 0).then_some((x, used as f32 / total.max(1) as f32)));
            }

            previous = Some(sample.at);
            result.latest = Some(sample.clone());
        }

        result.stale = result
            .latest
            .as_ref()
            .is_some_and(|sample| end.saturating_sub(sample.at) > capture.tick_hz);
        result
    }
}

fn resource_graph(
    title: &str,
    value: String,
    detail: String,
    series: &[Option<(f32, f32)>],
    color: gpui::Rgba,
    compact: bool,
) -> gpui::Div {
    let points = series.to_vec();
    let available = points.iter().any(Option::is_some);
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(170.))
        .gap_1()
        .p_2()
        .rounded(px(theme::PANEL_RADIUS))
        .bg(theme::panel())
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(div().text_color(theme::heading()).child(title.to_string()))
                .child(div().text_size(px(20.)).text_color(color).child(value)),
        )
        .child(
            div()
                .relative()
                .h(px(if compact { 72. } else { 100. }))
                .w_full()
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let width = f32::from(bounds.size.width).max(1.);
                            let height = f32::from(bounds.size.height).max(1.);

                            for step in 0..=4 {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(
                                            bounds.left(),
                                            bounds.top() + px((height - 1.) * step as f32 / 4.),
                                        ),
                                        size(px(width), px(1.)),
                                    ),
                                    theme::panel_hover(),
                                ));
                            }

                            for step in 0..=6 {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(
                                            bounds.left() + px((width - 1.) * step as f32 / 6.),
                                            bounds.top(),
                                        ),
                                        size(px(1.), px(height)),
                                    ),
                                    theme::panel_hover(),
                                ));
                            }

                            let mut path = PathBuilder::stroke(px(2.));
                            let mut drawing = false;
                            let mut last = None;

                            for sample in &points {
                                if let Some((x, y)) = sample {
                                    let position = point(
                                        bounds.left() + px((width - 2.) * x.clamp(0., 1.) + 1.),
                                        bounds.top()
                                            + px((height - 4.) * (1. - y.clamp(0., 1.)) + 2.),
                                    );

                                    if drawing {
                                        path.line_to(position);
                                    } else {
                                        path.move_to(position);
                                    }

                                    drawing = true;
                                    last = Some(position);
                                } else {
                                    drawing = false;
                                }
                            }

                            if let Ok(path) = path.build() {
                                window.paint_path(path, color);
                            }

                            if let Some(position) = last {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(position.x - px(2.), position.y - px(2.)),
                                        size(px(4.), px(4.)),
                                    ),
                                    color,
                                ));
                            }
                        },
                    )
                    .size_full(),
                )
                .when(!available, |graph| {
                    graph.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(theme::SMALL_SIZE))
                            .text_color(theme::muted())
                            .child("No measurements"),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .text_size(px(theme::SMALL_SIZE))
                .text_color(theme::muted())
                .child("60 s ago")
                .child("Latest"),
        )
        .child(
            div()
                .text_size(px(theme::SMALL_SIZE))
                .text_color(theme::muted())
                .child(detail),
        )
}

fn resource_overview(graphs: &ResourceGraphs, compact: bool) -> gpui::Div {
    let mut cpu = div().flex().flex_wrap().gap_2();

    for core in 0..3 {
        let percent = graphs
            .latest
            .as_ref()
            .and_then(|sample| sample.cpu_percent)
            .map(|cpu| cpu[core]);
        cpu = cpu.child(resource_graph(
            &format!("Core {core}"),
            percent.map_or_else(|| "Unavailable".into(), |value| format!("{value:.0}%")),
            "Utilization · 0–100%".into(),
            &graphs.series[core],
            [theme::cat(), rgb(0x5e86c6), rgb(0x9b71c3)][core],
            compact,
        ));
    }

    let mut memory = div().flex().flex_wrap().gap_2();

    for (index, title) in [(3, "MEM1 · graphics"), (4, "MEM2 · application heap")] {
        let values = graphs.latest.as_ref().map(|sample| {
            if index == 3 {
                (sample.mem1_used, sample.mem1_total)
            } else {
                (sample.mem2_used, sample.mem2_total)
            }
        });

        memory = memory.child(resource_graph(
            title,
            values.map_or_else(
                || "Unavailable".into(),
                |(used, _)| format!("{:.1} MiB", used as f64 / 1048576.),
            ),
            values.map_or_else(
                || "Needs memory and CPU measurements".into(),
                |(used, total)| {
                    format!(
                        "{:.1} / {:.1} MiB · {:.0}% used",
                        used as f64 / 1048576.,
                        total as f64 / 1048576.,
                        used as f64 * 100. / total.max(1) as f64
                    )
                },
            ),
            &graphs.series[index],
            if index == 3 {
                theme::cat()
            } else {
                rgb(0x43a77b)
            },
            compact,
        ));
    }

    let note = if graphs.latest.is_none() {
        "This capture has no memory or CPU measurements. An updated instrumented application records memory and, where supported, CPU counters."
    } else if graphs.stale {
        "No new resource measurements are arriving. The graphs show the last recorded values."
    } else if graphs
        .latest
        .as_ref()
        .is_some_and(|sample| sample.cpu_percent.is_none())
    {
        "Per-core CPU counters are unavailable from this source. Memory shows graphics allocations and the application's heap, not total console memory."
    } else {
        "CPU shows per-core utilization. Memory shows graphics allocations and the application's heap, not total console memory."
    };

    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_color(theme::heading()).child("CPU & memory"))
        .child(cpu)
        .child(memory)
        .child(
            div()
                .text_size(px(theme::SMALL_SIZE))
                .text_color(theme::muted())
                .child(note),
        )
}

fn metric(title: &str, value: String, detail: impl Into<String>, compact: bool) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_1()
        .p(if compact { px(8.) } else { px(12.) })
        .rounded(px(theme::PANEL_RADIUS))
        .bg(theme::panel())
        .child(
            div()
                .text_size(px(theme::SMALL_SIZE))
                .text_color(theme::muted())
                .child(title.to_string()),
        )
        .child(
            div()
                .text_size(px(if compact { 18. } else { theme::TITLE_SIZE }))
                .text_color(theme::title())
                .child(value),
        )
        .when(!compact, |metric| {
            metric.child(
                div()
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(theme::muted())
                    .child(detail.into()),
            )
        })
}

fn frame_exceeds_target(frame: &Frame, tick_hz: u64, target_fps: f64) -> bool {
    frame.end.saturating_sub(frame.start) as f64 > (tick_hz as f64 / target_fps).ceil()
}

fn zone_color(name: &str) -> gpui::Rgba {
    let hash = name.bytes().fold(2_166_136_261u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
    });

    match hash % 5 {
        0 => theme::cat(),
        1 => rgb(0x43a77b),
        2 => rgb(0x9b71c3),
        3 => rgb(0xd7893c),
        _ => rgb(0x5e86c6),
    }
}

fn chart(
    frames: &[Frame],
    target_ms: f64,
    selected: Option<usize>,
    tick_hz: u64,
    chart_start: usize,
    cx: &mut Context<PerformanceView>,
) -> impl IntoElement {
    let start = chart_start.min(frames.len().saturating_sub(1));
    let end = start.saturating_add(CHART_FRAMES).min(frames.len());
    let slice = &frames[start..end];
    let max_ms = slice
        .iter()
        .map(|frame| (frame.end.saturating_sub(frame.start)) as f64 * 1000. / tick_hz.max(1) as f64)
        .fold(target_ms * 1.2, f64::max)
        .max(1.);

    let mut bars = div().flex().items_end().gap(px(2.)).h(px(96.)).min_w_0();
    for (offset, frame) in slice.iter().enumerate() {
        let index = start + offset;
        let ticks = frame.end.saturating_sub(frame.start);
        let duration = ticks as f64 * 1000. / tick_hz.max(1) as f64;
        let height = (duration / max_ms * 88.).clamp(3., 88.) as f32;
        let is_selected = selected == Some(index);

        let bar = div()
            .id(("perf-frame", index))
            .flex_1()
            .min_w(px(2.))
            .h(px(height))
            .rounded(px(2.))
            .bg(if frame_exceeds_target(frame, tick_hz, 1000. / target_ms) {
                theme::value()
            } else {
                theme::cat()
            })
            .when(is_selected, |bar| {
                bar.border_1().border_color(theme::title())
            })
            .cursor_pointer()
            .tooltip(crate::widgets::tooltip(format!(
                "Frame {}: {duration:.2} ms",
                frame.id
            )))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.selected_frame = Some(index);
                cx.notify();
            }));
        bars = bars.child(bar);
    }

    div()
        .relative()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .justify_between()
                .text_size(px(theme::SMALL_SIZE))
                .text_color(theme::muted())
                .child(format!("Frames {}–{} of {}", start + 1, end, frames.len())),
        )
        .child(
            div().relative().child(bars).child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px((96. - (target_ms / max_ms * 88.) as f32).max(0.)))
                    .h(px(1.))
                    .bg(theme::nose())
                    .opacity(0.75),
            ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(theme::SMALL_SIZE))
                .text_color(theme::muted())
                .child(div().w(px(8.)).h(px(2.)).bg(theme::nose()))
                .child(format!("{target_ms:.2} ms target")),
        )
}

fn zone_table(stats: &[ZoneStat]) -> impl IntoElement {
    let mut rows = div().flex().flex_col();

    for stat in stats.iter().take(MAX_ZONE_ROWS) {
        rows = rows.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .py_2()
                .border_b_1()
                .border_color(theme::border())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(stat.name.clone()),
                )
                .child(
                    div()
                        .w(px(46.))
                        .text_right()
                        .font_family(theme::data_font())
                        .child(stat.calls.to_string()),
                )
                .child(
                    div()
                        .w(px(62.))
                        .text_right()
                        .font_family(theme::data_font())
                        .child(format!("{:.2}", stat.total_ms)),
                )
                .child(
                    div()
                        .w(px(62.))
                        .text_right()
                        .font_family(theme::data_font())
                        .child(format!("{:.2}", stat.average_ms)),
                )
                .child(
                    div()
                        .w(px(62.))
                        .text_right()
                        .font_family(theme::data_font())
                        .child(format!("{:.2}", stat.max_ms)),
                ),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(theme::SMALL_SIZE))
                .text_color(theme::muted())
                .child(div().flex_1().child("Zone"))
                .child(div().w(px(46.)).text_right().child("Calls"))
                .child(div().w(px(62.)).text_right().child("Total ms"))
                .child(div().w(px(62.)).text_right().child("Avg ms"))
                .child(div().w(px(62.)).text_right().child("Max ms")),
        )
        .child(rows)
        .when(stats.is_empty(), |table| {
            table.child(
                div()
                    .py_3()
                    .text_color(theme::muted())
                    .child("No named zones were recorded."),
            )
        })
        .when(stats.len() > MAX_ZONE_ROWS, |table| {
            table.child(
                div()
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(theme::muted())
                    .child(format!(
                        "Showing the top {MAX_ZONE_ROWS} of {} zone names",
                        stats.len()
                    )),
            )
        })
}

fn frame_window_controls(
    chart_start: usize,
    frame_count: usize,
    cx: &mut Context<PerformanceView>,
) -> impl IntoElement {
    let older = button("perf-older", "‹ Older frames")
        .on_click(cx.listener(|view, _, _, cx| view.move_chart_window(true, cx)));
    let newer = button("perf-newer", "Newer frames ›")
        .on_click(cx.listener(|view, _, _, cx| view.move_chart_window(false, cx)));
    let end = chart_start.saturating_add(CHART_FRAMES).min(frame_count);
    div()
        .flex()
        .flex_wrap()
        .gap_1()
        .child(if chart_start == 0 {
            dimmed(older)
        } else {
            older
        })
        .child(if end >= frame_count {
            dimmed(newer)
        } else {
            newer
        })
}

impl Render for PerformanceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = f32::from(window.viewport_size().height) < 750.;

        let open = button("perf-open", "Open capture")
            .on_click(cx.listener(|view, _, _, cx| view.open_capture(cx)));
        let demo = button("perf-demo", "View demo")
            .on_click(cx.listener(|view, _, _, cx| view.show_demo(cx)));
        let clear = button("perf-clear", "Close capture")
            .on_click(cx.listener(|view, _, _, cx| view.clear(cx)));

        let recording = self.live_cancel.is_some();
        let live = button(
            "perf-live",
            if recording {
                "Stop capture"
            } else {
                "Start live"
            },
        )
        .on_click(cx.listener(move |view, _, _, cx| {
            if recording {
                view.stop_live();
                cx.notify();
            } else {
                view.start_live(cx);
            }
        }));

        let mut tabs = segments();

        for (i, page) in Page::ALL.into_iter().enumerate() {
            tabs = tabs.child(
                segment(("perf-page", i), page.label(), self.page == page).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.page = page;
                        view.scroll.set_offset(gpui::point(px(0.), px(0.)));
                        cx.notify();
                    },
                )),
            );
        }

        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(theme::TITLE_SIZE))
                            .text_color(theme::title())
                            .child("Frame capture"),
                    )
                    .when(self.console.is_some() || recording, |row| row.child(live))
                    .child(open)
                    .child(demo)
                    .when(self.loaded.is_some() && !recording, |row| {
                        row.child(
                            button("perf-save", "Save capture")
                                .on_click(cx.listener(|view, _, _, cx| view.save_capture(cx))),
                        )
                    })
                    .when(self.loaded.is_some(), |row| row.child(clear)),
            )
            .when_some(self.live_status.clone(), |view, status| {
                view.child(
                    div()
                        .text_size(px(theme::SMALL_SIZE))
                        .text_color(theme::muted())
                        .child(status),
                )
            })
            .when(self.loading, |view| {
                view.child(div().text_color(theme::muted()).child("Opening capture…"))
            })
            .when_some(self.error.clone(), |view, error| {
                view.child(div().text_color(theme::nose()).child(error))
            })
            .when_some(
                self.loaded.as_ref().map(|loaded| loaded.source.clone()),
                |view, source| {
                    view.child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(theme::SMALL_SIZE))
                                    .text_color(theme::muted())
                                    .child(source),
                            )
                            .child(tabs),
                    )
                },
            );

        let cpu_panel = self.cpu_panel(compact);
        let Some(loaded) = self.loaded.as_ref() else {
            return self.monitor(cpu_panel, cx).into_any_element();
        };

        let capture = &loaded.capture;
        if capture.frames.is_empty() {
            let message = "This capture contains no completed frames. Choose another capture or view the demo.";
            let dropped = format!(
                "{} dropped events; missing spans may make timings incomplete.",
                capture.dropped_events
            );
            return root
                .child(
                    panel("No frame data")
                        .child(div().p_3().text_color(theme::muted()).child(message))
                        .child(
                            div()
                                .text_size(px(theme::SMALL_SIZE))
                                .text_color(theme::muted())
                                .child(dropped),
                        ),
                )
                .into_any_element();
        }

        root = root.child(
            div()
                .text_size(px(theme::SMALL_SIZE))
                .text_color(theme::text())
                .child(format!("Program · {}", capture.program)),
        );

        let average = loaded.average_ms;
        let p95 = loaded.p95_ms;
        let slow = if self.target_ms == 1000. / 30. {
            loaded.over_30_fps
        } else {
            loaded.over_60_fps
        };

        let selected_index = self
            .selected_frame
            .unwrap_or(capture.frames.len() - 1)
            .min(capture.frames.len() - 1);
        let selected = &capture.frames[selected_index];
        let selected_ms = capture.frame_ms(selected);
        let mut budget = segments();

        for (i, (label, ms)) in [("30 fps", 1000. / 30.), ("60 fps", 1000. / 60.)]
            .into_iter()
            .enumerate()
        {
            budget = budget.child(
                segment(("perf-budget", i), label, self.target_ms == ms).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.target_ms = ms;
                        cx.notify();
                    },
                )),
            );
        }

        let summary = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(metric(
                "Average frame",
                format!("{average:.2} ms"),
                format!(
                    "{:.1} fps equivalent",
                    if average > 0. { 1000. / average } else { 0. }
                ),
                compact,
            ))
            .child(metric(
                "95th percentile",
                format!("{p95:.2} ms"),
                "5% of frames are slower",
                compact,
            ))
            .child(metric(
                "Over target",
                format!("{} / {}", slow, capture.frames.len()),
                format!(
                    "{:.1}% of frames",
                    slow as f64 * 100. / capture.frames.len() as f64
                ),
                compact,
            ))
            .child(metric(
                "Capture length",
                format!("{:.2} s", loaded.duration_ms / 1000.),
                format!("{} frames", capture.frames.len()),
                compact,
            ));

        let selected_detail = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(format!("Frame {} · {selected_ms:.2} ms", selected.id)),
            )
            .child(
                div()
                    .text_size(px(theme::SMALL_SIZE))
                    .text_color(theme::muted())
                    .child(format!(
                        "Target {:.2} ms · {:.1}% budget",
                        self.target_ms,
                        selected_ms / self.target_ms * 100.
                    )),
            );

        let frame_hint = "Select a frame to inspect its timing";
        let bar_hint = "Select a bar to see its measured thread spans";
        let zones_note = "Elapsed time in instrumented zones. Nested zones overlap, so totals are not exclusive CPU time.";
        let threads_note = "Total elapsed time of the named zones on each thread. Zones overlap, so a total can exceed the frame time, and it is not CPU use.";

        let mut content = match self.page {
            Page::Overview => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(resource_overview(&loaded.resources, compact))
                .child(summary)
                .child(
                    panel("Frame times")
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .flex_wrap()
                                .gap_2()
                                .child(div().text_color(theme::muted()).child(frame_hint))
                                .child(frame_window_controls(
                                    self.chart_start,
                                    capture.frames.len(),
                                    cx,
                                ))
                                .child(budget),
                        )
                        .child(chart(
                            &capture.frames,
                            self.target_ms,
                            Some(selected_index),
                            capture.tick_hz,
                            self.chart_start,
                            cx,
                        ))
                        .child(selected_detail)
                        .child(
                            div()
                                .text_size(px(theme::SMALL_SIZE))
                                .text_color(theme::muted())
                                .child("Timeline shows up to 16 overlapping spans per thread."),
                        )
                        .child(frame_lanes(capture, selected, &loaded.thread_zones)),
                )
                .child(panel("Most expensive zones").child(zone_table(&loaded.zone_stats))),
            Page::Resources => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(cpu_panel)
                .child(resource_overview(&loaded.resources, compact)),
            Page::Frames => div().flex().flex_col().gap_2().child(summary).child(
                panel("Frame timeline")
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .flex_wrap()
                            .gap_2()
                            .child(div().text_color(theme::muted()).child(bar_hint))
                            .child(frame_window_controls(
                                self.chart_start,
                                capture.frames.len(),
                                cx,
                            ))
                            .child(budget),
                    )
                    .child(chart(
                        &capture.frames,
                        self.target_ms,
                        Some(selected_index),
                        capture.tick_hz,
                        self.chart_start,
                        cx,
                    ))
                    .child(selected_detail)
                    .child(
                        div()
                            .text_size(px(theme::SMALL_SIZE))
                            .text_color(theme::muted())
                            .child("Timeline shows up to 16 overlapping spans per thread."),
                    )
                    .child(frame_lanes(capture, selected, &loaded.thread_zones)),
            ),
            Page::Zones => div().flex().flex_col().gap_2().child(
                panel("Named zones")
                    .child(
                        div()
                            .text_size(px(theme::SMALL_SIZE))
                            .text_color(theme::muted())
                            .child(zones_note),
                    )
                    .child(zone_table(&loaded.zone_stats)),
            ),
            Page::Threads => {
                let mut rows = div().flex().flex_col();

                for (index, thread) in capture.threads.iter().take(MAX_THREAD_ROWS).enumerate() {
                    let duration = loaded
                        .thread_zone_ms
                        .get(index)
                        .copied()
                        .unwrap_or_default();
                    rows = rows.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .py_2()
                            .border_b_1()
                            .border_color(theme::border())
                            .child(
                                div()
                                    .w(px(54.))
                                    .font_family(theme::data_font())
                                    .text_color(theme::muted())
                                    .child(format!("{:02}", thread.id)),
                            )
                            .child(div().flex_1().min_w_0().child(thread.name.clone()))
                            .child(
                                div()
                                    .font_family(theme::data_font())
                                    .child(format!("{duration:.2} ms")),
                            ),
                    );
                }

                let rows = rows.when(capture.threads.len() > MAX_THREAD_ROWS, |rows| {
                    rows.child(
                        div()
                            .text_size(px(theme::SMALL_SIZE))
                            .text_color(theme::muted())
                            .child(format!(
                                "Showing {MAX_THREAD_ROWS} of {} recorded threads",
                                capture.threads.len()
                            )),
                    )
                });

                div().flex().flex_col().gap_2().child(
                    panel("Recorded threads")
                        .child(
                            div()
                                .text_size(px(theme::SMALL_SIZE))
                                .text_color(theme::muted())
                                .child(threads_note),
                        )
                        .child(rows),
                )
            }
        };

        if capture.dropped_events > 0 {
            content = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .rounded(px(theme::PANEL_RADIUS))
                        .bg(theme::panel())
                        .p_2()
                        .text_color(theme::value())
                        .child(format!(
                            "{} events were dropped. Some recorded spans may be incomplete.",
                            capture.dropped_events
                        )),
                )
                .child(content);
        }

        root = root.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .child(
                    div()
                        .id("performance-content")
                        .size_full()
                        .track_scroll(&self.scroll)
                        .overflow_y_scroll()
                        .p_1()
                        .pr_4()
                        .child(content),
                )
                .child(self.scrollbar.element()),
        );
        root.into_any_element()
    }
}

fn frame_lanes(capture: &Capture, frame: &Frame, thread_zones: &[Vec<usize>]) -> impl IntoElement {
    let duration = frame.end.saturating_sub(frame.start).max(1);
    let mut lanes = div().flex().flex_col().gap_1().mt_2();

    for (thread_index, thread) in capture.threads.iter().take(12).enumerate() {
        let mut spans = div()
            .relative()
            .h(px(16.))
            .flex_1()
            .min_w_0()
            .rounded(px(3.))
            .bg(theme::panel_sunken());
        let mut visible = 0usize;

        for &zone_index in thread_zones.get(thread_index).into_iter().flatten() {
            let zone = &capture.zones[zone_index];
            let left = zone.start.max(frame.start);
            let right = zone.end.min(frame.end);
            if right <= left || visible >= 16 {
                continue;
            }

            visible += 1;
            let offset = left.saturating_sub(frame.start) as f64 / duration as f64;
            let width = right.saturating_sub(left) as f64 / duration as f64;
            spans = spans.child(
                div()
                    .id(("perf-zone", thread.id as usize * 16 + visible))
                    .absolute()
                    .left(gpui::relative(offset as f32))
                    .w(gpui::relative(width as f32))
                    .top(px(2.))
                    .bottom(px(2.))
                    .rounded(px(2.))
                    .bg(zone_color(&zone.name))
                    .tooltip(crate::widgets::tooltip(zone.name.clone())),
            );
        }

        lanes = lanes.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(92.))
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(theme::SMALL_SIZE))
                        .child(thread.name.clone()),
                )
                .child(spans),
        );
    }

    lanes.when(capture.threads.len() > 12, |lanes| {
        lanes.child(
            div()
                .text_size(px(theme::SMALL_SIZE))
                .text_color(theme::muted())
                .child(format!("Showing 12 of {} threads", capture.threads.len())),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn resource_graphs_preserve_time_gaps_and_unavailable_cpu() {
        let mut capture = Capture::demo();
        capture.tick_hz = 1_000;
        capture.frames = vec![Frame {
            id: 0,
            start: 0,
            end: 5_000,
        }];
        capture.resources = [0, 1_000, 3_000]
            .into_iter()
            .map(|at| ResourceSample {
                at,
                cpu_percent: (at != 1_000).then_some([25., 50., 100.]),
                mem1_used: 25,
                mem1_total: 100,
                mem2_used: 50,
                mem2_total: 100,
            })
            .collect();

        let graphs = ResourceGraphs::new(&capture);
        assert!(graphs.stale);
        assert_eq!(graphs.series[0][1], None);
        assert_eq!(graphs.series[3][2], None);

        let first = graphs.series[0][0].unwrap();
        let last = graphs.series[0][3].unwrap();
        assert!((first.0 - (1. - 5. / 60.)).abs() < 0.0001);
        assert!((last.0 - (1. - 2. / 60.)).abs() < 0.0001);
        assert_eq!(last.1, 0.25);
        assert_eq!(graphs.series[4][3].unwrap().1, 0.5);
    }

    fn temp_file(label: &str, bytes: &[u8]) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "wiiu-performance-{label}-{}-{}.json",
            std::process::id(),
            NEXT_FILE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn frame_budget_comparison_respects_source_clock_resolution() {
        let frame = |end| Frame {
            id: 0,
            start: 0,
            end,
        };

        assert!(!frame_exceeds_target(&frame(16_667), 1_000_000, 60.));
        assert!(frame_exceeds_target(&frame(16_668), 1_000_000, 60.));
        assert!(!frame_exceeds_target(&frame(33_334), 1_000_000, 30.));
        assert!(frame_exceeds_target(&frame(33_335), 1_000_000, 30.));
        let loaded = LoadedCapture::new(Capture::demo(), "demo".into());
        assert_eq!(loaded.over_60_fps, 5);
        assert_eq!(loaded.over_30_fps, 2);
    }

    #[test]
    fn bounded_capture_reader_accepts_valid_utf8_capture_at_unicode_path() {
        let json = serde_json::to_vec(&Capture::demo()).unwrap();
        let path = temp_file("capture-λ", &json);
        let loaded = read_capture(&path).unwrap();
        assert_eq!(loaded.program, "Synthetic performance demo");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn malformed_capture_does_not_replace_the_last_loaded_capture() {
        let old = LoadedCapture::new(Capture::demo(), "previous".into());
        let mut current = Some(old);
        let error = replace_loaded_capture(&mut current, Err("invalid JSON".into())).unwrap_err();
        assert_eq!(error, "invalid JSON");
        assert_eq!(current.as_ref().unwrap().source, "previous");

        let path = temp_file("malformed", b"{not JSON");
        assert!(read_capture(&path).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn bounded_capture_reader_rejects_oversized_files_and_directories() {
        let oversized = temp_file("oversized", &vec![b' '; MAX_CAPTURE_BYTES as usize + 1]);
        assert!(
            read_capture(&oversized)
                .unwrap_err()
                .contains("larger than 8 MiB")
        );
        std::fs::remove_file(oversized).unwrap();

        assert!(
            read_capture(&std::env::temp_dir())
                .unwrap_err()
                .contains("regular JSON capture")
        );
    }
}
