use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use logs::Ports;
use protocol::{
    BSP_LED_BLUE, BSP_LED_MASK, BSP_LED_ORANGE, BSP_LED_PURPLE, BSP_LED_RED, BspAttribute,
    DEFAULT_PORT, DRC_PAIR_MAX_SECONDS, DrhReset,
};
pub use runner::RunOptions;

pub fn usage() -> String {
    format!("\
usage: cafe-debug [--console ADDR] <command>

commands:
  info                           the agent's name, protocol version and crash count
  regions                        readable IOSU address ranges and read methods
  led                            the IOSU LED service state and last verified byte
  cpu [seconds]                  busy percentage of each PowerPC core, once a second (default 5)
  read <address> <length> [--out FILE]
                                 hex dump of console memory, or the raw bytes into FILE
  write <address> <hex bytes> [--yes]
                                 write 4 to 64 bytes (8 to 128 hex digits, whole words) into the
                                 PowerPC application area, physical 0x50000000..0x90000000; prints
                                 what it would write unless --yes is given, then the read-back
  threads [--start ADDR --end ADDR] [--context]
                                 find OSThreads (default range 0x50000000..0x90000000) and print
                                 state, priority, entry point, stack and name; --context adds the
                                 saved srr0, lr and r1
  crash [--raw] [--elf FILE] [--file FILE]
                                 the last crash: title, where, stack and registers; --raw prints the
                                 syslog text, --elf adds source lines from the program's ELF, --file
                                 reads the text from FILE instead of the console
  restart                       restart the console
  archive list                   the files of the console's fatal log archive: name, size and the time
                                 words of the directory entry
  archive fetch <dir>            copy every file of the archive into <dir>, and print the console's
                                 lifetime count of fatal errors from meta.bin
  sd list [path]                 list an SD card directory (default /vol/external01)
  sd get <path> <file>           read an SD card file into a new local file
  sd put <file> <path>           upload a local file below /vol/external01 and verify it by reading
                                 it back; replaces an existing file
  sd rm <path>                   remove an SD card file or empty folder
  sd mv <from> <to>              rename or move an SD card file or folder; fails if <to> exists
  sd mkdir <path>                create an SD card folder; its parent must exist
  bsp list                       show the fixed BSP attribute catalog (offline)
  bsp read <name>                read one BSP attribute as raw bytes
  bsp led pulse <color> [ms|hold]
                                 queue an LED pulse: blue, red, purple, orange or raw 0x00..0x3f,
                                 for 100..5000 ms (default 1000) or held until restored
  bsp led restore <ticket>       restore the original LED byte of a queued or active pulse now
  bsp led status                 show the last LED pulse state
  bsp drh reset|hold|release     reset the GamePad radio host (DRH), hold it in reset, or release it
  bsp fan 0|1                    set the fan control (`fan_mode`); which value is fast is not known
  drc pair start [--slot 0|1] [--timeout SECONDS]
                                 open the console's GamePad pairing window, as SYNC does, and print
                                 the sync PIN; slot 1 (default) is the second GamePad, slot 0 replaces
                                 the main GamePad's pairing; 1..600 s (default 120)
  drc pair stop                  close the pairing window
  drc pair status                the DRH's WPS state, how many GamePads it serves, and the PIN
  drc network [--out FILE]       the GamePad network's name, channel and key format; --out writes
                                 the WPA2 key to a new file (mode 0600 on Unix), never the terminal
  launch PROGRAM [--timeout SECONDS]
                                 upload PROGRAM and report upload completion; execution is not confirmed
  watch                         stay connected and print each crash as it happens
  display trace [arm]            print the display controllers' changes recorded during the last title
                                 switch; `arm` records the next switch (up to 64 changes in 8 s)
  run PROGRAM --until TEXT --out DIR [options]
                                launch PROGRAM with the built-in uploader; --until matches literal program-log
                                text (system and program logs are captured). Success means the
                                marker appeared and the settle window had no crash. Timeout does
                                not stop the program. Options: --timeout SECONDS --settle SECONDS
                                         --wiiload PATH selects an external uploader; --elf FILE
                                         --syslog-port N --program-port N --beacon-port N

ADDR is a host or host:port, port {DEFAULT_PORT} by default. It defaults to $WIIU_CONSOLE.
Numbers are decimal or 0x hexadecimal.")
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Info,
    Regions,
    Led,
    Cpu {
        seconds: u32,
    },
    Read {
        address: u32,
        length: u32,
        out: Option<PathBuf>,
    },
    Write {
        address: u32,
        bytes: Vec<u8>,
        yes: bool,
    },
    Threads(ThreadsOptions),
    Crash(CrashOptions),
    Restart,
    Archive(ArchiveCommand),
    Sd(SdCommand),
    Bsp(BspCommand),
    DrcPair(DrcPair),
    DrcNetwork {
        out: Option<PathBuf>,
    },
    Launch {
        program: PathBuf,
        timeout: Duration,
    },
    Watch,
    DisplayTrace {
        arm: bool,
    },
    Run(RunOptions),
    Help,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ArchiveCommand {
    List,
    Fetch { directory: PathBuf },
}

#[derive(Debug, PartialEq, Eq)]
pub enum SdCommand {
    List { path: String },
    Get { remote: String, local: PathBuf },
    Put { local: PathBuf, remote: String },
    Remove { path: String },
    Rename { from: String, to: String },
    MakeDirectory { path: String },
}

#[derive(Debug, PartialEq, Eq)]
pub enum BspCommand {
    List,
    Read {
        attribute: BspAttribute,
    },
    /// `duration_ms` 0 holds the color until restored
    LedPulse {
        color: u32,
        duration_ms: u32,
    },
    LedRestore {
        ticket: u32,
    },
    LedStatus,
    Drh {
        mode: DrhReset,
    },
    Fan {
        mode: u32,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum DrcPair {
    Start { slot: u32, seconds: u32 },
    Stop,
    Status,
}

/// The PowerPC application area as the agent sees it
pub const APP_AREA_START: u32 = 0x5000_0000;
pub const APP_AREA_END: u32 = 0x9000_0000;

#[derive(Debug, PartialEq, Eq)]
pub struct ThreadsOptions {
    pub start: u32,
    pub end: u32,
    pub context: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct CrashOptions {
    pub raw: bool,
    pub elf: Option<PathBuf>,
    pub file: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    pub console: String,
    pub command: Command,
}

pub fn parse_number(text: &str) -> Result<u32, String> {
    let parsed = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => text.parse(),
    };
    parsed.map_err(|_| format!("`{text}` is not a number up to 0xffffffff"))
}

/// The host:port to connect to
pub fn console_target(console: &str) -> String {
    if console.parse::<SocketAddr>().is_ok() {
        return console.to_string();
    }

    match console.parse::<IpAddr>() {
        Ok(IpAddr::V6(address)) => return format!("[{address}]:{DEFAULT_PORT}"),
        Ok(IpAddr::V4(address)) => return format!("{address}:{DEFAULT_PORT}"),
        Err(_) => {}
    }

    match console.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() && port.parse::<u16>().is_ok() => {
            console.to_string()
        }
        _ => format!("{console}:{DEFAULT_PORT}"),
    }
}

pub fn parse(
    arguments: impl IntoIterator<Item = String>,
    environment_console: Option<String>,
) -> Result<Options, String> {
    let mut arguments = arguments.into_iter();
    let mut console = None;
    let mut words = Vec::new();

    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--console" => {
                console = Some(arguments.next().ok_or("--console needs an address")?);
            }
            "-h" | "--help" => {
                return Ok(Options {
                    console: String::new(),
                    command: Command::Help,
                });
            }
            _ => {
                let takes_value = matches!(
                    argument.as_str(),
                    "--until"
                        | "--timeout"
                        | "--settle"
                        | "--out"
                        | "--wiiload"
                        | "--elf"
                        | "--file"
                        | "--syslog-port"
                        | "--program-port"
                        | "--beacon-port"
                );
                words.push(argument);
                if takes_value && let Some(value) = arguments.next() {
                    words.push(value);
                }
            }
        }
    }

    let command = parse_command(words)?;
    let offline = match &command {
        Command::Help | Command::Bsp(BspCommand::List) => true,
        Command::Crash(options) => options.file.is_some(),
        _ => false,
    };
    let console = match console.or(environment_console.filter(|value| !value.is_empty())) {
        Some(console) => console,
        None if offline => String::new(),
        None => return Err("no console address: pass --console ADDR or set WIIU_CONSOLE".into()),
    };

    Ok(Options { console, command })
}

