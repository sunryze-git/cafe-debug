//! The connection to the agent. One thread owns the client, since the agent serves one client at a time;
//! the interface sends it requests and receives updates through channels.

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use protocol::{Client, Error, Event, MAX_SD_WRITE};

use crate::agent_settings::{self, AgentSettings, Feature};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const RECONNECT_INTERVAL: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const LED_POLL_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Connecting,
    Connected,
    /// The agent announced a crash since this connection began
    Crashed,
    Disconnected,
    /// The user explicitly stopped automatic connection attempts.
    Paused,
}

/// What the interface asks of the agent
#[derive(Debug)]
pub enum Request {
    /// Connect to another console, as `host` or `host:port`
    SetAddress(String),
    ReadMemory {
        id: u64,
        address: u32,
        length: u32,
    },
    ListSd {
        id: u64,
        path: String,
        offset: u32,
    },
    DownloadSd {
        path: String,
        destination: PathBuf,
        cancel: Arc<AtomicBool>,
    },
    /// Copy a file of the PC to `path` on the SD card, replacing what is there
    UploadSd {
        source: PathBuf,
        path: String,
        cancel: Arc<AtomicBool>,
    },
    ChangeSd(SdChange),
    /// Read agent.cfg, optionally changing one setting.
    AgentSettings(Option<(Feature, bool)>),
    ReadBsp {
        id: u64,
        attribute: protocol::BspAttribute,
    },
    PulseLed {
        id: u64,
        color: u32,
        duration_ms: u32,
    },
    /// End the LED request with this ticket early and put the original value back
    RestoreLed {
        id: u64,
        ticket: u32,
    },
    BspLedStatus {
        id: u64,
    },
    CpuTimes {
        id: u64,
    },
    RefreshDiagnostics,
    Disconnect,
    Reconnect,
    Restart,
    ForceRestart,
    PowerOff,
    /// Copy the console's fatal log archive into `directory`
    FetchArchive {
        directory: PathBuf,
    },
}

/// A change of the SD card that takes one request
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SdChange {
    MakeDirectory {
        path: String,
    },
    Rename {
        from: String,
        to: String,
    },
    /// A file or an empty folder
    Remove {
        path: String,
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
        id: u64,
        address: u32,
        result: Result<Vec<u8>, String>,
    },
    Regions(Result<Vec<protocol::MemoryRegion>, String>),
    Led(Result<protocol::LedStatus, String>),
    SdList {
        id: u64,
        result: Result<protocol::SdList, String>,
    },
    SdDownload(Result<(u64, bool), String>),
    SdUpload(Result<(u64, bool), String>),
    SdChange(Result<(), String>),
    AgentSettings(Result<AgentSettings, String>),
    BspRead {
        id: u64,
        attribute: protocol::BspAttribute,
        result: Result<Vec<u8>, String>,
    },
    BspPulse {
        id: u64,
        result: Result<u32, String>,
    },
    BspRestore {
        id: u64,
        result: Result<(), String>,
    },
    BspLedStatus {
        id: u64,
        result: Result<protocol::BspLedStatus, String>,
    },
    CpuTimes {
        id: u64,
        /// When the reply arrived; the agent has no clock of its own to offer
        received: Instant,
        result: Result<[protocol::CpuCoreTime; protocol::CPU_CORES], String>,
    },
    Restarting,
    /// The agent does not know the request, and the console keeps running
    ForceRestartUnsupported,
    PoweringOff,
    Archive(ArchiveUpdate),
}

#[derive(Debug, PartialEq, Eq)]
pub struct TaggedUpdate {
    pub generation: u64,
    pub update: Update,
}

struct Envelope {
    generation: u64,
    request: Request,
}

#[derive(Clone)]
pub struct Connection {
    requests: Sender<Envelope>,
    generation: Arc<AtomicU64>,
    send_lock: Arc<Mutex<()>>,
}

impl Connection {
    #[cfg(test)]
    pub fn start(address: String) -> (Connection, UnboundedReceiver<TaggedUpdate>) {
        Self::start_with_state(address, false)
    }

    pub fn start_paused(address: String) -> (Connection, UnboundedReceiver<TaggedUpdate>) {
        Self::start_with_state(address, true)
    }

    fn start_with_state(
        address: String,
        start_paused: bool,
    ) -> (Connection, UnboundedReceiver<TaggedUpdate>) {
        let (requests, request_receiver) = mpsc::channel();
        let (update_sender, updates) = unbounded();
        let generation = Arc::new(AtomicU64::new(0));
        thread::spawn(move || {
            Worker {
                address,
                requests: request_receiver,
                updates: update_sender,
                start_paused,
                generation: 0,
            }
            .run()
        });

        (
            Connection {
                requests,
                generation,
                send_lock: Arc::new(Mutex::new(())),
            },
            updates,
        )
    }

    pub fn send(&self, request: Request) {
        let _lock = self
            .send_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let generation = if matches!(
            &request,
            Request::SetAddress(_) | Request::Disconnect | Request::Reconnect
        ) {
            self.generation.fetch_add(1, Ordering::AcqRel) + 1
        } else {
            self.generation.load(Ordering::Acquire)
        };

        let _ = self.requests.send(Envelope {
            generation,
            request,
        });
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }
}

/// `host` or `host:port`, with the agent's port when there is none
fn sd_write_error(error: &Error) -> String {
    if matches!(error, Error::Agent(protocol::ErrorCode::UnknownType)) {
        "The agent is too old to change the SD card. Update it from Dashboard".into()
    } else {
        error.to_string()
    }
}

fn target(address: &str) -> String {
    let address = address.trim();
    if address.parse::<SocketAddr>().is_ok() {
        return address.to_string();
    }

    if let Ok(IpAddr::V6(_)) = address.parse::<IpAddr>() {
        return format!("[{address}]:{}", protocol::DEFAULT_PORT);
    }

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
    Paused,
    /// The interface is gone
    Quit,
}

