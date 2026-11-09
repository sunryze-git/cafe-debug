use gpui::{Rgba, rgb};

pub const MONO_FONT: &str = "DejaVu Sans Mono";

pub fn background() -> Rgba {
    rgb(0x15171c)
}

pub fn surface() -> Rgba {
    rgb(0x1d2027)
}

pub fn raised() -> Rgba {
    rgb(0x2a2e38)
}

pub fn border() -> Rgba {
    rgb(0x363b47)
}

pub fn text() -> Rgba {
    rgb(0xdadde4)
}

pub fn muted() -> Rgba {
    rgb(0x8d95a5)
}

pub fn accent() -> Rgba {
    rgb(0x7fb2ff)
}

pub fn good() -> Rgba {
    rgb(0x7fd99a)
}

pub fn warning() -> Rgba {
    rgb(0xe8c370)
}

pub fn bad() -> Rgba {
    rgb(0xef7b86)
}

/// The first program frame, and the detail line of a crash
pub fn highlight() -> Rgba {
    rgb(0xffd86e)
}

/// Headings of a crash, as on the crash screen
pub fn heading() -> Rgba {
    rgb(0xff9eb8)
}
