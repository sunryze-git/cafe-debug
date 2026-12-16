//! The client against a mock agent: a thread that serves canned replies on a local port
use std::io::{ErrorKind, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use protocol::{
    BSP_LED_BLUE, BspAttribute, BspLedState, BspLedStatus, Client, CpuCoreTime, CpuStatus,
    DrcPairCode, DrcPairingStatus, DrcWlanSettings, DrhReset, Error, ErrorCode, Event, Frame,
    LedState, LedStatus, LogFile, LogList, LogRead, MAX_READ, MAX_SD_WRITE, MemoryRead,
    MemoryRegion, Message, ReadMethod, Request, SD_LIST_LIMIT, SdEntry, SdList, SdRead, SdStatus,
    SdWrite, ThreadScan, WriteResult,
};

const TIMEOUT: Duration = Duration::from_secs(5);

struct Mock {
    address: SocketAddr,
    thread: JoinHandle<()>,
}

impl Mock {
    fn spawn(serve: impl FnOnce(TcpStream) + Send + 'static) -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let thread = thread::spawn(move || serve(listener.accept().unwrap().0));
        Mock { address, thread }
    }

    fn client(&self) -> Client {
        Client::connect(self.address, TIMEOUT).unwrap()
    }

    fn finish(self) {
        self.thread.join().unwrap();
    }
}

fn receive(stream: &mut TcpStream) -> Request {
    Request::from_frame(&Frame::read_from(stream).unwrap()).unwrap()
}

fn send(stream: &mut TcpStream, message: Message) {
    message.to_frame().write_to(stream).unwrap();
}

/// Answers each request with the next canned message, after checking the request
fn script(steps: Vec<(Request, Vec<Message>)>) -> Mock {
    Mock::spawn(move |mut stream| {
        for (expected, replies) in steps {
            assert_eq!(receive(&mut stream), expected);

            for reply in replies {
                send(&mut stream, reply);
            }
        }
    })
}

#[test]
fn drc_pairing_requests_return_the_code_and_status() {
    let code = DrcPairCode {
        code: 2301,
        mac: [0x18, 0x2a, 0x7b, 1, 2, 0xb1],
    };
    let pairing = DrcPairingStatus {
        wps: 2,
        drcs: 1,
        code,
    };
    let mock = script(vec![
        (
            Request::StartDrcPairing {
                slot: 1,
                seconds: 120,
            },
            vec![Message::DrcPairingStarted { status: 0, code }],
        ),
        (
            Request::StartDrcPairing {
                slot: 1,
                seconds: 120,
            },
            vec![Message::DrcPairingStarted {
                status: 0xffe3_1b5e_u32 as i32,
                code,
            }],
        ),
        (
            Request::StopDrcPairing,
            vec![Message::DrcPairingStopped { status: 0 }],
        ),
        (
            Request::DrcPairingStatus,
            vec![Message::DrcPairingStatus { status: 0, pairing }],
        ),
        (
            Request::DrcPairingStatus,
            vec![Message::DrcPairingStatus {
                status: -1004,
                pairing: DrcPairingStatus {
                    wps: 0,
                    drcs: 0,
                    code: DrcPairCode {
                        code: 0,
                        mac: [0; 6],
                    },
                },
            }],
        ),
    ]);
    let mut client = mock.client();

    assert_eq!(client.start_drc_pairing(1, 120).unwrap(), code);
    let busy = client.start_drc_pairing(1, 120).unwrap_err();
    assert!(matches!(busy, Error::DrcPairing { status } if status as u32 == 0xffe3_1b5e));
    assert_eq!(
        busy.to_string(),
        "a pairing window is already open (0xffe31b5e)"
    );
    client.stop_drc_pairing().unwrap();
    assert_eq!(client.drc_pairing_status().unwrap(), pairing);
    assert!(matches!(
        client.drc_pairing_status(),
        Err(Error::DrcPairing { status: -1004 })
    ));
    mock.finish();
}

#[test]
fn drc_wlan_settings_returns_the_settings_or_the_status() {
    let settings = DrcWlanSettings {
        bytes: std::array::from_fn(|index| index as u8),
    };
    let mock = script(vec![
        (
            Request::DrcWlanSettings,
            vec![Message::DrcWlanSettings {
                status: 0,
                settings: settings.clone(),
            }],
        ),
        (
            Request::DrcWlanSettings,
            vec![Message::DrcWlanSettings {
                status: 0xffe3_0004_u32 as i32,
                settings: DrcWlanSettings {
                    bytes: [0; DrcWlanSettings::SIZE],
                },
            }],
        ),
    ]);
    let mut client = mock.client();
    assert_eq!(client.drc_wlan_settings().unwrap(), settings);
    assert!(matches!(
        client.drc_wlan_settings(),
        Err(Error::DrcPairing { status }) if status as u32 == 0xffe3_0004
    ));
    mock.finish();
}

#[test]
fn hello() {
    let mock = script(vec![(
        Request::Hello,
        vec![Message::Hello {
            version: 1,
            name: "mock agent".into(),
        }],
    )]);
    let info = mock.client().hello().unwrap();

    assert_eq!((info.version, info.name.as_str()), (1, "mock agent"));
    mock.finish();
}

#[test]
fn bsp_client_checks_attribute_size_status_and_led_requests() {
    let mock = script(vec![
        (
            Request::ReadBsp {
                id: BspAttribute::BoardRevision.id(),
            },
            vec![Message::BspRead {
                status: 0,
                bytes: vec![1, 2],
            }],
        ),
        (
            Request::ReadBsp {
                id: BspAttribute::CpuUtil.id(),
            },
            vec![Message::BspRead {
                status: -7,
                bytes: vec![],
            }],
        ),
        (
            Request::PulseLed {
                color: BSP_LED_BLUE,
                duration_ms: 250,
            },
            vec![Message::LedPulse {
                status: 0,
                ticket: 11,
            }],
        ),
        (
            Request::PulseLed {
                color: 0x3f,
                duration_ms: 0,
            },
            vec![Message::LedPulse {
                status: 0,
                ticket: 12,
            }],
        ),
        (
            Request::RestoreLed { ticket: 12 },
            vec![Message::LedRestore { status: 0 }],
        ),
        (
            Request::RestoreLed { ticket: 11 },
            vec![Message::LedRestore { status: -1004 }],
        ),
        (
            Request::SetFanMode { mode: 1 },
            vec![Message::FanMode { status: 0 }],
        ),
        (
            Request::ResetDrh { mode: 4 },
            vec![Message::DrhReset { status: 0 }],
        ),
        (
            Request::ResetDrh { mode: 3 },
            vec![Message::DrhReset { status: -5 }],
        ),
        (
            Request::BspLedStatus,
            vec![Message::BspLedStatus(BspLedStatus {
                ticket: 11,
                state: BspLedState::Queued,
                error: 0,
                color: BSP_LED_BLUE,
                original: 8,
                duration_ms: 250,
            })],
        ),
    ]);
    let mut client = mock.client();

    assert_eq!(
        client.read_bsp(BspAttribute::BoardRevision).unwrap(),
        [1, 2]
    );
    assert!(matches!(
        client.read_bsp(BspAttribute::CpuUtil),
        Err(Error::BspStatus { status: -7 })
    ));
    assert_eq!(client.pulse_led(BSP_LED_BLUE, 250).unwrap(), 11);
    assert_eq!(client.pulse_led(0x3f, 0).unwrap(), 12);
    client.restore_led(12).unwrap();

    assert!(matches!(
        client.restore_led(11),
        Err(Error::BspStatus { status: -1004 })
    ));
    client.set_fan_mode(1).unwrap();
    client.reset_drh(DrhReset::Reset).unwrap();
    assert!(matches!(
        client.reset_drh(DrhReset::Hold),
        Err(Error::BspStatus { status: -5 })
    ));
    assert_eq!(client.bsp_led_status().unwrap().state, BspLedState::Queued);
    mock.finish();

    let mock = script(vec![(
        Request::ReadBsp {
            id: BspAttribute::BoardRevision.id(),
        },
        vec![Message::BspRead {
            status: 0,
            bytes: vec![1],
        }],
    )]);

    assert!(matches!(
        mock.client().read_bsp(BspAttribute::BoardRevision),
        Err(Error::BadPayload { .. })
    ));
    mock.finish();
}

#[test]
fn bsp_client_reads_new_telemetry_as_raw_bytes() {
    let mock = script(vec![
        (
            Request::ReadBsp { id: 17 },
            vec![Message::BspRead {
                status: 0,
                bytes: vec![1; 8],
            }],
        ),
        (
            Request::ReadBsp { id: 18 },
            vec![Message::BspRead {
                status: 0,
                bytes: vec![2; 4],
            }],
        ),
        (
            Request::ReadBsp { id: 19 },
            vec![Message::BspRead {
                status: 0,
                bytes: vec![3; 4],
            }],
        ),
    ]);
    let mut client = mock.client();

    assert_eq!(
        client.read_bsp(BspAttribute::SystemClock).unwrap(),
        vec![1; 8]
    );
    assert_eq!(client.read_bsp(BspAttribute::FanMode).unwrap(), vec![2; 4]);
    assert_eq!(client.read_bsp(BspAttribute::FanPower).unwrap(), vec![3; 4]);
    mock.finish();
}

#[test]
fn invalid_led_pulse_is_rejected_without_sending() {
    let mock = Mock::spawn(|mut stream| {
        stream
            .set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        let mut byte = [0];
        match std::io::Read::read(&mut stream, &mut byte) {
            Ok(0) => {}
            Err(error) => assert_eq!(error.kind(), ErrorKind::WouldBlock),
            Ok(count) => panic!("unexpectedly received {count} request bytes"),
        }
    });

    let mut client = mock.client();

    for (color, duration_ms) in [
        (0x40, 1000),
        (0xff, 1000),
        (0x20, 99),
        (0x20, 5001),
        (0x20, 1),
    ] {
        assert!(matches!(
            client.pulse_led(color, duration_ms),
            Err(Error::InvalidBspPulse { .. })
        ));
    }

    drop(client);
    mock.finish();
}

#[test]
fn request_deadline_expires_during_a_trickled_reply() {
    let mock = Mock::spawn(|mut stream| {
        receive(&mut stream);
        let bytes = Message::Hello {
            version: 1,
            name: "slow agent".into(),
        }
        .to_frame()
        .encode()
        .unwrap();
        stream.write_all(&bytes[..2]).unwrap();
        thread::sleep(Duration::from_millis(70));

        for byte in &bytes[2..] {
            if stream.write_all(&[*byte]).is_err() {
                break;
            }

            thread::sleep(Duration::from_millis(20));
        }
    });

    let mut client = mock.client();
    client.set_deadline(Some(Instant::now() + Duration::from_millis(220)));
    let started = Instant::now();

    match client.hello() {
        Err(Error::Io(error)) => assert_eq!(error.kind(), ErrorKind::TimedOut),
        other => panic!("{other:?}"),
    }

    assert!(started.elapsed() < Duration::from_millis(600));
    mock.finish();
}

#[test]
fn expired_deadline_does_not_send_a_request() {
    let mock = Mock::spawn(|mut stream| {
        stream
            .set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        let mut byte = [0];
        let error = std::io::Read::read(&mut stream, &mut byte).unwrap_err();

        // A read timeout is WouldBlock on Unix and TimedOut on Windows
        assert!(matches!(
            error.kind(),
            ErrorKind::WouldBlock | ErrorKind::TimedOut
        ));
    });

    let mut client = mock.client();
    client.set_deadline(Some(Instant::now() - Duration::from_millis(1)));

    match client.hello() {
        Err(Error::Io(error)) => assert_eq!(error.kind(), ErrorKind::TimedOut),
        other => panic!("{other:?}"),
    }

    mock.finish();
}

#[test]
fn request_and_event_complete_before_deadline() {
    let mock = script(vec![(
        Request::Hello,
        vec![
            Message::Crash { number: 7 },
            Message::Hello {
                version: 1,
                name: "agent".into(),
            },
        ],
    )]);
    let mut client = mock.client();
    client.set_deadline(Some(Instant::now() + Duration::from_secs(2)));

    assert_eq!(client.hello().unwrap().name, "agent");
    assert_eq!(client.next_event().unwrap(), Event::Crash { number: 7 });
    mock.finish();
}

#[test]
fn read_memory() {
    let data = vec![0xde, 0xad, 0xbe, 0xef];
    let mock = script(vec![(
        Request::ReadMemory {
            address: 0x80,
            length: 4,
        },
        vec![Message::ReadMemory(MemoryRead::Data(data.clone()))],
    )]);

    assert_eq!(mock.client().read_memory(0x80, 4).unwrap(), data);
    mock.finish();
}

#[test]
fn sd_listing_accepts_a_full_page_and_checks_progress() {
    let entries = (0..SD_LIST_LIMIT)
        .map(|index| SdEntry {
            name: format!("file{index}"),
            size: index as u32,
            directory: false,
        })
        .collect::<Vec<_>>();
    let mock = script(vec![(
        Request::ListSd {
            path: "/vol/external01".into(),
            offset: 0,
        },
        vec![Message::SdList(SdList::Entries {
            next_offset: Some(u32::from(SD_LIST_LIMIT)),
            entries: entries.clone(),
        })],
    )]);

    assert_eq!(
        mock.client().list_sd("/vol/external01", 0).unwrap(),
        SdList::Entries {
            next_offset: Some(u32::from(SD_LIST_LIMIT)),
            entries,
        }
    );
    mock.finish();

    let mock = script(vec![(
        Request::ListSd {
            path: "/vol/external01".into(),
            offset: 0,
        },
        vec![Message::SdList(SdList::Entries {
            next_offset: Some(0),
            entries: (0..SD_LIST_LIMIT)
                .map(|index| SdEntry {
                    name: format!("file{index}"),
                    size: 0,
                    directory: false,
                })
                .collect(),
        })],
    )]);

    assert!(matches!(
        mock.client().list_sd("/vol/external01", 0),
        Err(Error::BadPayload { .. })
    ));
    mock.finish();
}

#[test]
fn sd_read_returns_a_bounded_chunk_and_rejects_wrong_sizes() {
    let mock = script(vec![(
        Request::ReadSd {
            path: "/vol/external01/test.bin".into(),
            offset: 4,
            length: 4,
        },
        vec![Message::SdRead(SdRead::Data {
            size: 6,
            bytes: vec![5, 6],
        })],
    )]);

    assert_eq!(
        mock.client()
            .read_sd("/vol/external01/test.bin", 4, 4)
            .unwrap(),
        SdRead::Data {
            size: 6,
            bytes: vec![5, 6],
        }
    );
    mock.finish();

    let mock = script(vec![(
        Request::ReadSd {
            path: "/vol/external01/test.bin".into(),
            offset: 4,
            length: 4,
        },
        vec![Message::SdRead(SdRead::Data {
            size: 6,
            bytes: vec![5, 6, 7],
        })],
    )]);

    assert!(matches!(
        mock.client().read_sd("/vol/external01/test.bin", 4, 4),
        Err(Error::BadPayload { .. })
    ));
    mock.finish();
}

#[test]
fn sd_write_checks_the_resulting_size() {
    let mock = script(vec![
        (
            Request::WriteSd {
                path: "/vol/external01/a.bin".into(),
                offset: 0,
                data: vec![1, 2, 3],
            },
            vec![Message::SdWrite(SdWrite::Written { size: 3 })],
        ),
        (
            Request::WriteSd {
                path: "/vol/external01/a.bin".into(),
                offset: 3,
                data: vec![4],
            },
            vec![Message::SdWrite(SdWrite::Written { size: 5 })],
        ),
        (
            Request::WriteSd {
                path: "/vol/external01/a.bin".into(),
                offset: 9,
                data: vec![4],
            },
            vec![Message::SdWrite(SdWrite::Refused)],
        ),
        (
            Request::WriteSd {
                path: "/vol/external01/missing/a.bin".into(),
                offset: 0,
                data: Vec::new(),
            },
            vec![Message::SdWrite(SdWrite::Failed(0xffff_fff0))],
        ),
    ]);
    let mut client = mock.client();
    assert_eq!(
        client
            .write_sd("/vol/external01/a.bin", 0, &[1, 2, 3])
            .unwrap(),
        SdWrite::Written { size: 3 }
    );
    assert!(matches!(
        client.write_sd("/vol/external01/a.bin", 3, &[4]),
        Err(Error::BadPayload { .. })
    ));
    assert_eq!(
        client.write_sd("/vol/external01/a.bin", 9, &[4]).unwrap(),
        SdWrite::Refused
    );
    assert_eq!(
        client
            .write_sd("/vol/external01/missing/a.bin", 0, &[])
            .unwrap(),
        SdWrite::Failed(0xffff_fff0)
    );
    drop(client);
    mock.finish();
}

#[test]
fn sd_write_refuses_bad_paths_and_long_data_without_sending() {
    let mock = Mock::spawn(|mut stream| {
        assert!(Frame::read_from(&mut stream).is_err());
    });
    let mut client = mock.client();
    for path in [
        "/vol/external01",
        "/vol/storage_mlc01/a",
        "/vol/system/a",
        "/vol/external01/../a",
        "/vol/external01/a/",
    ] {
        assert!(
            matches!(client.write_sd(path, 0, &[1]), Err(Error::SdPathRefused(_))),
            "{path}"
        );
        assert!(matches!(
            client.remove_sd(path),
            Err(Error::SdPathRefused(_))
        ));
        assert!(matches!(
            client.make_sd_directory(path),
            Err(Error::SdPathRefused(_))
        ));
        assert!(matches!(
            client.rename_sd(path, "/vol/external01/b"),
            Err(Error::SdPathRefused(_))
        ));
        assert!(matches!(
            client.rename_sd("/vol/external01/b", path),
            Err(Error::SdPathRefused(_))
        ));
    }
    assert!(matches!(
        client.write_sd("/vol/external01/a", 0, &vec![0; MAX_SD_WRITE as usize + 1]),
        Err(Error::SdWriteTooLong(0x8001))
    ));
    drop(client);
    mock.finish();
}

#[test]
fn sd_changes_report_the_agent_status() {
    let mock = script(vec![
        (
            Request::RemoveSd {
                path: "/vol/external01/a".into(),
            },
            vec![Message::SdRemove(SdStatus::Done)],
        ),
        (
            Request::RenameSd {
                from: "/vol/external01/a".into(),
                to: "/vol/external01/b".into(),
            },
            vec![Message::SdRename(SdStatus::Failed(0xffff_fff0))],
        ),
        (
            Request::MakeSdDirectory {
                path: "/vol/external01/d".into(),
            },
            vec![Message::SdMakeDirectory(SdStatus::Refused)],
        ),
        (
            Request::MakeSdDirectory {
                path: "/vol/external01/d".into(),
            },
            vec![Message::SdRemove(SdStatus::Done)],
        ),
    ]);
    let mut client = mock.client();
    assert_eq!(
        client.remove_sd("/vol/external01/a").unwrap(),
        SdStatus::Done
    );
    assert_eq!(
        client
            .rename_sd("/vol/external01/a", "/vol/external01/b")
            .unwrap(),
        SdStatus::Failed(0xffff_fff0)
    );
    assert_eq!(
        client.make_sd_directory("/vol/external01/d").unwrap(),
        SdStatus::Refused
    );
    assert!(matches!(
        client.make_sd_directory("/vol/external01/d"),
        Err(Error::UnexpectedMessage(0x94))
    ));
    drop(client);
    mock.finish();
}

#[test]
fn an_agent_without_sd_writes_answers_unknown_type() {
    let mock = script(vec![(
        Request::RemoveSd {
            path: "/vol/external01/a".into(),
        },
        vec![Message::Error(ErrorCode::UnknownType)],
    )]);
    assert!(matches!(
        mock.client().remove_sd("/vol/external01/a"),
        Err(Error::Agent(ErrorCode::UnknownType))
    ));
    mock.finish();
}

#[test]
fn read_memory_refused() {
    let mock = script(vec![(
        Request::ReadMemory {
            address: 0x0200_0000,
            length: 4,
        },
        vec![Message::ReadMemory(MemoryRead::Refused)],
    )]);
    let result = mock.client().read_memory(0x0200_0000, 4);

    assert!(matches!(
        result,
        Err(Error::Refused {
            address: 0x0200_0000,
            length: 4
        })
    ));
    mock.finish();
}

#[test]
fn read_memory_of_the_wrong_size_is_an_error() {
    let mock = script(vec![(
        Request::ReadMemory {
            address: 0,
            length: 4,
        },
        vec![Message::ReadMemory(MemoryRead::Data(vec![1, 2, 3]))],
    )]);

    assert!(matches!(
        mock.client().read_memory(0, 4),
        Err(Error::BadPayload { .. })
    ));
    mock.finish();
}

#[test]
fn read_memory_over_the_limit_sends_nothing() {
    let mock = Mock::spawn(|mut stream| {
        assert!(Frame::read_from(&mut stream).is_err());
    });

    let mut client = mock.client();

    assert!(matches!(
        client.read_memory(0, MAX_READ + 1),
        Err(Error::ReadTooLong(0x10001))
    ));
    drop(client);
    mock.finish();
}

#[test]
fn read_range_splits_into_requests_of_the_limit() {
    let mock = script(vec![
        (
            Request::ReadMemory {
                address: 0x5000_0000,
                length: MAX_READ,
            },
            vec![Message::ReadMemory(MemoryRead::Data(vec![
                1;
                MAX_READ as usize
            ]))],
        ),
        (
            Request::ReadMemory {
                address: 0x5001_0000,
                length: 8,
            },
            vec![Message::ReadMemory(MemoryRead::Data(vec![2; 8]))],
        ),
    ]);
    let bytes = mock.client().read_range(0x5000_0000, MAX_READ + 8).unwrap();

    assert_eq!(bytes.len(), MAX_READ as usize + 8);
    assert_eq!(bytes[MAX_READ as usize - 1], 1);
    assert_eq!(bytes[MAX_READ as usize], 2);
    mock.finish();
}

#[test]
fn read_range_of_nothing_sends_nothing() {
    let mock = Mock::spawn(|mut stream| {
        assert!(Frame::read_from(&mut stream).is_err());
    });

    let mut client = mock.client();

    assert_eq!(client.read_range(0x80, 0).unwrap(), Vec::<u8>::new());
    drop(client);
    mock.finish();
}

#[test]
fn read_range_past_the_address_space_sends_nothing() {
    let mock = Mock::spawn(|mut stream| {
        assert!(Frame::read_from(&mut stream).is_err());
    });

    let mut client = mock.client();

    assert!(matches!(
        client.read_range(0xffff_fff0, 0x20),
        Err(Error::AddressOverflow { .. })
    ));
    drop(client);
    mock.finish();
}

fn log_file(name: &str, size: u32) -> LogFile {
    LogFile {
        name: name.into(),
        size,
        created: 1,
        modified: 2,
    }
}

fn read_log(name: &str, offset: u32, length: u32) -> Request {
    Request::ReadSystemLog {
        offset,
        length,
        name: name.into(),
    }
}

#[test]
fn list_system_logs() {
    let files = vec![log_file("meta.bin", 4), log_file("3.log", 0x2000)];
    let mock = script(vec![(
        Request::ListSystemLogs,
        vec![Message::SystemLogs(LogList::Files(files.clone()))],
    )]);

    assert_eq!(mock.client().list_system_logs().unwrap(), files);
    mock.finish();
}

#[test]
fn memory_regions_preserve_events_arriving_before_the_reply() {
    let regions = vec![
        MemoryRegion {
            start: 0,
            end_exclusive: 0x0200_0000,
            method: ReadMethod::KernelRead32,
        },
        MemoryRegion {
            start: 0x5000_0000,
            end_exclusive: 0x9000_0000,
            method: ReadMethod::McpLoads,
        },
    ];

    let mock = script(vec![(
        Request::MemoryRegions,
        vec![
            Message::Crash { number: 4 },
            Message::MemoryRegions(regions.clone()),
        ],
    )]);
    let mut client = mock.client();

    assert_eq!(client.memory_regions().unwrap(), regions);
    assert_eq!(client.next_event().unwrap(), Event::Crash { number: 4 });
    mock.finish();
}

#[test]
fn older_agents_report_memory_regions_as_an_unknown_request() {
    let mock = script(vec![(
        Request::MemoryRegions,
        vec![Message::Error(ErrorCode::UnknownType)],
    )]);

    assert!(matches!(
        mock.client().memory_regions(),
        Err(Error::Agent(ErrorCode::UnknownType))
    ));
    mock.finish();
}

#[test]
fn led_status_preserves_events_before_reply() {
    let expected = LedStatus {
        state: LedState::Alternating,
        last_error: -5,
        transitions: 17,
        value: 0xa5,
    };

    let mock = script(vec![(
        Request::LedStatus,
        vec![Message::Crash { number: 8 }, Message::LedStatus(expected)],
    )]);
    let mut client = mock.client();

    assert_eq!(client.led_status().unwrap(), expected);
    assert_eq!(client.next_event().unwrap(), Event::Crash { number: 8 });
    mock.finish();
}

#[test]
fn older_agents_report_led_status_as_an_unknown_request() {
    let mock = script(vec![(
        Request::LedStatus,
        vec![Message::Error(ErrorCode::UnknownType)],
    )]);

    assert!(matches!(
        mock.client().led_status(),
        Err(Error::Agent(ErrorCode::UnknownType))
    ));
    mock.finish();
}

#[test]
fn cpu_times_return_the_cores_and_older_agents_refuse() {
    let cores = [0, 1, 2].map(|core| CpuCoreTime {
        status: CpuStatus::Ok,
        idle_ticks: 1000 * (core + 1),
        idle_started: core,
    });

    let mock = script(vec![(Request::CpuTimes, vec![Message::CpuTimes(cores)])]);
    let mut client = mock.client();

    assert_eq!(client.cpu_times().unwrap(), cores);
    mock.finish();

    let mock = script(vec![(
        Request::CpuTimes,
        vec![Message::Error(ErrorCode::UnknownType)],
    )]);

    assert!(matches!(
        mock.client().cpu_times(),
        Err(Error::Agent(ErrorCode::UnknownType))
    ));
    mock.finish();
}

#[test]
fn list_system_logs_failing() {
    let mock = script(vec![(
        Request::ListSystemLogs,
        vec![Message::SystemLogs(LogList::Failed(0xfffc_ffe9))],
    )]);

    assert!(matches!(
        mock.client().list_system_logs(),
        Err(Error::SystemLog {
            status: 0xfffc_ffe9
        })
    ));
    mock.finish();
}

#[test]
fn read_system_log_part() {
    let mock = script(vec![(
        read_log("3.log", 16, 4),
        vec![Message::SystemLog(LogRead::Data(vec![1, 2]))],
    )]);

    assert_eq!(
        mock.client().read_system_log_part("3.log", 16, 4).unwrap(),
        vec![1, 2]
    );
    mock.finish();
}

#[test]
fn read_system_log_part_refused_and_failing() {
    let mock = script(vec![
        (
            read_log("../x", 0, 4),
            vec![Message::SystemLog(LogRead::Refused)],
        ),
        (
            read_log("9.log", 0, 4),
            vec![Message::SystemLog(LogRead::Failed(0xfffc_fff2))],
        ),
    ]);
    let mut client = mock.client();

    assert!(matches!(
        client.read_system_log_part("../x", 0, 4),
        Err(Error::LogRefused(name)) if name == "../x"
    ));
    assert!(matches!(
        client.read_system_log_part("9.log", 0, 4),
        Err(Error::SystemLog {
            status: 0xfffc_fff2
        })
    ));
    drop(client);
    mock.finish();
}

#[test]
fn read_system_log_part_of_too_much_sends_nothing() {
    let mock = Mock::spawn(|mut stream| {
        assert!(Frame::read_from(&mut stream).is_err());
    });

    let mut client = mock.client();

    assert!(matches!(
        client.read_system_log_part("3.log", 0, MAX_READ + 1),
        Err(Error::ReadTooLong(_))
    ));
    assert!(matches!(
        client.read_system_log_part(&"a".repeat(256), 0, 4),
        Err(Error::NameTooLong(256))
    ));
    drop(client);
    mock.finish();
}

#[test]
fn read_system_log_part_longer_than_asked_is_an_error() {
    let mock = script(vec![(
        read_log("3.log", 0, 2),
        vec![Message::SystemLog(LogRead::Data(vec![1, 2, 3]))],
    )]);

    assert!(matches!(
        mock.client().read_system_log_part("3.log", 0, 2),
        Err(Error::BadPayload { .. })
    ));
    mock.finish();
}

#[test]
fn read_system_log_goes_on_until_a_short_part() {
    let mock = script(vec![
        (
            read_log("3.log", 0, MAX_READ),
            vec![Message::SystemLog(LogRead::Data(vec![
                1;
                MAX_READ as usize
            ]))],
        ),
        (
            read_log("3.log", MAX_READ, MAX_READ),
            vec![Message::SystemLog(LogRead::Data(vec![2; 5]))],
        ),
    ]);
    let bytes = mock.client().read_system_log("3.log").unwrap();

    assert_eq!(bytes.len(), MAX_READ as usize + 5);
    assert_eq!(bytes[MAX_READ as usize], 2);
    mock.finish();
}

#[test]
fn read_system_log_of_a_multiple_of_the_part_ends_on_an_empty_part() {
    let mock = script(vec![
        (
            read_log("3.log", 0, MAX_READ),
            vec![Message::SystemLog(LogRead::Data(vec![
                1;
                MAX_READ as usize
            ]))],
        ),
        (
            read_log("3.log", MAX_READ, MAX_READ),
            vec![Message::SystemLog(LogRead::Data(Vec::new()))],
        ),
    ]);

    assert_eq!(
        mock.client().read_system_log("3.log").unwrap().len(),
        MAX_READ as usize
    );
    mock.finish();
}

#[test]
fn crash_report() {
    let mock = script(vec![(
        Request::CrashReport,
        vec![Message::CrashReport {
            number: 2,
            text: "COS encountered\nline".into(),
        }],
    )]);
    let report = mock.client().crash_report().unwrap();

    assert_eq!(
        (report.number, report.text.as_str()),
        (2, "COS encountered\nline")
    );
    mock.finish();
}

#[test]
fn restart() {
    let mock = script(vec![(Request::Restart, vec![Message::Restarting])]);
    mock.client().restart().unwrap();
    mock.finish();
}

#[test]
fn power_off() {
    let mock = script(vec![(Request::PowerOff, vec![Message::PoweringOff])]);
    mock.client().power_off().unwrap();
    mock.finish();
}

#[test]
fn old_agent_rejection_does_not_fall_back_to_restart() {
    let mock = script(vec![(
        Request::PowerOff,
        vec![Message::Error(ErrorCode::UnknownType)],
    )]);

    assert!(matches!(
        mock.client().power_off(),
        Err(Error::Agent(ErrorCode::UnknownType))
    ));
    mock.finish();
}

#[test]
fn error_reply_is_an_error() {
    let mock = script(vec![(
        Request::Hello,
        vec![Message::Error(ErrorCode::BadLength)],
    )]);

    assert!(matches!(
        mock.client().hello(),
        Err(Error::Agent(ErrorCode::BadLength))
    ));
    mock.finish();
}

#[test]
fn wrong_reply_type_is_an_error() {
    let mock = script(vec![(Request::Hello, vec![Message::Restarting])]);
    assert!(matches!(
        mock.client().hello(),
        Err(Error::UnexpectedMessage(0x84))
    ));
    mock.finish();
}

#[test]
fn crash_event_before_a_reply_is_kept() {
    let mock = script(vec![(
        Request::CrashReport,
        vec![
            Message::Crash { number: 1 },
            Message::CrashReport {
                number: 1,
                text: "text".into(),
            },
        ],
    )]);
    let mut client = mock.client();

    assert_eq!(client.crash_report().unwrap().number, 1);
    assert_eq!(client.next_event().unwrap(), Event::Crash { number: 1 });
    mock.finish();
}

#[test]
fn next_event_waits_for_the_agent() {
    let mock = Mock::spawn(|mut stream| {
        thread::sleep(Duration::from_millis(200));
        send(&mut stream, Message::Crash { number: 5 });
        send(&mut stream, Message::Crash { number: 6 });
    });

    let mut client = mock.client();

    assert_eq!(client.next_event().unwrap(), Event::Crash { number: 5 });
    assert_eq!(client.next_event().unwrap(), Event::Crash { number: 6 });
    mock.finish();
}

#[test]
fn wait_event_gives_up_when_the_agent_is_quiet_and_keeps_the_connection() {
    let mock = Mock::spawn(|mut stream| {
        assert_eq!(receive(&mut stream), Request::Hello);
        send(
            &mut stream,
            Message::Hello {
                version: 1,
                name: "agent".into(),
            },
        );
        thread::sleep(Duration::from_millis(300));
        send(&mut stream, Message::Crash { number: 4 });
    });

    let mut client = mock.client();

    assert_eq!(client.wait_event(Duration::from_millis(50)).unwrap(), None);
    assert_eq!(client.hello().unwrap().name, "agent");
    assert_eq!(
        client.wait_event(Duration::from_secs(5)).unwrap(),
        Some(Event::Crash { number: 4 })
    );
    mock.finish();
}

#[test]
fn wait_event_reports_a_closed_connection() {
    let mock = Mock::spawn(drop);
    let mut client = mock.client();
    mock.thread.join().unwrap();

    assert!(matches!(
        client.wait_event(Duration::from_secs(5)),
        Err(Error::Io(_))
    ));
}

#[test]
fn a_reply_where_an_event_is_expected_is_an_error() {
    let mock = Mock::spawn(|mut stream| send(&mut stream, Message::Restarting));
    assert!(matches!(
        mock.client().next_event(),
        Err(Error::UnexpectedMessage(0x84))
    ));
    mock.finish();
}

#[test]
fn closed_connection_is_an_end_of_file() {
    let mock = Mock::spawn(|mut stream| {
        assert_eq!(receive(&mut stream), Request::Hello);
        stream.shutdown(std::net::Shutdown::Write).unwrap();
    });
    match mock.client().hello() {
        Err(Error::Io(error)) => assert_eq!(error.kind(), ErrorKind::UnexpectedEof),
        other => panic!("{other:?}"),
    }

    mock.finish();
}

#[test]
fn connection_closed_while_waiting_for_an_event() {
    let mock = Mock::spawn(drop);
    assert!(matches!(mock.client().next_event(), Err(Error::Io(_))));
    mock.finish();
}

#[test]
fn bad_magic_from_the_agent_is_an_error() {
    let mock = Mock::spawn(|mut stream| {
        receive(&mut stream);
        stream.write_all(&[0, 0, 1, 0x81, 0, 0, 0, 0]).unwrap();
    });
    assert!(matches!(mock.client().hello(), Err(Error::BadMagic(0))));
    mock.finish();
}

#[test]
fn unknown_message_from_the_agent_is_an_error() {
    let mock = Mock::spawn(|mut stream| {
        receive(&mut stream);
        Frame::new(0x77, Vec::new()).write_to(&mut stream).unwrap();
    });

    assert!(matches!(
        mock.client().hello(),
        Err(Error::UnknownType(0x77))
    ));
    mock.finish();
}

#[test]
fn oversize_frame_from_the_agent_is_an_error() {
    let mock = Mock::spawn(|mut stream| {
        receive(&mut stream);
        stream
            .write_all(&[0x57, 0x44, 1, 0x82, 0, 1, 0, 0x11])
            .unwrap();
    });

    assert!(matches!(
        mock.client().hello(),
        Err(Error::PayloadTooLarge(0x10011))
    ));
    mock.finish();
}

#[test]
fn an_unanswered_request_times_out() {
    let mock = Mock::spawn(|mut stream| {
        receive(&mut stream);
        thread::sleep(Duration::from_millis(500));
    });

    let mut client = mock.client();
    // The client's own timeout is ten seconds; a shorter one on the stream shows the error path
    client
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    match client.hello() {
        Err(Error::Io(error)) => {
            assert!(
                matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut),
                "{error:?}"
            )
        }
        other => panic!("{other:?}"),
    }

    mock.finish();
}

