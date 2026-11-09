//! The connection to the agent. One thread owns the client, since the agent serves one client at a time;
//! the interface sends it requests and receives updates through channels.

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
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;
    use std::net::{SocketAddr, TcpListener, TcpStream};

    use futures::channel::mpsc::TryRecvError;
    use protocol::{Frame, MemoryRead, Message, Request as Wire};

    use super::*;

    fn serve(stream: &mut TcpStream, push_crash: bool) {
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
                other => panic!("the toolkit does not send {other:?}"),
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
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            for _ in 0..dropped_connections {
                drop(listener.accept().unwrap());
            }
            serve(&mut listener.accept().unwrap().0, push_crash);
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
