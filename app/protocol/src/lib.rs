//! The protocol between the PC and the toolkit's agent in IOSU (`docs/app.md`)
mod client;
mod error;
mod frame;
mod message;

pub use client::{AgentInfo, Client, CrashReport, DEFAULT_CONSOLE, DEFAULT_PORT, Event};
pub use error::Error;
pub use frame::{Frame, HEADER_LEN, MAGIC, MAX_PAYLOAD, VERSION};
pub use message::{
    ErrorCode, LedState, LedStatus, LogFile, LogList, LogRead, MAX_LOG_NAME, MAX_READ, MemoryRead,
    MemoryRegion, Message, ReadMethod, Request, kind,
};
