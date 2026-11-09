# The toolkit application

The desktop side of the toolkit (`vision.md`), and the protocol between it and the agent in IOSU.
`tools.md` lists what it could grow into; this file describes what exists.

## Parts

| Part | Where | Does |
|---|---|---|
| Agent | `agent/`, IOS-MCP | The crash screen, and a TCP server that keeps answering after a PowerPC crash |
| `protocol` | `app/protocol` | Frames, messages and a blocking client, shared by everything on the PC |
| `report` | `app/report` | The crash text parsed into a `Report` (same rules and wording as the crash screen), the demangler, and source lines from a program's ELF (`report::symbols`) |
| `wiiu-debug` | `app/cli` | Command line: `info`, `read`, `crash`, `restart`, `watch` |
| `toolkit` | `app/toolkit` | The GPUI desktop application, binary `wiiu-debug-toolkit` |

Everything on the PC builds with `cargo` inside `nix develop ~/flake#wiiu`.

## Connection

The agent listens on TCP port 7970 of the console and serves one client at a time. The syslog keeps
its own route: the PC sends `WIIU_TCP_SYSLOG_BEACON_V1` to UDP 4445 and the console connects to TCP
7965 (`~/workspace/celeste-wiiu/docs/console.md`).

## Protocol, version 1

Every message is a frame: an 8-byte header, then `length` bytes of payload. All numbers are
big-endian.

| Offset | Size | Field |
|---|---|---|
| 0 | 2 | magic `0x5744` ("WD") |
| 2 | 1 | protocol version, 1 |
| 3 | 1 | type |
| 4 | 4 | payload length, at most 0x10010 |

Requests from the PC, and the agent's replies:

| Type | Request payload | Reply type | Reply payload |
|---|---|---|---|
| `0x01` Hello | none | `0x81` | u16 protocol version, u16 0, then the agent's name in ASCII |
| `0x02` ReadMemory | u32 address, u32 length (at most 0x10000) | `0x82` | u32 status (0 read, 1 refused: not a readable range), then the bytes when read |
| `0x03` CrashReport | none | `0x83` | u32 crash number since the agent started (0: none yet), then the syslog text the agent copied for it |
| `0x04` Restart | none | `0x84` | none; the agent then restarts the console with `IOS_Shutdown(1)` |

Messages the agent sends on its own:

| Type | Payload | When |
|---|---|---|
| `0xC1` Crash | u32 crash number | The crash screen has drawn a crash; `CrashReport` returns its text |
| `0xFF` Error | u32 code (1 unknown type, 2 bad length, 3 bad magic or version) | A request it cannot answer |

### Readable ranges

`ReadMemory` refuses anything outside these ranges, as IOS-MCP sees them: a read of unmapped memory
makes IOSU panic (`research.md`), which would lose the state the read is meant to show.

| Range | What | Read with | Measured |
|---|---|---|---|
| `0x00000000` to `0x02000000` | MEM1 | the IOSU kernel's 32-bit read | `0x00000080` |
| `0x14000000` to `0x1d000000` | MEM2, the PowerPC's region below the IOS heap | MCP's own loads | `0x147f9000`, `0x16dbc600` |
| `0x50000000` to `0x90000000` | MEM2, the foreground program's 1 GiB | MCP's own loads | `0x50507d00` |

A read must lie inside one range; one that crosses a boundary is refused. A length of 0 inside a range
is read as nothing.

### Bad requests

- A request with the wrong payload length for its type, a `ReadMemory` length above 0x10000, or an unknown
  type: the agent answers `0xFF` and keeps the connection.
- Bad magic or version, or a payload length above 0x10010: the agent answers `0xFF` and closes the
  connection, since it cannot find the next frame.
- A `Crash` event reaches only the client connected when the crash screen drew it; a client that connects
  later reads `CrashReport`.

## Building and running

The agent is built into MochaPayload by `scripts/build-mochapayload.sh` and installed at every boot
(`agent/README.md`). The PC side:

    cd app
    cargo build --release                  # target/release/wiiu-debug and wiiu-debug-toolkit
    cargo test
    cargo run -p cli -- info
    cargo run -p toolkit                   # the desktop application

