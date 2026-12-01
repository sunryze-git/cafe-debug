//! The colours, fonts and sizes of `docs/design.md`

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::OnceLock;

use gpui::{
    App, Background, BoxShadow, Pixels, Rgba, linear_color_stop, linear_gradient, point, px, rgb,
};

pub fn background_top() -> Rgba {
    rgb(0xf7fafb)
}

pub fn background_bottom() -> Rgba {
    rgb(0xeaf1f3)
}

pub fn background() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(background_top(), 0.),
        linear_color_stop(background_bottom(), 1.),
    )
}

pub fn panel() -> Rgba {
    rgb(0xffffff)
}

/// The glossy white face and shaded lower edge used by Wii U dialog controls.
pub fn control_surface() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(rgb(0xffffff), 0.),
        linear_color_stop(rgb(0xd8dadd), 1.),
    )
}

pub fn control_hover_surface() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(rgb(0xf9feff), 0.),
        linear_color_stop(rgb(0xcfeff6), 1.),
    )
}

/// The cyan glass-like strip used for system headings.
pub fn header_surface() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(rgb(0x58c5da), 0.),
        linear_color_stop(rgb(0x199dbb), 1.),
    )
}

/// A filled primary control, deep enough for white text.
pub fn primary_surface() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(rgb(0x1e9dbb), 0.),
        linear_color_stop(rgb(0x0a7896), 1.),
    )
}

pub fn primary_hover_surface() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(rgb(0x2aaecb), 0.),
        linear_color_stop(rgb(0x0d86a5), 1.),
    )
}

/// The darker cyan rim of a filled primary control.
pub fn primary_edge() -> Rgba {
    rgb(0x086a84)
}

/// A softly raised white settings panel.
pub fn dialog_surface() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(rgb(0xffffff), 0.),
        linear_color_stop(rgb(0xf8fafb), 1.),
    )
}

pub fn control_shadow() -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: rgb(0xffffff).into(),
            offset: point(px(0.), px(-1.)),
            blur_radius: px(0.),
            spread_radius: px(0.),
        },
        BoxShadow {
            color: gpui::rgba(0x83959b73).into(),
            offset: point(px(0.), px(2.)),
            blur_radius: px(1.),
            spread_radius: px(0.),
        },
        BoxShadow {
            color: gpui::rgba(0x62767d24).into(),
            offset: point(px(0.), px(3.)),
            blur_radius: px(4.),
            spread_radius: px(0.),
        },
    ]
}

pub fn panel_hover() -> Rgba {
    rgb(0xe4f6fb)
}

pub fn panel_sunken() -> Rgba {
    rgb(0xf0f5f6)
}

pub fn border() -> Rgba {
    rgb(0xd8e3e6)
}

/// The readable text colour used on cyan controls.
pub fn ink() -> Rgba {
    rgb(0x17434d)
}

/// Wii U's cyan selection and connection colour.
pub fn cat() -> Rgba {
    rgb(0x35b6d1)
}

/// A healthy connection.
pub fn online() -> Rgba {
    rgb(0x2fa866)
}

/// Errors remain legible against white surfaces.
pub fn nose() -> Rgba {
    rgb(0xa92f38)
}

pub fn title() -> Rgba {
    rgb(0x26343a)
}

pub fn text() -> Rgba {
    rgb(0x34434a)
}

pub fn muted() -> Rgba {
    rgb(0x697b82)
}

pub fn heading() -> Rgba {
    rgb(0x0089aa)
}

pub fn value() -> Rgba {
    rgb(0x8a5900)
}

/// The tint of an Aroma module's log lines.
pub fn mint() -> Rgba {
    rgb(0x27734e)
}

pub const TITLE_SIZE: f32 = 22.;
pub const BODY_SIZE: f32 = 14.;
pub const SMALL_SIZE: f32 = 12.;

/// Rows and boxes inside a panel. Buttons, fields and segments are pills (`rounded_full`).
pub const INNER_RADIUS: f32 = 8.;
pub const PANEL_RADIUS: f32 = 12.;
/// Dialogs, the header and launcher tiles
pub const LARGE_RADIUS: f32 = 24.;

/// Height of a row of data
pub const ROW_HEIGHT: f32 = 20.;

struct Fonts {
    interface: Cow<'static, str>,
    data: &'static str,
    data_small: &'static str,
    data_size: f32,
    data_small_size: f32,
    /// Width of a data character over the font size
    char_aspect: f32,
}

