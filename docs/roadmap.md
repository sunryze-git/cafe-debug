# Roadmap

Cafe Debug aims to be a complete development and debugging toolkit for the Wii U: a desktop app that
connects to a console and gives low-level remote control and inspection of the whole system, and an MCP
server so AI agents and scripts can do the same through the same functions. It works below any one
program, from IOSU, so it keeps working when Cafe OS has crashed.

This page lists what exists and what is planned. The plans have no dates.

## Current features

- Crash screen. The agent, a thread in IOS-MCP installed at every boot by the MochaPayload fork, draws a
  crash report on the TV and GamePad after a PowerPC crash, silences the repeating audio, alternates the
  notification LED blue and red, and turns the console off on a press of POWER.
- A connection that survives PowerPC crashes. The agent's TCP server on port 7970 answers before and
  after a crash ([protocol.md](protocol.md)).
- Command line ([cli.md](cli.md)): console information, crash reports with source lines from the ELF,
  memory reads and guarded writes, thread discovery, restart, the console's fatal log archive, read-only
  storage access, BSP hardware readings, notification LED previews, program launch and run-and-wait.
- Desktop app ([toolkit.md](toolkit.md)): connection management, a unified system and program log with
  filters and a command field, crash reports, recorded sessions and crash history, the console's fatal log
  archive, a memory viewer, read-only file browsing and downloads, a monitor for CPU use, clocks, fan state
  and the LED, frame capture views for instrumented programs, run-and-wait, agent updates and Wii Mode.
- MCP server ([mcp.md](mcp.md)): 13 tools for inspection, storage downloads, BSP readings, LED previews,
  program launch and run-and-wait.
- Release packages for Linux x86_64 and macOS arm64, and a zip of the SD card files, built by CI.

## Planned

### Platforms

- Windows support. `crates/runner` and `crates/logs` use Unix-only APIs (process groups, FIFOs, socket
  options) that need Windows equivalents.
- Console discovery on the local network, showing which consoles answer.

### Crashes and hangs

- Saved thread contexts after a crash: registers and call stacks of every thread, not only the crashed
  one, and memory around the faulting instruction.
- Crash dump files: a whole crash (memory regions, threads, logs, modules) saved to the PC and opened
  later like a core file.
- A hang detector that notices a PowerPC that stops and an IOSU that stops, and says which.
- An IOSU panic screen, and a report at the next boot of the panic line the system log keeps across the
  reset.
- A restart countdown on the crash screen that a GamePad button cancels.
- Restarting only the PowerPC side instead of the whole console.
- Catching more kinds of failure: aborts and panics (`OSFatal`, `KeAppPanic`), system fatal errors with an
  error screen, and hard locks.

### Live inspection

A PowerPC module reporting through the app, for what IOSU cannot see on its own:

- Process list and loaded modules (every RPX and RPL with its load addresses, imports and exports).
- Thread list of every process with state, priority, core affinity and what it waits on; live call
  stacks; stack use; suspend and resume.
- Memory budgets (code against the 64 MiB limit, MEM1, MEM2, GPU memory), a heap inspector and an
  allocation tracker.
- A memory map of each address space, memory search, and snapshots saved to disk.
- Installed titles with a launcher, and a manager for Aroma plugins and modules.

### Performance

- Verified per-core CPU utilization for any title, without an instrumented build.
- A sampling profiler with hot functions and flame graphs.
- Named zones from a small client library, on a frame timeline with GPU time and missed vsyncs.
- Espresso performance counters, IPC latency and file I/O timing.

### Debugger

- A GDB bridge, so GDB, LLDB or an IDE can connect through the app.
- Breakpoints, hardware watchpoints, stepping and stopping all cores.
- PowerPC disassembly with symbols and source lines, and variables shown by their DWARF types.

### Graphics, audio and input

- Screenshots and video of the TV and GamePad images, and GX2 frame capture with a texture and shader
  viewer.
- An AX voice list, DSP load, underrun reports and output capture.
- An input viewer, and input injection and replay from the PC or a script.

### Files and storage

- Uploads, renames and deletes on the SD card, and folder synchronization with the PC.
- Title content and save data browsing and backup.

### Automation and safety

- MCP tools for every function above, with permission tiers: read, change running state, change
  persistent state.
- Screenshots and input in scripts and run-and-wait, for hardware tests in CI.
- Running the same build in Cemu and on the console and comparing logs, screenshots and timing.
- An audit log of every action that changed the console, with who asked for it.
