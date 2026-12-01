// These tests use shell-script uploaders, process groups and /proc
#![cfg(unix)]

use std::fs;
use std::net::{TcpListener, UdpSocket};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};
use std::sync::Mutex;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use protocol::{Frame, Message, Request};
use serde_json::Value;

static TEST_LOCK: Mutex<()> = Mutex::new(());

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("cafe-debug-run-{}-{unique}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy)]
enum AgentBehavior {
    Quiet,
    CrashAfter(Duration),
}

struct MockAgent {
    address: String,
    thread: JoinHandle<()>,
}

impl MockAgent {
    fn start(behavior: AgentBehavior) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap().to_string();

        let thread = thread::spawn(move || {
            listener.set_nonblocking(false).unwrap();
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();

            let mut crashed = false;
            let mut behavior = Some(behavior);

            while let Ok(frame) = Frame::read_from(&mut stream) {
                let request = Request::from_frame(&frame).unwrap();
                let is_crash_report = matches!(&request, Request::CrashReport);
                let response = match request {
                    Request::Hello => Message::Hello {
                        version: 1,
                        name: "mock-agent".into(),
                    },
                    Request::CrashReport => Message::CrashReport {
                        number: u32::from(crashed),
                        text: if crashed {
                            "mock crash report\n".into()
                        } else {
                            String::new()
                        },
                    },
                    _ => panic!("unexpected request: {request:?}"),
                };
                response.to_frame().write_to(&mut stream).unwrap();

                if is_crash_report
                    && !crashed
                    && let Some(AgentBehavior::CrashAfter(delay)) = behavior.take()
                {
                    thread::sleep(delay);
                    crashed = true;
                    Message::Crash { number: 1 }
                        .to_frame()
                        .write_to(&mut stream)
                        .unwrap();
                }
            }
        });

        Self { address, thread }
    }

    fn join(self) {
        self.thread.join().unwrap();
    }
}

fn make_program(root: &Path) -> PathBuf {
    let program = root.join("fixture.wuhb");
    fs::write(&program, b"fixture, not a real executable").unwrap();
    program
}

fn make_uploader(root: &Path, body: &str) -> (PathBuf, PathBuf) {
    let script = root.join("wiiload-fixture");
    let stamp = root.join("uploader.started");
    let contents = format!("#!/usr/bin/env bash\nprintf '%s' \"$$\" > \"$RUN_STAMP\"\n{body}\n");
    fs::write(&script, contents).unwrap();
    let mut permissions = fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&script, permissions).unwrap();
    (script, stamp)
}

fn available_udp_port() -> u16 {
    UdpSocket::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn send_program_log(stamp: PathBuf, port: u16, message: &'static str) -> JoinHandle<()> {
    send_program_log_after(stamp, port, message, Duration::from_millis(100))
}

fn send_program_log_after(
    stamp: PathBuf,
    port: u16,
    message: &'static str,
    delay: Duration,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !stamp.exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        thread::sleep(delay);
        let socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        socket
            .send_to(message.as_bytes(), ("127.0.0.1", port))
            .unwrap();
    })
}

#[test]
fn marker_during_upload_waits_for_upload_then_settle() {
    let _lock = TEST_LOCK.lock().unwrap();
    let temp = TempDir::new();
    let program = make_program(temp.path());
    let output_dir = temp.path().join("output");
    let (uploader, stamp) = make_uploader(temp.path(), "sleep 0.5\nexit 0");
    let port = available_udp_port();
    let agent = MockAgent::start(AgentBehavior::Quiet);
    let sender = send_program_log_after(
        stamp.clone(),
        port,
        "EARLY MARKER\n",
        Duration::from_millis(200),
    );

    let start = Instant::now();

    let output = finish(run_cli(
        &agent.address,
        &program,
        &output_dir,
        &uploader,
        &stamp,
        port,
        "EARLY MARKER",
        "3",
        "0.2",
    ));

    let elapsed = start.elapsed();
    sender.join().unwrap();
    agent.join();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(elapsed >= Duration::from_millis(650), "elapsed {elapsed:?}");
    let result = read_result(&output_dir);
    assert_eq!(result["outcome"], "matched");
    assert_eq!(result["upload_completed"], true);
    assert_eq!(result["matched_line"], "EARLY MARKER");
}

