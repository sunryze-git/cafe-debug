//! The tools that only need the agent: crashes, memory, the SD card and hardware values
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use protocol::{BspAttribute, Client, MAX_READ, ReadMethod, SdList, SdRead};
use report::Report;
use report::symbols::Symbols;
use serde_json::{Value, json};

use crate::console::{Call, Console};
use crate::tools::{Effect, Output, Tool, arguments};

const MAX_MEMORY_READ: u32 = 1 << 14;
const MAX_SD_DOWNLOAD: u32 = 128 << 20;
const SD_ROOT: &str = "/vol/external01";
/// The console keeps the logs of its last 100 fatal errors, numbered by their count modulo 100
const ARCHIVE_SIZE: u32 = 100;

pub fn tools() -> Vec<Tool> {
    let tool = |name, description: &str, schema, run| Tool {
        name,
        description: description.to_owned(),
        effect: Effect::Reads,
        in_order: false,
        schema,
        run,
    };
    let sd_path = json!({"type": "string", "minLength": SD_ROOT.len(), "maxLength": 255,
        "description": "Absolute path below /vol/external01, the SD card's root"});
    let attributes: Vec<_> = BspAttribute::ALL.iter().map(|value| value.name()).collect();
    vec![
        tool(
            "crash_report",
            "Why the running program crashed: the reason, the place, the stack trace and the registers. Without a crash it says so. `archived` reads an earlier crash from the console's own archive, which survives restarts.",
            arguments(
                json!({
                    "archived": {"type": "integer", "minimum": 1, "maximum": ARCHIVE_SIZE, "description": "1 is the console's newest archived crash, 2 the one before"},
                    "elf": {"type": "string", "minLength": 1, "description": "Local .elf or .rpx with debug information of the crashed build, for source lines"},
                    "raw": {"type": "boolean", "description": "Also return the system log text the report was made from: the last part, which can begin inside a line"}
                }),
                &[],
            ),
            crash_report,
        ),
        tool(
            "memory_regions",
            "List the memory ranges read_memory can read. The addresses are physical, as the console's IOSU processor sees them. Program pointers are Cafe OS effective addresses, which are different.",
            arguments(json!({}), &[]),
            memory_regions,
        ),
        tool(
            "read_memory",
            "Read physical memory inside one range of memory_regions, as a hex dump with ASCII. A program must have flushed its cache for new values to be visible.",
            arguments(
                json!({
                    "address": {"type": "string", "minLength": 1, "maxLength": 10, "description": "Decimal, or hexadecimal with 0x"},
                    "length": {"type": "integer", "minimum": 1, "maximum": MAX_MEMORY_READ, "description": "In bytes; 256 bytes are 16 lines"}
                }),
                &["address", "length"],
            ),
            read_memory,
        ),
        tool(
            "list_sd",
            "List a folder on the console's SD card, 16 entries at a time. Pass next_offset as offset for the next page; it is null on the last page.",
            arguments(
                json!({"path": sd_path, "offset": {"type": "integer", "minimum": 0, "maximum": u32::MAX}}),
                &["path"],
            ),
            list_sd,
        ),
        tool(
            "download_sd_file",
            "Copy a file from the console's SD card to a new local file. An existing local file is not overwritten.",
            arguments(
                json!({
                    "path": sd_path,
                    "local_path": {"type": "string", "minLength": 1, "maxLength": 4096},
                    "max_bytes": {"type": "integer", "minimum": 0, "maximum": MAX_SD_DOWNLOAD, "default": MAX_SD_DOWNLOAD, "description": "Refuse a larger file"}
                }),
                &["path", "local_path"],
            ),
            download_sd_file,
        ),
        tool(
            "bsp_catalog",
            "List the hardware values bsp_read can read, with their size in bytes and system name. Does not ask the console.",
            arguments(json!({}), &[]),
            bsp_catalog,
        ),
        tool(
            "bsp_read",
            "Read one hardware value as raw bytes. They are not decoded, and most have no documented meaning. fan_mode is a control state, not a fan speed. No temperature can be read.",
            arguments(
                json!({"attribute": {"type": "string", "enum": attributes}}),
                &["attribute"],
            ),
            bsp_read,
        ),
        Tool {
            effect: Effect::Changes,
            ..tool(
                "bsp_pulse_led",
                "Light the LED on the front of the Wii U in a colour, then put back what it showed. Useful to show a person which console this is. Give color or value.",
                arguments(
                    json!({
                        "color": {"type": "string", "enum": ["blue", "red", "purple", "orange"]},
                        "value": {"type": "integer", "minimum": 0, "maximum": protocol::BSP_LED_MASK, "description": "Bits: 32 blue, 16 blue blinks, 8 red, 4 red blinks, 2 orange, 1 orange blinks. A blink needs its colour too"},
                        "duration_ms": {"type": "integer", "minimum": 0, "maximum": 5000, "default": 1000, "description": "100 to 5000, or 0 to hold until bsp_restore_led"}
                    }),
                    &[],
                ),
                bsp_pulse_led,
            )
        },
        Tool {
            effect: Effect::Changes,
            ..tool(
                "bsp_restore_led",
                "End a bsp_pulse_led change early, or one that is held, and put back what the LED showed.",
                arguments(
                    json!({"ticket": {"type": "integer", "minimum": 1, "maximum": u32::MAX, "description": "From bsp_pulse_led"}}),
                    &["ticket"],
                ),
                bsp_restore_led,
            )
        },
        tool(
            "bsp_led_status",
            "How the last bsp_pulse_led change went: idle, queued, active, restored, failed or cancelled.",
            arguments(json!({}), &[]),
            bsp_led_status,
        ),
    ]
}

