use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use crate::error::Error;
use crate::frame::Frame;
use crate::message::{
    BSP_LED_MASK, BspAttribute, BspLedStatus, CPU_CORES, CpuCoreTime, DisplayTrace, DrcPairCode,
    DrcPairingStatus, DrcWlanSettings, DrhReset, LedStatus, LogFile, LogList, LogRead,
    MAX_LOG_NAME, MAX_READ, MAX_SCAN_SPAN, MAX_SCAN_THREADS, MAX_SD_PATH, MAX_SD_WRITE, MAX_WRITE,
    MIN_WRITE, MemoryRead, MemoryRegion, Message, Request, SD_LIST_LIMIT, SdList, SdRead, SdStatus,
    SdWrite, ThreadScan, WriteResult,
};

pub const DEFAULT_PORT: u16 = 7970;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentInfo {
    pub version: u16,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashReport {
    /// Crashes since the agent started; 0 when there was none
    pub number: u32,
    pub text: String,
}

/// What the agent sends without being asked
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Crash { number: u32 },
}

/// A blocking connection to the agent
pub struct Client {
    stream: TcpStream,
    events: VecDeque<Event>,
    read_timeout: Option<Duration>,
    deadline: Option<Instant>,
}

impl Client {
    pub fn connect(address: impl ToSocketAddrs, timeout: Duration) -> Result<Client, Error> {
        let mut last_error =
            io::Error::new(io::ErrorKind::NotFound, "the address resolves to nothing");
        for socket_address in address.to_socket_addrs()? {
            match TcpStream::connect_timeout(&socket_address, timeout) {
                Ok(stream) => return Client::from_stream(stream),
                Err(error) => last_error = error,
            }
        }

        Err(last_error.into())
    }