#[test]
fn connecting_to_a_closed_port_fails() {
    let address = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    assert!(matches!(
        Client::connect(address, TIMEOUT),
        Err(Error::Io(_))
    ));
}

fn write_request(address: u32, bytes: &[u8]) -> Request {
    Request::WriteMemory {
        address,
        bytes: bytes.to_vec(),
    }
}

#[test]
fn write_memory_returns_the_read_back_or_a_refusal() {
    let mock = script(vec![
        (
            write_request(0x5009_8d28, &[0xd1, 0xe0, 0xd1, 0xe0]),
            vec![Message::WriteMemory(WriteResult::Written(vec![
                0xd1, 0xe0, 0xd1, 0xe0,
            ]))],
        ),
        (
            write_request(0x0200_0000, &[0; 4]),
            vec![Message::WriteMemory(WriteResult::Refused)],
        ),
    ]);
    let mut client = mock.client();

    assert_eq!(
        client
            .write_memory(0x5009_8d28, &[0xd1, 0xe0, 0xd1, 0xe0])
            .unwrap(),
        WriteResult::Written(vec![0xd1, 0xe0, 0xd1, 0xe0])
    );
    assert_eq!(
        client.write_memory(0x0200_0000, &[0; 4]).unwrap(),
        WriteResult::Refused
    );
    mock.finish();
}