/// The report in short, for tools that notice a crash
pub fn summary(text: &str) -> Value {
    let report = Report::parse(text);
    json!({
        "reason": report.title(),
        "detail": report.detail(),
        "place": report.place().map(|frame| format!("{} in {}", frame.label(), frame.module)),
        "program": report.program
    })
}

fn crash_report(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    let symbols = arguments["elf"]
        .as_str()
        .map(|path| Symbols::load(Path::new(path)))
        .transpose()?;
    let mut agent = console.agent(call)?;
    let (mut details, text) = match arguments["archived"].as_u64() {
        Some(age) => archived_crash(&mut agent, age as u32)?,
        None => {
            let crash = agent
                .crash_report()
                .map_err(|error| format!("crash report: {error}"))?;
            if crash.number == 0 {
                return Ok(json!({
                    "crashed": false,
                    "note": "Nothing crashed since the console started. archived: 1 reads the newest crash before that"
                })
                .into());
            }
            (json!({"crashed": true}), crash.text)
        }
    };

    let report = Report::parse(&text);
    let sources = symbols
        .map(|symbols| symbols.locate_all(&report))
        .unwrap_or_default();
    // The console's archive counts one further than the log text, which the other reports show
    if let Some(count) = report
        .crash_count
        .filter(|_| details["crash_number"].is_u64())
    {
        details["crash_number"] = count.into();
    }
    details["summary"] = summary(&text);
    details["report"] = report::format_report(&report, &sources).into();
    if arguments["raw"] == true {
        details["raw"] = text.into();
    }
    Ok(details.into())
}

fn archived_crash(agent: &mut Client, age: u32) -> Result<(Value, String), String> {
    let mut read = |name: &str| {
        agent
            .read_system_log(name)
            .map_err(|error| format!("crash archive, {name}: {error}"))
    };
    let meta = read("meta.bin")?;
    let count = meta
        .first_chunk()
        .map(|bytes| u32::from_be_bytes(*bytes))
        .ok_or("the console's crash archive has no count")?;
    let number = archive_number(count, age)
        .ok_or_else(|| format!("the console has only had {count} crashes"))?;
    let bytes = read(&format!("{}.log", number % ARCHIVE_SIZE))?;
    let text = String::from_utf8_lossy(&bytes).replace('\0', "");
    let booted = text.lines().next().unwrap_or_default().trim();
    let details = json!({"crash_number": number, "console_started": booted});
    Ok((details, text))
}

/// The lifetime number of the crash that is the `age`th newest of `count`
fn archive_number(count: u32, age: u32) -> Option<u32> {
    (count + 1).checked_sub(age).filter(|number| *number > 0)
}

fn memory_regions(console: &Console, call: &Call, _: &Value) -> Result<Output, String> {
    let regions: Vec<_> = console
        .agent(call)?
        .memory_regions()
        .map_err(|error| format!("memory regions: {error}"))?
        .into_iter()
        .map(|region| {
            let method = match region.method {
                ReadMethod::KernelRead32 => "kernel_read32",
                ReadMethod::McpLoads => "mcp_loads",
            };
            json!({
                "start": format!("0x{:08x}", region.start),
                "end_exclusive": format!("0x{:08x}", region.end_exclusive),
                "contents": contents(region.start),
                "method": method
            })
        })
        .collect();
    Ok(json!({"address_space": "physical", "regions": regions}).into())
}