    pub fn from_stream(stream: TcpStream) -> Result<Client, Error> {
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(REQUEST_TIMEOUT))?;
        stream.set_write_timeout(Some(REQUEST_TIMEOUT))?;
        Ok(Client {
            stream,
            events: VecDeque::new(),
            read_timeout: Some(REQUEST_TIMEOUT),
            deadline: None,
        })
    }

    /// How long a reply may take; `None` waits for ever. Events are always waited for without limit.
    pub fn set_read_timeout(&mut self, timeout: Option<Duration>) -> Result<(), Error> {
        self.stream.set_read_timeout(timeout)?;
        self.read_timeout = timeout;
        Ok(())
    }

    /// Set an absolute deadline for network I/O. `None` leaves I/O unbounded by a deadline.
    /// Discard the connection after an I/O error, which can leave a partial frame.
    pub fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.deadline = deadline;
    }

    pub fn hello(&mut self) -> Result<AgentInfo, Error> {
        match self.request(Request::Hello)? {
            Message::Hello { version, name } => Ok(AgentInfo { version, name }),
            other => Err(unexpected(&other)),
        }
    }

    /// One request: at most 0x10000 bytes, all inside one readable range
    pub fn read_memory(&mut self, address: u32, length: u32) -> Result<Vec<u8>, Error> {
        if length > MAX_READ {
            return Err(Error::ReadTooLong(length));
        }

        match self.request(Request::ReadMemory { address, length })? {
            Message::ReadMemory(MemoryRead::Data(bytes)) if bytes.len() == length as usize => {
                Ok(bytes)
            }
            Message::ReadMemory(MemoryRead::Data(bytes)) => Err(Error::BadPayload {
                kind: crate::message::kind::READ_MEMORY_REPLY,
                length: bytes.len(),
            }),
            Message::ReadMemory(MemoryRead::Refused) => Err(Error::Refused { address, length }),
            other => Err(unexpected(&other)),
        }
    }

    /// Any length, in as many requests as it takes
    pub fn read_range(&mut self, address: u32, length: u32) -> Result<Vec<u8>, Error> {
        let end = u64::from(address) + u64::from(length);
        if end > u64::from(u32::MAX) + 1 {
            return Err(Error::AddressOverflow {
                address,
                length: u64::from(length),
            });
        }

        let mut bytes = Vec::with_capacity(length as usize);
        let mut next = address;

        while (bytes.len() as u32) < length {
            let part = (length - bytes.len() as u32).min(MAX_READ);
            bytes.extend(self.read_memory(next, part)?);
            next = next.wrapping_add(part);
        }

        Ok(bytes)
    }

    pub fn crash_report(&mut self) -> Result<CrashReport, Error> {
        match self.request(Request::CrashReport)? {
            Message::CrashReport { number, text } => Ok(CrashReport { number, text }),
            other => Err(unexpected(&other)),
        }
    }

    /// The regular files of the console's log archive (`/vol/system/logs`) the agent reads
    pub fn list_system_logs(&mut self) -> Result<Vec<LogFile>, Error> {
        match self.request(Request::ListSystemLogs)? {
            Message::SystemLogs(LogList::Files(files)) => Ok(files),
            Message::SystemLogs(LogList::Failed(status)) => Err(Error::SystemLog { status }),
            other => Err(unexpected(&other)),
        }
    }

    /// One request: at most 0x10000 bytes from `offset`, fewer at the end of the file
    pub fn read_system_log_part(
        &mut self,
        name: &str,
        offset: u32,
        length: u32,
    ) -> Result<Vec<u8>, Error> {
        if length > MAX_READ {
            return Err(Error::ReadTooLong(length));
        }

        if name.len() > MAX_LOG_NAME {
            return Err(Error::NameTooLong(name.len()));
        }

        let request = Request::ReadSystemLog {
            offset,
            length,
            name: name.to_string(),
        };

        match self.request(request)? {
            Message::SystemLog(LogRead::Data(bytes)) if bytes.len() <= length as usize => Ok(bytes),
            Message::SystemLog(LogRead::Data(bytes)) => Err(Error::BadPayload {
                kind: crate::message::kind::READ_SYSTEM_LOG_REPLY,
                length: bytes.len(),
            }),
            Message::SystemLog(LogRead::Refused) => Err(Error::LogRefused(name.to_string())),
            Message::SystemLog(LogRead::Failed(status)) => Err(Error::SystemLog { status }),
            other => Err(unexpected(&other)),
        }
    }

    /// A whole file, in as many requests as it takes
    pub fn read_system_log(&mut self, name: &str) -> Result<Vec<u8>, Error> {
        let mut bytes = Vec::new();

        loop {
            let part = self.read_system_log_part(name, bytes.len() as u32, MAX_READ)?;
            let done = part.len() < MAX_READ as usize;
            bytes.extend(part);

            if done {
                return Ok(bytes);
            }
        }
    }

    pub fn memory_regions(&mut self) -> Result<Vec<MemoryRegion>, Error> {
        match self.request(Request::MemoryRegions)? {
            Message::MemoryRegions(regions) => Ok(regions),
            other => Err(unexpected(&other)),
        }
    }

    pub fn led_status(&mut self) -> Result<LedStatus, Error> {
        match self.request(Request::LedStatus)? {
            Message::LedStatus(status) => Ok(status),
            other => Err(unexpected(&other)),
        }
    }

    pub fn read_bsp(&mut self, attribute: BspAttribute) -> Result<Vec<u8>, Error> {
        match self.request(Request::ReadBsp { id: attribute.id() })? {
            Message::BspRead { status: 0, bytes } if bytes.len() == attribute.size() => Ok(bytes),
            Message::BspRead { status: 0, bytes } => Err(Error::BadPayload {
                kind: crate::message::kind::READ_BSP_REPLY,
                length: bytes.len(),
            }),
            Message::BspRead { status, .. } => Err(Error::BspStatus { status }),
            other => Err(unexpected(&other)),
        }
    }

    /// Queues an LED preview; `duration_ms` 0 holds it until `restore_led` or a crash
    pub fn pulse_led(&mut self, color: u32, duration_ms: u32) -> Result<u32, Error> {
        if color & !BSP_LED_MASK != 0 || (duration_ms != 0 && !(100..=5000).contains(&duration_ms))
        {
            return Err(Error::InvalidBspPulse { color, duration_ms });
        }

        match self.request(Request::PulseLed { color, duration_ms })? {
            Message::LedPulse { status: 0, ticket } => Ok(ticket),
            Message::LedPulse { status, .. } => Err(Error::BspStatus { status }),
            other => Err(unexpected(&other)),
        }
    }

    /// Asks the agent to restore the original LED byte of a queued or active preview now
    pub fn restore_led(&mut self, ticket: u32) -> Result<(), Error> {
        match self.request(Request::RestoreLed { ticket })? {
            Message::LedRestore { status: 0 } => Ok(()),
            Message::LedRestore { status } => Err(Error::BspStatus { status }),
            other => Err(unexpected(&other)),
        }
    }

    /// Writes the BSP's `CCRH/Reset`. Older agents answer with an unknown-request error.
    pub fn reset_drh(&mut self, mode: DrhReset) -> Result<(), Error> {
        match self.request(Request::ResetDrh { mode: mode.mode() })? {
            Message::DrhReset { status: 0 } => Ok(()),
            Message::DrhReset { status } => Err(Error::BspStatus { status }),
            other => Err(unexpected(&other)),
        }
    }

    /// Writes `GPIO/FanSpeed` (0 or 1). Older agents answer with an unknown-request error.
    pub fn set_fan_mode(&mut self, mode: u32) -> Result<(), Error> {
        match self.request(Request::SetFanMode { mode })? {
            Message::FanMode { status: 0 } => Ok(()),
            Message::FanMode { status } => Err(Error::BspStatus { status }),
            other => Err(unexpected(&other)),
        }
    }

    /// Opens the DRH's WPS registrar for GamePad `slot` for `seconds`, as nn_ccr's
    /// `CCRSysStartPairing` does, and returns the sync code. Older agents answer with an
    /// unknown-request error.
    pub fn start_drc_pairing(&mut self, slot: u32, seconds: u32) -> Result<DrcPairCode, Error> {
        match self.request(Request::StartDrcPairing { slot, seconds })? {
            Message::DrcPairingStarted { status: 0, code } => Ok(code),
            Message::DrcPairingStarted { status, .. } => Err(Error::DrcPairing { status }),
            other => Err(unexpected(&other)),
        }
    }

    pub fn stop_drc_pairing(&mut self) -> Result<(), Error> {
        match self.request(Request::StopDrcPairing)? {
            Message::DrcPairingStopped { status: 0 } => Ok(()),
            Message::DrcPairingStopped { status } => Err(Error::DrcPairing { status }),
            other => Err(unexpected(&other)),
        }
    }

    pub fn drc_pairing_status(&mut self) -> Result<DrcPairingStatus, Error> {
        match self.request(Request::DrcPairingStatus)? {
            Message::DrcPairingStatus { status: 0, pairing } => Ok(pairing),
            Message::DrcPairingStatus { status, .. } => Err(Error::DrcPairing { status }),
            other => Err(unexpected(&other)),
        }
    }

    /// The DRH's WLAN settings, which hold the GamePad network's name and WPA2 key
    pub fn drc_wlan_settings(&mut self) -> Result<DrcWlanSettings, Error> {
        match self.request(Request::DrcWlanSettings)? {
            Message::DrcWlanSettings {
                status: 0,
                settings,
            } => Ok(settings),
            Message::DrcWlanSettings { status, .. } => Err(Error::DrcPairing { status }),
            other => Err(unexpected(&other)),
        }
    }

    pub fn bsp_led_status(&mut self) -> Result<BspLedStatus, Error> {
        match self.request(Request::BspLedStatus)? {
            Message::BspLedStatus(status) => Ok(status),
            other => Err(unexpected(&other)),
        }
    }

    /// Reads each PowerPC core's accumulated idle time. Older agents answer with an
    /// unknown-request error.
    pub fn cpu_times(&mut self) -> Result<[CpuCoreTime; CPU_CORES], Error> {
        match self.request(Request::CpuTimes)? {
            Message::CpuTimes(cores) => Ok(cores),
            other => Err(unexpected(&other)),
        }
    }

    /// Writes 4 to 64 bytes in whole words. The agent flushes the IOSU data cache and answers with
    /// the bytes read back; the PowerPC's caches are not touched. Older agents answer with an
    /// unknown-request error.
    pub fn write_memory(&mut self, address: u32, bytes: &[u8]) -> Result<WriteResult, Error> {
        if !(MIN_WRITE..=MAX_WRITE).contains(&bytes.len())
            || !bytes.len().is_multiple_of(4)
            || !address.is_multiple_of(4)
        {
            return Err(Error::InvalidWrite {
                address,
                length: bytes.len(),
            });
        }

        let request = Request::WriteMemory {
            address,
            bytes: bytes.to_vec(),
        };

        match self.request(request)? {
            Message::WriteMemory(WriteResult::Written(read_back))
                if read_back.len() != bytes.len() =>
            {
                Err(Error::BadPayload {
                    kind: crate::message::kind::WRITE_MEMORY_REPLY,
                    length: read_back.len(),
                })
            }
            Message::WriteMemory(result) => Ok(result),
            other => Err(unexpected(&other)),
        }
    }

    /// Scans `[start, end)` for OSThread tags: at most 64 MiB and `max` (1..=256) threads. When
    /// the scan stops early, `next` is where to continue. Older agents answer with an
    /// unknown-request error.
    pub fn find_threads(&mut self, start: u32, end: u32, max: u32) -> Result<ThreadScan, Error> {
        if !start.is_multiple_of(4)
            || !end.is_multiple_of(4)
            || end <= start
            || end - start > MAX_SCAN_SPAN
            || !(1..=MAX_SCAN_THREADS).contains(&max)
        {
            return Err(Error::InvalidScan { start, end, max });
        }

        match self.request(Request::FindThreads { start, end, max })? {
            Message::FindThreads(ThreadScan::Found { next, threads }) => {
                let ordered = threads.windows(2).all(|pair| pair[0] < pair[1]);
                let inside = threads.iter().all(|&thread| (start..end).contains(&thread));

                if threads.len() > max as usize
                    || !ordered
                    || !inside
                    || next <= start
                    || next > end
                {
                    return Err(Error::BadPayload {
                        kind: crate::message::kind::FIND_THREADS_REPLY,
                        length: threads.len(),
                    });
                }

                Ok(ThreadScan::Found { next, threads })
            }
            Message::FindThreads(ThreadScan::Refused) => Ok(ThreadScan::Refused),
            other => Err(unexpected(&other)),
        }
    }

    /// Arms a trace of the next title switch (`arm`), or reads the last trace
    pub fn display_trace(&mut self, arm: bool) -> Result<DisplayTrace, Error> {
        match self.request(Request::DisplayTrace { arm })? {
            Message::DisplayTrace(trace) => Ok(trace),
            other => Err(unexpected(&other)),
        }
    }

    /// Lists one page of an allowed storage mount. Paths must be canonical.
    pub fn list_sd(&mut self, path: &str, offset: u32) -> Result<SdList, Error> {
        validate_sd_path(path)?;

        match self.request(Request::ListSd {
            path: path.to_owned(),
            offset,
        })? {
            Message::SdList(SdList::Entries {
                next_offset,
                entries,
            }) => {
                let expected_next = offset.checked_add(entries.len() as u32);

                if entries.len() > usize::from(SD_LIST_LIMIT)
                    || next_offset.is_some_and(|next| {
                        entries.len() != usize::from(SD_LIST_LIMIT)
                            || Some(next) != expected_next
                            || next <= offset
                    })
                {
                    return Err(Error::BadPayload {
                        kind: crate::message::kind::LIST_SD_REPLY,
                        length: entries.len(),
                    });
                }

                Ok(SdList::Entries {
                    next_offset,
                    entries,
                })
            }
            Message::SdList(page @ SdList::Failed(_)) => Ok(page),
            other => Err(unexpected(&other)),
        }
    }

    /// Reads at most one protocol chunk from an SD file.
    pub fn read_sd(&mut self, path: &str, offset: u32, length: u32) -> Result<SdRead, Error> {
        validate_sd_path(path)?;

        if length > MAX_READ {
            return Err(Error::ReadTooLong(length));
        }

        match self.request(Request::ReadSd {
            path: path.to_owned(),
            offset,
            length,
        })? {
            Message::SdRead(SdRead::Data { size, bytes })
                if bytes.len() == size.saturating_sub(offset).min(length) as usize =>
            {
                Ok(SdRead::Data { size, bytes })
            }
            Message::SdRead(SdRead::Data { bytes, .. }) => Err(Error::BadPayload {
                kind: crate::message::kind::READ_SD_REPLY,
                length: bytes.len(),
            }),
            Message::SdRead(read) => Ok(read),
            other => Err(unexpected(&other)),
        }
    }

    /// Writes one chunk of an SD card file below `/vol/external01`. Offset 0 creates or truncates
    /// the file; a later offset must equal the file's current size. Older agents answer with an
    /// unknown-request error.
    pub fn write_sd(&mut self, path: &str, offset: u32, data: &[u8]) -> Result<SdWrite, Error> {
        validate_sd_write_path(path)?;
        if data.len() > MAX_SD_WRITE as usize {
            return Err(Error::SdWriteTooLong(data.len()));
        }
        match self.request(Request::WriteSd {
            path: path.to_owned(),
            offset,
            data: data.to_vec(),
        })? {
            Message::SdWrite(SdWrite::Written { size })
                if offset.checked_add(data.len() as u32) != Some(size) =>
            {
                Err(Error::BadPayload {
                    kind: crate::message::kind::WRITE_SD_REPLY,
                    length: size as usize,
                })
            }
            Message::SdWrite(write) => Ok(write),
            other => Err(unexpected(&other)),
        }
    }

    /// Removes a file or an empty folder below `/vol/external01`. Older agents answer with an
    /// unknown-request error.
    pub fn remove_sd(&mut self, path: &str) -> Result<SdStatus, Error> {
        validate_sd_write_path(path)?;
        match self.request(Request::RemoveSd {
            path: path.to_owned(),
        })? {
            Message::SdRemove(status) => Ok(status),
            other => Err(unexpected(&other)),
        }
    }

    /// Renames or moves a file or folder within `/vol/external01`; it fails if the target exists.
    /// Older agents answer with an unknown-request error.
    pub fn rename_sd(&mut self, from: &str, to: &str) -> Result<SdStatus, Error> {
        validate_sd_write_path(from)?;
        validate_sd_write_path(to)?;
        match self.request(Request::RenameSd {
            from: from.to_owned(),
            to: to.to_owned(),
        })? {
            Message::SdRename(status) => Ok(status),
            other => Err(unexpected(&other)),
        }
    }

    /// Creates one folder below `/vol/external01`; its parent must exist. Older agents answer with
    /// an unknown-request error.
    pub fn make_sd_directory(&mut self, path: &str) -> Result<SdStatus, Error> {
        validate_sd_write_path(path)?;
        match self.request(Request::MakeSdDirectory {
            path: path.to_owned(),
        })? {
            Message::SdMakeDirectory(status) => Ok(status),
            other => Err(unexpected(&other)),
        }
    }

    /// Returns once the agent has answered; the console restarts after that
    pub fn restart(&mut self) -> Result<(), Error> {
        match self.request(Request::Restart)? {
            Message::Restarting => Ok(()),
            other => Err(unexpected(&other)),
        }
    }

    /// Asks the console to power off after acknowledging the request.
    pub fn power_off(&mut self) -> Result<(), Error> {
        match self.request(Request::PowerOff)? {
            Message::PoweringOff => Ok(()),
            other => Err(unexpected(&other)),
        }
    }

    /// Waits for the next event, for as long as it takes
    pub fn next_event(&mut self) -> Result<Event, Error> {
        if let Some(event) = self.events.pop_front() {
            return Ok(event);
        }

        self.stream.set_read_timeout(None)?;
        let result = self.read_event();
        self.stream.set_read_timeout(self.read_timeout)?;
        result
    }

    /// Waits up to `timeout` for the next event, so that a caller can look at other things in between.
    /// `None` when none came.
    pub fn wait_event(&mut self, timeout: Duration) -> Result<Option<Event>, Error> {
        if let Some(event) = self.events.pop_front() {
            return Ok(Some(event));
        }

        let peek_timeout = match self.deadline {
            Some(deadline) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(io::Error::from(io::ErrorKind::TimedOut).into());
                }

                timeout.min(remaining)
            }
            None => timeout,
        };

        self.stream.set_read_timeout(Some(peek_timeout))?;
        let arrived = self.stream.peek(&mut [0]);
        self.stream.set_read_timeout(self.read_timeout)?;

        match arrived {
            Ok(0) => Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
            Ok(_) => self.read_event().map(Some),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                if self
                    .deadline
                    .is_some_and(|deadline| Instant::now() >= deadline)
                {
                    Err(io::Error::from(io::ErrorKind::TimedOut).into())
                } else {
                    Ok(None)
                }
            }
            Err(error) => Err(error.into()),
        }
    }

    fn read_event(&mut self) -> Result<Event, Error> {
        match self.read_message()? {
            Message::Crash { number } => Ok(Event::Crash { number }),
            other => Err(unexpected(&other)),
        }
    }

    fn read_message(&mut self) -> Result<Message, Error> {
        if let Some(deadline) = self.deadline {
            let mut io = DeadlineIo::new(&mut self.stream, deadline)?;
            Message::from_frame(&Frame::read_from(&mut io)?)
        } else {
            Message::from_frame(&Frame::read_from(&mut self.stream)?)
        }
    }

    fn request(&mut self, request: Request) -> Result<Message, Error> {
        if let Some(deadline) = self.deadline {
            let mut io = DeadlineIo::new(&mut self.stream, deadline)?;
            request.to_frame().write_to(&mut io)?;
        } else {
            request.to_frame().write_to(&mut self.stream)?;
        }

        loop {
            match self.read_message()? {
                Message::Crash { number } => self.events.push_back(Event::Crash { number }),
                Message::Error(code) => return Err(Error::Agent(code)),
                reply => return Ok(reply),
            }
        }
    }
}