#[test]
fn write_memory_with_a_read_back_of_the_wrong_size_is_an_error() {
    let mock = script(vec![(
        write_request(0x5000_0000, &[0; 8]),
        vec![Message::WriteMemory(WriteResult::Written(vec![0; 4]))],
    )]);

    assert!(matches!(
        mock.client().write_memory(0x5000_0000, &[0; 8]),
        Err(Error::BadPayload { .. })
    ));
    mock.finish();
}

#[test]
fn a_malformed_write_sends_nothing() {
    let mock = script(vec![]);
    let mut client = mock.client();

    for (address, length) in [
        (0x5000_0000, 0),
        (0x5000_0000, 3),
        (0x5000_0000, 6),
        (0x5000_0000, 68),
        (0x5000_0000, 128),
        (0x5000_0002, 4),
    ] {
        assert!(
            matches!(
                client.write_memory(address, &vec![0; length]),
                Err(Error::InvalidWrite { .. })
            ),
            "{address:#x} {length}"
        );
    }

    drop(client);
    mock.finish();
}

#[test]
fn write_memory_to_an_older_agent_is_an_unknown_request() {
    let mock = script(vec![(
        write_request(0x5000_0000, &[0; 4]),
        vec![Message::Error(ErrorCode::UnknownType)],
    )]);

    assert!(matches!(
        mock.client().write_memory(0x5000_0000, &[0; 4]),
        Err(Error::Agent(ErrorCode::UnknownType))
    ));
    mock.finish();
}