struct Worker {
    address: String,
    requests: Receiver<Envelope>,
    updates: UnboundedSender<TaggedUpdate>,
    start_paused: bool,
    generation: u64,
}

impl Worker {
    fn run(mut self) {
        if self.start_paused {
            self.send(Update::State(State::Paused, None));
            if !self.wait_for_reconnect() {
                return;
            }
        }

        loop {
            if self.updates.is_closed() {
                return;
            }

            self.send(Update::State(State::Connecting, None));

            let ended = match Client::connect(target(&self.address).as_str(), CONNECT_TIMEOUT) {
                Ok(client) => self.session(client),
                Err(error) => Ended::Lost(error.to_string()),
            };

            match ended {
                Ended::Quit => return,
                Ended::Paused => {
                    self.send(Update::State(State::Paused, None));
                    if !self.wait_for_reconnect() {
                        return;
                    }
                }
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
        let _ = self.updates.unbounded_send(TaggedUpdate {
            generation: self.generation,
            update,
        });
    }

    fn wait_for_reconnect(&mut self) -> bool {
        loop {
            if self.updates.is_closed() {
                return false;
            }

            match self.requests.recv_timeout(POLL_INTERVAL) {
                Ok(Envelope {
                    generation,
                    request: Request::Reconnect,
                }) => {
                    self.generation = generation;
                    return true;
                }
                Ok(Envelope {
                    generation,
                    request: Request::SetAddress(address),
                }) => {
                    self.generation = generation;
                    self.address = address;
                    return true;
                }
                Ok(Envelope {
                    generation: _,
                    request: Request::ReadMemory { id, address, .. },
                }) => self.send(Update::Memory {
                    id,
                    address,
                    result: Err("not connected".to_string()),
                }),
                Ok(Envelope {
                    request: Request::FetchArchive { .. },
                    ..
                }) => self.archive(ArchiveUpdate::Failed(
                    "The console is not connected".to_string(),
                )),
                Ok(Envelope {
                    generation,
                    request: Request::Disconnect,
                }) => {
                    self.generation = generation;
                    self.send(Update::State(State::Paused, None));
                }
                Ok(Envelope {
                    request: Request::ListSd { id, .. },
                    ..
                }) => self.send(Update::SdList {
                    id,
                    result: Err("The console is not connected".into()),
                }),
                Ok(Envelope {
                    request: Request::DownloadSd { .. },
                    ..
                }) => self.send(Update::SdDownload(Err(
                    "The console is not connected".into()
                ))),
                Ok(Envelope {
                    request: Request::UploadSd { .. },
                    ..
                }) => self.send(Update::SdUpload(Err("The console is not connected".into()))),
                Ok(Envelope {
                    request: Request::AgentSettings(_),
                    ..
                }) => self.send(Update::AgentSettings(Err(
                    "The console is not connected".into()
                ))),
                Ok(Envelope {
                    request: Request::ChangeSd(_),
                    ..
                }) => self.send(Update::SdChange(Err("The console is not connected".into()))),
                Ok(Envelope {
                    request: Request::ReadBsp { id, attribute },
                    ..
                }) => self.send(Update::BspRead {
                    id,
                    attribute,
                    result: Err("The console is not connected".into()),
                }),
                Ok(Envelope {
                    request: Request::PulseLed { id, .. },
                    ..
                }) => self.send(Update::BspPulse {
                    id,
                    result: Err("The console is not connected".into()),
                }),
                Ok(Envelope {
                    request: Request::RestoreLed { id, .. },
                    ..
                }) => self.send(Update::BspRestore {
                    id,
                    result: Err("The console is not connected".into()),
                }),
                Ok(Envelope {
                    request: Request::BspLedStatus { id },
                    ..
                }) => self.send(Update::BspLedStatus {
                    id,
                    result: Err("The console is not connected".into()),
                }),
                Ok(Envelope {
                    request: Request::CpuTimes { id },
                    ..
                }) => self.send(Update::CpuTimes {
                    id,
                    received: Instant::now(),
                    result: Err("The console is not connected".into()),
                }),
                Ok(Envelope {
                    request:
                        Request::Restart
                        | Request::ForceRestart
                        | Request::PowerOff
                        | Request::RefreshDiagnostics,
                    ..
                }) => {}
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
    }

    /// Waits before the next connection attempt; false when the interface is gone
    fn pause(&mut self) -> bool {
        let until = Instant::now() + RECONNECT_INTERVAL;
        loop {
            if self.updates.is_closed() {
                return false;
            }

            match self.requests.recv_timeout(
                until
                    .saturating_duration_since(Instant::now())
                    .min(POLL_INTERVAL),
            ) {
                Ok(Envelope {
                    generation,
                    request: Request::SetAddress(address),
                }) => {
                    self.generation = generation;
                    self.address = address;
                    return true;
                }
                Ok(Envelope {
                    request: Request::ReadMemory { id, address, .. },
                    ..
                }) => self.send(Update::Memory {
                    id,
                    address,
                    result: Err("not connected".to_string()),
                }),
                Ok(Envelope {
                    request: Request::ListSd { id, .. },
                    ..
                }) => self.send(Update::SdList {
                    id,
                    result: Err("The console is not connected".into()),
                }),
                Ok(Envelope {
                    request: Request::DownloadSd { .. },
                    ..
                }) => self.send(Update::SdDownload(Err(
                    "The console is not connected".into()
                ))),
                Ok(Envelope {
                    request: Request::UploadSd { .. },
                    ..
                }) => self.send(Update::SdUpload(Err("The console is not connected".into()))),
                Ok(Envelope {
                    request: Request::AgentSettings(_),
                    ..
                }) => self.send(Update::AgentSettings(Err(
                    "The console is not connected".into()
                ))),
                Ok(Envelope {
                    request: Request::ChangeSd(_),
                    ..
                }) => self.send(Update::SdChange(Err("The console is not connected".into()))),
                Ok(Envelope {
                    request: Request::ReadBsp { id, attribute },
                    ..
                }) => self.send(Update::BspRead {
                    id,
                    attribute,
                    result: Err("The console is not connected".into()),
                }),
                Ok(Envelope {
                    request: Request::PulseLed { id, .. },
                    ..
                }) => self.send(Update::BspPulse {
                    id,
                    result: Err("The console is not connected".into()),
                }),
                Ok(Envelope {
                    request: Request::RestoreLed { id, .. },
                    ..
                }) => self.send(Update::BspRestore {
                    id,
                    result: Err("The console is not connected".into()),
                }),
                Ok(Envelope {
                    request: Request::BspLedStatus { id },
                    ..
                }) => self.send(Update::BspLedStatus {
                    id,
                    result: Err("The console is not connected".into()),
                }),
                Ok(Envelope {
                    request: Request::CpuTimes { id },
                    ..
                }) => self.send(Update::CpuTimes {
                    id,
                    received: Instant::now(),
                    result: Err("The console is not connected".into()),
                }),
                Ok(Envelope {
                    request:
                        Request::Restart
                        | Request::ForceRestart
                        | Request::PowerOff
                        | Request::RefreshDiagnostics,
                    ..
                }) => {}
                Ok(Envelope {
                    generation,
                    request: Request::Disconnect,
                }) => {
                    self.generation = generation;
                    self.send(Update::State(State::Paused, None));
                    return self.wait_for_reconnect();
                }
                Ok(Envelope {
                    generation,
                    request: Request::Reconnect,
                }) => {
                    self.generation = generation;
                    return true;
                }
                Ok(Envelope {
                    request: Request::FetchArchive { .. },
                    ..
                }) => self.archive(ArchiveUpdate::Failed(
                    "The console is not connected".to_string(),
                )),
                Err(RecvTimeoutError::Timeout) if Instant::now() >= until => return true,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
    }

    fn session(&mut self, mut client: Client) -> Ended {
        let mut led_poll;
        let mut poll_led = match self.open(&mut client) {
            Ok(poll_led) => poll_led,
            Err(error) => return Ended::Lost(error.to_string()),
        };

        led_poll = Instant::now() + LED_POLL_INTERVAL;

        loop {
            if self.updates.is_closed() {
                return Ended::Quit;
            }

            loop {
                match self.requests.try_recv() {
                    Ok(Envelope {
                        generation,
                        request: Request::Disconnect,
                    }) => {
                        self.generation = generation;
                        return Ended::Paused;
                    }
                    Ok(Envelope {
                        generation,
                        request: Request::Reconnect,
                    }) => {
                        self.generation = generation;
                        return Ended::AtOnce;
                    }
                    Ok(Envelope {
                        generation,
                        request: Request::SetAddress(address),
                    }) => {
                        self.generation = generation;
                        self.address = address;
                        return Ended::AtOnce;
                    }
                    Ok(Envelope {
                        generation,
                        request: Request::RefreshDiagnostics,
                    }) => {
                        self.generation = generation;
                        self.refresh_regions(&mut client);
                        poll_led = self.refresh_led(&mut client);
                        led_poll = Instant::now() + LED_POLL_INTERVAL;
                    }
                    Ok(Envelope {
                        generation,
                        request,
                    }) => match self.handle(&mut client, generation, request) {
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

            if poll_led && Instant::now() >= led_poll {
                poll_led = self.refresh_led(&mut client);
                led_poll = Instant::now() + LED_POLL_INTERVAL;
            }
        }
    }

    /// Hello, then the last crash
    fn open(&self, client: &mut Client) -> Result<bool, Error> {
        let info = client.hello()?;
        self.send(Update::Agent {
            name: info.name,
            version: info.version,
        });

        self.send(Update::State(State::Connected, None));
        self.refresh_regions(client);
        let poll_led = self.refresh_led(client);

        let report = client.crash_report()?;
        let crashed = report.number > 0;
        self.send(Update::Crash {
            number: report.number,
            text: report.text,
        });

        if crashed {
            self.send(Update::State(State::Crashed, None));
        }

        Ok(poll_led)
    }

    fn refresh_regions(&self, client: &mut Client) {
        let result = client.memory_regions().map_err(|error| error.to_string());
        self.send(Update::Regions(result));
    }

    /// Returns whether periodic polling should continue.
    fn refresh_led(&self, client: &mut Client) -> bool {
        let status = client.led_status();
        let unsupported = matches!(&status, Err(Error::Agent(protocol::ErrorCode::UnknownType)));
        let result = status.map_err(|error| error.to_string());
        self.send(Update::Led(result));
        !unsupported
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
    fn handle(
        &mut self,
        client: &mut Client,
        generation: u64,
        request: Request,
    ) -> Result<Option<Ended>, Error> {
        match request {
            Request::ReadMemory {
                id,
                address,
                length,
            } => {
                let result = match client.read_memory(address, length) {
                    Ok(bytes) => Ok(bytes),
                    Err(
                        error @ (Error::Refused { .. } | Error::Agent(_) | Error::ReadTooLong(_)),
                    ) => Err(error.to_string()),
                    Err(error) => return Err(error),
                };
                self.generation = generation;
                self.send(Update::Memory {
                    id,
                    address,
                    result,
                });
            }
            Request::ListSd { id, path, offset } => {
                self.generation = generation;
                let result = client.list_sd(&path, offset);
                self.send(Update::SdList {
                    id,
                    result: result
                        .as_ref()
                        .map(Clone::clone)
                        .map_err(ToString::to_string),
                });

                match result {
                    Ok(_) | Err(Error::SdPathRefused(_) | Error::Agent(_)) => {}
                    Err(error) => return Err(error),
                }
            }
            Request::DownloadSd {
                path,
                destination,
                cancel,
            } => {
                self.generation = generation;
                let result = self.download_sd(client, &path, &destination, &cancel);
                client.set_deadline(None);
                self.send(Update::SdDownload(result.map(|bytes| (bytes, true))));
                // A failed transfer may have consumed only part of a frame.
                return Ok(Some(Ended::AtOnce));
            }
            Request::UploadSd {
                source,
                path,
                cancel,
            } => {
                self.generation = generation;
                let result = self.upload_sd(client, &source, &path, &cancel);
                client.set_deadline(None);
                let failed = result.is_err();
                self.send(Update::SdUpload(result.map(|bytes| (bytes, true))));
                // A failed transfer may have consumed only part of a frame.
                if failed {
                    return Ok(Some(Ended::AtOnce));
                }
            }
            Request::AgentSettings(change) => {
                self.generation = generation;
                let result = match agent_settings::edit(client, change) {
                    Ok(result) => result,
                    Err(error @ Error::Agent(_)) => Err(sd_write_error(&error)),
                    Err(error) => return Err(error),
                };
                self.send(Update::AgentSettings(result));
            }
            Request::ChangeSd(change) => {
                self.generation = generation;
                let status = match &change {
                    SdChange::MakeDirectory { path } => client.make_sd_directory(path),
                    SdChange::Rename { from, to } => client.rename_sd(from, to),
                    SdChange::Remove { path } => client.remove_sd(path),
                };
                self.send(Update::SdChange(match &status {
                    Ok(protocol::SdStatus::Done) => Ok(()),
                    Ok(protocol::SdStatus::Refused) => {
                        Err("The agent refused this change of the SD card".into())
                    }
                    Ok(protocol::SdStatus::Failed(status)) => {
                        Err(format!("Filesystem status 0x{status:08x}"))
                    }
                    Err(error) => Err(sd_write_error(error)),
                }));
                match status {
                    Ok(_) | Err(Error::SdPathRefused(_) | Error::Agent(_)) => {}
                    Err(error) => return Err(error),
                }
            }
            Request::ReadBsp { id, attribute } => {
                self.generation = generation;
                client.set_deadline(Some(Instant::now() + Duration::from_secs(3)));
                let result = client.read_bsp(attribute);
                client.set_deadline(None);
                self.send(Update::BspRead {
                    id,
                    attribute,
                    result: result
                        .as_ref()
                        .map(Clone::clone)
                        .map_err(ToString::to_string),
                });

                if let Err(error @ Error::Io(_)) = result {
                    return Err(error);
                }
            }
            Request::PulseLed {
                id,
                color,
                duration_ms,
            } => {
                self.generation = generation;
                client.set_deadline(Some(Instant::now() + Duration::from_secs(3)));
                let result = client.pulse_led(color, duration_ms);
                client.set_deadline(None);
                self.send(Update::BspPulse {
                    id,
                    result: result.as_ref().copied().map_err(ToString::to_string),
                });

                if let Err(error @ Error::Io(_)) = result {
                    return Err(error);
                }
            }
            Request::RestoreLed { id, ticket } => {
                self.generation = generation;
                client.set_deadline(Some(Instant::now() + Duration::from_secs(3)));
                let result = client.restore_led(ticket);
                client.set_deadline(None);
                self.send(Update::BspRestore {
                    id,
                    result: result.as_ref().copied().map_err(ToString::to_string),
                });

                if let Err(error @ Error::Io(_)) = result {
                    return Err(error);
                }
            }
            Request::BspLedStatus { id } => {
                self.generation = generation;
                client.set_deadline(Some(Instant::now() + Duration::from_secs(3)));
                let result = client.bsp_led_status();
                client.set_deadline(None);
                self.send(Update::BspLedStatus {
                    id,
                    result: result
                        .as_ref()
                        .map(Clone::clone)
                        .map_err(ToString::to_string),
                });

                if let Err(error @ Error::Io(_)) = result {
                    return Err(error);
                }
            }
            Request::CpuTimes { id } => {
                self.generation = generation;
                client.set_deadline(Some(Instant::now() + Duration::from_secs(3)));
                let result = client.cpu_times();
                let received = Instant::now();
                client.set_deadline(None);
                self.send(Update::CpuTimes {
                    id,
                    received,
                    result: result.as_ref().copied().map_err(ToString::to_string),
                });

                if let Err(error @ Error::Io(_)) = result {
                    return Err(error);
                }
            }
            Request::PowerOff => {
                client.power_off()?;
                self.generation = generation;
                self.send(Update::PoweringOff);
                return Ok(Some(Ended::Paused));
            }
            Request::Restart => {
                client.restart()?;
                self.generation = generation;
                self.send(Update::Restarting);
            }
            Request::ForceRestart => {
                let result = client.force_restart();
                self.generation = generation;
                match result {
                    Ok(()) => self.send(Update::Restarting),
                    Err(Error::Agent(protocol::ErrorCode::UnknownType)) => {
                        self.send(Update::ForceRestartUnsupported)
                    }
                    Err(error) => return Err(error),
                }
            }
            Request::FetchArchive { directory } => self.fetch_archive(client, &directory)?,
            Request::SetAddress(_)
            | Request::RefreshDiagnostics
            | Request::Disconnect
            | Request::Reconnect => unreachable!(),
        }

        Ok(None)
    }

    fn download_sd(
        &self,
        client: &mut Client,
        path: &str,
        destination: &Path,
        cancel: &AtomicBool,
    ) -> Result<u64, String> {
        use std::io::Write;
        if cancel.load(Ordering::Acquire) {
            return Err("Download cancelled".into());
        }

        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)
            .map_err(|error| format!("Cannot create {}. {error}", destination.display()))?;
        let mut offset = 0u32;
        let mut size = None;
        let mut progress = Instant::now();

        loop {
            if cancel.load(Ordering::Acquire) {
                return Err(format!(
                    "Download cancelled. {offset} partial bytes kept at {}",
                    destination.display()
                ));
            }

            client.set_deadline(Some(Instant::now() + Duration::from_secs(10)));
            match client
                .read_sd(path, offset, protocol::MAX_READ)
                .map_err(|error| format!("Download incomplete at {offset} bytes. {error}"))?
            {
                protocol::SdRead::Data { size: total, bytes } => {
                    if size.is_some_and(|previous| previous != total) {
                        return Err("File size changed during download. Partial file kept".into());
                    }
                    size = Some(total);

                    let next = offset
                        .checked_add(bytes.len() as u32)
                        .ok_or("File offset overflow")?;
                    if next > total || (bytes.is_empty() && next < total) {
                        return Err("Invalid file length from agent. Partial file kept".into());
                    }

                    file.write_all(&bytes)
                        .map_err(|error| format!("Cannot save download. {error}"))?;
                    offset = next;

                    if progress.elapsed() >= Duration::from_millis(100) {
                        self.send(Update::SdDownload(Ok((u64::from(offset), false))));
                        progress = Instant::now();
                    }

                    if offset == total {
                        file.sync_all()
                            .map_err(|error| format!("Cannot flush download. {error}"))?;
                        return Ok(u64::from(offset));
                    }
                }
                protocol::SdRead::Refused => return Err("The agent refused this SD path".into()),
                protocol::SdRead::Failed(status) => {
                    return Err(format!("Download incomplete. Agent status 0x{status:08x}"));
                }
            }
        }
    }

    fn upload_sd(
        &self,
        client: &mut Client,
        source: &Path,
        path: &str,
        cancel: &AtomicBool,
    ) -> Result<u64, String> {
        use std::io::Read;
        let mut file = std::fs::File::open(source)
            .map_err(|error| format!("Cannot open {}. {error}", source.display()))?;
        let size = file
            .metadata()
            .map_err(|error| format!("Cannot read {}. {error}", source.display()))?
            .len();
        let size = u32::try_from(size)
            .map_err(|_| format!("{} is larger than 4 GiB", source.display()))?;
        let upload = protocol::SdUpload::begin(client, path)?;
        let mut buffer = vec![0; MAX_SD_WRITE as usize];
        let mut offset = 0u32;
        let mut progress = Instant::now();
        loop {
            if cancel.load(Ordering::Acquire) {
                return Err(format!("Upload cancelled after {offset} bytes"));
            }
            let length = (size - offset).min(MAX_SD_WRITE);
            let chunk = &mut buffer[..length as usize];
            file.read_exact(chunk)
                .map_err(|error| format!("Cannot read {}. {error}", source.display()))?;
            client.set_deadline(Some(Instant::now() + Duration::from_secs(10)));
            match client
                .write_sd(upload.temporary(), offset, chunk)
                .map_err(|error| {
                    format!(
                        "Upload incomplete at {offset} bytes. {}",
                        sd_write_error(&error)
                    )
                })? {
                protocol::SdWrite::Written { .. } => {}
                protocol::SdWrite::Refused => {
                    return Err("The agent refused this SD path".into());
                }
                protocol::SdWrite::Failed(status) => {
                    return Err(format!(
                        "Upload incomplete at {offset} bytes. Filesystem status 0x{status:08x}"
                    ));
                }
            }
            offset += length;
            if offset == size {
                break;
            }
            if progress.elapsed() >= Duration::from_millis(100) {
                self.send(Update::SdUpload(Ok((u64::from(offset), false))));
                progress = Instant::now();
            }
        }
        client.set_deadline(None);
        upload.verify(client, &mut file, size, || cancel.load(Ordering::Acquire))?;
        upload.commit(client)?;
        Ok(u64::from(size))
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

    fn serve(stream: &mut TcpStream, push_crash: bool, lists_refused: bool, unsupported: bool) {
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
                Wire::ListSd { .. } | Wire::ReadSd { .. } => {
                    Message::Error(protocol::ErrorCode::UnknownType)
                }
                Wire::ReadBsp { .. }
                | Wire::PulseLed { .. }
                | Wire::RestoreLed { .. }
                | Wire::BspLedStatus
                | Wire::ResetDrh { .. }
                | Wire::SetFanMode { .. }
                | Wire::CpuTimes
                | Wire::WriteMemory { .. }
                | Wire::FindThreads { .. }
                | Wire::WriteSd { .. }
                | Wire::RemoveSd { .. }
                | Wire::RenameSd { .. }
                | Wire::MakeSdDirectory { .. } => Message::Error(protocol::ErrorCode::UnknownType),
                Wire::Restart => Message::Restarting,
                Wire::ForceRestart if unsupported => {
                    Message::Error(protocol::ErrorCode::UnknownType)
                }
                Wire::ForceRestart => Message::ForceRestarting,
                Wire::PowerOff => Message::PoweringOff,
                Wire::MemoryRegions if unsupported => {
                    Message::Error(protocol::ErrorCode::UnknownType)
                }
                Wire::MemoryRegions => Message::MemoryRegions(Vec::new()),
                Wire::LedStatus if unsupported => Message::Error(protocol::ErrorCode::UnknownType),
                Wire::LedStatus => Message::LedStatus(protocol::LedStatus {
                    state: protocol::LedState::Waiting,
                    last_error: 0,
                    transitions: 0,
                    value: 0,
                }),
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

            serve(
                &mut listener.accept().unwrap().0,
                push_crash,
                lists_refused,
                false,
            );
        });

        address
    }

    fn next_tagged(updates: &mut UnboundedReceiver<TaggedUpdate>) -> TaggedUpdate {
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

    fn next(updates: &mut UnboundedReceiver<TaggedUpdate>) -> Update {
        next_tagged(updates).update
    }

    fn connect_to(address: SocketAddr) -> (Connection, UnboundedReceiver<TaggedUpdate>) {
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
        assert_eq!(next(&mut updates), Update::Regions(Ok(Vec::new())));
        assert!(matches!(next(&mut updates), Update::Led(Ok(_))));
        assert_eq!(
            next(&mut updates),
            Update::Crash {
                number: 0,
                text: "crash text".into()
            }
        );
    }

    #[test]
    fn a_force_restart_reports_whether_the_agent_knows_it() {
        for (unsupported, expected) in [
            (false, Update::Restarting),
            (true, Update::ForceRestartUnsupported),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            thread::spawn(move || {
                serve(&mut listener.accept().unwrap().0, false, false, unsupported);
            });

            let (connection, mut updates) = connect_to(address);
            while !matches!(next(&mut updates), Update::Crash { .. }) {}
            connection.send(Request::ForceRestart);
            assert_eq!(next(&mut updates), expected);
        }
    }

    #[test]
    fn unsupported_diagnostics_are_reported_without_dropping_the_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            serve(&mut listener.accept().unwrap().0, false, false, true);
        });

        let (connection, mut updates) = connect_to(address);
        assert!(matches!(next(&mut updates), Update::Agent { .. }));
        assert_eq!(next(&mut updates), Update::State(State::Connected, None));
        assert!(matches!(next(&mut updates), Update::Regions(Err(_))));
        assert!(matches!(next(&mut updates), Update::Led(Err(_))));
        assert!(matches!(
            next(&mut updates),
            Update::Crash { number: 0, .. }
        ));

        connection.send(Request::ReadMemory {
            id: 83,
            address: 0x10,
            length: 1,
        });

        assert_eq!(
            next(&mut updates),
            Update::Memory {
                id: 83,
                address: 0x10,
                result: Ok(vec![7]),
            }
        );
    }

    #[test]
    fn unsupported_agent_settings_leave_the_connection_available() {
        let (connection, mut updates) = connect_to(mock_agent(false, 0));
        for _ in 0..5 {
            next(&mut updates);
        }
        connection.send(Request::AgentSettings(None));
        assert!(
            matches!(next(&mut updates), Update::AgentSettings(Err(error)) if error.contains("Update"))
        );
        connection.send(Request::ReadMemory {
            id: 1,
            address: 0,
            length: 1,
        });
        assert_eq!(
            next(&mut updates),
            Update::Memory {
                id: 1,
                address: 0,
                result: Ok(vec![7])
            }
        );
    }

    #[test]
    fn a_crash_already_present_on_connect_sets_crashed_state() {
        let (_connection, mut updates) = connect_to(mock_agent(true, 0));
        for _ in 0..4 {
            next(&mut updates);
        }

        assert_eq!(
            next(&mut updates),
            Update::Crash {
                number: 1,
                text: "crash text".into(),
            }
        );
        assert_eq!(next(&mut updates), Update::State(State::Crashed, None));
    }

    #[test]
    fn reads_are_answered_and_refusals_are_messages() {
        let (connection, mut updates) = connect_to(mock_agent(false, 0));
        for _ in 0..5 {
            next(&mut updates);
        }

        connection.send(Request::ReadMemory {
            id: 41,
            address: 0x10,
            length: 4,
        });

        assert_eq!(
            next(&mut updates),
            Update::Memory {
                id: 41,
                address: 0x10,
                result: Ok(vec![7; 4])
            }
        );
        connection.send(Request::ReadMemory {
            id: 42,
            address: 0x200,
            length: 4,
        });

        let Update::Memory {
            id,
            address,
            result,
        } = next(&mut updates)
        else {
            panic!("not a memory update");
        };

        assert_eq!(address, 0x200);
        assert_eq!(id, 42);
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
        updates: &mut UnboundedReceiver<TaggedUpdate>,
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

        for _ in 0..5 {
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

        for _ in 0..5 {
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
            id: 44,
            address: 0x10,
            length: 1,
        });

        assert!(matches!(next(&mut updates), Update::Memory { id: 44, .. }));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_fetch_that_cannot_write_says_so() {
        let directory = scratch_directory("unwritable");
        std::fs::write(&directory, "a file where the directory should be").unwrap();
        let (connection, mut updates) = connect_to(mock_agent(false, 0));
        for _ in 0..5 {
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
        assert!(matches!(next(&mut updates), Update::Agent { .. }));
        assert_eq!(next(&mut updates), Update::State(State::Connected, None));
        assert_eq!(next(&mut updates), Update::Regions(Ok(Vec::new())));
        assert!(matches!(next(&mut updates), Update::Led(Ok(_))));
        assert_eq!(
            next(&mut updates),
            Update::Crash {
                number: 1,
                text: "crash text".into(),
            }
        );

        assert_eq!(next(&mut updates), Update::State(State::Crashed, None));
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
            id: 45,
            address: 0x10,
            length: 4,
        });
        assert_eq!(
            next(&mut updates),
            Update::Memory {
                id: 45,
                address: 0x10,
                result: Err("not connected".into())
            }
        );
    }

    #[test]
    fn a_paused_start_does_not_connect_until_reconnected() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let (connection, mut updates) = Connection::start_paused(address.to_string());
        let paused = next_tagged(&mut updates);
        assert_eq!(paused.generation, 0);
        assert_eq!(paused.update, Update::State(State::Paused, None));
        thread::sleep(Duration::from_millis(100));
        assert!(matches!(listener.accept(), Err(error) if error.kind() == ErrorKind::WouldBlock));

        connection.send(Request::Reconnect);
        assert_eq!(connection.generation(), 1);

        let (mut stream, _) = loop {
            match listener.accept() {
                Ok(accepted) => break accepted,
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10))
                }
                Err(error) => panic!("{error}"),
            }
        };

        thread::spawn(move || serve(&mut stream, false, false, false));
        let connecting = next_tagged(&mut updates);
        assert_eq!(connecting.generation, 1);
        assert_eq!(connecting.update, Update::State(State::Connecting, None));
        assert!(matches!(next(&mut updates), Update::Agent { .. }));
    }

    #[test]
    fn disconnect_while_paused_acknowledges_each_generation_without_connecting() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let (connection, mut updates) = Connection::start_paused(address.to_string());
        assert_eq!(
            next_tagged(&mut updates),
            TaggedUpdate {
                generation: 0,
                update: Update::State(State::Paused, None),
            }
        );

        for generation in 1..=2 {
            connection.send(Request::Disconnect);
            assert_eq!(connection.generation(), generation);
            assert_eq!(
                next_tagged(&mut updates),
                TaggedUpdate {
                    generation,
                    update: Update::State(State::Paused, None),
                }
            );
        }
        assert!(matches!(listener.accept(), Err(error) if error.kind() == ErrorKind::WouldBlock));
    }

    #[test]
    fn disconnect_pauses_and_reconnect_resumes_the_session() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            for _ in 0..2 {
                serve(&mut listener.accept().unwrap().0, false, false, false);
            }
        });

        let (connection, mut updates) = connect_to(address);
        for _ in 0..5 {
            next(&mut updates);
        }

        connection.send(Request::Disconnect);
        let paused = next_tagged(&mut updates);
        assert_eq!(paused.generation, 1);
        assert_eq!(paused.update, Update::State(State::Paused, None));

        connection.send(Request::ReadMemory {
            id: 84,
            address: 0x20,
            length: 2,
        });
        assert_eq!(
            next(&mut updates),
            Update::Memory {
                id: 84,
                address: 0x20,
                result: Err("not connected".into()),
            }
        );

        connection.send(Request::Reconnect);
        let connecting = next_tagged(&mut updates);
        assert_eq!(connecting.generation, 2);
        assert_eq!(connecting.update, Update::State(State::Connecting, None));
        assert!(matches!(next(&mut updates), Update::Agent { .. }));
    }

    #[test]
    fn updates_from_the_previous_target_keep_the_old_generation() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (crash_report_seen, wait_for_crash_report) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            loop {
                let frame = Frame::read_from(&mut stream).unwrap();
                let reply = match Wire::from_frame(&frame).unwrap() {
                    Wire::Hello => Message::Hello {
                        version: 1,
                        name: "old agent".into(),
                    },
                    Wire::MemoryRegions => Message::MemoryRegions(Vec::new()),
                    Wire::LedStatus => Message::LedStatus(protocol::LedStatus {
                        state: protocol::LedState::Waiting,
                        last_error: 0,
                        transitions: 0,
                        value: 0,
                    }),
                    Wire::CrashReport => {
                        crash_report_seen.send(()).unwrap();
                        thread::sleep(Duration::from_millis(100));
                        Message::CrashReport {
                            number: 0,
                            text: "no crash".into(),
                        }
                    }
                    _ => panic!("unexpected request"),
                };

                reply.to_frame().write_to(&mut stream).unwrap();
            }
        });

        let (connection, mut updates) = Connection::start(address.to_string());
        let initial = next_tagged(&mut updates);
        assert_eq!(initial.generation, 0);
        assert_eq!(initial.update, Update::State(State::Connecting, None));

        wait_for_crash_report
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        connection.send(Request::SetAddress("127.0.0.1:1".into()));
        assert_eq!(connection.generation(), 1);

        let mut saw_old_update = false;
        loop {
            let update = next_tagged(&mut updates);
            if update.generation == 1 {
                assert_eq!(update.update, Update::State(State::Connecting, None));
                break;
            }

            assert_eq!(update.generation, 0);
            saw_old_update = true;
        }

        assert!(saw_old_update, "the mock agent sent no pre-switch updates");
    }

    fn sd_download_test(
        replies: Vec<protocol::SdRead>,
        existing: bool,
        cancelled: bool,
    ) -> (Result<u64, String>, Vec<u8>) {
        let directory = std::env::temp_dir().join(format!(
            "sd-download-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        let destination = directory.join("file.bin");

        if existing {
            std::fs::write(&destination, b"keep").unwrap();
        }

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            for reply in replies {
                let frame = Frame::read_from(&mut stream).unwrap();
                assert!(matches!(
                    Wire::from_frame(&frame).unwrap(),
                    Wire::ReadSd { .. }
                ));
                Message::SdRead(reply)
                    .to_frame()
                    .write_to(&mut stream)
                    .unwrap();
            }
        });

        let mut client = Client::connect(address, Duration::from_secs(1)).unwrap();
        let (_, requests) = mpsc::channel();
        let (updates, _) = unbounded();
        let worker = Worker {
            address: address.to_string(),
            requests,
            updates,
            start_paused: false,
            generation: 0,
        };

        let result = worker.download_sd(
            &mut client,
            "/vol/external01/file.bin",
            &destination,
            &AtomicBool::new(cancelled),
        );

        drop(client);
        server.join().unwrap();
        (result, std::fs::read(destination).unwrap_or_default())
    }

    fn sd_upload_test(
        content: &[u8],
        statuses: Vec<protocol::SdWrite>,
    ) -> (Result<u64, String>, Vec<(u32, usize)>) {
        let source = std::env::temp_dir().join(format!(
            "sd-upload-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&source, content).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut writes = Vec::new();
            let mut files = std::collections::HashMap::<String, Vec<u8>>::new();
            let mut write_index = 0;
            while let Ok(frame) = Frame::read_from(&mut stream) {
                match protocol::Request::from_frame(&frame).unwrap() {
                    protocol::Request::ReadSd {
                        path,
                        offset,
                        length,
                    } => {
                        let reply = match files.get(&path) {
                            Some(bytes) => Message::SdRead(protocol::SdRead::Data {
                                size: bytes.len() as u32,
                                bytes: bytes[offset as usize..]
                                    .iter()
                                    .copied()
                                    .take(length as usize)
                                    .collect(),
                            }),
                            None => Message::SdRead(protocol::SdRead::Failed(0xfffc_ffe9)),
                        };
                        reply.to_frame().write_to(&mut stream).unwrap();
                    }
                    protocol::Request::WriteSd { path, offset, data } => {
                        writes.push((offset, data.len()));
                        let status = statuses[write_index].clone();
                        write_index += 1;
                        let reply = match status {
                            protocol::SdWrite::Written { .. } => {
                                let file = files.entry(path).or_default();
                                if offset == 0 {
                                    file.clear();
                                }
                                file.extend_from_slice(&data);
                                protocol::SdWrite::Written {
                                    size: offset + data.len() as u32,
                                }
                            }
                            other => other,
                        };
                        Message::SdWrite(reply)
                            .to_frame()
                            .write_to(&mut stream)
                            .unwrap();
                    }
                    protocol::Request::RenameSd { from, to } => {
                        if let Some(file) = files.remove(&from) {
                            files.insert(to, file);
                            Message::SdRename(protocol::SdStatus::Done)
                        } else {
                            Message::SdRename(protocol::SdStatus::Failed(0xfffc_ffe9))
                        }
                        .to_frame()
                        .write_to(&mut stream)
                        .unwrap();
                    }
                    protocol::Request::RemoveSd { path } => {
                        files.remove(&path);
                        Message::SdRemove(protocol::SdStatus::Done)
                            .to_frame()
                            .write_to(&mut stream)
                            .unwrap();
                    }
                    other => panic!("unexpected {other:?}"),
                }
            }
            writes
        });
        let mut client = Client::connect(address, Duration::from_secs(1)).unwrap();
        let (_, requests) = mpsc::channel();
        let (updates, _) = unbounded();
        let worker = Worker {
            address: address.to_string(),
            requests,
            updates,
            start_paused: false,
            generation: 0,
        };
        let result = worker.upload_sd(
            &mut client,
            &source,
            "/vol/external01/file.bin",
            &AtomicBool::new(false),
        );
        drop(client);
        let writes = server.join().unwrap();
        std::fs::remove_file(source).unwrap();
        (result, writes)
    }

    #[test]
    fn sd_upload_sends_consecutive_chunks_and_empty_files() {
        let written = || protocol::SdWrite::Written { size: 0 };
        let (result, writes) = sd_upload_test(
            &vec![7; MAX_SD_WRITE as usize + 5],
            vec![written(), written()],
        );
        assert_eq!(result, Ok(u64::from(MAX_SD_WRITE) + 5));
        assert_eq!(writes, [(0, MAX_SD_WRITE as usize), (MAX_SD_WRITE, 5)]);
        let (result, writes) = sd_upload_test(b"", vec![written()]);
        assert_eq!(result, Ok(0));
        assert_eq!(writes, [(0, 0)]);
    }

    #[test]
    fn sd_upload_reports_refusals_and_file_system_errors() {
        let (result, _) = sd_upload_test(b"data", vec![protocol::SdWrite::Refused]);
        assert_eq!(result, Err("The agent refused this SD path".into()));
        let (result, _) = sd_upload_test(b"data", vec![protocol::SdWrite::Failed(0xfff0)]);
        assert_eq!(
            result,
            Err("Upload incomplete at 0 bytes. Filesystem status 0x0000fff0".into())
        );
    }

    #[test]
    fn sd_download_writes_multiple_chunks_and_empty_files() {
        let first = vec![7; protocol::MAX_READ as usize];
        let size = protocol::MAX_READ + 3;
        let (result, bytes) = sd_download_test(
            vec![
                protocol::SdRead::Data {
                    size,
                    bytes: first.clone(),
                },
                protocol::SdRead::Data {
                    size,
                    bytes: vec![1, 2, 3],
                },
            ],
            false,
            false,
        );
        assert_eq!(result.unwrap(), u64::from(size));
        assert_eq!(bytes, [first, vec![1, 2, 3]].concat());

        let (result, bytes) = sd_download_test(
            vec![protocol::SdRead::Data {
                size: 0,
                bytes: vec![],
            }],
            false,
            false,
        );
        assert_eq!(result.unwrap(), 0);
        assert!(bytes.is_empty());
    }

    #[test]
    fn sd_download_preserves_existing_files_and_honors_cancellation() {
        let (result, bytes) = sd_download_test(vec![], true, false);
        assert!(result.is_err());
        assert_eq!(bytes, b"keep");
        let (result, bytes) = sd_download_test(vec![], false, true);
        assert!(result.unwrap_err().contains("cancelled"));
        assert!(bytes.is_empty());
    }

    #[test]
    fn sd_download_rejects_changed_size_and_premature_eof() {
        let (result, bytes) = sd_download_test(
            vec![
                protocol::SdRead::Data {
                    size: protocol::MAX_READ + 3,
                    bytes: vec![1; protocol::MAX_READ as usize],
                },
                protocol::SdRead::Data {
                    size: protocol::MAX_READ + 2,
                    bytes: vec![2; 2],
                },
            ],
            false,
            false,
        );
        assert!(result.unwrap_err().contains("size changed"));
        assert_eq!(bytes, vec![1; protocol::MAX_READ as usize]);

        let (result, _) = sd_download_test(
            vec![protocol::SdRead::Data {
                size: 3,
                bytes: vec![],
            }],
            false,
            false,
        );
        assert!(result.is_err());
    }

    #[test]
    fn target_adds_the_agents_port() {
        assert_eq!(target("192.168.1.20"), "192.168.1.20:7970");
        assert_eq!(target(" wiiu "), "wiiu:7970");
        assert_eq!(target("wiiu:99"), "wiiu:99");
        assert_eq!(target("::1"), "[::1]:7970");
        assert_eq!(target("[::1]:99"), "[::1]:99");
    }
}
