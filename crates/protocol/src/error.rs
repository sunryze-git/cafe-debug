use std::fmt;
use std::io;

use crate::message::ErrorCode;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    BadMagic(u16),
    BadVersion(u8),
    PayloadTooLarge(u32),
    UnknownType(u8),
    BadPayload {
        kind: u8,
        length: usize,
    },
    /// A reply of another type than the request asks for
    UnexpectedMessage(u8),
    /// The agent answered a request with an Error message
    Agent(ErrorCode),
    /// The address is not in a range the agent reads
    Refused {
        address: u32,
        length: u32,
    },
    ReadTooLong(u32),
    /// The display controller is turned off
    DisplayOff,
    /// A pixel format, tiling or size that no known program uses
    UnknownPicture {
        control: u32,
        pitch: u32,
        width: u32,
        height: u32,
    },
    /// A write of more bytes than one `WriteSd` carries
    SdWriteTooLong(usize),
    AddressOverflow {
        address: u32,
        length: u64,
    },
    /// The agent only reads `meta.bin` and `<digits>.log` or `.dsc` in the archive
    LogRefused(String),
    /// The file system of the console failed the request with this status
    SystemLog {
        status: u32,
    },
    NameTooLong(usize),
    SdPathRefused(String),
    BspStatus {
        status: i32,
    },
    InvalidBspPulse {
        color: u32,
        duration_ms: u32,
    },
    /// A write the agent would refuse for its shape: alignment or a length outside 4..=64
    InvalidWrite {
        address: u32,
        length: usize,
    },
    /// A thread scan the agent would refuse for its shape
    InvalidScan {
        start: u32,
        end: u32,
        max: u32,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(error) => write!(f, "{error}"),
            Error::BadMagic(magic) => {
                write!(f, "frame starts with {magic:#06x}, not the magic 0x5744")
            }
            Error::BadVersion(version) => write!(f, "protocol version {version} is not supported"),
            Error::PayloadTooLarge(length) => {
                write!(f, "payload of {length:#x} bytes is too large")
            }
            Error::UnknownType(kind) => write!(f, "unknown message type {kind:#04x}"),
            Error::BadPayload { kind, length } => {
                write!(
                    f,
                    "message {kind:#04x} cannot have a payload of {length} bytes"
                )
            }
            Error::UnexpectedMessage(kind) => write!(f, "unexpected message {kind:#04x}"),
            Error::Agent(code) => write!(f, "the agent answered with error {code}"),
            Error::Refused { address, length } => write!(
                f,
                "the agent does not read {length:#x} bytes at {address:#010x} since they are not inside one readable range"
            ),
            Error::DisplayOff => write!(f, "the console's output to this screen is off"),
            Error::UnknownPicture {
                control,
                pitch,
                width,
                height,
            } => write!(
                f,
                "the screen shows {width}x{height} pixels with pitch {pitch} in an unknown layout (GRPH_CONTROL {control:#010x})"
            ),
            Error::ReadTooLong(length) => {
                write!(f, "{length:#x} bytes are more than one read returns")
            }
            Error::SdWriteTooLong(length) => {
                write!(f, "{length:#x} bytes are more than one SD write carries")
            }
            Error::AddressOverflow { address, length } => {
                write!(
                    f,
                    "{length:#x} bytes from {address:#010x} pass the end of the address space"
                )
            }
            Error::LogRefused(name) => {
                write!(f, "the agent does not read `{name}` in the log archive")
            }
            Error::SystemLog { status } => {
                write!(f, "the console's file system answered {status:#010x}")
            }
            Error::NameTooLong(length) => write!(f, "a file name of {length} bytes is too long"),
            Error::SdPathRefused(path) => write!(
                f,
                "the agent only accepts canonical paths under /vol/external01, not `{path}`"
            ),
            Error::BspStatus { status } => {
                write!(f, "BSP service returned {status} ({status:#010x})")
            }
            Error::InvalidBspPulse { color, duration_ms } => write!(
                f,
                "unsupported LED pulse color {color:#x} or duration {duration_ms} ms (allowed colors: 0x00..=0x3f; duration: 0 to hold, or 100..=5000 ms)"
            ),
            Error::InvalidWrite { address, length } => write!(
                f,
                "a write of {length} bytes at {address:#010x} must be 4 to 64 bytes, a multiple of 4, at a 4-byte aligned address"
            ),
            Error::InvalidScan { start, end, max } => write!(
                f,
                "a thread scan of {start:#010x}..{end:#010x} for {max} threads needs aligned bounds, end after start, at most 64 MiB and a count from 1 to 256"
            ),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Error::Io(error)
    }
}