fn scan_request(start: u32, end: u32, max: u32) -> Request {
    Request::FindThreads { start, end, max }
}

#[test]
fn find_threads_returns_the_scan_or_a_refusal() {
    let found = ThreadScan::Found {
        next: 0x5400_0000,
        threads: vec![0x5000_1000, 0x5300_0000],
    };

    let mock = script(vec![
        (
            scan_request(0x5000_0000, 0x5400_0000, 256),
            vec![Message::FindThreads(found.clone())],
        ),
        (
            scan_request(0x0000_0000, 0x0100_0000, 8),
            vec![Message::FindThreads(ThreadScan::Refused)],
        ),
    ]);
    let mut client = mock.client();

    assert_eq!(
        client.find_threads(0x5000_0000, 0x5400_0000, 256).unwrap(),
        found
    );
    assert_eq!(
        client.find_threads(0, 0x0100_0000, 8).unwrap(),
        ThreadScan::Refused
    );
    mock.finish();
}

#[test]
fn a_malformed_thread_scan_sends_nothing() {
    let mock = script(vec![]);
    let mut client = mock.client();

    for (start, end, max) in [
        (0x5000_0002, 0x5000_1000, 1),
        (0x5000_0000, 0x5000_1002, 1),
        (0x5000_1000, 0x5000_1000, 1),
        (0x5000_1000, 0x5000_0000, 1),
        (0x5000_0000, 0x5400_0004, 1),
        (0x5000_0000, 0x5000_1000, 0),
        (0x5000_0000, 0x5000_1000, 257),
    ] {
        assert!(
            matches!(
                client.find_threads(start, end, max),
                Err(Error::InvalidScan { .. })
            ),
            "{start:#x} {end:#x} {max}"
        );
    }

    drop(client);
    mock.finish();
}