fn parse_command(words: Vec<String>) -> Result<Command, String> {
    let mut words = words.into_iter();
    let name = words.next().ok_or("no command given")?;
    let rest: Vec<String> = words.collect();

    match (name.as_str(), rest.as_slice()) {
        ("info", []) => Ok(Command::Info),
        ("regions", []) => Ok(Command::Regions),
        ("led", []) => Ok(Command::Led),
        ("cpu", []) => Ok(Command::Cpu { seconds: 5 }),
        ("cpu", [seconds]) => match seconds.parse::<u32>() {
            Ok(seconds @ 1..=3600) => Ok(Command::Cpu { seconds }),
            _ => Err("`cpu` takes a number of seconds from 1 to 3600".into()),
        },
        ("cpu", _) => Err("`cpu` takes only a number of seconds".into()),
        ("restart", []) => Ok(Command::Restart),
        ("watch", []) => Ok(Command::Watch),
        ("help", []) => Ok(Command::Help),
        ("read", rest) => parse_read(rest),
        ("crash", rest) => parse_crash(rest),
        ("write", rest) => parse_write(rest),
        ("threads", rest) => parse_threads(rest),
        ("archive", rest) => parse_archive(rest),
        ("sd", rest) => parse_sd(rest),
        ("bsp", rest) => parse_bsp(rest),
        ("drc", rest) => parse_drc(rest),
        ("launch", rest) => parse_launch(rest),
        ("display", [trace]) if trace == "trace" => Ok(Command::DisplayTrace { arm: false }),
        ("display", [trace, arm]) if trace == "trace" && arm == "arm" => {
            Ok(Command::DisplayTrace { arm: true })
        }
        ("display", _) => Err("`display` takes `trace` or `trace arm`".into()),
        ("run", rest) => parse_run(rest),
        ("info" | "regions" | "led" | "restart" | "watch" | "help", extra) => {
            Err(format!("`{name}` takes no arguments, got `{}`", extra[0]))
        }
        _ => Err(format!("unknown command `{name}`")),
    }
}

fn parse_drc(arguments: &[String]) -> Result<Command, String> {
    let usage = "expected `drc pair start [--slot 0|1] [--timeout SECONDS]`, `drc pair stop`, \
`drc pair status` or `drc network [--out FILE]`";
    match arguments {
        [network] if network == "network" => return Ok(Command::DrcNetwork { out: None }),
        [network, option, file] if network == "network" && option == "--out" => {
            return Ok(Command::DrcNetwork {
                out: Some(PathBuf::from(file)),
            });
        }
        _ => {}
    }
    let [pair, action, options @ ..] = arguments else {
        return Err(usage.into());
    };
    if pair != "pair" {
        return Err(usage.into());
    }
    match (action.as_str(), options) {
        ("stop", []) => Ok(Command::DrcPair(DrcPair::Stop)),
        ("status", []) => Ok(Command::DrcPair(DrcPair::Status)),
        ("start", options) => {
            let (mut slot, mut seconds) = (None, None);
            let mut iterator = options.iter();
            while let Some(option) = iterator.next() {
                let value = iterator.next();
                let (target, parsed) = match (option.as_str(), value) {
                    ("--slot", Some(value)) => (
                        &mut slot,
                        value.parse::<u32>().ok().filter(|slot| *slot <= 1),
                    ),
                    ("--timeout", Some(value)) => (
                        &mut seconds,
                        value
                            .parse::<u32>()
                            .ok()
                            .filter(|seconds| (1..=DRC_PAIR_MAX_SECONDS).contains(seconds)),
                    ),
                    ("--slot" | "--timeout", None) => {
                        return Err(format!("{option} needs a value"));
                    }
                    _ => return Err(format!("unknown option or extra argument `{option}`")),
                };
                let parsed = parsed.ok_or_else(|| match option.as_str() {
                    "--slot" => "--slot must be 0 or 1".to_string(),
                    _ => format!("--timeout must be 1 to {DRC_PAIR_MAX_SECONDS} seconds"),
                })?;
                if target.replace(parsed).is_some() {
                    return Err(format!("{option} is given twice"));
                }
            }
            Ok(Command::DrcPair(DrcPair::Start {
                slot: slot.unwrap_or(1),
                seconds: seconds.unwrap_or(120),
            }))
        }
        _ => Err(usage.into()),
    }
}

