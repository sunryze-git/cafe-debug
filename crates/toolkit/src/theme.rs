//! The colours, fonts and sizes of `docs/design.md`

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use gpui::{
    App, Background, BoxShadow, Hsla, Pixels, Rgba, Window, WindowAppearance, linear_color_stop,
    linear_gradient, point, px, rgb, rgba,
};
use serde::{Deserialize, Serialize};

static REDUCED_MOTION: AtomicBool = AtomicBool::new(false);

/// Turning Animations off in Settings skips every transition
pub fn set_reduced_motion(reduced: bool) {
    REDUCED_MOTION.store(reduced, Ordering::Relaxed);
}

pub fn reduced_motion() -> bool {
    REDUCED_MOTION.load(Ordering::Relaxed)
}

/// How long a view, dialog or revealed panel takes to ease in
pub const MOTION: std::time::Duration = std::time::Duration::from_millis(180);

/// The cubic ease-out every transition uses
pub fn ease(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

/// The dim behind a dialog, at full strength
pub fn backdrop() -> Rgba {
    rgba(0x17343f66)
}

/// The colour scheme chosen in Settings
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

/// The interface text size chosen in Settings, as a step above the standard size
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    Standard,
    #[default]
    Large,
    Larger,
}

impl TextSize {
    pub const ALL: [Self; 3] = [Self::Standard, Self::Large, Self::Larger];

    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Large => "Large",
            Self::Larger => "Larger",
        }
    }
}

static TEXT_STEP: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

pub fn set_text_size(size: TextSize) {
    TEXT_STEP.store(size as u8, Ordering::Relaxed);
}

/// Body text, which every view inherits
pub fn body_size() -> f32 {
    14. + TEXT_STEP.load(Ordering::Relaxed) as f32
}

/// Descriptions, labels and captions
pub fn small_size() -> f32 {
    12. + TEXT_STEP.load(Ordering::Relaxed) as f32
}

/// The hue of the selection, headings and primary actions chosen in Settings
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Accent {
    #[default]
    Cyan,
    Blue,
    Indigo,
    Purple,
    Pink,
    Red,
    Orange,
    Green,
}

impl Accent {
    pub const ALL: [Self; 8] = [
        Self::Cyan,
        Self::Blue,
        Self::Indigo,
        Self::Purple,
        Self::Pink,
        Self::Red,
        Self::Orange,
        Self::Green,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Cyan => "Cyan",
            Self::Blue => "Blue",
            Self::Indigo => "Indigo",
            Self::Purple => "Purple",
            Self::Pink => "Pink",
            Self::Red => "Red",
            Self::Orange => "Orange",
            Self::Green => "Green",
        }
    }

    fn hue(self) -> f32 {
        match self {
            Self::Cyan => 191.,
            Self::Blue => 212.,
            Self::Indigo => 236.,
            Self::Purple => 270.,
            Self::Pink => 325.,
            Self::Red => 355.,
            Self::Orange => 24.,
            Self::Green => 150.,
        }
    }

    /// The selection colour in this accent, for its swatch in Settings
    pub fn swatch(self) -> Rgba {
        self.tint(pick(0x35b6d1, 0x3fc0db))
    }

    /// Turns one of the palette's cyan shades to this accent's hue
    fn tint(self, cyan: Rgba) -> Rgba {
        if self == Self::Cyan {
            return cyan;
        }
        let mut colour = Hsla::from(cyan);
        colour.h = (colour.h + (self.hue() - Self::Cyan.hue()) / 360.).rem_euclid(1.);
        colour.to_rgb()
    }
}

static DARK: AtomicBool = AtomicBool::new(false);
static ACCENT: AtomicU8 = AtomicU8::new(0);

fn accent(cyan: Rgba) -> Rgba {
    Accent::ALL[ACCENT.load(Ordering::Relaxed) as usize].tint(cyan)
}

/// Selects the light or dark palette and the accent; `System` follows the window's appearance
pub fn apply(appearance: Appearance, accent: Accent, window: &Window) {
    ACCENT.store(accent as u8, Ordering::Relaxed);
    let dark = match appearance {
        Appearance::System => matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
        Appearance::Light => false,
        Appearance::Dark => true,
    };
    DARK.store(dark, Ordering::Relaxed);
}

fn pick(light: u32, dark: u32) -> Rgba {
    rgb(if DARK.load(Ordering::Relaxed) {
        dark
    } else {
        light
    })
}

fn pick_alpha(light: u32, dark: u32) -> Rgba {
    rgba(if DARK.load(Ordering::Relaxed) {
        dark
    } else {
        light
    })
}

pub fn background_top() -> Rgba {
    pick(0xf7fafb, 0x1d262a)
}

pub fn background_bottom() -> Rgba {
    pick(0xeaf1f3, 0x12181b)
}

