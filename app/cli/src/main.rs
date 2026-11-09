mod args;
mod dump;

use std::fs;
use std::process::ExitCode;
use std::time::Duration;

use args::{Command, USAGE};
use protocol::{Client, Event};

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
        Command::Crash => crash(&mut client),
        Command::Restart => restart(&mut client),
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

fn crash(client: &mut Client) -> Result<(), String> {
    let report = client
        .crash_report()
        .map_err(|error| format!("crash report: {error}"))?;
    if report.number == 0 {
        println!("no crash since the agent started");
    } else {
        print_report(report.number, &report.text);
    }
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
