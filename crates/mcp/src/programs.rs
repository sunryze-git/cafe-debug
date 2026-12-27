//! What the console is doing, and the tools that start, leave and watch programs
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use logs::Ports;
use protocol::SdRead;
use remote::{Program, ProgramInfo, TitleKind};
use runner::{Outcome, RunOptions, Stage};
use serde_json::{Value, json};

use crate::agent::{check_sd_path, summary};
use crate::console::{CONNECT_TIMEOUT, Call, Change, Console, NoRemote, lock};
use crate::log_buffer::{Filter, LogBuffer, Source};
use crate::tools::{Effect, Output, Tool, arguments};

/// How long the frames are counted for
const SAMPLE: Duration = Duration::from_millis(500);
const POLL: Duration = Duration::from_secs(1);
/// How long a running program takes to close when another one is started. Later, it was not going to close.
const CLOSING: Duration = Duration::from_secs(15);
/// Some clients give up on a tool after a minute
const START_TIMEOUT: u64 = 50;
/// The logs stop being received when nobody has read them for this long
const LOG_IDLE: Duration = Duration::from_secs(600);
const LOG_POLL: Duration = Duration::from_millis(100);
const LOG_TAIL: usize = 40;
/// The Wii U Menu of any region
const MENU: u64 = 0x0005_0010_1004_0000;
const REGION_BITS: u64 = 0x300;
const SD_PREFIX: &str = "/vol/external01/";

pub fn tools() -> Vec<Tool> {
    let program = json!({"type": "string", "minLength": 1, "description": "Local .rpx or .wuhb"});
    let wait = json!({"type": "integer", "minimum": 0, "maximum": 600, "default": START_TIMEOUT,
        "description": "How long to wait for it to draw. Loading goes on after that; console_status shows it"});
    let elf = json!({"type": "string", "minLength": 1, "description": "Local .elf or .rpx with debug information, for source lines in a crash report"});
    let start = |name, description: &str, schema, run| Tool {
        name,
        description: description.to_owned(),
        effect: Effect::Disrupts,
        in_order: true,
        schema,
        run,
    };
    vec![
        Tool {
            effect: Effect::Reads,
            in_order: false,
            ..start(
                "console_status",
                "What the console is doing now: the running program, whether it draws and reads the GamePad, or that it crashed, is changing programs or cannot be reached, with what to do next. Start here, and use it when another tool fails. It waits for input that is being held.",
                arguments(json!({}), &[]),
                console_status,
            )
        },
        Tool {
            effect: Effect::Reads,
            ..start(
                "list_titles",
                "List the installed games, demos and system programs with their names and the title IDs start_title needs. Homebrew on the SD card is not in it; look in /vol/external01/wiiu/apps with list_sd.",
                arguments(
                    json!({
                        "search": {"type": "string", "minLength": 1, "description": "Only names with this text, in any case"},
                        "kind": {"type": "string", "enum": ["game", "demo", "system", "wii"]}
                    }),
                    &[],
                ),
                list_titles,
            )
        },
        start(
            "start_title",
            "Leave the running program and start an installed title. Returns once it draws; `started` is false when it was not seen running in time, and null without waiting. Titles of the kind wii cannot be started: the console cannot be reached in Wii mode.",
            arguments(
                json!({
                    "title_id": {"type": "string", "minLength": 16, "maxLength": 16, "description": "16 hexadecimal digits, from list_titles"},
                    "wait_seconds": wait
                }),
                &["title_id"],
            ),
            start_title,
        ),
        start(
            "start_sd_program",
            "Leave the running program and start homebrew that is on the console's SD card. Returns once it draws.",
            arguments(
                json!({
                    "path": {"type": "string", "minLength": SD_PREFIX.len() + 1, "maxLength": 255, "description": "Such as /vol/external01/wiiu/apps/hello.wuhb; .rpx or .wuhb"},
                    "wait_seconds": wait
                }),
                &["path"],
            ),
            start_sd_program,
        ),
        start(
            "go_to_menu",
            "Leave the running program and return to the Wii U Menu. Returns once the menu draws; its icons can take some seconds more.",
            arguments(json!({"wait_seconds": wait}), &[]),
            go_to_menu,
        ),
        start(
            "launch_program",
            "Upload a program from this PC and start it. Returns once it draws. To check a build by its log, use run_program instead.",
            arguments(
                json!({
                    "program": program,
                    "upload_timeout_seconds": {"type": "number", "minimum": 1, "maximum": 600, "default": 60},
                    "wait_seconds": wait
                }),
                &["program"],
            ),
            launch_program,
        ),
        start(
            "run_program",
            "Test a build: upload it, start it, and wait until its log has the text `until` and it has not crashed for settle_seconds. The result has the outcome (matched, crashed, timeout and others), the crash report and the end of the program's log. Other tools work once it is uploaded, so screenshots and input can drive the program. The program keeps running afterwards. A .wuhb runs inside a system title, so crash reports name its code `safe` or `safe.rpx`.",
            arguments(
                json!({
                    "program": program,
                    "until": {"type": "string", "minLength": 1, "description": "Exact text the program logs, over UDP or with OSReport"},
                    "out": {"type": "string", "minLength": 1, "description": "New local folder for the full logs and results"},
                    "timeout_seconds": {"type": "number", "minimum": 1, "maximum": 600, "default": 60, "description": "For everything, with the upload"},
                    "settle_seconds": {"type": "number", "minimum": 0, "maximum": 599, "default": 2},
                    "elf": elf
                }),
                &["program", "until", "out"],
            ),
            run_program,
        ),
        Tool {
            effect: Effect::Reads,
            in_order: false,
            ..start(
                "read_logs",
                "Read what the console logged since the last call. The first call starts receiving, so call it before the action whose log you want; it may also return some older lines. Lines from programs that log over the network are tagged [program], the system's own [PPC], [IOSU] or an Aroma module. Receiving stops after 10 minutes without a call.",
                arguments(
                    json!({
                        "wait_seconds": {"type": "number", "minimum": 0, "maximum": 300, "default": 2, "description": "How long to collect before returning"},
                        "until": {"type": "string", "minLength": 1, "description": "Return as soon as a line has this exact text, also one that came since the last call. Call it with wait_seconds 0 first to see only later ones"},
                        "contains": {"type": "string", "minLength": 1, "description": "Only return lines with this exact text. The others are discarded"},
                        "source": {"type": "string", "enum": ["all", "program", "system"], "default": "all"},
                        "max_lines": {"type": "integer", "minimum": 1, "maximum": 2000, "default": 200, "description": "The newest ones are returned"}
                    }),
                    &[],
                ),
                read_logs,
            )
        },
        start(
            "restart_console",
            "Restart the console and wait until it is back at the Wii U Menu, which takes about a minute. The menu can show that it is still loading for some seconds more. The way out of a crash or a program that hangs. Whatever runs is lost without saving.",
            arguments(
                json!({"wait_seconds": {"type": "integer", "minimum": 0, "maximum": 600, "default": START_TIMEOUT, "description": "The restart goes on after that; console_status shows when it is done"}}),
                &[],
            ),
            restart_console,
        ),
    ]
}

