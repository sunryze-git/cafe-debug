use std::collections::VecDeque;
use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::error::Error;
use crate::frame::Frame;
use crate::message::{
    LogFile, LogList, LogRead, MAX_LOG_NAME, MAX_READ, MemoryRead, Message, Request,
};

pub const DEFAULT_PORT: u16 = 7970;
/// The development console on the LAN
pub const DEFAULT_CONSOLE: &str = "192.168.1.20";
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
        })
    }

    /// How long a reply may take; `None` waits for ever. Events are always waited for without limit.
    pub fn set_read_timeout(&mut self, timeout: Option<Duration>) -> Result<(), Error> {
        self.stream.set_read_timeout(timeout)?;
        self.read_timeout = timeout;
        Ok(())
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

    /// Returns once the agent has answered; the console restarts after that
    pub fn restart(&mut self) -> Result<(), Error> {
        match self.request(Request::Restart)? {
            Message::Restarting => Ok(()),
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
        self.stream.set_read_timeout(Some(timeout))?;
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
                Ok(None)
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
        Message::from_frame(&Frame::read_from(&mut self.stream)?)
    }

    fn request(&mut self, request: Request) -> Result<Message, Error> {
        request.to_frame().write_to(&mut self.stream)?;
        loop {
            match self.read_message()? {
                Message::Crash { number } => self.events.push_back(Event::Crash { number }),
                Message::Error(code) => return Err(Error::Agent(code)),
                reply => return Ok(reply),
            }
        }
    }
}

fn unexpected(message: &Message) -> Error {
    Error::UnexpectedMessage(message.to_frame().kind)
}
