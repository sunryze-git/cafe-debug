//! A finite, strict receiver for one `run` invocation.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::files::{LogFile, Splitter};
use crate::parse::{Parser, note_phrase};
use crate::{Config, Event, Line, Ports, Raw, Sink, Source, Status, Time};

const BEACON: &[u8] = b"WIIU_TCP_SYSLOG_BEACON_V1";
const IO_BUDGET: usize = 64;
const COMMAND_QUEUE: usize = 16;
const MAX_COMMAND: usize = 253;

pub struct Capture {
    ports: Ports,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    failure: Arc<Mutex<Option<String>>>,
    connected: Arc<AtomicBool>,
    commands: SyncSender<Vec<u8>>,
}

impl Capture {
    pub fn ports(&self) -> Ports {
        self.ports
    }
    pub fn failure(&self) -> Option<String> {
        self.failure
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Queues a console command when the TCP log connection is active.
    pub fn send_command(&self, line: &str) -> bool {
        if line.is_empty()
            || line.len() > MAX_COMMAND
            || line.contains(['\r', '\n'])
            || !self.connected.load(Ordering::Acquire)
        {
            return false;
        }

        let mut bytes = Vec::with_capacity(line.len() + 2);
        bytes.extend_from_slice(line.as_bytes());
        bytes.extend_from_slice(b"\r\n");
        matches!(self.commands.try_send(bytes), Ok(()))
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.connected.store(false, Ordering::Release);

        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            *self.failure.lock().unwrap_or_else(|p| p.into_inner()) =
                Some("log capture thread panicked".into());
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn capture(config: Config, sink: Sink) -> io::Result<Capture> {
    let console = resolve_ipv4(&config.console)?;
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, config.ports.syslog))?;
    let program = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, config.ports.program))?;
    listener.set_nonblocking(true)?;
    program.set_nonblocking(true)?;
    let beacon = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    beacon.set_nonblocking(true)?;
    let syslog_file = LogFile::open(&config.paths.syslog)?;
    let program_file = LogFile::open(&config.paths.program)?;

    let ports = Ports {
        syslog: listener.local_addr()?.port(),
        program: program.local_addr()?.port(),
        beacon: config.ports.beacon,
    };

    let stop = Arc::new(AtomicBool::new(false));
    let connected = Arc::new(AtomicBool::new(false));
    let failure = Arc::new(Mutex::new(None));
    let worker_stop = stop.clone();
    let worker_connected = connected.clone();
    let worker_failure = failure.clone();
    let (commands, command_rx) = mpsc::sync_channel(COMMAND_QUEUE - 1);
    let raw = config.raw;
    let thread = thread::Builder::new()
        .name("wiiu-log-capture".into())
        .spawn(move || {
            run(
                listener,
                program,
                beacon,
                console,
                ports.beacon,
                syslog_file,
                program_file,
                raw,
                sink,
                worker_stop,
                worker_failure,
                worker_connected,
                command_rx,
            );
        })?;

    Ok(Capture {
        ports,
        stop,
        thread: Some(thread),
        failure,
        connected,
        commands,
    })
}

fn resolve_ipv4(console: &str) -> io::Result<Ipv4Addr> {
    let host = match console.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') && port.parse::<u16>().is_ok() => host,
        _ => console,
    };

    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return Ok(ip);
    }

    (host, 0)
        .to_socket_addrs()?
        .find_map(|a| match a.ip() {
            IpAddr::V4(ip) => Some(ip),
            _ => None,
        })
        .ok_or_else(|| {
            io::Error::new(
                ErrorKind::AddrNotAvailable,
                "console did not resolve to IPv4",
            )
        })
}

