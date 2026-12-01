//! The console's logs: parsing, grouping into entries, filters, and the receiver that writes the log files
//! (`docs/toolkit.md`). The syslog's formats are described in `docs/toolkit.md` and `parse.rs`.

mod capture;
mod clock;
mod files;
mod filter;
mod line;
mod log;
mod parse;
mod paths;
mod receiver;
mod tail;
mod time;

pub use capture::{Capture, capture};
pub use filter::{Filter, LevelFilter, find_matches};
pub use line::{AnsiColor, Level, Line, Origin, Span};
pub use log::{Change, Entry, Log};
pub use parse::{Parser, Source, plain_text};
pub use paths::{Paths, Ports};
pub use receiver::{Config, Event, Raw, RawSink, Receiver, Sink, Status, start};
pub use time::{Time, Uptime, local_offset_seconds};
