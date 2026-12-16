# Agent

The agent is the toolkit's code on the console's ARM processor (Starbuck). It runs as threads inside
IOS-MCP, so it keeps running when the PowerPC crashes. After a crash it draws a crash report on the TV
and the GamePad, and the whole time it serves the [agent protocol](../../docs/protocol.md) on TCP port 7970.

The MochaPayload fork installs it at every boot (`console/mochapayload/source/toolkit.cpp`, see
[TOOLKIT.md](../mochapayload/TOOLKIT.md)): it writes the agent into the toolkit's code region, starts it as
an IOSU thread at `run`, and patches MCP's panic calls once the agent reports ready.
`scripts/build-mochapayload.sh` builds the agent and embeds it in the fork
([building.md](../../docs/building.md)).

## Constraints

- **MCP's address space.** The agent is linked by `agent.ld` at `0x05120000`, the toolkit's region of
  `0x20000` bytes past MochaPayload's own MCP code (`TOOLKIT_TEXT_START` and `TOOLKIT_TEXT_LENGTH` in the
  fork). The link fails if it does not fit. Code, data and the three thread stacks all live there.
- **No libc.** The C code is built with `-ffreestanding -fno-builtin -nostdlib -nostartfiles` and links
  nothing. Everything goes through MCP's own functions and IOSU system call stubs (`mcp.h`). GCC can still
  emit calls to helpers such as `__aeabi_idiv` for some divisions; the link then fails, so divide by
  constants or use the explicit helpers (`render.c` has `divide()`). Keep loops simple enough that GCC
  does not turn them into `memcpy` or `memset` calls (`-fno-tree-loop-distribute-patterns` helps).
- **Big-endian ARM926.** The processor is an ARM926EJ-S running big-endian (`-mbig-endian -mcpu=arm926ej-s
  -marm`) with soft float. The protocol is big-endian too, so wire words are stored directly, but use
  `get_u32` and `put_u32` from `protocol.h` for unaligned bytes. The Rust part uses the custom target
  `rust/armebv5te-mcp.json`, with `+strict-align` and no atomics.
- **Memory that other processes reach.** Buffers passed to `/dev/fsa`, `/dev/socket` or `/dev/bsp` must
  come from the heap the IOSU processes share (`shared.c`), not from the agent's own data.
- **Nothing persistent.** The agent never writes files or boot state. File access opens files read-only;
  the only other FSA command mounts the SD card at `/vol/storage_iosu_homebrew` when MochaPayload has not. Memory writes are limited to the PowerPC application area. BSP access is a fixed
  allowlist of reads plus the notification LED, the DRH reset line and the fan control. `/dev/ccr_cdc`
  access is the GamePad pairing window, the reads it needs and the DRH's WLAN settings.
- **Never fault IOSU.** A read of unmapped memory panics IOSU, so every memory access is checked against
  the range tables in `server.c` before it happens.

## Files

