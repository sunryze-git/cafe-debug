use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use protocol::{DEFAULT_CONSOLE, DEFAULT_PORT};

pub const USAGE: &str = "\
usage: wiiu-debug [--console ADDR] <command>

commands:
  info                           the agent's name, protocol version and crash count
  read <address> <length> [--out FILE]
                                 hex dump of console memory, or the raw bytes into FILE
  crash [--raw] [--elf FILE] [--file FILE]
                                 the last crash: title, where, stack and registers; --raw prints the
                                 syslog text, --elf adds source lines from the program's ELF, --file
                                 reads the text from FILE instead of the console
  restart                       restart the console
  archive list                   the files of the console's fatal log archive: name, size and the time
                                 words of the directory entry
  archive fetch <dir>            copy every file of the archive into <dir>, and print the console's
                                 lifetime count of fatal errors from meta.bin
  watch                         stay connected and print each crash as it happens

ADDR is a host or host:port, port 7970 by default. It defaults to $WIIU_CONSOLE, then 192.168.1.20.
Numbers are decimal or 0x hexadecimal.";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Info,
    Read {
        address: u32,
        length: u32,
        out: Option<PathBuf>,
    },
    Crash(CrashOptions),
    Restart,
    Archive(ArchiveCommand),
    Watch,
    Help,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ArchiveCommand {
    List,
    Fetch { directory: PathBuf },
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
            _ => words.push(argument),
        }
    }
    let console = console
        .or(environment_console.filter(|value| !value.is_empty()))
        .unwrap_or_else(|| DEFAULT_CONSOLE.to_string());
    let command = parse_command(words)?;
    Ok(Options { console, command })
}

fn parse_command(words: Vec<String>) -> Result<Command, String> {
    let mut words = words.into_iter();
    let name = words.next().ok_or("no command given")?;
    let rest: Vec<String> = words.collect();
    match (name.as_str(), rest.as_slice()) {
        ("info", []) => Ok(Command::Info),
        ("restart", []) => Ok(Command::Restart),
        ("watch", []) => Ok(Command::Watch),
        ("help", []) => Ok(Command::Help),
        ("read", rest) => parse_read(rest),
        ("crash", rest) => parse_crash(rest),
        ("archive", rest) => parse_archive(rest),
        ("info" | "restart" | "watch" | "help", extra) => {
            Err(format!("`{name}` takes no arguments, got `{}`", extra[0]))
        }
        _ => Err(format!("unknown command `{name}`")),
    }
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
    fn console_comes_from_the_option_then_the_environment_then_the_default() {
        let option = parse_words("--console a info", Some("b")).unwrap();
        assert_eq!(option.console, "a");
        let environment = parse_words("info", Some("b")).unwrap();
        assert_eq!(environment.console, "b");
        let default = parse_words("info", None).unwrap();
        assert_eq!(default.console, DEFAULT_CONSOLE);
        let empty = parse_words("info", Some("")).unwrap();
        assert_eq!(empty.console, DEFAULT_CONSOLE);
    }

    #[test]
    fn option_may_follow_the_command() {
        let options = parse_words("crash --console a", None).unwrap();
        assert_eq!(
            (options.console.as_str(), options.command),
            ("a", Command::Crash(CrashOptions::default()))
        );
    }

    #[test]
    fn crash_options() {
        assert_eq!(
            parse_words("crash --raw --elf a.elf --file c.txt", None)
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
            assert!(parse_words(line, None).is_err(), "{line:?}");
        }
    }

    #[test]
    fn commands() {
        assert_eq!(parse_words("info", None).unwrap().command, Command::Info);
        assert_eq!(
            parse_words("restart", None).unwrap().command,
            Command::Restart
        );
        assert_eq!(parse_words("watch", None).unwrap().command, Command::Watch);
        assert_eq!(parse_words("--help", None).unwrap().command, Command::Help);
        assert_eq!(
            parse_words("read 0x80 16", None).unwrap().command,
            Command::Read {
                address: 0x80,
                length: 16,
                out: None
            }
        );
        assert_eq!(
            parse_words("read 0x80 16 --out dump.bin", None)
                .unwrap()
                .command,
            Command::Read {
                address: 0x80,
                length: 16,
                out: Some("dump.bin".into())
            }
        );
        assert_eq!(
            parse_words("read --out dump.bin 128 0x10", None)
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
    fn archive_commands() {
        assert_eq!(
            parse_words("archive list", None).unwrap().command,
            Command::Archive(ArchiveCommand::List)
        );
        assert_eq!(
            parse_words("archive fetch logs", None).unwrap().command,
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
            assert!(parse_words(line, None).is_err(), "{line:?}");
        }
    }

    #[test]
    fn mistakes() {
        for line in [
            "",
            "frobnicate",
            "info extra",
            "--console",
            "read",
            "read 1",
            "read 1 2 3",
            "read 1 x",
            "read 1 2 --out",
            "read 1 2 --out a --out b",
            "read 1 2 --bogus",
        ] {
            assert!(parse_words(line, None).is_err(), "{line:?}");
        }
    }
}
