//! The protocol between the PC and the toolkit's agent in IOSU (`docs/protocol.md`)
mod client;
mod cpu;
mod error;
mod frame;
mod message;

pub use client::{AgentInfo, Client, CrashReport, DEFAULT_PORT, Event};
pub use cpu::{CpuMeter, TIMEBASE_HZ};
pub use error::Error;
pub use frame::{Frame, HEADER_LEN, MAGIC, MAX_PAYLOAD, VERSION};
pub use message::{
    BSP_LED_BLUE, BSP_LED_MASK, BSP_LED_ORANGE, BSP_LED_PURPLE, BSP_LED_RED, BspAttribute,
    BspLedState, BspLedStatus, CPU_CORES, CpuCoreTime, CpuStatus, DRC_PAIR_MAX_SECONDS,
    DRC_PAIR_SLOTS, DisplayTrace, DrcPairCode, DrcPairingStatus, DrcWlanSettings, DrhReset,
    ErrorCode, LedState, LedStatus, LogFile, LogList, LogRead, MAX_LOG_NAME, MAX_READ,
    MAX_SCAN_SPAN, MAX_SCAN_THREADS, MAX_SD_PATH, MAX_SD_WRITE, MAX_WRITE, MIN_WRITE, MemoryRead,
    MemoryRegion, Message, ReadMethod, Request, SD_LIST_LIMIT, SdEntry, SdList, SdRead, SdStatus,
    SdWrite, TRACE_REGISTERS, ThreadScan, TraceRecord, WriteResult, kind,
};
