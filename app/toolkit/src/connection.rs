//! The connection to the agent. One thread owns the client, since the agent serves one client at a time;
//! the interface sends it requests and receives updates through channels.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use protocol::{Client, Error, Event};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const RECONNECT_INTERVAL: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Connecting,
    Connected,
    /// The agent announced a crash since this connection began
    Crashed,
    Disconnected,
}

/// What the interface asks of the agent
#[derive(Debug)]
pub enum Request {
    /// Connect to another console, as `host` or `host:port`
    SetAddress(String),
    ReadMemory {
        address: u32,
        length: u32,
    },
    Restart,
    /// Copy the console's fatal log archive into `directory`
    FetchArchive {
        directory: PathBuf,
    },
}

/// How a fetch of the console's fatal log archive goes
#[derive(Debug, PartialEq, Eq)]
pub enum ArchiveUpdate {
    Progress {
        done: usize,
        total: usize,
    },
    /// `changed` of the `total` files were new or different
    Done {
        changed: usize,
        total: usize,
    },
    Failed(String),
}

/// What the interface hears from the agent
#[derive(Debug, PartialEq, Eq)]
pub enum Update {
    State(State, Option<String>),
    Agent {
        name: String,
        version: u16,
    },
    Crash {
        number: u32,
        text: String,
    },
    Memory {
        address: u32,
        result: Result<Vec<u8>, String>,
    },
    Restarting,
    Archive(ArchiveUpdate),
}

#[derive(Clone)]
pub struct Connection {
    requests: Sender<Request>,
}

impl Connection {
    pub fn start(address: String) -> (Connection, UnboundedReceiver<Update>) {
        let (requests, request_receiver) = mpsc::channel();
        let (update_sender, updates) = unbounded();
        thread::spawn(move || {
            Worker {
                address,
                requests: request_receiver,
                updates: update_sender,
            }
            .run()
        });
        (Connection { requests }, updates)
    }

    pub fn send(&self, request: Request) {
        // The thread only ends with the application
        let _ = self.requests.send(request);
    }
}

/// `host` or `host:port`, with the agent's port when there is none
fn target(address: &str) -> String {
    let address = address.trim();
    match address.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() && port.parse::<u16>().is_ok() => {
            address.to_string()
        }
        _ => format!("{address}:{}", protocol::DEFAULT_PORT),
    }
}

/// How a session ended
enum Ended {
    /// Connect again, now
    AtOnce,
    /// Connect again after a pause
    Lost(String),
    /// The interface is gone
    Quit,
}

struct Worker {
    address: String,
    requests: Receiver<Request>,
    updates: UnboundedSender<Update>,
}

impl Worker {
    fn run(mut self) {
        loop {
            self.send(Update::State(State::Connecting, None));
            let ended = match Client::connect(target(&self.address).as_str(), CONNECT_TIMEOUT) {
                Ok(client) => self.session(client),
                Err(error) => Ended::Lost(error.to_string()),
            };
            match ended {
                Ended::Quit => return,
                Ended::AtOnce => {}
                Ended::Lost(reason) => {
                    self.send(Update::State(State::Disconnected, Some(reason)));
                    if !self.pause() {
                        return;
                    }
                }
            }
        }
    }

    fn send(&self, update: Update) {
        // The interface is gone when this fails, and the next request read ends the thread
        let _ = self.updates.unbounded_send(update);
    }

