# The toolkit application

The desktop side of the toolkit (`vision.md`), and the protocol between it and the agent in IOSU.
`tools.md` lists what it could grow into; this file describes what exists.

## Parts

| Part | Where | Does |
|---|---|---|
| Agent | `agent/`, IOS-MCP | The crash screen, and a TCP server that keeps answering after a PowerPC crash |
| `protocol` | `app/protocol` | Frames, messages and a blocking client, shared by everything on the PC |
| `report` | `app/report` | The crash text parsed into a `Report` (same rules and wording as the crash screen), the demangler, and source lines from a program's ELF (`report::symbols`) |
| `logs` | `app/logs` | The console's log lines parsed and grouped, filters, and the receiver that writes the two log files (`Logs`) |
| `history` | `app/history` | The recorder that writes what the receiver gets into sessions, and the store that reads them back (`History`) |
| `runner` | `app/runner` | Shared upload, log capture, marker/settle handling and host cancellation |
| `wiiu-debug` | `app/cli` | Command line: `info`, `regions`, `led`, `read`, `crash`, `restart`, `archive`, `watch`, `run` |
| `toolkit` | `app/toolkit` | The GPUI desktop application, binary `wiiu-debug-toolkit` |

Everything on the PC builds with `cargo` inside `nix develop ~/flake#wiiu`.

## Desktop workspace

The native GPUI app has seven views in its left sidebar. Ctrl+1 through Ctrl+7 switch views.

| View | Controls and data |
|---|---|
| Console | Connection state, agent version, crash count, crash LED diagnostics, permitted IOSU memory ranges, capture activity and program ELF selection |
| Live log | Search, severity and origin filters, copy filtered lines, clear the visible buffer, follow the latest entry and inspect grouped crashes |
| Crash report | Stack, registers and source locations from the selected ELF; import a raw crash log, copy or save the readable report or raw crash text |
| Memory | Range presets, saved addresses, bounded page reads, hex/text search, typed byte inspection, snapshot comparisons, copy hex and export binary |
| History | Recorded sessions and crashes, plus the console's fatal log archive |
| Run results | Browse saved bundles, filter outcomes including cancellation, inspect logs and uploader output, and open saved crashes |
| Run and wait | Choose a WUHB/RPX, marker and deadline, upload through WIILOAD, monitor capture, cancel host work and open the saved result |

The top bar connects or disconnects the selected `host` or `host:port`. Disconnect stops automatic
reconnection and releases the log receiver's ports, allowing the CLI runner to use them. An unexpected
connection loss keeps automatic reconnection enabled. Restart retains a separate confirmation control.
The app requests memory permissions on connection and polls crash LED diagnostics every two seconds.
Older agents can reject these optional diagnostics without losing their connection.

Preferences are stored in `$XDG_CONFIG_HOME/wiiu-debug/toolkit.json`, defaulting to
`~/.config/wiiu-debug/toolkit.json`. They retain the console, ELF, active view, run directory and whether
to reconnect on startup. Launch fields and saved memory addresses are retained too. `WIIU_CONSOLE` overrides the saved console. ELF and run paths can be typed or
selected with native file dialogs. Text fields support selection, clipboard shortcuts and Unicode edits.

Desktop capture uses `logs::capture` and stores per-console files under the toolkit's data directory.
A busy log port is reported in Console. It does not silently follow another receiver's files.
Commands are available while the system log TCP connection is active. They are queued without
blocking the UI, reject embedded line breaks and are limited to 253 bytes.

Run results load from a selected bundle or up to 500 immediate child folders of a selected directory.
Result JSON is limited to 1 MiB and displayed artifacts to 512 KiB, with a truncation notice. Only recognized artifact
names inside the bundle are read. Scanning and artifact reads run off the UI thread. The run browser
reads saved results from both the desktop launcher and CLI runner.

### Desktop runs

