# Agent

The agent is the toolkit's code on the console's ARM processor (Starbuck). It runs as threads inside
IOS-MCP, so it keeps running when the PowerPC crashes. After a crash it draws a crash report on the TV
and the GamePad, and the whole time it serves the [agent protocol](../../docs/protocol.md) on TCP port 7970.

The MochaPayload fork installs it at every boot (`console/mochapayload/source/toolkit.cpp`, see
[TOOLKIT.md](../mochapayload/TOOLKIT.md)): it writes the agent into the toolkit's code region, starts it as
an IOSU thread at `run` and waits for the thread to start. The agent checks and patches MCP's panic
calls only after reading its settings, so the boot module never waits for the SD card.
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
- **File changes stay on the SD card.** The desktop app saves `agent.cfg` with the same SD requests as
  Files. The agent mounts the card at `/vol/storage_iosu_homebrew` when MochaPayload has not.
- **Other writes.** `WriteMemory` is limited to the PowerPC application area and root's splash buffers.
  BSP access is a fixed allowlist of reads plus the notification LED, the DRH reset line and the fan control.
- **Never fault IOSU.** A read of unmapped memory panics IOSU, so every memory access is checked against
  the range tables in `server.c` before it happens.

## Files

| File | Does |
|---|---|
| `agent.ld` | Links the agent at `0x05120000` and reserves its stacks: 8 KiB for the screen thread, 8 KiB for the server thread, 4 KiB for the LED thread |
| `mcp.h` | MCP's functions and IOSU system call stubs used by the agent (threads, shared heap, device calls, cache maintenance, shutdown, kernel commands) |
| `screen.c` | The entry point and the screen thread. Watches MCP's system log ring for "COS encountered unrecoverable error", copies the text before it into `block`, silences the TV and GamePad audio outputs, draws the crash screen into the scan buffers the crashed program left on the TV (D1) and GamePad (D2) display controllers, and handles POWER and EJECT after a crash. Starts the server and LED threads |
| `fault.c`, `fault.h` | `iosu_fault_screen`: clears the kernel's panic mask, makes `IOS_Panic` respect it, finds the threads that a fault or panic stopped in the kernel's thread table and reads their registers |
| `block.h` | The crash text (up to 12 KiB) and parsed report shared by the screen and server threads |
| `render.c`, `render.h` | The crash screen: parses the report and draws it into a 32-bit pixel canvas. Free of console calls, so it also runs on the PC (`preview.c`) |
| `truetype.c`, `truetype.h` | Draws letters from the console's own font, `CafeStd.ttf`, which Cafe OS keeps in the memory it shares with every program (physical `0x18000000`). The agent holds no copy, and uses Spleen when the font is not there |
| `demangle.c`, `demangle.h` | Readable names for Itanium and CodeWarrior C++ symbols, for the host builds |
| `rust/` | A `no_std` Rust port of the demangler, built as a static library. The agent links it in place of `demangle.c` |
| `font.py` | Converts the Spleen 8x16 BDF font into the `Font` of `render.h` |
| `server.c`, `server.h` | The TCP server thread: frames, every request, the readable and writable range tables, thread scans, CPU idle times, and storage and log archive requests |
| `protocol.h` | Frame layout, message types and status codes shared with `crates/protocol` |
| `net.c`, `net.h` | Sockets through the ioctls of `/dev/socket` |
| `fsa.c`, `fsa.h` | Files and directories through `/dev/fsa`, and the SD card mount at `/vol/storage_iosu_homebrew` |
| `bsp.c`, `bsp.h` | The fixed list of BSP attributes the agent reads through `/dev/bsp`, and the DRH reset and fan writes |
| `led.c`, `led.h` | The LED thread: the crash pattern and the notification LED previews |
| `config.c`, `config.h` | `agent.cfg` from the SD card: which of the crash handler, crash screen, crash LED and title switch log are off, and whether the IOSU fault screen is on |
| `shared.c`, `shared.h` | Allocations from the shared IOSU heap |
| `bin2h.cmake` | Turns a binary file into a C array, for the font and for embedding the agent |
| `preview.c`, `png.py` | Host tool that renders the crash screen for saved log text (`scripts/preview-crash-screen.sh`) |
| `*-test.c` | Host tests ([building.md](../../docs/building.md#host-tests-of-the-agent)) |

## Settings

The screen thread reads `/wiiu/cafe-debug/agent.cfg` from the SD card once, before it starts the server
and LED threads ([install.md](../../docs/install.md#agent-settings)). It retries `/dev/fsa` for up to 10 s in
case it is not up yet, and mounts the card as for file requests. A missing file, key or value leaves
the feature at its default: on, except for `iosu_fault_screen`. The result is `config_changed`, the set of
features that differ from their default. It is in `.bss`, so it starts as every default, as the link has no
initialized data.

- `crash_handler = off`: leave MCP's panic calls in place and ignore PowerPC crashes. No report,
  audio reset, button handling, crash screen or LED pattern starts for those crashes. The independent
  IOSU fault screen and title switch log still follow their own settings.
- `crash_screen = off`: the screen thread still copies and parses the crash text for the PC, silences the
  audio outputs and handles POWER and EJECT, but draws nothing.
- `crash_led = off`: the LED thread reports state 4 (disabled) after a crash and leaves the LED alone.
  Previews before a crash still work.
- `title_switch_log = off`: the screen thread ignores title switches.
- `iosu_fault_screen = on`: see [IOSU faults](#iosu-faults).

## Threads

The agent runs three threads on the one ARM core. They share state through `volatile` variables with
compiler barriers and revision counters; there are no locks.

### Screen

The screen thread polls MCP's system log ring. When MCP logs "COS encountered unrecoverable error", the
thread copies the text before the marker, holds the TV's I2S5 and the GamePad's I2S3 audio outputs in
reset (otherwise both keep repeating their last few milliseconds of sound), parses the report and draws
it. The display controllers are reached through Latte's indirect GPU register access with MochaPayload's
kernel commands. It then increments `crash_number`, which the server and LED threads watch.

### Turning the console off

After a crash, one press of POWER turns the console off and one press of EJECT restarts it, since Cafe OS is no
longer there to do it. Every 250 ms the thread
reads SMC's `SystemEventFlag` through BSP and looks for the power (0x40) and eject (0x20) button bits, and
it also scans the log ring for MCP's "MCP: Power button pressed" and "MCP: Eject button pressed" written
since the crash. The first press decides. MCP's own event handling reads and clears the same flag on some events, which is why both sources
are checked. A press counts only after MCP logs "MCP: Finished storing current logs", so the crash's log
reaches `/vol/system/logs` first, or 15 seconds after the crash screen if that line never comes. When the
thread sees the crash it reads the flag once and discards it, so a press from before the crash does not
count. The flag is not read before a crash, so MCP keeps its events while Cafe OS runs.

The thread asks MCP's power worker (`0x0501f514`) to do it, with the functions MCP uses itself. These only queue
a message. The worker suspends IOSU's services in turn, IOS-FS among them, so that they can write what they still
hold. If a service fails to suspend, MCP may stop there:

- POWER queues message `0x104` (`0x0501f2f4`) with the flag for off instead of standby. MCP refuses it while
  power transitions are disabled, which Cafe OS does and can no longer undo, so the thread enables them first
  (`0x0501f1fc`).
- EJECT queues message `0x106` (`0x0501f11c`), the restart MCP uses after a system update.

The first service in turn is MCP's own `/dev/ppc_app`, which holds the suspend request (`0x050a2760`) until the
PowerPC answers. MCP skips that after a crash, but not in the console mode `0x1e` (system call `0x7a`), where
the crash handler also patches out its panic after a crash. The thread then answers for the PowerPC, once MCP has taken
its request and only if MCP has seen the crash (`0x050a275c`).

If MCP takes no request, or the console still runs 15 seconds later, the thread calls `IOS_Shutdown`, which
resets the hardware at once. It does so without asking MCP when a thread of IOSU was stopped by a fault, since MCP
would wait for that process. In those 15 seconds the thread only answers for the PowerPC, and leaves
the hardware to MCP.
The request is made on a fourth thread, started for it, since MCP's functions wait without a limit for a lock and for room in
the worker's queue.

The `Restart` and `PowerOff` requests of the PC take the same way, also without a crash: the server thread sets
`shutdown_request`, and the screen thread acts on it at its next poll. Should that thread be stuck, the server calls
`IOS_Shutdown` after 40 seconds.

`ForceRestart` skips all of this: the server thread answers and calls `IOS_Shutdown(1)` itself, so it works while
MCP or the screen thread is stuck. IOS-FS gets no chance to write what it still holds.

### IOSU faults

The IOSU kernel's handlers for data aborts (`0x0812a1ac`), instruction fetch aborts (`0x0812a134`), illegal
instructions (`0x08129e50`), bad stacks at a system call (`0x08129df8`) and `swi` instructions
(`0x08129d80`, "sysProt IOI Fault"; IOSU's system calls are illegal instructions instead) panic when the bit of
the thread's process is set in the mask at `0x081430c4`, which is `0xffffffff` at boot. Otherwise they leave
the thread in state 6 and run the next one. A `swi` whose last halfword is `0xdfab` is no fault and returns.
With `iosu_fault_screen = on`, the screen thread clears the bits of processes 1 to 13, once, after checking
that the mask still has its boot value and that its own thread is where it expects it in the thread table. It
logs the result. If a check fails it changes nothing.

Stroopwafel overwrites the first three instructions of the first three handlers, and three in the kernel's
panic at `0x08129aa0`, with a jump to its own code (`wafel_core/source/main.c`). That prints to a debug port
and loops forever in the kernel, before the mask is read, so a fault or panic freezes all of IOSU. The screen
thread first puts the kernel's instructions back. It accepts only those or that jump; with anything else there,
the setting has no effect. A panic of the kernel itself then restarts the console, as `SetPanicBehavior(1)` asks.

`IOS_Panic` (system call `0x73`, `0x08129ce0`) never reads the mask: it copies the message to the thread's kernel
stack and calls the kernel's panic. Before it clears the mask bits, the screen thread replaces the six
instructions from `0x08129d5c` that end it. They now turn interrupts off, store the copy's address in
the thread's context, and go on at `0x0812de58`, where the kernel handles a bad stack at a system call:
the thread goes to state 6 and the mask decides. If its bit is set, the kernel panics, but with its message
about a bad stack. These instructions too must be the kernel's own, or the setting has no effect.

It then looks through the kernel's 180 thread contexts for state 6 every 50 ms, and also during a title
switch's log screen. On the first one it:

1. ends MCP's heartbeat thread, which would store the logs through IOS-FS about 5 s after the PowerPC stops;
2. halts the PowerPC by clearing bits `0x210` of `HW_RSTCTRL`, the same write IOS-BSP makes for MCP, but
   without asking IOS-BSP, which may be the process that stopped. A running program puts its own tiled
   buffers on the display controllers every frame, which show as garbage in the linear mode of the screen;
3. silences the audio and draws the screen. The first thread found is shown, with a count of the others
   that is kept up to date, also in the text `CrashReport` returns;
4. draws again when a display controller shows another buffer, from a flip the GPU still had queued, checked
   every 250 ms;
5. handles POWER and EJECT, for good, without waiting for stored logs and with `IOS_Shutdown` only.

Nothing on this path opens a file or waits for IOS-FS. When a thread of IOS-BSP has stopped,
the buttons cannot be read, so the screen says to hold POWER. The LED thread checks on the screen thread
and panics IOSU if that one has stopped, after putting `IOS_Panic` and the mask back.

What is in a stopped thread's context (read in the kernel's code; a data abort and a fetch abort in MCP were measured):

- `pc` is the processor's return address, not corrected: 8 bytes past the instruction for a data abort,
  4 for a fetch abort, 4 or 2 (Thumb) for an illegal instruction or `swi`.
- `sp` is at `+0x38`. The word at `+0xa4`, which the kernel's panic message prints as `sp`, is from the
  thread's last system call.
- An abort inside the kernel during a system call takes the same path, as system calls run on the thread's
  kernel stack in the mode whose `sp` and `lr` the vectors save. `pc`, `sp` and `lr` are then the kernel's.
  The screen says "in the kernel" when `pc` is in the kernel's code, `0x08120000` to `0x08135000`.
- The fault's kind, status and address are not kept. An illegal instruction can still be told: its handler
  leaves the system call pattern `0xe7f000f0` in r8, and the thread's own registers in the copy at `+0x6c`.
- After a bad stack at a system call, the registers are from before the call.
- After `IOS_Panic`, the status register at `+0x00` is the address `0x94` below the top of the thread's kernel
  stack (`+0xb0`), which is how the agent recognizes one. The message is there, at most 127 characters, or empty if the kernel could not read it. The
  registers of the call are in the copy at `+0x6c`.
- The agent never follows an address from a stopped thread, since the kernel faults on unmapped memory.

### Server

The server thread serves one client at a time on port 7970 and keeps answering after a crash. It
announces each new crash to the connected client. Requests that wait on the file system block only this
thread. See [protocol.md](../../docs/protocol.md).

On each title switch (a `KiPrepareTitleAsync` line in the system log), the screen thread draws the
system log's newest lines over root's splash, on each of the TV and the GamePad that shows it, until the
new title takes the screen. It draws only into a linear buffer that lies wholly inside root's splash
buffers (`0x17500000..0x17a64000`), checks the display controllers every 20 ms for up to 15 s, redraws
at most every 100 ms when there is new text, and stops at a crash so the crash screen follows. The chime
still plays: it is root's transition audio.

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
