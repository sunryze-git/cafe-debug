use std::io;
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use history::Recorder;
use logs::{Capture, Config, Paths, Ports, Sink};

pub struct LogService {
    capture: Mutex<Option<Capture>>,
    generation: AtomicU64,
    sink: Arc<dyn Fn(u64, logs::Event) + Send + Sync>,
    root: PathBuf,
    failure: Mutex<Option<String>>,
}

impl LogService {
    pub fn new(root: PathBuf, sink: Arc<dyn Fn(u64, logs::Event) + Send + Sync>) -> Self {
        Self {
            capture: Mutex::new(None),
            generation: AtomicU64::new(0),
            sink,
            root,
            failure: Mutex::new(None),
        }
    }

    pub fn start(self: &Arc<Self>, console: &str, recorder: Arc<Recorder>) {
        self.start_on_ports(console, recorder, Ports::default());
    }

    fn start_on_ports(self: &Arc<Self>, console: &str, recorder: Arc<Recorder>, ports: Ports) {
        self.stop();
        let generation = self.generation.load(Ordering::Acquire);
        *self.failure.lock().unwrap_or_else(|p| p.into_inner()) = None;

        let service = Arc::downgrade(self);
        let console = console.to_string();
        std::thread::spawn(move || {
            let Some(service) = service.upgrade() else {
                return;
            };

            let ip = match resolve_console(&console) {
                Ok(ip) => ip,
                Err(error) => {
                    service.fail_if_current(generation, error.to_string());
                    return;
                }
            };

            if service.generation.load(Ordering::Acquire) != generation {
                return;
            }

            let directory = service.root.join(safe_console_name(&console));
            if let Err(error) = std::fs::create_dir_all(&directory) {
                service.fail_if_current(generation, error.to_string());
                return;
            }

            let weak = Arc::downgrade(&service);
            let sink = service.sink.clone();
            let gated_sink: Sink = Arc::new(move |event| {
                if weak
                    .upgrade()
                    .is_some_and(|service| service.generation.load(Ordering::Acquire) == generation)
                {
                    sink(generation, event);
                }
            });

            let raw_recorder = recorder.clone();
            let config = Config {
                console: ip.to_string(),
                paths: Paths::in_directory(directory),
                ports,
                raw: Some(Arc::new(move |raw| raw_recorder.record(raw))),
            };

            let mut capture = service.capture.lock().unwrap_or_else(|p| p.into_inner());

            if service.generation.load(Ordering::Acquire) != generation {
                return;
            }

            match logs::capture(config, gated_sink) {
                Ok(new_capture) => {
                    if service.generation.load(Ordering::Acquire) == generation {
                        *capture = Some(new_capture);
                        *service.failure.lock().unwrap_or_else(|p| p.into_inner()) = None;
                    }
                }
                Err(error) => {
                    if service.generation.load(Ordering::Acquire) == generation {
                        *service.failure.lock().unwrap_or_else(|p| p.into_inner()) =
                            Some(error.to_string());
                    }
                }
            }
        });
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn stop(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        let capture = self
            .capture
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        drop(capture);
    }

    #[cfg(test)]
    fn is_receiving(&self) -> bool {
        self.capture
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some()
    }

    pub fn send_command(&self, line: &str) -> bool {
        self.capture
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .is_some_and(|capture| capture.send_command(line))
    }

    pub fn failure(&self) -> Option<String> {
        let capture = self.capture.lock().unwrap_or_else(|p| p.into_inner());
        capture.as_ref().and_then(Capture::failure).or_else(|| {
            self.failure
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone()
        })
    }

    fn fail_if_current(&self, generation: u64, message: String) {
        let _capture = self.capture.lock().unwrap_or_else(|p| p.into_inner());
        if self.generation.load(Ordering::Acquire) == generation {
            *self.failure.lock().unwrap_or_else(|p| p.into_inner()) = Some(message);
        }
    }
}

fn resolve_console(console: &str) -> io::Result<Ipv4Addr> {
    let host = match console.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') && port.parse::<u16>().is_ok() => host,
        _ => console,
    };

    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return Ok(ip);
    }

    (host, 0)
        .to_socket_addrs()?
        .find_map(|address| match address.ip() {
            IpAddr::V4(ip) => Some(ip),
            IpAddr::V6(_) => None,
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::AddrNotAvailable,
                "console did not resolve to IPv4",
            )
        })
}

fn safe_console_name(console: &str) -> String {
    console
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '-') {
                character
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn latest_start_survives_older_dns_and_capture_initialization() {
        let root = std::env::temp_dir().join(format!(
            "wiiu-log-service-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let service = Arc::new(LogService::new(root.clone(), Arc::new(|_, _| {})));

        service.start_on_ports(
            "host-that-does-not-exist.invalid",
            Arc::new(Recorder::new(root.join("recordings"), "old")),
            Ports {
                syslog: 0,
                program: 0,
                beacon: 4445,
            },
        );
        service.start_on_ports(
            "127.0.0.1",
            Arc::new(Recorder::new(root.join("recordings"), "current")),
            Ports {
                syslog: 0,
                program: 0,
                beacon: 4445,
            },
        );

        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until && !service.is_receiving() && service.failure().is_none() {
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(
            service.is_receiving(),
            "latest capture did not start: {:?}",
            service.failure()
        );
        assert_eq!(service.failure(), None);

        service.stop();
        assert!(!service.is_receiving());
        let _ = std::fs::remove_dir_all(root);
    }
}
