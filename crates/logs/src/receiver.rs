//! Receives the console's logs and writes the two log files, as `console_logs.py` did.
//!
//! The console connects to the syslog port while it gets a beacon, ends each message with `\r` and expects a
//! NUL byte every second. The program's log arrives over UDP. On Unix, lines written to the command FIFO go to the
//! console's shell. When another receiver already holds the ports, the files it writes are followed instead.

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use crate::files::{LogFile, Splitter};
use crate::line::Line;
use crate::parse::{Parser, Source, note_phrase};
use crate::paths::{Paths, Ports};
use crate::tail::{Tail, merge_by_time};
use crate::time::Time;

const BEACON: &[u8] = b"WIIU_TCP_SYSLOG_BEACON_V1";
const BEACON_INTERVAL: Duration = Duration::from_millis(500);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(1);
const TAIL_INTERVAL: Duration = Duration::from_millis(100);
const RETRY_INTERVAL: Duration = Duration::from_secs(1);
/// A console that restarted never closes its old connection; this long without acknowledgements ends it
#[cfg(target_os = "linux")]
const USER_TIMEOUT_MILLIS: u32 = 30_000;
/// The longest line the console's shell takes
const MAX_COMMAND: usize = 253;
/// Lines of each file shown when the receiver starts
pub const HISTORY_LINES: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// This receiver holds the ports
    Receiving { connected: bool },
    /// The log files another receiver writes are followed
    Tailing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Lines(Vec<Line>),
    Status(Status),
}

/// Where events go; called from the receiver's threads
pub type Sink = Arc<dyn Fn(Event) + Send + Sync>;

