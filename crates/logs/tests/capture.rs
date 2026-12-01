use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use logs::{Config, Paths, Ports, capture};

fn config(dir: &std::path::Path) -> Config {
    Config {
        console: "127.0.0.1".into(),
        paths: Paths::in_directory(dir.to_path_buf()),
        ports: Ports {
            syslog: 0,
            program: 0,
            beacon: 9,
        },
        raw: None,
    }
}
fn temp() -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!(
        "wiiu-capture-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));

    std::fs::create_dir_all(&p).unwrap();
    p
}
fn wait_for(path: &std::path::Path, contains: &str) {
    let until = Instant::now() + Duration::from_secs(2);

    while Instant::now() < until {
        if std::fs::read_to_string(path).is_ok_and(|s| s.contains(contains)) {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }

    panic!("{} did not contain {contains:?}", path.display());
}

#[test]
fn conflict_aborts_and_releasing_capture_releases_both_ports() {
    let dir = temp();
    // Winsock can allow a wildcard bind alongside a loopback bind on the same port.
    let held = UdpSocket::bind(("0.0.0.0", 0)).unwrap();
    let mut cfg = config(&dir);
    cfg.ports.program = held.local_addr().unwrap().port();
    assert!(capture(cfg, Arc::new(|_| {})).is_err());
    drop(held);
    let mut cap = capture(config(&dir), Arc::new(|_| {})).unwrap();
    let ports = cap.ports();
    let start = Instant::now();
    cap.stop();
    assert!(start.elapsed() < Duration::from_millis(300));
    assert!(TcpListener::bind(("0.0.0.0", ports.syslog)).is_ok());
    assert!(UdpSocket::bind(("0.0.0.0", ports.program)).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn foreign_udp_is_filtered_and_selected_source_is_logged() {
    let dir = temp();
    let paths = Paths::in_directory(dir.clone());
    let mut cap = capture(config(&dir), Arc::new(|_| {})).unwrap();
    let foreign = UdpSocket::bind("127.0.0.2:0").unwrap();
    foreign
        .send_to(
            b"00;00;01;000: FOREIGN\n",
            ("127.0.0.1", cap.ports().program),
        )
        .unwrap();
    let selected = UdpSocket::bind("127.0.0.1:0").unwrap();
    selected
        .send_to(
            b"00;00;02;000: ACCEPTED\n",
            ("127.0.0.1", cap.ports().program),
        )
        .unwrap();
    wait_for(&paths.program, "ACCEPTED");
    assert!(
        !std::fs::read_to_string(&paths.program)
            .unwrap()
            .contains("FOREIGN")
    );

    cap.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn fragmented_tcp_syslog_is_reassembled() {
    let dir = temp();
    let paths = Paths::in_directory(dir.clone());
    let mut cap = capture(config(&dir), Arc::new(|_| {})).unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", cap.ports().syslog)).unwrap();
    stream.set_nodelay(true).unwrap();
    use std::io::Write;
    stream.write_all(b"00;00;03;000: HEL").unwrap();
    stream.write_all(b"LO\r").unwrap();
    wait_for(&paths.syslog, "HELLO");
    cap.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn stopping_during_udp_flood_is_prompt_and_releases_sockets() {
    let dir = temp();
    let mut cap = capture(config(&dir), Arc::new(|_| {})).unwrap();
    let ports = cap.ports();
    let running = Arc::new(AtomicBool::new(true));
    let sender_running = running.clone();

    let sender = thread::spawn(move || {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket
            .set_write_timeout(Some(Duration::from_millis(10)))
            .unwrap();
        while sender_running.load(Ordering::Acquire) {
            let _ = socket.send_to(b"flood\n", ("127.0.0.1", ports.program));
        }
    });

    thread::sleep(Duration::from_millis(50));
    running.store(false, Ordering::Release);
    let start = Instant::now();
    cap.stop();
    sender.join().unwrap();
    assert!(start.elapsed() < Duration::from_millis(300));
    assert!(TcpListener::bind(("0.0.0.0", ports.syslog)).is_ok());
    assert!(UdpSocket::bind(("0.0.0.0", ports.program)).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn tcp_eof_flushes_partial_line_before_next_connection() {
    let dir = temp();
    let paths = Paths::in_directory(dir.clone());
    let mut cap = capture(config(&dir), Arc::new(|_| {})).unwrap();
    let mut first = TcpStream::connect(("127.0.0.1", cap.ports().syslog)).unwrap();
    use std::io::Write;
    first.write_all(b"00;00;04;000: FIRST_PARTIAL").unwrap();
    drop(first);
    wait_for(&paths.syslog, "FIRST_PARTIAL");
    let mut second = TcpStream::connect(("127.0.0.1", cap.ports().syslog)).unwrap();
    second.write_all(b"00;00;05;000: SECOND\r").unwrap();
    wait_for(&paths.syslog, "SECOND");
    let contents = std::fs::read_to_string(&paths.syslog).unwrap();
    assert!(contents.contains("FIRST_PARTIAL\n"));
    assert!(contents.contains("SECOND\n"));
    assert!(!contents.contains("FIRST_PARTIAL00"));
    cap.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn console_commands_are_bounded_and_follow_the_tcp_connection() {
    use std::io::Read;

    let dir = temp();
    let (event_tx, event_rx) = std::sync::mpsc::channel();

    let sink = Arc::new(move |event| {
        let _ = event_tx.send(event);
    });

    let mut cap = capture(config(&dir), sink).unwrap();
    assert!(!cap.send_command("help"));

    let mut peer = TcpStream::connect(("127.0.0.1", cap.ports().syslog)).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let connected_until = Instant::now() + Duration::from_secs(2);
    let mut saw_connected = false;

    while Instant::now() < connected_until {
        if matches!(
            event_rx.recv_timeout(Duration::from_millis(50)),
            Ok(logs::Event::Status(logs::Status::Receiving {
                connected: true
            }))
        ) {
            saw_connected = true;
            break;
        }
    }

    assert!(saw_connected, "capture did not report its TCP connection");
    assert!(!cap.send_command(""));
    assert!(!cap.send_command("help\nquit"));
    assert!(!cap.send_command(&"x".repeat(254)));
    assert!(cap.send_command("help"));

    let mut command = [0; 6];
    peer.read_exact(&mut command).unwrap();
    assert_eq!(&command, b"help\r\n");
    let utf8_command = format!("{}é", "x".repeat(251));
    assert_eq!(utf8_command.len(), 253);
    assert!(cap.send_command(&utf8_command));
    let mut sent_utf8 = vec![0; utf8_command.len() + 2];
    peer.read_exact(&mut sent_utf8).unwrap();
    assert_eq!(&sent_utf8[..utf8_command.len()], utf8_command.as_bytes());
    assert_eq!(&sent_utf8[utf8_command.len()..], b"\r\n");
    drop(peer);

    let disconnected_until = Instant::now() + Duration::from_secs(2);
    let mut saw_disconnected = false;

    while Instant::now() < disconnected_until {
        if matches!(
            event_rx.recv_timeout(Duration::from_millis(50)),
            Ok(logs::Event::Status(logs::Status::Receiving {
                connected: false
            }))
        ) {
            saw_disconnected = true;
            break;
        }
    }

    assert!(
        saw_disconnected,
        "capture did not report its TCP disconnect"
    );
    assert!(!cap.send_command("help"));
    cap.stop();
    let _ = std::fs::remove_dir_all(dir);
}
