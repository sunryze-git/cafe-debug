//! The recorder against synthetic lines, and what the store reads back

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use history::{Recorder, SessionInfo, Stamp, Store};
use logs::{Origin, Raw, Source};

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "history-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));

        let _ = fs::remove_dir_all(&path);
        Scratch(path)
    }

    fn recorder(&self) -> Recorder {
        Recorder::new(self.0.clone(), "192.168.1.20")
    }

    fn store(&self) -> Store {
        Store::new(self.0.clone())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const CET: i32 = 3600;

/// 21:00:00 on 2026-11-08 plus `seconds`
fn at(seconds: i64) -> Stamp {
    Stamp::from_local((2026, 11, 8), (21, 0, 0, 0), CET).plus_millis(seconds * 1000)
}

fn clock(uptime: i64, separator: char) -> String {
    format!(
        "{:02}{separator}{:02}{separator}{:02}{separator}000",
        uptime / 3600,
        uptime / 60 % 60,
        uptime % 60
    )
}

fn iosu(uptime: i64, text: &str) -> String {
    format!("{}: {text}", clock(uptime, ':'))
}

fn powerpc(uptime: i64, text: &str) -> String {
    format!("{}: {text}", clock(uptime, ';'))
}

fn syslog(recorder: &Recorder, stamp: Stamp, text: &str) {
    recorder.record_at(
        stamp,
        Raw::Line {
            source: Source::Syslog,
            text,
        },
    );
}

fn program(recorder: &Recorder, stamp: Stamp, text: &str) {
    recorder.record_at(
        stamp,
        Raw::Line {
            source: Source::Program,
            text,
        },
    );
}

fn note(recorder: &Recorder, stamp: Stamp, text: &str) {
    recorder.record_at(stamp, Raw::Note(text));
}

fn sessions(scratch: &Scratch) -> Vec<SessionInfo> {
    scratch.store().sessions()
}

const MEMORY_CAUSE: &str =
    "Core1: Instruction at 0x0C000284 (from SRR0) invalid access of 0x000003A4 (value from DAR)";

/// The syslog lines of a crash at `uptime` seconds, up to MCP's fatal error line
fn crash_lines(uptime: i64) -> Vec<String> {
    vec![
        powerpc(uptime, "ProcUI: Releasing foreground"),
        MEMORY_CAUSE.to_string(),
        "--Proc15-Core1--------- OSContext 0x100457E0 --------------------".to_string(),
        powerpc(uptime, "tag1  = 0x4F53436F (expecting 0x4F53436F)"),
        powerpc(uptime, "LR    = 0x0C000284 safe|main+0x198"),
        powerpc(uptime, "SRR0  = 0x0C000284 safe|main+0x198"),
        powerpc(uptime, "SRR1  = 0x0000D072"),
        "--Stack Trace--------------------------".to_string(),
        "Address:      Back Chain    LR Save".to_string(),
        powerpc(
            uptime,
            "0x1052ccb0:   0x1052ccd8    0x0c000284 safe|main+0x198",
        ),
        powerpc(
            uptime,
            "0x1052ccd8:   0x00000000    0x0c000048 safe|init_core+0x10",
        ),
        iosu(uptime, "COS encountered unrecoverable error..."),
    ]
}

fn count_line(uptime: i64, count: u32) -> String {
    iosu(
        uptime,
        &format!("MCP: life time number of fatal errors - {count}"),
    )
}

fn feed(recorder: &Recorder, first: i64, lines: &[String]) {
    for (index, line) in lines.iter().enumerate() {
        syslog(recorder, at(first + index as i64), line);
    }
}

#[test]
fn lines_are_written_with_a_stamp_and_read_back() {
    let scratch = Scratch::new("lines");
    let recorder = scratch.recorder();
    let line = iosu(58, "MCP: Hello there");
    recorder.record_at(
        Stamp::from_local((2026, 11, 8), (21, 18, 1, 234), CET),
        Raw::Line {
            source: Source::Syslog,
            text: &line,
        },
    );

    recorder.finish();

    let sessions = sessions(&scratch);
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, "2026-11-08_21-18-01");
    let file = fs::read_to_string(scratch.0.join("2026-11-08_21-18-01/syslog.log")).unwrap();
    assert_eq!(
        file,
        "2026-11-08T21:18:01.234+01:00 00:00:58:000: MCP: Hello there\n"
    );

    let lines = scratch.store().lines("2026-11-08_21-18-01");
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].text, "MCP: Hello there");
    assert_eq!(lines[0].uptime.map(|uptime| uptime.millis), Some(58_000));
}