/// What the plugin says about the running program
struct Seen {
    info: ProgramInfo,
    at: Instant,
    /// None from a plugin that is too old to say
    program: Option<Program>,
}

impl Seen {
    fn is_covered(&self) -> bool {
        self.program
            .as_ref()
            .is_some_and(|program| !program.in_front)
    }

    fn started_after(&self, asked: Instant) -> bool {
        let since = asked.elapsed().as_millis();
        self.program
            .as_ref()
            .is_some_and(|program| u128::from(program.running_ms) <= since)
    }
}

/// Waits for the end of a change that is still going on. Starting something else during it crashes the program.
fn settle(console: &Console, call: &Call) -> Result<(), String> {
    while let Some((change, asked)) = console.recent_change() {
        if change == Change::Program && asked.elapsed() > CLOSING {
            break;
        }
        match look(console, call) {
            // Aroma starts another program first when the console starts
            Ok(seen)
                if seen.started_after(asked)
                    && !seen.is_covered()
                    && (change == Change::Program || is_menu(seen.info.title_id)) =>
            {
                console.change_is_over();
            }
            Err(error) if error.contains("crash_report") => return Err(error),
            _ => call.sleep(POLL)?,
        }
    }
    Ok(())
}

/// Aroma's WIILOAD plugin starts an upload in any case, which crashes a program that is covered. Without the
/// remote-control plugin there is no way to know.
fn check_upload(console: &Console, call: &Call) -> Result<(), String> {
    settle(console, call)?;
    let program = match console.remote_within(call, CONNECT_TIMEOUT) {
        Ok(mut remote) => remote.program(),
        Err(NoRemote::Failed(error)) => Err(error),
        Err(NoRemote::Refused(reason)) => return Err(reason),
    };
    match program {
        Ok(program) if !program.in_front => Err(remote::Error::Covered.to_string()),
        // No plugin, or one that cannot say it
        Ok(_)
        | Err(
            remote::Error::Connect { .. } | remote::Error::Version(_) | remote::Error::Unsupported,
        ) => call.check(),
        Err(error) => Err(console.explain(call, error)),
    }
}

