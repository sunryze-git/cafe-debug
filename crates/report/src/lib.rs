//! The crash report of Cafe OS, parsed from the syslog text the agent returns, and symbolization of its
//! frames against a program's ELF. Wording and rules follow the crash screen (`console/agent/render.c`).
mod demangle;
mod lines;
mod parse;
pub mod render;
mod report;
pub mod symbols;

pub use demangle::demangle;
pub use render::format_report;
pub use report::{Frame, Kind, Report};
