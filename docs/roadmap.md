# Roadmap

The goal is a full development and debugging toolkit for the Wii U that keeps working after Cafe OS
crashes, with everything also available to scripts and AI agents. None of this has dates.

## Platforms

- Windows support. `crates/runner` and `crates/logs` use Unix-only APIs (process groups, FIFOs, socket
  options) that need Windows equivalents.
- Console discovery on the local network, showing which consoles answer.

## Crashes and hangs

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

## Live inspection

A PowerPC module reporting through the app, for what IOSU cannot see on its own:

- Process list and loaded modules (every RPX and RPL with its load addresses, imports and exports).
- Thread list of every process with state, priority, core affinity and what it waits on; live call
  stacks; stack use; suspend and resume.
- Memory budgets (code against the 64 MiB limit, MEM1, MEM2, GPU memory), a heap inspector and an
  allocation tracker.
- A memory map of each address space, memory search, and snapshots saved to disk.
- Installed titles with a launcher, and a manager for Aroma plugins and modules.

## Performance

- Verified per-core CPU utilization for any title, without an instrumented build.
- A sampling profiler with hot functions and flame graphs.
- Named zones from a small client library, on a frame timeline with GPU time and missed vsyncs.
- Espresso performance counters, IPC latency and file I/O timing.

## Debugger

- A GDB bridge, so GDB, LLDB or an IDE can connect through the app.
- Breakpoints, hardware watchpoints, stepping and stopping all cores.
- PowerPC disassembly with symbols and source lines, and variables shown by their DWARF types.

## Graphics, audio and input

- Screenshots and video of the TV and GamePad images, and GX2 frame capture with a texture and shader
  viewer.
- An AX voice list, DSP load, underrun reports and output capture.
- An input viewer, and input injection and replay from the PC or a script.

## Files and storage

- Uploads, renames and deletes on the SD card, and folder synchronization with the PC.
- Title content and save data browsing and backup.

## Automation and safety

- MCP tools for every function above, with permission tiers: read, change running state, change
  persistent state.
- Screenshots and input in scripts and run-and-wait, for hardware tests in CI.
- Running the same build in Cemu and on the console and comparing logs, screenshots and timing.
- An audit log of every action that changed the console, with who asked for it.