fn look(console: &Console, call: &Call) -> Result<Seen, String> {
    let mut remote = console.remote(call)?;
    let info = remote.info().map_err(|error| error.to_string())?;
    let at = Instant::now();
    let program = match remote.program() {
        Ok(program) => Some(program),
        Err(remote::Error::Unsupported) => None,
        Err(error) => return Err(error.to_string()),
    };
    Ok(Seen { info, at, program })
}

fn is_menu(title_id: u64) -> bool {
    title_id & !REGION_BITS == MENU
}

fn describe(seen: &Seen) -> Value {
    let mut details = json!({"title_id": format!("{:016x}", seen.info.title_id)});
    if let Some(program) = &seen.program {
        details["name"] = match (program.name.as_str(), is_menu(seen.info.title_id)) {
            (_, true) => "Wii U Menu".into(),
            ("", false) => Value::Null,
            (name, false) => name.into(),
        };
        details["running_seconds"] = (program.running_ms / 1000).into();
        if !program.sd_path.is_empty() {
            details["sd_path"] = format!("{SD_PREFIX}{}", program.sd_path).into();
        }
    }
    details
}

fn console_status(console: &Console, call: &Call, _: &Value) -> Result<Output, String> {
    let (agent, seen) = std::thread::scope(|scope| {
        let agent = scope.spawn(|| -> Result<_, String> {
            let mut agent = console.agent(call)?;
            let name = agent.hello().map_err(|error| error.to_string())?.name;
            let crash = agent.crash_report().map_err(|error| error.to_string())?;
            Ok((name, crash))
        });
        let seen = look(console, call).and_then(|before| {
            call.sleep(SAMPLE)?;
            let mut remote = console.remote(call)?;
            let after = remote.info().map_err(|error| error.to_string())?;
            Ok((before, after, Instant::now()))
        });
        (agent.join().expect("the agent's thread"), seen)
    });
    call.check()?;

    let crash = agent
        .as_ref()
        .ok()
        .map(|(_, crash)| crash)
        .filter(|crash| crash.number != 0);
    let change = console.recent_change();
    let (state, next) = match (&agent, &seen, crash) {
        (_, _, Some(_)) => (
            "crashed",
            "crash_report has the reason. restart_console makes the console usable again",
        ),
        (Err(_), _, None) | (_, Err(_), None)
            if change.is_some_and(|(change, _)| change == Change::Restart) =>
        {
            (
                "restarting",
                "This is normal for up to a minute after a restart. Call console_status again in 10 seconds",
            )
        }
        (_, Ok((before, _, _)), None)
            if change.is_some_and(|(change, asked)| {
                change == Change::Program
                    && asked.elapsed() < CLOSING
                    && (before.is_covered() || !before.started_after(asked))
            }) =>
        {
            (
                "changing_program",
                "The program named here is closing. Call console_status again in 5 seconds",
            )
        }
        (Ok(_), Err(_), None) if change.is_some_and(|(change, _)| change == Change::Program) => (
            "changing_program",
            "Call console_status again in 5 seconds. If it stays so, look with screenshot: when the console says that it could not start the software, only restart_console helps",
        ),
        (_, Ok((before, after, _)), None) if after.title_id != before.info.title_id => (
            "changing_program",
            "Call console_status again in a few seconds",
        ),
        (_, Ok((before, _, _)), None) if before.is_covered() => (
            "covered",
            "The HOME Menu or a system message, such as an error or a required update, covers the program: look with screenshot. Input does not reach it and nothing can be started. If a program was just started or left, call console_status again in 5 seconds; otherwise a person must close it, or use restart_console",
        ),
        (_, Ok((before, after, _)), None)
            if after.tv_frames == before.info.tv_frames
                && after.gamepad_frames == before.info.gamepad_frames =>
        {
            (
                "not_drawing",
                "The program is loading or hangs. Games can load for 30 seconds without drawing: wait and call console_status again. If it still does not draw after a minute, use go_to_menu, then restart_console",
            )
        }
        (_, Ok(_), None) => ("running", "Use screenshot to see it"),
        (Ok(_), Err(_), None) => (
            "no_remote_control",
            "A program may be starting or ending: call console_status again in 10 seconds. If it stays so, the remote-control plugin is off or missing, and a person must turn it on in Aroma's plugin menu; or the program hangs, and restart_console helps",
        ),
        (Err(_), Err(_), None) => (
            "unreachable",
            "If the console was just restarted, call console_status again in 15 seconds. Otherwise a person must check that it is on, on the network and not in Wii mode",
        ),
    };

    let mut details = json!({"state": state, "next": next});
    match &agent {
        Ok((name, _)) => details["agent"] = name.as_str().into(),
        Err(error) => details["agent_error"] = error.as_str().into(),
    }
    if let Some(crash) = crash {
        details["crash"] = summary(&crash.text);
    }
    match &seen {
        Ok((before, after, after_at)) => {
            let seconds = (*after_at - before.at).as_secs_f64();
            let rate =
                |before: u32, after: u32| (f64::from(after.wrapping_sub(before)) / seconds).round();
            let mut program = describe(before);
            if state != "changing_program" {
                program["tv_frames_per_second"] =
                    rate(before.info.tv_frames, after.tv_frames).into();
                program["gamepad_frames_per_second"] =
                    rate(before.info.gamepad_frames, after.gamepad_frames).into();
                program["reads_gamepad"] =
                    (after.gamepad_reads != before.info.gamepad_reads).into();
            }
            details["program"] = program;
            if before.program.is_none() {
                details["remote_control_note"] = "The remote-control plugin on the console is old: titles cannot be listed or started".into();
            }
        }
        // While a change goes on, the error is expected and would only mislead
        Err(error) if crash.is_none() && !matches!(state, "restarting" | "changing_program") => {
            details["remote_control_error"] = error.as_str().into();
        }
        Err(_) => {}
    }
    Ok(details.into())
}