fn parse_bsp(arguments: &[String]) -> Result<Command, String> {
    match arguments {
        [action] if action == "list" => Ok(Command::Bsp(BspCommand::List)),
        [action, name] if action == "read" => BspAttribute::from_name(name)
            .map(|attribute| Command::Bsp(BspCommand::Read { attribute }))
            .ok_or_else(|| format!("unknown BSP attribute `{name}`; use `bsp list`")),
        [led, action] if led == "led" && action == "status" => {
            Ok(Command::Bsp(BspCommand::LedStatus))
        }
        [led, action, color] if led == "led" && action == "pulse" => {
            parse_bsp_color(color).map(|color| {
                Command::Bsp(BspCommand::LedPulse {
                    color,
                    duration_ms: 1000,
                })
            })
        }
        [led, action, color, duration] if led == "led" && action == "pulse" => {
            let color = parse_bsp_color(color)?;
            let duration_ms = match duration.as_str() {
                "hold" => 0,
                duration => duration
                    .parse::<u32>()
                    .ok()
                    .filter(|duration_ms| (100..=5000).contains(duration_ms))
                    .ok_or("pulse duration must be `hold` or an integer from 100 to 5000 ms")?,
            };
            Ok(Command::Bsp(BspCommand::LedPulse { color, duration_ms }))
        }
        [led, action, ticket] if led == "led" && action == "restore" => {
            let ticket = parse_number(ticket)?;
            Ok(Command::Bsp(BspCommand::LedRestore { ticket }))
        }
        [drh, action] if drh == "drh" => {
            let mode = match action.as_str() {
                "reset" => DrhReset::Reset,
                "hold" => DrhReset::Hold,
                "release" => DrhReset::Release,
                _ => {
                    return Err(
                        "expected `bsp drh reset`, `bsp drh hold` or `bsp drh release`".into(),
                    );
                }
            };
            Ok(Command::Bsp(BspCommand::Drh { mode }))
        }
        [fan, mode] if fan == "fan" => match mode.as_str() {
            "0" => Ok(Command::Bsp(BspCommand::Fan { mode: 0 })),
            "1" => Ok(Command::Bsp(BspCommand::Fan { mode: 1 })),
            _ => Err("expected `bsp fan 0` or `bsp fan 1`".into()),
        },
        _ => Err(
            "expected `bsp list`, `bsp read NAME`, `bsp led pulse COLOR [MS|hold]`, \
`bsp led restore TICKET`, `bsp led status`, `bsp drh reset|hold|release`, or `bsp fan 0|1`"
                .into(),
        ),
    }
}

fn parse_bsp_color(color: &str) -> Result<u32, String> {
    match color {
        "blue" => Ok(BSP_LED_BLUE),
        "red" => Ok(BSP_LED_RED),
        "purple" => Ok(BSP_LED_PURPLE),
        "orange" => Ok(BSP_LED_ORANGE),
        raw => parse_number(raw)
            .ok()
            .filter(|value| value & !BSP_LED_MASK == 0)
            .ok_or_else(|| {
                "LED pulse color must be blue, red, purple, orange, or a value from 0x00 to 0x3f"
                    .into()
            }),
    }
}

fn parse_run(arguments: &[String]) -> Result<Command, String> {
    let mut iterator = arguments.iter();
    let program = iterator
        .next()
        .filter(|value| !value.starts_with("--"))
        .ok_or("`run` needs a program")?;
    let mut until = None;
    let mut timeout = None;
    let mut settle = None;
    let mut out = None;
    let mut wiiload = None;
    let mut elf = None;
    let mut ports = Ports::default();
    let mut seen_syslog_port = false;
    let mut seen_program_port = false;
    let mut seen_beacon_port = false;

    while let Some(option) = iterator.next() {
        match option.as_str() {
            "--until" => {
                let value = iterator.next().ok_or("--until needs text")?;
                if value.is_empty() {
                    return Err("--until needs nonempty text".to_string());
                }
                if until.replace(value.clone()).is_some() {
                    return Err("--until is given twice".to_string());
                }
            }
            "--timeout" | "--settle" => {
                let value = iterator
                    .next()
                    .ok_or_else(|| format!("{option} needs seconds"))?;
                let duration = parse_seconds(value, option)?;
                let slot = if option == "--timeout" {
                    &mut timeout
                } else {
                    &mut settle
                };
                if slot.replace(duration).is_some() {
                    return Err(format!("{option} is given twice"));
                }
            }
            "--out" | "--wiiload" | "--elf" => {
                let value = iterator
                    .next()
                    .ok_or_else(|| format!("{option} needs a path"))?;
                if value.is_empty() {
                    return Err(format!("{option} needs a nonempty path"));
                }
                let slot = match option.as_str() {
                    "--out" => &mut out,
                    "--wiiload" => &mut wiiload,
                    _ => &mut elf,
                };
                if slot.replace(PathBuf::from(value)).is_some() {
                    return Err(format!("{option} is given twice"));
                }
            }
            "--syslog-port" | "--program-port" | "--beacon-port" => {
                let value = iterator
                    .next()
                    .ok_or_else(|| format!("{option} needs a port"))?;
                let port = value
                    .parse::<u16>()
                    .map_err(|_| format!("{option} must be a port from 0 to 65535"))?;
                let (slot, seen) = match option.as_str() {
                    "--syslog-port" => (&mut ports.syslog, &mut seen_syslog_port),
                    "--program-port" => (&mut ports.program, &mut seen_program_port),
                    _ => (&mut ports.beacon, &mut seen_beacon_port),
                };
                if *seen {
                    return Err(format!("{option} is given twice"));
                }
                if option == "--beacon-port" && port == 0 {
                    return Err("--beacon-port must be from 1 to 65535".to_string());
                }
                *slot = port;
                *seen = true;
            }
            _ => return Err(format!("unknown option or extra argument `{option}`")),
        }
    }

    let timeout = timeout.unwrap_or(Duration::from_secs(60));
    let settle = settle.unwrap_or(Duration::from_secs(2));

    if timeout.is_zero() || timeout > Duration::from_secs(86_400) {
        return Err("--timeout must be greater than 0 and at most 86400 seconds".to_string());
    }

    if settle >= timeout {
        return Err("--settle must be less than --timeout".to_string());
    }

    Ok(Command::Run(RunOptions {
        program: PathBuf::from(program),
        until: until.ok_or("`run` needs --until TEXT")?,
        timeout,
        settle,
        out: out.ok_or("`run` needs --out DIR")?,
        wiiload: wiiload.unwrap_or_else(|| PathBuf::from("builtin")),
        elf,
        ports,
    }))
}