Run and wait uses the same `runner::execute` engine as the CLI. Select a program and enter a literal
program-log marker, timeout and settle interval. The selected Program ELF is used for saved crash
symbolization. Each run creates a new child directory under the chosen results folder.

Before execution, the desktop stops its log receiver and waits for the agent connection to acknowledge
that it has paused. Connection, restart and inspection requests stay unavailable while the run owns
the console connection. The capture status shows progress, the latest matched line and the result.
Open results displays the bundle in Run results. The desktop stays disconnected after completion;
Connect resumes ordinary inspection.

Cancel stops the host capture and uploader process group and saves a `cancelled` result. It does not
stop or restart the program already running on the console. Closing the desktop also requests host
cancellation and waits for runner cleanup. DNS waiting is cancellable, although the operating system's
resolver thread can finish later. The engine refuses to upload when the agent reports an existing crash.

### Memory values and saved addresses

Click a byte to interpret the available bytes starting there as unsigned/signed 8-, 16- and 32-bit
integers, or 32- and 64-bit floating-point values. Big endian is the default; Little endian changes
interpretation without reading more memory. Values that need bytes beyond the current dump are omitted.
Hex search accepts byte pairs. Text search matches literal UTF-8 bytes.

Save address retains a label, IOSU address and size, up to 32 entries. Selecting one fills the fields;
Read performs the request. Saved addresses remain subject to the connected agent's permission table.
They do not establish that a mapping is accessible or that captured values are coherent across cores.

### Opening crash files

Open crash log accepts a regular UTF-8 raw Wii U crash log up to 1 MiB, such as a saved `crash.txt`.
The log must contain the unrecoverable-error marker. It opens as a recorded report with its filename,
using the selected ELF for source locations. Back to live restores the live report. Readable report
exports are intended for reading and are not raw import files.

## Connection

