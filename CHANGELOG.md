# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added

- The agent shows the raw IOSU log on a black background during early boot when it recognizes minute's
  final text. It checks the buffers once IOSU has set up memory and reset the PowerPC.
  Its timeout starts after IOSU resets the timer so the first frame can draw. It stops before
  the PowerPC starts. Headless fastboot skips the screen.
- `9smoke.ipx` starts an MCP thread and writes one log line so you can check plugin loading
  before installing the full agent.
- The desktop app's **Settings** page saves the crash handler, crash screen and crash LED
  choices on the console's SD card. They take effect on the next boot.
- `crash_handler = off` in `wiiu/cafe-debug/agent.cfg` leaves PowerPC crashes to the console.
  The agent still serves the PC.
- MCP tools that let an agent see and use the running program: `screenshot` returns the TV or GamePad image,
  and `press_buttons`, `move_stick`, `touch` and `input_sequence` send GamePad input. They need the new
  optional `remote-control` Aroma plugin, which is off until it is turned on in Aroma's plugin menu.
- `cafe-debug screenshot` and `cafe-debug input` do the same from the command line.
- `cafe-debug sd pull <dir> <local dir>` copies a console directory tree, such as
  `/vol/system_slc/rights`, into a local folder. Run it again after an interruption to get the rest.
- **Force restart** in the desktop app and `cafe-debug restart --force` reset the console at once,
  without waiting for MCP (`ForceRestart` request). Writes to storage that have not finished are lost.

### Changed

- Cafe Debug now starts from `SD:/wiiu/ios_plugins/9cafe.ipx` at boot. It requires Stroopwafel.
  Restore stock Aroma on a PC before migrating from the old `00_mocha.rpx`. Both installers
  check the stock module before installing the IPX. Without Stroopwafel, stay on v0.5.0.
- The title switch log is off by default and no longer reads display registers, which may have frozen
  the console during a GPU reset. With `title_switch_log = on` in `agent.cfg`, it covers HOME's last
  picture while a new title loads and stops before the title starts. Root's boot logo stays.
  Crash screens check that the PowerPC is stopped before drawing.

### Fixed

- The log screen and its PC preview keep the newest text of entries longer than 255 characters.
- The agent installer checks the boot files again after downloading the update, in case
  the stock module or the set of plugins changed while waiting for confirmation.
- If another writer changes a plugin during installation, the installer now preserves the
  displaced file and stops. A failed final read leaves the unverified copy for recovery.
- After a crash, POWER and EJECT pressed within one poll now follow the order in the
  system log. The agent refuses a conflicting PC request once a button has been selected.
- If Wii Mode cannot start, the launcher now asks to return to the Wii U Menu.
- The LED worker retries a late BSP service and skips LED requests when the IOSU
  fault monitor has seen BSP stop, so it can keep checking the screen thread.
- The agent receives a complete write request before opening a file. Settings saves now
  stage the replacement and recover the previous settings after an interrupted rename.
  The CLI and desktop app verify uploads on the card before replacing existing files.
- A PC that vanished without closing its socket no longer blocks reconnects. The agent
  still lets an idle client wait for crash events and drops a stalled partial request after five seconds.
- The agent can close sockets even when the shared heap is full. Opening the socket
  service with handle zero now works.
- A screenshot that the graphics thread has started can no longer keep the remote control
  server waiting indefinitely as a program exits.
- The optional Aroma plugin installer stops on a read error. It stages and checks the new
  file before moving the old one and keeps a verified backup for recovery.
- Restart and Power off now report a refusal from a running console. They leave active
  programs’ power holds in place and only force shutdown during crash recovery.
- The crash screen now shows the source of an `OSPanic` even when the previous log entry ran
  straight into the panic's timestamp, as happened on a Wii U Menu assertion.
- Crash reports no longer use nearby system messages such as `ProcUI:` as the panic message.
  Both the crash screen and the PC check the full timestamp against the one-second cutoff.
- When the system log contains several crashes, PC reports keep the latest crash separate
  from earlier contexts and messages. Log lines quoting MCP no longer change its time or count.
- PC crash reports match a fault to the core that printed the context and skip stale causes,
  system messages and stack rows when the cause is missing.
- The PC keeps the kernel's wording for a fault cut off before the address, instead of
  reporting address zero. Quoted fault text no longer triggers a memory or instruction fault.
- When another print interrupts the crash address, PC reports no longer name the interrupting
  message or the next timestamped entry as the crashed program.
- A print beginning with a hex digit, such as `FS:`, can no longer extend the PC report's
  32-bit crash address.
