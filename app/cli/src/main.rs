mod archive;
mod args;
mod dump;
mod render;

use std::fs;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use args::{ArchiveCommand, Command, CrashOptions, USAGE};
use protocol::{Client, Event};
use report::Report;
use report::symbols::Symbols;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

fn main() -> ExitCode {
    let environment_console = std::env::var("WIIU_CONSOLE").ok();
    let options = match args::parse(std::env::args().skip(1), environment_console) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("wiiu-debug: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if options.command == Command::Help {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match run(&options.console, options.command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("wiiu-debug: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(console: &str, command: Command) -> Result<(), String> {
    if let Command::Crash(options) = &command
        && let Some(path) = &options.file
    {
        return crash_from_file(path, options);
    }
    let target = args::console_target(console);
    let mut client = Client::connect(target.as_str(), CONNECT_TIMEOUT)
        .map_err(|error| format!("cannot connect to {target}: {error}"))?;
    match command {
        Command::Info => info(&mut client),
        Command::Read {
            address,
            length,
            out,
        } => read(&mut client, address, length, out),
        Command::Crash(options) => crash(&mut client, &options),
        Command::Restart => restart(&mut client),
        Command::Archive(ArchiveCommand::List) => archive::list(&mut client),
        Command::Archive(ArchiveCommand::Fetch { directory }) => {
            archive::fetch(&mut client, &directory)
        }
        Command::Watch => watch(&mut client),
        Command::Help => Ok(()),
    }
}

fn info(client: &mut Client) -> Result<(), String> {
    let info = client.hello().map_err(|error| format!("hello: {error}"))?;
    let report = client
        .crash_report()
        .map_err(|error| format!("crash report: {error}"))?;
    println!("agent: {}", info.name);
    println!("protocol version: {}", info.version);
    println!("crashes since the agent started: {}", report.number);
    Ok(())
}

fn read(
    client: &mut Client,
    address: u32,
    length: u32,
    out: Option<std::path::PathBuf>,
) -> Result<(), String> {
    let bytes = client
        .read_range(address, length)
        .map_err(|error| format!("read: {error}"))?;
    match out {
        Some(path) => {
            fs::write(&path, &bytes).map_err(|error| format!("{}: {error}", path.display()))?;
            eprintln!("wrote {} bytes to {}", bytes.len(), path.display());
        }
        None => print!("{}", dump::hex_dump(address, &bytes)),
    }
    Ok(())
}

fn print_report(number: u32, text: &str) {
    println!("crash {number}");
    println!("{text}");
}

fn crash(client: &mut Client, options: &CrashOptions) -> Result<(), String> {
    let report = client
        .crash_report()
        .map_err(|error| format!("crash report: {error}"))?;
    if report.number == 0 {
        println!("no crash since the agent started");
        return Ok(());
    }
    if options.raw {
        print_report(report.number, &report.text);
    } else {
        println!("crash {}", report.number);
        print_parsed(&report.text, options.elf.as_deref())?;
    }
    Ok(())
}

fn crash_from_file(path: &Path, options: &CrashOptions) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    if options.raw {
        println!("{text}");
        Ok(())
    } else {
        print_parsed(&text, options.elf.as_deref())
    }
}

fn print_parsed(text: &str, elf: Option<&Path>) -> Result<(), String> {
    let report = Report::parse(text);
    let sources = match elf {
        Some(path) => Symbols::load(path)?.locate_all(&report),
        None => Vec::new(),
    };
    print!("{}", render::format_report(&report, &sources));
    Ok(())
}

fn restart(client: &mut Client) -> Result<(), String> {
    client
        .restart()
        .map_err(|error| format!("restart: {error}"))?;
    println!("the console is restarting");
    Ok(())
}

fn watch(client: &mut Client) -> Result<(), String> {
    eprintln!("watching for crashes");
    loop {
        let Event::Crash { number } = client
            .next_event()
            .map_err(|error| format!("connection lost: {error}"))?;
        eprintln!("crash {number} announced");
        let report = client
            .crash_report()
            .map_err(|error| format!("crash report: {error}"))?;
        print_report(report.number, &report.text);
    }
}
