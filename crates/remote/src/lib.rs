//! Screenshots, GamePad input and starting programs through the `remote-control` Aroma plugin
//! ("Remote control" in `docs/protocol.md`)
mod client;
mod image;
mod input;

pub use client::{
    Error, InputResult, Program, ProgramInfo, Remote, Screen, Title, TitleKind, address,
};
pub use image::Image;
pub use input::{
    BUTTONS, DEFAULT_MS, MAX_STEPS, MAX_TOTAL_MS, MIN_STEP_MS, Step, TOUCH_HEIGHT, TOUCH_WIDTH,
    button, check, drag, parse_step,
};
