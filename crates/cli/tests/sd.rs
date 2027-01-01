//! `sd pull`, `put`, `rm`, `mv` and `mkdir` against a mock agent on a loopback port
use std::collections::HashMap;
use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use protocol::{ErrorCode, Frame, Message, Request, SdEntry, SdList, SdRead, SdStatus, SdWrite};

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
    contents: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    damage: bool,
) -> impl FnMut(&Request) -> Message + Send + 'static {
    move |request| {
        let mut files = contents.lock().unwrap();
        match request {
            Request::WriteSd { path, offset, data } => {
                let file = files.entry(path.clone()).or_default();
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
            Request::ReadSd {
                path,
                offset,
                length,
            } => {
                let Some(file) = files.get(path) else {
                    return Message::SdRead(SdRead::Failed(0xfffc_ffe9));
                };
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
            Request::RenameSd { from, to } => {
                if files.contains_key(to) {
                    return Message::SdRename(SdStatus::Failed(0xfffc_ffeau32));
                }
                match files.remove(from) {
                    Some(file) => {
                        files.insert(to.clone(), file);
                        Message::SdRename(SdStatus::Done)
                    }
                    None => Message::SdRename(SdStatus::Failed(0xfffc_ffe9)),
                }
            }
            Request::RemoveSd { path } => {
                if files.remove(path).is_some() {
                    Message::SdRemove(SdStatus::Done)
                } else {
                    Message::SdRemove(SdStatus::Failed(0xfffc_ffe9))
                }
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
    assert_eq!(contents.lock().unwrap()["/vol/external01/apps/a.bin"], data);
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
    assert!(requests.iter().any(|request| matches!(
        request,
        Request::ReadSd {
            offset: 0x20000,
            ..
        }
    )));
    assert!(
        matches!(requests.last(), Some(Request::RenameSd { to, .. }) if to == "/vol/external01/apps/a.bin")
    );
}

#[test]
fn a_failed_publish_restores_the_previous_file() {
    let destination = "/vol/external01/apps/keep.bin";
    let local = TempFile::new("rollback", b"replacement");
    let contents = Arc::new(Mutex::new(HashMap::from([(
        destination.into(),
        b"original".to_vec(),
    )])));
    let mut answer = card(Arc::clone(&contents), false);
    let mock = serve(move |request| match request {
        Request::RenameSd { from, to } if from.ends_with(".tmp") && to == destination => {
            Message::SdRename(SdStatus::Failed(0xfffc_ffe0))
        }
        _ => answer(request),
    });
    let output = wiiu_debug(&mock.address, &["sd", "put", local.path(), destination]);
    assert!(!output.status.success());
    let requests = mock.thread.join().unwrap();
    assert!(
        matches!(requests.last(), Some(Request::RenameSd { from, to }) if from.ends_with(".bak") && to == destination)
    );
    assert_eq!(contents.lock().unwrap()[destination], b"original");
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
    let requests = mock.thread.join().unwrap();
    assert!(requests.iter().any(
        |request| matches!(request, Request::RenameSd { to, .. } if to == "/vol/external01/empty")
    ));
    assert_eq!(
        contents.lock().unwrap()["/vol/external01/empty"],
        Vec::<u8>::new()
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
    let mock = serve(|request| match request {
        Request::ReadSd { .. } => Message::SdRead(SdRead::Failed(0xfffc_ffe9)),
        Request::WriteSd { .. } => Message::SdWrite(SdWrite::Refused),
        Request::RemoveSd { .. } => Message::SdRemove(SdStatus::Done),
        other => panic!("unexpected {other:?}"),
    });
    let output = wiiu_debug(
        &mock.address,
        &["sd", "put", local.path(), "/vol/external01/a.bin"],
    );
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("refused"));
    mock.thread.join().unwrap();

    let mock = serve(|request| match request {
        Request::ReadSd { .. } => Message::SdRead(SdRead::Failed(0xfffc_ffe9)),
        Request::WriteSd { .. } => Message::SdWrite(SdWrite::Failed(0xffff_fff0)),
        Request::RemoveSd { .. } => Message::SdRemove(SdStatus::Done),
        other => panic!("unexpected {other:?}"),
    });
    let output = wiiu_debug(
        &mock.address,
        &["sd", "put", local.path(), "/vol/external01/missing/a.bin"],
    );
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("0xfffffff0"));
    mock.thread.join().unwrap();
}

#[test]
fn interrupted_put_never_writes_the_destination() {
    let local = TempFile::new("preserve", b"replacement");
    let destination = "/vol/external01/apps/keep.bin";
    let mock = serve(move |request| match request {
        Request::ReadSd { path, .. } if path == destination => Message::SdRead(SdRead::Data {
            size: 8,
            bytes: b"original".to_vec(),
        }),
        Request::ReadSd { .. } => Message::SdRead(SdRead::Failed(0xfffc_ffe9)),
        Request::WriteSd { .. } => Message::SdWrite(SdWrite::Failed(0xffff_fff0)),
        Request::RemoveSd { .. } => Message::SdRemove(SdStatus::Done),
        other => panic!("unexpected {other:?}"),
    });
    let output = wiiu_debug(&mock.address, &["sd", "put", local.path(), destination]);
    assert!(!output.status.success());
    let requests = mock.thread.join().unwrap();
    assert!(
        requests
            .iter()
            .any(|request| matches!(request, Request::WriteSd { path, .. } if path != destination))
    );
    assert!(
        !requests
            .iter()
            .any(|request| matches!(request, Request::WriteSd { path, .. } if path == destination))
    );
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

fn entry(name: &str, size: u32, directory: bool) -> SdEntry {
    SdEntry {
        name: name.into(),
        size,
        directory,
    }
}

fn listing(entries: Vec<SdEntry>) -> Message {
    Message::SdList(SdList::Entries {
        next_offset: None,
        entries,
    })
}

fn whole(bytes: &[u8]) -> Message {
    Message::SdRead(SdRead::Data {
        size: bytes.len() as u32,
        bytes: bytes.to_vec(),
    })
}

/// FSA's NOT_FOUND
const MISSING: u32 = 0xfffcffe9;

/// A small tree below `/vol/system_slc`: two files, a folder with one file and an empty folder
fn tree(request: &Request) -> Message {
    match request {
        Request::ListSd { path, .. } => match path.as_str() {
            "/vol/system_slc" => listing(vec![
                entry("rights", 0, true),
                entry("empty", 0, true),
                entry("a.bin", 5, false),
                entry("a.bin.part", 4, false),
            ]),
            "/vol/system_slc/rights" => listing(vec![entry("t.tik", 3, false)]),
            "/vol/system_slc/empty" => listing(Vec::new()),
            _ => Message::SdList(SdList::Failed(MISSING)),
        },
        Request::ReadSd { path, .. } => match path.as_str() {
            "/vol/system_slc/a.bin" => whole(b"hello"),
            "/vol/system_slc/a.bin.part" => whole(b"real"),
            "/vol/system_slc/rights/t.tik" => whole(b"tik"),
            _ => Message::SdRead(SdRead::Failed(MISSING)),
        },
        other => panic!("unexpected {other:?}"),
    }
}

/// A local folder that does not exist yet
struct TempFolder(PathBuf);

impl TempFolder {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("cafe-debug-pull-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        Self(path)
    }

    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn reads(requests: &[Request]) -> usize {
    requests
        .iter()
        .filter(|request| matches!(request, Request::ReadSd { .. }))
        .count()
}

#[test]
fn pull_copies_a_tree_and_keeps_files_that_are_already_there() {
    let local = TempFolder::new("tree");

    let mock = serve(tree);
    let output = wiiu_debug(
        &mock.address,
        &["sd", "pull", "/vol/system_slc/", local.path()],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(text(&output.stderr).contains("pulled 3 files (12 bytes), kept 0 already present"));
    assert_eq!(fs::read(local.0.join("a.bin")).unwrap(), b"hello");
    assert_eq!(fs::read(local.0.join("a.bin.part")).unwrap(), b"real");
    assert_eq!(fs::read(local.0.join("rights/t.tik")).unwrap(), b"tik");
    assert!(local.0.join("empty").is_dir());
    assert!(!local.0.join("a.bin.part.part").exists());
    mock.thread.join().unwrap();

    let mock = serve(tree);
    let output = wiiu_debug(
        &mock.address,
        &["sd", "pull", "/vol/system_slc", local.path()],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(text(&output.stderr).contains("pulled 0 files (0 bytes), kept 3 already present"));
    assert_eq!(reads(&mock.thread.join().unwrap()), 0);

    // A short file is downloaded again, whatever an earlier run left in its partial file
    fs::write(local.0.join("a.bin"), b"he").unwrap();
    fs::write(local.0.join("a.bin.part.part"), b"stale").unwrap();
    let mock = serve(tree);
    let output = wiiu_debug(
        &mock.address,
        &["sd", "pull", "/vol/system_slc", local.path()],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(fs::read(local.0.join("a.bin")).unwrap(), b"hello");
    assert_eq!(fs::read(local.0.join("a.bin.part")).unwrap(), b"real");
    assert!(!local.0.join("a.bin.part.part").exists());
    assert_eq!(reads(&mock.thread.join().unwrap()), 1);
}

#[test]
fn pull_reports_entries_it_cannot_read_and_copies_the_rest() {
    let local = TempFolder::new("unreadable");
    let mock = serve(|request| match request {
        Request::ListSd { path, .. } if path == "/vol/system" => listing(vec![
            entry("locked", 0, true),
            entry("broken.bin", 0x20000, false),
            entry("ok.bin", 2, false),
        ]),
        Request::ListSd { .. } => Message::SdList(SdList::Failed(MISSING)),
        Request::ReadSd { path, offset, .. } if path == "/vol/system/broken.bin" => {
            if *offset == 0 {
                Message::SdRead(SdRead::Data {
                    size: 0x20000,
                    bytes: vec![0; 0x10000],
                })
            } else {
                Message::SdRead(SdRead::Failed(MISSING))
            }
        }
        _ => whole(b"ok"),
    });
    let output = wiiu_debug(&mock.address, &["sd", "pull", "/vol/system", local.path()]);
    mock.thread.join().unwrap();
    assert!(!output.status.success());
    let errors = text(&output.stderr);
    assert!(errors.contains("list /vol/system/locked"), "{errors}");
    assert!(errors.contains("read /vol/system/broken.bin"), "{errors}");
    assert!(errors.contains("2 entries could not be copied"), "{errors}");
    assert_eq!(fs::read(local.0.join("ok.bin")).unwrap(), b"ok");
    assert!(!local.0.join("broken.bin").exists());
    assert!(!local.0.join("broken.bin.part").exists());
}

#[test]
fn pull_stops_when_the_connection_fails() {
    let local = TempFolder::new("connection");
    let mock = serve(|request| match request {
        Request::ListSd { .. } => listing(vec![entry("a", 4, false), entry("b", 4, false)]),
        // Fewer bytes than the size promises, which the client cannot trust
        _ => Message::SdRead(SdRead::Data {
            size: 4,
            bytes: vec![0],
        }),
    });
    let output = wiiu_debug(&mock.address, &["sd", "pull", "/vol/system", local.path()]);
    assert!(!output.status.success());
    assert_eq!(reads(&mock.thread.join().unwrap()), 1);
    assert_eq!(fs::read_dir(&local.0).unwrap().count(), 0);
}

#[test]
fn pull_of_a_path_that_is_not_a_folder_makes_nothing() {
    let local = TempFolder::new("file");
    let mock = serve(tree);
    let output = wiiu_debug(
        &mock.address,
        &["sd", "pull", "/vol/system_slc/a.bin", local.path()],
    );
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("0xfffcffe9"));
    assert!(!local.0.exists());
    mock.thread.join().unwrap();
}

#[test]
fn pull_refuses_names_that_would_leave_the_local_folder() {
    for name in ["..", "../escape", "/tmp/escape", "a\\b"] {
        let local = TempFolder::new("escape");
        let mock = serve(move |request| match request {
            Request::ListSd { .. } => listing(vec![entry(name, 1, false)]),
            other => panic!("unexpected {other:?}"),
        });
        let output = wiiu_debug(&mock.address, &["sd", "pull", "/vol/system", local.path()]);
        assert!(!output.status.success(), "{name}");
        assert!(!local.0.exists(), "{name}");
        mock.thread.join().unwrap();
    }
}
