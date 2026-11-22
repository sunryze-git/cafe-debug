# Tools

The tools the toolkit could offer, by area. `vision.md` says what the toolkit is for, `research.md`
what is known. A draft for choosing scope, not a plan.

Each tool names where it runs and how far it is:

| Where | |
|---|---|
| **PPC** | A PowerPC module or plugin under Aroma, in user mode |
| **PPC kernel** | PowerPC kernel hooks through Aroma's KernelModule |
| **IOSU** | Code on Starbuck, inside IOS-MCP or its own process |
| **Host** | The desktop application or its command line |

| Status | |
|---|---|
| **proven** | Ran on this console (`research.md`) |
| **exists** | Another Aroma or wiiu-env project does it; read, not tried here |
| **plausible** | The access and APIs it needs are known |
| **research** | Unknown whether it is possible |

## Console and connection

| Tool | Does | Where | Status |
|---|---|---|---|
| Console list | Find consoles on the LAN, show which is connected and whether it answers | Host | plausible |
| Console information | Firmware version, model, region, serial, storage devices and free space, uptime, Aroma, plugin and module versions | PPC, IOSU | plausible |
| Power control | Restart, shut down, `iosu reboot`, return to the Wii U Menu | IOSU | proven (`iosu reboot`) |
| Restart only the PowerPC | Bring Cafe OS back without restarting IOSU | IOSU | research |
| Hardware state | Temperatures, fan, clocks, power state | IOSU | research |
| Settings viewer | System settings, read only | IOSU | plausible |

## Running programs

| Tool | Does | Where | Status |
|---|---|---|---|
| Deploy | Send a `.wuhb` or `.rpx` and launch it, with a time limit that never leaves wiiload waiting | Host | exists (wiiload) |
| SD sync | Keep a folder on the card in step with one on the PC | Host, PPC | exists (FTP) |
| Title list and launcher | Installed titles, their metadata and versions, launch any of them | PPC | plausible |
| Process list | Every RAMPID slot, what runs in it, which is in the foreground | PPC kernel | plausible |
| Loaded modules | Every RPX and RPL in each process, with its load addresses, imports and exports | PPC | plausible |
| Plugin and module manager | List, enable and disable Aroma plugins and modules for the next boot | Host, PPC | plausible |
| Run and wait | Deploy, run until a log line, a crash or a time limit, then collect logs and a screenshot: `wiiu-cemu-run` for the console | Host | partly proven (`wiiu-debug run`: normal, timeout and crash runs measured on the console; no screenshot) |

## Logs

| Tool | Does | Where | Status |
|---|---|---|---|
| Unified log | Aroma's TCP syslog, the program's UDP log, `OSReport` and IOSU messages in one timeline, filtered by source, process and level | Host | proven (both logs received) |
| Recording | Keep every session's logs on the PC, searchable afterwards | Host | proven (each boot of the console recorded by the app, `app/history`) |
| Lost lines | Read the syslog buffer that survives a reset (`gActiveSyslogBuffer`) | IOSU | plausible |
| Stored fatal logs | Browse MCP's `/vol/system/logs` (`.log`, `.dsc`, `meta.bin`), read only | IOSU | research (mount is system level) |
| Lifetime crash archive | Copy every fatal error log the console still holds to the PC, read only, and show the console's whole crash history with dates, including crashes from before it was modded. MCP keeps only the last 100, `/vol/system/logs/<n>.log` and `.dsc` with `n` its lifetime counter modulo 100, overwriting older ones (`research.md`, "The console's fatal log archive"). The files have no timestamps; dates come from each log's header | IOSU, Host | proven (`wiiu-debug archive fetch` copied all 201 files on 2026-11-08; none predates the modding, so the crashes from before it are gone) |

## Crashes and hangs

