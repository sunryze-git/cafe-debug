mod app;
mod connection;
mod crash_view;
mod history_view;
mod log_view;
mod memory_view;
mod scrollbar;
mod text_field;
mod theme;
mod widgets;

use gpui::{
    App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};

fn main() {
    Application::new().run(|cx: &mut App| {
        theme::install_fonts(cx);
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Wii U Debug Toolkit".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |_, cx| cx.new(app::Toolkit::new),
        )
        .expect("the window opens");
        cx.activate(true);
    });
}