- Both parsers ignore file system and input manager messages before a panic. PC reports also
  skip register dumps and quoted faults and retain a cause interrupted by an `INFO:` line.

## [0.5.0] - 2026-12-26

### Added

- `cafe-debug bsp drh reset`, `hold` and `release` drive the reset line of the DRH, the console's
  GamePad radio, through BSP's `CCRH/Reset` (`ResetDrh` request). The agent refuses the DRH's
  firmware-update mode.
- `cafe-debug bsp fan 0|1` sets `GPIO/FanSpeed`, the fan control `bsp read fan_mode` reports
  (`SetFanMode` request). Which value is fast is not established yet.
- `bsp read` reads `rtc_sram` (`RTC/RTC_SRAM`), `system_error` (`SMC/SystemError`) and
  `drh_reset_support` (`CCRH/Summary`). The desktop app and the MCP server list them too.
- `bsp read` reads the RTC's power-on and power-off timers and their flags (`wake_timer`,
  `wake_timer_enabled`, `woke_by_timer`, `off_timer`, `off_timer_enabled`) and the memory
  controller's performance counters (`ddr_counters`, `ddrperf/ctr_val`).
- The desktop app's Settings opens from the console picker, before connecting to a console, with its
  **Settings** button or Ctrl+,.
- The console picker has a **Back** button, also Esc, when opened from the app: it reconnects to the
  console it left, or returns to the app if that console was disconnected.
