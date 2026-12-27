//! The connections to the console, which the tools share
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use protocol::Client;
use remote::Remote;
use runner::RunControl;

use crate::log_buffer::LogBuffer;

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a tool waits for another one that uses the same connection
const TURN_TIMEOUT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(50);
/// How long a restart or a change of program can keep the console from answering
const CHANGE_TIME: Duration = Duration::from_secs(60);
/// How long the agent takes to notice a crash
const CRASH_NOTICE: Duration = Duration::from_secs(2);

/// One tool call, which the client can cancel
#[derive(Default)]
pub struct Call {
    cancelled: AtomicBool,
    pub run: RunControl,
    /// Set once the calls that came later need not wait for this one any more
    pub lets_others_go: Arc<AtomicBool>,
    stream: Mutex<Option<TcpStream>>,
}

impl Call {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.run.cancel();
        if let Some(stream) = lock(&self.stream).take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn check(&self) -> Result<(), String> {
        if self.is_cancelled() {
            Err("cancelled".into())
        } else {
            Ok(())
        }
    }

    pub fn sleep(&self, duration: Duration) -> Result<(), String> {
        let end = Instant::now() + duration;
        loop {
            self.check()?;
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            std::thread::sleep(left.min(POLL));
        }
    }

    /// Cancelling shuts the connection down, which releases any input at once
    fn watch(&self, remote: &Remote) -> Result<Watch<'_>, String> {
        *lock(&self.stream) = Some(remote.stream().map_err(|error| error.to_string())?);
        let watch = Watch(self);
        self.check()?;
        Ok(watch)
    }
}

/// Lets go of the watched connection, which would otherwise stay open and keep every other client out
struct Watch<'a>(&'a Call);

impl Drop for Watch<'_> {
    fn drop(&mut self) {
        lock(&self.0.stream).take();
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A connection, and the right to be the only one
pub struct Held<'a, T> {
    connection: T,
    _watch: Option<Watch<'a>>,
    _turn: MutexGuard<'a, ()>,
}

impl<T> std::ops::Deref for Held<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.connection
    }
}

impl<T> std::ops::DerefMut for Held<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.connection
    }
}

pub enum NoRemote {
    /// Cancelled, or another call holds the plugin
    Refused(String),
    Failed(remote::Error),
}

/// What a tool of this server last asked for, which explains why the console does not answer meanwhile
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Change {
    Program,
    Restart,
}

/// The agent and the plugin each serve one client at a time, so each has a turn
pub struct Console {
    /// As the user gave it, for the runner
    pub host: String,
    pub agent_address: String,
    pub remote_address: String,
    agent: Mutex<()>,
    remote: Mutex<()>,
    pub logs: Mutex<Option<LogBuffer>>,
    pub change: Arc<Mutex<Option<(Change, Instant)>>>,
}

impl Console {
    pub fn new(host: &str) -> Console {
        Console {
            host: host.to_owned(),
            agent_address: agent_address(host),
            remote_address: remote::address(host),
            agent: Mutex::new(()),
            remote: Mutex::new(()),
            logs: Mutex::new(None),
            change: Arc::default(),
        }
    }

    pub fn from_environment() -> Result<Console, String> {
        std::env::var("WIIU_CONSOLE")
            .ok()
            .filter(|console| !console.trim().is_empty())
            .map(|console| Console::new(console.trim()))
            .ok_or_else(|| {
                "WIIU_CONSOLE is not set: give the server the console's address in its environment"
                    .into()
            })
    }

    pub fn asked_for(&self, change: Change) {
        *lock(&self.change) = Some((change, Instant::now()));
    }

    /// The change that may still be going on
    pub fn recent_change(&self) -> Option<(Change, Instant)> {
        lock(&self.change).filter(|(_, asked)| asked.elapsed() < CHANGE_TIME)
    }

    pub fn change_is_over(&self) {
        lock(&self.change).take();
    }