/// What docs/protocol.md says of the range
fn contents(start: u32) -> &'static str {
    match start {
        0 => "MEM1, 32 MiB of fast memory, mostly graphics",
        0x1400_0000 => "system memory of the PowerPC",
        0x5000_0000 => "the running program's memory",
        _ => "",
    }
}

fn read_memory(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    let address = parse_address(arguments["address"].as_str().unwrap_or_default())?;
    let length = arguments["length"].as_u64().unwrap_or_default() as u32;
    let bytes = console
        .agent(call)?
        .read_memory(address, length)
        .map_err(|error| match error {
            protocol::Error::Refused { .. } => format!("{error}; memory_regions lists them"),
            error => format!("read memory: {error}"),
        })?;
    Ok(json!({
        "address": format!("0x{address:08x}"),
        "length": bytes.len(),
        "dump": hex_dump(address, &bytes)
    })
    .into())
}

fn hex_dump(address: u32, bytes: &[u8]) -> String {
    let mut text = String::new();
    for (row, bytes) in bytes.chunks(16).enumerate() {
        let words: Vec<String> = bytes
            .chunks(4)
            .map(|word| word.iter().map(|byte| format!("{byte:02x}")).collect())
            .collect();
        let ascii: String = bytes
            .iter()
            .map(|&byte| match byte {
                0x20..=0x7e => char::from(byte),
                _ => '.',
            })
            .collect();
        let at = u64::from(address) + row as u64 * 16;
        text.push_str(&format!("{at:08x}  {:<35}  {ascii}\n", words.join(" ")));
    }
    text
}

fn parse_address(text: &str) -> Result<u32, String> {
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => text.parse(),
    }
    .map_err(|_| "address must be a 32-bit number, decimal or hexadecimal with 0x".into())
}

pub fn check_sd_path(path: &str) -> Result<(), String> {
    let rest = path.strip_prefix(SD_ROOT);
    let valid = path
        .bytes()
        .all(|byte| (0x20..=0x7e).contains(&byte) && byte != b'\\')
        && rest.is_some_and(|rest| {
            rest.is_empty()
                || rest.strip_prefix('/').is_some_and(|rest| {
                    rest.split('/').all(|part| !matches!(part, "" | "." | ".."))
                })
        });
    if valid {
        Ok(())
    } else {
        Err(format!(
            "`{path}` is not a path on the SD card: it must start with {SD_ROOT}, in ASCII, without a / at the end and without . or .. parts"
        ))
    }
}

/// The console file system's status, in words where they are known
fn file_status(path: &str, status: u32) -> String {
    match status {
        0xfffc_ffe9 => format!("{path} does not exist on the console"),
        _ => format!("{path}: the console's file system answered {status:#010x}"),
    }
}

fn list_sd(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    let path = arguments["path"].as_str().unwrap_or_default();
    let offset = arguments["offset"].as_u64().unwrap_or(0) as u32;
    check_sd_path(path)?;
    let listed = console
        .agent(call)?
        .list_sd(path, offset)
        .map_err(|error| format!("list {path}: {error}"))?;
    match listed {
        SdList::Entries {
            next_offset,
            entries,
        } => {
            let entries: Vec<_> = entries
                .into_iter()
                .map(|entry| {
                    json!({"name": entry.name, "directory": entry.directory, "size": entry.size})
                })
                .collect();
            Ok(json!({"path": path, "next_offset": next_offset, "entries": entries}).into())
        }
        SdList::Failed(status) => Err(file_status(path, status)),
    }
}

struct PartialOutput {
    path: PathBuf,
    file: File,
    complete: bool,
}

