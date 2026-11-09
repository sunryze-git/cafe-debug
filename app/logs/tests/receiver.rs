//! The receiver against a console played by the test, on the loopback interface and free ports

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::os::unix::fs::FileTypeExt;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver as Inbox, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use logs::{Config, Event, Origin, Paths, Ports, Receiver, Status};

const WAIT: Duration = Duration::from_secs(5);

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!("logs-receiver-{name}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Started {
    receiver: Receiver,
    events: Inbox<Event>,
    paths: Paths,
}

fn start(dir: &TempDir, ports: Ports) -> Started {
    let (sender, events) = channel();
    let sender = Mutex::new(sender);
    let paths = Paths::in_directory(dir.0.clone());
    let receiver = logs::start(
        Config {
            console: "127.0.0.1".to_string(),
            paths: paths.clone(),
            ports,
        },
        Arc::new(move |event| {
            let _ = sender.lock().unwrap().send(event);
        }),
    );
    Started {
        receiver,
        events,
        paths,
    }
}

fn free_udp_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn wait_for_event(events: &Inbox<Event>, matches: impl Fn(&Event) -> bool) -> Event {
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(left) {
            Ok(event) if matches(&event) => return event,
            Ok(_) => {}
            Err(_) => panic!("the event did not come"),
        }
    }
}

fn wait_for_text(events: &Inbox<Event>, text: &str) {
    wait_for_event(events, |event| match event {
        Event::Lines(lines) => lines.iter().any(|line| line.text.contains(text)),
        Event::Status(_) => false,
    });
}

fn read_until(stream: &mut TcpStream, wanted: &[u8]) -> Vec<u8> {
    stream.set_read_timeout(Some(WAIT)).unwrap();
    let mut received = Vec::new();
    let mut byte = [0];
    while !received.ends_with(wanted) {
        stream
            .read_exact(&mut byte)
            .expect("the console reads what was sent");
        received.push(byte[0]);
    }
    received
}

#[test]
fn the_console_is_served_as_the_python_receiver_served_it() {
    let dir = TempDir::new("serve");
    let beacons = UdpSocket::bind("127.0.0.1:0").unwrap();
    beacons.set_read_timeout(Some(WAIT)).unwrap();
    let started = start(
        &dir,
        Ports {
            syslog: 0,
            program: 0,
            beacon: beacons.local_addr().unwrap().port(),
        },
    );
    let ports = started.receiver.ports();
    assert!(started.receiver.is_receiving());
    assert!(
        fs::metadata(&started.paths.commands)
            .unwrap()
            .file_type()
            .is_fifo()
    );

    let mut buffer = [0; 64];
    let (length, _) = beacons.recv_from(&mut buffer).unwrap();
    assert_eq!(&buffer[..length], b"WIIU_TCP_SYSLOG_BEACON_V1");

    let mut console = TcpStream::connect(("127.0.0.1", ports.syslog)).unwrap();
    wait_for_event(&started.events, |event| {
        *event == Event::Status(Status::Receiving { connected: true })
    });
    console
        .write_all(b"00;00;57;992: ProcUI: hello\r00:00:58:350: MCP: \0there\n")
        .unwrap();
    wait_for_text(&started.events, "there");
    assert_eq!(read_until(&mut console, &[0]).last(), Some(&0));

    UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .send_to(b"first\nsecond\n", ("127.0.0.1", ports.program))
        .unwrap();
    wait_for_text(&started.events, "second");

    assert!(started.receiver.send_command("cos threads"));
    read_until(&mut console, b"cos threads\r\n");

    drop(console);
    wait_for_event(&started.events, |event| {
        *event == Event::Status(Status::Receiving { connected: false })
    });

    let syslog = fs::read_to_string(&started.paths.syslog).unwrap();
    let rows: Vec<(&str, &str)> = syslog
        .lines()
        .map(|row| row.split_at(row.find(' ').unwrap()))
        .collect();
    assert!(
        rows.iter()
            .all(|(time, _)| time.len() == 8 && time.as_bytes()[2] == b':')
    );
    let texts: Vec<&str> = rows.iter().map(|(_, text)| text.trim_start()).collect();
    assert_eq!(
        texts,
        [
            "==== connected from 127.0.0.1 ====",
            "00;00;57;992: ProcUI: hello",
            "00:00:58:350: MCP: there",
            "==== command sent: cos threads ====",
            "==== disconnected ===="
        ]
    );
    let program = fs::read_to_string(&started.paths.program).unwrap();
    let program_texts: Vec<&str> = program.lines().map(|row| &row[9..]).collect();
    assert_eq!(program_texts, ["first", "second"]);
}