#[allow(clippy::too_many_arguments)]
fn run(
    listener: TcpListener,
    udp: UdpSocket,
    beacon: UdpSocket,
    console: Ipv4Addr,
    beacon_port: u16,
    mut sysfile: LogFile,
    mut progfile: LogFile,
    raw: Option<crate::RawSink>,
    sink: Sink,
    stop: Arc<AtomicBool>,
    failure: Arc<Mutex<Option<String>>>,
    connected: Arc<AtomicBool>,
    commands: Receiver<Vec<u8>>,
) {
    let mut sys_split = Splitter::syslog();
    let mut prog_split = Splitter::program();
    let mut sys_parser = Parser::new();
    let mut prog_parser = Parser::new();
    let mut stream: Option<TcpStream> = None;
    let mut pending_command = None;
    let mut command_offset = 0;
    let mut buffer = vec![0u8; 65536];
    let mut next_beacon = Instant::now();
    let mut next_heartbeat = Instant::now() + Duration::from_secs(1);
    sink(Event::Status(Status::Receiving { connected: false }));

    while !stop.load(Ordering::Acquire) {
        let now = Instant::now();

        if stream.is_none() && now >= next_beacon {
            if let Err(e) = beacon.send_to(BEACON, SocketAddr::from((console, beacon_port))) {
                fail(&failure, e);
                break;
            }
            next_beacon = now + Duration::from_millis(500);
        }

        if stream.is_none() {
            match listener.accept() {
                Ok((s, peer)) if peer.ip() == IpAddr::V4(console) => {
                    if let Err(e) = s.set_nonblocking(true) {
                        fail(&failure, e);
                        break;
                    }

                    discard_commands(&mut pending_command, &commands);
                    stream = Some(s);
                    connected.store(true, Ordering::Release);
                    emit_note(
                        "connected from",
                        console,
                        &mut sysfile,
                        &raw,
                        &sink,
                        &failure,
                    );
                    sink(Event::Status(Status::Receiving { connected: true }));
                    next_heartbeat = now + Duration::from_secs(1);
                }
                Ok((_s, _)) => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => {
                    fail(&failure, e);
                    break;
                }
            }
        }

        if let Some(s) = stream.as_mut() {
            if pending_command.is_none() {
                pending_command = commands.try_recv().ok();
            }

            if let Some(command) = pending_command.as_ref() {
                match s.write(&command[command_offset..]) {
                    Ok(0) => {
                        fail(
                            &failure,
                            io::Error::new(ErrorKind::WriteZero, "command write returned zero"),
                        );
                        stream = None;
                        pending_command = None;
                        command_offset = 0;
                        connected.store(false, Ordering::Release);
                        discard_commands(&mut pending_command, &commands);
                        sink(Event::Status(Status::Receiving { connected: false }));
                    }
                    Ok(written) => {
                        command_offset += written;
                        if command_offset == command.len() {
                            pending_command = None;
                            command_offset = 0;
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) => {
                        fail(&failure, e);
                        stream = None;
                        pending_command = None;
                        command_offset = 0;
                        connected.store(false, Ordering::Release);
                        discard_commands(&mut pending_command, &commands);
                        sink(Event::Status(Status::Receiving { connected: false }));
                    }
                }
            }
        }

        for _ in 0..IO_BUDGET {
            if stop.load(Ordering::Acquire) {
                break;
            }

            match udp.recv_from(&mut buffer) {
                Ok((n, peer)) if peer.ip() == IpAddr::V4(console) => {
                    let text = String::from_utf8_lossy(&buffer[..n]);
                    if let Err(e) = process(
                        Source::Program,
                        &text,
                        &mut prog_split,
                        &mut progfile,
                        &mut prog_parser,
                        &raw,
                        &sink,
                    ) {
                        fail(&failure, e);
                        connected.store(false, Ordering::Release);
                        return;
                    }
                }
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => {
                    fail(&failure, e);
                    connected.store(false, Ordering::Release);
                    return;
                }
            }
        }

        if let Some(s) = stream.as_mut() {
            if Instant::now() >= next_heartbeat && pending_command.is_none() {
                match s.write(&[0]) {
                    Ok(1) => {}
                    Ok(_) => {}
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) => {
                        fail(&failure, e);
                        stream = None;
                        connected.store(false, Ordering::Release);
                        discard_commands(&mut pending_command, &commands);
                        sink(Event::Status(Status::Receiving { connected: false }));
                    }
                }

                next_heartbeat = Instant::now() + Duration::from_secs(1);
            }

            if let Some(s) = stream.as_mut() {
                for _ in 0..IO_BUDGET {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }

                    match s.read(&mut buffer) {
                        Ok(0) => {
                            flush(
                                Source::Syslog,
                                &mut sys_split,
                                &mut sysfile,
                                &mut sys_parser,
                                &raw,
                                &sink,
                                &failure,
                            );
                            stream = None;
                            connected.store(false, Ordering::Release);
                            discard_commands(&mut pending_command, &commands);
                            sink(Event::Status(Status::Receiving { connected: false }));
                            break;
                        }
                        Ok(n) => {
                            let bytes: Vec<_> =
                                buffer[..n].iter().copied().filter(|b| *b != 0).collect();
                            let text = String::from_utf8_lossy(&bytes);
                            if let Err(e) = process(
                                Source::Syslog,
                                &text,
                                &mut sys_split,
                                &mut sysfile,
                                &mut sys_parser,
                                &raw,
                                &sink,
                            ) {
                                fail(&failure, e);
                                connected.store(false, Ordering::Release);
                                return;
                            }
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                        Err(e) if e.kind() == ErrorKind::Interrupted => {
                            if stop.load(Ordering::Acquire) {
                                break;
                            }
                        }
                        Err(e) => {
                            fail(&failure, e);
                            flush(
                                Source::Syslog,
                                &mut sys_split,
                                &mut sysfile,
                                &mut sys_parser,
                                &raw,
                                &sink,
                                &failure,
                            );
                            stream = None;
                            connected.store(false, Ordering::Release);
                            discard_commands(&mut pending_command, &commands);
                            sink(Event::Status(Status::Receiving { connected: false }));
                            break;
                        }
                    }
                }
            }
        }

        thread::sleep(Duration::from_millis(10));
    }

    connected.store(false, Ordering::Release);
    pending_command = None;
    discard_commands(&mut pending_command, &commands);

    flush(
        Source::Syslog,
        &mut sys_split,
        &mut sysfile,
        &mut sys_parser,
        &raw,
        &sink,
        &failure,
    );
    flush(
        Source::Program,
        &mut prog_split,
        &mut progfile,
        &mut prog_parser,
        &raw,
        &sink,
        &failure,
    );
}

