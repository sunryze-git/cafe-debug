use std::fmt;

use crate::error::Error;
use crate::frame::Frame;

pub const MAX_READ: u32 = 0x10000;
/// The longest file name a request carries
pub const MAX_LOG_NAME: usize = 255;

pub mod kind {
    pub const HELLO: u8 = 0x01;
    pub const READ_MEMORY: u8 = 0x02;
    pub const CRASH_REPORT: u8 = 0x03;
    pub const RESTART: u8 = 0x04;
    pub const LIST_SYSTEM_LOGS: u8 = 0x05;
    pub const READ_SYSTEM_LOG: u8 = 0x06;
    pub const HELLO_REPLY: u8 = 0x81;
    pub const READ_MEMORY_REPLY: u8 = 0x82;
    pub const CRASH_REPORT_REPLY: u8 = 0x83;
    pub const RESTART_REPLY: u8 = 0x84;
    pub const LIST_SYSTEM_LOGS_REPLY: u8 = 0x85;
    pub const READ_SYSTEM_LOG_REPLY: u8 = 0x86;
    pub const CRASH: u8 = 0xC1;
    pub const ERROR: u8 = 0xFF;
}

const READ_STATUS_OK: u32 = 0;
const READ_STATUS_REFUSED: u32 = 1;
const LOG_STATUS_OK: u32 = 0;
const LOG_STATUS_REFUSED: u32 = 1;
/// u32 offset, u32 length, u8 name length
const READ_LOG_HEADER: usize = 9;
/// u32 size, two 8-byte times, u8 name length
const LOG_FILE_HEADER: usize = 21;

/// What the PC asks of the agent
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Hello,
    ReadMemory {
        address: u32,
        length: u32,
    },
    CrashReport,
    Restart,
    ListSystemLogs,
    /// Bytes of a file in the console's log archive; `name` is at most 255 bytes
    ReadSystemLog {
        offset: u32,
        length: u32,
        name: String,
    },
}