#[test]
fn crash_report_artifact_failure_still_saves_result_and_other_artifact() {
    let _lock = TEST_LOCK.lock().unwrap();
    let temp = TempDir::new();
    let program = make_program(temp.path());
    let output_dir = temp.path().join("output");
    let (uploader, stamp) = make_uploader(temp.path(), "exit 0");
    let crash_artifact = output_dir.join("crash.txt");
    let artifact_for_setup = crash_artifact.clone();
    let stamp_for_setup = stamp.clone();

    let setup = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !stamp_for_setup.exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        fs::create_dir(&artifact_for_setup).unwrap();
    });

    let port = available_udp_port();
    let agent = MockAgent::start(AgentBehavior::CrashAfter(Duration::from_millis(700)));
    let sender = send_program_log(stamp.clone(), port, "CRASH CASE\n");

    let output = finish(run_cli(
        &agent.address,
        &program,
        &output_dir,
        &uploader,
        &stamp,
        port,
        "CRASH CASE",
        "3",
        "2",
    ));

    sender.join().unwrap();
    setup.join().unwrap();
    agent.join();

    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let result = read_result(&output_dir);
    assert_eq!(result["outcome"], "crashed");
    assert_eq!(result["crash_number"], 1);
    assert!(result["error"].as_str().unwrap().contains("crash.txt"));
    assert!(crash_artifact.is_dir());
    assert!(output_dir.join("crash-report.txt").is_file());
    assert!(
        result["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|name| name == "crash-report.txt")
    );
}

#[allow(clippy::too_many_arguments)]
fn run_cli(
    console: &str,
    program: &Path,
    output_dir: &Path,
    uploader: &Path,
    stamp: &Path,
    program_port: u16,
    until: &str,
    timeout_seconds: &str,
    settle_seconds: &str,
) -> Child {
    let program_port = program_port.to_string();
    let mut command = Command::new(env!("CARGO_BIN_EXE_cafe-debug"));
    command
        .args([
            "--console",
            console,
            "run",
            program.to_str().unwrap(),
            "--until",
            until,
            "--out",
            output_dir.to_str().unwrap(),
            "--timeout",
            timeout_seconds,
            "--settle",
            settle_seconds,
            "--wiiload",
            uploader.to_str().unwrap(),
            "--syslog-port",
            "0",
            "--program-port",
            &program_port,
            "--beacon-port",
            "9",
        ])
        .env("RUN_STAMP", stamp)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    command.spawn().unwrap()
}

fn finish(child: Child) -> Output {
    child.wait_with_output().unwrap()
}

fn read_result(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join("result.json")).unwrap()).unwrap()
}

fn proc_state(pid: u32) -> Option<char> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, fields) = stat.rsplit_once(')')?;
    fields.split_whitespace().next()?.chars().next()
}

