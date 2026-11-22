# Desktop app

`cafe-debug-toolkit` (window title "Cafe Debug") is the desktop app. It connects to the agent on one
console, records everything the console logs, and shows crashes, memory, storage, hardware readings and
run results. It is built on [GPUI](https://www.gpui.rs/). [design.md](design.md) describes its look.

## Connecting

The app opens with a console picker. Enter a host or `host:port` (port 7970 by default), or pick one of
the last eight consoles you connected to, and choose Connect. `$WIIU_CONSOLE` fills in the address when
it is set. There is no built-in address. The rest of the app needs a connection; it has no offline mode.

While it connects, a dialog with a loading ring retries every 2 seconds until the agent answers.
Escape, Enter, Space or Choose another console returns to the picker. The dialog closes when the agent
connects and opens again when the connection is lost.

The header shows the connection as a colored dot (green connected, amber connecting, red crashed,
gray disconnected), the state and the address. Clicking it opens a menu to switch to a recent console,
change console, disconnect or open the Dashboard. Change console releases the log ports.

On each connection the app reads the agent's name and the last crash, asks for the readable memory
ranges, and then polls the crash LED state every 2 seconds. Older agents can refuse the optional
requests without losing the connection. The agent serves one client at a time, so close the app's
connection before you use the [command line](cli.md) or the [MCP server](mcp.md) on the same console.

## Navigation

Home shows six areas in a grid. A labeled dock keeps them in reach from every workspace.

| Area | Shortcut | Subviews |
|---|---|---|
| Dashboard | Ctrl+1 | |
| Launch | Ctrl+2 | New run, Run results |
| Terminal | Ctrl+3 | |
| Inspect | Ctrl+4 | Memory, Monitor |
| Files | Ctrl+5 | |
| History | Ctrl+6 | Crash report, Crashes, Sessions, Console archive |

On macOS, Cmd works in place of Ctrl. Escape returns to Home. Ctrl+Tab and Ctrl+Shift+Tab cycle the
subviews of the current area, and each area remembers its last subview. Ctrl+, opens Settings.

## Dashboard

Dashboard shows four panels, in two columns that stack in a narrow window:

- Console: the address, connection state, Change console and Connect or Disconnect.
- Console controls: Reset console, Power off, Start Wii Mode and Update agent. Each asks for a
  confirmation that names the console.
- Agent details: the agent's protocol version, crashes this boot, the console's lifetime crash count
  when known, and the crash LED state with its verified changes.
- Capture activity: whether the system log is being received, received lines, warnings and errors.

### Reset and power off

Reset console restarts the console through the agent and shows "Resetting the console" until the agent
answers again. Power off turns the console off from IOSU. It does not ask Cafe OS applications to save
or exit, and it is offered only by agents that support it. After an acknowledged power-off the app stops
reconnecting.

### Updating the agent

The app compares the agent's build ID with the update package that ships with it
(`agent-update/manifest.json` and `agent-update/toolkit-install.wuhb` next to the executable, or
`$WIIU_AGENT_UPDATE_DIR`). The Dashboard says whether the agent matches the package, is a different
build, is an older agent without a build ID, or is unknown. Build IDs are source fingerprints, so the
app says "different", not "older" or "newer". It offers an update only for a different or an older
agent, never for an unknown one. The app does not download anything.

Update agent then:

1. Checks the installer's SHA-256 against the manifest and copies it into the data folder for this run.
2. Uploads the installer through Aroma's WIILOAD receiver to the connected console, even if the address
   field was edited since.
3. Shows the installer's progress. The installer backs up the Aroma setup module on the SD card,
   verifies the backup, replaces the module, verifies the new bytes, prints a completion line with the
   build ID, and returns to the Wii U Menu without resetting.
4. On the completion line, reconnects and resets the console to start the new agent. Only a matching
   build reported after that reset closes the dialog. If the build still differs, a notice asks for
   another reset or a retry.

If the completion line never arrives, the dialog closes, Launch opens with the installer's run result,
and no reset is sent. Once the installer runs, closing the app cannot stop it. Until completion is
confirmed, the app keeps power controls blocked, also across restarts. Check the console, then confirm
that the installer has finished to unlock them. If that state cannot be saved, the upload does not
start.

### Wii Mode

Start Wii Mode uploads `vwii-launch.wuhb` (`wii-mode/` next to the executable, or `$WIIU_WII_MODE_DIR`)
through the built-in uploader and waits up to 30 seconds for its line `vwii-launch: launching`. The
launcher checks the screen state and asks the system to start the vWii System Menu; it never changes the
screen settings. When the check fails, for example without a TV, the line never comes and Launch opens
with the run and its log. The agent does not run in Wii Mode, so the app stays disconnected afterwards.
The button needs the launcher and an idle app.

## Launch

New run sends a `.wuhb` or `.rpx` to Aroma's WIILOAD receiver with the same engine as the
[command line](cli.md#run).

- Launch only uploads the program and returns. WIILOAD gives no acknowledgment, so the app cannot tell
  whether the program started. The timeout is at most 600 seconds.
- Run and wait also records the logs and waits for the success marker, a literal text in the program's
  log, and then for the capture-after-match time without a crash. It saves a result folder in a new
  timestamped folder under the results folder (default `<data>/runs`). The timeout is 1 to 86400 seconds.

Run options hold the timeout, the capture time after the match, the results folder and the uploader:
`builtin` (or empty) for the built-in uploader, or the path to an uploader program. The program ELF
chosen in Crash report is used for source lines in a saved crash.

Before a run, the app stops its log receiver and closes its agent connection, because the runner needs
both. Connection, restart and inspection controls stay unavailable while the run owns the console. The
status panel shows the stage, the matched line and the result; Open results shows it in Run results.
The app stays disconnected after the run; choose Connect to resume.

Cancel stops the host-side capture and the uploader and saves a `cancelled` result. It does not stop the
program on the console. Closing the app also cancels and waits for cleanup. The engine refuses to upload
when the agent reports a crash.

Run results reads a saved result folder, or up to 500 result folders directly inside a chosen folder,
from both the app and the command line. It filters by outcome, searches, and shows the system log,
program log, uploader output and crash files. Result JSON is limited to 1 MiB and each shown file to
512 KiB. Open crash shows a saved crash in Crash report.

## Terminal

Terminal shows the console's system log and the program log as one list ([Logs](#logs)). It has search,
a toggle for detailed filters (origin, level, subsystem), Copy matching, Clear (only the lines on screen;
recorded sessions keep them), Jump to latest and Jump to last crash. A crash report is one row with its
title; Open crash report opens it. Repeated lines collapse into one row with a count.

The command field sends a line to the console's shell over the system log connection. A command is at
most 253 bytes, without line breaks, and the reply arrives in the system log. The status word at the
right says whether the log is being received.

The log receiver needs TCP 7965 and UDP 4405 on the PC. When another program holds them, Dashboard
shows the error under Capture activity; the app does not share the ports.

## Inspect

### Memory

Read an IOSU address range of up to `0x10000` bytes that the agent allows, and page through it.
Addresses are physical IOSU addresses ([protocol.md](protocol.md#memory-access)). More tools has:

- Find hex bytes (byte pairs) or text (literal UTF-8).
- Click a byte to see the values starting there as 8, 16 and 32-bit integers, signed and unsigned, and
  32 and 64-bit floats, in big-endian (the default) or little-endian.
- Save snapshot, then read again to see changed bytes.
- Copy hex, and Export binary to a new file.
- Saved addresses: up to 32 entries with a label, address and size. Selecting one fills in the fields;
  Read fetches the bytes.

### Monitor

Monitor samples the console only while it is on screen.

- System CPU: the busy share of each PowerPC core, from the agent's `CpuTimes`, once a second for a
  60-second graph. It is whole-core time outside the idle loop, so it includes the system menu, other
  processes and the kernel. Readings can be stale under a light application unless the optional
  `cpu-flusher` plugin is installed ([install.md](install.md)). A reading that cannot be right restarts the
  measurement instead of drawing a value.
- Hardware: the system bus clock reference and the fan control states from BSP, every 2 seconds, in a
  graph that grows from 10 seconds to 2 minutes. Show all values lists all 19 BSP readings with their raw
  values or errors. Fan RPM and temperatures are not available.
- Notification LED: the current byte drawn as a lamp, and Set LED with Off, On or Blink for blue, red and
  orange, kept for 1 second, 5 seconds or until Restore original.
- Frame captures: performance data from an instrumented application, described below.

### Frame captures

While Monitor is open and no capture is loaded, the app subscribes to UDP 7971 on the console once a
second and starts recording when an instrumented application sends frames. Stop capture freezes the
retained frames (the latest 600, and up to 60 seconds of resource samples); Save capture writes them as
JSON. Open capture loads a saved file, View demo loads generated data with a visible label, and Close
capture returns to listening. If frames stop for five seconds, recording stops with an error and keeps
what it has. Cafe Debug does not yet ship a library that sends these frames, and the UDP packet format
is not documented yet, so live capture works only with applications already built to send it.

A capture shows an overview with CPU, MEM1 and MEM2 graphs, frame statistics and recent frame times;
Frames with a selectable timeline and thread lanes; Zones, named spans ranked by total time; and Threads.
Frame budgets of 30 or 60 fps can be compared. Zone times include nested spans and waits, so they are
not CPU time.

A capture file is JSON, at most 8 MiB, with up to 5,000 frames, 20,000 zones, 256 threads and 5,000
resource samples:

```json
{
  "schema": 1,
  "program": "Synthetic example",
  "tick_hz": 1000000,
  "dropped_events": 0,
  "threads": [{"id": 1, "name": "Main"}],
  "frames": [{"id": 0, "start": 0, "end": 20000}],
  "zones": [
    {"thread_id": 1, "name": "Update", "start": 0, "end": 10000},
    {"thread_id": 1, "name": "Physics", "start": 2000, "end": 5000}
  ]
}
```

Times are in source ticks at `tick_hz`. Frames are ordered and do not overlap; zones must name a listed
thread and lie within the frames. Optional `resources` entries have `at` (ticks), `cpu_percent` (three
values or null) and the byte counts `mem1_used`, `mem1_total`, `mem2_used` and `mem2_total`. A nonzero
`dropped_events` shows an incompleteness warning.

## Files

Files browses console storage read-only: SD card, Internal storage (MLC), USB storage, System files,
System storage (SLC) and Wii storage ([protocol.md](protocol.md#storage)). Older agents open only the SD
card. Folders load 16 entries per page with Load more. Download saves a file on the PC in chunks of up to
64 KiB, checks that the size stays the same, refuses to overwrite a local file, and keeps a partial file
when it fails. Cancel download is checked between chunks. Uploading, renaming and deleting are not
available.

## History

- Crash report: the live crash laid out like the console's crash screen, with source lines from the
  program ELF you choose. Open crash log opens a saved raw crash log (UTF-8, at most 1 MiB, containing
  "COS encountered unrecoverable error"). Copy and Export save the readable report or the raw text. A
  recorded crash shows a line naming where it came from, with Back to live.
- Crashes: every recorded crash with its time, program and title, with a filter per program.
- Sessions: one entry per console boot with its duration, programs and crashes. Open log shows the
  session's lines read-only in Terminal.
- Console archive: the console's own fatal log archive. Fetch archive copies it while connected and
  reports how many files changed. The console keeps only its last 100 crashes.

## Settings

Settings has interface sounds on or off, animations on or off, and Import font and sounds. Its Folders
panel sets where new run results are saved and which folder Run results browses, and opens the recorded
sessions folder. Preferences are saved in
`$XDG_CONFIG_HOME/cafe-debug/toolkit.json` (default `~/.config/cafe-debug/toolkit.json`). They keep the
recent consoles, the program ELF, the last area, the run settings, saved memory addresses and the
pending agent installation state.

### Font and sounds

The app bundles Geist and Geist Mono. It does not ship console fonts or sounds. You can supply your own
copies:

- `CafeStd.ttf`, used as the interface font after a restart. If it registers several families,
  `WIIU_UI_FONT_FAMILY` picks one.
- Menu sounds as WAV files: `SE_CMN_SELECT_DPD.wav` (navigate), `SE_CMN_DECIDE_2.wav` (confirm),
  `SE_CMN_CANCEL_2.wav` (back), `SE_MEN_CUBE_APPEAR.wav` (startup), `SE_MEN_DIALOG_PRESENT.wav` (dialog),
  `SE_CMN_FINISH_2.wav` (connected) and `SE_CMN_WAITING.wav` (loops while connecting). `navigate.wav`,
  `confirm.wav`, `back.wav` and `startup.wav` also work.

Import font and sounds copies these files from a folder into `<data>/system-ui`. It checks sizes and
the TTF or WAV structure, skips identical files and refuses to replace different ones. The app also
looks in `$WIIU_UI_ASSETS` first. Missing short cues use quiet generated tones; a missing waiting sound
stays silent.

## Data folders

`<data>` is `$XDG_DATA_HOME/cafe-debug`, by default `~/.local/share/cafe-debug`. The same paths are used
on macOS. Folders named `wiiu-debug` from before the rename are moved to `cafe-debug` once, for both the
data and the config folder.

| Folder | Contents |
|---|---|
| `sessions/` | One folder per console boot ([Sessions](#sessions)) |
| `archive/<console>/` | The fetched fatal log archive, as the console stores it |
| `logs/<console>/` | `aroma.log`, `game.log` and `commands.fifo` from the log receiver |
| `runs/` | Default folder for run results |
| `agent-updates/`, `wii-mode/` | Run results of agent updates and Wii Mode launches |
| `agent-installers/` | Verified copies of the installer, one per update |
| `system-ui/` | Imported font and sounds |
| `ui-audio-cache/` | Generated fallback sounds |

`<console>` is the address with characters other than letters, digits, `.` and `-` replaced by `_`.

## Environment variables

| Variable | Used by | Meaning |
|---|---|---|
| `WIIU_CONSOLE` | app, CLI, MCP server | Console address. The app uses it to fill in the picker |
| `WIIU_AGENT_UPDATE_DIR` | app | Folder with `manifest.json` and `toolkit-install.wuhb`, instead of `agent-update/` next to the executable |
| `WIIU_WII_MODE_DIR` | app | Folder with `vwii-launch.wuhb`, instead of `wii-mode/` next to the executable |
| `WIIU_UI_ASSETS` | app | Folder searched first for `CafeStd.ttf` and the sounds |
| `WIIU_UI_FONT_FAMILY` | app | Font family to use from `CafeStd.ttf` |
| `XDG_DATA_HOME`, `XDG_CONFIG_HOME` | app | Base folders for data and settings |

A build run from the source tree also finds the packages in `build/agent-update` and `build/vwii-launch`
of the checkout, and sounds in `build/system-sounds/wiiu-menu/named`.

## Reference

### Logs

The console's log arrives in two streams:

- The system log: while no console is connected, the app sends a beacon to UDP 4445 of the console every
  0.5 seconds, and the console connects to TCP 7965. Only the selected console's address is accepted.
- The program log: lines programs send to UDP 4405, for example with `WHBLogUdpInit`.

Each line is parsed into its receive time, wall time, console uptime, origin, subsystem, level and text:

- A PowerPC line starts with its uptime written `00;00;57;992: `, an IOSU line with `00:00:58:350: `.
  Several lines can arrive without a newline between them; a line is cut where the next prefix starts. A
  line without a prefix belongs to the origin of the line before it.
- Origins are PowerPC, IOSU, an Aroma module, the program (UDP log) and the toolkit's own notes. An Aroma
  module line looks like `[(M)name][file] function@L0012: ## INFO## text`; the name is the origin and the
  file the subsystem.
- The subsystem is the word before a colon (`MCP:`, `FSA:`) or before `()` (`VPADInit()`), starting with
  a capital letter, up to 20 characters.
- The level is error for `##ERROR##`, `Error:`, a crash cause line or `unrecoverable error`, and warning
  for `##WARN ##`, `WARNING` or `Warning:`; otherwise red ANSI color marks an error and yellow a warning.
- Wall time is the uptime plus the lowest (receive time minus uptime) seen since the console's clock
  started. A clock starts over when the uptime drops by more than 5 seconds.

The list keeps the last 100,000 lines. Consecutive lines that differ only in numbers form one entry with
a count. A crash report forms one entry, from the crash cause line (or MCP's "COS encountered
unrecoverable error") to MCP's lifetime count line, at most 400 lines.

### Sessions

The app records every line it receives into `<data>/sessions/`, one folder per console boot, named after
its start time (`2026-11-08_21-18-01`, with `-2`, `-3` for two in one second):

| File | Holds |
|---|---|
| `syslog.log`, `program.log` | One row per line received: an ISO 8601 local time to the millisecond, a space, and the line as received. The receiver's notes are rows too, written `==== text ====` |
| `crashes/<n>.txt` | The raw text of crash `n` of the session, from 1: the agent's report when the app has it, else the crash block of the log |
| `crashes/<n>.json` | `n`, `time`, `title`, `detail`, `program`, `lifetime_number` and `agent_number` |
| `session.json` | `start`, `end`, `console`, `last_uptime_ms`, `programs` (name and time) and `crashes` |

A session starts with the first line, and again when the IOSU uptime goes back by more than 5 seconds.
After a reconnection, lines continue the last session when the uptime has grown by the time since its
last line (within 90 seconds), so a restarted app continues the same boot. A PowerPC restart alone does
not start a session. The agent's crash report is matched to the crash in the log by MCP's count, or by
title, program and a time within 2 minutes.

The console archive view reads `meta.bin` for the lifetime count; `<count % 100>.log` is the newest file,
and each file before it in the ring is one lower. The boot time is the first line of each log, read as
local time of the PC, and the crash time is the boot plus the crash's uptime.

### Crash reports

The crash report is parsed from the system log text before and around MCP's "COS encountered
unrecoverable error", with the same rules the console's crash screen uses (`crates/report`,
`console/agent/render.c`):

- Kind: invalid memory access, illegal instruction, abort (`OSPanic`, with the line above as the
  message), another exception with a thread context, or a fatal error without one.
- Detail: for example `Address 0x000003a4 (null + 0x3a4)` for addresses below `0x10000`.
- Frames: SRR0 first, then the stack trace. A frame whose module is empty, `<unknown>` or ends in `.rpl`
  is a system frame. The program is the module of SRR0 or of the first program frame.
- Names are demangled (Itanium and CodeWarrior). With a program ELF, frames of the program get source
  files and lines.
