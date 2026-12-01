//! `sd put`, `rm`, `mv` and `mkdir` against a mock agent on a loopback port
use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use protocol::{ErrorCode, Frame, Message, Request, SdRead, SdStatus, SdWrite};

struct Mock {
    address: String,
    thread: JoinHandle<Vec<Request>>,
}

/// Answers each request with `reply` until the client hangs up; returns what it was asked
fn serve(mut reply: impl FnMut(&Request) -> Message + Send + 'static) -> Mock {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let thread = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut requests = Vec::new();
        while let Ok(frame) = Frame::read_from(&mut stream) {
            let request = Request::from_frame(&frame).unwrap();
            reply(&request).to_frame().write_to(&mut stream).unwrap();
            requests.push(request);
        }
        requests
    });
    Mock { address, thread }
}

/// One file on the card. Reads return it with `damage` applied
fn card(
    contents: Arc<Mutex<Vec<u8>>>,
    damage: bool,
) -> impl FnMut(&Request) -> Message + Send + 'static {
    move |request| {
        let mut file = contents.lock().unwrap();
        match request {
            Request::WriteSd { offset, data, .. } => {
                if *offset == 0 {
                    file.clear();
                } else if *offset as usize != file.len() {
                    return Message::SdWrite(SdWrite::Refused);
                }
                file.extend_from_slice(data);
                Message::SdWrite(SdWrite::Written {
                    size: file.len() as u32,
                })
            }
            Request::ReadSd { offset, length, .. } => {
                let start = (*offset as usize).min(file.len());
                let end = (start + *length as usize).min(file.len());
                let mut bytes = file[start..end].to_vec();
                if damage && let Some(first) = bytes.first_mut() {
                    *first ^= 1;
                }
                Message::SdRead(SdRead::Data {
                    size: file.len() as u32,
                    bytes,
                })
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}

struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str, contents: &[u8]) -> Self {
        let path =
            std::env::temp_dir().join(format!("cafe-debug-sd-{}-{name}", std::process::id()));
        fs::write(&path, contents).unwrap();
        Self(path)
    }

    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn wiiu_debug(console: &str, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cafe-debug"))
        .args(["--console", console])
        .args(arguments)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn pattern(length: usize) -> Vec<u8> {
    (0..length).map(|index| (index * 7 % 251) as u8).collect()
}

#[test]
fn put_uploads_in_consecutive_chunks_and_reads_the_file_back() {
    let data = pattern(150_000);
    let local = TempFile::new("chunks", &data);
    let contents = Default::default();
    let mock = serve(card(Arc::clone(&contents), false));
    let output = wiiu_debug(
        &mock.address,
        &["sd", "put", local.path(), "/vol/external01/apps/a.bin"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(text(&output.stderr).contains("wrote 150000 bytes"));
    assert_eq!(*contents.lock().unwrap(), data);
    let requests = mock.thread.join().unwrap();
    let writes: Vec<(u32, usize)> = requests
        .iter()
        .filter_map(|request| match request {
            Request::WriteSd { offset, data, .. } => Some((*offset, data.len())),
            _ => None,
        })
        .collect();
    assert_eq!(
        writes,
        [
            (0, 0x8000),
            (0x8000, 0x8000),
            (0x10000, 0x8000),
            (0x18000, 0x8000),
            (0x20000, 18_928)
        ]
    );
    assert!(matches!(
        requests.last(),
        Some(Request::ReadSd {
            offset: 0x20000,
            ..
        })
    ));
}

#[test]
fn put_of_an_empty_file_creates_it() {
    let local = TempFile::new("empty", b"");
    let contents = Default::default();
    let mock = serve(card(Arc::clone(&contents), false));
    let output = wiiu_debug(
        &mock.address,
        &["sd", "put", local.path(), "/vol/external01/empty"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(
        mock.thread.join().unwrap()[0],
        Request::WriteSd {
            path: "/vol/external01/empty".into(),
            offset: 0,
            data: Vec::new()
        }
    );
}

#[test]
fn put_fails_when_the_read_back_differs() {
    let local = TempFile::new("damaged", &pattern(100));
    let mock = serve(card(Default::default(), true));
    let output = wiiu_debug(
        &mock.address,
        &["sd", "put", local.path(), "/vol/external01/a.bin"],
    );
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("differs"));
    mock.thread.join().unwrap();
}

#[test]
fn put_fails_when_the_agent_refuses_or_the_file_system_fails() {
    let local = TempFile::new("refused", b"data");
    let mock = serve(|_| Message::SdWrite(SdWrite::Refused));
    let output = wiiu_debug(
        &mock.address,
        &["sd", "put", local.path(), "/vol/external01/a.bin"],
    );
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("refused"));
    mock.thread.join().unwrap();

    let mock = serve(|_| Message::SdWrite(SdWrite::Failed(0xffff_fff0)));
    let output = wiiu_debug(
        &mock.address,
        &["sd", "put", local.path(), "/vol/external01/missing/a.bin"],
    );
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("0xfffffff0"));
    mock.thread.join().unwrap();
}

#[test]
fn sd_writes_say_when_the_agent_is_too_old() {
    let local = TempFile::new("old", b"data");
    for arguments in [
        vec!["sd", "put", local.path(), "/vol/external01/a"],
        vec!["sd", "rm", "/vol/external01/a"],
        vec!["sd", "mv", "/vol/external01/a", "/vol/external01/b"],
        vec!["sd", "mkdir", "/vol/external01/a"],
    ] {
        let mock = serve(|_| Message::Error(ErrorCode::UnknownType));
        let output = wiiu_debug(&mock.address, &arguments);
        assert!(!output.status.success(), "{arguments:?}");
        assert!(
            text(&output.stderr).contains("the console's agent is too old for SD writes"),
            "{arguments:?}"
        );
        mock.thread.join().unwrap();
    }
}

#[test]
fn rm_mv_and_mkdir_send_their_requests() {
    for (arguments, request) in [
        (
            &["sd", "rm", "/vol/external01/a"][..],
            Request::RemoveSd {
                path: "/vol/external01/a".into(),
            },
        ),
        (
            &["sd", "mv", "/vol/external01/a", "/vol/external01/b"],
            Request::RenameSd {
                from: "/vol/external01/a".into(),
                to: "/vol/external01/b".into(),
            },
        ),
        (
            &["sd", "mkdir", "/vol/external01/d"],
            Request::MakeSdDirectory {
                path: "/vol/external01/d".into(),
            },
        ),
    ] {
        let mock = serve(|request| match request {
            Request::RemoveSd { .. } => Message::SdRemove(SdStatus::Done),
            Request::RenameSd { .. } => Message::SdRename(SdStatus::Done),
            Request::MakeSdDirectory { .. } => Message::SdMakeDirectory(SdStatus::Done),
            other => panic!("unexpected {other:?}"),
        });
        let output = wiiu_debug(&mock.address, arguments);
        assert!(output.status.success(), "{}", text(&output.stderr));
        assert_eq!(mock.thread.join().unwrap(), [request]);
    }
}

#[test]
fn rm_mv_and_mkdir_report_refusals_and_file_system_statuses() {
    let mock = serve(|_| Message::SdRemove(SdStatus::Refused));
    let output = wiiu_debug(&mock.address, &["sd", "rm", "/vol/external01/a"]);
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("refused"));
    mock.thread.join().unwrap();

    let mock = serve(|_| Message::SdRename(SdStatus::Failed(0xffff_fff0)));
    let output = wiiu_debug(
        &mock.address,
        &["sd", "mv", "/vol/external01/a", "/vol/external01/b"],
    );
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("0xfffffff0"));
    mock.thread.join().unwrap();
}

#[test]
fn paths_outside_the_card_never_reach_the_agent() {
    for arguments in [
        ["sd", "rm", "/vol/external01"],
        ["sd", "rm", "/vol/system/logs"],
        ["sd", "mkdir", "/vol/storage_mlc01/a"],
    ] {
        let mock = serve(|request| panic!("unexpected {request:?}"));
        let output = wiiu_debug(&mock.address, &arguments);
        assert!(!output.status.success(), "{arguments:?}");
        assert!(
            text(&output.stderr).contains("canonical paths under /vol/external01"),
            "{}",
            text(&output.stderr)
        );
        assert!(mock.thread.join().unwrap().is_empty());
    }
}
