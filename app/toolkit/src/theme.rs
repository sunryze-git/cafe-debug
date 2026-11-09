//! The colours, fonts and sizes of `docs/design.md`

use std::borrow::Cow;
use std::sync::OnceLock;

use gpui::{App, Background, Pixels, Rgba, linear_color_stop, linear_gradient, px, rgb};

pub fn background_top() -> Rgba {
    rgb(0x332552)
}

pub fn background_bottom() -> Rgba {
    rgb(0x1a132e)
}

/// The window's background, as on the crash screen
pub fn background() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(background_top(), 0.),
        linear_color_stop(background_bottom(), 1.),
    )
}

pub fn panel() -> Rgba {
    rgb(0x3d2f63)
}

/// A step lighter than the panel: rows under the pointer, selected things
pub fn panel_hover() -> Rgba {
    rgb(0x4f4273)
}

/// A step darker than the panel: fields
pub fn panel_sunken() -> Rgba {
    rgb(0x2d224b)
}

pub fn ink() -> Rgba {
    rgb(0x2b1f45)
}

pub fn cat() -> Rgba {
    rgb(0xffdcb0)
}

pub fn nose() -> Rgba {
    rgb(0xff8fab)
}

pub fn title() -> Rgba {
    rgb(0xfff3f7)
}

pub fn text() -> Rgba {
    rgb(0xf1eaff)
}

pub fn muted() -> Rgba {
    rgb(0xb6a6d8)
}

pub fn heading() -> Rgba {
    rgb(0xff9eb8)
}

pub fn value() -> Rgba {
    rgb(0xffd86e)
}

/// The tint of an Aroma module's log lines
pub fn mint() -> Rgba {
    rgb(0xb8e6c8)
}

pub const TITLE_SIZE: f32 = 22.;
pub const BODY_SIZE: f32 = 14.;
pub const SMALL_SIZE: f32 = 12.;

pub const PANEL_RADIUS: f32 = 16.;
pub const CONTROL_RADIUS: f32 = 10.;

/// Height of a row of data
pub const ROW_HEIGHT: f32 = 20.;

struct Fonts {
    interface: &'static str,
    data: &'static str,
    data_small: &'static str,
    data_size: f32,
    data_small_size: f32,
    /// Width of a data character over the font size
    char_aspect: f32,
}

static FONTS: OnceLock<Fonts> = OnceLock::new();

const BUNDLED: Fonts = Fonts {
    interface: "Nunito",
    data: "Spleen 8x16",
    data_small: "Spleen 6x12",
    data_size: 16.,
    data_small_size: 12.,
    char_aspect: 0.5,
};

const SYSTEM: Fonts = Fonts {
    interface: ".SystemUIFont",
    data: "DejaVu Sans Mono",
    data_small: "DejaVu Sans Mono",
    data_size: 13.,
    data_small_size: 11.,
    char_aspect: 0.602,
};

/// Loads the bundled fonts (Nunito and Spleen, `assets/fonts`). When they cannot be loaded the system's fonts
/// are used and a line on stderr says so.
pub fn install_fonts(cx: &App) {
    let files: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/Nunito-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Nunito-Bold.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/spleen-8x16.otf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/spleen-6x12.otf")),
    ];
    let fonts = match cx.text_system().add_fonts(files) {
        Ok(()) => BUNDLED,
        Err(error) => {
            eprintln!("The bundled fonts could not be loaded and system fonts are used ({error})");
            SYSTEM
        }
    };
    let _ = FONTS.set(fonts);
}

fn fonts() -> &'static Fonts {
    FONTS.get().unwrap_or(&SYSTEM)
}

/// Interface text
pub fn interface_font() -> &'static str {
    fonts().interface
}

/// Addresses, hex, logs and registers
pub fn data_font() -> &'static str {
    fonts().data
}

pub fn data_size() -> Pixels {
    px(fonts().data_size)
}

/// The width of a character of the data font
pub fn data_char_width() -> f32 {
    fonts().data_size * fonts().char_aspect
}

/// The width of a character of the smaller data font
pub fn data_small_char_width() -> f32 {
    fonts().data_small_size * fonts().char_aspect
}

/// The smaller data: times, tags and badges
pub fn data_small_font() -> &'static str {
    fonts().data_small
}

pub fn data_small_size() -> Pixels {
    px(fonts().data_small_size)
}