#[test]
fn a_command_without_a_console_is_dropped_and_noted() {
    let dir = TempDir::new("dropped");
    let started = start(
        &dir,
        Ports {
            syslog: 0,
            program: 0,
            beacon: free_udp_port(),
        },
    );
    assert!(!started.receiver.send_command("ls"));
    wait_for_text(&started.events, "command dropped, not connected: ls");
}

#[test]
fn a_line_written_to_the_fifo_reaches_the_console() {
    let dir = TempDir::new("fifo");
    let started = start(
        &dir,
        Ports {
            syslog: 0,
            program: 0,
            beacon: free_udp_port(),
        },
    );
    let mut console = TcpStream::connect(("127.0.0.1", started.receiver.ports().syslog)).unwrap();
    wait_for_event(&started.events, |event| {
        *event == Event::Status(Status::Receiving { connected: true })
    });
    let mut fifo = fs::OpenOptions::new()
        .write(true)
        .open(&started.paths.commands)
        .unwrap();
    fifo.write_all(b"  mem info  \n").unwrap();
    read_until(&mut console, b"mem info\r\n");
}

#[test]
fn commands_are_cut_to_the_length_the_shell_takes() {
    let dir = TempDir::new("long");
    let started = start(
        &dir,
        Ports {
            syslog: 0,
            program: 0,
            beacon: free_udp_port(),
        },
    );
    let mut console = TcpStream::connect(("127.0.0.1", started.receiver.ports().syslog)).unwrap();
    wait_for_event(&started.events, |event| {
        *event == Event::Status(Status::Receiving { connected: true })
    });
    assert!(started.receiver.send_command(&"a".repeat(400)));
    let received = read_until(&mut console, b"\r\n");
    let command: Vec<u8> = received.into_iter().filter(|&byte| byte != 0).collect();
    assert_eq!(command.len(), 253 + 2);
}

#[test]
fn history_comes_first() {
    let dir = TempDir::new("history");
    let paths = Paths::in_directory(dir.0.clone());
    fs::write(&paths.syslog, "10:00:00 00;00;01;000: ProcUI: old line\n").unwrap();
    let started = start(
        &dir,
        Ports {
            syslog: 0,
            program: 0,
            beacon: free_udp_port(),
        },
    );
    let Event::Lines(lines) = started.events.recv_timeout(WAIT).unwrap() else {
        panic!("the history is the first event");
    };
    assert_eq!(lines[0].message(), "old line");
    assert_eq!(lines[0].origin, Origin::PowerPc);
}

#[test]
fn ports_in_use_make_the_receiver_follow_the_files_and_leave_the_fifo_alone() {
    let dir = TempDir::new("follow");
    let taken = TcpListener::bind("0.0.0.0:0").unwrap();
    let started = start(
        &dir,
        Ports {
            syslog: taken.local_addr().unwrap().port(),
            program: 0,
            beacon: free_udp_port(),
        },
    );
    assert!(!started.receiver.is_receiving());
    assert!(!started.paths.commands.exists());
    assert!(!started.receiver.send_command("ls"));
    let event = wait_for_event(&started.events, |event| matches!(event, Event::Status(_)));
    assert_eq!(
        event,
        Event::Status(Status::Tailing {
            reason: "logs come from the running receiver".to_string()
        })
    );
    wait_for_text(&started.events, "logs come from the running receiver");

    fs::write(
        &started.paths.syslog,
        "11:00:00 00:00:05:000: MCP: written by another receiver\n",
    )
    .unwrap();
    wait_for_text(&started.events, "written by another receiver");
}