fn validate_sd_path(path: &str) -> Result<(), Error> {
    let bytes = path.as_bytes();
    let roots = [
        "/vol/external01",
        "/vol/storage_mlc01",
        "/vol/storage_usb01",
        "/vol/system",
        "/vol/system_slc",
        "/vol/storage_slccmpt01",
    ];

    let prefix = roots
        .iter()
        .find(|root| {
            path == **root
                || path
                    .strip_prefix(**root)
                    .is_some_and(|tail| tail.starts_with('/'))
        })
        .ok_or_else(|| Error::SdPathRefused(path.to_owned()))?
        .as_bytes();

    if bytes.len() > MAX_SD_PATH
        || bytes.len() < prefix.len()
        || !bytes.starts_with(prefix)
        || (bytes.len() > prefix.len() && bytes[prefix.len()] != b'/')
        || !bytes.is_ascii()
        || bytes
            .iter()
            .any(|byte| !(0x20..=0x7e).contains(byte) || *byte == b'\\')
    {
        return Err(Error::SdPathRefused(path.to_owned()));
    }

    if bytes.len() == prefix.len() {
        return Ok(());
    }

    let suffix = &bytes[prefix.len() + 1..];
    if suffix.is_empty()
        || suffix
            .split(|byte| *byte == b'/')
            .any(|part| part.is_empty() || part == b"." || part == b"..")
    {
        return Err(Error::SdPathRefused(path.to_owned()));
    }

    Ok(())
}