fn parse_seconds(value: &str, option: &str) -> Result<Duration, String> {
    let seconds = value
        .parse::<f64>()
        .map_err(|_| format!("{option} must be finite nonnegative seconds"))?;
    if !seconds.is_finite() || seconds < 0.0 {
        return Err(format!("{option} must be finite nonnegative seconds"));
    }

    Duration::try_from_secs_f64(seconds).map_err(|_| format!("invalid {option} duration"))
}

fn parse_archive(arguments: &[String]) -> Result<Command, String> {
    match arguments {
        [action] if action == "list" => Ok(Command::Archive(ArchiveCommand::List)),
        [action, directory] if action == "fetch" => Ok(Command::Archive(ArchiveCommand::Fetch {
            directory: PathBuf::from(directory),
        })),
        [action, ..] if action == "list" || action == "fetch" => Err(format!(
            "`archive {action}` takes {}",
            if action == "list" {
                "no arguments"
            } else {
                "one directory"
            }
        )),
        [action, ..] => Err(format!("unknown archive command `{action}`")),
        [] => Err("`archive` needs `list` or `fetch <dir>`".to_string()),
    }
}

fn parse_sd(arguments: &[String]) -> Result<Command, String> {
    match arguments {
        [action] if action == "list" => Ok(Command::Sd(SdCommand::List {
            path: "/vol/external01".into(),
        })),
        [action, path] if action == "list" => {
            Ok(Command::Sd(SdCommand::List { path: path.clone() }))
        }
        [action, remote, local] if action == "get" => Ok(Command::Sd(SdCommand::Get {
            remote: remote.clone(),
            local: PathBuf::from(local),
        })),
        [action, local, remote] if action == "put" => Ok(Command::Sd(SdCommand::Put {
            local: PathBuf::from(local),
            remote: remote.clone(),
        })),
        [action, path] if action == "rm" => {
            Ok(Command::Sd(SdCommand::Remove { path: path.clone() }))
        }
        [action, from, to] if action == "mv" => Ok(Command::Sd(SdCommand::Rename {
            from: from.clone(),
            to: to.clone(),
        })),
        [action, path] if action == "mkdir" => {
            Ok(Command::Sd(SdCommand::MakeDirectory { path: path.clone() }))
        }
        [action, ..] if ["list", "get", "put", "rm", "mv", "mkdir"].contains(&action.as_str()) => {
            Err(format!("`sd {action}` has invalid arguments"))
        }
        [action, ..] => Err(format!("unknown sd command `{action}`")),
        [] => Err("`sd` needs `list`, `get`, `put`, `rm`, `mv` or `mkdir`".into()),
    }
}

fn parse_launch(arguments: &[String]) -> Result<Command, String> {
    let mut iterator = arguments.iter();
    let program = iterator
        .next()
        .filter(|value| !value.starts_with("--"))
        .ok_or("`launch` needs a program")?;
    let mut timeout = None;

    while let Some(option) = iterator.next() {
        match option.as_str() {
            "--timeout" => {
                let value = iterator.next().ok_or("--timeout needs seconds")?;
                if timeout
                    .replace(parse_seconds(value, "--timeout")?)
                    .is_some()
                {
                    return Err("--timeout is given twice".into());
                }
            }
            _ => return Err(format!("unknown option or extra argument `{option}`")),
        }
    }

    let timeout = timeout.unwrap_or(Duration::from_secs(60));

    if timeout.is_zero() || timeout > Duration::from_secs(600) {
        return Err("--timeout must be greater than 0 and at most 600 seconds".into());
    }

    Ok(Command::Launch {
        program: PathBuf::from(program),
        timeout,
    })
}

fn parse_crash(arguments: &[String]) -> Result<Command, String> {
    let mut options = CrashOptions::default();
    let mut iterator = arguments.iter();

    while let Some(argument) = iterator.next() {
        match argument.as_str() {
            "--raw" => options.raw = true,
            "--elf" | "--file" => {
                let path = iterator
                    .next()
                    .ok_or_else(|| format!("{argument} needs a file"))?;
                let slot = if argument == "--elf" {
                    &mut options.elf
                } else {
                    &mut options.file
                };
                if slot.replace(PathBuf::from(path)).is_some() {
                    return Err(format!("{argument} is given twice"));
                }
            }
            _ => return Err(format!("`crash` does not take `{argument}`")),
        }
    }

    Ok(Command::Crash(options))
}

fn parse_write(arguments: &[String]) -> Result<Command, String> {
    let mut words = Vec::new();
    let mut yes = false;

    for argument in arguments {
        match argument.as_str() {
            "--yes" if !yes => yes = true,
            "--yes" => return Err("--yes is given twice".to_string()),
            _ if argument.starts_with("--") => return Err(format!("unknown option `{argument}`")),
            _ => words.push(argument),
        }
    }

    let [address, hex] = words.as_slice() else {
        return Err("`write` takes an address and hex bytes".to_string());
    };

    let address = parse_number(address)?;

    if !address.is_multiple_of(4) {
        return Err("`write` needs a 4-byte aligned address".to_string());
    }

    Ok(Command::Write {
        address,
        bytes: parse_hex_bytes(hex)?,
        yes,
    })
}