static FONTS: OnceLock<Fonts> = OnceLock::new();
static SYSTEM_FONT_LOADED: OnceLock<bool> = OnceLock::new();

const BUNDLED: Fonts = Fonts {
    interface: Cow::Borrowed("Geist"),
    data: "Geist Mono",
    data_small: "Geist Mono",
    data_size: 14.,
    data_small_size: 12.,
    char_aspect: 0.6,
};

const SYSTEM: Fonts = Fonts {
    interface: Cow::Borrowed(".SystemUIFont"),
    data: "monospace",
    data_small: "monospace",
    data_size: 14.,
    data_small_size: 12.,
    char_aspect: 0.602,
};

fn system_font_path() -> PathBuf {
    std::env::var_os("WIIU_UI_ASSETS")
        .filter(|directory| !directory.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::settings::data_directory().join("system-ui"))
        .join("CafeStd.ttf")
}

/// Loads the desktop fonts and an optional locally extracted Wii U system font.
/// Put CafeStd.ttf in `WIIU_UI_ASSETS` or the toolkit's `system-ui` data folder.
pub fn install_fonts(cx: &App) {
    let bundled = vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/Geist-Regular.otf").as_slice()),
        Cow::Borrowed(include_bytes!("../assets/fonts/Geist-Medium.otf").as_slice()),
        Cow::Borrowed(include_bytes!("../assets/fonts/Geist-Bold.otf").as_slice()),
        Cow::Borrowed(include_bytes!("../assets/fonts/GeistMono-Regular.otf").as_slice()),
        Cow::Borrowed(include_bytes!("../assets/fonts/GeistMono-Medium.otf").as_slice()),
        Cow::Borrowed(include_bytes!("../assets/fonts/GeistMono-Bold.otf").as_slice()),
    ];
    let mut fonts = match cx.text_system().add_fonts(bundled) {
        Ok(()) => BUNDLED,
        Err(error) => {
            eprintln!("The bundled fonts could not be loaded, so system fonts are used ({error})");
            SYSTEM
        }
    };

    let custom_font = system_font_path();
    if let Ok(bytes) = std::fs::read(&custom_font) {
        let names_before = cx.text_system().all_font_names();
        match cx.text_system().add_fonts(vec![Cow::Owned(bytes)]) {
            Ok(()) => {
                let names_after = cx.text_system().all_font_names();
                let added = names_after
                    .into_iter()
                    .filter(|name| {
                        !names_before
                            .iter()
                            .any(|existing| existing.eq_ignore_ascii_case(name))
                    })
                    .collect::<Vec<_>>();

                let requested = std::env::var("WIIU_UI_FONT_FAMILY").ok();
                let family = requested
                    .as_deref()
                    .and_then(|requested| {
                        added
                            .iter()
                            .find(|name| name.eq_ignore_ascii_case(requested))
                    })
                    .or_else(|| (added.len() == 1).then(|| &added[0]));

                if let Some(family) = family {
                    fonts.interface = Cow::Owned(family.clone());
                    let _ = SYSTEM_FONT_LOADED.set(true);
                } else {
                    eprintln!(
                        "The toolkit cannot tell which font family to use from the Wii U font at {}. Set WIIU_UI_FONT_FAMILY to one of the font families in that file.",
                        custom_font.display()
                    );
                    let _ = SYSTEM_FONT_LOADED.set(false);
                }
            }
            Err(error) => {
                eprintln!(
                    "The optional Wii U font at {} could not be loaded ({error}); using the bundled interface font.",
                    custom_font.display()
                );
                let _ = SYSTEM_FONT_LOADED.set(false);
            }
        }
    } else {
        let _ = SYSTEM_FONT_LOADED.set(false);
    }

    let _ = FONTS.set(fonts);
}

pub fn system_font_loaded() -> bool {
    SYSTEM_FONT_LOADED.get().copied().unwrap_or(false)
}

fn fonts() -> &'static Fonts {
    FONTS.get().unwrap_or(&SYSTEM)
}

pub fn interface_font() -> &'static str {
    fonts().interface.as_ref()
}

pub fn data_font() -> &'static str {
    fonts().data
}

pub fn data_size() -> Pixels {
    px(fonts().data_size)
}

pub fn data_char_width() -> f32 {
    fonts().data_size * fonts().char_aspect
}

pub fn data_small_char_width() -> f32 {
    fonts().data_small_size * fonts().char_aspect
}

pub fn data_small_font() -> &'static str {
    fonts().data_small
}

pub fn data_small_size() -> Pixels {
    px(fonts().data_small_size)
}