/// Writes are only allowed below the SD card, never on the card's root itself
fn validate_sd_write_path(path: &str) -> Result<(), Error> {
    validate_sd_path(path)?;
    if !path.starts_with("/vol/external01/") {
        return Err(Error::SdPathRefused(path.to_owned()));
    }
    Ok(())
}

struct DeadlineIo<'a> {
    stream: &'a mut TcpStream,
    deadline: Instant,
    read_timeout: Option<Duration>,
    write_timeout: Option<Duration>,
}

impl<'a> DeadlineIo<'a> {
    fn new(stream: &'a mut TcpStream, deadline: Instant) -> io::Result<Self> {
        Ok(Self {
            read_timeout: stream.read_timeout()?,
            write_timeout: stream.write_timeout()?,
            stream,
            deadline,
        })
    }

    fn timeout(&self, existing: Option<Duration>) -> io::Result<Duration> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        Ok(existing.map_or(remaining, |timeout| timeout.min(remaining)))
    }

    fn deadline_limits(&self, existing: Option<Duration>) -> bool {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        existing.is_none_or(|timeout| remaining <= timeout)
    }

    fn map_io_result<T>(&self, result: io::Result<T>, deadline_limited: bool) -> io::Result<T> {
        match result {
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) && (deadline_limited || Instant::now() >= self.deadline) =>
            {
                Err(io::Error::from(io::ErrorKind::TimedOut))
            }
            other => other,
        }
    }
}