#[test]
fn session_json_describes_the_session() {
    let scratch = Scratch::new("describe");
    let recorder = scratch.recorder();
    note(&recorder, at(0), "connected from 192.168.1.21");
    syslog(&recorder, at(1), &iosu(5, "MCP: first"));
    syslog(&recorder, at(31), &iosu(35, "MCP: last"));
    recorder.finish();

    let session = &sessions(&scratch)[0];
    assert_eq!(session.start, at(0));
    assert_eq!(session.end, at(31));
    assert_eq!(session.duration_millis(), 31_000);
    assert_eq!(session.console, "192.168.1.21");
    assert_eq!(session.last_uptime_ms, Some(35_000));
    assert!(session.programs.is_empty());
    assert!(session.crashes.is_empty());
}

#[test]
fn the_two_logs_are_two_files_and_read_back_in_order() {
    let scratch = Scratch::new("two");
    let recorder = scratch.recorder();
    syslog(&recorder, at(0), &iosu(5, "MCP: one"));
    program(&recorder, at(1), "program says hi");
    syslog(&recorder, at(2), &iosu(7, "MCP: three"));
    recorder.finish();

    let directory = scratch.0.join(&sessions(&scratch)[0].id);
    let program_file = fs::read_to_string(directory.join("program.log")).unwrap();
    assert!(program_file.ends_with("program says hi\n"));
    let texts: Vec<String> = scratch
        .store()
        .lines(&sessions(&scratch)[0].id)
        .into_iter()
        .map(|line| line.text)
        .collect();
    assert_eq!(texts, ["MCP: one", "program says hi", "MCP: three"]);
}

#[test]
fn notes_are_recorded_as_toolkit_lines() {
    let scratch = Scratch::new("notes");
    let recorder = scratch.recorder();
    note(&recorder, at(0), "connected from 192.168.1.20");
    syslog(&recorder, at(1), &iosu(5, "MCP: one"));
    note(&recorder, at(2), "disconnected");
    recorder.finish();

    let lines = scratch.store().lines(&sessions(&scratch)[0].id);
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0].origin, Origin::Toolkit);
    assert_eq!(lines[0].text, "Connected from 192.168.1.20");
    assert_eq!(lines[2].text, "Disconnected");
}

#[test]
fn an_uptime_going_back_starts_a_new_session() {
    let scratch = Scratch::new("reboot");
    let recorder = scratch.recorder();
    note(&recorder, at(0), "connected from 192.168.1.20");
    syslog(&recorder, at(1), &iosu(100, "MCP: before"));
    syslog(&recorder, at(2), &iosu(101, "MCP: still before"));
    note(&recorder, at(60), "disconnected");
    note(&recorder, at(90), "connected from 192.168.1.20");
    syslog(&recorder, at(91), &powerpc(1, "ProcUI: booting"));
    syslog(&recorder, at(92), &iosu(3, "MCP: after"));
    recorder.finish();

    let found = sessions(&scratch);
    assert_eq!(found.len(), 2);
    let (new, old) = (&found[0], &found[1]);
    assert_eq!(old.start, at(0));
    assert_eq!(old.end, at(60));
    assert_eq!(new.start, at(90));
    let new_lines: Vec<String> = scratch
        .store()
        .lines(&new.id)
        .into_iter()
        .map(|line| line.text)
        .collect();
    assert_eq!(
        new_lines,
        [
            "Connected from 192.168.1.20",
            "ProcUI: booting",
            "MCP: after"
        ]
    );
}

#[test]
fn a_reboot_without_a_new_connection_is_found_by_the_uptime() {
    let scratch = Scratch::new("quiet-reboot");
    let recorder = scratch.recorder();
    syslog(&recorder, at(0), &iosu(500, "MCP: before"));
    syslog(&recorder, at(10), &iosu(510, "MCP: before"));
    syslog(&recorder, at(20), &iosu(2, "MCP: after"));
    recorder.finish();

    let found = sessions(&scratch);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].start, at(20));
}

