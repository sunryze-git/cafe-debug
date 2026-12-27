// Release builds on Windows open no console window
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod agent_settings;
mod agent_update;
mod app;
mod connection;
mod cpu_monitor;
mod crash_view;
mod files_view;
mod hardware_view;
mod history_view;
mod launch_view;
mod log_service;
mod log_view;
mod memory_view;
mod performance;
mod performance_live;
mod performance_view;
mod run_view;
mod scrollbar;
mod settings;
mod sound;
mod system_assets;
mod system_ui;
mod telemetry;
mod text_field;
mod theme;
mod widgets;
mod wii_mode;

use gpui::{
    App, AppContext, Application, Bounds, Focusable, TitlebarOptions, WindowBounds, WindowOptions,
    px, size,
};

/// GPUI's default leaves small dark text on light surfaces soft, since its Linux renderer does not hint
/// glyphs. A set `ZED_FONTS_GRAYSCALE_ENHANCED_CONTRAST` still wins.
const TEXT_CONTRAST: &str = "2.5";

fn main() {
    if std::env::var_os("ZED_FONTS_GRAYSCALE_ENHANCED_CONTRAST").is_none() {
        // SAFETY: no other thread exists yet
        unsafe { std::env::set_var("ZED_FONTS_GRAYSCALE_ENHANCED_CONTRAST", TEXT_CONTRAST) };
    }
    Application::new().run(|cx: &mut App| {
        theme::install_fonts(cx);

        let bounds = Bounds::centered(None, size(px(1380.), px(860.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Cafe Debug".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |window, cx| {
                window
                    .observe_window_appearance(|window, _| window.refresh())
                    .detach();
                let view = cx.new(app::Toolkit::new);
                view.read(cx).focus_handle(cx).focus(window);

                let weak = view.downgrade();
                window.on_window_should_close(cx, move |_, cx| {
                    weak.update(cx, |toolkit, cx| toolkit.request_close(cx))
                        .is_err()
                });

                view
            },
        )
        .expect("the window opens");
        cx.activate(true);
    });
}
