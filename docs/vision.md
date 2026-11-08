# Vision

What the toolkit is meant to become, as the user described it on 2026-11-08. It guides the design;
`research.md` says what is known to be possible, `tools.md` lists the tools it could offer.

## The ultimate Wii U development toolkit

A desktop application, perhaps written in Rust with [GPUI](https://www.gpui.rs/) for cross-platform
support, that connects to a console and gives low-level remote control and debugging of the whole
system. It also offers an MCP (Model Context Protocol) server, so AI agents can control and inspect the
console through the same functions. (Not to be confused with IOS-MCP, the IOSU process.)

## Deep and system-wide

It should persist as deeply as possible: kernel level, across the whole system, not inside one
program. Remote control should reach everywhere at a low level.

## Information

- **Crashes**, of every kind: CPU exceptions in a program, aborts and panics (`OSFatal`,
  `KeAppPanic`), system fatal errors with an error screen, and hard locks.
- **Memory**: heaps, MEM1, MEM2, the address spaces.
- **Threads**: every thread of every process, its state and stack.
- **Utilization**: the cores, and wherever time goes.
- **The console**: firmware, hardware, environment.

## Crash handling

- Today a `PPCHalt` crash ends everything at once. Hook the fatal paths, however possible, into the
  toolkit's own code: save the state, keep debugging alive, and show the information on screen.
- Keep the network stack running during severe crashes, so that after a hard lock or a fatal error
  with an error screen the console can still be inspected and restarted remotely.
- Restart the user side from the kernel instead of power cycling.
- Use Starbuck, the ARM processor running IOSU, which keeps running when the PowerPC stops.
