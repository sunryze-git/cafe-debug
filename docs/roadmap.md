# Roadmap

The order in which the toolkit is built, as slices that each work end to end. Tool names are the rows
of `tools.md`; `app.md` describes what exists.

| # | Slice | Implements | Status |
|---|---|---|---|
| 1 | Crash screen | Crash screen, Keep IOSU alive, Safety net: drawn by the agent in IOS-MCP, installed at every boot by the MochaPayload fork | done |
| 2 | Silence after a crash | Silence after a crash | TV done (I2S5 reset); GamePad I2S3 reset found 2026-11-21, crash test pending |
| 3 | Agent connection | Own network channel, Post-mortem (memory), Dump, Power control: the agent's TCP server and the `wiiu-debug` command line | done |
| 4 | Desktop app | Crash report, Memory viewer, Unified log (reading `console_logs.py`'s files): the GPUI app | done |
| 5 | Design and logs | The app's design standard (`design.md`) on every view; Unified log with the app's own receiver: each line's origin, subsystem, uptime and wall time, level, repeats collapsed, filters | done |
| 6 | History | Recording, Crash history, Lifetime crash archive: each console boot recorded, the History tab, the console's last 100 fatal logs read through the agent | done |
| 7 | MCP server | MCP server, Scripting, Run and wait: the same functions for AI agents and scripts | CLI, desktop and stdio MCP server implemented; all 13 MCP tools and the native uploader exercised on the console on 2026-11-21 (`build/mcp-validation/2026-11-21`); no permission tiers |
| 8 | Post-mortem threads | Post-mortem (saved thread contexts), Live call stacks, Crash dump file | |
| 9 | Hangs and IOSU failures | Hang detector, IOSU panic screen, Restart countdown | |
| 10 | Live inspector | Process list, Loaded modules, Thread list, Budgets, Heap inspector, Core use: a PowerPC module reporting through the app | |
| 11 | Performance | Frame timeline, Zones, Sampling profiler, Performance counters | Capture viewer, instrumented live streams and memory graphs implemented; verified per-core CPU utilization, arbitrary-title collection, GPU timing, sampling and counters remain open. See `app.md` and the slice 11 checkpoints in `research.md` |
| 12 | Debugger | GDB bridge, Breakpoints, Stepping, Disassembly and source | |
| 13 | Graphics, audio and input | Screen capture, Frame capture, Voice list, Input viewer and injection | |
| 14 | Recovery | Restart only the PowerPC | research |

Slices are built in bounded stages. The current request authorizes continuing offline development
across stages. Live hardware work still follows the console preflight rules. Slices 5 to 10 hold the tools
that would have saved the most time in the Celeste port: the crash report and post-mortem, the unified
log, budgets and heaps, the frame timeline, and run-and-wait.

The crash LED requested on 2026-11-13 is implemented and installed: a separate IOSU thread
alternates blue/red every 500 ms after a PowerPC crash. A bounded test verified restoration,
and the installed worker was tested with the existing crash sample. The user confirmed visible
alternation. `wiiu-debug led` reports state and verified transitions. The
[controller research](architecture/research-groups/12-system-controllers.md#10-toolkit-crash-led-investigation-2026-11-13)
records minute's color definitions, the BSP interface and the hardware results.

The desktop also supports opening saved raw crash logs, typed memory values with explicit byte order,
literal text search and saved addresses. The stdio MCP server exposes inspection, launching, SD downloads
and BSP queries/LED previews. Thread contexts and live process inspection remain separate roadmap work.

## Development utility additions, 2026-11-14

| Feature | Source and host validation | Console validation |
|---|---|---|
| Built-in WIILOAD sender | Implemented in the shared runner; a loopback CLI run transferred 1 MiB, matched its marker and saved a successful result | WIILOAD 0.4 sender ran the verified module installer |
| AI tools | Stdio MCP server exposes inspection, program runs and SD listing/download | MCP system-clock query succeeded on the deployed agent |
| SD filesystem access | Agent protocol, CLI and Files workspace implement paginated listing and downloads | Reads measured after reboot on 2026-11-21 through MochaPayload's MCP mount; uploads and file management remain open |
| Desktop design | Slate palette and scalable Geist/Geist Mono; checked at desktop and compact window sizes | Host interface only |
| BSP hardware | 19 fixed read/query attributes, timed notification-LED preview with restoration, desktop Hardware workspace, CLI and MCP tools | All 19 reads succeeded on the deployed agent; timed, held and early-restored LED previews measured with readback on 2026-11-21 |
| Telemetry graphs | Explicit monitoring of bus-clock reference and fan control state, timestamped graph history and gaps | Live bus reference 248.625 MHz and fan state displayed; temperature/RPM unavailable; CPU/GPU inference not implemented |

Later research-dependent slices remain open. Host tests and interface screenshots do not establish
post-mortem thread access, live profiling, PPC-only recovery or other unimplemented console behavior.
