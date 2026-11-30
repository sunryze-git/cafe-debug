use protocol::{
    Client, Error, ErrorCode, MAX_SCAN_SPAN, MAX_SCAN_THREADS, ThreadScan, WriteResult,
};

use crate::args::ThreadsOptions;
use crate::dump;

/// Bytes of an OSThread that `threads` reads
const THREAD_SIZE: u32 = 0x6a0;
/// Where the "tHrD" tag sits in an OSThread
const TAG_OFFSET: u32 = 0x320;
/// The PowerPC application area, effective addresses; the agent sees it at physical + 0x40000000
const EFFECTIVE_START: u32 = 0x1000_0000;
const EFFECTIVE_END: u32 = 0x5000_0000;
const EFFECTIVE_TO_PHYSICAL: u32 = 0x4000_0000;
const NAME_LENGTH: u32 = 64;
const CONTEXT_TAG: &[u8; 8] = b"OSContxt";

fn old_agent(what: &str, error: Error) -> String {
    match error {
        Error::Agent(ErrorCode::UnknownType) => {
            format!("{what}: this agent needs an updated toolkit MochaPayload")
        }
        error => format!("{what}: {error}"),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What `write` says when it stops before contacting the console
pub fn write_preview(address: u32, bytes: &[u8]) -> String {
    format!(
        "not writing without --yes; it would write {} bytes at {address:#010x}: {}",
        bytes.len(),
        hex(bytes)
    )
}

pub fn write(client: &mut Client, address: u32, bytes: &[u8]) -> Result<(), String> {
    match client
        .write_memory(address, bytes)
        .map_err(|error| old_agent("write", error))?
    {
        WriteResult::Refused => Err(format!(
            "write: the agent refused {} bytes at {address:#010x}; it writes only inside its writable ranges",
            bytes.len()
        )),
        WriteResult::Written(read_back) => {
            print!("{}", dump::hex_dump(address, &read_back));
            if read_back == bytes {
                return Ok(());
            }
            eprintln!("written:");
            eprint!("{}", dump::hex_dump(address, bytes));
            Err("write: the read-back on stdout differs from the bytes written".to_string())
        }
    }
}

/// The OSThread addresses in `[start, end)`, found in scans of at most 64 MiB
pub fn find_threads(
    start: u32,
    end: u32,
    mut scan: impl FnMut(u32, u32, u32) -> Result<ThreadScan, String>,
) -> Result<Vec<u32>, String> {
    let mut found = Vec::new();
    let mut cursor = start;
    while cursor < end {
        let chunk_end = end.min(cursor.saturating_add(MAX_SCAN_SPAN));
        let ThreadScan::Found { next, threads } = scan(cursor, chunk_end, MAX_SCAN_THREADS)? else {
            return Err(format!(
                "the agent refused to scan {cursor:#010x}..{chunk_end:#010x}; it scans only readable ranges read with plain loads"
            ));
        };
        found.extend(threads);
        // A scan reports tags at or above its start plus the tag offset, so resume that far back
        // to catch a thread whose tag lies beyond where the scan stopped
        let resume = next.saturating_sub(TAG_OFFSET);
        cursor = if next < end && resume > cursor {
            resume
        } else {
            next
        };
    }
    found.sort_unstable();
    found.dedup();
    Ok(found)
}

#[derive(Debug, PartialEq, Eq)]
pub struct ThreadContext {
    pub tagged: bool,
    pub srr0: u32,
    pub lr: u32,
    pub r1: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Thread {
    pub address: u32,
    pub state: &'static str,
    pub attr: u8,
    pub id: u16,
    pub suspend: i32,
    pub priority: i32,
    pub entry: u32,
    pub stack_end: u32,
    pub stack_start: u32,
    pub name: u32,
    pub context: ThreadContext,
}

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn state_name(state: u8) -> Option<&'static str> {
    match state {
        0 => Some("none"),
        1 => Some("ready"),
        2 => Some("running"),
        4 => Some("waiting"),
        8 => Some("moribund"),
        _ => None,
    }
}

/// `None` for a tag hit that is not an OSThread: an unknown state or a priority outside 0..=127
pub fn parse_thread(address: u32, bytes: &[u8]) -> Option<Thread> {
    if bytes.len() != THREAD_SIZE as usize {
        return None;
    }

    let state = state_name(bytes[0x324])?;
    let priority = word(bytes, 0x32c) as i32;

    if !(0..=127).contains(&priority) {
        return None;
    }

    Some(Thread {
        address,
        state,
        attr: bytes[0x325],
        id: u16::from_be_bytes([bytes[0x326], bytes[0x327]]),
        suspend: word(bytes, 0x328) as i32,
        priority,
        entry: word(bytes, 0x39c),
        stack_end: word(bytes, 0x398),
        stack_start: word(bytes, 0x394),
        name: word(bytes, 0x5c0),
        context: ThreadContext {
            tagged: bytes[..8] == *CONTEXT_TAG,
            srr0: word(bytes, 0x98),
            lr: word(bytes, 0x8c),
            r1: word(bytes, 0x0c),
        },
    })
}

/// The thread's name: the string its effective address points at, or the address itself
pub fn thread_name(name: u32, mut read: impl FnMut(u32, u32) -> Result<Vec<u8>, String>) -> String {
    if !(EFFECTIVE_START..EFFECTIVE_END).contains(&name) {
        return format!("<{name:#010x}>");
    }

    match read(name + EFFECTIVE_TO_PHYSICAL, NAME_LENGTH) {
        Ok(bytes) => {
            let text = bytes.split(|&byte| byte == 0).next().unwrap_or_default();
            let text: String = text
                .iter()
                .map(|&byte| {
                    if byte.is_ascii_graphic() || byte == b' ' {
                        byte as char
                    } else {
                        '.'
                    }
                })
                .collect();
            format!("\"{text}\"")
        }
        Err(_) => format!("<{name:#010x} unreadable>"),
    }
}

pub fn format_thread(thread: &Thread, name: &str, with_context: bool) -> String {
    let mut line = format!(
        "{:08x}  {:<8}  attr {:#04x}  id {:<5}  susp {}  prio {:<3}  entry {:#010x}  stack {:#010x}-{:#010x}  {name}",
        thread.address,
        thread.state,
        thread.attr,
        thread.id,
        thread.suspend,
        thread.priority,
        thread.entry,
        thread.stack_end,
        thread.stack_start,
    );

    if with_context {
        let context = &thread.context;
        line.push_str(&format!(
            "  srr0 {:#010x}  lr {:#010x}  r1 {:#010x}",
            context.srr0, context.lr, context.r1
        ));
        if !context.tagged {
            line.push_str("  (no OSContxt tag)");
        }
    }

    line
}

pub fn threads(client: &mut Client, options: &ThreadsOptions) -> Result<(), String> {
    let addresses = find_threads(options.start, options.end, |start, end, max| {
        client
            .find_threads(start, end, max)
            .map_err(|error| old_agent("threads", error))
    })?;
    let mut shown = 0;

    for address in &addresses {
        // A hit within 0x6a0 bytes of a range end cannot be a whole OSThread, and its read is refused
        let bytes = match client.read_memory(*address, THREAD_SIZE) {
            Ok(bytes) => bytes,
            Err(Error::Refused { .. }) => continue,
            Err(error) => {
                return Err(format!(
                    "threads: reading the thread at {address:#010x}: {error}"
                ));
            }
        };
        let Some(thread) = parse_thread(*address, &bytes) else {
            continue;
        };

        let name = thread_name(thread.name, |address, length| {
            client
                .read_memory(address, length)
                .map_err(|error| error.to_string())
        });
        println!("{}", format_thread(&thread, &name, options.context));
        shown += 1;
    }

    eprintln!(
        "{shown} threads ({} tag hits, the rest were not OSThreads)",
        addresses.len()
    );

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An OSThread buffer with plausible fields
    fn thread_bytes() -> Vec<u8> {
        let mut bytes = vec![0u8; THREAD_SIZE as usize];
        bytes[..8].copy_from_slice(CONTEXT_TAG);
        bytes[0x0c..0x10].copy_from_slice(&0x1234_5678u32.to_be_bytes());
        bytes[0x8c..0x90].copy_from_slice(&0x0200_0010u32.to_be_bytes());
        bytes[0x98..0x9c].copy_from_slice(&0x0200_0020u32.to_be_bytes());
        bytes[0x320..0x324].copy_from_slice(b"tHrD");
        bytes[0x324] = 2;
        bytes[0x325] = 0x07;
        bytes[0x326..0x328].copy_from_slice(&0x0102u16.to_be_bytes());
        bytes[0x328..0x32c].copy_from_slice(&(-1i32).to_be_bytes());
        bytes[0x32c..0x330].copy_from_slice(&16u32.to_be_bytes());
        bytes[0x394..0x398].copy_from_slice(&0x1100_0000u32.to_be_bytes());
        bytes[0x398..0x39c].copy_from_slice(&0x10fe_0000u32.to_be_bytes());
        bytes[0x39c..0x3a0].copy_from_slice(&0x0200_1000u32.to_be_bytes());
        bytes[0x5c0..0x5c4].copy_from_slice(&0x1009_8d28u32.to_be_bytes());
        bytes
    }

    #[test]
    fn a_thread_line_has_every_field() {
        let thread = parse_thread(0x5012_3000, &thread_bytes()).unwrap();
        assert_eq!(
            format_thread(&thread, "\"Main\"", false),
            "50123000  running   attr 0x07  id 258    susp -1  prio 16   entry 0x02001000  stack 0x10fe0000-0x11000000  \"Main\""
        );
    }

    #[test]
    fn state_names() {
        for (state, name) in [
            (0, "none"),
            (1, "ready"),
            (2, "running"),
            (4, "waiting"),
            (8, "moribund"),
        ] {
            let mut bytes = thread_bytes();
            bytes[0x324] = state;
            assert_eq!(parse_thread(0, &bytes).unwrap().state, name);
        }
    }

    #[test]
    fn tag_hits_that_are_not_threads_are_skipped() {
        for state in [3, 5, 16, 0xff] {
            let mut bytes = thread_bytes();
            bytes[0x324] = state;
            assert_eq!(parse_thread(0, &bytes), None, "state {state}");
        }

        for priority in [-1i32, 128, i32::MIN, i32::MAX] {
            let mut bytes = thread_bytes();
            bytes[0x32c..0x330].copy_from_slice(&priority.to_be_bytes());
            assert_eq!(parse_thread(0, &bytes), None, "priority {priority}");
        }

        for priority in [0i32, 127] {
            let mut bytes = thread_bytes();
            bytes[0x32c..0x330].copy_from_slice(&priority.to_be_bytes());
            assert!(parse_thread(0, &bytes).is_some(), "priority {priority}");
        }

        assert_eq!(parse_thread(0, &thread_bytes()[..0x100]), None);
    }

    #[test]
    fn the_context_adds_its_registers_and_marks_a_missing_tag() {
        let thread = parse_thread(0x5012_3000, &thread_bytes()).unwrap();
        let line = format_thread(&thread, "\"Main\"", true);
        assert!(
            line.ends_with("srr0 0x02000020  lr 0x02000010  r1 0x12345678"),
            "{line}"
        );

        let mut bytes = thread_bytes();
        bytes[..8].fill(0);
        let thread = parse_thread(0x5012_3000, &bytes).unwrap();
        assert!(!thread.context.tagged);
        assert!(
            format_thread(&thread, "\"Main\"", true).ends_with("(no OSContxt tag)"),
            "marked"
        );
        assert!(!format_thread(&thread, "\"Main\"", false).contains("OSContxt"));
    }

    #[test]
    fn a_name_in_the_application_area_is_read_at_the_physical_address() {
        let mut asked = Vec::new();

        let name = thread_name(0x1009_8d28, |address, length| {
            asked.push((address, length));
            let mut bytes = b"Core 1 idle\0garbage".to_vec();
            bytes.resize(64, 0xaa);
            Ok(bytes)
        });

        assert_eq!(name, "\"Core 1 idle\"");
        assert_eq!(asked, [(0x5009_8d28, 64)]);
    }

    #[test]
    fn names_are_printable_and_bounded() {
        let name = thread_name(0x1000_0000, |_, _| Ok([b'a', 0x01, 0xff, b'z'].repeat(16)));
        assert_eq!(name, format!("\"{}\"", "a..z".repeat(16)));
    }

    #[test]
    fn other_name_pointers_print_as_addresses_without_a_read() {
        for pointer in [0, 0x0fff_ffff, 0x5000_0000, 0xffff_ffff] {
            let name = thread_name(pointer, |_, _| panic!("no read expected"));
            assert_eq!(name, format!("<{pointer:#010x}>"));
        }

        assert_eq!(
            thread_name(0x1000_0000, |_, _| Err("refused".into())),
            "<0x10000000 unreadable>"
        );
    }

    #[test]
    fn a_range_is_scanned_in_chunks_that_resume_before_the_stop() {
        let mut calls = Vec::new();

        let found = find_threads(0x5000_0000, 0x5900_0000, |start, end, max| {
            calls.push((start, end, max));
            Ok(match calls.len() {
                1 => ThreadScan::Found {
                    next: 0x5400_0000,
                    threads: vec![0x5000_1000, 0x5300_0000],
                },
                2 => ThreadScan::Found {
                    next: end,
                    threads: vec![0x53ff_fe00, 0x5300_0000],
                },
                _ => ThreadScan::Found {
                    next: end,
                    threads: vec![],
                },
            })
        })
        .unwrap();

        assert_eq!(
            calls,
            [
                (0x5000_0000, 0x5400_0000, 256),
                (0x5400_0000 - TAG_OFFSET, 0x5800_0000 - TAG_OFFSET, 256),
                (0x5800_0000 - 2 * TAG_OFFSET, 0x5900_0000, 256),
            ]
        );
        assert_eq!(found, [0x5000_1000, 0x5300_0000, 0x53ff_fe00]);
    }

    #[test]
    fn a_scan_that_stops_at_the_count_continues_from_next() {
        let mut starts = Vec::new();

        let found = find_threads(0x5000_0000, 0x5000_8000, |start, end, _| {
            starts.push(start);
            Ok(if starts.len() == 1 {
                ThreadScan::Found {
                    next: 0x5000_2000,
                    threads: vec![0x5000_0100],
                }
            } else {
                ThreadScan::Found {
                    next: end,
                    threads: vec![0x5000_3000],
                }
            })
        })
        .unwrap();
        assert_eq!(starts, [0x5000_0000, 0x5000_2000 - TAG_OFFSET]);
        assert_eq!(found, [0x5000_0100, 0x5000_3000]);
    }

    #[test]
    fn a_refused_scan_is_an_error() {
        let error =
            find_threads(0x5000_0000, 0x5000_1000, |_, _, _| Ok(ThreadScan::Refused)).unwrap_err();
        assert!(error.contains("refused"), "{error}");
    }

    #[test]
    fn the_write_preview_names_the_bytes() {
        let text = write_preview(0x5009_8d28, &[0xd1, 0xe0, 0xd1, 0xe0]);
        assert!(text.contains("--yes"), "{text}");
        assert!(text.contains("4 bytes at 0x50098d28: d1e0d1e0"), "{text}");
    }
}