impl Read for DeadlineIo<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let deadline_limited = self.deadline_limits(self.read_timeout);
        self.stream
            .set_read_timeout(Some(self.timeout(self.read_timeout)?))?;
        let result = self.stream.read(buffer);
        self.map_io_result(result, deadline_limited)
    }
}

impl Write for DeadlineIo<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let deadline_limited = self.deadline_limits(self.write_timeout);
        self.stream
            .set_write_timeout(Some(self.timeout(self.write_timeout)?))?;
        let result = self.stream.write(buffer);
        self.map_io_result(result, deadline_limited)
    }

    fn flush(&mut self) -> io::Result<()> {
        let deadline_limited = self.deadline_limits(self.write_timeout);
        self.stream
            .set_write_timeout(Some(self.timeout(self.write_timeout)?))?;
        let result = self.stream.flush();
        self.map_io_result(result, deadline_limited)
    }
}

impl Drop for DeadlineIo<'_> {
    fn drop(&mut self) {
        let _ = self.stream.set_read_timeout(self.read_timeout);
        let _ = self.stream.set_write_timeout(self.write_timeout);
    }
}

fn unexpected(message: &Message) -> Error {
    Error::UnexpectedMessage(message.to_frame().kind)
}

#[cfg(test)]
mod sd_path_tests {
    use super::*;