- `iosu_fault_screen = on` in `agent.cfg` shows a crash screen on the TV and the GamePad when a process
  of IOSU itself faults or calls `IOS_Panic`, where the console otherwise restarts, or freezes with
  Stroopwafel. The program stops, and the screen has the process, thread, registers and the panic's
  message. With Stroopwafel, panics of the IOSU kernel restart the console again too. Off by default;
  see [what it cannot show](docs/install.md#iosu-fault-screen).
- The crash screen shows `pc`, `lr`, `ctr`, `cr` and `msr` above `r0` to `r31`.

### Changed

- Desktop app controls follow the UI self-review checklist: Off/On settings are two-segment switches,
  panel and mode buttons look pressed while on, selected list rows keep an outline, every panel and card
  has the same edge and shadow, text fields match the button height, and dimmed buttons no longer react
  to the pointer. Connect is the Dashboard's main action while disconnected, Monitor has one main action,
  and the reset dialog eases in like the other dialogs.
- Desktop app controls have a hard lower edge instead of a blurred shadow, dimmed buttons sit flat,
  secondary text and panel edges are darker, the dotted backdrop is fainter and large values use a medium
  weight.
- Small text in the desktop app is sharper: it raises GPUI's text contrast to 2.5, and
  `ZED_FONTS_GRAYSCALE_ENHANCED_CONTRAST` still overrides it.
- Settings has a Text size choice, Standard, Large or Larger, for body text, labels and descriptions.
  Large, the new default, is 1 px larger than before.
- Settings opened from the console picker is the same page as in the app, with **Back** where **Home**
  sits, and spans the window in both.
- Off/On switches in Settings slide their thumb to the new side instead of snapping.
- **Fetch archive** stays on the History archive page as its main action, dimmed while disconnected
  or fetching.
- Memory's results, such as a find or a saved snapshot, no longer show in the error colour.
- Run results' artifact tabs and the Terminal's time column switch with segmented controls.
- The Files size and action columns line up with their headers.
- Page and view titles use one size per level.
- The LED lamps show each lit colour in its own slice, blinking colours faded, and an unread value
  as a hollow face.
- Opening panels, the console menu, notices and the compact list and detail views ease in, and
  dialog backdrops fade in with their dialogs; Animations off skips them. Memory's More tools button
  looks pressed while its tools are open.
- Home, Settings, the console button while its menu is open, and other pressed buttons keep their
  pressed look under the pointer, and the selected dock area is filled with an accent label.
- The reset and power dialogs give their action and Cancel the same size, since Enter cancels.
- Settings and the console picker show a scrollbar when their content is taller than the window.
- Memory bytes react to the pointer, the inspected byte is filled with the accent, and find matches
  are tinted instead of sharing the address colour.
- The CPU and zone chart colours no longer follow the accent, so Core 0 and Core 1 stay apart with a
  blue accent.
- Selecting a frame bar dims the others instead of drawing a thin border over the selected bar's
  colour.
- The crash screen takes about a fifth of the processor work to draw.
- After a crash of a program, POWER and EJECT ask IOSU to finish writing to storage before the console turns off
  or restarts. If that has not worked after 15 seconds, or IOSU itself has faulted, the
  console is cut off as before.
- The crash screen is white on black in the console's own font, like the console's error screens. The kind of
  crash, its cause and its place are together at the top, the program and what POWER and EJECT do at the bottom.
  Without that font it uses a small built-in one, enlarged.
- The crash screen is drawn once. It was drawn again a few seconds later, when IOSU logged its count of
  crashes, although the count is only in the PC's crash report.
- Desktop app messages say what happened or what to do without the app describing itself in the third
  person, and the design guide has a Writing section for interface text.
- The command line's help and messages, the MCP tool descriptions and the docs use plainer prose.

### Removed

- `cafe-debug display trace` and its `DisplayTrace` request. It recorded the display controllers during a title
  switch, to find out where root draws its splash. Removing it frees 9 KB of the agent's 128 KB.

### Fixed

- `cafe-debug restart` and the desktop app's restart and power off let IOSU finish writing to storage first. They
  cut the console off at once, so each restart also left a false crash in the console's log archive.
- The desktop app opened History on Sessions when it was last closed on Crashes or Console archive,
  while the page switch showed the saved page.
- `scripts/build-mochapayload.sh` builds on Linux distributions whose programs load through `/lib64`,
  such as Arch, when `bwrap` is installed.
- The crash screen, the PC's crash report and the title switch's log screen keep the log written before
  MCP's 256 KiB log buffer started over. A crash soon after that lost most of its log.
- The crash screen skips a display that is off or has no usable buffer, instead of drawing to whatever
  address its registers hold.
- The TV and the GamePad no longer show scrambled pixels while the crash screen is drawn. They go black for that
  moment and then show it together.

## [0.4.1] - 2026-12-05

### Fixed

- A crash report for an `OSPanic` with no message of its own, such as a sead assertion in the Wii U
  Menu, showed whatever line was logged before it, even from long before the crash. The line above
  the panic is now its message only when it was logged within a second of it, as wut's
  `Abort called.` is. Otherwise the crash screen and `cafe-debug crash` name the panic's file and
  line, like `OSPanic in seadAssertCafe.cpp at line 23`.

## [0.4.0] - 2026-12-02

### Added

- `wiiu/cafe-debug/agent.cfg` on the SD card turns off the agent's crash screen, crash LED or system log
  during title switches (`crash_screen`, `crash_led`, `title_switch_log`). Without it, all three stay
  on. `LedStatus` reports state 4 when the crash LED is off.

- `cafe-debug-<version>-agent-installer.wuhb`, also in the SD card zip under `wiiu/apps/`: run on the
  console, it downloads `00_mocha.rpx` from the latest stable release over HTTPS, checks it against
  `SHA256SUMS`, backs up the installed module, installs the new one and restarts the console.
- Releases attach `cafe-debug-<version>-00_mocha.rpx` on its own.
- Releases include `cafe-debug-<version>-windows-x86_64.zip` with the PC programs for Windows. The
  desktop app opens without a console window there.
- A dark theme for the desktop app. Settings chooses Light, Dark or System, which follows the
  desktop.
- An accent colour picker in the desktop app's Settings, with eight colours in place of the default
  cyan.

### Changed

- The desktop app rounds its corners consistently: buttons, fields and segment tabs are pills, rows and
  boxes inside panels use a smaller radius than the panels around them, and dialogs share one radius.

## [0.3.0] - 2026-11-30

### Added

- The command line, desktop app and MCP server build on Windows x86_64 from source, and CI runs
  clippy and the tests there. Settings and data default to `%APPDATA%\cafe-debug` and
  `%LOCALAPPDATA%\cafe-debug` on Windows. Release archives are still Linux only.
- After a crash, a press of EJECT restarts the console once the system has stored the crash log.
- While Cafe OS switches titles, the TV and the GamePad show the newest system log lines in place of
  the loading splash.
- `cafe-debug sd put`, `sd rm`, `sd mv` and `sd mkdir` change the SD card over new protocol requests
  (`WriteSd`, `RemoveSd`, `RenameSd`, `MakeSdDirectory`). `sd put` reads the uploaded file back and
  compares it. Only paths below `/vol/external01` can be changed.
- The desktop app's Files area uploads files, creates folders, and renames and deletes entries on
  the SD card, with a confirmation before a delete.
- `cafe-debug display trace [arm]` records the TV's and the GamePad's display controller registers
  through the next title switch, with the system log line before each change.
- BSP attribute `power_failure_state` (`SMC/PowerFailureState`), shown decoded in the desktop app.

### Changed

- Memory writes may also target root's splash buffers for the TV and the GamePad.
- The command FIFO (`commands.fifo`) and the external uploader's process group cleanup are Unix
  only. On Windows, `run --wiiload PATH` stops only the uploader process itself.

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