#[test]
fn an_implausible_thread_scan_reply_is_an_error() {
    for (max, next, threads) in [
        // more than asked for
        (1, 0x5000_1000, vec![0x5000_0100, 0x5000_0200]),
        // not ascending, or the same address twice
        (4, 0x5000_1000, vec![0x5000_0200, 0x5000_0100]),
        (4, 0x5000_1000, vec![0x5000_0100, 0x5000_0100]),
        // outside the range
        (4, 0x5000_1000, vec![0x4fff_ff00]),
        (4, 0x5000_1000, vec![0x5000_1000]),
        // stops before it started or after the end
        (4, 0x5000_0000, vec![]),
        (4, 0x5000_1004, vec![]),
    ] {
        let mock = script(vec![(
            scan_request(0x5000_0000, 0x5000_1000, max),
            vec![Message::FindThreads(ThreadScan::Found {
                next,
                threads: threads.clone(),
            })],
        )]);

        assert!(
            matches!(
                mock.client().find_threads(0x5000_0000, 0x5000_1000, max),
                Err(Error::BadPayload { .. })
            ),
            "{next:#x} {threads:x?}"
        );
        mock.finish();
    }
}

#[test]
fn find_threads_on_an_older_agent_is_an_unknown_request() {
    let mock = script(vec![(
        scan_request(0x5000_0000, 0x5000_1000, 4),
        vec![Message::Error(ErrorCode::UnknownType)],
    )]);

    assert!(matches!(
        mock.client().find_threads(0x5000_0000, 0x5000_1000, 4),
        Err(Error::Agent(ErrorCode::UnknownType))
    ));
    mock.finish();
}