fn list_titles(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    let search = arguments["search"].as_str().map(str::to_lowercase);
    let kind = arguments["kind"].as_str();
    let mut titles = console
        .remote(call)?
        .titles()
        .map_err(|error| console.explain(call, error))?;
    titles.sort_by_key(|title| (title.name.is_empty(), title.name.to_lowercase()));
    let titles: Vec<_> = titles
        .iter()
        .filter(|title| {
            kind.is_none_or(|kind| kind == kind_name(title.kind))
                && search
                    .as_ref()
                    .is_none_or(|search| title.name.to_lowercase().contains(search))
        })
        .map(|title| {
            json!({
                "title_id": format!("{:016x}", title.id),
                "name": title.name,
                "kind": kind_name(title.kind)
            })
        })
        .collect();
    Ok(json!({"count": titles.len(), "titles": titles}).into())
}

fn kind_name(kind: TitleKind) -> &'static str {
    match kind {
        TitleKind::Game => "game",
        TitleKind::Demo => "demo",
        TitleKind::System => "system",
        TitleKind::Wii => "wii",
    }
}

fn wait_seconds(arguments: &Value) -> Duration {
    Duration::from_secs(arguments["wait_seconds"].as_u64().unwrap_or(START_TIMEOUT))
}

/// Waits until a program that started after `asked` and is the `expected` title draws
fn wait_for_program(
    console: &Console,
    call: &Call,
    asked: Instant,
    wait: Duration,
    expected: impl Fn(u64) -> bool,
) -> Result<Output, String> {
    if wait.is_zero() {
        return Ok(json!({
            "started": null,
            "note": "Asked for, without waiting to see whether it starts. console_status shows it"
        })
        .into());
    }
    let mut started = None;
    let mut covered = false;
    let mut last_error = None;
    while asked.elapsed() < wait {
        call.sleep(POLL)?;
        match look(console, call) {
            Ok(seen) => {
                covered = seen.is_covered();
                let is_new = seen.started_after(asked) && expected(seen.info.title_id);
                if is_new && seen.info.tv_frames.max(seen.info.gamepad_frames) > 0 {
                    let mut details = json!({"started": true, "drawing": true});
                    details["program"] = describe(&seen);
                    details["seconds"] = asked.elapsed().as_secs().into();
                    return Ok(details.into());
                }
                if is_new {
                    started = Some(describe(&seen));
                }
            }
            Err(error) => last_error = Some(error),
        }
        // A crash leaves nothing to wait for
        if let Some(error) = last_error.take_if(|error| error.contains("crash_report")) {
            return Err(error);
        }
    }
    call.check()?;
    if covered {
        return Ok(json!({
            "started": started.is_some(), "drawing": false,
            "note": "The HOME Menu or a system message, such as an error or a required update, covers the program: look with screenshot. Nothing else can be started now. A person must close it, or use restart_console"
        })
        .into());
    }
    Ok(match started {
        Some(program) => json!({
            "started": true, "drawing": false, "program": program,
            "note": "It started but has drawn nothing yet. console_status shows when it does"
        }),
        None => json!({
            "started": false,
            "note": "It was not seen running in this time. Look with screenshot: if the running program is still closing or asks something, answer it; if the console says that it could not start the software, only restart_console helps"
        }),
    }
    .into())
}

