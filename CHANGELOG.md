# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added

- The command line, desktop app and MCP server build on Windows, and CI tests them there.
- After a crash, a press of EJECT restarts the console once the system has stored the crash log.
- `cafe-debug sd put`, `sd rm`, `sd mv` and `sd mkdir` change the SD card over new protocol requests
  (`WriteSd`, `RemoveSd`, `RenameSd`, `MakeSdDirectory`). `sd put` reads the uploaded file back and
  compares it.
- The desktop app's Files workspace uploads files, creates folders, and renames and deletes entries on
  the SD card, with a confirmation before a delete.
- BSP attribute `power_failure_state` (`SMC/PowerFailureState`), shown decoded in the desktop app.

## [0.2.0] - 2026-11-30

### Changed

- The README and documentation are rewritten to be shorter, with screenshots of the desktop app and
  the crash screen.
- CI checks the agent's Rust part with rustfmt, runs clippy on the workspace with warnings as
  errors, and checks the console C and C++ code with clang-format.
- The console C code follows a `.clang-format` style, and the PC code passes clippy.

### Fixed

- `cafe-debug bsp list` runs without a console address again.

## [0.1.0] - 2026-11-22

The first release.

### Added

- IOSU agent, a thread in IOS-MCP installed at every boot by a fork of MochaPayload that replaces
  Aroma's `00_mocha.rpx` setup module.
- Crash screen on the TV and the GamePad after a PowerPC crash, with the crash kind, location,
  stack trace and registers, drawn in the Spleen font.
- After a crash: TV and GamePad audio is silenced, the notification LED alternates blue and red,
  and POWER turns the console off once the system has stored the crash log.
- TCP protocol on port 7970 that keeps answering after a crash: agent info, crash report, memory
  reads and writes within fixed ranges, thread search, the console's fatal log archive, SD card
  listing and reads, BSP reads from a fixed catalog, LED control, per-core CPU idle times, restart
  and power off.
- `cafe-debug` command line tool: `info`, `regions`, `led`, `cpu`, `read`, `write`, `threads`,
  `crash`, `restart`, `archive`, `sd`, `bsp`, `launch`, `watch` and `run`.
- `cafe-debug-toolkit` desktop app with Dashboard, Launch, Terminal, Inspect, Files and History
  areas: live system and program logs with filters and shell commands, crash reports with source
  lines from an ELF, memory viewer, CPU, clock and fan state monitor, BSP readings, LED control,
  frame captures from instrumented applications, SD browser, recorded sessions and crashes, and the
  console's crash archive.
- Console controls in the desktop app: reset, power off, agent update from the bundled installer,
  and starting Wii Mode.
- `cafe-debug-mcp`, a stdio MCP server with 13 tools for AI clients.
- Built-in WIILOAD uploader and run-and-wait: upload a `.wuhb` or `.rpx`, capture its logs, wait for
  a log marker, and save the result, logs and any crash in a run folder.
- Optional `cpu-flusher` Aroma plugin that keeps the CPU readings accurate.
- A release archive for Linux x86_64, and an SD card zip.
