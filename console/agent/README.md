# Agent

The agent is the toolkit's code on the console's ARM processor (Starbuck). It runs as threads inside
IOS-MCP, so it keeps running when the PowerPC crashes. After a crash it draws a crash report on the TV
and the GamePad, and the whole time it serves the [agent protocol](../../docs/protocol.md) on TCP port 7970.

[Build](../../docs/building.md) with `bash scripts/build-agent.sh`. minute loads `9cafe.ipx` from
`SD:/wiiu/ios_plugins/`. Stroopwafel calls `kern_entry` before IOSU starts and `mcp_entry` before
MCP's main thread. Both return without waiting on a device. The separate `9smoke.ipx` only starts
a thread that waits up to 30 seconds for the log ring and prints one line. It installs no handlers.

## Constraints

- **Plugin memory.** The ELF is position independent. The file offsets in its single load segment
  match the virtual addresses. The kernel entry clears BSS, applies relative relocations and keeps
  minute's next-plugin pointer intact. The build checks the entry vectors, segments, dynamic symbols
  and each relocation. No function depends on the plugin landing within short-branch range.
- **Firmware.** Addresses assume 5.5.x IOSU. At boot the agent checks the 0x81 dispatch slot and
  original stub before taking private commands. If either differs, it leaves the slot alone and
  starts no agent. Other commands still reach the original target, which stock MochaPayload
  replaces later. Hardware writes use aligned words. Private commands require MCP and check
  addresses and replacement instructions. Do not install alongside the old Cafe Debug RPX.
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
- **Other writes.** `WriteMemory` is limited to the PowerPC application area and part of saved-frame slot A.
  BSP access is a fixed allowlist of reads plus the notification LED, the DRH reset line and the fan control.
- **Never fault IOSU.** A read of unmapped memory panics IOSU, so every memory access is checked against
  the range tables in `server.c` before it happens.

## Files