#[test]
fn lines_a_little_out_of_order_stay_in_the_session() {
    let scratch = Scratch::new("out-of-order");
    let recorder = scratch.recorder();
    syslog(&recorder, at(0), &iosu(500, "MCP: one"));
    syslog(&recorder, at(1), &iosu(498, "MCP: two"));
    recorder.finish();
    assert_eq!(sessions(&scratch).len(), 1);
}

#[test]
fn a_new_connection_of_the_same_boot_keeps_the_session() {
    let scratch = Scratch::new("reconnect");
    let recorder = scratch.recorder();
    note(&recorder, at(0), "connected from 192.168.1.20");
    syslog(&recorder, at(1), &iosu(100, "MCP: one"));
    note(&recorder, at(30), "disconnected");
    note(&recorder, at(40), "connected from 192.168.1.20");
    syslog(&recorder, at(41), &iosu(140, "MCP: two"));
    recorder.finish();

    let found = sessions(&scratch);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].end, at(41));
    assert_eq!(scratch.store().lines(&found[0].id).len(), 5);
}

#[test]
fn a_new_connection_after_a_reboot_the_uptime_does_not_show_starts_a_new_session() {
    let scratch = Scratch::new("missed-reboot");
    let recorder = scratch.recorder();
    note(&recorder, at(0), "connected from 192.168.1.20");
    syslog(&recorder, at(1), &iosu(20, "MCP: before"));
    note(&recorder, at(5), "disconnected");
    // 10 minutes later the uptime is 5 minutes, higher than the 20 s seen before but far from 10 minutes more
    note(&recorder, at(605), "connected from 192.168.1.20");
    syslog(&recorder, at(606), &iosu(300, "MCP: after"));
    recorder.finish();

    let found = sessions(&scratch);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].start, at(605));
}

#[test]
fn a_new_run_continues_the_boot_it_finds() {
    let scratch = Scratch::new("resume");
    let first = scratch.recorder();
    syslog(&first, at(0), &iosu(100, "MCP: before"));
    first.finish();
    drop(first);

    let second = scratch.recorder();
    note(&second, at(20), "connected from 192.168.1.20");
    syslog(&second, at(21), &iosu(121, "MCP: after"));
    second.finish();

    let found = sessions(&scratch);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].end, at(21));
    assert_eq!(scratch.store().lines(&found[0].id).len(), 3);
}

#[test]
fn a_new_run_after_a_reboot_starts_a_session() {
    let scratch = Scratch::new("no-resume");
    let first = scratch.recorder();
    syslog(&first, at(0), &iosu(100, "MCP: before"));
    first.finish();
    drop(first);

    let second = scratch.recorder();
    syslog(&second, at(20), &iosu(8, "MCP: after"));
    second.finish();
    assert_eq!(sessions(&scratch).len(), 2);
}

#[test]
fn two_sessions_in_one_second_have_their_own_directories() {
    let scratch = Scratch::new("same-second");
    let recorder = scratch.recorder();
    syslog(&recorder, at(0), &iosu(500, "MCP: before"));
    syslog(&recorder, at(0), &iosu(2, "MCP: after"));
    recorder.finish();

    let mut ids: Vec<String> = sessions(&scratch).into_iter().map(|info| info.id).collect();
    ids.sort();
    assert_eq!(ids, ["2026-11-08_21-00-00", "2026-11-08_21-00-00-2"]);
}

#[test]
fn lines_without_an_iosu_uptime_are_not_lost_when_the_boot_stays_unknown() {
    let scratch = Scratch::new("no-iosu");
    let recorder = scratch.recorder();

    for second in 0..12 {
        syslog(&recorder, at(second), &powerpc(second, "ProcUI: tick"));
    }

    recorder.finish();
    let found = sessions(&scratch);
    assert_eq!(found.len(), 1);
    assert_eq!(scratch.store().lines(&found[0].id).len(), 12);
}

