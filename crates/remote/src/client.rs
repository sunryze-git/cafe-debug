use std::fmt;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use protocol::{Frame, MAX_PAYLOAD};

use crate::image::Image;
use crate::input::{Step, check};

const PORT: u16 = 7972;
const VERSION: u32 = 1;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const REPLY_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the plugin waits for the program's next frame
const CAPTURE_WAIT: Duration = Duration::from_secs(3);
/// Above any mode of the TV
const MAX_SIDE: u32 = 4096;

const HELLO: u8 = 0x20;
const CAPTURE: u8 = 0x21;
const CAPTURE_ROWS: u8 = 0x22;
const INPUT: u8 = 0x23;
const PROGRAM: u8 = 0x24;
const TITLES: u8 = 0x25;
const START_TITLE: u8 = 0x26;
const START_FILE: u8 = 0x27;
const REPLY: u8 = 0x80;
const ERROR: u8 = 0xff;
const ERROR_UNKNOWN_TYPE: u32 = 1;
const TITLES_PER_REPLY: u32 = 16;
/// Far above what fits on a console
const MAX_TITLES: u32 = 4096;
/// The plugin reads each title's name from storage
const TITLES_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Tv,
    GamePad,
}

impl Screen {
    pub fn from_name(name: &str) -> Option<Screen> {
        match name {
            "tv" => Some(Screen::Tv),
            "gamepad" => Some(Screen::GamePad),
            _ => None,
        }
    }
}