    #[test]
    fn sd_paths_are_confined_and_canonical() {
        for path in [
            "/vol/external01",
            "/vol/system",
            "/vol/storage_mlc01/usr",
            "/vol/storage_usb01",
            "/vol/external01/apps",
            "/vol/external01/a b/test.rpx",
        ] {
            assert!(validate_sd_path(path).is_ok(), "{path}");
        }

        for path in [
            "/vol/system_other",
            "/vol/external010/x",
            "/vol/external01/../system",
            "/vol/external01/a//b",
            "/vol/external01/./a",
            "/vol/external01/a/",
            "/vol/external01/a\\b",
            "/vol/external01/é",
        ] {
            assert!(validate_sd_path(path).is_err(), "{path}");
        }
    }

    #[test]
    fn sd_writes_are_confined_to_files_below_the_card() {
        for path in ["/vol/external01/apps", "/vol/external01/a b/test.rpx"] {
            assert!(validate_sd_write_path(path).is_ok(), "{path}");
        }
        for path in [
            "/vol/external01",
            "/vol/external01/",
            "/vol/storage_mlc01/usr",
            "/vol/system/logs",
            "/vol/external010/x",
            "/vol/external01/../system",
            "/vol/external01/a//b",
            "/vol/external01/a/",
            "",
        ] {
            assert!(validate_sd_write_path(path).is_err(), "{path}");
        }
    }
}