#[test]
fn launched_programs_come_from_mcp() {
    let scratch = Scratch::new("programs");
    let recorder = scratch.recorder();
    syslog(&recorder, at(0), &iosu(40, "MCP: Preparing safe.rpx"));
    syslog(
        &recorder,
        at(5),
        &iosu(45, "MCP: did not find 'preload.txt'"),
    );

    syslog(&recorder, at(9), &iosu(49, "MCP: Preparing celeste.rpx"));
    syslog(&recorder, at(10), &iosu(50, "FSA: Preparing nothing"));
    syslog(&recorder, at(11), &iosu(51, "MCP: Preparing the files"));
    recorder.finish();

    let session = &sessions(&scratch)[0];
    let launched: Vec<(&str, Stamp)> = session
        .programs
        .iter()
        .map(|program| (program.name.as_str(), program.time))
        .collect();
    assert_eq!(launched, [("safe.rpx", at(0)), ("celeste.rpx", at(9))]);
}

#[test]
fn a_crash_in_the_log_is_recorded_with_its_text_and_summary() {
    let scratch = Scratch::new("crash");
    let recorder = scratch.recorder();
    syslog(&recorder, at(0), &iosu(40, "MCP: Preparing celeste.rpx"));
    feed(&recorder, 10, &crash_lines(50));
    syslog(&recorder, at(30), &count_line(70, 286));
    recorder.finish();

    let session = &sessions(&scratch)[0];
    assert_eq!(session.crashes.len(), 1);
    let crash = &session.crashes[0];
    assert_eq!(crash.n, 1);
    assert_eq!(crash.title, "Invalid memory access");
    assert_eq!(crash.detail, "Address 0x000003a4 (null + 0x3a4)");
    assert_eq!(crash.program, "safe.rpx");
    assert_eq!(crash.lifetime_number, Some(286));
    assert_eq!(crash.time, at(11));

    let text = scratch.store().crash_text(&session.id, 1).unwrap();
    assert!(text.contains("Core1: Instruction at 0x0C000284"));
    assert!(text.contains("life time number of fatal errors - 286"));
    let json = fs::read_to_string(scratch.0.join(&session.id).join("crashes/1.json")).unwrap();
    let from_file: history::CrashRecord = serde_json::from_str(&json).unwrap();
    assert_eq!(&from_file, crash);
}

#[test]
fn an_abort_is_recorded_with_the_lines_before_the_fatal_error_line() {
    let scratch = Scratch::new("abort");
    let recorder = scratch.recorder();
    syslog(&recorder, at(0), &iosu(40, "MCP: Preparing safe.rpx"));
    let lines = [
        powerpc(50, "Abort called."),
        "OSPanic in \"OSFatal.c\" at line 103 on thread = 0x12414420.".to_string(),
        "--Proc15-Core1--------- OSContext 0x12414420 --------------------".to_string(),
        powerpc(
            50,
            "SRR0  = 0x0103D2FC coreinit.rpl|__OSUnlockScheduler+0x81C",
        ),
        "Address:      Back Chain    LR Save".to_string(),
        powerpc(
            50,
            "0x12c14168:   0x12c14170    0x0c6eb108 safe|__wut__abort+0x30",
        ),
        iosu(51, "COS encountered unrecoverable error..."),
    ];

    feed(&recorder, 10, &lines);
    recorder.finish();

    let session = &sessions(&scratch)[0];
    assert_eq!(session.crashes.len(), 1);
    assert_eq!(session.crashes[0].title, "Abort");
    assert_eq!(session.crashes[0].detail, "Abort called.");
    assert_eq!(session.crashes[0].program, "safe.rpx");
    let text = scratch.store().crash_text(&session.id, 1).unwrap();
    assert!(text.contains("00;00;50;000: Abort called."));
    assert!(text.ends_with("COS encountered unrecoverable error...\n"));
}

#[test]
fn the_crashes_of_all_sessions_are_listed_newest_first() {
    let scratch = Scratch::new("all-crashes");
    let recorder = scratch.recorder();
    feed(&recorder, 0, &crash_lines(50));
    syslog(&recorder, at(20), &count_line(60, 285));
    syslog(&recorder, at(99), &iosu(4, "MCP: booting"));
    feed(&recorder, 100, &crash_lines(5));
    syslog(&recorder, at(120), &count_line(15, 286));
    recorder.finish();

    let store = scratch.store();
    let crashes = store.crashes();
    assert_eq!(crashes.len(), 2);
    assert_eq!(crashes[0].record.lifetime_number, Some(286));
    assert_eq!(crashes[1].record.lifetime_number, Some(285));
    assert_ne!(crashes[0].session, crashes[1].session);
    assert_eq!(crashes[0].record.n, 1);
}

