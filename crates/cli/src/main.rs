mod archive;
mod args;
mod bsp;
mod cpu;
mod dump;
mod memory;
mod remote_control;
mod render;
mod run;
mod sd;

use std::fs;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use args::{ArchiveCommand, BspCommand, Command, CrashOptions, SdCommand};
use protocol::{Client, Event};
use report::Report;
use report::symbols::Symbols;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

fn main() -> ExitCode {
    let environment_console = std::env::var("WIIU_CONSOLE").ok();

    let options = match args::parse(std::env::args().skip(1), environment_console) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("cafe-debug: {message}\n\n{}", args::usage());
            return ExitCode::from(2);
        }
    };

    if options.command == Command::Help {
        println!("{}", args::usage());
        return ExitCode::SUCCESS;
    }

    if let Command::Run(run_options) = options.command {
        return match run::run(&options.console, run_options) {
            Ok(code) => ExitCode::from(code),
            Err(message) => {
                eprintln!("cafe-debug: {message}");
                ExitCode::FAILURE
            }
        };
    }

    if let Command::Launch { program, timeout } = options.command {
        return match runner::launch(
            &options.console,
            &program,
            timeout,
            runner::RunControl::default(),
        ) {
            Ok(receipt) => {
                println!(
                    "upload complete: {} bytes from {} in {} ms",
                    receipt.bytes,
                    receipt.program.display(),
                    receipt.elapsed_ms
                );

                if receipt.execution_confirmed {
                    println!("program execution confirmed");
                } else {
                    println!("program execution was not confirmed");
                }

                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("cafe-debug: launch: {message}");
                ExitCode::FAILURE
            }
        };
    }

    if options.command == Command::Bsp(BspCommand::List) {
        return match bsp::list() {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("cafe-debug: {message}");
                ExitCode::FAILURE
            }
        };
    }

    match run(&options.console, options.command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("cafe-debug: {message}");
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

    if let Command::Write {
        address,
        bytes,
        yes: false,
    } = &command
    {
        return Err(memory::write_preview(*address, bytes));
    }

    match &command {
        Command::Screenshot { screen, file } => {
            return remote_control::screenshot(console, *screen, file);
        }
        Command::Input { steps } => return remote_control::input(console, steps),
        _ => {}
    }

    let target = args::console_target(console);
    let mut client = Client::connect(target.as_str(), CONNECT_TIMEOUT)
        .map_err(|error| format!("cannot connect to {target}: {error}"))?;

    match command {
        Command::Info => info(&mut client),
        Command::Regions => regions(&mut client),
        Command::Led => led(&mut client),
        Command::Cpu { seconds } => cpu::run(&mut client, seconds),
        Command::Read {
            address,
            length,
            out,
        } => read(&mut client, address, length, out),
        Command::Write { address, bytes, .. } => memory::write(&mut client, address, &bytes),
        Command::Threads(options) => memory::threads(&mut client, &options),
        Command::Crash(options) => crash(&mut client, &options),
        Command::Restart { force } => restart(&mut client, force),
        Command::Archive(ArchiveCommand::List) => archive::list(&mut client),
        Command::Archive(ArchiveCommand::Fetch { directory }) => {
            archive::fetch(&mut client, &directory)
        }
        Command::Sd(SdCommand::List { path }) => sd::list(&mut client, &path),
        Command::Sd(SdCommand::Get { remote, local }) => sd::get(&mut client, &remote, &local),
        Command::Sd(SdCommand::Pull { remote, local }) => sd::pull(&mut client, &remote, &local),
        Command::Sd(SdCommand::Put { local, remote }) => sd::put(&mut client, &local, &remote),
        Command::Sd(SdCommand::Remove { path }) => sd::remove(&mut client, &path),
        Command::Sd(SdCommand::Rename { from, to }) => sd::rename(&mut client, &from, &to),
        Command::Sd(SdCommand::MakeDirectory { path }) => sd::make_directory(&mut client, &path),
        Command::Bsp(BspCommand::List) => unreachable!("BSP catalog is printed offline"),
        Command::Bsp(BspCommand::Read { attribute }) => bsp::read(&mut client, attribute),
        Command::Bsp(BspCommand::LedPulse { color, duration_ms }) => {
            bsp::pulse(&mut client, color, duration_ms)
        }
        Command::Bsp(BspCommand::LedRestore { ticket }) => bsp::restore(&mut client, ticket),
        Command::Bsp(BspCommand::LedStatus) => bsp::status(&mut client),
        Command::Bsp(BspCommand::Drh { mode }) => bsp::drh(&mut client, mode),
        Command::Bsp(BspCommand::Fan { mode }) => bsp::fan(&mut client, mode),
        Command::Watch => watch(&mut client),
        Command::Help => Ok(()),
        Command::Run(_) => unreachable!("run is handled before the agent connection"),
        Command::Launch { .. } => unreachable!("launch is handled before the agent connection"),
        Command::Screenshot { .. } | Command::Input { .. } => {
            unreachable!("remote control is handled before the agent connection")
        }
    }
}

fn regions(client: &mut Client) -> Result<(), String> {
    let regions = client.memory_regions().map_err(|error| match error {
        protocol::Error::Agent(protocol::ErrorCode::UnknownType) => {
            "memory regions: this agent needs an updated toolkit MochaPayload".to_string()
        }
        error => format!("memory regions: {error}"),
    })?;
    println!("Readable ranges in the IOSU address space (end exclusive):");

    for region in regions {
        let method = match region.method {
            protocol::ReadMethod::KernelRead32 => "kernel read32",
            protocol::ReadMethod::McpLoads => "MCP loads",
        };
        println!(
            "{:#010x}..{:#010x}  {method}",
            region.start, region.end_exclusive
        );
    }

    println!("These are IOSU addresses, not Cafe OS effective addresses.");
    Ok(())
}

fn led(client: &mut Client) -> Result<(), String> {
    let status = client.led_status().map_err(|error| match error {
        protocol::Error::Agent(protocol::ErrorCode::UnknownType) => {
            "LED status: this agent needs an updated toolkit MochaPayload".to_string()
        }
        error => format!("LED status: {error}"),
    })?;

    let state = match status.state {
        protocol::LedState::Waiting => "waiting",
        protocol::LedState::Starting => "starting",
        protocol::LedState::Alternating => "alternating",
        protocol::LedState::Failed => "failed",
        protocol::LedState::Disabled => "disabled",
    };

    println!("state: {state}");
    println!(
        "last service error: {} ({:#010x})",
        status.last_error, status.last_error as u32
    );

    println!("transitions: {}", status.transitions);
    println!("last verified LED byte: {:#04x}", status.value);
    Ok(())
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

fn restart(client: &mut Client, force: bool) -> Result<(), String> {
    let result = if force {
        client.force_restart()
    } else {
        client.restart()
    };
    result.map_err(|error| match error {
        protocol::Error::Agent(protocol::ErrorCode::UnknownType) if force => {
            "restart: the agent is too old for --force; update it".into()
        }
        error => format!("restart: {error}"),
    })?;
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