/// A file of the console's log archive, with the time words of its directory entry as they are
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFile {
    pub name: String,
    pub size: u32,
    pub created: u64,
    pub modified: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogList {
    Files(Vec<LogFile>),
    /// The file system's status
    Failed(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogRead {
    /// Shorter than asked at the end of the file
    Data(Vec<u8>),
    /// The agent does not read a file of that name
    Refused,
    /// The file system's status
    Failed(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    UnknownType,
    BadLength,
    BadHeader,
    Other(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemoryRead {
    Data(Vec<u8>),
    Refused,
}

/// What the agent sends: replies, and the events it sends on its own
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Hello { version: u16, name: String },
    ReadMemory(MemoryRead),
    CrashReport { number: u32, text: String },
    Restarting,
    SystemLogs(LogList),
    SystemLog(LogRead),
    Crash { number: u32 },
    Error(ErrorCode),
}

impl ErrorCode {
    pub fn from_u32(code: u32) -> Self {
        match code {
            1 => ErrorCode::UnknownType,
            2 => ErrorCode::BadLength,
            3 => ErrorCode::BadHeader,
            other => ErrorCode::Other(other),
        }
    }

    pub fn to_u32(self) -> u32 {
        match self {
            ErrorCode::UnknownType => 1,
            ErrorCode::BadLength => 2,
            ErrorCode::BadHeader => 3,
            ErrorCode::Other(code) => code,
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorCode::UnknownType => write!(f, "unknown request type"),
            ErrorCode::BadLength => write!(f, "bad length"),
            ErrorCode::BadHeader => write!(f, "bad magic or version"),
            ErrorCode::Other(code) => write!(f, "code {code}"),
        }
    }
}

fn bad_payload(frame: &Frame) -> Error {
    Error::BadPayload {
        kind: frame.kind,
        length: frame.payload.len(),
    }
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn encode_log_files(files: &[LogFile]) -> Vec<u8> {
    let mut payload = LOG_STATUS_OK.to_be_bytes().to_vec();
    payload.extend_from_slice(&(files.len() as u32).to_be_bytes());
    for file in files {
        let name = &file.name.as_bytes()[..file.name.len().min(MAX_LOG_NAME)];
        payload.extend_from_slice(&file.size.to_be_bytes());
        payload.extend_from_slice(&file.created.to_be_bytes());
        payload.extend_from_slice(&file.modified.to_be_bytes());
        payload.push(name.len() as u8);
        payload.extend_from_slice(name);
    }
    payload
}

/// `None` when the entries do not fill the payload exactly
fn decode_log_list(payload: &[u8]) -> Option<Message> {
    let status = word(payload);
    let count = word(&payload[4..]) as usize;
    let mut rest = &payload[8..];
    if status != LOG_STATUS_OK {
        return (count == 0 && rest.is_empty())
            .then_some(Message::SystemLogs(LogList::Failed(status)));
    }
    let mut files = Vec::new();
    for _ in 0..count {
        if rest.len() < LOG_FILE_HEADER {
            return None;
        }
        let name_length = usize::from(rest[LOG_FILE_HEADER - 1]);
        let entry_length = LOG_FILE_HEADER + name_length;
        if rest.len() < entry_length {
            return None;
        }
        files.push(LogFile {
            size: word(rest),
            created: u64::from_be_bytes(rest[4..12].try_into().ok()?),
            modified: u64::from_be_bytes(rest[12..20].try_into().ok()?),
            name: String::from_utf8_lossy(&rest[LOG_FILE_HEADER..entry_length]).into_owned(),
        });
        rest = &rest[entry_length..];
    }
    rest.is_empty()
        .then_some(Message::SystemLogs(LogList::Files(files)))
}

impl Request {
    pub fn to_frame(&self) -> Frame {
        match self {
            Request::Hello => Frame::new(kind::HELLO, Vec::new()),
            Request::ReadMemory { address, length } => {
                let mut payload = address.to_be_bytes().to_vec();
                payload.extend_from_slice(&length.to_be_bytes());
                Frame::new(kind::READ_MEMORY, payload)
            }
            Request::CrashReport => Frame::new(kind::CRASH_REPORT, Vec::new()),
            Request::Restart => Frame::new(kind::RESTART, Vec::new()),
            Request::ListSystemLogs => Frame::new(kind::LIST_SYSTEM_LOGS, Vec::new()),
            Request::ReadSystemLog {
                offset,
                length,
                name,
            } => {
                let name = &name.as_bytes()[..name.len().min(MAX_LOG_NAME)];
                let mut payload = offset.to_be_bytes().to_vec();
                payload.extend_from_slice(&length.to_be_bytes());
                payload.push(name.len() as u8);
                payload.extend_from_slice(name);
                Frame::new(kind::READ_SYSTEM_LOG, payload)
            }
        }
    }

    pub fn from_frame(frame: &Frame) -> Result<Self, Error> {
        let length = frame.payload.len();
        match (frame.kind, length) {
            (kind::HELLO, 0) => Ok(Request::Hello),
            (kind::READ_MEMORY, 8) => Ok(Request::ReadMemory {
                address: word(&frame.payload),
                length: word(&frame.payload[4..]),
            }),
            (kind::CRASH_REPORT, 0) => Ok(Request::CrashReport),
            (kind::RESTART, 0) => Ok(Request::Restart),
            (kind::LIST_SYSTEM_LOGS, 0) => Ok(Request::ListSystemLogs),
            (kind::READ_SYSTEM_LOG, length)
                if length >= READ_LOG_HEADER
                    && length
                        == READ_LOG_HEADER + usize::from(frame.payload[READ_LOG_HEADER - 1]) =>
            {
                Ok(Request::ReadSystemLog {
                    offset: word(&frame.payload),
                    length: word(&frame.payload[4..]),
                    name: String::from_utf8_lossy(&frame.payload[READ_LOG_HEADER..]).into_owned(),
                })
            }
            (
                kind::HELLO
                | kind::READ_MEMORY
                | kind::CRASH_REPORT
                | kind::RESTART
                | kind::LIST_SYSTEM_LOGS
                | kind::READ_SYSTEM_LOG,
                _,
            ) => Err(bad_payload(frame)),
            (other, _) => Err(Error::UnknownType(other)),
        }
    }
}

impl Message {
    pub fn to_frame(&self) -> Frame {
        match self {
            Message::Hello { version, name } => {
                let mut payload = version.to_be_bytes().to_vec();
                payload.extend_from_slice(&[0, 0]);
                payload.extend_from_slice(name.as_bytes());
                Frame::new(kind::HELLO_REPLY, payload)
            }
            Message::ReadMemory(MemoryRead::Data(bytes)) => {
                let mut payload = READ_STATUS_OK.to_be_bytes().to_vec();
                payload.extend_from_slice(bytes);
                Frame::new(kind::READ_MEMORY_REPLY, payload)
            }
            Message::ReadMemory(MemoryRead::Refused) => Frame::new(
                kind::READ_MEMORY_REPLY,
                READ_STATUS_REFUSED.to_be_bytes().to_vec(),
            ),
            Message::CrashReport { number, text } => {
                let mut payload = number.to_be_bytes().to_vec();
                payload.extend_from_slice(text.as_bytes());
                Frame::new(kind::CRASH_REPORT_REPLY, payload)
            }
            Message::Restarting => Frame::new(kind::RESTART_REPLY, Vec::new()),
            Message::SystemLogs(list) => Frame::new(
                kind::LIST_SYSTEM_LOGS_REPLY,
                match list {
                    LogList::Files(files) => encode_log_files(files),
                    LogList::Failed(status) => {
                        let mut payload = status.to_be_bytes().to_vec();
                        payload.extend_from_slice(&0u32.to_be_bytes());
                        payload
                    }
                },
            ),
            Message::SystemLog(read) => {
                let (status, bytes): (u32, &[u8]) = match read {
                    LogRead::Data(bytes) => (LOG_STATUS_OK, bytes),
                    LogRead::Refused => (LOG_STATUS_REFUSED, &[]),
                    LogRead::Failed(status) => (*status, &[]),
                };
                let mut payload = status.to_be_bytes().to_vec();
                payload.extend_from_slice(bytes);
                Frame::new(kind::READ_SYSTEM_LOG_REPLY, payload)
            }
            Message::Crash { number } => Frame::new(kind::CRASH, number.to_be_bytes().to_vec()),
            Message::Error(code) => Frame::new(kind::ERROR, code.to_u32().to_be_bytes().to_vec()),
        }
    }

    /// The crash text is the syslog's, so bytes that are not UTF-8 are replaced
    pub fn from_frame(frame: &Frame) -> Result<Self, Error> {
        let payload = &frame.payload;
        match frame.kind {
            kind::HELLO_REPLY if payload.len() >= 4 => Ok(Message::Hello {
                version: u16::from_be_bytes([payload[0], payload[1]]),
                name: String::from_utf8_lossy(&payload[4..]).into_owned(),
            }),
            kind::READ_MEMORY_REPLY if payload.len() >= 4 => match word(payload) {
                READ_STATUS_OK => Ok(Message::ReadMemory(MemoryRead::Data(payload[4..].to_vec()))),
                READ_STATUS_REFUSED if payload.len() == 4 => {
                    Ok(Message::ReadMemory(MemoryRead::Refused))
                }
                _ => Err(bad_payload(frame)),
            },
            kind::CRASH_REPORT_REPLY if payload.len() >= 4 => Ok(Message::CrashReport {
                number: word(payload),
                text: String::from_utf8_lossy(&payload[4..]).into_owned(),
            }),
            kind::RESTART_REPLY if payload.is_empty() => Ok(Message::Restarting),
            kind::LIST_SYSTEM_LOGS_REPLY if payload.len() >= 8 => {
                decode_log_list(payload).ok_or_else(|| bad_payload(frame))
            }
            kind::READ_SYSTEM_LOG_REPLY if payload.len() >= 4 => match word(payload) {
                LOG_STATUS_OK => Ok(Message::SystemLog(LogRead::Data(payload[4..].to_vec()))),
                LOG_STATUS_REFUSED if payload.len() == 4 => {
                    Ok(Message::SystemLog(LogRead::Refused))
                }
                status if payload.len() == 4 => Ok(Message::SystemLog(LogRead::Failed(status))),
                _ => Err(bad_payload(frame)),
            },
            kind::CRASH if payload.len() == 4 => Ok(Message::Crash {
                number: word(payload),
            }),
            kind::ERROR if payload.len() == 4 => {
                Ok(Message::Error(ErrorCode::from_u32(word(payload))))
            }
            kind::HELLO_REPLY
            | kind::READ_MEMORY_REPLY
            | kind::CRASH_REPORT_REPLY
            | kind::RESTART_REPLY
            | kind::LIST_SYSTEM_LOGS_REPLY
            | kind::READ_SYSTEM_LOG_REPLY
            | kind::CRASH
            | kind::ERROR => Err(bad_payload(frame)),
            other => Err(Error::UnknownType(other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request_round_trip(request: Request) {
        let frame = request.to_frame();
        let bytes = frame.encode().unwrap();
        let decoded = Frame::read_from(&mut bytes.as_slice()).unwrap();
        assert_eq!(Request::from_frame(&decoded).unwrap(), request);
    }

    fn message_round_trip(message: Message) {
        let frame = message.to_frame();
        let bytes = frame.encode().unwrap();
        let decoded = Frame::read_from(&mut bytes.as_slice()).unwrap();
        assert_eq!(Message::from_frame(&decoded).unwrap(), message);
    }

    #[test]
    fn requests_round_trip() {
        request_round_trip(Request::Hello);
        request_round_trip(Request::ReadMemory {
            address: 0x5050_7d00,
            length: 0x10000,
        });
        request_round_trip(Request::CrashReport);
        request_round_trip(Request::Restart);
        request_round_trip(Request::ListSystemLogs);
        request_round_trip(Request::ReadSystemLog {
            offset: 0x1000,
            length: 0x10000,
            name: "87.log".into(),
        });
    }

    fn log_file(name: &str, size: u32) -> LogFile {
        LogFile {
            name: name.into(),
            size,
            created: 0x0123_4567_89ab_cdef,
            modified: 0xfedc_ba98_7654_3210,
        }
    }

    #[test]
    fn system_log_messages_round_trip() {
        message_round_trip(Message::SystemLogs(LogList::Files(vec![
            log_file("meta.bin", 4),
            log_file("87.log", 0x2f10),
            log_file("87.dsc", 0x200),
        ])));
        message_round_trip(Message::SystemLogs(LogList::Files(Vec::new())));
        message_round_trip(Message::SystemLogs(LogList::Failed(0xfffc_ffe9)));
        message_round_trip(Message::SystemLog(LogRead::Data(vec![1, 2, 3])));
        message_round_trip(Message::SystemLog(LogRead::Data(Vec::new())));
        message_round_trip(Message::SystemLog(LogRead::Refused));
        message_round_trip(Message::SystemLog(LogRead::Failed(0xfffc_ffe9)));
    }

    #[test]
    fn system_log_wire_format() {
        assert_eq!(
            Request::ListSystemLogs.to_frame(),
            Frame::new(0x05, Vec::new())
        );
        assert_eq!(
            Request::ReadSystemLog {
                offset: 2,
                length: 0x10,
                name: "1.dsc".into()
            }
            .to_frame(),
            Frame::new(
                0x06,
                vec![0, 0, 0, 2, 0, 0, 0, 0x10, 5, b'1', b'.', b'd', b's', b'c']
            )
        );
        assert_eq!(
            Message::SystemLogs(LogList::Files(vec![log_file("a", 7)])).to_frame(),
            Frame::new(
                0x85,
                vec![
                    0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 7, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd,
                    0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54, 0x32, 0x10, 1, b'a'
                ]
            )
        );
        assert_eq!(
            Message::SystemLogs(LogList::Failed(0xfffc_ffe9)).to_frame(),
            Frame::new(0x85, vec![0xff, 0xfc, 0xff, 0xe9, 0, 0, 0, 0])
        );
        assert_eq!(
            Message::SystemLog(LogRead::Data(vec![9])).to_frame(),
            Frame::new(0x86, vec![0, 0, 0, 0, 9])
        );
        assert_eq!(
            Message::SystemLog(LogRead::Refused).to_frame(),
            Frame::new(0x86, vec![0, 0, 0, 1])
        );
    }

    #[test]
    fn system_log_payloads_that_do_not_fit_are_rejected() {
        for frame in [
            Frame::new(kind::LIST_SYSTEM_LOGS, vec![0]),
            Frame::new(kind::READ_SYSTEM_LOG, vec![0; 8]),
            Frame::new(kind::READ_SYSTEM_LOG, vec![0, 0, 0, 0, 0, 0, 0, 0, 2, b'a']),
            Frame::new(kind::READ_SYSTEM_LOG, vec![0, 0, 0, 0, 0, 0, 0, 0, 0, b'a']),
        ] {
            assert!(
                matches!(Request::from_frame(&frame), Err(Error::BadPayload { .. })),
                "{frame:?}"
            );
        }
        let entry = [
            0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 2, 1, b'a',
        ];
        let header = |status: u32, count: u32| {
            let mut payload = status.to_be_bytes().to_vec();
            payload.extend_from_slice(&count.to_be_bytes());
            payload
        };
        let with_entry = |count: u32, extra: &[u8]| {
            let mut payload = header(0, count);
            payload.extend_from_slice(&entry);
            payload.extend_from_slice(extra);
            payload
        };
        for payload in [
            vec![0; 7],
            with_entry(2, &[]),
            with_entry(1, &[0]),
            header(0, 1),
            [header(0, 1), entry[..20].to_vec()].concat(),
            [header(0, 1), entry[..20].to_vec(), vec![5, b'a']].concat(),
            header(0xfffc_ffe9, 1),
            [header(0xfffc_ffe9, 0), vec![0]].concat(),
        ] {
            let frame = Frame::new(kind::LIST_SYSTEM_LOGS_REPLY, payload);
            assert!(
                matches!(Message::from_frame(&frame), Err(Error::BadPayload { .. })),
                "{frame:?}"
            );
        }
        for payload in [
            vec![0, 0, 0],
            vec![0, 0, 0, 1, 7],
            vec![0xff, 0xfc, 0xff, 0xe9, 7],
        ] {
            let frame = Frame::new(kind::READ_SYSTEM_LOG_REPLY, payload);
            assert!(
                matches!(Message::from_frame(&frame), Err(Error::BadPayload { .. })),
                "{frame:?}"
            );
        }
    }

    #[test]
    fn messages_round_trip() {
        message_round_trip(Message::Hello {
            version: 1,
            name: "agent".into(),
        });
        message_round_trip(Message::ReadMemory(MemoryRead::Data(vec![0, 1, 2, 255])));
        message_round_trip(Message::ReadMemory(MemoryRead::Data(Vec::new())));
        message_round_trip(Message::ReadMemory(MemoryRead::Refused));
        message_round_trip(Message::CrashReport {
            number: 2,
            text: "text\nmore".into(),
        });
        message_round_trip(Message::CrashReport {
            number: 0,
            text: String::new(),
        });
        message_round_trip(Message::Restarting);
        message_round_trip(Message::Crash { number: 7 });
        for code in [
            ErrorCode::UnknownType,
            ErrorCode::BadLength,
            ErrorCode::BadHeader,
            ErrorCode::Other(9),
        ] {
            message_round_trip(Message::Error(code));
        }
    }

    #[test]
    fn request_wire_format() {
        assert_eq!(
            Request::ReadMemory {
                address: 0x80,
                length: 4
            }
            .to_frame()
            .payload,
            [0, 0, 0, 0x80, 0, 0, 0, 4]
        );
        assert_eq!(Request::Hello.to_frame().kind, 0x01);
        assert_eq!(Request::CrashReport.to_frame().kind, 0x03);
        assert_eq!(Request::Restart.to_frame().kind, 0x04);
    }

    #[test]
    fn reply_wire_format() {
        assert_eq!(
            Message::Hello {
                version: 1,
                name: "ab".into()
            }
            .to_frame(),
            Frame::new(0x81, vec![0, 1, 0, 0, b'a', b'b'])
        );
        assert_eq!(
            Message::ReadMemory(MemoryRead::Data(vec![9])).to_frame(),
            Frame::new(0x82, vec![0, 0, 0, 0, 9])
        );
        assert_eq!(
            Message::ReadMemory(MemoryRead::Refused).to_frame(),
            Frame::new(0x82, vec![0, 0, 0, 1])
        );
        assert_eq!(
            Message::Crash { number: 3 }.to_frame(),
            Frame::new(0xC1, vec![0, 0, 0, 3])
        );
        assert_eq!(
            Message::Error(ErrorCode::BadHeader).to_frame(),
            Frame::new(0xFF, vec![0, 0, 0, 3])
        );
    }

    #[test]
    fn requests_with_a_wrong_payload_are_rejected() {
        for frame in [
            Frame::new(kind::HELLO, vec![0]),
            Frame::new(kind::READ_MEMORY, vec![0; 7]),
            Frame::new(kind::READ_MEMORY, vec![0; 9]),
            Frame::new(kind::CRASH_REPORT, vec![0]),
            Frame::new(kind::RESTART, vec![0, 0]),
        ] {
            assert!(
                matches!(Request::from_frame(&frame), Err(Error::BadPayload { .. })),
                "{frame:?}"
            );
        }
    }

    #[test]
    fn unknown_types_are_rejected() {
        let frame = Frame::new(0x55, Vec::new());
        assert!(matches!(
            Request::from_frame(&frame),
            Err(Error::UnknownType(0x55))
        ));
        assert!(matches!(
            Message::from_frame(&frame),
            Err(Error::UnknownType(0x55))
        ));
        let reply_as_request = Frame::new(kind::HELLO_REPLY, Vec::new());
        assert!(matches!(
            Request::from_frame(&reply_as_request),
            Err(Error::UnknownType(0x81))
        ));
    }

    #[test]
    fn replies_with_a_wrong_payload_are_rejected() {
        for frame in [
            Frame::new(kind::HELLO_REPLY, vec![0, 1, 0]),
            Frame::new(kind::READ_MEMORY_REPLY, vec![0, 0, 0]),
            Frame::new(kind::READ_MEMORY_REPLY, vec![0, 0, 0, 1, 7]),
            Frame::new(kind::READ_MEMORY_REPLY, vec![0, 0, 0, 2]),
            Frame::new(kind::CRASH_REPORT_REPLY, vec![0, 0, 1]),
            Frame::new(kind::RESTART_REPLY, vec![1]),
            Frame::new(kind::CRASH, vec![0; 3]),
            Frame::new(kind::CRASH, vec![0; 5]),
            Frame::new(kind::ERROR, Vec::new()),
        ] {
            assert!(
                matches!(Message::from_frame(&frame), Err(Error::BadPayload { .. })),
                "{frame:?}"
            );
        }
    }

    #[test]
    fn crash_text_that_is_not_utf8_is_replaced() {
        let frame = Frame::new(kind::CRASH_REPORT_REPLY, vec![0, 0, 0, 1, b'a', 0xff, b'b']);
        assert_eq!(
            Message::from_frame(&frame).unwrap(),
            Message::CrashReport {
                number: 1,
                text: "a\u{fffd}b".into()
            }
        );
    }

    #[test]
    fn error_codes_keep_unknown_values() {
        assert_eq!(ErrorCode::from_u32(1), ErrorCode::UnknownType);
        assert_eq!(ErrorCode::from_u32(42), ErrorCode::Other(42));
        assert_eq!(ErrorCode::Other(42).to_u32(), 42);
    }
}