`Cargo.lock` pins `libc` to 0.2.186: GPUI 0.2.2 (crates.io) depends on `xattr` 0.2.3, which does not build with
`libc` 0.2.191. Do not run `cargo update` for `libc` until that is fixed upstream.

`wiiu-debug [--console ADDR] <command>` connects to `ADDR`, a host or `host:port` (port 7970), which defaults
to `$WIIU_CONSOLE` and then `192.168.1.20`. Numbers are decimal or `0x` hexadecimal. A failure prints one line
to stderr and exits with 1; a mistake in the arguments exits with 2.

| Command | Does |
|---|---|
| `info` | Prints the agent's name, protocol version and the crash count |
| `read <address> <length> [--out FILE]` | Prints a hex dump, or writes the raw bytes to `FILE`; reads over 0x10000 bytes take several requests |
| `crash [--raw] [--elf FILE] [--file FILE]` | Prints the last crash as the crash screen shows it: title, detail, where, facts, the stack trace, the registers and MCP's crash count. `--raw` prints the crash number and the syslog text instead, `--elf` adds source lines from the program's ELF, `--file` reads the syslog text from `FILE` and does not connect |
| `restart` | Restarts the console |
| `watch` | Stays connected and prints each crash with its syslog text, until the connection is lost |

The client's tests run against a mock agent in `app/protocol/tests/client.rs`; none needs a console.

## Crash report

`report::Report::parse` reads the syslog text before and around MCP's "COS encountered unrecoverable error", with
lines ending at `\r`, `\n` or where the next uptime prefix (`00;00;57;992: `) begins. It follows `agent/render.c`:

- Kind: invalid memory access (`invalid access of 0x...`), illegal instruction, abort (the `OSPanic` line; the
  message is the line above it), exception (any other crash with a thread context) and fatal error (no thread
  context; the last lines before it are kept as the log).
- Detail: `Address 0x000003a4 (null + 0x3a4)` below 0x10000, `("itn=")` for four printable bytes, `Address
  0x...` for an illegal instruction, the message for the rest.
- Frames: SRR0 first, then the stack trace without frames of address 0 and without the first stack line when it
  repeats SRR0. A frame is a system frame when its module is empty, `<unknown>` or ends in `.rpl`.
- Program: the module of SRR0, or of the first program frame; `safe` is named `safe.rpx` and `hbm` `Home Menu`.
- Facts: `safe.rpx, core 1, pid 15, uptime 00:00:47`; the crash count is MCP's `life time number of fatal errors`
  after the marker, when MCP has printed it.
- Names are demangled for the Itanium ABI and CodeWarrior as `agent/demangle.c` does, and the raw symbol is kept
  for the lookup in the ELF.

`report::symbols::Symbols` loads a program's ELF (`object` and `addr2line`). A frame of the program, which is
`safe` for a homebrew RPX, is looked up as the address of its function symbol plus the offset; the crash site
is looked up as it is, other frames at the call before their return address.

## The toolkit application

One window with a top bar and three tabs. A background thread owns the connection to the agent (it serves one
client at a time), connects again every 2 s while it is down, asks for Hello and the last crash on every
connection and passes the agent's pushed `Crash` events on. The top bar has the console address (`$WIIU_CONSOLE`,
else `192.168.1.20`; Enter connects to another), the state (connecting, connected, the console crashed,
disconnected), the agent's crash count, the program ELF path (Enter loads it) and Restart, which asks to confirm.

- Log: the console's syslog (`aroma.log`) and the program's UDP log (`game.log`) from
  `~/workspace/celeste-wiiu/build/console`, as the existing receiver writes them (paths in
  `app/toolkit/src/log_tail.rs`). Each file is followed from its end and the lines are tagged `aroma` and `game`.
  The filter matches the tag and the text. The view follows the end until the wheel scrolls up, and follows again
  when the end is reached or the notice is clicked. It keeps the last 50000 lines.
- Crash: the parsed report laid out like the crash screen, with source lines when an ELF is loaded. A pushed
  crash opens this tab. "Raw text" shows the syslog text.
- Memory: address and length (decimal or `0x`, at most 0x10000) and a hex dump. A range the agent does not read
  shows the agent's refusal.