#[test]
fn a_crash_that_takes_more_lines_is_written_again() {
    let scratch = Scratch::new("growing");
    let recorder = scratch.recorder();
    feed(&recorder, 0, &crash_lines(50));
    let session = sessions(&scratch).remove(0);
    assert_eq!(session.crashes[0].lifetime_number, None);
    let before = scratch.store().crash_text(&session.id, 1).unwrap();

    syslog(&recorder, at(20), &count_line(60, 286));
    let session = sessions(&scratch).remove(0);
    assert_eq!(session.crashes.len(), 1);
    assert_eq!(session.crashes[0].lifetime_number, Some(286));
    let after = scratch.store().crash_text(&session.id, 1).unwrap();
    assert!(after.len() > before.len());
}

#[test]
fn the_agents_report_is_the_text_of_a_crash_the_log_found() {
    let scratch = Scratch::new("agent-merge");
    let recorder = scratch.recorder();
    feed(&recorder, 0, &crash_lines(50));
    let agent_text = format!("agent copy\n{}", crash_lines(50).join("\n"));
    recorder.agent_crash_at(at(14), 3, &agent_text);
    recorder.finish();

    let session = &sessions(&scratch)[0];
    assert_eq!(session.crashes.len(), 1);
    assert_eq!(session.crashes[0].agent_number, Some(3));
    assert_eq!(session.crashes[0].time, at(1));
    assert_eq!(
        scratch.store().crash_text(&session.id, 1).unwrap(),
        agent_text
    );
}

#[test]
fn the_same_report_sent_again_is_recorded_once() {
    let scratch = Scratch::new("agent-twice");
    let recorder = scratch.recorder();
    syslog(&recorder, at(0), &iosu(40, "MCP: Preparing safe.rpx"));
    let text = crash_lines(50).join("\n");
    recorder.agent_crash_at(at(10), 1, &text);
    recorder.agent_crash_at(at(500), 1, &text);
    recorder.finish();

    let session = &sessions(&scratch)[0];
    assert_eq!(session.crashes.len(), 1);
    assert_eq!(session.crashes[0].agent_number, Some(1));
}

#[test]
fn a_report_of_the_agent_alone_is_a_crash() {
    let scratch = Scratch::new("agent-alone");
    let recorder = scratch.recorder();
    syslog(&recorder, at(0), &iosu(40, "MCP: Preparing safe.rpx"));
    recorder.agent_crash_at(at(10), 1, &crash_lines(50).join("\n"));
    recorder.agent_crash_at(at(900), 2, &crash_lines(950).join("\n"));
    recorder.finish();

    let session = &sessions(&scratch)[0];
    assert_eq!(session.crashes.len(), 2);
    assert_eq!(session.crashes[1].n, 2);
    assert_eq!(session.crashes[1].time, at(900));
}

#[test]
fn a_report_before_the_first_line_waits_for_its_session() {
    let scratch = Scratch::new("agent-early");
    let recorder = scratch.recorder();
    recorder.agent_crash_at(at(0), 1, &crash_lines(50).join("\n"));
    assert!(sessions(&scratch).is_empty());
    syslog(&recorder, at(1), &iosu(60, "MCP: hello"));
    recorder.finish();

    let session = &sessions(&scratch)[0];
    assert_eq!(session.crashes.len(), 1);
    assert_eq!(session.crashes[0].agent_number, Some(1));
}

#[test]
fn a_directory_that_cannot_be_written_stops_the_recording_without_failing() {
    let scratch = Scratch::new("unwritable");
    fs::write(&scratch.0, "a file where the directory should be").unwrap();
    let recorder = scratch.recorder();
    syslog(&recorder, at(0), &iosu(5, "MCP: one"));
    syslog(&recorder, at(1), &iosu(6, "MCP: two"));
    recorder.agent_crash_at(at(2), 1, "text");
    recorder.finish();
    assert!(scratch.store().sessions().is_empty());
}

#[test]
fn nothing_is_read_from_a_store_that_does_not_exist() {
    let scratch = Scratch::new("missing");
    assert!(sessions(&scratch).is_empty());
    assert!(scratch.store().crashes().is_empty());
    assert!(scratch.store().lines("nothing").is_empty());
    assert_eq!(scratch.store().crash_text("nothing", 1), None);
}