/// The running program, counted since it started
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgramInfo {
    pub title_id: u64,
    pub gamepad_reads: u32,
    pub tv_frames: u32,
    pub gamepad_frames: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub running_ms: u32,
    /// False while the HOME Menu or a system message covers it
    pub in_front: bool,
    /// Empty for homebrew and when the console has no name for it
    pub name: String,
    /// Where homebrew is on the SD card, such as `wiiu/apps/a.wuhb`; empty for installed titles
    pub sd_path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleKind {
    Game,
    Demo,
    System,
    /// Runs in Wii mode, so it cannot be started from here
    Wii,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title {
    pub id: u64,
    pub kind: TitleKind,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputResult {
    /// The GamePad samples the program read that had this input
    pub samples: u32,
}

#[derive(Debug)]
pub enum Error {
    Connect {
        address: String,
        error: std::io::Error,
    },
    Protocol(protocol::Error),
    /// The plugin speaks another version
    Version(u32),
    Reply(&'static str),
    NoFrame {
        waited: Duration,
        frames: u32,
    },
    NoMemory,
    Steps(String),
    Refused,
    NotRead {
        samples: u32,
    },
    NoCalibration,
    /// The plugin predates the request
    Unsupported,
    TitlesUnreadable,
    NotInstalled(u64),
    WiiTitle(u64),
    Covered,
    /// The connection is open, but no answer came
    Silent,
    /// The plugin closed the connection, as it does when the program ends
    Closed,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Connect { address, error } => write!(
                f,
                "cannot connect to {address}: {error}. This needs the remote-control Aroma plugin, turned on in the plugin menu, and a running program. If a program was just started or closed, wait a few seconds and try again"
            ),
            Error::Protocol(error) => write!(f, "remote control: {error}"),
            Error::Version(version) => write!(
                f,
                "the remote-control plugin speaks version {version}, not {VERSION}: install the one of this release"
            ),
            Error::Reply(what) => write!(f, "the remote-control plugin sent a wrong reply: {what}"),
            Error::NoFrame { waited, frames } => write!(
                f,
                "the program drew nothing on that screen for {} s ({frames} frames since it started). It may be paused behind the HOME Menu, still loading, or draw in a way the plugin does not see",
                waited.as_secs()
            ),
            Error::NoMemory => write!(f, "the console has no memory free for the screenshot"),
            Error::Steps(message) => write!(f, "{message}"),
            Error::Refused => write!(f, "the remote-control plugin refused the request"),
            Error::NotRead { samples } => write!(
                f,
                "the program stopped reading the GamePad, so the input was ended after {samples} samples. It may be loading, covered by a system screen, or never read the GamePad: console_status tells"
            ),
            Error::Silent => write!(
                f,
                "the remote-control plugin did not answer. It serves one client at a time, so another one may be using it, or the running program hangs or just ended. Wait a few seconds and try again"
            ),
            Error::Unsupported => write!(
                f,
                "the console's remote-control plugin is too old for this: install the one of this release"
            ),
            Error::TitlesUnreadable => write!(f, "the console could not list its titles"),
            Error::NotInstalled(id) => {
                write!(f, "no title {id:016x} that can be started is installed")
            }
            Error::WiiTitle(id) => write!(
                f,
                "{id:016x} runs in Wii mode, where the console cannot be reached, so it was not started"
            ),
            Error::Covered => write!(
                f,
                "the HOME Menu or a system message, such as an error, covers the running program, which cannot start anything then. A program that is closing is also covered for some seconds. Otherwise only a person at the console, or a restart, can close what covers it"
            ),
            Error::Closed => write!(
                f,
                "the program ended during the request. An earlier start of another program or the input itself may have caused it. Wait a few seconds, then take a screenshot"
            ),
            Error::NoCalibration => {
                write!(
                    f,
                    "the console gave no touch calibration, so nothing was pressed"
                )
            }
        }
    }
}

impl std::error::Error for Error {}

impl From<protocol::Error> for Error {
    fn from(error: protocol::Error) -> Self {
        Error::Protocol(error)
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error::Protocol(error.into())
    }
}

/// The plugin's address on a console given as the agent's: a host, with or without the agent's port
pub fn address(console: &str) -> String {
    if let Ok(address) = console.parse::<SocketAddr>() {
        return SocketAddr::new(address.ip(), PORT).to_string();
    }

    if let Ok(address) = console.parse::<IpAddr>() {
        return SocketAddr::new(address, PORT).to_string();
    }

    let host = match console.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => host,
        _ => console,
    };
    format!("{host}:{PORT}")
}

/// A connection to the plugin. Dropping it ends any input at once.
pub struct Remote {
    stream: TcpStream,
}

impl Remote {
    /// Connects to `address`, as [`address`] returns it, and checks the plugin's version
    pub fn connect(address: &str) -> Result<Remote, Error> {
        Remote::connect_within(address, CONNECT_TIMEOUT)
    }

    /// `patience` is for the connection and again for the first answer
    pub fn connect_within(address: &str, patience: Duration) -> Result<Remote, Error> {
        let failed = |error| Error::Connect {
            address: address.to_owned(),
            error,
        };
        let mut last_error = std::io::Error::from(std::io::ErrorKind::NotFound);
        for socket_address in address.to_socket_addrs().map_err(failed)? {
            match TcpStream::connect_timeout(&socket_address, patience) {
                Ok(stream) => {
                    stream.set_nodelay(true)?;
                    stream.set_write_timeout(Some(REPLY_TIMEOUT))?;
                    let mut remote = Remote { stream };
                    remote.hello(patience)?;
                    return Ok(remote);
                }
                Err(error) => last_error = error,
            }
        }
        Err(failed(last_error))
    }

    pub fn info(&mut self) -> Result<ProgramInfo, Error> {
        self.hello(REPLY_TIMEOUT)
    }

    fn hello(&mut self, timeout: Duration) -> Result<ProgramInfo, Error> {
        let reply = self.request(HELLO, Vec::new(), timeout)?;
        let version = word(&reply, 0)?;
        if version != VERSION {
            return Err(Error::Version(version));
        }

        Ok(ProgramInfo {
            title_id: u64::from(word(&reply, 1)?) << 32 | u64::from(word(&reply, 2)?),
            gamepad_reads: word(&reply, 3)?,
            tv_frames: word(&reply, 4)?,
            gamepad_frames: word(&reply, 5)?,
        })
    }

    /// The next frame the program draws on `screen`
    pub fn screenshot(&mut self, screen: Screen) -> Result<Image, Error> {
        self.screenshot_within(screen, CAPTURE_WAIT)
    }

    /// The same, but gives up when the program draws no frame for `wait`, which is at most 10 seconds
    pub fn screenshot_within(&mut self, screen: Screen, wait: Duration) -> Result<Image, Error> {
        let request = words(&[screen as u32, wait.as_millis() as u32]);
        let reply = self.request(CAPTURE, request, wait + REPLY_TIMEOUT)?;
        match word(&reply, 0)? {
            0 => {}
            1 => {
                let info = self.info()?;
                let frames = match screen {
                    Screen::Tv => info.tv_frames,
                    Screen::GamePad => info.gamepad_frames,
                };
                return Err(Error::NoFrame {
                    waited: wait,
                    frames,
                });
            }
            2 => return Err(Error::NoMemory),
            _ => return Err(Error::Refused),
        }

        let (width, height) = (word(&reply, 1)?, word(&reply, 2)?);
        let linear = word(&reply, 3)? != 0;
        if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
            return Err(Error::Reply("impossible image size"));
        }

        let row = width as usize * 3;
        let rows_per_request = (MAX_PAYLOAD - 4) / (width * 3);
        let mut rgb = Vec::with_capacity(row * height as usize);
        let mut first = 0;
        while first < height {
            let count = rows_per_request.min(height - first);
            let reply = self.request(CAPTURE_ROWS, words(&[first, count]), REPLY_TIMEOUT)?;
            if word(&reply, 0)? != 0 {
                return Err(Error::Refused);
            }
            if reply.len() != 4 + row * count as usize {
                return Err(Error::Reply("wrong number of pixels"));
            }
            rgb.extend_from_slice(&reply[4..]);
            first += count;
        }

        let mut image = Image { width, height, rgb };
        if linear {
            image.encode_srgb();
        }
        Ok(image)
    }

    /// Runs the steps one after the other and returns once the program has read the last
    pub fn input(&mut self, steps: &[Step]) -> Result<InputResult, Error> {
        check(steps).map_err(Error::Steps)?;
        let total: u32 = steps.iter().map(|step| step.duration_ms).sum();
        let request = steps.iter().flat_map(Step::encode).collect();
        // A slow program stretches short steps to one read each
        let timeout = Duration::from_millis(u64::from(total) * 2) + REPLY_TIMEOUT;
        let reply = self.request(INPUT, request, timeout)?;
        let samples = word(&reply, 1)?;
        match word(&reply, 0)? {
            0 => Ok(InputResult { samples }),
            2 => Err(Error::NotRead { samples }),
            3 => Err(Error::NoCalibration),
            _ => Err(Error::Refused),
        }
    }

    pub fn program(&mut self) -> Result<Program, Error> {
        let reply = self.request(PROGRAM, Vec::new(), REPLY_TIMEOUT)?;
        let running_ms = word(&reply, 0)?;
        let in_front = word(&reply, 1)? != 0;
        let mut rest = &reply[8..];
        Ok(Program {
            running_ms,
            in_front,
            name: one_line(&text(&mut rest)?),
            sd_path: text(&mut rest)?,
        })
    }

    /// Everything installed that a user could start, in the console's order
    pub fn titles(&mut self) -> Result<Vec<Title>, Error> {
        let mut titles = Vec::new();
        loop {
            let request = words(&[titles.len() as u32, TITLES_PER_REPLY]);
            let reply = self.request(TITLES, request, TITLES_TIMEOUT)?;
            match word(&reply, 0)? {
                0 => {}
                2 => return Err(Error::TitlesUnreadable),
                _ => return Err(Error::Refused),
            }

            let (total, count) = (word(&reply, 1)?, word(&reply, 2)?);
            if total > MAX_TITLES || count > TITLES_PER_REPLY {
                return Err(Error::Reply("too many titles"));
            }
            if count == 0 && (titles.len() as u32) < total {
                return Err(Error::Reply("titles are missing"));
            }
            let mut rest = &reply[12..];
            for _ in 0..count {
                let id = u64::from(word(rest, 0)?) << 32 | u64::from(word(rest, 1)?);
                let kind = match word(rest, 2)? {
                    0 => TitleKind::Game,
                    1 => TitleKind::Demo,
                    2 => TitleKind::System,
                    3 => TitleKind::Wii,
                    _ => return Err(Error::Reply("unknown kind of title")),
                };
                rest = &rest[12..];
                let name = one_line(&text(&mut rest)?);
                titles.push(Title { id, kind, name });
            }
            if titles.len() >= total as usize {
                return Ok(titles);
            }
        }
    }

    /// Asks for `id`, or the Wii U Menu for `None`. The running program is still ending on return.
    pub fn start_title(&mut self, id: Option<u64>) -> Result<(), Error> {
        let id = id.unwrap_or(0);
        let request = words(&[(id >> 32) as u32, id as u32]);
        match word(&self.request(START_TITLE, request, REPLY_TIMEOUT)?, 0)? {
            0 => Ok(()),
            1 => Err(Error::NotInstalled(id)),
            2 => Err(Error::WiiTitle(id)),
            3 => Err(Error::TitlesUnreadable),
            5 => Err(Error::Covered),
            _ => Err(Error::Refused),
        }
    }

    /// Asks for a program on the SD card, by its path from the card's root. The plugin does not check
    /// that the file exists.
    pub fn start_file(&mut self, sd_path: &str) -> Result<(), Error> {
        let reply = self.request(START_FILE, sd_path.as_bytes().to_vec(), REPLY_TIMEOUT)?;
        match word(&reply, 0)? {
            0 => Ok(()),
            5 => Err(Error::Covered),
            _ => Err(Error::Refused),
        }
    }

    /// Another handle to the connection. Shutting it down ends a request that is waiting.
    pub fn stream(&self) -> std::io::Result<TcpStream> {
        self.stream.try_clone()
    }

    fn request(&mut self, kind: u8, payload: Vec<u8>, timeout: Duration) -> Result<Vec<u8>, Error> {
        self.stream.set_read_timeout(Some(timeout))?;
        Frame::new(kind, payload).write_to(&mut self.stream)?;
        let reply = Frame::read_from(&mut self.stream).map_err(|error| match error {
            protocol::Error::Io(error)
                if matches!(
                    error.kind(),
                    ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset
                ) =>
            {
                Error::Closed
            }
            protocol::Error::Io(error)
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                Error::Silent
            }
            error => error.into(),
        })?;
        if reply.kind == kind | REPLY {
            Ok(reply.payload)
        } else if reply.kind == ERROR {
            Err(match word(&reply.payload, 0)? {
                ERROR_UNKNOWN_TYPE => Error::Unsupported,
                _ => Error::Refused,
            })
        } else {
            Err(protocol::Error::UnexpectedMessage(reply.kind).into())
        }
    }
}