/// 8 to 128 hex digits in one string, a whole number of 32-bit words
fn parse_hex_bytes(text: &str) -> Result<Vec<u8>, String> {
    if !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("`{text}` is not a string of hex digits"));
    }

    if !(8..=128).contains(&text.len()) || !text.len().is_multiple_of(8) {
        return Err("hex bytes must be 8 to 128 digits, a multiple of 8 (whole words)".to_string());
    }

    Ok((0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect())
}

fn parse_threads(arguments: &[String]) -> Result<Command, String> {
    let mut start = None;
    let mut end = None;
    let mut context = false;
    let mut iterator = arguments.iter();

    while let Some(argument) = iterator.next() {
        match argument.as_str() {
            "--context" if !context => context = true,
            "--context" => return Err("--context is given twice".to_string()),
            "--start" | "--end" => {
                let value = iterator
                    .next()
                    .ok_or_else(|| format!("{argument} needs an address"))?;
                let slot = if argument == "--start" {
                    &mut start
                } else {
                    &mut end
                };
                if slot.replace(parse_number(value)?).is_some() {
                    return Err(format!("{argument} is given twice"));
                }
            }
            _ => return Err(format!("`threads` does not take `{argument}`")),
        }
    }

    let start = start.unwrap_or(APP_AREA_START);
    let end = end.unwrap_or(APP_AREA_END);

    if !start.is_multiple_of(4) || !end.is_multiple_of(4) {
        return Err("`threads` needs 4-byte aligned addresses".to_string());
    }

    if end <= start {
        return Err("--end must be above --start".to_string());
    }

    Ok(Command::Threads(ThreadsOptions {
        start,
        end,
        context,
    }))
}

