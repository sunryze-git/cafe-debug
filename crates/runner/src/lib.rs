mod upload;

use std::fs::{self, File, OpenOptions};
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, TrySendError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use logs::{Config, Event as LogEvent, Origin, Paths};
use protocol::{Client, CrashReport, Event};
use report::Report;
use report::symbols::Symbols;
use serde::Serialize;

use logs::Ports;

const POLL: Duration = Duration::from_millis(25);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Matched,
    Crashed,
    Timeout,
    UploadFailed,
    ConnectionLost,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Resolving,
    Connecting,
    Capturing,
    Uploading,
    /// The upload is complete
    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub stage: Stage,
    pub matched_line: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOptions {
    pub program: PathBuf,
    pub until: String,
    pub timeout: Duration,
    pub settle: Duration,
    pub out: PathBuf,
    pub wiiload: PathBuf,
    pub elf: Option<PathBuf>,
    pub ports: Ports,
}

#[derive(Clone)]
pub struct RunControl {
    cancelled: Arc<AtomicBool>,
    progress: Arc<dyn Fn(Progress) + Send + Sync>,
}

impl RunControl {
    pub fn new(progress: Arc<dyn Fn(Progress) + Send + Sync>) -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
            progress,
        }
    }

    /// Reports to `progress` instead, and is cancelled together with this one
    pub fn reporting_to(&self, progress: Arc<dyn Fn(Progress) + Send + Sync>) -> Self {
        Self {
            cancelled: self.cancelled.clone(),
            progress,
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    fn report(&self, stage: Stage, matched_line: Option<String>) {
        (self.progress)(Progress {
            stage,
            matched_line,
        });
    }
}

impl Default for RunControl {
    fn default() -> Self {
        Self::new(Arc::new(|_| {}))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunResult {
    pub exit_code: u8,
    pub outcome: Outcome,
    pub out: PathBuf,
    pub elapsed_ms: u64,
    pub matched_line: Option<String>,
    pub error: Option<String>,
}

enum Stop {
    Matched,
    Crashed {
        number: u32,
        report: Option<CrashReport>,
        error: Option<String>,
    },
    Timeout,
    Cancelled,
    UploadFailed(String),
    ConnectionLost(String),
    Failed(String),
}

#[derive(Serialize)]
struct ResultRecord {
    schema_version: u32,
    console: String,
    program: String,
    until: String,
    timeout_seconds: f64,
    settle_seconds: f64,
    started_unix_ms: u64,
    elapsed_ms: u64,
    outcome: Outcome,
    upload_completed: bool,
    matched_line: Option<String>,
    crash_number: Option<u32>,
    error: Option<String>,
    artifacts: Vec<String>,
}

struct ExternalUpload {
    child: Child,
    completed: Option<ExitStatus>,
}

impl ExternalUpload {
    fn start(options: &RunOptions, program: &Path, console: SocketAddr) -> Result<Self, Stop> {
        let stdout = new_file(&options.out.join("wiiload.stdout.log")).map_err(Stop::Failed)?;
        let stderr = new_file(&options.out.join("wiiload.stderr.log")).map_err(Stop::Failed)?;
        let mut command = Command::new(&options.wiiload);
        command
            .arg(program)
            .env("WIILOAD", format!("tcp:{}", console.ip()));
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let child = command
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr)
            .spawn()
            .map_err(|e| Stop::UploadFailed(format!("{}: {e}", options.wiiload.display())))?;
        Ok(Self {
            child,
            completed: None,
        })
    }

    fn poll(&mut self) -> Result<Option<ExitStatus>, Stop> {
        if self.completed.is_none() {
            self.completed = self.exited()?;
        }

        Ok(self.completed)
    }

    /// Leaves the child unreaped, so its PID stays reserved for the group kill in `drop`
    #[cfg(unix)]
    fn exited(&mut self) -> Result<Option<ExitStatus>, Stop> {
        use std::os::unix::process::ExitStatusExt;

        let mut info = unsafe { std::mem::zeroed::<libc::siginfo_t>() };
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                self.child.id() as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };

        if result != 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::Interrupted {
                return Ok(None);
            }

            return Err(Stop::UploadFailed(error.to_string()));
        }

        let pid = unsafe { info.si_pid() };
        if pid == 0 {
            return Ok(None);
        }

        let status = unsafe { info.si_status() };
        let raw_status = match info.si_code {
            libc::CLD_EXITED => status << 8,
            libc::CLD_KILLED => status,
            libc::CLD_DUMPED => status | 0x80,
            code => {
                return Err(Stop::UploadFailed(format!(
                    "wiiload exited with unexpected wait status {code}"
                )));
            }
        };

        Ok(Some(ExitStatus::from_raw(raw_status)))
    }

    #[cfg(not(unix))]
    fn exited(&mut self) -> Result<Option<ExitStatus>, Stop> {
        self.child
            .try_wait()
            .map_err(|error| Stop::UploadFailed(error.to_string()))
    }
}

