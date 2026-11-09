# The toolkit application

The desktop side of the toolkit (`vision.md`), and the protocol between it and the agent in IOSU.
`tools.md` lists what it could grow into; this file describes what exists.

## Parts

| Part | Where | Does |
|---|---|---|
| Agent | `agent/`, IOS-MCP | The crash screen, and a TCP server that keeps answering after a PowerPC crash |
| `protocol` | `app/protocol` | Frames, messages and a blocking client, shared by everything on the PC |
| `wiiu-debug` | `app/cli` | Command line: `info`, `read`, `crash`, `restart`, `watch` |
| `toolkit` | `app/toolkit` | The GPUI desktop application |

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
    cargo build --release                  # target/release/wiiu-debug
    cargo test
    cargo run -p cli -- info

`wiiu-debug [--console ADDR] <command>` connects to `ADDR`, a host or `host:port` (port 7970), which defaults
to `$WIIU_CONSOLE` and then `192.168.1.20`. Numbers are decimal or `0x` hexadecimal. A failure prints one line
to stderr and exits with 1; a mistake in the arguments exits with 2.

| Command | Does |
|---|---|
| `info` | Prints the agent's name, protocol version and the crash count |
| `read <address> <length> [--out FILE]` | Prints a hex dump, or writes the raw bytes to `FILE`; reads over 0x10000 bytes take several requests |
| `crash` | Prints the last crash number and its syslog text |
| `restart` | Restarts the console |
| `watch` | Stays connected and prints each crash with its report, until the connection is lost |

The client's tests run against a mock agent in `app/protocol/tests/client.rs`; none needs a console.