fn parse_read(arguments: &[String]) -> Result<Command, String> {
    let mut numbers = Vec::new();
    let mut out = None;
    let mut iterator = arguments.iter();

    while let Some(argument) = iterator.next() {
        if argument == "--out" {
            let path = iterator.next().ok_or("--out needs a file")?;
            if out.replace(PathBuf::from(path)).is_some() {
                return Err("--out is given twice".to_string());
            }
        } else if argument.starts_with("--") {
            return Err(format!("unknown option `{argument}`"));
        } else {
            numbers.push(argument);
        }
    }

    match numbers.as_slice() {
        [address, length] => Ok(Command::Read {
            address: parse_number(address)?,
            length: parse_number(length)?,
            out,
        }),
        _ => Err("`read` takes an address and a length".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_words(line: &str, environment: Option<&str>) -> Result<Options, String> {
        parse(
            line.split_whitespace().map(String::from),
            environment.map(String::from),
        )
    }

    #[test]
    fn a_literal_run_marker_can_look_like_a_global_option() {
        for marker in ["--help", "--console"] {
            let options = parse(
                ["run", "demo.wuhb", "--until", marker, "--out", "results"].map(String::from),
                Some("console".into()),
            )
            .unwrap();
            let Command::Run(run) = options.command else {
                panic!("not a run")
            };
            assert_eq!(run.until, marker);
        }
    }

    #[test]
    fn numbers() {
        assert_eq!(parse_number("16"), Ok(16));
        assert_eq!(parse_number("0x10"), Ok(16));
        assert_eq!(parse_number("0XFFFFFFFF"), Ok(u32::MAX));
        assert!(parse_number("0x100000000").is_err());
        assert!(parse_number("-1").is_err());
        assert!(parse_number("0x").is_err());
        assert!(parse_number("ten").is_err());
    }

    #[test]
    fn targets() {
        assert_eq!(console_target("192.168.1.20"), "192.168.1.20:7970");
        assert_eq!(console_target("192.168.1.20:1234"), "192.168.1.20:1234");
        assert_eq!(console_target("wiiu"), "wiiu:7970");
        assert_eq!(console_target("wiiu.lan:99"), "wiiu.lan:99");
        assert_eq!(console_target("::1"), "[::1]:7970");
        assert_eq!(console_target("[::1]:5"), "[::1]:5");
    }

    #[test]
    fn console_comes_from_the_option_then_the_environment() {
        let option = parse_words("--console a info", Some("b")).unwrap();
        assert_eq!(option.console, "a");
        let environment = parse_words("info", Some("b")).unwrap();
        assert_eq!(environment.console, "b");
        assert!(
            parse_words("info", None)
                .unwrap_err()
                .contains("WIIU_CONSOLE")
        );
        assert!(parse_words("info", Some("")).is_err());
    }

    #[test]
    fn offline_commands_need_no_console() {
        assert_eq!(parse_words("help", None).unwrap().command, Command::Help);
        assert!(parse_words("crash --file saved.log", None).is_ok());
        assert!(parse_words("bsp list", None).is_ok());
        assert!(parse_words("crash", None).is_err());
    }

    #[test]
    fn option_may_follow_the_command() {
        let options = parse_words("crash --console a", Some("console")).unwrap();
        assert_eq!(
            (options.console.as_str(), options.command),
            ("a", Command::Crash(CrashOptions::default()))
        );
    }

    #[test]
    fn crash_options() {
        assert_eq!(
            parse_words("crash --raw --elf a.elf --file c.txt", Some("console"))
                .unwrap()
                .command,
            Command::Crash(CrashOptions {
                raw: true,
                elf: Some("a.elf".into()),
                file: Some("c.txt".into()),
            })
        );

        for line in [
            "crash extra",
            "crash --elf",
            "crash --file",
            "crash --elf a --elf b",
            "crash --file a --file b",
        ] {
            assert!(parse_words(line, Some("console")).is_err(), "{line:?}");
        }
    }

    #[test]
    fn commands() {
        assert_eq!(
            parse_words("info", Some("console")).unwrap().command,
            Command::Info
        );
        assert_eq!(
            parse_words("led", Some("console")).unwrap().command,
            Command::Led
        );
        assert_eq!(
            parse_words("cpu", Some("console")).unwrap().command,
            Command::Cpu { seconds: 5 }
        );

        assert_eq!(
            parse_words("cpu 30", Some("console")).unwrap().command,
            Command::Cpu { seconds: 30 }
        );

        for bad in ["cpu 0", "cpu 3601", "cpu x", "cpu 1 2"] {
            assert!(parse_words(bad, Some("console")).is_err(), "{bad}");
        }

        assert_eq!(
            parse_words("regions", Some("console")).unwrap().command,
            Command::Regions
        );
        assert_eq!(
            parse_words("restart", Some("console")).unwrap().command,
            Command::Restart
        );
        assert_eq!(
            parse_words("watch", Some("console")).unwrap().command,
            Command::Watch
        );
        assert_eq!(
            parse_words("--help", Some("console")).unwrap().command,
            Command::Help
        );
        assert_eq!(
            parse_words("read 0x80 16", Some("console"))
                .unwrap()
                .command,
            Command::Read {
                address: 0x80,
                length: 16,
                out: None
            }
        );

        assert_eq!(
            parse_words("read 0x80 16 --out dump.bin", Some("console"))
                .unwrap()
                .command,
            Command::Read {
                address: 0x80,
                length: 16,
                out: Some("dump.bin".into())
            }
        );

        assert_eq!(
            parse_words("read --out dump.bin 128 0x10", Some("console"))
                .unwrap()
                .command,
            Command::Read {
                address: 128,
                length: 16,
                out: Some("dump.bin".into())
            }
        );
    }

    #[test]
    fn write_command() {
        let command = |line: &str| parse_words(line, Some("console")).unwrap().command;
        assert_eq!(
            command("write 0x50098d28 d1e0d1e0"),
            Command::Write {
                address: 0x5009_8d28,
                bytes: vec![0xd1, 0xe0, 0xd1, 0xe0],
                yes: false
            }
        );

        assert_eq!(
            command("write 0x50098d28 D1E0D1E000112233 --yes"),
            Command::Write {
                address: 0x5009_8d28,
                bytes: vec![0xd1, 0xe0, 0xd1, 0xe0, 0, 0x11, 0x22, 0x33],
                yes: true
            }
        );

        assert_eq!(
            command("write --yes 0x50000000 00000000"),
            Command::Write {
                address: 0x5000_0000,
                bytes: vec![0; 4],
                yes: true
            }
        );

        let longest = "ab".repeat(64);

        let Command::Write { bytes, .. } = command(&format!("write 0x50000000 {longest}")) else {
            panic!("not a write")
        };

        assert_eq!(bytes.len(), 64);
        for line in [
            "write",
            "write 0x50000000",
            "write 0x50000000 d1e0d1e0 extra",
            "write 0x50000002 d1e0d1e0",
            "write 0x50000000 d1e0d1",
            "write 0x50000000 d1e0d1e",
            "write 0x50000000 d1e0d1e0d1",
            "write 0x50000000 d1e0 d1e0",
            "write 0x50000000 0xd1e0d1e0",
            "write 0x50000000 d1e0d1eg",
            "write 0x50000000 d1e0d1e0 --yes --yes",
            "write 0x50000000 d1e0d1e0 --force",
        ] {
            assert!(parse_words(line, Some("console")).is_err(), "{line:?}");
        }

        let too_long = "ab".repeat(68);
        assert!(parse_words(&format!("write 0x50000000 {too_long}"), Some("console")).is_err());
    }

    #[test]
    fn threads_command() {
        let command = |line: &str| parse_words(line, Some("console")).unwrap().command;
        assert_eq!(
            command("threads"),
            Command::Threads(ThreadsOptions {
                start: 0x5000_0000,
                end: 0x9000_0000,
                context: false
            })
        );

        assert_eq!(
            command("threads --context --end 0x51000000 --start 0x50000000"),
            Command::Threads(ThreadsOptions {
                start: 0x5000_0000,
                end: 0x5100_0000,
                context: true
            })
        );

        assert_eq!(
            command("threads --start 0x60000000"),
            Command::Threads(ThreadsOptions {
                start: 0x6000_0000,
                end: 0x9000_0000,
                context: false
            })
        );

        for line in [
            "threads --start",
            "threads --end",
            "threads --start x",
            "threads --start 1 --start 2",
            "threads --end 1 --end 2",
            "threads --context --context",
            "threads --start 0x50000002",
            "threads --end 0x50000002",
            "threads --start 0x60000000 --end 0x60000000",
            "threads 0x50000000",
            "threads --bogus",
        ] {
            assert!(parse_words(line, Some("console")).is_err(), "{line:?}");
        }
    }

    #[test]
    fn archive_commands() {
        assert_eq!(
            parse_words("archive list", Some("console"))
                .unwrap()
                .command,
            Command::Archive(ArchiveCommand::List)
        );
        assert_eq!(
            parse_words("archive fetch logs", Some("console"))
                .unwrap()
                .command,
            Command::Archive(ArchiveCommand::Fetch {
                directory: "logs".into()
            })
        );

        for line in [
            "archive",
            "archive list x",
            "archive fetch",
            "archive fetch a b",
            "archive remove",
        ] {
            assert!(parse_words(line, Some("console")).is_err(), "{line:?}");
        }
    }

    #[test]
    fn sd_commands() {
        assert_eq!(
            parse_words("sd list", Some("console")).unwrap().command,
            Command::Sd(SdCommand::List {
                path: "/vol/external01".into()
            })
        );

        assert_eq!(
            parse_words("sd list /vol/external01/apps", Some("console"))
                .unwrap()
                .command,
            Command::Sd(SdCommand::List {
                path: "/vol/external01/apps".into()
            })
        );

        assert_eq!(
            parse_words("sd get /vol/external01/apps/a.rpx a.rpx", Some("console"))
                .unwrap()
                .command,
            Command::Sd(SdCommand::Get {
                remote: "/vol/external01/apps/a.rpx".into(),
                local: "a.rpx".into()
            })
        );
        assert_eq!(
            parse_words("sd put a.rpx /vol/external01/apps/a.rpx", Some("console"))
                .unwrap()
                .command,
            Command::Sd(SdCommand::Put {
                local: "a.rpx".into(),
                remote: "/vol/external01/apps/a.rpx".into()
            })
        );
        assert_eq!(
            parse_words("sd rm /vol/external01/a", Some("console"))
                .unwrap()
                .command,
            Command::Sd(SdCommand::Remove {
                path: "/vol/external01/a".into()
            })
        );
        assert_eq!(
            parse_words("sd mv /vol/external01/a /vol/external01/b", Some("console"))
                .unwrap()
                .command,
            Command::Sd(SdCommand::Rename {
                from: "/vol/external01/a".into(),
                to: "/vol/external01/b".into()
            })
        );
        assert_eq!(
            parse_words("sd mkdir /vol/external01/d", Some("console"))
                .unwrap()
                .command,
            Command::Sd(SdCommand::MakeDirectory {
                path: "/vol/external01/d".into()
            })
        );
        for line in [
            "sd",
            "sd list a b",
            "sd get",
            "sd get remote",
            "sd put",
            "sd put local",
            "sd put a b c",
            "sd rm",
            "sd rm a b",
            "sd mv a",
            "sd mv a b c",
            "sd mkdir",
            "sd mkdir a b",
            "sd other",
        ] {
            assert!(parse_words(line, Some("console")).is_err(), "{line}");
        }
    }

    #[test]
    fn drc_pair_commands_and_validation() {
        for (line, command) in [
            (
                "drc pair start",
                DrcPair::Start {
                    slot: 1,
                    seconds: 120,
                },
            ),
            (
                "drc pair start --slot 0 --timeout 600",
                DrcPair::Start {
                    slot: 0,
                    seconds: 600,
                },
            ),
            (
                "drc pair start --timeout 1",
                DrcPair::Start {
                    slot: 1,
                    seconds: 1,
                },
            ),
            ("drc pair stop", DrcPair::Stop),
            ("drc pair status", DrcPair::Status),
        ] {
            assert_eq!(
                parse_words(line, Some("console")).unwrap().command,
                Command::DrcPair(command),
                "{line}"
            );
        }
        assert_eq!(
            parse_words("drc network", Some("console")).unwrap().command,
            Command::DrcNetwork { out: None }
        );
        assert_eq!(
            parse_words("drc network --out key.txt", Some("console"))
                .unwrap()
                .command,
            Command::DrcNetwork {
                out: Some(PathBuf::from("key.txt"))
            }
        );

        for line in [
            "drc",
            "drc pair",
            "drc sync start",
            "drc pair begin",
            "drc pair stop now",
            "drc pair status --slot 1",
            "drc pair start --slot 2",
            "drc pair start --slot",
            "drc pair start --slot -1",
            "drc pair start --timeout 0",
            "drc pair start --timeout 601",
            "drc pair start --timeout",
            "drc pair start --slot 1 --slot 0",
            "drc pair start 1",
            "drc network --out",
            "drc network key.txt",
            "drc network --out a b",
        ] {
            assert!(parse_words(line, Some("console")).is_err(), "{line}");
        }
    }

    #[test]
    fn bsp_commands_and_validation() {
        assert_eq!(
            parse_words("bsp list", Some("console")).unwrap().command,
            Command::Bsp(BspCommand::List)
        );
        assert_eq!(
            parse_words("bsp read os_version", Some("console"))
                .unwrap()
                .command,
            Command::Bsp(BspCommand::Read {
                attribute: BspAttribute::OsVersion
            })
        );

        assert_eq!(
            parse_words("bsp read Sys/osVer", Some("console"))
                .unwrap()
                .command,
            Command::Bsp(BspCommand::Read {
                attribute: BspAttribute::OsVersion
            })
        );

        assert_eq!(
            parse_words("bsp read system_clock", Some("console"))
                .unwrap()
                .command,
            Command::Bsp(BspCommand::Read {
                attribute: BspAttribute::SystemClock
            })
        );

        assert_eq!(
            parse_words("bsp read fan_mode", Some("console"))
                .unwrap()
                .command,
            Command::Bsp(BspCommand::Read {
                attribute: BspAttribute::FanMode
            })
        );

        assert_eq!(
            parse_words("bsp read fan_power", Some("console"))
                .unwrap()
                .command,
            Command::Bsp(BspCommand::Read {
                attribute: BspAttribute::FanPower
            })
        );

        assert_eq!(
            parse_words("bsp led pulse blue", Some("console"))
                .unwrap()
                .command,
            Command::Bsp(BspCommand::LedPulse {
                color: BSP_LED_BLUE,
                duration_ms: 1000
            })
        );

        assert_eq!(
            parse_words("bsp led pulse purple 5000", Some("console"))
                .unwrap()
                .command,
            Command::Bsp(BspCommand::LedPulse {
                color: BSP_LED_PURPLE,
                duration_ms: 5000
            })
        );

        assert_eq!(
            parse_words("bsp led pulse orange hold", Some("console"))
                .unwrap()
                .command,
            Command::Bsp(BspCommand::LedPulse {
                color: BSP_LED_ORANGE,
                duration_ms: 0
            })
        );

        for (word, color) in [("0x3f", 0x3f), ("0x00", 0), ("12", 12)] {
            assert_eq!(
                parse_words(&format!("bsp led pulse {word} 100"), Some("console"))
                    .unwrap()
                    .command,
                Command::Bsp(BspCommand::LedPulse {
                    color,
                    duration_ms: 100
                })
            );
        }

        assert_eq!(
            parse_words("bsp led restore 0x2a", Some("console"))
                .unwrap()
                .command,
            Command::Bsp(BspCommand::LedRestore { ticket: 42 })
        );
        assert_eq!(
            parse_words("bsp led status", Some("console"))
                .unwrap()
                .command,
            Command::Bsp(BspCommand::LedStatus)
        );
        for (word, mode) in [
            ("reset", DrhReset::Reset),
            ("hold", DrhReset::Hold),
            ("release", DrhReset::Release),
        ] {
            assert_eq!(
                parse_words(&format!("bsp drh {word}"), Some("console"))
                    .unwrap()
                    .command,
                Command::Bsp(BspCommand::Drh { mode })
            );
        }
        assert_eq!(
            parse_words("bsp fan 1", Some("console")).unwrap().command,
            Command::Bsp(BspCommand::Fan { mode: 1 })
        );

        for line in [
            "bsp read unknown",
            "bsp drh",
            "bsp drh update",
            "bsp drh reset 4",
            "bsp fan",
            "bsp fan 2",
            "bsp fan fast",
            "bsp led pulse green",
            "bsp led pulse 0x40",
            "bsp led pulse 64",
            "bsp led pulse red 0",
            "bsp led pulse red 99",
            "bsp led pulse red 5001",
            "bsp led pulse red nope",
            "bsp led pulse",
            "bsp led restore",
            "bsp led restore nope",
            "bsp led restore 1 2",
            "bsp led status extra",
            "bsp",
        ] {
            assert!(parse_words(line, Some("console")).is_err(), "{line}");
        }
    }

    #[test]
    fn launch_command_and_timeout_validation() {
        assert_eq!(
            parse_words("launch game.wuhb", Some("console"))
                .unwrap()
                .command,
            Command::Launch {
                program: "game.wuhb".into(),
                timeout: Duration::from_secs(60),
            }
        );

        assert_eq!(
            parse_words("launch game.rpx --timeout 12.5", Some("console"))
                .unwrap()
                .command,
            Command::Launch {
                program: "game.rpx".into(),
                timeout: Duration::from_millis(12_500),
            }
        );

        for line in [
            "launch",
            "launch --timeout 2",
            "launch game.rpx --timeout",
            "launch game.rpx --timeout 0",
            "launch game.rpx --timeout -1",
            "launch game.rpx --timeout NaN",
            "launch game.rpx --timeout 600.1",
            "launch game.rpx --timeout 2 --timeout 3",
            "launch game.rpx extra",
        ] {
            assert!(parse_words(line, Some("console")).is_err(), "{line:?}");
        }
    }

    #[test]
    fn display_trace_and_arm() {
        assert_eq!(
            parse_words("display trace", Some("console"))
                .unwrap()
                .command,
            Command::DisplayTrace { arm: false }
        );
        assert_eq!(
            parse_words("display trace arm", Some("console"))
                .unwrap()
                .command,
            Command::DisplayTrace { arm: true }
        );
        for line in [
            "display",
            "display arm",
            "display trace now",
            "display trace arm extra",
        ] {
            assert!(parse_words(line, Some("console")).is_err(), "{line:?}");
        }
    }

    #[test]
    fn run_options_and_defaults() {
        let options = parse_words("run app.rpx --until ready --out logs", Some("console")).unwrap();
        assert_eq!(
            options.command,
            Command::Run(RunOptions {
                program: "app.rpx".into(),
                until: "ready".into(),
                timeout: Duration::from_secs(60),
                settle: Duration::from_secs(2),
                out: "logs".into(),
                wiiload: "builtin".into(),
                elf: None,
                ports: Ports::default(),
            })
        );

        let options = parse(
            [
                "run",
                "app.rpx",
                "--until",
                "--ready now",
                "--out",
                "logs",
                "--timeout",
                "1.25",
                "--settle",
                "0.5",
                "--wiiload",
                "/bin/wiiload",
                "--elf",
                "game.elf",
                "--syslog-port",
                "0",
                "--program-port",
                "0",
                "--beacon-port",
                "4446",
            ]
            .into_iter()
            .map(String::from),
            Some("console".into()),
        )
        .unwrap();

        assert_eq!(
            options.command,
            Command::Run(RunOptions {
                program: "app.rpx".into(),
                until: "--ready now".into(),
                timeout: Duration::from_millis(1250),
                settle: Duration::from_millis(500),
                out: "logs".into(),
                wiiload: "/bin/wiiload".into(),
                elf: Some("game.elf".into()),
                ports: Ports {
                    syslog: 0,
                    program: 0,
                    beacon: 4446,
                },
            })
        );
    }

    #[test]
    fn run_rejects_missing_duplicate_and_invalid_arguments() {
        for arguments in [
            vec![],
            vec!["app"],
            vec!["app", "--until", "ready"],
            vec!["app", "--out", "logs"],
            vec!["app", "--until", "", "--out", "logs"],
            vec![
                "app", "--until", "ready", "--until", "again", "--out", "logs",
            ],
            vec!["app", "--until", "ready", "--out", "a", "--out", "b"],
            vec!["app", "--until", "ready", "--out", "a", "--timeout"],
            vec![
                "app", "--until", "ready", "--out", "a", "--settle", "1", "--settle", "0",
            ],
            vec![
                "app",
                "--until",
                "ready",
                "--out",
                "a",
                "--timeout",
                "3",
                "--timeout",
                "4",
            ],
            vec![
                "app",
                "--until",
                "ready",
                "--out",
                "a",
                "--wiiload",
                "a",
                "--wiiload",
                "b",
            ],
            vec!["app", "--until", "ready", "--out", "a", "extra"],
            vec!["app", "--until", "ready", "--out", "a", "--unknown"],
            vec!["app", "--until", "ready", "--out", "a", "--timeout", "0"],
            vec![
                "app",
                "--until",
                "ready",
                "--out",
                "a",
                "--timeout",
                "86401",
            ],
            vec!["app", "--until", "ready", "--out", "a", "--timeout", "NaN"],
            vec!["app", "--until", "ready", "--out", "a", "--timeout", "inf"],
            vec!["app", "--until", "ready", "--out", "a", "--timeout", "-1"],
            vec![
                "app",
                "--until",
                "ready",
                "--out",
                "a",
                "--timeout",
                "1",
                "--settle",
                "1",
            ],
            vec![
                "app", "--until", "ready", "--out", "a", "--elf", "x", "--elf", "y",
            ],
            vec![
                "app",
                "--until",
                "ready",
                "--out",
                "a",
                "--beacon-port",
                "0",
            ],
            vec![
                "app",
                "--until",
                "ready",
                "--out",
                "a",
                "--program-port",
                "1",
                "--program-port",
                "2",
            ],
            vec![
                "app",
                "--until",
                "ready",
                "--out",
                "a",
                "--syslog-port",
                "65536",
            ],
        ] {
            let mut words = vec!["run".to_string()];
            words.extend(arguments.into_iter().map(String::from));
            assert!(parse(words, None).is_err());
        }
    }

    #[test]
    fn mistakes() {
        for line in [
            "",
            "frobnicate",
            "info extra",
            "led extra",
            "--console",
            "read",
            "read 1",
            "read 1 2 3",
            "read 1 x",
            "read 1 2 --out",
            "read 1 2 --out a --out b",
            "read 1 2 --bogus",
        ] {
            assert!(parse_words(line, Some("console")).is_err(), "{line:?}");
        }
    }
}