impl Drop for ExternalUpload {
    fn drop(&mut self) {
        // WNOWAIT keeps the group leader's PID reserved until this kill and reap.
        // SAFETY: process_group(0) made this child the leader of its own group.
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL);
        }

        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

enum Upload {
    External(ExternalUpload),
    Native(upload::NativeUpload),
}

impl Upload {
    fn start(
        options: &RunOptions,
        program: &Path,
        console: SocketAddr,
        deadline: Instant,
    ) -> Result<Self, Stop> {
        if options.wiiload == Path::new("builtin") {
            let target = SocketAddr::new(console.ip(), 4299);
            let native = upload::NativeUpload::start(
                program,
                target,
                remaining(deadline)?.min(Duration::from_secs(2)),
            )
            .map_err(|error| Stop::UploadFailed(format!("built-in uploader: {error}")))?;
            Ok(Self::Native(native))
        } else {
            ExternalUpload::start(options, program, console).map(Self::External)
        }
    }

    fn poll(&mut self) -> Result<Option<ExitStatus>, Stop> {
        match self {
            Self::External(upload) => upload.poll(),
            Self::Native(upload) => upload
                .poll()
                .map(|done| done.then(ExitStatus::default))
                .map_err(|error| Stop::UploadFailed(format!("built-in uploader: {error}"))),
        }
    }
}

fn new_file(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn remaining(deadline: Instant) -> Result<Duration, Stop> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        Err(Stop::Timeout)
    } else {
        Ok(left)
    }
}

fn cancelled(control: &RunControl) -> Result<(), Stop> {
    if control.is_cancelled() {
        Err(Stop::Cancelled)
    } else {
        Ok(())
    }
}

fn console_target(console: &str) -> String {
    if console.parse::<SocketAddr>().is_ok() {
        return console.to_string();
    }

    match console.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(address)) => {
            return format!("[{address}]:{}", protocol::DEFAULT_PORT);
        }
        Ok(std::net::IpAddr::V4(address)) => {
            return format!("{address}:{}", protocol::DEFAULT_PORT);
        }
        Err(_) => {}
    }

    match console.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() && port.parse::<u16>().is_ok() => {
            console.to_string()
        }
        _ => format!("{console}:{}", protocol::DEFAULT_PORT),
    }
}

fn resolve(console: &str, deadline: Instant, control: &RunControl) -> Result<SocketAddr, Stop> {
    cancelled(control)?;
    let target = console_target(console);
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let result = target
            .to_socket_addrs()
            .map(|mut addresses| addresses.find(SocketAddr::is_ipv4));
        let _ = sender.send(result);
    });

    loop {
        cancelled(control)?;
        let response = receiver.recv_timeout(POLL.min(remaining(deadline)?));
        cancelled(control)?;

        match response {
            Ok(Ok(Some(address))) => return Ok(address),
            Ok(Ok(None)) => return Err(Stop::Failed("run needs an IPv4 console address".into())),
            Ok(Err(error)) => return Err(Stop::Failed(format!("console address: {error}"))),
            Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() >= deadline => {
                return Err(Stop::Timeout);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(error) => return Err(Stop::Failed(error.to_string())),
        }
    }
}

fn connection_error(error: protocol::Error, deadline: Instant) -> Stop {
    if Instant::now() >= deadline {
        Stop::Timeout
    } else {
        Stop::ConnectionLost(error.to_string())
    }
}

fn crash(client: &mut Client, number: u32, deadline: Instant, control: &RunControl) -> Stop {
    if control.is_cancelled() {
        return Stop::Cancelled;
    }

    client.set_deadline(Some(deadline.min(Instant::now() + Duration::from_secs(5))));
    let report = client.crash_report();

    if control.is_cancelled() {
        return Stop::Cancelled;
    }

    match report {
        Ok(report) => Stop::Crashed {
            number,
            report: Some(report),
            error: None,
        },
        Err(_) if control.is_cancelled() => Stop::Cancelled,
        Err(error) => Stop::Crashed {
            number,
            report: None,
            error: Some(format!("crash detected; could not fetch report: {error}")),
        },
    }
}