fn start_title(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    let text = arguments["title_id"].as_str().unwrap_or_default();
    let id = u64::from_str_radix(text, 16)
        .ok()
        .filter(|id| *id != 0)
        .ok_or("title_id must be 16 hexadecimal digits, from list_titles")?;
    start_and_wait(console, call, Some(id), wait_seconds(arguments))
}

fn go_to_menu(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    settle(console, call)?;
    let seen = look(console, call)?;
    if seen.is_covered() {
        return Err(remote::Error::Covered.to_string());
    }
    if is_menu(seen.info.title_id) {
        return Ok(json!({"already_there": true, "program": describe(&seen)}).into());
    }
    start_and_wait(console, call, None, wait_seconds(arguments))
}

fn start_and_wait(
    console: &Console,
    call: &Call,
    id: Option<u64>,
    wait: Duration,
) -> Result<Output, String> {
    settle(console, call)?;
    let mut remote = console.remote(call)?;
    let asked = Instant::now();
    remote
        .start_title(id)
        .map_err(|error| console.explain(call, error))?;
    console.asked_for(Change::Program);
    drop(remote);
    wait_for_program(console, call, asked, wait, |title| {
        id.map_or_else(|| is_menu(title), |id| title == id)
    })
}

fn start_sd_program(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    let path = arguments["path"].as_str().unwrap_or_default();
    check_sd_path(path)?;
    let relative = path.strip_prefix(SD_PREFIX).ok_or("path must be a file")?;
    // The plugin would start Aroma's empty wrapper for a file that is missing or no program
    let start = console
        .agent(call)?
        .read_sd(path, 0, 4)
        .map_err(|error| format!("{path}: {error}"))?;
    match start {
        SdRead::Data { bytes, .. } if matches!(bytes.as_slice(), b"WUHB" | b"\x7fELF") => {}
        SdRead::Data { .. } => return Err(format!("{path} is not a .rpx or .wuhb program")),
        SdRead::Refused => return Err(format!("the agent refused {path}")),
        SdRead::Failed(_) => {
            return Err(format!(
                "{path} is not a file on the SD card; list_sd shows what is"
            ));
        }
    }

    settle(console, call)?;
    let mut remote = console.remote(call)?;
    let asked = Instant::now();
    remote
        .start_file(relative)
        .map_err(|error| console.explain(call, error))?;
    console.asked_for(Change::Program);
    drop(remote);
    wait_for_program(console, call, asked, wait_seconds(arguments), |_| true)
}

fn launch_program(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    let program = Path::new(arguments["program"].as_str().unwrap_or_default());
    let timeout = arguments["upload_timeout_seconds"].as_f64().unwrap_or(60.0);
    check_upload(console, call)?;
    let turn = console.agent_turn(call)?;
    let receipt = runner::launch(
        &console.host,
        program,
        Duration::from_secs_f64(timeout),
        call.run.clone(),
    )?;
    let asked = Instant::now();
    console.asked_for(Change::Program);
    drop(turn);
    let mut output = wait_for_program(console, call, asked, wait_seconds(arguments), |_| true)?;
    output.details["uploaded_bytes"] = receipt.bytes.into();
    Ok(output)
}

fn run_program(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    let text = |key: &str| arguments[key].as_str().unwrap_or_default();
    let seconds = |key: &str, default| arguments[key].as_f64().unwrap_or(default);
    let options = RunOptions {
        program: text("program").into(),
        until: text("until").into(),
        timeout: Duration::from_secs_f64(seconds("timeout_seconds", 60.0)),
        settle: Duration::from_secs_f64(seconds("settle_seconds", 2.0)),
        out: text("out").into(),
        wiiload: "builtin".into(),
        elf: arguments["elf"].as_str().map(PathBuf::from),
        ports: Ports::default(),
    };
    if options.settle >= options.timeout {
        return Err("settle_seconds must be less than timeout_seconds".into());
    }

    check_upload(console, call)?;
    let _turn = console.agent_turn(call)?;
    // The run receives the logs itself, on the same ports
    lock(&console.logs).take();
    // From here on the program changes, and other tools may use it
    let (change, lets_others_go) = (console.change.clone(), call.lets_others_go.clone());
    let control = call.run.reporting_to(Arc::new(move |progress| {
        if progress.stage == Stage::Waiting && progress.matched_line.is_none() {
            *lock(&change) = Some((Change::Program, Instant::now()));
            lets_others_go.store(true, Ordering::Release);
        }
    }));
    let result = runner::execute(&console.host, options, control)?;
    let read = |name: &str| std::fs::read_to_string(result.out.join(name)).unwrap_or_default();
    let mut details = json!({
        "outcome": result.outcome,
        "elapsed_ms": result.elapsed_ms,
        "output_directory": result.out,
        "matched_line": result.matched_line,
        "log_tail": tail(&read("game.log"), LOG_TAIL)
    });
    // A program that logs with OSReport writes to the system log
    if details["log_tail"] == json!([]) {
        details["system_log_tail"] = tail(&read("aroma.log"), LOG_TAIL).into();
    }
    if let Some(error) = result.error {
        details["error"] = error.into();
    }
    if result.outcome == Outcome::Crashed {
        details["crash_report"] = read("crash-report.txt").into();
        details["next"] = "restart_console makes the console usable again".into();
    }
    Ok(details.into())
}