pub fn background() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(background_top(), 0.),
        linear_color_stop(background_bottom(), 1.),
    )
}

pub fn panel() -> Rgba {
    pick(0xffffff, 0x232d32)
}

/// The glossy white face and shaded lower edge used by Wii U dialog controls.
pub fn control_surface() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(pick(0xffffff, 0x3b474d), 0.),
        linear_color_stop(pick(0xd8dadd, 0x283237), 1.),
    )
}

pub fn control_hover_surface() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(accent(pick(0xf9feff, 0x35545e)), 0.),
        linear_color_stop(accent(pick(0xcfeff6, 0x213f49)), 1.),
    )
}

/// The cyan glass-like strip used for system headings.
pub fn header_surface() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(accent(pick(0x58c5da, 0x2f9fb8)), 0.),
        linear_color_stop(accent(pick(0x199dbb, 0x11718a)), 1.),
    )
}

/// A filled primary control, deep enough for white text.
pub fn primary_surface() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(accent(pick(0x1e9dbb, 0x1e9dbb)), 0.),
        linear_color_stop(accent(pick(0x0a7896, 0x0a7896)), 1.),
    )
}

pub fn primary_hover_surface() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(accent(pick(0x2aaecb, 0x2aaecb)), 0.),
        linear_color_stop(accent(pick(0x0d86a5, 0x0d86a5)), 1.),
    )
}

/// The darker cyan rim of a filled primary control.
pub fn primary_edge() -> Rgba {
    accent(pick(0x086a84, 0x065a70))
}

/// A softly raised white settings panel.
pub fn dialog_surface() -> Background {
    linear_gradient(
        180.,
        linear_color_stop(pick(0xffffff, 0x29343a), 0.),
        linear_color_stop(pick(0xf8fafb, 0x222c31), 1.),
    )
}

pub fn control_shadow() -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: pick_alpha(0xffffffff, 0xffffff14).into(),
            offset: point(px(0.), px(-1.)),
            blur_radius: px(0.),
            spread_radius: px(0.),
        },
        // A hard lower edge, like the console's bevel, instead of a blurred drop shadow
        BoxShadow {
            color: pick_alpha(0x8a9ca2b3, 0x000000a0).into(),
            offset: point(px(0.), px(2.)),
            blur_radius: px(0.),
            spread_radius: px(0.),
        },
    ]
}

/// The glossy highlight across the top of a control face
pub fn gloss() -> Rgba {
    pick_alpha(0xffffff9a, 0xffffff1a)
}

pub fn panel_hover() -> Rgba {
    accent(pick(0xe4f6fb, 0x1e3e48))
}

pub fn panel_sunken() -> Rgba {
    pick(0xf0f5f6, 0x1a2125)
}

pub fn border() -> Rgba {
    pick(0xccd9dd, 0x3e4e55)
}

/// The readable text colour used on cyan controls.
pub fn ink() -> Rgba {
    accent(pick(0x17434d, 0xd2f1f8))
}

/// The accent selection colour, Wii U cyan by default.
pub fn cat() -> Rgba {
    accent(pick(0x35b6d1, 0x3fc0db))
}

/// A healthy connection.
pub fn online() -> Rgba {
    pick(0x2fa866, 0x4cc283)
}

/// Errors remain legible against white surfaces.
pub fn nose() -> Rgba {
    pick(0xa92f38, 0xec6f77)
}

pub fn title() -> Rgba {
    pick(0x26343a, 0xe8f0f2)
}

pub fn text() -> Rgba {
    pick(0x34434a, 0xcbd7db)
}

pub fn muted() -> Rgba {
    pick(0x586a71, 0x9cafb6)
}

pub fn heading() -> Rgba {
    accent(pick(0x0089aa, 0x4fcbe6))
}

pub fn value() -> Rgba {
    pick(0x8a5900, 0xe2aa48)
}

/// The tint of an Aroma module's log lines.
pub fn mint() -> Rgba {
    pick(0x27734e, 0x62c494)
}

/// The heading of a whole page: the console picker, the Dashboard status and a crash report
pub const PAGE_TITLE_SIZE: f32 = 30.;
/// The heading of a view or a detail pane
pub const TITLE_SIZE: f32 = 22.;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accents_keep_the_cyan_lightness_with_their_own_hue() {
        let cyan = rgb(0x0089aa);
        assert_eq!(Accent::Cyan.tint(cyan), cyan);

        let original = Hsla::from(cyan);
        for accent in Accent::ALL {
            let tinted = Hsla::from(accent.tint(cyan));
            let hue = (tinted.h * 360. - accent.hue()).rem_euclid(360.);
            assert!(hue < 1. || hue > 359., "{accent:?} hue {}", tinted.h * 360.);
            assert!((tinted.l - original.l).abs() < 0.01, "{accent:?}");
        }
    }
}