fn execute_inner(
    console: &str,
    options: &RunOptions,
    program: &Path,
    deadline: Instant,
    record: &mut ResultRecord,
    control: &RunControl,
) -> Result<Stop, Stop> {
    control.report(Stage::Resolving, None);
    let address = resolve(console, deadline, control)?;
    cancelled(control)?;

    control.report(Stage::Connecting, None);
    cancelled(control)?;
    let timeout = remaining(deadline)?.min(Duration::from_secs(5));
    let mut client = Client::connect(address, timeout).map_err(|e| {
        if control.is_cancelled() {
            Stop::Cancelled
        } else {
            connection_error(e, deadline)
        }
    })?;

    cancelled(control)?;
    let preflight_deadline = Instant::now() + remaining(deadline)?.min(Duration::from_secs(5));
    client.set_deadline(Some(preflight_deadline));
    client.hello().map_err(|e| {
        if control.is_cancelled() {
            Stop::Cancelled
        } else {
            connection_error(e, deadline)
        }
    })?;

    cancelled(control)?;
    let baseline = client.crash_report().map_err(|e| {
        if control.is_cancelled() {
            Stop::Cancelled
        } else {
            connection_error(e, deadline)
        }
    })?;

    cancelled(control)?;
    if baseline.number != 0 {
        return Err(Stop::Failed(
            "the console is already crashed; restart it before uploading".into(),
        ));
    }

    client.set_deadline(Some(deadline));
    control.report(Stage::Capturing, None);
    cancelled(control)?;

    let (sender, events) = mpsc::sync_channel(512);
    let overflow = Arc::new(AtomicBool::new(false));
    let sink_overflow = overflow.clone();
    let mut capture = logs::capture(
        Config {
            console: address.ip().to_string(),
            paths: Paths::in_directory(options.out.clone()),
            ports: options.ports,
            raw: None,
        },
        Arc::new(move |event| {
            if let Err(TrySendError::Full(_)) = sender.try_send((Instant::now(), event)) {
                sink_overflow.store(true, Ordering::Release);
            }
        }),
    )
    .map_err(|e| Stop::Failed(format!("log capture could not start: {e}")))?;

    cancelled(control)?;
    remaining(deadline)?;

    control.report(Stage::Uploading, None);
    cancelled(control)?;
    remaining(deadline)?;

    let upload_started = Instant::now();
    let mut upload = Upload::start(options, program, address, deadline)?;
    let mut uploaded_at = None;
    let mut matched_at = None;

    let stop = loop {
        cancelled(control)?;
        remaining(deadline)?;
        if let Some(status) = upload.poll()? {
            if !status.success() {
                break Stop::UploadFailed(format!("wiiload exited with {status}"));
            }
            if uploaded_at.is_none() {
                uploaded_at = Some(Instant::now());
                record.upload_completed = true;
                control.report(Stage::Waiting, None);
            }
        }

        for (at, event) in events.try_iter().take(512) {
            cancelled(control)?;
            remaining(deadline)?;
            if let LogEvent::Lines(lines) = event {
                for line in lines {
                    cancelled(control)?;
                    if at >= upload_started
                        && matched_at.is_none()
                        && from_program(&line.origin, at, uploaded_at)
                        && line.text.contains(&options.until)
                    {
                        control.report(Stage::Waiting, Some(line.text.clone()));
                        record.matched_line = Some(line.text);
                        matched_at = Some(at);
                    }
                }
            }
        }

        if let Some(error) = capture.failure() {
            break Stop::Failed(format!("log capture: {error}"));
        }
        if overflow.load(Ordering::Acquire) {
            break Stop::Failed("log event queue overflowed".into());
        }

        match client.wait_event(POLL.min(remaining(deadline)?)) {
            Ok(Some(Event::Crash { number })) => {
                break crash(&mut client, number, deadline, control);
            }
            Ok(None) => {}
            Err(error) => {
                break if control.is_cancelled() {
                    Stop::Cancelled
                } else {
                    connection_error(error, deadline)
                };
            }
        }

        let settled = matched_at
            .zip(uploaded_at)
            .is_some_and(|(matched, uploaded)| matched.max(uploaded).elapsed() >= options.settle);
        if settled {
            cancelled(control)?;
            client.set_deadline(Some(deadline.min(Instant::now() + Duration::from_secs(5))));

            let report = client.crash_report().map_err(|e| {
                if control.is_cancelled() {
                    Stop::Cancelled
                } else {
                    connection_error(e, deadline)
                }
            })?;

            cancelled(control)?;
            if report.number != baseline.number {
                break Stop::Crashed {
                    number: report.number,
                    report: Some(report),
                    error: None,
                };
            }
            remaining(deadline)?;
            break Stop::Matched;
        }
    };

    capture.stop();
    if let Some(error) = capture.failure() {
        return Err(Stop::Failed(format!("finishing log capture: {error}")));
    }
    Ok(stop)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LaunchReceipt {
    pub program: PathBuf,
    pub bytes: u64,
    pub elapsed_ms: u64,
    pub execution_confirmed: bool,
}

/// Transfers a program to Aroma without requiring a log marker or taking the log ports.
/// Completion confirms the transfer only; use `execute` to observe program output.
pub fn launch(
    console: &str,
    program: &Path,
    timeout: Duration,
    control: RunControl,
) -> Result<LaunchReceipt, String> {
    launch_to_port(console, program, timeout, control, 4299)
}

fn launch_to_port(
    console: &str,
    program: &Path,
    timeout: Duration,
    control: RunControl,
    port: u16,
) -> Result<LaunchReceipt, String> {
    if console.trim().is_empty() || timeout.is_zero() || timeout > Duration::from_secs(600) {
        return Err(
            "launch needs a console and a timeout greater than 0 and at most 600 seconds".into(),
        );
    }

    let program = program
        .canonicalize()
        .map_err(|error| format!("{}: {error}", program.display()))?;
    let metadata = program.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file()
        || metadata.len() == 0
        || metadata.len() > u64::from(u32::MAX)
        || !program
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rpx") || ext.eq_ignore_ascii_case("wuhb"))
    {
        return Err("launch needs a nonempty regular .rpx or .wuhb file smaller than 4 GiB".into());
    }

    let start = Instant::now();
    let deadline = start + timeout;

    let operation = || -> Result<(), Stop> {
        control.report(Stage::Resolving, None);
        let address = resolve(console, deadline, &control)?;
        cancelled(&control)?;

        control.report(Stage::Connecting, None);
        cancelled(&control)?;
        let mut client = Client::connect(address, remaining(deadline)?.min(Duration::from_secs(5)))
            .map_err(|error| connection_error(error, deadline))?;

        cancelled(&control)?;
        client.set_deadline(Some(deadline.min(Instant::now() + Duration::from_secs(5))));
        client
            .hello()
            .map_err(|error| connection_error(error, deadline))?;

        cancelled(&control)?;
        let report = client
            .crash_report()
            .map_err(|error| connection_error(error, deadline))?;
        if report.number != 0 {
            return Err(Stop::Failed(
                "the console is already crashed; restart it before uploading".into(),
            ));
        }

        cancelled(&control)?;
        client.set_deadline(Some(deadline));
        control.report(Stage::Uploading, None);
        cancelled(&control)?;

        let target = SocketAddr::new(address.ip(), port);
        let mut upload = upload::NativeUpload::start(
            &program,
            target,
            remaining(deadline)?.min(Duration::from_secs(2)),
        )
        .map_err(|error| Stop::UploadFailed(error.to_string()))?;

        loop {
            cancelled(&control)?;
            remaining(deadline)?;
            if upload
                .poll()
                .map_err(|error| Stop::UploadFailed(error.to_string()))?
            {
                cancelled(&control)?;
                remaining(deadline)?;
                return Ok(());
            }

            match client.wait_event(POLL.min(remaining(deadline)?)) {
                Ok(Some(Event::Crash { number })) => {
                    return Err(Stop::Failed(format!("crash #{number} during upload")));
                }
                Ok(None) => {}
                Err(error) => return Err(connection_error(error, deadline)),
            }
        }
    };

    operation().map_err(|stop| match stop {
        Stop::Timeout => "Upload timed out. The console receiver may still be waiting".into(),
        Stop::Cancelled => "Upload cancelled. The console receiver may still be waiting".into(),
        Stop::UploadFailed(error) | Stop::Failed(error) | Stop::ConnectionLost(error) => error,
        Stop::Crashed { number, .. } => format!("crash #{number} during upload"),
        Stop::Matched => unreachable!(),
    })?;

    Ok(LaunchReceipt {
        program,
        bytes: metadata.len(),
        elapsed_ms: start.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
        execution_confirmed: false,
    })
}

/// Programs log over UDP or through Cafe OS (OSReport), whose lines also come from the program that ran before
/// the upload
fn from_program(origin: &Origin, received: Instant, uploaded: Option<Instant>) -> bool {
    match origin {
        Origin::Program => true,
        Origin::PowerPc => uploaded.is_some_and(|uploaded| received >= uploaded),
        _ => false,
    }
}

/// Runs one upload without restarting the console when the operation ends.
pub fn execute(
    console: &str,
    options: RunOptions,
    control: RunControl,
) -> Result<RunResult, String> {
    if console.trim().is_empty() {
        return Err("run needs a console address".into());
    }

    validate(&options)?;

    let start = Instant::now();
    let deadline = start
        .checked_add(options.timeout)
        .ok_or("--timeout is too large")?;
    let program = options
        .program
        .canonicalize()
        .map_err(|e| format!("{}: {e}", options.program.display()))?;

    if !program.is_file()
        || !program
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|extension| {
                extension.eq_ignore_ascii_case("rpx") || extension.eq_ignore_ascii_case("wuhb")
            })
    {
        return Err("run needs a regular .rpx or .wuhb file".into());
    }

    let symbols = options.elf.as_deref().map(Symbols::load).transpose()?;

    if let Some(parent) = options.out.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }

    fs::create_dir(&options.out)
        .map_err(|e| format!("{}: {e}; use a new output directory", options.out.display()))?;

    let mut record = ResultRecord {
        schema_version: 1,
        console: console.to_string(),
        program: program.display().to_string(),
        until: options.until.clone(),
        timeout_seconds: options.timeout.as_secs_f64(),
        settle_seconds: options.settle.as_secs_f64(),
        started_unix_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
            .try_into()
            .unwrap_or(u64::MAX),
        elapsed_ms: 0,
        outcome: Outcome::Failed,
        upload_completed: false,
        matched_line: None,
        crash_number: None,
        error: None,
        artifacts: Vec::new(),
    };

    let stop = match execute_inner(console, &options, &program, deadline, &mut record, &control) {
        Ok(stop) | Err(stop) => stop,
    };

    let exit = match stop {
        Stop::Matched => {
            record.outcome = Outcome::Matched;
            0
        }
        Stop::Crashed {
            number,
            report,
            error,
        } => {
            record.outcome = Outcome::Crashed;
            record.crash_number = Some(number);
            record.error = error;
            if let Some(report) = report {
                save_artifact(&options.out, "crash.txt", &report.text, &mut record);
                let parsed = Report::parse(&report.text);
                let sources = symbols
                    .as_ref()
                    .map(|s| s.locate_all(&parsed))
                    .unwrap_or_default();
                save_artifact(
                    &options.out,
                    "crash-report.txt",
                    &report::format_report(&parsed, &sources),
                    &mut record,
                );
            }
            1
        }
        Stop::Timeout => {
            record.outcome = Outcome::Timeout;
            124
        }
        Stop::Cancelled => {
            record.outcome = Outcome::Cancelled;
            130
        }
        Stop::UploadFailed(error) => {
            record.outcome = Outcome::UploadFailed;
            record.error = Some(error);
            1
        }
        Stop::ConnectionLost(error) => {
            record.outcome = Outcome::ConnectionLost;
            record.error = Some(error);
            1
        }
        Stop::Failed(error) => {
            record.outcome = Outcome::Failed;
            record.error = Some(error);
            1
        }
    };

    record.elapsed_ms = start.elapsed().as_millis().try_into().unwrap_or(u64::MAX);

    for name in [
        "aroma.log",
        "game.log",
        "wiiload.stdout.log",
        "wiiload.stderr.log",
        "crash.txt",
        "crash-report.txt",
    ] {
        if options.out.join(name).is_file() {
            record.artifacts.push(name.to_string());
        }
    }

    serde_json::to_writer_pretty(new_file(&options.out.join("result.json"))?, &record)
        .map_err(|e| format!("result.json: {e}"))?;

    Ok(RunResult {
        exit_code: exit,
        outcome: record.outcome,
        out: options.out,
        elapsed_ms: record.elapsed_ms,
        matched_line: record.matched_line,
        error: record.error,
    })
}