#[test]
fn matching_program_log_saves_run_result_and_logs() {
    let _lock = TEST_LOCK.lock().unwrap();
    let temp = TempDir::new();
    let program = make_program(temp.path());
    let output_dir = temp.path().join("output");
    let (uploader, stamp) = make_uploader(temp.path(), "exit 0");
    let port = available_udp_port();
    let agent = MockAgent::start(AgentBehavior::Quiet);
    let sender = send_program_log(stamp.clone(), port, "SUCCESS MARKER\n");

    let output = finish(run_cli(
        &agent.address,
        &program,
        &output_dir,
        &uploader,
        &stamp,
        port,
        "SUCCESS MARKER",
        "3",
        "0.15",
    ));

    sender.join().unwrap();
    agent.join();

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let result = read_result(&output_dir);
    assert_eq!(result["outcome"], "matched");
    assert_eq!(result["upload_completed"], true);
    assert_eq!(result["matched_line"], "SUCCESS MARKER");
    assert!(
        result["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|name| name == "game.log")
    );
    assert!(output_dir.join("game.log").is_file());
    assert!(output_dir.join("wiiload.stdout.log").is_file());
}

#[test]
fn crash_during_settle_window_saves_report() {
    let _lock = TEST_LOCK.lock().unwrap();
    let temp = TempDir::new();
    let program = make_program(temp.path());
    let output_dir = temp.path().join("output");
    let (uploader, stamp) = make_uploader(temp.path(), "exit 0");
    let port = available_udp_port();
    let agent = MockAgent::start(AgentBehavior::CrashAfter(Duration::from_millis(350)));
    let sender = send_program_log(stamp.clone(), port, "READY\n");

    let output = finish(run_cli(
        &agent.address,
        &program,
        &output_dir,
        &uploader,
        &stamp,
        port,
        "READY",
        "3",
        "1.2",
    ));

    sender.join().unwrap();
    agent.join();

    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let result = read_result(&output_dir);
    assert_eq!(result["outcome"], "crashed");
    assert_eq!(result["crash_number"], 1);
    assert!(output_dir.join("crash.txt").is_file());
    assert!(output_dir.join("crash-report.txt").is_file());
}

#[test]
fn timeout_kills_and_reaps_hanging_uploader() {
    let _lock = TEST_LOCK.lock().unwrap();
    let temp = TempDir::new();
    let program = make_program(temp.path());
    let output_dir = temp.path().join("output");
    let (uploader, stamp) = make_uploader(temp.path(), "exec sleep 30");
    let agent = MockAgent::start(AgentBehavior::Quiet);
    let start = Instant::now();

    let output = finish(run_cli(
        &agent.address,
        &program,
        &output_dir,
        &uploader,
        &stamp,
        available_udp_port(),
        "NEVER APPEARS",
        "0.5",
        "0.1",
    ));

    agent.join();

    assert_eq!(
        output.status.code(),
        Some(124),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(start.elapsed() < Duration::from_secs(3));
    assert_eq!(read_result(&output_dir)["outcome"], "timeout");
    let pid = fs::read_to_string(stamp).unwrap().parse::<u32>().unwrap();
    assert!(
        !Path::new(&format!("/proc/{pid}")).exists(),
        "uploader PID {pid} still exists"
    );
}

#[test]
fn timeout_kills_background_uploader_children() {
    let _lock = TEST_LOCK.lock().unwrap();
    let temp = TempDir::new();
    let program = make_program(temp.path());
    let output_dir = temp.path().join("output");
    let (uploader, stamp) = make_uploader(
        temp.path(),
        "sleep 30 &\nprintf '%s' \"$!\" > \"$RUN_STAMP.child\"\nwait",
    );

    let agent = MockAgent::start(AgentBehavior::Quiet);

    let output = finish(run_cli(
        &agent.address,
        &program,
        &output_dir,
        &uploader,
        &stamp,
        available_udp_port(),
        "NEVER APPEARS",
        "0.5",
        "0.1",
    ));

    agent.join();

    assert_eq!(
        output.status.code(),
        Some(124),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let uploader_pid = fs::read_to_string(&stamp).unwrap().parse::<u32>().unwrap();
    let child_pid = fs::read_to_string(format!("{}.child", stamp.display()))
        .unwrap()
        .parse::<u32>()
        .unwrap();
    assert_eq!(
        proc_state(uploader_pid),
        None,
        "uploader PID {uploader_pid} remains"
    );

    let deadline = Instant::now() + Duration::from_secs(1);

    while proc_state(child_pid).is_some_and(|state| state != 'Z') && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }

    assert!(
        proc_state(child_pid).is_none_or(|state| state == 'Z'),
        "background uploader PID {child_pid} is still live"
    );
}

#[test]
fn failed_uploader_is_reported_even_if_a_log_marker_arrives() {
    let _lock = TEST_LOCK.lock().unwrap();
    let temp = TempDir::new();
    let program = make_program(temp.path());
    let output_dir = temp.path().join("output");
    let (uploader, stamp) = make_uploader(temp.path(), "exit 7");
    let port = available_udp_port();
    let agent = MockAgent::start(AgentBehavior::Quiet);
    let sender = send_program_log(stamp.clone(), port, "READY\n");

    let output = finish(run_cli(
        &agent.address,
        &program,
        &output_dir,
        &uploader,
        &stamp,
        port,
        "READY",
        "3",
        "0.1",
    ));

    sender.join().unwrap();
    agent.join();

    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let result = read_result(&output_dir);
    assert_eq!(result["outcome"], "upload_failed");
    assert_eq!(result["upload_completed"], false);
}

#[test]
fn existing_output_directory_is_refused_before_upload() {
    let _lock = TEST_LOCK.lock().unwrap();
    let temp = TempDir::new();
    let program = make_program(temp.path());
    let output_dir = temp.path().join("output");
    fs::create_dir(&output_dir).unwrap();
    let (uploader, stamp) = make_uploader(temp.path(), "exit 0");
    let output = finish(run_cli(
        "127.0.0.1:7970",
        &program,
        &output_dir,
        &uploader,
        &stamp,
        available_udp_port(),
        "READY",
        "1",
        "0.1",
    ));

    assert_eq!(output.status.code(), Some(1));
    assert!(!stamp.exists());
}