| File | Does |
|---|---|
| `agent.ld`, `entry.S` | ELF layout, entry vectors and relocation |
| `plugin.c` | Starts the screen worker (8 KiB stack) or the standalone smoke worker (4 KiB) |
| `kernel.c`, `kernel.h`, `boot.h` | Checked register access, boot display buffers and kernel command dispatch |
| `mcp.h` | MCP's functions and IOSU system call stubs used by the agent (threads, shared heap, device calls, cache maintenance, shutdown, kernel commands) |
| `screen.c` | The entry point and the screen thread. Watches MCP's system log ring for "COS encountered unrecoverable error", copies the text before it into `block`, silences the TV and GamePad audio outputs, draws the crash screen into the scan buffers the crashed program left on the TV (D1) and GamePad (D2) display controllers, and handles POWER and EJECT after a crash. Starts the server and LED threads |
| `title.c`, `title.h` | Follows a title change in the system log and says when saved-frame slot A may be drawn on |
| `fault.c`, `fault.h` | `iosu_fault_screen`: clears the kernel's panic mask, makes `IOS_Panic` respect it, finds the threads that a fault or panic stopped in the kernel's thread table and reads their registers |
| `block.h` | The crash text (up to 12 KiB) and parsed report shared by the screen and server threads |
| `render.c`, `render.h` | Parse crash reports and render the crash, fault and boot screens. The same drawing code runs on the PC (`preview.c`) |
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
| `config.c`, `config.h` | `agent.cfg` from the SD card: which of the crash handler, crash screen and crash LED are off, and whether the IOSU fault screen and the title switch log are on |
| `shared.c`, `shared.h` | Allocations from the shared IOSU heap |
| `bin2h.cmake` | Turns a binary file into a C array, for the font and for embedding the agent |
| `preview.c`, `png.py` | Host tool that renders the crash screen for saved log text (`scripts/preview-crash-screen.sh`) |
| `*-test.c` | Host tests ([building.md](../../docs/building.md#console-host-tests)) |

## Settings

The screen thread starts the server and LED threads before loading
[`agent.cfg`](../../docs/install.md#agent-settings). It retries FSA and the SD volume for about
30 seconds and checks `agent.cfg.bak` if the file is absent after an interrupted save. Missing
settings keep their defaults. The server waits for sockets independently. Without a usable log
ring, the screen thread sleeps and leaves the panic calls untouched.

- `crash_handler = off`: leave MCP's panic calls in place and ignore PowerPC crashes. No report,
  audio reset, button handling, crash screen or LED pattern starts for those crashes. The independent
  IOSU fault screen still follows its own setting.
- `crash_screen = off`: the screen thread still copies and parses the crash text for the PC, silences the
  audio outputs and handles POWER and EJECT, but draws nothing.
- `crash_led = off`: the LED thread reports state 4 (disabled) after a crash and leaves the LED alone.
  Previews before a crash still work.
- `title_switch_log = on`: see [Title switch log](#title-switch-log).
- `iosu_fault_screen = on`: see [IOSU faults](#iosu-faults).

## Threads

Three persistent threads share the one ARM core, and a fourth when the title switch log is on. They share state through `volatile` variables with
compiler barriers and revision counters; there are no locks.

### Early boot log

The screen thread checks for minute's final line, `Jumping to IOS... GO GO GO`, after BSP has
initialized the PowerPC reset bits and the kernel has mapped the buffers. Neither is guaranteed
at kernel entry. It checks the two buffers used by [minute b021630](https://github.com/StroopwafelCFW/minute_minute/tree/b021630/source).
It matches the FNV-1a fingerprint of 208 × 8 black and white pixels, one byte per pixel (0 or 1).
The TV starts at `0x17500000` with 1280 pixels per row. The GamePad starts at `0x178c0000`
with 896 pixels per row. Only the visible 854 × 480 area of the latter gets new pixels.

The match tells us which buffers minute printed into. It cannot tell us whether a monitor
is showing them. No display registers are read or programmed for the boot log. A blank
fastboot buffer, a different handoff or a running PowerPC leaves the screen alone.

Before the screen thread waits for SD, it starts a temporary lower-priority worker if a
buffer matched. The worker takes the latest 12 KiB as soon as MCP has a usable system log,
then redraws only when the ring or its cursor changes. The built-in font needs no Cafe OS
files. Rendering starts at the bottom so that the newest messages appear first. Until Cafe OS
sets up the displays, they read the lowest byte of a pixel as red. The kernel swaps the bytes of
each pixel as it copies a line.

IOSU resets the hardware timer after kernel entry. The ten-second deadline starts on MCP's
first handoff check and never restarts. The worker prepares a line in plugin RAM. The kernel checks the PowerPC and PI reset bits,
MCP's launch record at `0x050a2764` and the elapsed time before copying and cleaning each
line with interrupts masked. MCP begins filling the record before loading the PowerPC kernel
and asking BSP to release reset. The first sign of launch, crash display activity or a timeout
of about ten seconds closes the window for the rest of the boot. Root draws its boot picture into
its own scan buffers, which the agent leaves alone.

### Title switch log

With `title_switch_log = on`, a worker shows the system log while one title replaces another. It was
tested on a console with programs started from the Menu and closed again. HOME opening over a game was not.

The memory at `0x17500000` and `0x178c0000` is Cafe OS's saved-frame slot A. When a program releases
the screen, GX2 copies its last picture there as linear pixels and points both displays at it. The
slot stays on screen until the next program draws. The kernel prints `PROCESS n LOST FOREGROUND`
once the release callbacks have returned, so the copy is finished by then. This was read in the
firmware for a normal release. It was not established for a program that is killed.

| Log line | Effect |
|---|---|
| `Issued KiPrepareTitleAsync` or `Result PrepareTitle` with the whole ID of a game, demo or system application, or a kernel ID such as the Menu's, `PROCESS 5 LOST`, then `PROCESS 1 GAIN` | Start: HOME has handed over to root, and nobody reads the slot again |
| `PROCESS 1 LOST`, `DIAG: SetFG`, any other foreground change, an applet's or unreadable preparation, or a crash | Stop, and wait for a whole new handoff |

HOME opening over a game, closing again or starting an applet never starts the log, because HOME
shows the paused game's picture from the same slot. HOME saves its picture as 1280 × 720 in every TV mode,
so the layout is fixed and no display register is read.

The log lines can come too late to stop: on a console, `DIAG: SetFG` was noticed up to 0.1 s after the
PowerPC printed it, and a program's graphics driver was ready 145 ms after it. The stop in time comes from MCP
itself. Cafe OS asks MCP to hold off power transitions (`/dev/pm` request `0xe4`), and MCP counts
the requests at `0x050702c0`:

| Count | When |
|---|---|
| 1 | Cafe OS prepares a title, and root has the screen |
| 2 | The PowerPC starts to load the title's code |
| 1 | The code is loaded, 0 to 2 ms before `DIAG: SetFG` |

In 282 title changes in console logs, the count reached 2 at least 258 ms before it fell again. When a console starts its first
program, it falls from 1 to 0 instead. If the constant in MCP's code that names the count's address differs, the
log stays off.

A build that measures and draws nothing read the count on a console in 11 changes on 2026-12-30: one at
boot, and five programs started from the Menu and closed. It followed the table each time. The count also fell
to 0 for 5 to 10 ms about 0.2 s before the second hold, and the worker usually stopped there. The last line it would have drawn
came 307 ms to 2.5 s before `DIAG: SetFG`. The longest time between two looks at the count was 56 ms.

On 2026-12-31 the same five programs were started and closed with the log drawn, without a crash. A recording of the TV
shows it in all ten changes. Its newest line was printed 0.46 to 1.3 s before `DIAG: SetFG`.

Some titles, such as Health and Safety Information, fade in over the picture in the slot. Its pixels therefore
need full alpha, black ones too.

The kernel copies one line at a time with interrupts masked. Before each one it ends the change if the count is
not 1, the PowerPC has crashed or is in reset, or 30 seconds have passed since the start. It also refuses if the
log has text the worker has not read or MCP has changed to another log ring.

The count only helps if it is looked at often enough. The worker asks the kernel every 20 ms and for every line. A gap of
0.2 s ends the change, since a second hold could have come and gone. After such a gap, and
until 0.5 s after a second hold, whatever the log says about a new change is dropped, because it may be from before. A
program that is closed within a few seconds of its start may therefore show no log: its own start still has a
hold. This would have been so in 5 of 279 changes in console logs. The worker reads new
text before it asks again, and does not draw while the last line is unfinished and could be a stop.

### Screen

The screen thread polls MCP's system log ring. When MCP logs "COS encountered unrecoverable error", the
thread copies the text before the marker, holds the TV's I2S5 and the GamePad's I2S3 audio outputs in
reset (otherwise both keep repeating their last few milliseconds of sound), parses the report and draws
it only if the PowerPC is held in reset. The kernel checks the reset bits again before every
indirect display transaction and keeps the selector and data access together. It never polls GPU
registers during a title switch. A register read during the bus reset could explain the freezes,
but that cause is unproven. The server and LED threads watch `crash_number`.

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

During normal operation the server asks MCP directly. It leaves transition holds in place and
reports a refusal to the PC. A hard shutdown is reserved for crash recovery. In recovery the server
also has a 40-second fallback if the screen thread is stuck.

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
the setting has no effect. The worker
requests reset on kernel panic with `SetPanicBehavior(1)`. MCP can change that mode on later
service transitions. Without the fault screen, Stroopwafel's own panic hook takes precedence.

`IOS_Panic` (system call `0x73`, `0x08129ce0`) never reads the mask: it copies the message to the thread's kernel
stack and calls the kernel's panic. Before it clears the mask bits, the screen thread replaces the six
instructions from `0x08129d5c` that end it. They now turn interrupts off, store the copy's address in
the thread's context, and go on at `0x0812de58`, where the kernel handles a bad stack at a system call:
the thread goes to state 6 and the mask decides. If its bit is set, the kernel panics, but with its message
about a bad stack. These instructions too must be the kernel's own, or the setting has no effect.

It then looks through the kernel's 180 thread contexts for state 6 every 50 ms. On the first one it:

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

A client waiting for events has no idle deadline. A second connection can take over between
requests once it sends a valid header. An incomplete request times out after five seconds without
progress. SD writes receive the entire frame before opening a file. Multi-frame uploads use a
sibling file, with verification and rollback managed by the PC client.

`CpuTimes` reads the idle contexts that Cafe OS keeps in coreinit's data for each PowerPC core, three in
a row tagged `iDlEcNtX`. The agent looks at the address they have in the coreinit it was developed
against, and otherwise searches the first 1 MiB of the application area for the tag. It reads them
through the application-area range and writes nothing.

### LED

A late BSP service gets ten open attempts. A known stopped BSP process is skipped, including
when a preview is cancelled. The LED thread leaves the notification LED alone until `crash_number` changes from zero. It then
alternates blue and red every 500 ms through BSP's `SMC/NotificationLED`, reading back each write before
it counts the transition. A BSP error or a readback mismatch (`-1001`) makes one attempt to restore the
saved original byte and stops further writes. `LedStatus` reports the state.

Before a crash the same thread runs notification LED previews (`PulseLed`): any byte from `0x00` to
`0x3f`, for 100 to 5000 ms or held until `RestoreLed`. It saves the original byte, verifies each write and
restores the original afterwards. A crash cancels a preview.

## Fonts

The crash screen uses Spleen, Copyright (c) 2018-2026 Frederic Cambus, under the BSD 2-clause license.
`scripts/build-agent.sh` fetches it at a pinned revision.