/// What the receiver got, before it is parsed
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Raw<'a> {
    /// One line as the log files hold it
    Line { source: Source, text: &'a str },
    /// A note of the receiver, as `connected from 192.168.1.20`
    Note(&'a str),
}

/// Called from the receiver's threads for everything it receives, in the order it writes the log files
pub type RawSink = Arc<dyn Fn(Raw<'_>) + Send + Sync>;

#[derive(Clone)]
pub struct Config {
    /// Host of the console, or `host:port`
    pub console: String,
    pub paths: Paths,
    pub ports: Ports,
    pub raw: Option<RawSink>,
}

pub struct Receiver {
    shared: Option<Arc<Shared>>,
    ports: Ports,
}

struct Stream {
    source: Source,
    splitter: Splitter,
    file: LogFile,
    parser: Parser,
    raw: Option<RawSink>,
}

impl Stream {
    fn new(source: Source, splitter: Splitter, file: LogFile, raw: Option<RawSink>) -> Stream {
        Stream {
            source,
            splitter,
            file,
            parser: Parser::new(),
            raw,
        }
    }

    fn write(&mut self, text: &str) -> Vec<Line> {
        let now = Time::now();
        let mut parsed = Vec::new();

        for line in self.splitter.push(text) {
            self.file.write_line(now, &line);
            if let Some(raw) = &self.raw {
                raw(Raw::Line {
                    source: self.source,
                    text: &line,
                });
            }
            parsed.extend(self.parser.parse(self.source, now, &line));
        }

        parsed
    }

    fn note(&mut self, text: &str) -> Line {
        let now = Time::now();
        self.file.write_note(now, text);
        if let Some(raw) = &self.raw {
            raw(Raw::Note(text));
        }
        Line::note(now, &note_phrase(text))
    }
}

struct Connection {
    id: u64,
    stream: TcpStream,
}

struct Shared {
    console: Mutex<Option<IpAddr>>,
    connection: Mutex<Option<Connection>>,
    next_connection: AtomicU64,
    syslog: Mutex<Stream>,
    program: Mutex<Stream>,
    sink: Sink,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The address of `host` or `host:port`
fn resolve(console: &str) -> Option<IpAddr> {
    let host = match console.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') && port.parse::<u16>().is_ok() => host,
        _ => console,
    };

    host.parse::<IpAddr>().ok().or_else(|| {
        (host, 0)
            .to_socket_addrs()
            .ok()?
            .next()
            .map(|address: SocketAddr| address.ip())
    })
}

/// Linux only: elsewhere a dead connection is noticed by the missing heartbeat replies alone
#[cfg(target_os = "linux")]
fn set_user_timeout(stream: &TcpStream) {
    use std::ffi::{c_uint, c_void};
    use std::os::fd::AsRawFd;

    let timeout: c_uint = USER_TIMEOUT_MILLIS;
    // SAFETY: the descriptor is open for the call and the option value is a `c_uint` of the length given
    unsafe {
        libc::setsockopt(
            stream.as_raw_fd(),
            libc::IPPROTO_TCP,
            libc::TCP_USER_TIMEOUT,
            (&raw const timeout).cast::<c_void>(),
            size_of::<c_uint>() as libc::socklen_t,
        );
    }
}

#[cfg(not(target_os = "linux"))]
fn set_user_timeout(_stream: &TcpStream) {}

/// The command FIFO exists only on Unix; on Windows lines reach the shell through `Receiver` alone
#[cfg(unix)]
fn make_fifo(path: &Path) {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return;
    };
    // SAFETY: `path` is a NUL-terminated string that lives through the call. An existing file is left as it is.
    unsafe {
        libc::mkfifo(path.as_ptr(), 0o666);
    }
}

impl Shared {
    fn emit(&self, event: Event) {
        (self.sink)(event);
    }

    fn emit_lines(&self, lines: Vec<Line>) {
        if !lines.is_empty() {
            self.emit(Event::Lines(lines));
        }
    }

    fn write_syslog(&self, text: &str) {
        let lines = lock(&self.syslog).write(text);
        self.emit_lines(lines);
    }

    fn syslog_note(&self, text: &str) {
        let note = lock(&self.syslog).note(text);
        self.emit_lines(vec![note]);
    }

    fn status(&self, connected: bool) {
        self.emit(Event::Status(Status::Receiving { connected }));
    }

    /// Sends to the connected console; a failure ends the connection
    fn send(&self, data: &[u8]) -> bool {
        let failed = {
            let mut connection = lock(&self.connection);
            let Some(open) = connection.as_mut() else {
                return false;
            };
            match open.stream.write_all(data) {
                Ok(()) => return true,
                Err(_) => connection.take(),
            }
        };

        if let Some(failed) = failed {
            let _ = failed.stream.shutdown(Shutdown::Both);
        }

        false
    }

    fn send_command(&self, line: &str) -> bool {
        let bytes = line.as_bytes();
        let mut data = bytes[..bytes.len().min(MAX_COMMAND)].to_vec();
        data.extend_from_slice(b"\r\n");
        let sent = self.send(&data);

        let outcome = if sent {
            "sent"
        } else {
            "dropped, not connected"
        };

        self.syslog_note(&format!("command {outcome}: {line}"));
        sent
    }

    fn console(&self) -> Option<IpAddr> {
        *lock(&self.console)
    }

    fn beacon(&self, beacon_port: u16) {
        let Ok(socket) = UdpSocket::bind(("0.0.0.0", 0)) else {
            return;
        };

        loop {
            if lock(&self.connection).is_none()
                && let Some(console) = self.console()
            {
                let _ = socket.send_to(BEACON, (console, beacon_port));
            }
            thread::sleep(BEACON_INTERVAL);
        }
    }

    fn heartbeat(&self) {
        loop {
            thread::sleep(HEARTBEAT_INTERVAL);
            self.send(&[0]);
        }
    }

    fn program_log(&self, socket: UdpSocket) {
        let mut buffer = vec![0; 65536];
        loop {
            match socket.recv_from(&mut buffer) {
                Ok((length, _)) => {
                    let text = String::from_utf8_lossy(&buffer[..length]);
                    let lines = lock(&self.program).write(&text);
                    self.emit_lines(lines);
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => return,
            }
        }
    }

    #[cfg(unix)]
    fn commands(&self, fifo: &Path) {
        use std::io::{BufRead, BufReader};

        loop {
            match std::fs::File::open(fifo) {
                Ok(file) => {
                    for line in BufReader::new(file).lines() {
                        let Ok(line) = line else { break };
                        let line = line.trim();
                        if !line.is_empty() {
                            self.send_command(line);
                        }
                    }
                }
                Err(_) => thread::sleep(RETRY_INTERVAL),
            }
        }
    }

    fn serve(&self, listener: TcpListener) {
        for incoming in listener.incoming() {
            let Ok(stream) = incoming else {
                thread::sleep(RETRY_INTERVAL);
                continue;
            };
            let peer = stream.peer_addr().map(|address| address.ip()).ok();
            if peer.is_none() || peer != self.console() {
                continue;
            }
            self.read_connection(stream, peer);
        }
    }

    fn read_connection(&self, stream: TcpStream, peer: Option<IpAddr>) {
        set_user_timeout(&stream);

        let Ok(writer) = stream.try_clone() else {
            return;
        };

        let id = self.next_connection.fetch_add(1, Ordering::Relaxed);
        *lock(&self.connection) = Some(Connection { id, stream: writer });

        if let Some(peer) = peer {
            self.syslog_note(&format!("connected from {peer}"));
        }

        self.status(true);
        self.read_syslog(stream);
        {
            let mut connection = lock(&self.connection);
            if connection.as_ref().is_some_and(|open| open.id == id) {
                *connection = None;
            }
        }

        self.syslog_note("disconnected");
        self.status(false);
    }

    fn read_syslog(&self, mut stream: TcpStream) {
        let mut buffer = vec![0; 65536];
        loop {
            match stream.read(&mut buffer) {
                Ok(0) => return,
                Ok(length) => {
                    let data: Vec<u8> = buffer[..length]
                        .iter()
                        .copied()
                        .filter(|&byte| byte != 0)
                        .collect();
                    self.write_syslog(&String::from_utf8_lossy(&data));
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => {
                    self.syslog_note(&format!("connection error: {error}"));
                    return;
                }
            }
        }
    }
}

struct Bound {
    syslog: TcpListener,
    program: UdpSocket,
}

fn bind(ports: &Ports) -> std::io::Result<Bound> {
    Ok(Bound {
        syslog: TcpListener::bind(("0.0.0.0", ports.syslog))?,
        program: UdpSocket::bind(("0.0.0.0", ports.program))?,
    })
}

fn open_stream(
    source: Source,
    splitter: Splitter,
    path: &Path,
    raw: Option<RawSink>,
) -> std::io::Result<Stream> {
    Ok(Stream::new(source, splitter, LogFile::open(path)?, raw))
}

/// Starts receiving, or following the files when the ports are taken. The last lines of the files are sent
/// first.
pub fn start(config: Config, sink: Sink) -> Receiver {
    let (syslog_tail, syslog_history) =
        Tail::start(Source::Syslog, config.paths.syslog.clone(), HISTORY_LINES);
    let (program_tail, program_history) =
        Tail::start(Source::Program, config.paths.program.clone(), HISTORY_LINES);
    let history = merge_by_time(vec![syslog_history, program_history]);

    if !history.is_empty() {
        sink(Event::Lines(history));
    }

    match receive(&config, &sink) {
        Ok(receiver) => receiver,
        Err(error) => {
            if error.kind() != ErrorKind::AddrInUse {
                eprintln!(
                    "The log receiver could not start and the log files are followed instead ({error})"
                );
            }
            follow(vec![syslog_tail, program_tail], sink);
            Receiver {
                shared: None,
                ports: config.ports,
            }
        }
    }
}

/// Why the ports could not be taken or the files not be written
fn receive(config: &Config, sink: &Sink) -> std::io::Result<Receiver> {
    let bound = bind(&config.ports)?;
    let syslog = open_stream(
        Source::Syslog,
        Splitter::syslog(),
        &config.paths.syslog,
        config.raw.clone(),
    )?;
    let program = open_stream(
        Source::Program,
        Splitter::program(),
        &config.paths.program,
        config.raw.clone(),
    )?;
    #[cfg(unix)]
    make_fifo(&config.paths.commands);

    let ports = Ports {
        syslog: bound
            .syslog
            .local_addr()
            .map_or(config.ports.syslog, |a| a.port()),
        program: bound
            .program
            .local_addr()
            .map_or(config.ports.program, |a| a.port()),
        beacon: config.ports.beacon,
    };

    let shared = Arc::new(Shared {
        console: Mutex::new(resolve(&config.console)),
        connection: Mutex::new(None),
        next_connection: AtomicU64::new(0),
        syslog: Mutex::new(syslog),
        program: Mutex::new(program),
        sink: sink.clone(),
    });

    shared.status(false);

    let spawn = |work: Box<dyn FnOnce(Arc<Shared>) + Send>| {
        let shared = shared.clone();
        thread::spawn(move || work(shared));
    };

    spawn(Box::new(move |shared| shared.beacon(ports.beacon)));
    spawn(Box::new(|shared| shared.heartbeat()));
    spawn(Box::new(move |shared| shared.program_log(bound.program)));
    #[cfg(unix)]
    {
        let fifo = config.paths.commands.clone();
        spawn(Box::new(move |shared| shared.commands(&fifo)));
    }
    spawn(Box::new(move |shared| shared.serve(bound.syslog)));
    Ok(Receiver {
        shared: Some(shared),
        ports,
    })
}

fn follow(mut tails: Vec<Tail>, sink: Sink) {
    sink(Event::Status(Status::Tailing));
    thread::spawn(move || {
        loop {
            let lines = merge_by_time(tails.iter_mut().map(Tail::poll).collect());
            if !lines.is_empty() {
                sink(Event::Lines(lines));
            }
            thread::sleep(TAIL_INTERVAL);
        }
    });
}

impl Receiver {
    /// False while the files of another receiver are followed
    pub fn is_receiving(&self) -> bool {
        self.shared.is_some()
    }

    /// The ports this receiver listens on
    pub fn ports(&self) -> Ports {
        self.ports
    }

    /// Switches to another console, as `host` or `host:port`
    pub fn set_console(&self, console: &str) {
        let Some(shared) = self.shared.clone() else {
            return;
        };
        let console = console.to_string();
        thread::spawn(move || *lock(&shared.console) = resolve(&console));
    }

    /// Sends a line to the console's shell. False when no console is connected.
    pub fn send_command(&self, line: &str) -> bool {
        self.shared
            .as_ref()
            .is_some_and(|shared| shared.send_command(line.trim()))
    }
}
