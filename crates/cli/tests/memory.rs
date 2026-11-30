//! `write` and `threads` against a mock agent on a loopback port
use std::io::ErrorKind;
use std::net::TcpListener;
use std::process::{Command, Output};
use std::thread::{self, JoinHandle};

use protocol::{Frame, MemoryRead, Message, Request, ThreadScan, WriteResult};

struct Mock {
    address: String,
    thread: JoinHandle<Vec<Request>>,
}

/// Answers each request with `reply` until the client hangs up; returns what it was asked
fn serve(mut reply: impl FnMut(&Request) -> Message + Send + 'static) -> Mock {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap().to_string();

    let thread = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut requests = Vec::new();
        while let Ok(frame) = Frame::read_from(&mut stream) {
            let request = Request::from_frame(&frame).unwrap();
            reply(&request).to_frame().write_to(&mut stream).unwrap();
            requests.push(request);
        }
        requests
    });

    Mock { address, thread }
}

fn wiiu_debug(console: &str, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cafe-debug"))
        .args(["--console", console])
        .args(arguments)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn write_without_yes_never_connects() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let console = listener.local_addr().unwrap().to_string();
    let output = wiiu_debug(&console, &["write", "0x50098d28", "d1e0d1e0"]);
    assert!(!output.status.success());
    let stderr = text(&output.stderr);
    assert!(stderr.contains("--yes"), "{stderr}");
    assert!(stderr.contains("d1e0d1e0"), "{stderr}");
    assert_eq!(output.stdout, b"");
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

#[test]
fn write_with_yes_prints_the_read_back() {
    let mock = serve(|request| match request {
        Request::WriteMemory { bytes, .. } => {
            Message::WriteMemory(WriteResult::Written(bytes.clone()))
        }
        other => panic!("unexpected {other:?}"),
    });

    let output = wiiu_debug(&mock.address, &["write", "0x50098d28", "d1e0d1e0", "--yes"]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(
        text(&output.stdout),
        "50098d28  d1 e0 d1 e0                                       |....|\n"
    );
    assert_eq!(
        mock.thread.join().unwrap(),
        [Request::WriteMemory {
            address: 0x5009_8d28,
            bytes: vec![0xd1, 0xe0, 0xd1, 0xe0]
        }]
    );
}

#[test]
fn a_read_back_that_differs_fails_and_shows_both() {
    let mock = serve(|_| Message::WriteMemory(WriteResult::Written(vec![0xd1, 0xe0, 0, 0])));
    let output = wiiu_debug(&mock.address, &["write", "0x50098d28", "d1e0d1e0", "--yes"]);
    assert!(!output.status.success());
    assert!(text(&output.stdout).contains("d1 e0 00 00"));
    let stderr = text(&output.stderr);
    assert!(stderr.contains("d1 e0 d1 e0"), "{stderr}");
    assert!(stderr.contains("differs"), "{stderr}");
    mock.thread.join().unwrap();
}

#[test]
fn a_refused_write_fails() {
    let mock = serve(|_| Message::WriteMemory(WriteResult::Refused));
    let output = wiiu_debug(&mock.address, &["write", "0x02000000", "d1e0d1e0", "--yes"]);
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("refused"));
    assert_eq!(output.stdout, b"");
    mock.thread.join().unwrap();
}

fn os_thread(state: u8, priority: u32, name: u32) -> Vec<u8> {
    let mut bytes = vec![0u8; 0x6a0];
    bytes[..8].copy_from_slice(b"OSContxt");
    bytes[0x98..0x9c].copy_from_slice(&0x0200_0020u32.to_be_bytes());
    bytes[0x320..0x324].copy_from_slice(b"tHrD");
    bytes[0x324] = state;
    bytes[0x32c..0x330].copy_from_slice(&priority.to_be_bytes());
    bytes[0x39c..0x3a0].copy_from_slice(&0x0200_1000u32.to_be_bytes());
    bytes[0x5c0..0x5c4].copy_from_slice(&name.to_be_bytes());
    bytes
}

#[test]
fn threads_lists_real_threads_and_skips_false_positives() {
    let mock = serve(|request| match request {
        Request::FindThreads { end, .. } => Message::FindThreads(ThreadScan::Found {
            next: *end,
            threads: vec![0x5000_1000, 0x5000_3000, 0x5000_5000, 0x500f_fc00],
        }),
        Request::ReadMemory {
            address: 0x5000_1000,
            length: 0x6a0,
        } => Message::ReadMemory(MemoryRead::Data(os_thread(2, 16, 0x1009_8d28))),
        // A tag in the middle of data: unknown state
        Request::ReadMemory {
            address: 0x5000_3000,
            length: 0x6a0,
        } => Message::ReadMemory(MemoryRead::Data(os_thread(7, 16, 0))),
        // A priority outside 0..=127
        Request::ReadMemory {
            address: 0x5000_5000,
            length: 0x6a0,
        } => Message::ReadMemory(MemoryRead::Data(os_thread(1, 0xffff_ffff, 0))),
        // Too close to a range end for a whole OSThread
        Request::ReadMemory {
            address: 0x500f_fc00,
            length: 0x6a0,
        } => Message::ReadMemory(MemoryRead::Refused),
        Request::ReadMemory {
            address: 0x5009_8d28,
            length: 64,
        } => {
            let mut name = b"Main\0".to_vec();
            name.resize(64, 0);
            Message::ReadMemory(MemoryRead::Data(name))
        }
        other => panic!("unexpected {other:?}"),
    });

    let output = wiiu_debug(
        &mock.address,
        &[
            "threads",
            "--start",
            "0x50000000",
            "--end",
            "0x50100000",
            "--context",
        ],
    );

    assert!(output.status.success(), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "{stdout}");
    assert!(lines[0].starts_with("50001000  running"), "{stdout}");
    assert!(lines[0].contains("prio 16"), "{stdout}");
    assert!(lines[0].contains("entry 0x02001000"), "{stdout}");
    assert!(lines[0].contains("\"Main\""), "{stdout}");
    assert!(lines[0].contains("srr0 0x02000020"), "{stdout}");
    assert!(!lines[0].contains("no OSContxt tag"), "{stdout}");
    let requests = mock.thread.join().unwrap();
    assert_eq!(
        requests[0],
        Request::FindThreads {
            start: 0x5000_0000,
            end: 0x5010_0000,
            max: 256
        }
    );
}