| Tool | Does | Where | Status |
|---|---|---|---|
| Crash catcher | Catch every kind: CPU exceptions, aborts (`OSFatal`, `KeAppPanic`), system fatal errors, IOSU faults, hangs | PPC, PPC kernel, IOSU | partly proven |
| Keep IOSU alive | Reset on panic, MCP's panic calls patched out, MCP's panic bit cleared | IOSU | proven |
| IOSU fault watcher | Report any IOSU thread stopped by a fault, with its registers | IOSU | proven |
| Crash report | Registers, call stacks of every thread, the faulting instruction, memory around it, the log before it, symbolized from the build's `.elf` | Host, IOSU | partly proven (registers, stack, log and symbols from the `.elf`; every thread and memory around it open) |
| Post-mortem | After a crash, read the halted PowerPC's memory and saved thread contexts from IOSU | IOSU | memory reads proven after a crash (`wiiu-debug read`); thread contexts plausible |
| Crash dump file | Save a whole crash (memory regions, threads, logs, modules) to the PC, to open later like a core file | Host, IOSU | plausible |
| Hang detector | Notice a PowerPC that stops (MCP's heartbeat) and an IOSU that stops (an outside watchdog), and say which | IOSU | research for IOSU hangs |
| Park instead of crash | Stop only the crashed thread and keep the rest of the system inspectable | PPC | plausible |
| Crash screen | Draw the report on the TV and GamePad after a crash | PPC kernel, IOSU | proven for PowerPC crashes, installed at boot (`agent/`) |
| IOSU panic screen | Show IOSU panics too, such as `iosPanic(): ACR access protection violation.` or `MEM block access protection violation`: draw the screen from the IOSU kernel's panic message function (`0x08129a24`, which every panic passes through) before the console halts or resets, or, after reset on panic, report the panic line the syslog keeps across the reset at the next boot | IOSU kernel, IOSU | research (the line surviving a reset is proven) |
| Silence after a crash | Stop the last 6 ms of sound the TV and GamePad keep repeating after a PowerPC crash: the agent holds the TV's I2S5 output (`LT_RSTCTRL` bit 3) and the GamePad's I2S3 output (`HW_RSTCTRL` bit 14) in reset as soon as it sees the crash; both then hold their last sample, a DC level. Zeroing the output buffers silences both but needs their address, which differs between programs | IOSU | TV: proven after a crash; GamePad: I2S3 reset measured outside a crash, crash test pending |
| Restart countdown | On the crash screen, restart the console after 30 s unless a GamePad button is pressed ("Press any button to cancel the restart"), and restart on a button press too. The restart from IOSU is proven (`iosu reboot`); whether IOSU can see the GamePad's buttons after a PowerPC crash (through IOS-PAD) is open. POWER after a crash turns the console off through the agent (agent/README.md); the flag half worked on hardware on 2026-11-21 | IOSU | research |
| Crash history | Every crash with its kind, program, build and report, to see repeats | Host | proven (crashes recorded from the console's logs and listed by the app) |

## Debugger

| Tool | Does | Where | Status |
|---|---|---|---|
| GDB bridge | Connect GDB, LLDB or an IDE through the desktop application | Host, PPC | exists (`gdbstub_plugin`) |
| Breakpoints | Software breakpoints in read-only code, through the kernel | PPC kernel | exists |
| Hardware breakpoints and watchpoints | IABR for instructions, DABR for data | PPC kernel | research |
| Stepping | Step, step over, run to here, per thread | PPC kernel | exists |
| Stop all cores | Freeze the whole system at once, then resume | PPC kernel | research |
| Disassembly and source | PowerPC disassembly with symbols and source lines from DWARF | Host | plausible |
| Variables and types | Show structures by their types from DWARF, not just bytes | Host | plausible |
| Function hooks | Log or change calls to any exported function at runtime (Aroma's function patcher) | PPC | exists |
| IOSU debugging | Registers and stacks of IOSU threads, ARM disassembly of IOSU code | IOSU, Host | partly proven (thread table read) |

## Memory

| Tool | Does | Where | Status |
|---|---|---|---|
| Memory viewer and editor | Any process's virtual memory, physical memory, IOSU memory, as bytes, words, floats, text | PPC kernel, IOSU | proven (reads from IOSU) |
| Memory map | Every region of an address space with its permissions, backing and owner; the page tables | PPC kernel | plausible |
| Mapped-memory guard | Refuse a read of memory not known to be mapped, so a probe can never fault IOSU | Host | plausible (the agent and the Memory view refuse reads outside the permitted ranges; host-tested, `MemoryRegions` not yet run on hardware) |
| Budgets | Code against the 64 MiB limit, data, MEM1, MEM2, GPU memory, live | PPC | plausible |
| Heap inspector | Every heap (default, expanded, frame, unit, newlib's sbrk heap): blocks, free space, fragmentation | PPC | plausible |
| Allocation tracker | Every allocation with its call stack and age; leaks; the largest owners | PPC | plausible |
| Snapshots | Save memory and compare two moments | Host | plausible (the Memory view keeps one snapshot of an IOSU read and marks changed bytes; host-tested, not saved to disk) |
| Search | Find a value, a string or a pattern; narrow it down as it changes | PPC kernel, IOSU | plausible |
| Dump | Copy any range to the PC | IOSU | proven |

## Threads and scheduling

| Tool | Does | Where | Status |
|---|---|---|---|
| Thread list | Every thread of every process: name, state, priority, core affinity, what it waits on | PPC kernel | exists (`cos threads`) |
| IOSU threads | The IOSU thread table: process, state, registers | IOSU | proven |
| Live call stacks | Unwind any thread's stack while it runs or waits | PPC | plausible |
| Stack use | How deep each stack ever got, against its size | PPC | plausible |
| Suspend and resume | Per thread, from the PC | PPC | plausible |
| Wait graph | Who holds each mutex, who waits on it; deadlocks shown as a cycle | PPC | plausible |
| Scheduler timeline | Which thread ran on which core when, context switches, interrupts | PPC kernel | research |
| Queues and alarms | Message queues, events, alarms and their waiters | PPC | plausible |

## Performance

| Tool | Does | Where | Status |
|---|---|---|---|
| Core use | Busy share of each core and each thread | PPC | exists (`cos cpuusage`) |
| Sampling profiler | Sample every thread's program counter, show hot functions and a flame graph | PPC, PPC kernel | research for running threads |
| Zones | A small client library marks named spans in the program's code, shown on a timeline | PPC, Host | plausible |
| Frame timeline | CPU frame, GPU time, present, missed vsyncs, per frame | PPC | plausible |
| Performance counters | Cache misses, stalls and cycles from the Espresso counters (`OSSetPerformanceMonitor`) | PPC | plausible |
| IPC latency | Every PowerPC to IOSU request (`IOS_Ioctl` and others) with its time | PPC | plausible |
| File I/O | Every file operation with its size and time; slow and stuck ones highlighted | PPC | plausible |

## Graphics

| Tool | Does | Where | Status |
|---|---|---|---|
| Screen capture | Screenshots and video of the TV and GamePad images | PPC | exists (screenshot plugin) |
| Frame capture | Record one frame's GX2 calls, state and resources, replay and step through its draws | PPC, Host | plausible |
| Texture and surface viewer | Any texture or render target decoded, with its format and tile mode | Host | plausible |
| Shader viewer | Shaders disassembled to R7xx instructions, with their uniforms and bindings | Host | plausible |
| GPU memory | What uses GPU memory, by resource and by heap | PPC | plausible |
| GPU hang report | The last command the GPU completed when it stopped | PPC, IOSU | research |
| GPU registers | Read the GX2 register block live | PPC kernel | research |

## Audio

| Tool | Does | Where | Status |
|---|---|---|---|
| Voice list | Every AX voice: state, format, volume, buffer position | PPC | plausible |
| DSP and AX load | Time per audio frame against the budget | PPC | plausible |
| Underruns | Report every frame the program fed late, the source of crackling | PPC | plausible |
| Output capture | Record what the console plays to a WAV on the PC | PPC | plausible |
| Mixer meters | Levels per voice, bus and output | PPC | plausible |

## Input

| Tool | Does | Where | Status |
|---|---|---|---|
| Input viewer | Live state of the GamePad, Pro Controllers and Wii Remotes | PPC | plausible |
| Input injection | Press buttons, move sticks and touch from the PC or a script | PPC | plausible |
| Record and replay | Record a session's input and play it back | PPC, Host | plausible |

## Files and storage

| Tool | Does | Where | Status |
|---|---|---|---|
| File browser | The SD card and USB, with upload and download | PPC | exists (FTP) |
| Title content browser | A title's code, content and metadata, read only | PPC | plausible |
| Save data | Browse and back up save data to the PC | PPC | plausible |
| NAND backup check | Say whether a full NAND backup exists off the console | Host | plausible |

## IOSU

| Tool | Does | Where | Status |
|---|---|---|---|
| IOSU processes | Each IOSU process with its memory and threads | IOSU | plausible |
| Devices | Open resource managers (`/dev/...`) and their clients | IOSU | research |
| IPC trace | Every request reaching IOSU, from which PowerPC process, with its answer | IOSU | research |
| Panic control | Panic behavior and per-process panic bits, for this boot | IOSU | proven |
| Own network channel | A connection served from IOSU that survives every PowerPC failure | IOSU | proven for PowerPC crashes (the agent's server, `app.md`) |

## Network

| Tool | Does | Where | Status |
|---|---|---|---|
| Sockets | Every open socket per process | PPC, IOSU | research |
| Traffic capture | The console's traffic as a pcap file | IOSU | research |

## Automation

| Tool | Does | Where | Status |
|---|---|---|---|
| MCP server | Every tool above for AI agents, with the same permission tiers as a person | Host | partly proven (all 13 `wiiu-debug-mcp` tools ran against the console on 2026-11-21, `build/mcp-validation/2026-11-21`; no permission tiers) |
| Scripting | Drive the console from scripts: deploy, input, wait for a log line, read memory, screenshot | Host | partly proven (`wiiu-debug` deploys, waits for a log line and reads memory; input and screenshots open) |
| Hardware tests | Run a test suite on the console and report results, for CI | Host | plausible |
| Cemu comparison | Run the same build in Cemu and on the console, and compare logs, screenshots and timing | Host | plausible |

## Building

| Tool | Does | Where | Status |
|---|---|---|---|
| RPX inspector | Sections, imports, exports and file info of an RPX or RPL, and the code size against the limit | Host | exists (`readrpl`) |
| Symbol store | Keep each build's `.elf` and resolve addresses from any process and any loaded module | Host | plausible |

## Safety

| Tool | Does | Where | Status |
|---|---|---|---|
| Permission tiers | Read, change running state, change persistent state; the last off unless a NAND backup exists | Host | plausible |
| Denylist | Refuse the commands `CLAUDE.md` names, from any shell, script or agent | Host | plausible |
| Safety net | Set reset on panic before every risky action | Host, IOSU | proven |
| Audit log | Record every action that changed the console, with who asked for it | Host | plausible |