    /// Waits before the next connection attempt; false when the interface is gone
    fn pause(&mut self) -> bool {
        let until = Instant::now() + RECONNECT_INTERVAL;
        loop {
            match self
                .requests
                .recv_timeout(until.saturating_duration_since(Instant::now()))
            {
                Ok(Request::SetAddress(address)) => {
                    self.address = address;
                    return true;
                }
                Ok(Request::ReadMemory { address, .. }) => self.send(Update::Memory {
                    address,
                    result: Err("not connected".to_string()),
                }),
                Ok(Request::Restart) => {}
                Ok(Request::FetchArchive { .. }) => self.archive(ArchiveUpdate::Failed(
                    "The console is not connected".to_string(),
                )),
                Err(RecvTimeoutError::Timeout) => return true,
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
    }

    fn session(&mut self, mut client: Client) -> Ended {
        match self.open(&mut client) {
            Ok(()) => {}
            Err(error) => return Ended::Lost(error.to_string()),
        }
        loop {
            loop {
                match self.requests.try_recv() {
                    Ok(request) => match self.handle(&mut client, request) {
                        Ok(None) => {}
                        Ok(Some(ended)) => return ended,
                        Err(error) => return Ended::Lost(error.to_string()),
                    },
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return Ended::Quit,
                }
            }
            match client.wait_event(POLL_INTERVAL) {
                Ok(Some(Event::Crash { .. })) => {
                    self.send(Update::State(State::Crashed, None));
                    if let Err(error) = self.report_crash(&mut client) {
                        return Ended::Lost(error.to_string());
                    }
                }
                Ok(None) => {}
                Err(error) => return Ended::Lost(error.to_string()),
            }
        }
    }

    /// Hello, then the last crash
    fn open(&self, client: &mut Client) -> Result<(), Error> {
        let info = client.hello()?;
        self.send(Update::Agent {
            name: info.name,
            version: info.version,
        });
        self.send(Update::State(State::Connected, None));
        self.report_crash(client)
    }

    fn report_crash(&self, client: &mut Client) -> Result<(), Error> {
        let report = client.crash_report()?;
        self.send(Update::Crash {
            number: report.number,
            text: report.text,
        });
        Ok(())
    }

    /// An error ends the session; `Some` ends it on purpose
    fn handle(&mut self, client: &mut Client, request: Request) -> Result<Option<Ended>, Error> {
        match request {
            Request::SetAddress(address) => {
                self.address = address;
                return Ok(Some(Ended::AtOnce));
            }
            Request::ReadMemory { address, length } => {
                let result = match client.read_memory(address, length) {
                    Ok(bytes) => Ok(bytes),
                    Err(
                        error @ (Error::Refused { .. } | Error::Agent(_) | Error::ReadTooLong(_)),
                    ) => Err(error.to_string()),
                    Err(error) => return Err(error),
                };
                self.send(Update::Memory { address, result });
            }
            Request::Restart => {
                client.restart()?;
                self.send(Update::Restarting);
            }
            Request::FetchArchive { directory } => self.fetch_archive(client, &directory)?,
        }
        Ok(None)
    }

    fn archive(&self, update: ArchiveUpdate) {
        self.send(Update::Archive(update));
    }

    /// Reads every file of the archive and keeps those that differ from the copy in `directory`. A refusal of
    /// the agent or a file that cannot be written ends the fetch and not the connection.
    fn fetch_archive(&self, client: &mut Client, directory: &Path) -> Result<(), Error> {
        let soft = |error: &Error| {
            matches!(
                error,
                Error::SystemLog { .. } | Error::LogRefused(_) | Error::NameTooLong(_)
            )
        };
        let names: Vec<String> = match client.list_system_logs() {
            Ok(files) => files
                .into_iter()
                .map(|file| file.name)
                .filter(|name| history::is_archive_name(name))
                .collect(),
            Err(error) if soft(&error) => {
                self.archive(ArchiveUpdate::Failed(error.to_string()));
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let total = names.len();
        let mut changed = 0;
        self.archive(ArchiveUpdate::Progress { done: 0, total });
        for (index, name) in names.iter().enumerate() {
            let bytes = match client.read_system_log(name) {
                Ok(bytes) => bytes,
                Err(error) if soft(&error) => {
                    self.archive(ArchiveUpdate::Failed(format!("{name}, {error}")));
                    return Ok(());
                }
                Err(error) => return Err(error),
            };
            match history::write_archive_file(directory, name, &bytes) {
                Ok(different) => changed += usize::from(different),
                Err(error) => {
                    self.archive(ArchiveUpdate::Failed(format!(
                        "{}, {error}",
                        directory.display()
                    )));
                    return Ok(());
                }
            }
            self.archive(ArchiveUpdate::Progress {
                done: index + 1,
                total,
            });
        }
        self.archive(ArchiveUpdate::Done { changed, total });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;
    use std::net::{SocketAddr, TcpListener, TcpStream};

    use futures::channel::mpsc::TryRecvError;
    use protocol::{Frame, LogFile, LogList, LogRead, MemoryRead, Message, Request as Wire};

    use super::*;

    /// The files the mock agent lists and reads
    const ARCHIVE: [(&str, &[u8]); 2] = [
        ("meta.bin", &[0, 0, 1, 0x3c]),
        ("16.log", b"2026-11-08 21:00:00\nlog text"),
    ];
    /// A file the mock agent can be made to list and then refuse
    const REFUSED: &str = "9.log";

    fn archive_reply(name: &str, offset: u32, length: u32) -> LogRead {
        match ARCHIVE.iter().find(|(known, _)| *known == name) {
            Some((_, bytes)) => LogRead::Data(
                bytes
                    .iter()
                    .skip(offset as usize)
                    .take(length as usize)
                    .copied()
                    .collect(),
            ),
            None => LogRead::Refused,
        }
    }

    fn serve(stream: &mut TcpStream, push_crash: bool, lists_refused: bool) {
        loop {
            let frame = match Frame::read_from(stream) {
                Ok(frame) => frame,
                Err(Error::Io(error)) if error.kind() == ErrorKind::UnexpectedEof => return,
                Err(error) => panic!("{error}"),
            };
            let reply = match Wire::from_frame(&frame).unwrap() {
                Wire::Hello => Message::Hello {
                    version: 1,
                    name: "mock agent".into(),
                },
                Wire::CrashReport => Message::CrashReport {
                    number: u32::from(push_crash),
                    text: "crash text".into(),
                },
                Wire::ReadMemory { address, length } if address < 0x100 => {
                    Message::ReadMemory(MemoryRead::Data(vec![7; length as usize]))
                }
                Wire::ReadMemory { .. } => Message::ReadMemory(MemoryRead::Refused),
                Wire::Restart => Message::Restarting,
                Wire::ListSystemLogs => {
                    let refused = lists_refused.then_some((REFUSED, &[][..]));
                    Message::SystemLogs(LogList::Files(
                        ARCHIVE
                            .iter()
                            .copied()
                            .chain(refused)
                            .map(|(name, bytes)| LogFile {
                                name: name.into(),
                                size: bytes.len() as u32,
                                created: 0,
                                modified: 0,
                            })
                            .collect(),
                    ))
                }
                Wire::ReadSystemLog {
                    offset,
                    length,
                    name,
                } => Message::SystemLog(archive_reply(&name, offset, length)),
            };
            reply.to_frame().write_to(stream).unwrap();
            if push_crash && matches!(reply, Message::CrashReport { .. }) {
                Message::Crash { number: 1 }
                    .to_frame()
                    .write_to(stream)
                    .unwrap();
            }
        }
    }

    fn mock_agent(push_crash: bool, dropped_connections: usize) -> SocketAddr {
        mock_agent_with(push_crash, dropped_connections, false)
    }

    fn mock_agent_with(
        push_crash: bool,
        dropped_connections: usize,
        lists_refused: bool,
    ) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            for _ in 0..dropped_connections {
                drop(listener.accept().unwrap());
            }
            serve(&mut listener.accept().unwrap().0, push_crash, lists_refused);
        });
        address
    }

    fn next(updates: &mut UnboundedReceiver<Update>) -> Update {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match updates.try_recv() {
                Ok(update) => return update,
                Err(TryRecvError::Closed) => panic!("the connection thread ended"),
                Err(TryRecvError::Empty) => {
                    assert!(Instant::now() < deadline, "no update came");
                    thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }

    fn connect_to(address: SocketAddr) -> (Connection, UnboundedReceiver<Update>) {
        let (connection, mut updates) = Connection::start(address.to_string());
        assert_eq!(next(&mut updates), Update::State(State::Connecting, None));
        (connection, updates)
    }

    #[test]
    fn a_connection_starts_with_hello_and_the_last_crash() {
        let (_connection, mut updates) = connect_to(mock_agent(false, 0));
        assert_eq!(
            next(&mut updates),
            Update::Agent {
                name: "mock agent".into(),
                version: 1
            }
        );
        assert_eq!(next(&mut updates), Update::State(State::Connected, None));
        assert_eq!(
            next(&mut updates),
            Update::Crash {
                number: 0,
                text: "crash text".into()
            }
        );
    }

    #[test]
    fn reads_are_answered_and_refusals_are_messages() {
        let (connection, mut updates) = connect_to(mock_agent(false, 0));
        for _ in 0..3 {
            next(&mut updates);
        }
        connection.send(Request::ReadMemory {
            address: 0x10,
            length: 4,
        });
        assert_eq!(
            next(&mut updates),
            Update::Memory {
                address: 0x10,
                result: Ok(vec![7; 4])
            }
        );
        connection.send(Request::ReadMemory {
            address: 0x200,
            length: 4,
        });
        let Update::Memory { address, result } = next(&mut updates) else {
            panic!("not a memory update");
        };
        assert_eq!(address, 0x200);
        assert!(result.unwrap_err().contains("0x00000200"));
    }

    fn scratch_directory(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("toolkit-archive-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        path
    }

    /// The updates of one fetch, up to its end
    fn fetch(
        connection: &Connection,
        updates: &mut UnboundedReceiver<Update>,
        directory: &Path,
    ) -> Vec<ArchiveUpdate> {
        connection.send(Request::FetchArchive {
            directory: directory.to_path_buf(),
        });
        let mut seen = Vec::new();
        loop {
            let Update::Archive(update) = next(updates) else {
                panic!("not an archive update");
            };
            let ended = !matches!(update, ArchiveUpdate::Progress { .. });
            seen.push(update);
            if ended {
                return seen;
            }
        }
    }

    #[test]
    fn a_fetch_reports_progress_and_changes_only_what_differs() {
        let directory = scratch_directory("fetch");
        let (connection, mut updates) = connect_to(mock_agent(false, 0));
        for _ in 0..3 {
            next(&mut updates);
        }
        let progress = |done| ArchiveUpdate::Progress { done, total: 2 };
        assert_eq!(
            fetch(&connection, &mut updates, &directory),
            [
                progress(0),
                progress(1),
                progress(2),
                ArchiveUpdate::Done {
                    changed: 2,
                    total: 2
                }
            ]
        );
        assert_eq!(
            std::fs::read(directory.join("meta.bin")).unwrap(),
            [0, 0, 1, 0x3c]
        );
        assert_eq!(
            fetch(&connection, &mut updates, &directory).last(),
            Some(&ArchiveUpdate::Done {
                changed: 0,
                total: 2
            })
        );
        std::fs::write(directory.join("16.log"), "old").unwrap();
        assert_eq!(
            fetch(&connection, &mut updates, &directory).last(),
            Some(&ArchiveUpdate::Done {
                changed: 1,
                total: 2
            })
        );
        assert_eq!(
            std::fs::read_to_string(directory.join("16.log")).unwrap(),
            "2026-11-08 21:00:00\nlog text"
        );
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_file_the_agent_refuses_ends_the_fetch_and_not_the_connection() {
        let directory = scratch_directory("refused");
        let (connection, mut updates) = connect_to(mock_agent_with(false, 0, true));
        for _ in 0..3 {
            next(&mut updates);
        }
        let Some(ArchiveUpdate::Failed(reason)) =
            fetch(&connection, &mut updates, &directory).pop()
        else {
            panic!("the refused file did not end the fetch");
        };
        assert!(reason.starts_with("9.log"));
        assert!(directory.join("16.log").exists());
        assert!(!directory.join(REFUSED).exists());

        connection.send(Request::ReadMemory {
            address: 0x10,
            length: 1,
        });
        assert!(matches!(next(&mut updates), Update::Memory { .. }));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_fetch_that_cannot_write_says_so() {
        let directory = scratch_directory("unwritable");
        std::fs::write(&directory, "a file where the directory should be").unwrap();
        let (connection, mut updates) = connect_to(mock_agent(false, 0));
        for _ in 0..3 {
            next(&mut updates);
        }
        let Some(ArchiveUpdate::Failed(_)) = fetch(&connection, &mut updates, &directory).pop()
        else {
            panic!("a failed write did not end the fetch");
        };
        let _ = std::fs::remove_file(&directory);
    }

    #[test]
    fn a_pushed_crash_is_reported_and_read() {
        let (_connection, mut updates) = connect_to(mock_agent(true, 0));
        for _ in 0..3 {
            next(&mut updates);
        }
        assert_eq!(next(&mut updates), Update::State(State::Crashed, None));
        assert_eq!(
            next(&mut updates),
            Update::Crash {
                number: 1,
                text: "crash text".into()
            }
        );
    }

    #[test]
    fn a_lost_connection_is_made_again() {
        let (_connection, mut updates) = connect_to(mock_agent(false, 1));
        assert!(matches!(
            next(&mut updates),
            Update::State(State::Disconnected, Some(_))
        ));
        assert_eq!(next(&mut updates), Update::State(State::Connecting, None));
        assert!(matches!(next(&mut updates), Update::Agent { .. }));
    }

    #[test]
    fn a_read_without_a_connection_is_answered() {
        let unused = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = unused.local_addr().unwrap();
        drop(unused);
        let (connection, mut updates) = connect_to(address);
        assert!(matches!(
            next(&mut updates),
            Update::State(State::Disconnected, Some(_))
        ));
        connection.send(Request::ReadMemory {
            address: 0x10,
            length: 4,
        });
        assert_eq!(
            next(&mut updates),
            Update::Memory {
                address: 0x10,
                result: Err("not connected".into())
            }
        );
    }

    #[test]
    fn target_adds_the_agents_port() {
        assert_eq!(target("192.168.1.20"), "192.168.1.20:7970");
        assert_eq!(target(" wiiu "), "wiiu:7970");
        assert_eq!(target("wiiu:99"), "wiiu:99");
    }
}
