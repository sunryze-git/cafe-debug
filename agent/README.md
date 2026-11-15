# Agent

The toolkit's IOSU code: a thread in IOS-MCP that shows a crash screen on the TV and the GamePad after a PowerPC crash. It is linked by `agent.ld` into the toolkit's code region (`0x05120000`, 0x20000 bytes) and installed at every boot by `InstallToolkit()` in the fork of MochaPayload (`mochapayload/source/toolkit.cpp`), which `scripts/build-mochapayload.sh` builds it into. The screen thread (`screen.c`) starts a second thread, the TCP server on port 7970 (`server.c`, on the sockets of `net.c`; `docs/app.md` has the protocol), with its own stack in `agent.ld`. `mcp.h` holds MCP's addresses and system call stubs; `shared.c` allocates the buffers handed to other IOSU processes, and `fsa.c` reads files and directories through `/dev/fsa` (read-only commands only) for the system log and SD file requests. SD operations are limited to canonical ASCII paths under `/vol/external01`, with 16-entry directory pages and 64 KiB file reads. They do not mount devices or write files. `scripts/preview-crash-screen.sh` runs the demangler test (`demangle-test.c`, host only) and renders the screen on the PC from saved syslog text at 1080, 720 and 480 lines.

The fonts are Spleen, Copyright (c) 2018-2026 Frederic Cambus, under the BSD 2-clause license.

`led.c` runs a third thread with its own 4 KiB stack. After `crash_number` changes from zero it
alternates blue/red through BSP's `SMC/NotificationLED`, with a readback after each write. A worker
error causes one restoration attempt and disables further writes. The `led` CLI command exposes
the worker state, last error, verified transitions and last readback through protocol `LEDStatus`.
The LED is unchanged before a crash. The [controller research](../docs/architecture/research-groups/12-system-controllers.md#10-toolkit-crash-led-investigation-2026-11-13)
records the source comparison and hardware test.

`bsp.c` adds 19 fixed read/query attributes through `/dev/bsp`. `led.c` also accepts queued
notification-LED previews before a crash: any byte from `0x00` to `0x3f`, for 100 to 5000 ms or held
until `RestoreLed`, which can also end a timed preview early. The same LED worker saves/restores the
original byte, verifies writes and gives crash indication priority. The updated RPX was installed on 2026-11-14 and all 19 reads succeeded on the console.
Manual LED previews remain host-tested only. SD reads currently fail because `/vol/external01`
is not mounted visibly to the agent after reboot. See the [deployment checkpoint](../docs/research-resume.md).

`server.c` also answers `CpuTimes` (docs/app.md): for each PowerPC core it reads the idle context
Cafe OS keeps in coreinit's data, three in a row tagged `iDlEcNtX`, and returns the core's accumulated
idle ticks. They are found at the address measured on this console's coreinit, or else by searching
the first 1 MiB of the application area for the tag. Nothing is written, and the contexts are read
through the existing foreground-memory range.