| File | Does |
|---|---|
| `agent.ld` | Links the agent at `0x05120000` and reserves its stacks: 8 KiB for the screen thread, 8 KiB for the server thread, 4 KiB for the LED thread |
| `mcp.h` | MCP's functions and IOSU system call stubs used by the agent (threads, shared heap, device calls, cache maintenance, shutdown, kernel commands) |
| `screen.c` | The entry point and the screen thread. Watches MCP's system log ring for "COS encountered unrecoverable error", copies the text before it into `block`, silences the TV and GamePad audio outputs, draws the crash screen into the scan buffers the crashed program left on the TV (D1) and GamePad (D2) display controllers, and handles POWER and EJECT after a crash. Starts the server and LED threads |
| `block.h` | The crash text (up to 12 KiB) and parsed report shared by the screen and server threads |
| `render.c`, `render.h` | The crash screen: parses the report and draws it into a 32-bit pixel canvas. Free of console calls, so it also runs on the PC (`preview.c`) |
| `demangle.c`, `demangle.h` | Readable names for Itanium and CodeWarrior C++ symbols, for the host builds |
| `rust/` | A `no_std` Rust port of the demangler, built as a static library. The agent links it in place of `demangle.c` |
| `fonts.py` | Converts the Spleen 8x16 and 16x32 BDF fonts into the fonts blob of `render.h` |
| `server.c`, `server.h` | The TCP server thread: frames, every request, the readable and writable range tables, thread scans, CPU idle times, and storage and log archive requests |
| `protocol.h` | Frame layout, message types and status codes shared with `crates/protocol` |
| `net.c`, `net.h` | Sockets through the ioctls of `/dev/socket` |
| `fsa.c`, `fsa.h` | Read-only files and directories through `/dev/fsa`, and the SD card mount at `/vol/storage_iosu_homebrew` |
| `ccr.c`, `ccr.h` | GamePad pairing: the WPS start, stop and status requests of `/dev/ccr_cdc`, the sync PIN and the DRH's WLAN settings |
| `bsp.c`, `bsp.h` | The fixed list of BSP attributes the agent reads through `/dev/bsp`, and the DRH reset and fan writes |
| `led.c`, `led.h` | The LED thread: the crash pattern and the notification LED previews |
| `config.c`, `config.h` | `agent.cfg` from the SD card: which of the crash screen, crash LED and title switch log are off |
| `shared.c`, `shared.h` | Allocations from the shared IOSU heap |
| `bin2h.cmake` | Turns a binary file into a C array, for the fonts and for embedding the agent |
| `preview.c`, `png.py` | Host tool that renders the crash screen for saved log text (`scripts/preview-crash-screen.sh`) |
| `*-test.c` | Host tests ([building.md](../../docs/building.md#host-tests-of-the-agent)) |

## Settings

The server thread reads `/wiiu/cafe-debug/agent.cfg` from the SD card once when it starts, before it
listens ([install.md](../../docs/install.md#agent-settings)). It retries `/dev/fsa` for up to 10 s in
case it is not up yet, and mounts the card as for file requests. A missing file, key or value leaves
the feature on. The result is `config_disabled`, a set of features in `.bss`, so it starts as
everything on, as the link has no initialized data.

- `crash_screen = off`: the screen thread still copies and parses the crash text for the PC, silences the
  audio outputs and handles POWER and EJECT, but draws nothing.
- `crash_led = off`: the LED thread reports state 4 (disabled) after a crash and leaves the LED alone.
  Previews before a crash still work.
- `title_switch_log = off`: the screen thread ignores title switches, unless a display trace is armed.

## Threads

The agent runs three threads on the one ARM core. They share state through `volatile` variables with
compiler barriers and revision counters; there are no locks.

### Screen

The screen thread polls MCP's system log ring. When MCP logs "COS encountered unrecoverable error", the
thread copies the text before the marker, holds the TV's I2S5 and the GamePad's I2S3 audio outputs in
reset (otherwise both keep repeating their last few milliseconds of sound), parses the report and draws
it. The display controllers are reached through Latte's indirect GPU register access with MochaPayload's
kernel commands. It then increments `crash_number`, which the server and LED threads watch.

After a crash, one press of POWER turns the console off with `IOS_Shutdown(0)` and one press of EJECT
restarts it with `IOS_Shutdown(1)`, since Cafe OS is no longer there to do it. Every 250 ms the thread
reads SMC's `SystemEventFlag` through BSP and looks for the power (0x40) and eject (0x20) button bits, and
it also scans the log ring for MCP's "MCP: Power button pressed" and "MCP: Eject button pressed" written
since the crash. The first press decides. MCP's own event handling reads and clears the same flag on some events, which is why both sources
are checked. A press counts only after MCP logs "MCP: Finished storing current logs", so the crash's log
reaches `/vol/system/logs` first, or 15 seconds after the crash screen if that line never comes. When the
thread sees the crash it reads the flag once and discards it, so a press from before the crash does not
count. The flag is not read before a crash, so MCP keeps its events while Cafe OS runs.

### Server

The server thread serves one client at a time on port 7970 and keeps answering after a crash. It
announces each new crash to the connected client. Requests that wait on the file system block only this
thread. See [protocol.md](../../docs/protocol.md).

On each title switch (a `KiPrepareTitleAsync` line in the system log), the screen thread draws the
system log's newest lines over root's splash, on each of the TV and the GamePad that shows it, until the
new title takes the screen. It draws only into a linear buffer that lies wholly inside root's splash
buffers (`0x17500000..0x17a64000`), checks the display controllers every 20 ms for up to 15 s, redraws
at most every 100 ms when there is new text, and stops at a crash so the crash screen follows. The chime
still plays: it is root's transition audio. When a trace is armed, that switch is traced instead.

When armed by `DisplayTrace`, the screen thread records the display controllers' registers through the
next title switch (see [protocol.md](../../docs/protocol.md#display-trace)). It reads them through the
same indirect GPU register access as the crash screen, from the same thread.

`CpuTimes` reads the idle contexts that Cafe OS keeps in coreinit's data for each PowerPC core, three in
a row tagged `iDlEcNtX`. The agent looks at the address they have in the coreinit it was developed
against, and otherwise searches the first 1 MiB of the application area for the tag. It reads them
through the application-area range and writes nothing.

### LED

The LED thread leaves the notification LED alone until `crash_number` changes from zero. It then
alternates blue and red every 500 ms through BSP's `SMC/NotificationLED`, reading back each write before
it counts the transition. A BSP error or a readback mismatch (`-1001`) makes one attempt to restore the
saved original byte and stops further writes. `LedStatus` reports the state.

Before a crash the same thread runs notification LED previews (`PulseLed`): any byte from `0x00` to
`0x3f`, for 100 to 5000 ms or held until `RestoreLed`. It saves the original byte, verifies each write and
restores the original afterwards. A crash cancels a preview.

## Fonts

The crash screen uses Spleen, Copyright (c) 2018-2026 Frederic Cambus, under the BSD 2-clause license.
`scripts/build-mochapayload.sh` fetches it at a pinned revision.