fn discard_commands(pending: &mut Option<Vec<u8>>, commands: &Receiver<Vec<u8>>) {
    *pending = None;
    while commands.try_recv().is_ok() {}
}

fn process(
    source: Source,
    text: &str,
    splitter: &mut Splitter,
    file: &mut LogFile,
    parser: &mut Parser,
    raw: &Option<crate::RawSink>,
    sink: &Sink,
) -> io::Result<()> {
    let now = Time::now();
    let mut lines = Vec::new();
    for text in splitter.push(text) {
        file.try_write_line(now, &text)?;
        if let Some(raw) = raw {
            raw(Raw::Line {
                source,
                text: &text,
            });
        }
        lines.extend(parser.parse(source, now, &text));
    }
    if !lines.is_empty() {
        sink(Event::Lines(lines));
    }
    Ok(())
}

fn flush(
    source: Source,
    splitter: &mut Splitter,
    file: &mut LogFile,
    parser: &mut Parser,
    raw: &Option<crate::RawSink>,
    sink: &Sink,
    failure: &Arc<Mutex<Option<String>>>,
) {
    if let Some(text) = splitter.finish() {
        if let Err(e) = file.try_write_line(Time::now(), &text) {
            fail(failure, e);
            return;
        }
        if let Some(raw) = raw {
            raw(Raw::Line {
                source,
                text: &text,
            });
        }
        let lines: Vec<Line> = parser.parse(source, Time::now(), &text);
        if !lines.is_empty() {
            sink(Event::Lines(lines));
        }
    }
}
fn emit_note(
    prefix: &str,
    ip: Ipv4Addr,
    file: &mut LogFile,
    raw: &Option<crate::RawSink>,
    sink: &Sink,
    failure: &Arc<Mutex<Option<String>>>,
) {
    let text = format!("{prefix} {ip}");
    if let Err(e) = file.try_write_note(Time::now(), &text) {
        fail(failure, e);
        return;
    }
    if let Some(raw) = raw {
        raw(Raw::Note(&text));
    }
    sink(Event::Lines(vec![crate::Line::note(
        Time::now(),
        &note_phrase(&text),
    )]));
}
fn fail(slot: &Mutex<Option<String>>, error: io::Error) {
    let mut value = slot.lock().unwrap_or_else(|p| p.into_inner());
    if value.is_none() {
        *value = Some(error.to_string());
    }
}