The agent listens on TCP port 7970 of the console and serves one client at a time. The syslog keeps
its own route: the PC sends `WIIU_TCP_SYSLOG_BEACON_V1` to UDP 4445 and the console connects to TCP
7965 (`~/workspace/celeste-wiiu/docs/console.md`); the app's receiver does this (`Logs`).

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
| `0x05` ListSystemLogs | none | `0x85` | u32 status (0 listed, else the file system's status), u32 count, then per file: u32 size, the 8-byte created and the 8-byte modified words of the directory entry's stat (offsets `0x28` and `0x30`) as read, u8 name length, the name. At most 256 files |
| `0x06` ReadSystemLog | u32 offset, u32 length (at most 0x10000), u8 name length, the name | `0x86` | u32 status (0 read, 1 refused name, else the file system's status), then the bytes read, fewer than asked at the end of the file |
| `0x07` MemoryRegions | none | `0x87` | u32 count, then per range: u32 start, u32 end exclusive, u32 read method (0 kernel read32, 1 MCP loads) |
| `0x08` LEDStatus | none | `0x88` | u32 state (0 waiting, 1 starting, 2 alternating, 3 failed), i32 last error, u32 verified transitions, u32 last verified LED byte (0..255) |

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

`MemoryRegions` returns the agent's read-permission table without reading the ranges. It uses the same
table as `ReadMemory`; it does not probe mappings or guarantee that every address remains accessible.
The client rejects truncated replies, incorrect counts, empty or reversed ranges, and unknown methods.
Older agents answer this additive request with error 1 (unknown type); other commands still work.

Addresses belong to IOSU's address space. To inspect an application's buffer, obtain its physical
address with `OSEffectiveToPhysical` on the PowerPC and flush its data with `DCFlushRange` before
reading through IOSU. Do not pass the application's Cafe OS effective address directly. See the
measured address-space and cache behavior in [research.md](research.md), and the
[memory-layout reference](architecture/memory-layout.md). Live reads are not an atomic snapshot.

### System logs

IOS-MCP stores the logs of every fatal error in `/vol/system/logs` (`research.md`): `<n>.log` and `<n>.dsc` with
`n` the lifetime count of fatal errors modulo 100, and `meta.bin`, the count as a big-endian u32. The two
requests read that directory through `/dev/fsa` and cannot change it: the agent opens each file with mode `"r"`
and sends only the FSA commands for opening, reading and closing directories and files, `StatFile` and
`SetPosFile`. Both open `/dev/fsa` for the request and close it, and every handle, afterwards.

- `ListSystemLogs` lists the regular files whose names `ReadSystemLog` accepts.
- `ReadSystemLog` accepts `meta.bin` and `<digits>.log` or `<digits>.dsc` with 1 to 3 digits, and nothing else:
  no slashes, no other dots. The agent builds the path `/vol/system/logs/<name>` itself. Any other name is
  answered with status 1; a name too long for these is refused as well.
- The time words are left as the file system gave them; their unit and epoch are not known.
- A request waits for the file system, which blocks the agent's server thread and nothing else: the crash screen
  runs in its own thread.

### Bad requests

- A request with the wrong payload length for its type, a `ReadMemory` or `ReadSystemLog` length above 0x10000,
  or an unknown type: the agent answers `0xFF` and keeps the connection.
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
| `regions` | Prints the agent's permitted IOSU address ranges, exclusive ends and read methods; requires an agent with `MemoryRegions` support |
| `led` | Prints the crash LED worker's state, last error, verified transition count and last verified byte; requires an updated agent |
| `read <address> <length> [--out FILE]` | Prints a hex dump, or writes the raw bytes to `FILE`; reads over 0x10000 bytes take several requests |
| `crash [--raw] [--elf FILE] [--file FILE]` | Prints the last crash as the crash screen shows it: title, detail, where, facts, the stack trace, the registers and MCP's crash count. `--raw` prints the crash number and the syslog text instead, `--elf` adds source lines from the program's ELF, `--file` reads the syslog text from `FILE` and does not connect |
| `restart` | Restarts the console |
| `archive list` | Prints the files of the console's fatal log archive: name, size, and the created and modified time words in hexadecimal |
| `archive fetch <dir>` | Copies every listed file into `<dir>` (created when missing), reading each in requests of 0x10000 bytes, and prints the lifetime count of fatal errors from `meta.bin` |
| `watch` | Stays connected and prints each crash with its syslog text, until the connection is lost |
| `run PROGRAM --until TEXT --out DIR [options]` | Uploads a `.wuhb` or `.rpx`, records logs, and waits for a literal program-log marker followed by a crash-free settle window |

The client's tests run against a mock agent in `app/protocol/tests/client.rs`; none needs a console.

### Run and wait

Inside `nix develop ~/flake#wiiu`, from the repository root:

```sh
app/target/debug/wiiu-debug run build/runner-target/runner-target.wuhb \
    --until 'runner-target: done' --timeout 25 --settle 3 --out build/runs/example
```

`--until` and a new `--out` directory are required. The timeout defaults to 60 seconds and the
settle window to 2 seconds. Fractional seconds are accepted. The timeout covers address resolution,
agent preflight, upload and observation; cleanup can add a short delay. The uploader process group
is killed and the direct child reaped when an incomplete run ends. A timeout does not stop or
restart the console program. An interrupted upload can require console recovery; the runner does
not issue a reboot automatically.

The runner binds program UDP 4405 and syslog TCP 7965 before uploading and accepts only the selected
console's IP. Existing log receivers and agent clients must be closed first; it refuses capture
port conflicts instead of following another receiver's history. `--wiiload PATH` selects another
uploader executable. `--syslog-port`, `--program-port` and `--beacon-port` override the usual
7965/4405/4445 ports, mainly for host tests. No shell command is constructed from these arguments.

A match is a literal substring in parsed program-log text received after the upload starts.
Markers received while upload is in progress are retained, but success requires the uploader to
exit successfully and the settle window to finish after both upload completion and the marker.
System logs are recorded but cannot satisfy the marker. UDP logs do not identify the originating
title, so choose a marker specific to the intended program. Success records that marker/window
condition; it does not certify process exit or rule out a later crash.

The agent's crash events and a final crash-count check override a pending match. A detected crash
saves `crash.txt` and `crash-report.txt`; `--elf FILE` adds source locations to the readable report.
These are the report bytes available when the crash is detected; later MCP additions may not yet
be present. Screenshots and saved thread contexts are not collected by this command.

Runtime outcomes produce `result.json` (schema version 1). `aroma.log` and `game.log` are created
when capture starts; uploader stdout/stderr logs are created when that phase starts. Early preflight
failures can therefore have no log files. The JSON records the condition,
timing, upload completion, matched line, crash number, errors and available artifacts. Existing
output directories are refused. A crash-artifact write error is retained in the result if the
result file can still be written.

| Exit | Result |
|---|---|
| 0 | Marker received, upload successful, settle window completed without a reported crash |
| 1 | Crash, upload failure, lost connection or another operational failure |
| 2 | Invalid command-line arguments |
| 124 | Overall deadline reached |

The finite log-capture API is `logs::capture(Config, Sink)`. It reports write failures and releases
its sockets/thread on stop or drop. Bounded socket draining keeps shutdown and heartbeats running
under a log flood. `Client::set_deadline` recomputes the remaining time for each frame read/write,
including partial responses, rather than restarting a timeout for each fragment.

`samples/runner-target` is a small clean-exit target for this command:

```sh
powerpc-eabi-cmake -S samples/runner-target -B build/runner-target -G Ninja
cmake --build build/runner-target
```

### Crash LED

After the crash screen reports a PowerPC crash, a separate IOSU thread alternates the power LED
between blue and red every 500 ms through BSP's `SMC/NotificationLED` attribute. It reads back each
write before counting the transition. The screen and TCP server run independently of that thread.

The worker leaves the LED alone before a crash. Its `waiting` status has zero transitions and a
placeholder byte of zero, not a hardware measurement. A BSP error or readback mismatch (`-1001`)
stops the pattern after one attempt to restore the saved original byte. It makes no retry loop.
The byte and transition count are diagnostics from the worker, not an atomic register snapshot.
A console restart starts a new waiting worker.

`samples/toolkit-maintenance` builds two WIILOAD bundles. `toolkit-maintenance.wuhb` runs a
six-second LED test and restores/verifies the original byte. `toolkit-install.wuhb` installs the
embedded module at SD `/wiiu/environments/aroma/modules/setup/00_mocha.rpx`. The installer verifies
a `.before-led-<CRC32>.bak` backup before replacement, verifies the new bytes, and attempts rollback
on an ordinary write/readback failure. An interrupted write still requires restoring that SD backup.
The two bundles avoid relying on application arguments, which were not delivered as expected in
the tested WIILOAD/Aroma path. Neither bundle reboots the console.

Build inside the shared development shell, after building the toolkit module:

```sh
powerpc-eabi-cmake -S samples/toolkit-maintenance -B build/toolkit-maintenance -G Ninja \
    -DLIBMOCHA_DIR="$PWD/build/deps/libmocha" \
    -DMODULE_FILE="$PWD/build/mochapayload/00_mocha.rpx"
cmake --build build/toolkit-maintenance
```

### Memory sample and hardware check

`samples/memory-target` publishes a 65,600-byte buffer with a known pattern for 120 seconds, then
requests the menu if it is still running. If ProcUI already requested exit, it shuts down without
another launch request. It logs both Cafe OS effective and physical addresses over UDP 4405. It flushes
the buffer and sets `SetPanicBehavior(1)` before announcing it. It requires Mocha and the toolkit's
installed agent. It does not install or replace the agent.

From the repository root, inside `nix develop ~/flake#wiiu`:

```sh
powerpc-eabi-cmake -S samples/memory-target -B build/memory-target -G Ninja \
    -DLIBMOCHA_DIR="$PWD/build/deps/libmocha"
cmake --build build/memory-target
cargo build --manifest-path app/Cargo.toml -p cli --offline
python3 scripts/test-memory-target.py --console 192.168.1.20
```

The libmocha checkout above is the pinned dependency acquired by `scripts/build-mochapayload.sh`.
The test binds UDP 4405 before sending the sample through WIILOAD. Close other UDP log receivers first.
It verifies aligned and unaligned bytes, a read larger than the protocol's 64 KiB limit, the end of
the buffer, and refusal of an excluded address. It monitors the agent's crash count until 135 seconds
after the ready announcement, covering the sample's exit and a 15-second grace period. A changed
count fails the test and prints the crash report. It works with the older agent as well.
`--cli` and `--sample` select other built artifacts.

The agent's host check exercises the actual range lookup and emitted region frame without making
IOSU calls:

```sh
mkdir -p build/toolkit-checks
gcc -std=gnu11 -O2 -Wall -Wextra -Wno-int-to-pointer-cast \
    -ffunction-sections -fdata-sections -Wl,--gc-sections \
    agent/server-test.c -o build/toolkit-checks/server-test
build/toolkit-checks/server-test
```

## Crash report

`report::Report::parse` reads the syslog text before and around MCP's "COS encountered unrecoverable error", with
lines ending at `\r`, `\n` or where the next uptime prefix (`00;00;57;992: `) begins. It follows `agent/render.c`:

- Kind: invalid memory access (`invalid access of 0x...`), illegal instruction, abort (the `OSPanic` line; the
  message is the line above it), exception (any other crash with a thread context) and fatal error (no thread
  context; the last lines before it are kept as the log). Cause lookup scans up to 16 nonempty lines before
  the context so kernel diagnostic banners do not hide the cause. It stops at an earlier context or crash marker.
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

One window with a top bar and four tabs. A background thread owns the connection to the agent (it serves one
client at a time), connects again every 2 s while it is down, asks for Hello and the last crash on every
connection and passes the agent's pushed `Crash` events on. The top bar has the console address (`$WIIU_CONSOLE`,
else `192.168.1.20`; Enter connects to another), the state (connecting, connected, the console crashed,
disconnected), the agent's crash count, the program ELF path (Enter loads it) and Restart, which asks to confirm.

- Log: the console's syslog and the program's log, from the app's own receiver or from the files another receiver
  writes (`Logs`), as entries in a virtualized list (`Log view`).
- Crash: the parsed report laid out like the crash screen, with source lines when an ELF is loaded. A pushed
  crash opens this tab. "Raw text" shows the syslog text. A crash opened from History replaces the live one under a
  line that says "Recorded crash from" and its time, with "Back to live". A different live crash ends that view.
- History: the recorded sessions and crashes (`History tab`).
- Memory: "Address" and "Size" (decimal or `0x`, at most 0x10000) and a hex dump. A range the agent does not read
  shows the agent's refusal.

## Logs

`app/logs` has no dependency except `libc` (the local time of day, `mkfifo` and `TCP_USER_TIMEOUT`).

### Lines

`logs::Parser` turns syslog text and program log text into `Line`s: receive time, wall time, console uptime,
origin, subsystem, level, the text without ANSI codes, the colour spans of the ANSI codes, and where the message
starts in the text (after the subsystem tag, the Aroma module's brackets and the level marker). Measured over
60 000 lines of `aroma.log`:

- A line of the PowerPC starts with its uptime written `00;00;57;992: `, one of the IOSU with `00:00:58:350: `.
  Several lines can arrive glued without a newline, each starting with such a prefix; a line is cut where another
  prefix begins. A line without a prefix belongs to the origin of the line before it. Empty lines and prefixes
  without text are dropped.
- Origin: PowerPC (`PPC`), IOSU, an Aroma module, the program (UDP log) or the toolkit (the receiver's notes,
  `==== text ====` in the files). An Aroma module's lines look like
  `[(M)name][file] function@L0012: ## INFO## text`, often inside `\x1b[33m` ... `\x1b[0m`; the name is the
  origin, the file the subsystem, `function@L0012` is kept apart (shown on hover), and the text is what follows
  the marker. The program's UDP log carries such lines too and they are read the same way. Aroma's own lines
  before its modules, `[file] function@L0012: text`, are named `aroma`.
- Subsystem: the word a line starts with before a colon (`MCP:`, `FSA:`, `UHS0 Trace:`, `DIAG:text`, `ProcUI:`) or
  before `()` (`VPADInit()`). It starts with a capital letter and is at most 20 characters of letters, digits and
  `_`. `UHS0 Trace:` and `UHS0 Error:` are the subsystem `UHS0`; `Error:`, `INFO:` and `WARNING:` are levels, not
  subsystems.
- Level: error for `##ERROR##`, `Error:`, a `CoreN:` crash cause line, `unrecoverable error`; warning for
  `##WARN ##`, a `WARNING` anywhere in the message, `Warning:`; otherwise a red ANSI colour is an error and a
  yellow one a warning.

### Wall time

Each processor has its own clock. The wall time of a line is its uptime plus an offset, the lowest
(receive time minus uptime) seen since the clock started, since lines are only received late. A clock starts over
when its uptime is more than 5 s lower than the one before, which is a restart of the console or of the PowerPC.
Receive times have a resolution of a second, so a wall time is exact to about that.

### Entries

`logs::Log` keeps the last 100 000 lines as entries:

- Consecutive lines of the same kind are one entry with a count. Kind: the origin, the subsystem and the message
  with every number written as `#`; a number is a word that has a digit and only hexadecimal digits, with or
  without `0x`.
- A crash report is one entry. It starts at a `CoreN:` cause line, or at `COS encountered unrecoverable error` when
  none came before, and ends after MCP's `life time number of fatal errors` line, 12 lines after the fatal error
  line, at the toolkit's next note or `Starting System Log`, or at 400 lines. `report::Report` reads its text for
  the title.
- `logs::Filter` selects entries: origins switched off, a level (all, warnings and errors, errors), one subsystem,
  and a search that ignores case and looks in the origin tag, the subsystem and the message of every line of an
  entry.

### Legacy receiver

This section describes `logs::start`, retained for existing callers. The desktop uses the finite
capture API described above.

`logs::start` replaces `console_logs.py` and writes the same files in the same format, so other tools keep
working: `aroma.log` and `game.log` in `~/workspace/celeste-wiiu/build/console` (all paths, ports and the
command FIFO in `app/logs/src/paths.rs`), one line each as `HH:MM:SS <line>` and notes as
`HH:MM:SS ==== text ====`. The error text in a note is the operating system's, so it reads `Connection timed out
(os error 110)` where Python wrote `[Errno 110] Connection timed out`.

- While no console is connected a beacon goes to UDP 4445 of the console every 0.5 s. The console connects to TCP
  7965; only its address is accepted, with `TCP_USER_TIMEOUT` of 30 s, and it is sent a NUL byte every second.
  Text is cut at `\r` and `\n`, NULs are removed.
- The program's log arrives on UDP 4405 and is cut at `\n`.
- The command FIFO (`commands.fifo`) is created when it is missing. Each line written to it, and each command typed
  through this legacy receiver, goes to the console as the first 253 bytes and `\r\n`; a note says whether it was sent or dropped
  because no console was connected. The files keep `console_logs.py`'s wording (`connected from ADDRESS`,
  `command sent: LINE`); the view shows each note as a short phrase ("Connected from ADDRESS", "Command LINE sent").
- When the syslog port or the program port is taken, which is the case while `console_logs.py` runs, nothing is
  bound, the FIFO and the files are left alone, and the app follows the two files instead.
- Both modes first send the last 20 000 lines of each file, merged by time of day (a time much earlier than the one
  before it is the next day).
- `Config::raw` is called for every line the receiver writes to the files and for every note, before parsing. The app
  records from it, so nothing is recorded while another receiver's files are followed.

## History

`app/history` depends on `logs`, `report`, `libc`, `serde` 1.0.229 and `serde_json` 1.0.154.

### Recording

`history::Recorder` writes sessions under `$XDG_DATA_HOME/wiiu-debug/sessions/` (else
`~/.local/share/wiiu-debug/sessions/`), one directory for each boot of the console, named by its start
(`2026-11-08_21-18-01`, with `-2`, `-3` when two start in one second):

| File | Holds |
|---|---|
| `syslog.log`, `program.log` | One row for each line received: an ISO 8601 local time to the millisecond (`2026-11-08T21:18:01.234+01:00`), a space, and the line as received, so `logs::Parser` reads it again. The receiver's notes are rows too, written `==== connected from 192.168.1.20 ====` |
| `crashes/<n>.txt` | The raw text of crash `n` of the session, from 1. The agent's `CrashReport` text when the app has it, else the crash block of the log |
| `crashes/<n>.json` | `n`, `time`, `title`, `detail`, `program`, `lifetime_number` (MCP's count, or null) and `agent_number` when the agent's text was recorded |
| `session.json` | `start`, `end`, `console`, `last_uptime_ms` (the last IOSU uptime), `programs` (`name`, `time`, from MCP's `Preparing <name>.rpx` lines) and `crashes` (the records of `crashes/<n>.json`) |

Files are written as lines arrive. `session.json` is written when a program or crash is added and otherwise every
5 s, and when the app quits.

- A session starts at the first line, and again when the IOSU uptime goes more than 5 s back. After each new
  connection (a "connected from" note) and at the start, lines wait for the first IOSU uptime, at most 200 lines or
  10 s. The lines then continue the last session only when the uptime grew by the time since its last line, within
  90 s, which also lets a new run of the app continue the boot it finds. Otherwise they start a session. The PowerPC
  restarting alone starts none.
- Crash blocks come from the `logs::Log` the recorder keeps for each session, the same grouping the Log tab uses. A
  block that starts at MCP's fatal error line (an abort has no line naming its cause) is written with the up to 300
  lines before it, which hold the registers and stack trace. A block that takes more lines, such as MCP's count, is
  written again.
- The agent's report is matched to a crash of the session found in the log by MCP's count, else by title, program
  and a time within 2 min, and replaces its text. The same agent number is recorded once. A report that arrives before
  the session is known waits for it.
- A directory that cannot be written stops the recording with one line on stderr.

`history::Store` lists the sessions (newest first), every crash, a crash's text and a session's lines as `logs::Line`s.

### History tab

- Sessions: a list with the start, duration, programs and crash count of each, and for the one picked (the newest at
  first) its duration, console, programs and crashes. A crash opens in the Crash tab, "Open log" shows the session
  in the Log tab as read only under "Recorded session" with "Back to live". Lines that arrive meanwhile are added
  when it closes.
- Crashes: every recorded crash with time, program and title, "Crash #n" when known, and a chip for each program to
  show only its crashes. The crash count of a session sits at the right edge of its row. Titles are the report's
  (`Fatal error`), set in the interface font so that a capital F does not read as a small one in the data font.
- Console archive: the crashes of the console's own fatal log archive, in the rows of the Crashes list and with the
  same program chips. "Fetch archive" (then "Fetch again") is there only while the agent is connected, and the view
  says "Fetching 42 of 201", then "Fetched 201 files, 3 changed", or why it failed. A quiet line says that the
  console keeps only its last 100 crashes. Before a fetch the view says "The console archive has not been
  fetched". A row opens in the Crash tab as a recorded crash, "Recorded crash from <date>, console archive".
- The lists are read again every 3 s and when the tab opens.

### Console archive

The archive is the agent's `ListSystemLogs` and `ReadSystemLog` (`System logs`, `research.md`). The connection thread
fetches it when the Console archive view asks: it lists the files, reads those named `meta.bin`, `<n>.log` or
`<n>.dsc` (`history::is_archive_name`) and writes each into `<data>/wiiu-debug/archive/<console address>/`, where
`<data>` is `$XDG_DATA_HOME` or `~/.local/share` and unusual characters of the address are `_`. A file is written
only when its bytes differ from the copy there, so a fetch reports how many changed. A refusal of the agent or a
file that cannot be written ends the fetch with a message and keeps the connection. The raw files stay as the
console has them.

`history::Store::archive_crashes` reads the copy:

- The lifetime number comes from `meta.bin` (the count, big-endian) and the file number: `<meta % 100>.log` is the
  newest, `meta` itself, and each file before it in the ring is one lower, wrapping at 100. A file number the ring
  has not reached when the count is below 100, and a log that is empty or only NULs, are left out.
- The boot is the first line of the log, the real-time clock's `YYYY-MM-DD HH:MM:SS`, read as local time of the PC.
  The crash time is the boot plus the uptime `report::Report` finds in the log (the fatal error line's), else
  the boot.
- Title, detail and program come from `report::Report::parse` of the log text without its NUL padding. The list is
  newest first by lifetime number.

## Log view

- A row has the time, the origin tag, the subsystem (as wide as its text, left out when there is none) and the
  message, in the tints of `design.md`; warnings are
  `value` and errors `nose`. The message shows the colours of the console's ANSI codes and ends in `…` where
  it does not fit, with the full text on hover. "Time" and "Uptime" switch the time column between the wall
  time and the console's uptime.
- A count badge (`×583`) opens the repeats of an entry. A crash report is one row with its title, detail and
  facts from `report`, "Open Crash tab", and its line count, which opens its lines.
- Filters: a chip for each origin seen, three level chips, a click on a subsystem in a row to show only it, and a
  search with the matches highlighted. "N of M lines" counts lines.
- The list follows the end until the wheel scrolls up; "Jump to latest" follows again. "Jump to last crash" scrolls
  to the last crash report, clearing the filters when they hide it.
- The command field sends a line to the console's shell through the app's receiver, and is hidden while another
  receiver holds the ports. The reply arrives in the syslog. A quiet word at the right of the filters says
  "Receiving", "Waiting" or "Following files".

## Design

`design.md` is the standard; the code is in `app/toolkit/src`:

- `theme.rs`: the named colours, the background gradient, sizes and the fonts. The fonts are bundled in
  `app/toolkit/assets/fonts/` with their licences: Spleen 2.2.0, `spleen-8x16.otf` and `spleen-6x12.otf`
  (BSD 2-clause) for data, and Nunito Regular and Bold (SIL OFL 1.1), taken from the variable font in
  googlefonts/nunito at weights 400 and 700, for interface text. When the fonts cannot be loaded the system's
  fonts are used and stderr says so.
- `widgets.rs`: buttons, chips, panels, the tooltip, labelled fields, the line above a view that shows recorded
  data, and the empty state. The empty state is one sentence over the middle of the whole tab, so it sits in the same
  place on every tab, and the controls under it keep working. A view that has one is `relative` and fills the tab.
- `scrollbar.rs`: GPUI has no scrollbar, so this reads a scroll handle (a `uniform_list`'s or a scrolling div's).
  Every scrollable area has one over its right edge while its content is taller than it: a thumb in `muted` at low
  opacity, wider on hover, that can be dragged, and a click in the track moves it there. Dragging the Log tab's
  thumb stops following the end.
- The sidebar shows connection state. Console shows agent diagnostics and both boot and lifetime crash counts when available.