fn words(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect()
}

fn word(payload: &[u8], index: usize) -> Result<u32, Error> {
    payload
        .get(index * 4..index * 4 + 4)
        .map(|bytes| u32::from_be_bytes(bytes.try_into().expect("four bytes")))
        .ok_or(Error::Reply("too short"))
}

/// Takes a length byte and that many bytes of text off the front
fn text(rest: &mut &[u8]) -> Result<String, Error> {
    let (&length, tail) = rest.split_first().ok_or(Error::Reply("too short"))?;
    let (bytes, tail) = tail
        .split_at_checked(length.into())
        .ok_or(Error::Reply("too short"))?;
    *rest = tail;
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

/// Names of titles have line breaks
fn one_line(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};

    use super::*;

    /// A plugin that answers hello, then each request with the next of `replies`; returns the requests
    fn plugin(version: u32, replies: Vec<Vec<u8>>) -> (String, JoinHandle<Vec<Frame>>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let thread = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut replies = replies.into_iter();
            let mut requests = Vec::new();
            while let Ok(request) = Frame::read_from(&mut stream) {
                let payload = match request.kind {
                    HELLO => words(&[version, 0x50000, 0x1234, 1, 20, 30]),
                    _ => replies.next().unwrap(),
                };
                Frame::new(request.kind | REPLY, payload)
                    .write_to(&mut stream)
                    .unwrap();
                requests.push(request);
            }
            requests
        });
        (address, thread)
    }

    #[test]
    fn the_plugins_port_replaces_the_agents() {
        assert_eq!(address("192.0.2.1"), "192.0.2.1:7972");
        assert_eq!(address("192.0.2.1:7970"), "192.0.2.1:7972");
        assert_eq!(address("wiiu"), "wiiu:7972");
        assert_eq!(address("wiiu.lan:7970"), "wiiu.lan:7972");
        assert_eq!(address("2001:db8::1"), "[2001:db8::1]:7972");
        assert_eq!(address("[2001:db8::1]:7970"), "[2001:db8::1]:7972");
    }

    #[test]
    fn a_screenshot_is_put_together_from_its_rows() {
        // 11 rows of 1920 pixels fit one reply
        let rows = |count: usize, value: u8| {
            let mut reply = words(&[0]);
            reply.resize(4 + count * 1920 * 3, value);
            reply
        };
        let (address, thread) = plugin(
            VERSION,
            vec![words(&[0, 1920, 13, 1]), rows(11, 55), rows(2, 255)],
        );
        let mut remote = Remote::connect(&address).unwrap();
        let image = remote.screenshot(Screen::GamePad).unwrap();
        drop(remote);

        assert_eq!((image.width, image.height), (1920, 13));
        assert_eq!(image.rgb.len(), 1920 * 13 * 3);
        // Linear light became sRGB
        assert_eq!((image.rgb[0], *image.rgb.last().unwrap()), (128, 255));

        let requests = thread.join().unwrap();
        assert_eq!(requests[1].payload, words(&[1, 3000]));
        assert_eq!(requests[2].payload, words(&[0, 11]));
        assert_eq!(requests[3].payload, words(&[11, 2]));
    }

    #[test]
    fn a_screen_without_frames_says_so() {
        let (address, _thread) = plugin(VERSION, vec![words(&[1, 0, 0, 0])]);
        let error = Remote::connect(&address)
            .unwrap()
            .screenshot(Screen::Tv)
            .unwrap_err();
        assert!(
            matches!(error, Error::NoFrame { frames: 20, .. }),
            "{error}"
        );
    }

    #[test]
    fn wrong_replies_are_errors() {
        for replies in [
            vec![words(&[0, 0, 10, 0])],
            vec![words(&[0, 5000, 10, 0])],
            vec![words(&[0, 10])],
            vec![words(&[0, 2, 1, 0]), words(&[0, 0])],
        ] {
            let (address, _thread) = plugin(VERSION, replies);
            let result = Remote::connect(&address).unwrap().screenshot(Screen::Tv);
            assert!(matches!(result, Err(Error::Reply(_))));
        }
    }

    #[test]
    fn another_version_is_refused_on_connecting() {
        let (address, _thread) = plugin(VERSION + 1, Vec::new());
        assert!(matches!(
            Remote::connect(&address),
            Err(Error::Version(version)) if version == VERSION + 1
        ));
    }

    #[test]
    fn a_program_that_ends_during_input_is_named() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap().to_string();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            Frame::read_from(&mut stream).unwrap();
            Frame::new(HELLO | REPLY, words(&[VERSION, 0, 0, 0, 0, 0]))
                .write_to(&mut stream)
                .unwrap();
            Frame::read_from(&mut stream).unwrap();
        });
        let step = Step {
            duration_ms: 100,
            ..Step::default()
        };
        let result = Remote::connect(&address).unwrap().input(&[step]);
        assert!(matches!(result, Err(Error::Closed)));
    }

    fn title(id: u32, kind: u32, name: &str) -> Vec<u8> {
        let mut entry = words(&[0x50000, id, kind]);
        entry.push(name.len() as u8);
        entry.extend_from_slice(name.as_bytes());
        entry
    }

    #[test]
    fn titles_are_read_page_by_page() {
        let page = |entries: &[Vec<u8>]| {
            let mut reply = words(&[0, 3, entries.len() as u32]);
            reply.extend(entries.concat());
            reply
        };
        let (address, thread) = plugin(
            VERSION,
            vec![
                page(&[title(1, 0, "One\nTwo"), title(2, 3, "")]),
                page(&[title(3, 2, "Pok\u{e9}")]),
                words(&[2, 0, 0]),
                [words(&[0, 1, 1]), title(1, 0, "Cut")[..14].to_vec()].concat(),
            ],
        );
        let mut remote = Remote::connect(&address).unwrap();
        let titles = remote.titles().unwrap();
        assert_eq!(titles.len(), 3);
        assert_eq!(
            (titles[0].id, titles[0].name.as_str()),
            (0x5_0000_0000_0001, "One Two")
        );
        assert_eq!(
            (titles[1].kind, titles[2].kind),
            (TitleKind::Wii, TitleKind::System)
        );
        assert_eq!(titles[2].name, "Pok\u{e9}");
        assert!(matches!(remote.titles(), Err(Error::TitlesUnreadable)));
        assert!(matches!(remote.titles(), Err(Error::Reply(_))));
        drop(remote);
        assert_eq!(thread.join().unwrap()[2].payload, words(&[2, 16]));
    }

    #[test]
    fn a_list_of_titles_that_does_not_add_up_is_an_error() {
        let many = (0..17).map(|id| title(id, 0, "A")).collect::<Vec<_>>();
        for reply in [
            words(&[0, 3, 0]),
            words(&[0, MAX_TITLES + 1, 0]),
            [words(&[0, 17, 17]), many.concat()].concat(),
        ] {
            let (address, _thread) = plugin(VERSION, vec![reply]);
            let result = Remote::connect(&address).unwrap().titles();
            assert!(matches!(result, Err(Error::Reply(_))));
        }
        let (address, _thread) = plugin(VERSION, vec![words(&[0, 0, 0])]);
        assert!(
            Remote::connect(&address)
                .unwrap()
                .titles()
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_program_is_named_or_has_a_path() {
        let mut reply = words(&[1500, 1]);
        reply.push(0);
        reply.push(5);
        reply.extend(b"a  .b");
        let (address, _thread) = plugin(VERSION, vec![reply]);
        let program = Remote::connect(&address).unwrap().program().unwrap();
        assert_eq!((program.running_ms, program.in_front), (1500, true));
        assert_eq!(
            (program.name.as_str(), program.sd_path.as_str()),
            ("", "a  .b")
        );
    }

    #[test]
    fn starting_says_why_it_was_refused() {
        let replies = [0, 1, 2, 3, 5, 5].map(|status| words(&[status])).to_vec();
        let (address, thread) = plugin(VERSION, replies);
        let mut remote = Remote::connect(&address).unwrap();
        let id = 0x5_0000_1234_5678;
        remote.start_title(None).unwrap();
        assert!(matches!(remote.start_title(Some(id)), Err(Error::NotInstalled(got)) if got == id));
        assert!(matches!(
            remote.start_title(Some(id)),
            Err(Error::WiiTitle(_))
        ));
        assert!(matches!(
            remote.start_title(Some(id)),
            Err(Error::TitlesUnreadable)
        ));
        assert!(matches!(remote.start_title(None), Err(Error::Covered)));
        assert!(matches!(remote.start_file("a"), Err(Error::Covered)));
        drop(remote);
        let requests = thread.join().unwrap();
        assert_eq!(requests[1].payload, words(&[0, 0]));
        assert_eq!(requests[2].payload, words(&[0x50000, 0x1234_5678]));
    }

    #[test]
    fn an_old_plugin_is_named() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap().to_string();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            for (kind, reply) in [
                (HELLO | REPLY, words(&[VERSION, 0, 0, 0, 0, 0])),
                (ERROR, words(&[ERROR_UNKNOWN_TYPE])),
            ] {
                Frame::read_from(&mut stream).unwrap();
                Frame::new(kind, reply).write_to(&mut stream).unwrap();
            }
        });
        let result = Remote::connect(&address).unwrap().titles();
        assert!(matches!(result, Err(Error::Unsupported)));
    }

    #[test]
    fn input_reports_what_the_program_read() {
        let step = Step {
            duration_ms: 100,
            buttons: 0x8000,
            ..Step::default()
        };
        let (address, thread) = plugin(VERSION, vec![words(&[0, 6]), words(&[2, 3])]);
        let mut remote = Remote::connect(&address).unwrap();
        assert_eq!(remote.input(&[step, step]).unwrap().samples, 6);
        assert!(matches!(
            remote.input(&[step]),
            Err(Error::NotRead { samples: 3 })
        ));
        assert!(matches!(remote.input(&[]), Err(Error::Steps(_))));
        drop(remote);

        let requests = thread.join().unwrap();
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[1].payload.len(), 48);
        assert_eq!(requests[1].payload[..24], step.encode());
    }
}