fn validate(options: &RunOptions) -> Result<(), String> {
    if options.until.is_empty() {
        return Err("--until needs nonempty text".into());
    }

    if options.timeout.is_zero() || options.timeout > Duration::from_secs(86_400) {
        return Err("--timeout must be greater than 0 and at most 86400 seconds".into());
    }

    if options.settle >= options.timeout {
        return Err("--settle must be less than --timeout".into());
    }

    if options.program.as_os_str().is_empty() {
        return Err("run needs a program".into());
    }

    if options.out.as_os_str().is_empty() {
        return Err("--out needs a nonempty path".into());
    }

    if options.wiiload.as_os_str().is_empty() {
        return Err("--wiiload needs a nonempty path".into());
    }

    if options.ports.beacon == 0 {
        return Err("--beacon-port must be from 1 to 65535".into());
    }

    Ok(())
}

fn save_artifact(directory: &Path, name: &str, text: &str, record: &mut ResultRecord) {
    if let Err(error) = fs::write(directory.join(name), text) {
        let error = format!("{name}: {error}");
        record.error = Some(match record.error.take() {
            Some(previous) => format!("{previous}; {error}"),
            None => error,
        });
    }
}

// The tests use shell-script uploaders and process groups
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use protocol::{Frame, Message, Request};
    use std::io::Read;
    use std::net::{TcpListener, UdpSocket};
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_marker_can_come_from_either_log_of_the_program() {
        let before = Instant::now();
        let after = before + Duration::from_secs(1);
        assert!(from_program(&Origin::Program, before, None));
        assert!(from_program(&Origin::PowerPc, after, Some(after)));
        assert!(!from_program(&Origin::PowerPc, before, None));
        // It came during the upload and was only read after it
        assert!(!from_program(&Origin::PowerPc, before, Some(after)));
        assert!(!from_program(&Origin::Iosu, after, Some(before)));
    }

    fn temporary_directory() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "wiiu-runner-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn options(root: &Path) -> RunOptions {
        let program = root.join("demo.rpx");
        fs::write(&program, b"program").unwrap();
        RunOptions {
            program,
            until: "ready".into(),
            timeout: Duration::from_secs(10),
            settle: Duration::from_secs(1),
            out: root.join("results"),
            wiiload: root.join("wiiload"),
            elf: None,
            ports: Ports {
                syslog: 0,
                program: 0,
                beacon: 4445,
            },
        }
    }

    fn fake_console() -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();

            for _ in 0..2 {
                let frame = Frame::read_from(&mut stream).unwrap();
                let response = match Request::from_frame(&frame).unwrap() {
                    Request::Hello => Message::Hello {
                        version: protocol::VERSION as u16,
                        name: "test agent".into(),
                    },
                    Request::CrashReport => Message::CrashReport {
                        number: 0,
                        text: String::new(),
                    },
                    request => panic!("unexpected request: {request:?}"),
                };

                response.to_frame().write_to(&mut stream).unwrap();
            }

            let mut byte = [0];
            let _ = stream.read(&mut byte);
        });

        (address, thread)
    }

    fn stalled_hello_console() -> (
        String,
        std::sync::mpsc::Receiver<()>,
        std::thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
        let (hello_tx, hello_rx) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = Frame::read_from(&mut stream).unwrap();
            hello_tx.send(()).unwrap();

            stream
                .set_read_timeout(Some(Duration::from_secs(7)))
                .unwrap();
            let mut byte = [0];
            let _ = stream.read(&mut byte);
        });

        (address, hello_rx, thread)
    }

    fn process_is_running(pid: libc::pid_t) -> bool {
        let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        stat.rsplit_once(") ")
            .and_then(|(_, rest)| rest.split_whitespace().next())
            .is_some_and(|state| state != "Z")
    }

    #[test]
    fn launch_only_transfers_without_a_marker_or_result_bundle() {
        let root = temporary_directory();
        let options = options(&root);
        let (console, agent) = fake_console();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let receiver = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            stream.read_to_end(&mut bytes).unwrap();
            bytes
        });

        let receipt = launch_to_port(
            &console,
            &options.program,
            Duration::from_secs(5),
            RunControl::default(),
            port,
        )
        .unwrap();

        assert_eq!(receipt.bytes, 7);
        assert!(!receipt.execution_confirmed);
        assert!(!options.out.exists());
        let bytes = receiver.join().unwrap();

        assert_eq!(&bytes[12..19], b"program");
        assert_eq!(&bytes[19..], b"demo.rpx\0\0");
        agent.join().unwrap();
    }

    #[test]
    fn launch_only_checks_preexisting_crash_before_opening_uploader() {
        let root = temporary_directory();
        let options = options(&root);
        let agent = TcpListener::bind("127.0.0.1:0").unwrap();
        let console = agent.local_addr().unwrap().to_string();

        let server = thread::spawn(move || {
            let (mut stream, _) = agent.accept().unwrap();

            for reply in [
                Message::Hello {
                    version: 1,
                    name: "crashed agent".into(),
                },
                Message::CrashReport {
                    number: 4,
                    text: String::new(),
                },
            ] {
                Frame::read_from(&mut stream).unwrap();
                reply.to_frame().write_to(&mut stream).unwrap();
            }
        });

        let uploader = TcpListener::bind("127.0.0.1:0").unwrap();
        uploader.set_nonblocking(true).unwrap();
        let error = launch_to_port(
            &console,
            &options.program,
            Duration::from_secs(5),
            RunControl::default(),
            uploader.local_addr().unwrap().port(),
        )
        .unwrap_err();

        assert!(error.contains("already crashed"));
        assert_eq!(
            uploader.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        server.join().unwrap();
    }

    #[test]
    fn cancelled_launch_only_does_not_connect() {
        let root = temporary_directory();
        let options = options(&root);

        let control = RunControl::default();
        control.cancel();

        let error = launch(
            "127.0.0.1:1",
            &options.program,
            Duration::from_secs(1),
            control,
        )
        .unwrap_err();

        assert!(error.contains("cancelled"));
    }

    #[test]
    fn cancelling_a_stalled_uploader_kills_it_and_writes_result() {
        let root = temporary_directory();
        let options = options(&root);

        let pid_path = root.join("wiiload.pid");
        fs::write(
            &options.wiiload,
            format!(
                "#!/bin/sh\nprintf '%s' \"$$\" > '{}'\nexec sleep 60\n",
                pid_path.display()
            ),
        )
        .unwrap();

        let mut permissions = fs::metadata(&options.wiiload).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&options.wiiload, permissions).unwrap();

        let (console, server) = fake_console();
        let (progress_tx, progress_rx) = mpsc::channel();
        let control = RunControl::new(Arc::new(move |progress| {
            let _ = progress_tx.send(progress);
        }));

        let cancel = control.clone();
        let worker = std::thread::spawn(move || execute(&console, options, control).unwrap());

        loop {
            let progress = progress_rx.recv_timeout(Duration::from_secs(3)).unwrap();
            if progress.stage == Stage::Uploading {
                break;
            }
        }

        let pid_until = Instant::now() + Duration::from_secs(2);
        while !pid_path.exists() && Instant::now() < pid_until {
            thread::sleep(Duration::from_millis(5));
        }

        assert!(pid_path.exists(), "wiiload did not start");
        let pid: libc::pid_t = fs::read_to_string(&pid_path).unwrap().parse().unwrap();

        cancel.cancel();
        let result = worker.join().unwrap();
        server.join().unwrap();

        assert_eq!(result.outcome, Outcome::Cancelled);
        assert_eq!(result.exit_code, 130);
        assert!(result.elapsed_ms < 3_000);
        assert!(
            fs::read_to_string(result.out.join("result.json"))
                .unwrap()
                .contains("\"outcome\": \"cancelled\"")
        );
        // The runner waited for the killed process before returning.
        assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn invalid_options_fail_before_baseline_or_upload() {
        let root = temporary_directory();
        let mut options = options(&root);
        options.until.clear();

        let out = options.out.clone();
        let wiiload = options.wiiload.clone();
        let marker = root.join("uploaded");
        fs::write(
            &wiiload,
            format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
        )
        .unwrap();

        let mut permissions = fs::metadata(&wiiload).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&wiiload, permissions).unwrap();

        let error = execute("127.0.0.1", options, RunControl::default()).unwrap_err();

        assert!(error.contains("--until"));
        assert!(!out.exists());
        assert!(!marker.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn cancelling_a_stalled_hello_wait_returns_cancelled() {
        let root = temporary_directory();
        let options = options(&root);
        let out = options.out.clone();

        let (console, hello_rx, server) = stalled_hello_console();
        let control = RunControl::default();
        let cancel = control.clone();
        let worker = std::thread::spawn(move || execute(&console, options, control).unwrap());

        hello_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        cancel.cancel();
        let result = worker.join().unwrap();
        server.join().unwrap();

        assert_eq!(result.outcome, Outcome::Cancelled);
        assert_eq!(result.exit_code, 130);
        assert!(result.elapsed_ms < 6_000);
        assert!(!out.join("wiiload.stdout.log").exists());
        assert!(out.join("result.json").is_file());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn cancellation_from_uploading_progress_prevents_spawn() {
        let root = temporary_directory();
        let options = options(&root);

        let marker = root.join("uploader-started");
        fs::write(
            &options.wiiload,
            format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
        )
        .unwrap();

        let mut permissions = fs::metadata(&options.wiiload).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&options.wiiload, permissions).unwrap();

        let (console, server) = fake_console();
        let (progress_tx, progress_rx) = mpsc::channel();

        let barrier = Arc::new(std::sync::Barrier::new(2));
        let callback_barrier = barrier.clone();
        let control = RunControl::new(Arc::new(move |progress| {
            if progress.stage == Stage::Uploading {
                let _ = progress_tx.send(());
                callback_barrier.wait();
            }
        }));

        let cancel = control.clone();
        let worker = std::thread::spawn(move || execute(&console, options, control).unwrap());

        progress_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        cancel.cancel();
        barrier.wait();
        let result = worker.join().unwrap();
        server.join().unwrap();

        assert_eq!(result.outcome, Outcome::Cancelled);
        assert!(!marker.exists());
        assert!(!result.out.join("wiiload.stdout.log").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn cancel_after_successful_uploader_exit_kills_its_background_child() {
        let root = temporary_directory();
        let mut options = options(&root);
        options.settle = Duration::from_secs(5);

        let port_reservation = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        options.ports.program = port_reservation.local_addr().unwrap().port();
        drop(port_reservation);
        let program_port = options.ports.program;

        let child_path = root.join("child.pid");
        fs::write(
            &options.wiiload,
            format!(
                "#!/bin/sh\nsleep 60 &\necho $! > '{}'\nexit 0\n",
                child_path.display()
            ),
        )
        .unwrap();

        let mut permissions = fs::metadata(&options.wiiload).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&options.wiiload, permissions).unwrap();

        let (console, server) = fake_console();
        let (progress_tx, progress_rx) = mpsc::channel();
        let control = RunControl::new(Arc::new(move |progress| {
            if progress.matched_line.is_some() {
                let _ = progress_tx.send(());
            }
        }));

        let cancel = control.clone();
        let worker = std::thread::spawn(move || execute(&console, options, control).unwrap());

        let child_until = Instant::now() + Duration::from_secs(3);
        while !child_path.exists() && Instant::now() < child_until {
            thread::sleep(Duration::from_millis(5));
        }

        assert!(child_path.exists(), "uploader child did not start");
        let child_pid: libc::pid_t = fs::read_to_string(&child_path)
            .unwrap()
            .trim()
            .parse()
            .unwrap();

        thread::sleep(Duration::from_millis(150));
        UdpSocket::bind(("127.0.0.1", 0))
            .unwrap()
            .send_to(b"ready\n", ("127.0.0.1", program_port))
            .unwrap();

        progress_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        cancel.cancel();
        let result = worker.join().unwrap();
        server.join().unwrap();

        let until = Instant::now() + Duration::from_secs(1);
        while process_is_running(child_pid) && Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }

        let child_survived = process_is_running(child_pid);
        if child_survived {
            unsafe { libc::kill(child_pid, libc::SIGKILL) };
        }

        assert_eq!(result.outcome, Outcome::Cancelled);
        assert!(
            !child_survived,
            "uploader child {child_pid} survived cancellation"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn failed_uploader_exit_kills_its_background_child() {
        let root = temporary_directory();
        let options = options(&root);
        let child_path = root.join("child.pid");

        fs::write(
            &options.wiiload,
            format!(
                "#!/bin/sh\nsleep 60 &\necho $! > '{}'\nexit 7\n",
                child_path.display()
            ),
        )
        .unwrap();

        let mut permissions = fs::metadata(&options.wiiload).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&options.wiiload, permissions).unwrap();

        let (console, server) = fake_console();
        let result = execute(&console, options, RunControl::default()).unwrap();
        server.join().unwrap();

        let child_pid: libc::pid_t = fs::read_to_string(&child_path)
            .unwrap()
            .trim()
            .parse()
            .unwrap();

        let until = Instant::now() + Duration::from_secs(1);
        while process_is_running(child_pid) && Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }

        let child_survived = process_is_running(child_pid);
        if child_survived {
            unsafe { libc::kill(child_pid, libc::SIGKILL) };
        }

        assert_eq!(result.outcome, Outcome::UploadFailed);
        assert!(
            !child_survived,
            "uploader child {child_pid} survived failure cleanup"
        );
        let _ = fs::remove_dir_all(root);
    }
}