    /// The right to use the agent, for the runner, which connects by itself
    pub fn agent_turn(&self, call: &Call) -> Result<MutexGuard<'_, ()>, String> {
        turn(&self.agent, call, "agent")
    }

    /// Connects and checks that the agent answers. One lost packet must not fail a tool, so it tries twice.
    pub fn agent<'a>(&'a self, call: &'a Call) -> Result<Held<'a, Client>, String> {
        let turn = self.agent_turn(call)?;
        let connection = self.connect_agent().or_else(|_| {
            call.check()?;
            self.connect_agent()
        })?;
        call.check()?;
        Ok(Held {
            connection,
            _watch: None,
            _turn: turn,
        })
    }

    fn connect_agent(&self) -> Result<Client, String> {
        let address = self.agent_address.as_str();
        let mut client = Client::connect(address, CONNECT_TIMEOUT).map_err(|error| {
            format!(
                "cannot connect to the console's agent at {address}: {error}. The console may be off, restarting, in Wii mode or not running Cafe Debug's agent"
            )
        })?;
        client.set_deadline(Some(Instant::now() + CONNECT_TIMEOUT));
        client.hello().map_err(|error| {
            format!(
                "the console's agent at {address} did not answer: {error}. It serves one client at a time, so the desktop app, `cafe-debug watch` or another AI agent may be using it"
            )
        })?;
        client.set_deadline(None);
        Ok(client)
    }

    pub fn remote<'a>(&'a self, call: &'a Call) -> Result<Held<'a, Remote>, String> {
        self.remote_within(call, CONNECT_TIMEOUT)
            .map_err(|error| match error {
                NoRemote::Refused(reason) => reason,
                NoRemote::Failed(error) => self.explain(call, error),
            })
    }

    /// For callers that have another way when the plugin does not answer soon
    pub fn remote_within<'a>(
        &'a self,
        call: &'a Call,
        patience: Duration,
    ) -> Result<Held<'a, Remote>, NoRemote> {
        let turn = turn(&self.remote, call, "remote-control plugin").map_err(NoRemote::Refused)?;
        let connection =
            Remote::connect_within(&self.remote_address, patience).map_err(NoRemote::Failed)?;
        let watch = call.watch(&connection).map_err(NoRemote::Refused)?;
        Ok(Held {
            connection,
            _watch: Some(watch),
            _turn: turn,
        })
    }

    /// The plugin's error, or that the program crashed, which the plugin cannot say itself
    pub fn explain(&self, call: &Call, error: remote::Error) -> String {
        let just_ended = matches!(error, remote::Error::Closed);
        if matches!(
            error,
            remote::Error::Connect { .. }
                | remote::Error::Closed
                | remote::Error::Silent
                | remote::Error::Protocol(_)
        ) && self.has_crashed(call, just_ended)
        {
            let crashed = if just_ended {
                "the program crashed during this request, which had reached it."
            } else {
                "the program has crashed and takes no input or requests any more."
            };
            return format!(
                "{crashed} crash_report has the reason, screenshot still shows the screens, and restart_console makes the console usable again"
            );
        }
        error.to_string()
    }

    /// `just_ended` allows for a crash that is only now happening
    fn has_crashed(&self, call: &Call, just_ended: bool) -> bool {
        // run_program holds the agent for minutes, and reports a crash itself
        if matches!(self.agent.try_lock(), Err(TryLockError::WouldBlock)) {
            return false;
        }
        let crashed = || {
            self.agent(call)
                .is_ok_and(|mut agent| agent.crash_report().is_ok_and(|crash| crash.number != 0))
        };
        crashed() || (just_ended && call.sleep(CRASH_NOTICE).is_ok() && crashed())
    }
}

fn turn<'a>(mutex: &'a Mutex<()>, call: &Call, what: &str) -> Result<MutexGuard<'a, ()>, String> {
    let end = Instant::now() + TURN_TIMEOUT;
    loop {
        match mutex.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(TryLockError::Poisoned(poisoned)) => return Ok(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() < end => call.sleep(POLL)?,
            Err(TryLockError::WouldBlock) => {
                return Err(format!(
                    "another tool call is still using the console's {what}. Wait for it to end, or cancel it"
                ));
            }
        }
    }
}

fn agent_address(console: &str) -> String {
    if console.parse::<std::net::SocketAddr>().is_ok() {
        return console.to_string();
    }

    match console.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(address)) => format!("[{address}]:{}", protocol::DEFAULT_PORT),
        Ok(std::net::IpAddr::V4(address)) => format!("{address}:{}", protocol::DEFAULT_PORT),
        Err(_) => match console.rsplit_once(':') {
            Some((host, port)) if !host.is_empty() && port.parse::<u16>().is_ok() => {
                console.to_string()
            }
            _ => format!("{console}:{}", protocol::DEFAULT_PORT),
        },
    }
}