fn tail(text: &str, count: usize) -> Vec<&str> {
    let lines: Vec<_> = text.lines().collect();
    lines[lines.len().saturating_sub(count)..].to_vec()
}

fn read_logs(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    let filter = Filter {
        source: match arguments["source"].as_str() {
            Some("program") => Source::Program,
            Some("system") => Source::System,
            _ => Source::All,
        },
        contains: arguments["contains"].as_str(),
    };
    let until = arguments["until"].as_str().map(|text| Filter {
        source: Source::All,
        contains: Some(text),
    });
    let wait = Duration::from_secs_f64(arguments["wait_seconds"].as_f64().unwrap_or(2.0));
    let max = arguments["max_lines"].as_u64().unwrap_or(200) as usize;
    let end = Instant::now() + wait;

    let mut newly_started = false;
    let mut found = false;
    loop {
        let mut logs = lock(&console.logs);
        if logs
            .as_ref()
            .is_some_and(|logs| logs.last_read.elapsed() > LOG_IDLE)
        {
            *logs = None;
        }
        if logs.is_none() {
            *logs = Some(LogBuffer::start(&console.host, Ports::default())?);
            newly_started = true;
        }
        let buffer = logs.as_mut().expect("started above");
        buffer.last_read = Instant::now();
        found |= until.as_ref().is_some_and(|until| buffer.has(until));
        let failure = buffer.failure();
        if found || failure.is_some() || Instant::now() >= end {
            let mut details = buffer.take(&filter, max);
            if let Some(error) = failure {
                *logs = None;
                details["error"] = format!(
                    "receiving stopped after these lines: {error}. The next call starts it again"
                )
                .into();
            }
            details["started_receiving_now"] = newly_started.into();
            if until.is_some() {
                details["until_found"] = found.into();
            }
            return Ok(details.into());
        }
        drop(logs);
        call.sleep(LOG_POLL)?;
    }
}

/// Gives the log ports back when nobody reads the logs any more
pub fn release_idle_logs(console: &Console) {
    let mut logs = lock(&console.logs);
    if logs
        .as_ref()
        .is_some_and(|logs| logs.last_read.elapsed() > LOG_IDLE)
    {
        *logs = None;
    }
}

