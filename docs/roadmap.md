# Roadmap

The order in which the toolkit is built, as slices that each work end to end. Tool names are the rows
of `tools.md`; `app.md` describes what exists.

| # | Slice | Implements | Status |
|---|---|---|---|
| 1 | Crash screen | Crash screen, Keep IOSU alive, Safety net: drawn by the agent in IOS-MCP, installed at every boot by the MochaPayload fork | done |
| 2 | Silence after a crash | Silence after a crash | TV done (I2S5 reset); GamePad open |
| 3 | Agent connection | Own network channel, Post-mortem (memory), Dump, Power control: the agent's TCP server and the `wiiu-debug` command line | done |
| 4 | Desktop app | Crash report, Memory viewer, Unified log (reading `console_logs.py`'s files): the GPUI app | done |
| 5 | Design and logs | The app's design standard (`design.md`) on every view; Unified log with the app's own receiver: each line's origin, subsystem, uptime and wall time, level, repeats collapsed, filters | done |
| 6 | History | Recording, Crash history, Lifetime crash archive: each console boot recorded, the History tab, the console's last 100 fatal logs read through the agent | done |
| 7 | MCP server | MCP server, Scripting, Run and wait: the same functions for AI agents and scripts | CLI and desktop run-and-wait done; MCP server open |
| 8 | Post-mortem threads | Post-mortem (saved thread contexts), Live call stacks, Crash dump file | |
| 9 | Hangs and IOSU failures | Hang detector, IOSU panic screen, Restart countdown | |
| 10 | Live inspector | Process list, Loaded modules, Thread list, Budgets, Heap inspector, Core use: a PowerPC module reporting through the app | |
| 11 | Performance | Frame timeline, Zones, Sampling profiler, Performance counters | |
| 12 | Debugger | GDB bridge, Breakpoints, Stepping, Disassembly and source | |
| 13 | Graphics, audio and input | Screen capture, Frame capture, Voice list, Input viewer and injection | |
| 14 | Recovery | Restart only the PowerPC | research |

Slices are built one at a time, each stopping for the user to try it. Slices 5 to 10 hold the tools
that would have saved the most time in the Celeste port: the crash report and post-mortem, the unified
log, budgets and heaps, the frame timeline, and run-and-wait.

The crash LED requested on 2026-11-13 is implemented and installed: a separate IOSU thread
alternates blue/red every 500 ms after a PowerPC crash. A bounded test verified restoration,
and the installed worker was tested with the existing crash sample. The user confirmed visible
alternation. `wiiu-debug led` reports state and verified transitions. The
[controller research](architecture/research-groups/12-system-controllers.md#10-toolkit-crash-led-investigation-2026-11-13)
records minute's color definitions, the BSP interface and the hardware results.

The desktop also supports opening saved raw crash logs, typed memory values with explicit byte order,
literal text search and saved addresses. Thread contexts, live process inspection and the Model
Context Protocol server remain separate roadmap work.
