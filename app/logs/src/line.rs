//! One line of the console's logs, parsed

use std::ops::Range;
use std::sync::Arc;

use crate::time::{Time, Uptime};

/// Where a line came from
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Origin {
    PowerPc,
    Iosu,
    /// An Aroma module, by name
    Aroma(Arc<str>),
    /// The program's own log
    Program,
    /// The toolkit's notes, such as "Connected from 192.168.1.20"
    Toolkit,
}

impl Origin {
    /// The tag a row shows
    pub fn tag(&self) -> &str {
        match self {
            Origin::PowerPc => "PPC",
            Origin::Iosu => "IOSU",
            Origin::Aroma(module) => module,
            Origin::Program => "program",
            Origin::Toolkit => "toolkit",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Level {
    #[default]
    Info,
    Warning,
    Error,
}

/// The eight colours of an ANSI escape sequence
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnsiColor {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
}

/// A stretch of a line's text, in bytes, that the console coloured
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub color: AnsiColor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// When the receiver got it
    pub receive: Time,
    /// The time of day the console wrote it, from the uptime and the receive times seen so far;
    /// the receive time until the clock is known
    pub wall: Time,
    pub uptime: Option<Uptime>,
    pub origin: Origin,
    /// `MCP`, `FSA`, `UHS0`, or an Aroma module's source file
    pub subsystem: Option<Arc<str>>,
    /// The function of an Aroma module's line, as `function@L0012`
    pub function: Option<Arc<str>>,
    pub level: Level,
    /// Without the uptime prefix and ANSI codes; an Aroma module's line has only its message
    pub text: String,
    /// Where the message starts in `text`: after the subsystem tag
    pub body: usize,
    pub spans: Vec<Span>,
}

impl Line {
    /// A line the toolkit itself writes
    pub fn note(receive: Time, text: &str) -> Line {
        Line {
            receive,
            wall: receive,
            uptime: None,
            origin: Origin::Toolkit,
            subsystem: None,
            function: None,
            level: Level::Info,
            text: text.to_string(),
            body: 0,
            spans: Vec::new(),
        }
    }

    pub fn message(&self) -> &str {
        &self.text[self.body..]
    }

    /// The line as syslog text, as `report::Report::parse` reads it
    pub fn syslog_text(&self) -> String {
        match self.uptime {
            Some(uptime) => format!("{}: {}", uptime.prefix(), self.text),
            None => self.text.clone(),
        }
    }
}