fn restart_console(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    console
        .agent(call)?
        .restart()
        .map_err(|error| format!("restart: {error}"))?;
    console.asked_for(Change::Restart);
    let asked = Instant::now();
    // Aroma starts another program before the menu
    wait_for_program(console, call, asked, wait_seconds(arguments), is_menu).map(|mut output| {
        let back = output.details["started"] == true;
        output.details["restarted"] = output.details["started"].clone();
        if !back {
            output.details["note"] =
                "The console is still restarting. Call console_status again in 15 seconds".into();
        }
        output
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::net::TcpListener;
    use std::sync::atomic::AtomicU32;

    use protocol::Frame;

    use super::*;

    const GAME: u64 = 0x0005_0000_1010_1d00;

    pub fn words(values: &[u32]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| value.to_be_bytes())
            .collect()
    }

    /// Serves one client after the other; `answer` returns the reply's type and payload, or None to hang up
    pub fn fake(answer: impl Fn(&Frame) -> Option<(u8, Vec<u8>)> + Send + 'static) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                while let Ok(request) = Frame::read_from(&mut stream) {
                    let Some((kind, payload)) = answer(&request) else {
                        break;
                    };
                    if Frame::new(kind, payload).write_to(&mut stream).is_err() {
                        break;
                    }
                }
            }
        });
        address
    }

    pub fn agent(crash_number: u32) -> String {
        fake(move |request| {
            Some(match request.kind {
                1 => (0x81, [words(&[0x0001_0000]), b"agent".to_vec()].concat()),
                3 => (0x83, words(&[crash_number])),
                _ => (0xff, words(&[1])),
            })
        })
    }

    /// A plugin whose program draws `frames` more at each look, and becomes `GAME` once that is started
    fn plugin(frames: u32) -> String {
        plugin_with(frames, true)
    }

    fn plugin_with(frames: u32, in_front: bool) -> String {
        let looks = AtomicU32::new(0);
        let started = std::sync::Mutex::new(None::<Instant>);
        fake(move |request| {
            let started_at = *lock(&started);
            let title = if started_at.is_some() { GAME } else { MENU };
            Some(match request.kind {
                0x20 => {
                    let drawn = looks.fetch_add(1, Ordering::Relaxed) * frames;
                    let title = [(title >> 32) as u32, title as u32];
                    (0xa0, words(&[1, title[0], title[1], drawn, drawn, 0]))
                }
                0x24 => {
                    let running = started_at.map_or(90_000, |at| at.elapsed().as_millis() as u32);
                    (
                        0xa4,
                        [words(&[running, in_front.into()]), b"\x04Game\0".to_vec()].concat(),
                    )
                }
                0x26 => {
                    *lock(&started) = Some(Instant::now());
                    (0xa6, words(&[0]))
                }
                _ => (0xff, words(&[1])),
            })
        })
    }

    pub fn nobody() -> String {
        "127.0.0.1:1".into()
    }

    pub fn console(agent: String, remote: String) -> Console {
        let mut console = Console::new(&agent);
        console.remote_address = remote;
        console
    }

    fn status(agent: String, remote: String) -> Value {
        console_status(&console(agent, remote), &Call::default(), &json!({}))
            .unwrap()
            .details
    }

    #[test]
    fn the_status_names_each_state() {
        let running = status(agent(0), plugin(30));
        assert_eq!(running["state"], "running", "{running}");
        assert_eq!(running["program"]["name"], "Wii U Menu");
        assert_eq!(running["program"]["reads_gamepad"], true);
        assert_eq!(status(agent(0), plugin(0))["state"], "not_drawing");
        assert_eq!(status(agent(0), plugin_with(0, false))["state"], "covered");
        assert_eq!(status(agent(0), nobody())["state"], "no_remote_control");
        assert_eq!(status(agent(2), nobody())["state"], "crashed");
        assert_eq!(status(nobody(), nobody())["state"], "unreachable");
        // What this server asked for explains the silence
        let asked = |change, agent, remote| {
            let console = console(agent, remote);
            console.asked_for(change);
            let output = console_status(&console, &Call::default(), &json!({}));
            output.unwrap().details["state"].clone()
        };
        assert_eq!(asked(Change::Restart, nobody(), nobody()), "restarting");
        assert_eq!(asked(Change::Restart, agent(0), nobody()), "restarting");
        assert_eq!(asked(Change::Restart, agent(0), plugin(30)), "running");
        assert_eq!(
            asked(Change::Program, agent(0), nobody()),
            "changing_program"
        );
        assert_eq!(
            asked(Change::Program, agent(0), plugin_with(0, false)),
            "changing_program"
        );
        // The old program still runs
        assert_eq!(
            asked(Change::Program, agent(0), plugin(30)),
            "changing_program"
        );
        assert_eq!(asked(Change::Program, nobody(), nobody()), "unreachable");
        assert_eq!(asked(Change::Program, agent(2), nobody()), "crashed");
        // The screens stay usable while something else holds the agent
        assert_eq!(status(nobody(), plugin(30))["state"], "running");
    }

    #[test]
    fn starting_a_title_waits_until_it_draws() {
        let console = console(agent(0), plugin(30));
        let arguments = json!({"title_id": format!("{GAME:016x}"), "wait_seconds": 5});
        let output = start_title(&console, &Call::default(), &arguments).unwrap();
        assert_eq!(output.details["drawing"], true, "{}", output.details);
        assert_eq!(output.details["program"]["name"], "Game");
    }

    #[test]
    fn not_waiting_says_nothing_about_the_start() {
        let console = console(agent(0), plugin(30));
        let arguments = json!({"title_id": format!("{GAME:016x}"), "wait_seconds": 0});
        let output = start_title(&console, &Call::default(), &arguments).unwrap();
        assert_eq!(output.details["started"], Value::Null, "{}", output.details);
    }

    #[test]
    fn a_title_that_does_not_start_is_not_reported_as_started() {
        // It draws, but it has been running since before
        let console = console(agent(0), plugin(30));
        let output = wait_for_program(
            &console,
            &Call::default(),
            Instant::now(),
            Duration::from_secs(1),
            |_| true,
        );
        assert_eq!(output.unwrap().details["started"], false);
    }

    #[test]
    fn another_program_than_the_one_asked_for_does_not_count() {
        let console = console(agent(0), plugin(30));
        let start = json!({"title_id": format!("{GAME:016x}"), "wait_seconds": 0});
        let asked = Instant::now();
        start_title(&console, &Call::default(), &start).unwrap();
        let wait = |expected: fn(u64) -> bool| {
            let time = asked.elapsed() + Duration::from_millis(1500);
            let output = wait_for_program(&console, &Call::default(), asked, time, expected);
            output.unwrap().details["started"].clone()
        };
        assert_eq!(wait(is_menu), false);
        assert_eq!(wait(|title| title == GAME), true);
    }

    #[test]
    fn an_upload_waits_for_a_change_and_never_meets_a_covered_program() {
        let call = Call::default();
        let covered = console(agent(0), plugin_with(0, false));
        assert!(
            check_upload(&covered, &call)
                .unwrap_err()
                .contains("covers")
        );
        // Without the plugin, nothing is known
        check_upload(&console(agent(0), nobody()), &call).unwrap();
        // This plugin is there but hangs up when asked about the program
        let failing = fake(|request| {
            (request.kind == 0x20).then(|| (0xa0, words(&[1, 0x50000, 1, 0, 0, 0])))
        });
        assert!(check_upload(&console(agent(0), failing), &call).is_err());

        let console = console(agent(0), plugin(30));
        let start = json!({"title_id": format!("{GAME:016x}"), "wait_seconds": 0});
        start_title(&console, &call, &start).unwrap();
        assert!(console.recent_change().is_some());
        check_upload(&console, &call).unwrap();
        assert!(console.recent_change().is_none());
    }

    #[test]
    fn a_program_that_is_still_closing_is_waited_for() {
        let (console, call) = (console(agent(0), plugin(30)), Call::default());
        console.asked_for(Change::Program);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(300));
                call.cancel();
            });
            assert_eq!(settle(&console, &call).unwrap_err(), "cancelled");
        });
        assert!(console.recent_change().is_some());
    }

    #[test]
    fn a_system_message_in_front_is_reported() {
        let console = console(agent(0), plugin_with(0, false));
        let output = wait_for_program(
            &console,
            &Call::default(),
            Instant::now(),
            Duration::from_millis(1500),
            |_| true,
        );
        let details = output.unwrap().details;
        let note = details["note"].as_str().unwrap();
        assert!(note.contains("covers"), "{details}");
    }

    #[test]
    fn the_menu_is_not_started_from_the_menu() {
        let console = console(agent(0), plugin(30));
        let output = go_to_menu(&console, &Call::default(), &json!({})).unwrap();
        assert_eq!(output.details["already_there"], true);
        let covered = tests::console(agent(0), plugin_with(0, false));
        let error = go_to_menu(&covered, &Call::default(), &json!({}));
        assert!(error.err().unwrap().contains("covers"));
    }

    #[test]
    fn a_crash_explains_a_missing_plugin() {
        let console = console(agent(1), nobody());
        let error = look(&console, &Call::default()).err().unwrap();
        assert!(error.contains("crash_report"), "{error}");
        let error = list_titles(&console, &Call::default(), &json!({}));
        assert!(error.err().unwrap().contains("crash_report"));
        let output = wait_for_program(
            &console,
            &Call::default(),
            Instant::now(),
            Duration::from_secs(30),
            |_| true,
        );
        assert!(output.is_err());
    }

    #[test]
    fn cancelling_ends_a_wait() {
        let console = Arc::new(console(agent(0), nobody()));
        let call = Arc::new(Call::default());
        let (waiting, cancelled) = (console.clone(), call.clone());
        let started = Instant::now();
        let thread = std::thread::spawn(move || {
            wait_for_program(
                &waiting,
                &cancelled,
                started,
                Duration::from_secs(60),
                |_| true,
            )
            .is_err()
        });
        std::thread::sleep(Duration::from_millis(100));
        call.cancel();
        assert!(thread.join().unwrap());
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn the_menu_is_known_in_every_region() {
        for id in [MENU, MENU | 0x100, MENU | 0x200] {
            assert!(is_menu(id));
        }
        assert!(!is_menu(0x0005_0010_1004_7000));
        assert!(!is_menu(GAME));
    }

    #[test]
    fn a_tail_is_the_end() {
        assert_eq!(tail("a\nb\nc\n", 2), ["b", "c"]);
        assert_eq!(tail("a", 2), ["a"]);
        assert!(tail("", 2).is_empty());
    }
}