impl Drop for PartialOutput {
    fn drop(&mut self) {
        if !self.complete {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn download_sd_file(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    let path = arguments["path"].as_str().unwrap_or_default();
    let local = Path::new(arguments["local_path"].as_str().unwrap_or_default());
    let limit = arguments["max_bytes"]
        .as_u64()
        .map_or(MAX_SD_DOWNLOAD, |limit| limit as u32);
    check_sd_path(path)?;
    let mut agent = console.agent(call)?;
    let bytes = download_with(path, local, limit, |offset| {
        call.check()?;
        agent.set_deadline(Some(Instant::now() + Duration::from_secs(15)));
        agent
            .read_sd(path, offset, MAX_READ)
            .map_err(|error| format!("download stopped at {offset} bytes: {error}"))
    })?;
    Ok(json!({"path": path, "local_path": local, "bytes_written": bytes}).into())
}

fn download_with(
    remote: &str,
    local: &Path,
    max_bytes: u32,
    mut read_part: impl FnMut(u32) -> Result<SdRead, String>,
) -> Result<u32, String> {
    let failed = |error: std::io::Error| format!("{}: {error}", local.display());
    let mut output = PartialOutput {
        path: local.to_owned(),
        file: OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(local)
            .map_err(failed)?,
        complete: false,
    };

    let mut offset = 0u32;
    let mut expected_size = None;

    loop {
        let (size, bytes) = match read_part(offset)? {
            SdRead::Data { size, bytes } => (size, bytes),
            SdRead::Refused => return Err(format!("the agent refused {remote}")),
            SdRead::Failed(status) => return Err(file_status(remote, status)),
        };
        if *expected_size.get_or_insert(size) != size {
            return Err(format!("{remote} changed size during the download"));
        }
        if size > max_bytes {
            return Err(format!(
                "{remote} is {size} bytes, above max_bytes {max_bytes}"
            ));
        }

        let expected = size.saturating_sub(offset).min(MAX_READ) as usize;
        if bytes.len() != expected {
            return Err(format!(
                "expected {expected} bytes at offset {offset:#x}, received {}",
                bytes.len()
            ));
        }

        output.file.write_all(&bytes).map_err(failed)?;
        offset += bytes.len() as u32;
        if offset == size {
            output.complete = true;
            return Ok(offset);
        }
    }
}

fn bsp_catalog(_: &Console, _: &Call, _: &Value) -> Result<Output, String> {
    let attributes: Vec<_> = BspAttribute::ALL
        .iter()
        .map(|attribute| {
            json!({"name": attribute.name(), "entity": attribute.entity(), "size": attribute.size()})
        })
        .collect();
    Ok(json!({"attributes": attributes}).into())
}

fn bsp_read(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    let name = arguments["attribute"].as_str().unwrap_or_default();
    let attribute = BspAttribute::from_name(name).ok_or("unknown attribute")?;
    let bytes = console
        .agent(call)?
        .read_bsp(attribute)
        .map_err(|error| format!("read {name}: {error}"))?;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(json!({"attribute": name, "entity": attribute.entity(), "bytes_hex": hex}).into())
}

fn bsp_pulse_led(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    let color = match (arguments["color"].as_str(), arguments["value"].as_u64()) {
        (Some("blue"), None) => protocol::BSP_LED_BLUE,
        (Some("red"), None) => protocol::BSP_LED_RED,
        (Some("purple"), None) => protocol::BSP_LED_PURPLE,
        (Some("orange"), None) => protocol::BSP_LED_ORANGE,
        (None, Some(value)) => value as u32,
        _ => return Err("give either color or value".into()),
    };
    let duration_ms = arguments["duration_ms"].as_u64().unwrap_or(1000) as u32;
    if (1..100).contains(&duration_ms) {
        return Err("duration_ms must be 100 to 5000, or 0 to hold".into());
    }
    let ticket = console
        .agent(call)?
        .pulse_led(color, duration_ms)
        .map_err(|error| match error {
            protocol::Error::BspStatus { status: -1003 } => {
                "the LED is still showing an earlier bsp_pulse_led. Wait for it to end, or end it with bsp_restore_led".into()
            }
            error => format!("LED: {error}"),
        })?;
    Ok(json!({"ticket": ticket, "duration_ms": duration_ms, "held": duration_ms == 0}).into())
}

fn bsp_restore_led(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    let ticket = arguments["ticket"].as_u64().unwrap_or_default() as u32;
    console
        .agent(call)?
        .restore_led(ticket)
        .map_err(|error| match error {
            protocol::Error::BspStatus { status: -1004 } => {
                format!("ticket {ticket} is not showing: it has ended, or never existed")
            }
            error => format!("LED: {error}"),
        })?;
    Ok(json!({"ticket": ticket, "restore_requested": true}).into())
}

fn bsp_led_status(console: &Console, call: &Call, _: &Value) -> Result<Output, String> {
    let status = console
        .agent(call)?
        .bsp_led_status()
        .map_err(|error| format!("LED status: {error}"))?;
    Ok(led_status(status).into())
}

fn led_status(status: protocol::BspLedStatus) -> Value {
    let state = match status.state {
        protocol::BspLedState::Idle => "idle",
        protocol::BspLedState::Queued => "queued",
        protocol::BspLedState::Active => "active",
        protocol::BspLedState::Restored => "restored",
        protocol::BspLedState::Failed => "failed",
        protocol::BspLedState::Cancelled => "cancelled",
    };

    json!({
        "ticket": status.ticket,
        "state": state,
        "error": status.error,
        "shown_value": status.color,
        // The agent reads it when the change starts
        "original_value": (!matches!(state, "idle" | "queued")).then_some(status.original),
        "duration_ms": status.duration_ms
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_directory(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("cafe-debug-mcp-{name}-{}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        directory
    }

    #[test]
    fn a_dump_shows_addresses_words_and_text() {
        let dump = hex_dump(0x5000_0000, b"WUHB\0\x7f~ 0123456789");
        assert_eq!(
            dump,
            "50000000  57554842 007f7e20 30313233 34353637  WUHB..~ 01234567\n\
             50000010  3839                                 89\n"
        );
        assert!(hex_dump(0xffff_fff0, &[0; 17]).contains("100000000  00"));
    }

    #[test]
    fn addresses_are_decimal_or_hexadecimal() {
        assert_eq!(parse_address("0x50000000"), Ok(0x5000_0000));
        assert_eq!(parse_address("16"), Ok(16));
        for wrong in ["-1", "0x100000000", "50g", "0x"] {
            assert!(parse_address(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn sd_paths_stay_on_the_card() {
        for path in ["/vol/external01", "/vol/external01/wiiu/a b.txt"] {
            assert_eq!(check_sd_path(path), Ok(()));
        }
        for path in [
            "/vol/external01/",
            "/vol/external01x",
            "/vol/external01/../otp",
            "/vol/external01/a//b",
            "/vol/external01/a\\b",
            "/vol/external01/\u{e9}",
            "/vol/storage_mlc01/sys",
            "wiiu/apps",
        ] {
            assert!(check_sd_path(path).is_err(), "{path}");
        }
    }

    #[test]
    fn archived_crashes_count_back_from_the_newest() {
        assert_eq!(archive_number(231, 1), Some(231));
        assert_eq!(archive_number(231, 100), Some(132));
        assert_eq!(archive_number(2, 2), Some(1));
        assert_eq!(archive_number(2, 3), None);
        assert_eq!(archive_number(0, 1), None);
    }

    #[test]
    fn a_download_is_read_in_parts_and_never_overwrites() {
        let directory = test_directory("download");
        let local = directory.join("dump.bin");
        let size = MAX_READ + 3;
        let mut calls = Vec::new();
        let bytes = download_with("dump", &local, size, |offset| {
            calls.push(offset);
            let chunk = if offset == 0 { MAX_READ as usize } else { 3 };
            Ok(SdRead::Data {
                size,
                bytes: vec![0x5a; chunk],
            })
        });
        assert_eq!(bytes, Ok(size));
        assert_eq!(calls, [0, MAX_READ]);
        assert_eq!(std::fs::metadata(&local).unwrap().len(), u64::from(size));

        std::fs::write(&local, b"keep").unwrap();
        let again = download_with("dump", &local, size, |_| panic!("must not read"));
        assert!(again.is_err());
        assert_eq!(std::fs::read(&local).unwrap(), b"keep");
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_failed_download_leaves_no_file() {
        let directory = test_directory("failed-download");
        let local = directory.join("part.bin");
        let mut sizes = [MAX_READ + 1, MAX_READ + 2].into_iter();
        let changed = download_with("part", &local, MAX_READ + 10, |_| {
            Ok(SdRead::Data {
                size: sizes.next().unwrap(),
                bytes: vec![1; MAX_READ as usize],
            })
        });
        assert!(changed.unwrap_err().contains("changed size"));

        let large = |_| {
            Ok(SdRead::Data {
                size: 11,
                bytes: vec![1; 11],
            })
        };
        let refused = download_with("part", &local, 10, large).unwrap_err();
        assert!(refused.contains("11 bytes"), "{refused}");
        let missing = download_with("part", &local, 10, |_| Ok(SdRead::Failed(0xfffc_ffe9)));
        assert!(missing.unwrap_err().contains("does not exist"));
        assert!(!local.exists());
        std::fs::remove_dir_all(directory).unwrap();
    }
}
