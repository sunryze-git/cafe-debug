//! Writes what the receiver gets into sessions, one for each boot of the console

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use logs::{Parser, Raw, Source};

use crate::layout::note_text;
use crate::session::{Received, Session, same_boot};
use crate::stamp::Stamp;
use crate::store::Store;

/// Lines that wait for the first IOSU uptime after a connection, which tells whether the console booted
const MAX_PENDING: usize = 200;
const MAX_PENDING_WAIT_MILLIS: i64 = 10_000;
const CONNECTED: &str = "connected from ";

struct AgentCrash {
    stamp: Stamp,
    number: u32,
    text: String,
}

struct State {
    root: PathBuf,
    console: String,
    syslog: Parser,
    program: Parser,
    session: Option<Session>,
    /// Lines since a connection began, held until the boot they belong to is known
    pending: Vec<Received>,
    awaiting_boot: bool,
    /// Crashes the agent reported before the session they belong to was known
    waiting_crashes: Vec<AgentCrash>,
    /// Sessions cannot be written, which stderr has said
    failed: bool,
}

pub struct Recorder {
    state: Mutex<State>,
}

fn lock(mutex: &Mutex<State>) -> MutexGuard<'_, State> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl State {
    fn receive(&mut self, stamp: Stamp, raw: Raw<'_>) {
        if self.failed {
            return;
        }

        let (source, text) = match raw {
            Raw::Line { source, text } => (source, text.to_string()),
            Raw::Note(note) => {
                if let Some(peer) = note.strip_prefix(CONNECTED) {
                    self.console = peer.to_string();
                    self.awaiting_boot = true;
                }
                (Source::Syslog, note_text(note))
            }
        };

        let parser = match source {
            Source::Syslog => &mut self.syslog,
            Source::Program => &mut self.program,
        };

        let lines = parser.parse_recorded(source, stamp.time_of_day(), &text);

        let received = Received {
            stamp,
            source,
            text,
            lines,
        };

        if self.awaiting_boot {
            self.pending.push(received);
            self.decide_if_ready(stamp);
        } else {
            self.append(received);
        }
    }

    fn decide_if_ready(&mut self, now: Stamp) {
        let uptime = self.pending.last().and_then(Received::iosu_uptime);
        let waited = self
            .pending
            .first()
            .is_some_and(|first| now.millis_since(first.stamp) >= MAX_PENDING_WAIT_MILLIS)
            || self.pending.len() >= MAX_PENDING;
        if uptime.is_some() || waited {
            self.decide(uptime, now);
        }
    }

    /// Chooses the session the pending lines belong to, from the IOSU uptime of the first line that has one
    fn decide(&mut self, uptime: Option<u32>, now: Stamp) {
        self.awaiting_boot = false;
        let pending = std::mem::take(&mut self.pending);

        let Some(first) = pending.first().map(|received| received.stamp) else {
            return;
        };

        let continues = match (&self.session, uptime) {
            (Some(session), Some(uptime)) => session.is_same_boot(uptime, now),
            (Some(_), None) => true,
            (None, _) => false,
        };

        if !continues {
            self.close_session();
            self.session = self.open_session(first, uptime, now);
        }

        if let Some(session) = &mut self.session {
            session.info.console = self.console.clone();
        }

        for received in pending {
            self.append(received);
        }

        self.deliver_waiting_crashes();
    }

    /// The last session when the console has not rebooted since it, else a new one
    fn open_session(&mut self, first: Stamp, uptime: Option<u32>, now: Stamp) -> Option<Session> {
        let latest = uptime.and_then(|uptime| {
            Store::new(self.root.clone())
                .sessions()
                .into_iter()
                .next()
                .filter(|latest| same_boot(latest.last_uptime_ms, latest.end, uptime, now))
        });

        let opened = match latest {
            Some(latest) => Session::resume(&self.root, &latest.id, now),
            None => Session::create(&self.root, first, &self.console),
        };

        match opened {
            Ok(session) => Some(session),
            Err(error) => {
                eprintln!(
                    "The session could not be written in {} and nothing is recorded ({error})",
                    self.root.display()
                );
                self.failed = true;
                None
            }
        }
    }

    fn close_session(&mut self) {
        if let Some(session) = &mut self.session {
            session.write_info();
        }
        self.session = None;
    }

    fn append(&mut self, received: Received) {
        let restarted = self.session.as_ref().is_some_and(|session| {
            received
                .iosu_uptime()
                .is_some_and(|uptime| session.went_back(uptime))
        });

        if restarted {
            self.close_session();
            self.session = self.open_session(received.stamp, None, received.stamp);
        }

        if let Some(session) = &mut self.session {
            session.append(received);
        }
    }

    fn agent_crash(&mut self, crash: AgentCrash) {
        match &mut self.session {
            Some(session) if !self.awaiting_boot => {
                session.agent_crash(crash.stamp, crash.number, &crash.text);
            }
            _ => self.waiting_crashes.push(crash),
        }
    }

    fn deliver_waiting_crashes(&mut self) {
        for crash in std::mem::take(&mut self.waiting_crashes) {
            self.agent_crash(crash);
        }
    }

    fn finish(&mut self, now: Stamp) {
        if self.awaiting_boot && !self.pending.is_empty() {
            self.decide(None, now);
        }
        if let Some(session) = &mut self.session {
            session.write_info();
        }
    }
}

impl Recorder {
    /// Records into sessions under `root`; `console` is the console's address until a connection shows it
    pub fn new(root: PathBuf, console: &str) -> Recorder {
        Recorder {
            state: Mutex::new(State {
                root,
                console: console.to_string(),
                syslog: Parser::new(),
                program: Parser::new(),
                session: None,
                pending: Vec::new(),
                awaiting_boot: true,
                waiting_crashes: Vec::new(),
                failed: false,
            }),
        }
    }

    pub fn record(&self, raw: Raw<'_>) {
        self.record_at(Stamp::now(), raw);
    }

    pub fn record_at(&self, stamp: Stamp, raw: Raw<'_>) {
        lock(&self.state).receive(stamp, raw);
    }

    /// The crash report the agent sent, with the agent's own count of crashes since it started
    pub fn agent_crash(&self, number: u32, text: &str) {
        self.agent_crash_at(Stamp::now(), number, text);
    }

    pub fn agent_crash_at(&self, stamp: Stamp, number: u32, text: &str) {
        lock(&self.state).agent_crash(AgentCrash {
            stamp,
            number,
            text: text.to_string(),
        });
    }

    /// Writes what is held back and the end of the session
    pub fn finish(&self) {
        lock(&self.state).finish(Stamp::now());
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.finish();
    }
}
