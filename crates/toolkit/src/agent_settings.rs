//! Edit the console's agent.cfg through the same SD requests as Files.

use std::ops::Range;

use protocol::{Client, Error, SdRead, SdStatus, SdWrite};

const PATH: &str = "/vol/external01/wiiu/cafe-debug/agent.cfg";
const DIRECTORY: &str = "/vol/external01/wiiu/cafe-debug";
const CONFIG_MAX: u32 = 1024;
const NOT_FOUND: u32 = (-0x30017_i32) as u32;
const ALREADY_EXISTS: u32 = (-0x30016_i32) as u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    Handler,
    Screen,
    Led,
    Loading,
}

impl Feature {
    fn key(self) -> &'static str {
        match self {
            Self::Handler => "crash_handler",
            Self::Screen => "crash_screen",
            Self::Led => "crash_led",
            Self::Loading => "title_switch_log",
        }
    }

    /// As in console/agent/config.c, the last valid value wins. Keep its byte range so a
    /// change leaves comments, unknown keys and the separate IOSU fault option alone.
    fn find(self, bytes: &[u8]) -> Option<(bool, Range<usize>)> {
        let mut offset = 0;
        let mut found = None;
        let space = [' ', '\t', '\r'];
        for raw in bytes.split(|&byte| byte == b'\n') {
            let start = offset;
            offset += raw.len() + 1;
            let Ok(line) = std::str::from_utf8(raw) else {
                continue;
            };
            let line = line.trim_end_matches(space);
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if !key.trim_matches(space).eq_ignore_ascii_case(self.key()) {
                continue;
            }
            let value = value.trim_start_matches(space);
            let on = match value.to_ascii_lowercase().as_str() {
                "on" | "true" | "1" => true,
                "off" | "false" | "0" => false,
                _ => continue,
            };
            let end = start + line.len();
            found = Some((on, end - value.len()..end));
        }
        found
    }

    fn set(self, bytes: &mut Vec<u8>, on: bool) {
        let value = if on { "on" } else { "off" };
        if let Some((_, range)) = self.find(bytes) {
            bytes.splice(range, value.bytes());
        } else {
            if !bytes.is_empty() && !bytes.ends_with(b"\n") {
                bytes.push(b'\n');
            }
            bytes.extend_from_slice(format!("{} = {value}\n", self.key()).as_bytes());
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentSettings {
    pub handler: bool,
    pub screen: bool,
    pub led: bool,
    pub loading: bool,
}

fn parse(bytes: &[u8]) -> AgentSettings {
    let enabled = |feature: Feature| feature.find(bytes).is_none_or(|(on, _)| on);
    AgentSettings {
        handler: enabled(Feature::Handler),
        screen: enabled(Feature::Screen),
        led: enabled(Feature::Led),
        loading: enabled(Feature::Loading),
    }
}

/// Re-read before each edit, since Files can change the same file. A protocol error goes back
/// to the connection worker, which may need to discard a partial frame.
pub fn edit(
    client: &mut Client,
    change: Option<(Feature, bool)>,
) -> Result<Result<AgentSettings, String>, Error> {
    let (mut bytes, missing) = match client.read_sd(PATH, 0, CONFIG_MAX)? {
        SdRead::Data { size, .. } if size > CONFIG_MAX => {
            return Ok(Err("Shorten agent.cfg to 1,024 bytes or less.".into()));
        }
        SdRead::Data { bytes, .. } => (bytes, false),
        SdRead::Failed(NOT_FOUND) => (Vec::new(), true),
        SdRead::Failed(status) => {
            return Ok(Err(format!("Could not read agent.cfg (0x{status:08x}).")));
        }
        SdRead::Refused => return Ok(Err("The agent refused to read agent.cfg.".into())),
    };
    let Some((feature, on)) = change else {
        return Ok(Ok(parse(&bytes)));
    };
    if feature == Feature::Screen && !parse(&bytes).handler {
        return Ok(Err("Turn on the crash handler first.".into()));
    }
    feature.set(&mut bytes, on);
    if bytes.len() > CONFIG_MAX as usize {
        return Ok(Err(
            "The change would put agent.cfg over 1,024 bytes.".into()
        ));
    }
    if missing {
        match client.make_sd_directory(DIRECTORY)? {
            SdStatus::Done | SdStatus::Failed(ALREADY_EXISTS) => {}
            SdStatus::Failed(status) => {
                return Ok(Err(format!(
                    "Could not create the cafe-debug folder (0x{status:08x})."
                )));
            }
            SdStatus::Refused => {
                return Ok(Err(
                    "The agent refused to create the cafe-debug folder.".into()
                ));
            }
        }
    }
    Ok(match client.write_sd(PATH, 0, &bytes)? {
        SdWrite::Written { .. } => Ok(parse(&bytes)),
        SdWrite::Failed(status) => Err(format!("Could not save agent.cfg (0x{status:08x}).")),
        SdWrite::Refused => Err("The agent refused to save agent.cfg.".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{Frame, Message, Request};
    use std::net::TcpListener;
    use std::thread;
    use std::time::Duration;

    const DEFAULTS: AgentSettings = AgentSettings {
        handler: true,
        screen: true,
        led: true,
        loading: true,
    };

    #[test]
    fn missing_and_invalid_keys_keep_their_defaults() {
        assert_eq!(parse(b""), DEFAULTS);
        assert_eq!(
            parse(
                b"# crash_screen=off\n;crash_led=off\ncrash_handler=off\0\ntitle_switch_log=off!\n"
            ),
            DEFAULTS
        );
        let partial = b"\xff\n CRASH_HANDLER = False\r\ncrash_screen = 1\ncrash_led=0\n\
                        title_switch_log=off\ncrash_led=maybe";
        assert_eq!(
            parse(partial),
            AgentSettings {
                handler: false,
                screen: true,
                led: false,
                loading: false,
            }
        );
    }

    fn read() -> Request {
        Request::ReadSd {
            path: PATH.into(),
            offset: 0,
            length: CONFIG_MAX,
        }
    }

    fn data(bytes: &[u8]) -> Message {
        Message::SdRead(SdRead::Data {
            size: bytes.len() as u32,
            bytes: bytes.to_vec(),
        })
    }

    fn write(bytes: &[u8]) -> Request {
        Request::WriteSd {
            path: PATH.into(),
            offset: 0,
            data: bytes.to_vec(),
        }
    }

    fn exchange(
        change: Option<(Feature, bool)>,
        frames: Vec<(Request, Message)>,
    ) -> Result<AgentSettings, String> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            for (request, reply) in frames {
                assert_eq!(
                    Request::from_frame(&Frame::read_from(&mut stream).unwrap()).unwrap(),
                    request
                );
                reply.to_frame().write_to(&mut stream).unwrap();
            }
        });
        let mut client = Client::connect(address, Duration::from_secs(1)).unwrap();
        let result = edit(&mut client, change);
        drop(client);
        server.join().unwrap();
        result.unwrap()
    }

    #[test]
    fn a_missing_file_is_created_only_on_edit() {
        let missing = || (read(), Message::SdRead(SdRead::Failed(NOT_FOUND)));
        assert_eq!(exchange(None, vec![missing()]), Ok(DEFAULTS));
        let saved = b"title_switch_log = off\n";
        for status in [SdStatus::Done, SdStatus::Failed(ALREADY_EXISTS)] {
            let result = exchange(
                Some((Feature::Loading, false)),
                vec![
                    missing(),
                    (
                        Request::MakeSdDirectory {
                            path: DIRECTORY.into(),
                        },
                        Message::SdMakeDirectory(status),
                    ),
                    (
                        write(saved),
                        Message::SdWrite(SdWrite::Written {
                            size: saved.len() as u32,
                        }),
                    ),
                ],
            );
            assert_eq!(
                result,
                Ok(AgentSettings {
                    loading: false,
                    ..DEFAULTS
                })
            );
        }
    }

    #[test]
    fn turning_off_the_handler_preserves_the_screen_and_other_settings() {
        let original = b"# keep\ncrash_handler=off\nunknown=\xff\nCRASH_HANDLER = True \r\ncrash_screen=on\niosu_fault_screen=on";
        let saved = b"# keep\ncrash_handler=off\nunknown=\xff\nCRASH_HANDLER = off \r\ncrash_screen=on\niosu_fault_screen=on";
        let result = exchange(
            Some((Feature::Handler, false)),
            vec![
                (read(), data(original)),
                (
                    write(saved),
                    Message::SdWrite(SdWrite::Written {
                        size: saved.len() as u32,
                    }),
                ),
            ],
        );
        assert_eq!(
            result,
            Ok(AgentSettings {
                handler: false,
                ..DEFAULTS
            })
        );
        assert!(exchange(Some((Feature::Screen, false)), vec![(read(), data(saved))]).is_err());
    }

    #[test]
    fn failed_reads_and_oversized_files_never_write() {
        for reply in [
            Message::SdRead(SdRead::Failed(0xfffc_ffe0)),
            Message::SdRead(SdRead::Refused),
            Message::SdRead(SdRead::Data {
                size: CONFIG_MAX + 1,
                bytes: vec![0; CONFIG_MAX as usize],
            }),
            data(&[b'#'; CONFIG_MAX as usize]),
        ] {
            assert!(exchange(Some((Feature::Led, false)), vec![(read(), reply)]).is_err());
        }
    }

    #[test]
    fn a_failed_save_is_reported() {
        let result = exchange(
            Some((Feature::Led, false)),
            vec![
                (read(), data(b"# config")),
                (
                    write(b"# config\ncrash_led = off\n"),
                    Message::SdWrite(SdWrite::Failed(42)),
                ),
            ],
        );
        assert!(result.unwrap_err().contains("0x0000002a"));
    }
}
