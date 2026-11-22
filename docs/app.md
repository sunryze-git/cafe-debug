# The toolkit application

The desktop side of the toolkit (`vision.md`), and the protocol between it and the agent in IOSU.
`tools.md` lists what it could grow into; this file describes what exists.

## Parts

| Part | Where | Does |
|---|---|---|
| Agent | `agent/`, IOS-MCP | The crash screen, and a TCP server that keeps answering after a PowerPC crash |
| `protocol` | `app/protocol` | Frames, messages and a blocking client, shared by everything on the PC |
| `report` | `app/report` | The crash text parsed into a `Report` (same rules and wording as the crash screen), the demangler, and source lines from a program's ELF (`report::symbols`) |
| `logs` | `app/logs` | The console's log lines parsed and grouped, filters, and the receiver that writes the two log files (`Logs`) |
| `history` | `app/history` | The recorder that writes what the receiver gets into sessions, and the store that reads them back (`History`) |
| `runner` | `app/runner` | Shared upload, log capture, marker/settle handling and host cancellation |
| `wiiu-debug` | `app/cli` | Command line: `info`, `regions`, `led`, `cpu`, `read`, `write`, `threads`, `crash`, `restart`, `archive`, `sd`, `watch`, `run` |
| `wiiu-debug-mcp` | `app/mcp` | Stdio MCP server for AI clients, including run-and-wait and SD access |
| `toolkit` | `app/toolkit` | The GPUI desktop application, binary `wiiu-debug-toolkit` |

Everything on the PC builds with `cargo` inside `nix develop ~/flake#wiiu`.

## Desktop workspace

The native GPUI app opens to console selection. Enter an address or select one of the last eight
successfully connected consoles. Once connected, the Wii U styled Home grid offers six areas:
Dashboard, Launch, Terminal, Inspect, Files and History. The labeled dock stays available in every workspace. Escape or Home
returns to the grid; Ctrl+1 through Ctrl+6 select the six areas. Launch groups New run and Run
results. Inspect groups Memory and Monitor. History groups Crash report, Crashes, Sessions and
Console archive. Ctrl+Tab and Ctrl+Shift+Tab cycle the subviews; returning to an area restores its
last subview. Workspaces saved under the earlier names (Console, Logs, Hardware, Performance) open
their new place.

Each area keeps its main task visible. Dashboard always shows the console's connection, console
controls, agent details and capture activity. New run starts with a program and success marker;
run options hold timing, output folder and uploader settings. Terminal keeps search, copy and the
command field visible, with detailed filters behind a toggle. Memory and Crash report disclose
their secondary tools separately. Run results and History switch from side-by-side lists and
details to list-first navigation at compact widths, with a back button in the detail view.

Settings (Ctrl+,) contains sound, motion, font/sound import, and output/results folder preferences.
The [design guide](design.md) covers local system assets and the remaining differences from the
console interface. The header shows the connection state as a colored dot, the state and the
console address. Clicking it opens a menu that switches to a recently connected console, changes
console, disconnects or opens the Dashboard. Dashboard has the same Change console and Disconnect
controls.

Connection attempts open a Wii U styled dialog with a loading ring and retry until successful.
The workspace requires a connection; there is no offline action. Escape, Enter, Space or Choose
another console returns to console selection. The dialog closes when the agent connects and opens
again if that connection is lost. Reduced motion uses a static indicator.

The same dialog shows console operations in place of a Launch run: Reset console ("Resetting the
console" until the agent answers again), Update agent and Start Wii Mode. While an installer or
launcher runs, the dialog has no way out, because closing it cannot stop the program on the console.

The desktop loads named WAVs from `build/system-sounds/wiiu-menu/named/` in this checkout.
`WIIU_UI_ASSETS` and the app's `system-ui` data directory also accept the named files. The
asset importer copies the selected navigation, confirmation, cancel, startup, dialog, finish,
and waiting sounds. `SE_CMN_WAITING.wav` repeats during connection attempts and stops on
connection, console selection, mute, or normal app shutdown. One native audio output stays active for
the whole app session, including idle periods and mute. Effects mix concurrently so a new cue
does not cut off an earlier one. Missing short cues use generated tones;
a missing waiting file stays silent. Original sounds remain local and are not bundled in the app.

| View | Controls and data |
|---|---|
| Dashboard | Connection controls, console controls, agent version, crash count, crash LED diagnostics and capture summary |
| Terminal | Search, severity and origin filters, copy filtered lines, clear the visible buffer, follow the latest entry, inspect grouped crashes and send console commands |
| History / Crash report | Stack, registers and source locations from the selected ELF; import a raw crash log, copy or save the readable report or raw crash text |
| Inspect / Memory | Range presets, saved addresses, bounded page reads, hex/text search, typed byte inspection, snapshot comparisons, copy hex and export binary |
| History / Crashes, Sessions, Console archive | Recorded crashes and sessions, plus the console's fatal log archive |
| Launch / Run results | Browse saved bundles, filter outcomes including cancellation, inspect logs and uploader output, and open saved crashes |
| Launch | Choose a WUHB/RPX and launch it, or run with a log marker and save a capture bundle |
| Files | Browse SD folders, load directory pages and download files through the agent |
| Inspect / Monitor | Live per-core CPU, clock and fan-state graphs, named BSP readings, notification-LED control, and frame captures with budget comparisons, named zones and thread lanes; optional synthetic demo |

Console connects to the selected `host` or `host:port`. Change console returns to selection and
releases the log receiver's ports. Connection loss keeps retrying. Test runs temporarily take over
the connection and log ports, then the desktop reconnects. Restart has a separate confirmation.
The app requests memory permissions on connection and polls crash LED diagnostics every two seconds.
Older agents can reject these optional diagnostics without losing their connection.

Preferences are stored in `$XDG_CONFIG_HOME/wiiu-debug/toolkit.json`, defaulting to
`~/.config/wiiu-debug/toolkit.json`. They retain recent consoles, ELF, active view and run directory.
Startup always shows console selection. Launch fields and saved memory addresses are retained too. `WIIU_CONSOLE` overrides the saved console. ELF and run paths can be typed or
selected with native file dialogs. Text fields support selection, clipboard shortcuts and Unicode edits.

Desktop capture uses `logs::capture` and stores per-console files under the toolkit's data directory.
A busy log port is reported in Console. It does not silently follow another receiver's files.
Commands are available while the system log TCP connection is active. They are queued without
blocking the UI, reject embedded line breaks and are limited to 253 bytes.

Run results load from a selected bundle or up to 500 immediate child folders of a selected directory.
Result JSON is limited to 1 MiB and displayed artifacts to 512 KiB, with a truncation notice. Only recognized artifact
names inside the bundle are read. Scanning and artifact reads run off the UI thread. The run browser
reads saved results from both the desktop launcher and CLI runner.

### Desktop runs

Run and wait uses the same `runner::execute` engine as the CLI. Select a program and enter a literal
program-log marker, timeout and settle interval. The selected Program ELF is used for saved crash
symbolization. Each run creates a new child directory under the chosen results folder.

Before execution, the desktop stops its log receiver and waits for the agent connection to acknowledge
that it has paused. Connection, restart and inspection requests stay unavailable while the run owns
the console connection. The capture status shows progress, the latest matched line and the result.
Open results displays the bundle in Run results. The desktop stays disconnected after completion;
Connect resumes ordinary inspection.

Cancel stops the host capture and uploader process group and saves a `cancelled` result. It does not
stop or restart the program already running on the console. Closing the desktop also requests host
cancellation and waits for runner cleanup. DNS waiting is cancellable, although the operating system's
resolver thread can finish later. The engine refuses to upload when the agent reports an existing crash.

### Memory values and saved addresses

Click a byte to interpret the available bytes starting there as unsigned/signed 8-, 16- and 32-bit
integers, or 32- and 64-bit floating-point values. Big endian is the default; Little endian changes
interpretation without reading more memory. Values that need bytes beyond the current dump are omitted.
Hex search accepts byte pairs. Text search matches literal UTF-8 bytes.

Save address retains a label, IOSU address and size, up to 32 entries. Selecting one fills the fields;
Read performs the request. Saved addresses remain subject to the connected agent's permission table.
They do not establish that a mapping is accessible or that captured values are coherent across cores.

### Opening crash files

Open crash log accepts a regular UTF-8 raw Wii U crash log up to 1 MiB, such as a saved `crash.txt`.
The log must contain the unrecoverable-error marker. It opens as a recorded report with its filename,
using the selected ELF for source locations. Back to live restores the live report. Readable report
exports are intended for reading and are not raw import files.

## Performance captures

Inspect → Monitor opens saved captures in a task-manager-style view; Close capture returns to the
live monitor. Overview shows three per-core CPU history graphs, MEM1 and MEM2 memory graphs, frame
statistics and recent frame times. CPU & memory opens the resource graphs on their own.
Frames lets you page through the capture and select a frame;
Zones ranks named spans by total elapsed time; Threads shows recorded thread totals. Thread lanes
show spans intersecting the selected frame. Choose a 30 or 60 fps frame budget for comparison.
Zone totals include nested spans and waits, so they are not CPU utilization or exclusive CPU time.

Open capture reads and validates a local JSON file in the background. Invalid files leave the
previous capture open. Files are limited to 8 MiB, 5,000 ordered nonoverlapping frames, 20,000 zones
and 256 threads, plus up to 5,000 ordered resource samples. Names are limited to 128 characters. View demo loads generated data and keeps a
synthetic-data label visible. Close capture removes the current capture.

While Monitor is open and no capture is loaded, the desktop listens for an instrumented application
on the connected console, using UDP 7971: it sends the subscription once a second and starts
recording when frames arrive. An application that is not running or sends nothing is waited for
silently. The GX2 quad sample and instrumented Celeste port provide this stream. Launch
`build/gx2-quad/gx2-quad.wuhb` from Launch, then open Inspect → Monitor while the sample runs.
Leaving the page stops listening; a recording in progress continues until it is stopped or ends.
Start live capture subscribes on request when listening is not running, for example after an error.
The sample returns to the menu after 3,600 frames. The viewer refreshes at most ten times per
second and retains the latest 600 frames and up to 60 seconds of resource measurements. Stop capture freezes the retained frames for inspection;
Save capture writes them as JSON for later use. Importing, clearing, viewing a demo or changing
consoles stops the subscription. Missing frames produce a loss warning, and a new application
session starts a fresh capture. If frames stop arriving for five seconds, recording stops with an
error and keeps the recorded frames; Close capture returns to listening.

The sample records source-clock intervals between render completions and four named regions: begin render,
TV commands, GamePad commands and finish render. Begin and finish render can wait for graphics or
presentation, so these are elapsed durations rather than CPU utilization or GPU execution times.
The stream covers the instrumented application's main thread. Celeste's instrumented FNA3D build
reports intervals between presents, presentation commands, vsync waits and waits for the previous
GPU frame. The between-presents interval includes game update, drawing, loader contention and any
other work between calls; it does not isolate those activities. It requires the separate
`celeste-toolkit.wuhb` build from the port's `scripts/build-celeste-toolkit.sh`; existing game bundles
do not acquire instrumentation through an IOSU agent update. Arbitrary-title profiling,
performance registers, PC sampling and GPU timing remain open. The IOSU agent is unchanged.

System CPU (agent). Inspect → Monitor has a System CPU panel that runs while the page is open. It asks the
agent for each core's idle time once a second and graphs the busy share, 0–100%, for 60 seconds. The
agent reads the idle contexts Cafe OS keeps in coreinit's data (see `research.md`,
"CPU counters and per-core utilization"), so the figure is whole-core time outside the idle loop:
it includes the system menu, other processes and the kernel, not only the running application. It
needs no instrumented application and no PowerPC code. The agent has no PowerPC clock, so elapsed
time is measured by the desktop's clock at each reply; the error is a few milliseconds per second.
While a core cannot be read (for example the memory is not an idle context, as happens briefly when the
foreground application changes) it keeps asking, shows why, and measures afresh once the reading returns;
it stops only if a request fails. A reading that cannot be right (idle time going backwards or exceeding elapsed time) restarts
the measurement instead of drawing a value. The idle times live in the PowerPC's write-back cache, which
the IOSU cannot see. The figure is correct while the console writes them back (the Wii U menu's own memory traffic
does this) and was verified against known loads only with a program that flushed them every 100 ms
(`research.md`, "Calibration attempt"); under a light application it can read stale. The Aroma plugin `samples/cpu-flusher`
(`scripts/build-cpu-flusher.sh`) does that flush in every application; it is installed to the SD card with
`samples/plugin-install` and takes effect after the plugin system reloads. On hardware it kept the figures in agreement with a known load
in a homebrew application and the menu; retail games have not been tried. It needs an agent that supports `CpuTimes` and
is separate from the frame-capture CPU graphs below, which stay Unavailable for sources without CPU data.

Resource graphs use a fixed 60-second time axis and break at missing samples rather than drawing
through gaps. CPU uses a fixed 0–100% scale for each of Espresso's three cores. A source without
verified CPU counters shows Unavailable; frame duration and zone time are never converted into
CPU utilization. MEM1 measures the graphics driver's allocated target memory. MEM2 measures
`malloc` allocations against the application's MEM2 heap capacity, not all console RAM.
The updated instrumented Celeste source samples memory at roughly 250 ms intervals while
subscribed. It does not yet provide verified per-core CPU counters. Older sources and saved
captures remain readable and show resource measurements as unavailable.

Wire version 3 extends Celeste's version-2 frame packet with a 40-byte big-endian trailer after
the zones: u64 sample timestamp, u32 flags (bit 0 means CPU available), three u32 CPU values in
hundredths of a percent, then four u32 byte counts for MEM1 used/total and MEM2 used/total.
Version-1 and version-2 sources remain supported.

Schema 1 uses raw source ticks and an explicit tick frequency. Zone thread IDs must refer to a
listed thread; intervals must have positive length, and zones must lie within the capture's frame
extent. Optional `resources` entries contain `at` (source ticks), `cpu_percent` (three percentages
or null), and byte counts `mem1_used`, `mem1_total`, `mem2_used`, `mem2_total`. Samples have unique
increasing timestamps and can precede the retained frame window. Missing `resources` defaults to
an empty history. `dropped_events` defaults to zero and displays an incompleteness warning when nonzero.
For example, this synthetic capture has one 20 ms frame and a nested 3 ms physics zone:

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

## Built-in program upload

The runner sends uncompressed WIILOAD 0.4 frames directly to Aroma's receiver on TCP 4299. This removes the
external executable dependency for new desktop preferences, CLI runs and MCP `run_program` calls.
The previous saved default `wiiload` becomes `builtin`; custom executable paths are retained. Enter `builtin` in the desktop's Uploader field to
select the built-in sender; an empty field also selects it.

Uploads stream uncompressed data from a regular file using a bounded buffer and nonblocking writes.
The 12-byte header carries the version, filename-argument length and file length, followed by the
file and filename with two NUL terminators. Aroma chooses decompression from the version bytes;
version 0.5 requires a zlib stream, even if its decompressed-size field is zero. Framing follows [devkitPro's sender](https://github.com/devkitPro/wiiload/blob/master/source/main.c)
and [Aroma's receiver](https://github.com/wiiu-env/wiiload_plugin/blob/main/src/utils/TcpReceiver.cpp).
The destination still needs Aroma's WIILOAD plugin. Program upload goes to that plugin; inspection
and SD reads go to the IOSU agent on TCP 7970.

Launch only in the desktop, CLI `launch PROGRAM [--timeout SECONDS]`, and MCP `launch_program` send
an executable without requiring a log marker or opening log receiver ports. They preflight the agent
and refuse an existing crash. The timeout defaults to 60 seconds and is capped at 600. The receipt
reports bytes transferred and `execution_confirmed: false`. No capture bundle is saved. The desktop
pauses its regular session before either launch mode and remains disconnected afterwards.

The runner continues checking its deadline, cancellation, logs and agent crash events between upload
chunks. Cancellation closes an unfinished upload. The receiver provides no execution acknowledgment,
so success still requires the requested program log marker and the settle window. A broken upload
can leave the receiver waiting; the runner does not retry or restart the console automatically.

## SD files

Files (Ctrl+5) reads folders and downloads through the existing framed agent connection. It offers
Open folder, Up, Load more, Download and Cancel download. Directory replies contain up to 16 entries.
Downloads use chunks of at most 64 KiB with a ten-second deadline per request. The desktop checks
file size across chunks, refuses to overwrite a local destination and retains partial downloads on
failure. A download pauses other requests on the connection worker. Cancel is checked between
chunks; starting a program waits until the active download has finished or cancellation has completed.

The CLI exposes the same operations:

```sh
app/target/debug/wiiu-debug sd list /vol/external01/wiiu/apps
app/target/debug/wiiu-debug sd get /vol/external01/example.bin ./example.bin
```

The agent accepts canonical ASCII paths under `/vol/external01`, up to 255 bytes, with no empty,
`.` or `..` components, backslashes or control bytes. Paths ending in `/` are rejected by the
protocol; the desktop removes trailing slashes before listing. Entries outside the accepted filename
character set are omitted. After 1024 directory reads, one additional read checks for the end;
further entries produce an error. Pagination reopens the folder and skips earlier entries, so a changing folder
can produce duplicates or omissions. File-size checks cannot detect changes that keep the same size.

`/vol/external01` is mounted only for PowerPC processes, so the agent reads the card through
MochaPayload's own mount in MCP, `/vol/storage_iosu_homebrew`, mounting it there itself if it is
missing (`agent/fsa.c`). Paths on the wire stay `/vol/external01`. Uploading, renaming, deleting and folder synchronization remain unimplemented. New SD
requests require the updated agent; an older agent returns an unsupported-request error.

On the 2026-11-14 deployment, `/vol/external01` returned FSA `0xfffcffe9` (NOT_FOUND) after reboot.
A mount of `/dev/sdcard01` at `/vol/external01` from the agent's own client (build `84063d51`) still
gave NOT_FOUND. Agent `3fb2b1b7` (2026-11-21) uses MochaPayload's mount: after a restart `sd list`
showed the card's root, and `sd get` of the installed `00_mocha.rpx` (88552 bytes) matched the build's
SHA-256 `a361b84a...`.

## BSP hardware and telemetry

Inspect / Monitor (Ctrl+4, then Monitor) shows 19 fixed BSP readings and controls the notification
LED. The main view shows the system bus reference and fan control states; Show all values lists
every reading with its raw value or error.

While Monitor is open it samples `Sys/ClockInfo`, `GPIO/FanSpeed`, `GPIO/FanPower` and
`SMC/NotificationLED` (all 19 readings while Show all values is on), with a two-second pause
between completed sample sets. Leaving the page stops sampling. The graph uses host monotonic timestamps, starts with a ten-second
window and grows to two minutes, retaining at most 61 sample sets. Clock graphs use MHz and a zero
baseline. Fan graphs use binary steps. Failed readings and long gaps break the line. Disconnect stops
monitoring and clears the history.

The Notification LED panel shows the LED's current byte as a lamp and sets Off, On or Blink for
blue, red and orange, kept for 1 s, 5 s or until Restore original. Restore original ends a held or
timed value early and writes back the byte read before the change. The LED controls work while
monitoring runs. Agents built before this change accept only blue, red and purple for up to five
seconds and cannot restore early; the panel says so when the console refuses a value.

The system-bus interpretation comes from the original [BSP Sys research](https://wiiubrew.org/wiki//dev/bsp/Sys),
corroborated by the captured `ClockInfo` callback at `0xe6001920..0xe6001a1c`. It returns a reference
word and that word shifted right seven. The timer conversion path uses a frequency word for
microseconds ([local timer evidence](architecture/timers.md)). The UI does not derive Espresso CPU
or GPU frequency from the bus value. `Sys/iopClock` stays raw because its units remain unresolved.

Fan mode and fan power read GPIO output latches. The read callback at `0xe60065d8 -> 0xe6005ffc`
loads the latch, masks/shifts its value, and writes the caller's output without configuring pins.
The two fan modes agree with Minute's boolean fast/slow control definitions, revision
`35e45d428029a363eec7c51909961c5434d8fdf6`. These are requested control states. No verified temperature
or tachometer acquisition route was found, so the UI reports thermals and fan RPM as unavailable.

The allowlist is fixed in `agent/bsp.c` and `protocol::BspAttribute`. Most entries use BSP read
command 5. PowerPC summary/core properties use command 4 to retrieve cached data, not live thread or
core utilization. The sizes and operation support match the captured descriptor catalog.

| ID | Name | BSP attribute | Bytes |
|---|---|---|---|
| 1 | `board_revision` | `Sys/BoardRevision` | 2 |
| 2 | `asic_revision` | `Sys/ASICRevision` | 8 |
| 3 | `device_presence` | `Sys/devicePresence` | 4 |
| 4 | `power_mode` | `Sys/powerMode` | 4 |
| 5 | `iop_clock` | `Sys/iopClock` | 8 |
| 6 | `cpu_util` | `Sys/cpuUtil` | 4 |
| 7 | `smc_revision` | `SMC/ProgramRevision` | 1 |
| 8 | `notification_led` | `SMC/NotificationLED` | 1 |
| 9 | `rtc_revision` | `RTC/RTC_REVISION` | 4 |
| 10 | `rtc_counter` | `RTC/RTC_COUNTER` | 4 |
| 11 | `rtc_low_battery` | `RTC/LOW_BATT` | 4 |
| 12 | `ppc_summary` | `PPC[0]/Summary` (cached) | 16 |
| 13–15 | `ppc_core0_properties` through `ppc_core2_properties` | `PPC[0..2]/CoreProperties` (cached) | 21 each |
| 16 | `os_version` | `Sys/osVer` | 148 |
| 17 | `system_clock` | `Sys/ClockInfo` | 8 |
| 18 | `fan_mode` | `GPIO/FanSpeed` | 4 |
| 19 | `fan_power` | `GPIO/FanPower` | 4 |

LED previews accept any byte from `0x00` to `0x3f` for 100 to 5000 ms, or duration 0 to hold it until
restored. The bits are blue on `0x20`, blue blink `0x10`, red on `0x08`, red blink `0x04`, orange on
`0x02` and orange blink `0x01`; a blink shows only with its color bit set (from the
[wiiubrew /dev/bsp SMC page](https://wiiubrew.org/wiki//dev/bsp/SMC), not verified on hardware). The
server queues the request to the existing LED worker. That worker saves the original byte, writes
and reads back the requested value, then restores and verifies the original. `RestoreLed` with the
pulse's ticket ends a queued, timed or held preview early; a queued one is never written. The worker
checks for a crash and a restore request between sleep slices; crash indication takes priority.
Queued/active previews reject another request.
A BSP failure disables further LED writes after the permitted restoration attempt. The worker
continues independently of the client connection. Pulse duration is simulated in host tests and has
not been measured on hardware.

```sh
app/target/debug/wiiu-debug bsp list
app/target/debug/wiiu-debug bsp read system_clock
app/target/debug/wiiu-debug bsp read fan_mode
app/target/debug/wiiu-debug bsp led pulse blue 1000
app/target/debug/wiiu-debug bsp led pulse 0x22 hold
app/target/debug/wiiu-debug bsp led restore 2
app/target/debug/wiiu-debug bsp led status
```

`bsp list` is an offline catalog. The other commands contact the console; `bsp led pulse` and
`bsp led restore` change its physical LED. There is no arbitrary BSP write, fan setter, clock
setter, power/reset, EEPROM or boot control in these new BSP requests. All 19 reads succeeded on the deployed agent on 2026-11-14,
and live clock/fan-state graphs were displayed. On 2026-11-21 timed (red, 3000 ms), held (`0x10`) and early-restored previews changed
`SMC/NotificationLED` from `0x28` and back, checked by `bsp read notification_led` (agent `da081377`).
`purple` is `0x28`, the console's normal byte, so it shows no change.

## AI client connection

Build the `wiiu-debug-mcp` binary with the workspace, then register it as a stdio MCP server in your
AI client. For example, a client accepting an `mcpServers` object can use the following, replacing
the executable path and console address:

```json
{
  "mcpServers": {
    "wiiu": {
      "command": "/absolute/path/to/wiiu-debug/app/target/debug/wiiu-debug-mcp",
      "env": { "WIIU_CONSOLE": "192.168.1.20" }
    }
  }
}
```

The server implements newline-delimited JSON-RPC over stdio with MCP version `2024-11-05`.
It exposes `console_info`, `crash_report`, `memory_regions`, `read_memory`, `run_program`, `launch_program`,
`list_sd`, `download_sd_file`, `bsp_catalog`, `bsp_read`, `bsp_pulse_led`, `bsp_restore_led` and
`bsp_led_status`. `bsp_catalog` is offline. `bsp_read` returns raw bytes by catalog name.
`bsp_pulse_led` and `bsp_restore_led` are marked as mutating tools. `bsp_pulse_led` takes a color
name (`blue`, `red`, `purple`, `orange`) or a raw `value` from 0 to 0x3f, with optional `duration_ms`
(default 1000; 0 holds until `bsp_restore_led` with the returned ticket). Memory reads are
capped at 16 KiB per tool call. SD downloads require
`path`, `local_path` and `max_bytes`, capped at 128 MiB and a five-minute total deadline. Failed MCP
downloads remove the local file created for that request. They never replace an existing path.

`launch_program` takes `program` and optional `timeout_seconds` (default 60, maximum 600).
`run_program` takes `program`, `until` and `out`, with optional `timeout_seconds` (default 60,
maximum 600) and `settle_seconds` (default 2). It uses the shared runner and built-in uploader,
saves a result bundle, and returns the outcome, logs location and any error. Calls run sequentially.
Use Change console to return to console selection before using console tools, because the agent serves one client at a time.
Starting the MCP server does not contact the console until a console tool is called. This repository
supplies the server; it does not automatically register it in the current chat's tool list.

## Connection

The agent listens on TCP port 7970 of the console and serves one client at a time. The syslog keeps
its own route: the PC sends `WIIU_TCP_SYSLOG_BEACON_V1` to UDP 4445 and the console connects to TCP
7965 (`~/workspace/celeste-wiiu/docs/console.md`); the app's receiver does this (`Logs`).

## Protocol, version 1

Every message is a frame: an 8-byte header, then `length` bytes of payload. All numbers are
big-endian.

| Offset | Size | Field |
|---|---|---|
| 0 | 2 | magic `0x5744` ("WD") |
| 2 | 1 | protocol version, 1 |
| 3 | 1 | type |
| 4 | 4 | payload length, at most 0x10010 |

Requests from the PC, and the agent's replies:

| Type | Request payload | Reply type | Reply payload |
|---|---|---|---|
| `0x01` Hello | none | `0x81` | u16 protocol version, u16 0, then the agent's name in ASCII |
| `0x02` ReadMemory | u32 address, u32 length (at most 0x10000) | `0x82` | u32 status (0 read, 1 refused: not a readable range), then the bytes when read |
| `0x03` CrashReport | none | `0x83` | u32 crash number since the agent started (0: none yet), then the syslog text the agent copied for it |
| `0x04` Restart | none | `0x84` | none; the agent then restarts the console with `IOS_Shutdown(1)` |
| `0x0e` Power off | none | `0x8e` | none; after acknowledgment the agent calls `IOS_Shutdown(0)` |
| `0x05` ListSystemLogs | none | `0x85` | u32 status (0 listed, else the file system's status), u32 count, then per file: u32 size, the 8-byte created and the 8-byte modified words of the directory entry's stat (offsets `0x28` and `0x30`) as read, u8 name length, the name. At most 256 files |
| `0x06` ReadSystemLog | u32 offset, u32 length (at most 0x10000), u8 name length, the name | `0x86` | u32 status (0 read, 1 refused name, else the file system's status), then the bytes read, fewer than asked at the end of the file |
| `0x07` MemoryRegions | none | `0x87` | u32 count, then per range: u32 start, u32 end exclusive, u32 read method (0 kernel read32, 1 MCP loads) |
| `0x08` LEDStatus | none | `0x88` | u32 state (0 waiting, 1 starting, 2 alternating, 3 failed), i32 last error, u32 verified transitions, u32 last verified LED byte (0..255) |
| `0x09` ListSd | u32 offset, u16 limit (16), u8 path length, path | `0x89` | u32 status, u32 next offset (`0xffffffff` for end), u32 count, then per entry u32 size, u32 directory flag (0 or 1), u8 name length, name |
| `0x0a` ReadSd | u32 offset, u32 length (at most 0x10000), u8 path length, path | `0x8a` | u32 status; on success u32 whole-file size and requested bytes, fewer at EOF |
| `0x0b` ReadBsp | u32 attribute ID | `0x8b` | i32 BSP status, then exactly the catalog size on success |
| `0x0c` PulseLed | u32 raw color (`0x00..0x3f`), u32 duration ms (100..5000, or 0 to hold until restored) | `0x8c` | i32 status, u32 request ticket (0 on error) |
| `0x0d` BspLedStatus | none | `0x8d` | u32 ticket, u32 state, i32 last error, u32 requested color, u32 original byte, u32 requested duration ms |
| `0x0f` CpuTimes | none | `0x8f` | u32 count (3), then per core 20 bytes: u32 status (0 ok, 1 idle contexts not found, 2 unreadable, 3 bad tag, 4 unstable), u64 idle ticks, u64 idle start time (both 0 unless status is 0). Ticks are the PowerPC timebase, 62,156,250 Hz. Idle ticks cover finished idle periods; the start time is nonzero while the core's idle loop is running |
| `0x10` RestoreLed | u32 ticket | `0x90` | i32 status: 0 when the ticket's queued or active pulse will restore the original byte, `-1004` otherwise |
| `0x11` WriteMemory | u32 physical address (4-byte aligned), u32 length (4..64, a multiple of 4), then exactly that many bytes | `0x91` | u32 status (0 written, 1 refused: not inside a writable range or a bad shape), then on status 0 the bytes read back after the write |
| `0x12` FindThreads | u32 start, u32 end exclusive (both 4-byte aligned, end above start, at most 0x04000000 apart), u32 max count (1..256) | `0x92` | u32 status (0 ok, 1 refused), u32 next, u32 count, then count u32 OSThread physical addresses in ascending order. The agent answers a refusal with next = start and count 0; the client also accepts the status alone |

Messages the agent sends on its own:

| Type | Payload | When |
|---|---|---|
| `0xC1` Crash | u32 crash number | The crash screen has drawn a crash; `CrashReport` returns its text |
| `0xFF` Error | u32 code (1 unknown type, 2 bad length, 3 bad magic or version) | A request it cannot answer |

SD replies use status 0 for success and 1 for a refused path. Other statuses preserve the FSA error
word. A failed list has count 0 and next offset `0xffffffff`; a failed read contains only the status.

BSP nonzero statuses preserve signed handler errors. Unknown attribute IDs return `-1002`.
LED errors are `-1003` busy, `-1004` invalid parameters or a restore ticket that is not queued or
active, and `-1005` unavailable after a crash or worker failure. Pulse states are 0 idle, 1 queued,
2 active, 3 restored, 4 failed and 5 cancelled. The original byte becomes valid after the worker has
read it; a request cancelled or restored before starting can leave that field zero. Tickets skip zero on wrap.

### Readable ranges

`ReadMemory` refuses anything outside these ranges, as IOS-MCP sees them: a read of unmapped memory
makes IOSU panic (`research.md`), which would lose the state the read is meant to show.

| Range | What | Read with | Measured |
|---|---|---|---|
| `0x00000000` to `0x02000000` | MEM1 | the IOSU kernel's 32-bit read | `0x00000080` |
| `0x14000000` to `0x1d000000` | MEM2, the PowerPC's region below the IOS heap | MCP's own loads | `0x147f9000`, `0x16dbc600` |
| `0x50000000` to `0x90000000` | MEM2, the foreground program's 1 GiB | MCP's own loads | `0x50507d00` |

A read must lie inside one range; one that crosses a boundary is refused. A length of 0 inside a range
is read as nothing.

`MemoryRegions` returns the agent's read-permission table without reading the ranges. It uses the same
table as `ReadMemory`; it does not probe mappings or guarantee that every address remains accessible.
The client rejects truncated replies, incorrect counts, empty or reversed ranges, and unknown methods.
Older agents answer this additive request with error 1 (unknown type); other commands still work.

Addresses belong to IOSU's address space. To inspect an application's buffer, obtain its physical
address with `OSEffectiveToPhysical` on the PowerPC and flush its data with `DCFlushRange` before
reading through IOSU. Do not pass the application's Cafe OS effective address directly. See the
measured address-space and cache behavior in [research.md](research.md), and the
[memory-layout reference](architecture/memory-layout.md). Live reads are not an atomic snapshot.

### Writable ranges

`WriteMemory` has its own table, separate from the readable one. For now it holds only the PowerPC
application area, `0x50000000` to `0x90000000`. That it is writable from MCP rests on static analysis only:
`__iosMemMapInit` maps `0x28000000..0xd0000000` with flags `0x20`, which the mapping wrapper turns into access
3 (read/write), cacheable (`0x0812272c..0x08122778` and `0x081221e0..0x08122208` in
`build/dumps/kernel-08120000.bin`). The live section descriptor was not read and no write has run on the
console yet; if the assumption is wrong, the first write data-aborts IOSU. The whole
`[address, address + length)` must lie inside one writable range; anything else is answered with status 1
and no bytes. A payload whose length does not match its length field is answered with error 2 (bad length),
like the other requests.

On success the agent stores each 32-bit word with a volatile store, flushes the IOSU data cache over the written
lines so the bytes reach RAM, then invalidates and reads the same range back. The reply carries that read-back,
so the sender can compare it with what it wrote. The PowerPC's own caches are not touched: a PowerPC core
can keep using a stale cached copy of the line until it is evicted, so a write that the program does not see
may only mean the program's core has not reloaded it. Writing to the application area changes the running
program; the client refuses a write that the agent would refuse for its shape (alignment, 4..64 bytes, whole
words) before sending it.

### Finding threads

`FindThreads` scans `[start, end)` for the word `0x74487244` ("tHrD"), the tag at offset `0x320` of an
`OSThread`, at 4-byte aligned addresses `p` with `p - 0x320 >= start`, and reports `p - 0x320`. The range must
lie inside one readable range read with plain loads, not the kernel read32 range (MEM1), and at most 64 MiB.
The agent gives the CPU back to MCP's other threads after every 1 MiB scanned, so a scan takes a while on a
large range. It stops at the requested count; `next` is then the first address not yet scanned, and `end` when the
whole range was scanned.

A scan does not report a thread whose tag lies past where it stopped, and the next scan, starting at `next`,
skips a thread that starts before it. The CLI therefore resumes `0x320` bytes before `next`. The tag word also
occurs in data that is not a thread, so `threads` filters what it finds (see below).

### System logs

IOS-MCP stores the logs of every fatal error in `/vol/system/logs` (`research.md`): `<n>.log` and `<n>.dsc` with
`n` the lifetime count of fatal errors modulo 100, and `meta.bin`, the count as a big-endian u32. The two
requests read that directory through `/dev/fsa` and cannot change it: the agent opens each file with mode `"r"`
and sends only the FSA commands for opening, reading and closing directories and files, `StatFile` and
`SetPosFile`. Both open `/dev/fsa` for the request and close it, and every handle, afterwards.

- `ListSystemLogs` lists the regular files whose names `ReadSystemLog` accepts.
- `ReadSystemLog` accepts `meta.bin` and `<digits>.log` or `<digits>.dsc` with 1 to 3 digits, and nothing else:
  no slashes, no other dots. The agent builds the path `/vol/system/logs/<name>` itself. Any other name is
  answered with status 1; a name too long for these is refused as well.
- The time words are left as the file system gave them; their unit and epoch are not known.
- A request waits for the file system, which blocks the agent's server thread and nothing else: the crash screen
  runs in its own thread.

### Bad requests

- A request with the wrong payload length for its type, a `ReadMemory` or `ReadSystemLog` length above 0x10000,
  or an unknown type: the agent answers `0xFF` and keeps the connection.
- Bad magic or version, or a payload length above 0x10010: the agent answers `0xFF` and closes the
  connection, since it cannot find the next frame.
- A `Crash` event reaches only the client connected when the crash screen drew it; a client that connects
  later reads `CrashReport`.

## Building and running

The agent is built into MochaPayload by `scripts/build-mochapayload.sh` and installed at every boot
(`agent/README.md`). The PC side:

    cd app
    cargo build --release                  # target/release/wiiu-debug and wiiu-debug-toolkit
    cargo test
    cargo run -p cli -- info
    cargo run -p toolkit                   # the desktop application

`Cargo.lock` pins `libc` to 0.2.186: GPUI 0.2.2 (crates.io) depends on `xattr` 0.2.3, which does not build with
`libc` 0.2.191. Do not run `cargo update` for `libc` until that is fixed upstream.

`wiiu-debug [--console ADDR] <command>` connects to `ADDR`, a host or `host:port` (port 7970), which defaults
to `$WIIU_CONSOLE` and then `192.168.1.20`. Numbers are decimal or `0x` hexadecimal. A failure prints one line
to stderr and exits with 1; a mistake in the arguments exits with 2.

| Command | Does |
|---|---|
| `info` | Prints the agent's name, protocol version and the crash count |
| `regions` | Prints the agent's permitted IOSU address ranges, exclusive ends and read methods; requires an agent with `MemoryRegions` support |
| `led` | Prints the crash LED worker's state, last error, verified transition count and last verified byte; requires an updated agent |
| `cpu [seconds]` | Prints each PowerPC core's busy percentage once a second (default 5 seconds); requires an updated agent |
| `read <address> <length> [--out FILE]` | Prints a hex dump, or writes the raw bytes to `FILE`; reads over 0x10000 bytes take several requests |
| `write <address> <hex bytes> [--yes]` | Writes 4 to 64 bytes into the PowerPC application area (physical `0x50000000..0x90000000`); the bytes are one string of 8 to 128 hex digits, a multiple of 8, such as `d1e0d1e0`. Without `--yes` it prints what it would write, exits with 1 and does not connect. With `--yes` it prints the read-back as a hex dump like `read`, and exits with 1 if the agent refused or the read-back differs from what was written (it prints both) |
| `threads [--start ADDR --end ADDR] [--context]` | Finds OSThreads in `0x50000000..0x90000000` or the given range, in scans of 64 MiB with up to 256 threads each, continuing until the end, and prints one line per thread (see below); `--context` adds the saved context's registers |
| `crash [--raw] [--elf FILE] [--file FILE]` | Prints the last crash as the crash screen shows it: title, detail, where, facts, the stack trace, the registers and MCP's crash count. `--raw` prints the crash number and the syslog text instead, `--elf` adds source lines from the program's ELF, `--file` reads the syslog text from `FILE` and does not connect |
| `restart` | Restarts the console |
| `archive list` | Prints the files of the console's fatal log archive: name, size, and the created and modified time words in hexadecimal |
| `archive fetch <dir>` | Copies every listed file into `<dir>` (created when missing), reading each in requests of 0x10000 bytes, and prints the lifetime count of fatal errors from `meta.bin` |
| `bsp list` | Prints the fixed BSP catalog without connecting |
| `bsp read <name>` | Reads one named BSP value as raw bytes |
| `bsp led pulse <color> [ms\|hold]` | Queues an LED preview of `blue`, `red`, `purple`, `orange` or a raw `0x00..0x3f` byte for 100..5000 ms (default 1000) or held until restored, returning its ticket |
| `bsp led restore <ticket>` | Restores the original LED byte of that queued or active preview now |
| `bsp led status` | Reads the LED preview state and error |
| `sd list [path]` | Lists SD entries, following directory pages; defaults to `/vol/external01` |
| `sd get <path> <file>` | Downloads an SD file into a new local file |
| `watch` | Stays connected and prints each crash with its syslog text, until the connection is lost |
| `launch PROGRAM [--timeout SECONDS]` | Uploads a `.wuhb` or `.rpx` without requiring a marker; transfer completion does not confirm execution |
| `run PROGRAM --until TEXT --out DIR [options]` | Uploads a `.wuhb` or `.rpx`, records logs, and waits for a literal program-log marker followed by a crash-free settle window |

### Write and threads

`write` changes the memory of the running program, so it needs `--yes`; the PowerPC's caches are not touched
(see "Writable ranges"), so a core may keep running on its cached copy of the line. A read-back is the IOSU's
view after its own flush, not proof that the program sees the new bytes.

`threads` prints one line per thread: the physical address of the OSThread, its state (byte `0x324`: none,
ready, running, waiting or moribund), attr (`0x325`), id (`0x326`), suspend counter (`0x328`), priority
(`0x32c`), entry point (`0x39c`), the stack as `0x398-0x394` (end-start), and the name. The name field
(`0x5c0`) is an effective address; when it lies in `0x10000000..0x50000000` the CLI reads up to 64 bytes at
physical +`0x40000000` and prints the string, otherwise it prints the address in angle brackets. The tag also
matches other data, so a hit is skipped unless its state byte is one of the five states and its priority is
in 0..127; a summary of shown threads and tag hits goes to stderr. With `--context` each line adds `srr0` (`0x98`), `lr`
(`0x8c`) and `r1` (`gpr[1]`, `0x0c`) of the embedded OSContext, and marks the line when the `OSContxt` tag at
offset 0 is missing. Both commands need an agent that has the requests; an older one answers with error 1 and
the CLI says it needs an updated MochaPayload.

The client's tests run against a mock agent in `app/protocol/tests/client.rs`; the CLI's `write` and
`threads` run against one in `app/cli/tests/memory.rs`. None needs a console.

### Run and wait

Inside `nix develop ~/flake#wiiu`, from the repository root:

```sh
app/target/debug/wiiu-debug run build/runner-target/runner-target.wuhb \
    --until 'runner-target: done' --timeout 25 --settle 3 --out build/runs/example
```

`--until` and a new `--out` directory are required. The timeout defaults to 60 seconds and the
settle window to 2 seconds. Fractional seconds are accepted. The timeout covers address resolution,
agent preflight, upload and observation; cleanup can add a short delay. The uploader process group
is killed and the direct child reaped when an incomplete run ends. A timeout does not stop or
restart the console program. An interrupted upload can require console recovery; the runner does
not issue a reboot automatically.

The runner binds program UDP 4405 and syslog TCP 7965 before uploading and accepts only the selected
console's IP. Existing log receivers and agent clients must be closed first; it refuses capture
port conflicts instead of following another receiver's history. The default uploader is built into the
runner. `--wiiload PATH` selects an external uploader executable. `--syslog-port`, `--program-port` and `--beacon-port` override the usual
7965/4405/4445 ports, mainly for host tests. No shell command is constructed from these arguments.

A match is a literal substring in parsed program-log text received after the upload starts.
Markers received while upload is in progress are retained, but success requires the uploader to
exit successfully and the settle window to finish after both upload completion and the marker.
System logs are recorded but cannot satisfy the marker. UDP logs do not identify the originating
title, so choose a marker specific to the intended program. Success records that marker/window
condition; it does not certify process exit or rule out a later crash.

The agent's crash events and a final crash-count check override a pending match. A detected crash
saves `crash.txt` and `crash-report.txt`; `--elf FILE` adds source locations to the readable report.
These are the report bytes available when the crash is detected; later MCP additions may not yet
be present. Screenshots and saved thread contexts are not collected by this command.

Runtime outcomes produce `result.json` (schema version 1). `aroma.log` and `game.log` are created
when capture starts; uploader stdout/stderr logs are created when that phase starts. Early preflight
failures can therefore have no log files. The JSON records the condition,
timing, upload completion, matched line, crash number, errors and available artifacts. Existing
output directories are refused. A crash-artifact write error is retained in the result if the
result file can still be written.

| Exit | Result |
|---|---|
| 0 | Marker received, upload successful, settle window completed without a reported crash |
| 1 | Crash, upload failure, lost connection or another operational failure |
| 2 | Invalid command-line arguments |
| 124 | Overall deadline reached |

The finite log-capture API is `logs::capture(Config, Sink)`. It reports write failures and releases
its sockets/thread on stop or drop. Bounded socket draining keeps shutdown and heartbeats running
under a log flood. `Client::set_deadline` recomputes the remaining time for each frame read/write,
including partial responses, rather than restarting a timeout for each fragment.

`samples/runner-target` is a small clean-exit target for this command:

```sh
powerpc-eabi-cmake -S samples/runner-target -B build/runner-target -G Ninja
cmake --build build/runner-target
```

### Crash LED

After the crash screen reports a PowerPC crash, a separate IOSU thread alternates the power LED
between blue and red every 500 ms through BSP's `SMC/NotificationLED` attribute. It reads back each
write before counting the transition. The screen and TCP server run independently of that thread.

The worker leaves the LED alone before a crash. Its `waiting` status has zero transitions and a
placeholder byte of zero, not a hardware measurement. A BSP error or readback mismatch (`-1001`)
stops the pattern after one attempt to restore the saved original byte. It makes no retry loop.
The byte and transition count are diagnostics from the worker, not an atomic register snapshot.
A console restart starts a new waiting worker.

`samples/toolkit-maintenance` builds two WIILOAD bundles. `toolkit-maintenance.wuhb` runs a
six-second LED test and restores/verifies the original byte. `toolkit-install.wuhb` installs the
embedded module at SD `/wiiu/environments/aroma/modules/setup/00_mocha.rpx`. The installer verifies
a `.before-led-<CRC32>.bak` backup before replacement, verifies the new bytes, and attempts rollback
on an ordinary write/readback failure. An interrupted write still requires restoring that SD backup.
The two bundles avoid relying on application arguments, which were not delivered as expected in
the tested WIILOAD/Aroma path. Neither bundle reboots the console.

Build inside the shared development shell, after building the toolkit module:

```sh
powerpc-eabi-cmake -S samples/toolkit-maintenance -B build/toolkit-maintenance -G Ninja \
    -DLIBMOCHA_DIR="$PWD/build/deps/libmocha" \
    -DMODULE_FILE="$PWD/build/mochapayload/00_mocha.rpx"
cmake --build build/toolkit-maintenance
```

### Memory sample and hardware check

`samples/memory-target` publishes a 65,600-byte buffer with a known pattern for 120 seconds, then
requests the menu if it is still running. If ProcUI already requested exit, it shuts down without
another launch request. It logs both Cafe OS effective and physical addresses over UDP 4405. It flushes
the buffer and sets `SetPanicBehavior(1)` before announcing it. It requires Mocha and the toolkit's
installed agent. It does not install or replace the agent.

From the repository root, inside `nix develop ~/flake#wiiu`:

```sh
powerpc-eabi-cmake -S samples/memory-target -B build/memory-target -G Ninja \
    -DLIBMOCHA_DIR="$PWD/build/deps/libmocha"
cmake --build build/memory-target
cargo build --manifest-path app/Cargo.toml -p cli --offline
python3 scripts/test-memory-target.py --console 192.168.1.20
```

The libmocha checkout above is the pinned dependency acquired by `scripts/build-mochapayload.sh`.
The test binds UDP 4405 before sending the sample through WIILOAD. Close other UDP log receivers first.
It verifies aligned and unaligned bytes, a read larger than the protocol's 64 KiB limit, the end of
the buffer, and refusal of an excluded address. It monitors the agent's crash count until 135 seconds
after the ready announcement, covering the sample's exit and a 15-second grace period. A changed
count fails the test and prints the crash report. It works with the older agent as well.
`--cli` and `--sample` select other built artifacts.

The agent's host check exercises the actual range lookup and emitted region frame without making
IOSU calls:

```sh
mkdir -p build/toolkit-checks
gcc -std=gnu11 -O2 -Wall -Wextra -Wno-int-to-pointer-cast \
    -ffunction-sections -fdata-sections -Wl,--gc-sections \
    agent/server-test.c -o build/toolkit-checks/server-test
build/toolkit-checks/server-test
```

## Crash report

`report::Report::parse` reads the syslog text before and around MCP's "COS encountered unrecoverable error", with
lines ending at `\r`, `\n` or where the next uptime prefix (`00;00;57;992: `) begins. It follows `agent/render.c`:

- Kind: invalid memory access (`invalid access of 0x...`), illegal instruction, abort (the `OSPanic` line; the
  message is the line above it), exception (any other crash with a thread context) and fatal error (no thread
  context; the last lines before it are kept as the log). Cause lookup scans up to 16 nonempty lines before
  the context so kernel diagnostic banners do not hide the cause. It stops at an earlier context or crash marker.
- Detail: `Address 0x000003a4 (null + 0x3a4)` below 0x10000, `("itn=")` for four printable bytes, `Address
  0x...` for an illegal instruction, the message for the rest.
- Frames: SRR0 first, then the stack trace without frames of address 0 and without the first stack line when it
  repeats SRR0. A frame is a system frame when its module is empty, `<unknown>` or ends in `.rpl`.
- Program: the module of SRR0, or of the first program frame; `safe` is named `safe.rpx` and `hbm` `Home Menu`.
- Facts: `safe.rpx, core 1, pid 15, uptime 00:00:47`; the crash count is MCP's `life time number of fatal errors`
  after the marker, when MCP has printed it.
- Names are demangled for the Itanium ABI and CodeWarrior as `agent/demangle.c` does, and the raw symbol is kept
  for the lookup in the ELF.

`report::symbols::Symbols` loads a program's ELF (`object` and `addr2line`). A frame of the program, which is
`safe` for a homebrew RPX, is looked up as the address of its function symbol plus the offset; the crash site
is looked up as it is, other frames at the call before their return address.

## The toolkit application

One window with a top bar and four tabs. A background thread owns the connection to the agent (it serves one
client at a time), connects again every 2 s while it is down, asks for Hello and the last crash on every
connection and passes the agent's pushed `Crash` events on. The top bar has the console address (`$WIIU_CONSOLE`,
else `192.168.1.20`; Enter connects to another), the state (connecting, connected, the console crashed,
disconnected), the agent's crash count, the program ELF path (Enter loads it) and Restart, which asks to confirm.

- Log: the console's syslog and the program's log, from the app's own receiver or from the files another receiver
  writes (`Logs`), as entries in a virtualized list (`Log view`).
- Crash: the parsed report laid out like the crash screen, with source lines when an ELF is loaded. A pushed
  crash opens this tab. "Raw text" shows the syslog text. A crash opened from History replaces the live one under a
  line that says "Recorded crash from" and its time, with "Back to live". A different live crash ends that view.
- History: the recorded sessions and crashes (`History tab`).
- Memory: "Address" and "Size" (decimal or `0x`, at most 0x10000) and a hex dump. A range the agent does not read
  shows the agent's refusal.

## Logs

`app/logs` has no dependency except `libc` (the local time of day, `mkfifo` and `TCP_USER_TIMEOUT`).

### Lines

`logs::Parser` turns syslog text and program log text into `Line`s: receive time, wall time, console uptime,
origin, subsystem, level, the text without ANSI codes, the colour spans of the ANSI codes, and where the message
starts in the text (after the subsystem tag, the Aroma module's brackets and the level marker). Measured over
60 000 lines of `aroma.log`:

- A line of the PowerPC starts with its uptime written `00;00;57;992: `, one of the IOSU with `00:00:58:350: `.
  Several lines can arrive glued without a newline, each starting with such a prefix; a line is cut where another
  prefix begins. A line without a prefix belongs to the origin of the line before it. Empty lines and prefixes
  without text are dropped.
- Origin: PowerPC (`PPC`), IOSU, an Aroma module, the program (UDP log) or the toolkit (the receiver's notes,
  `==== text ====` in the files). An Aroma module's lines look like
  `[(M)name][file] function@L0012: ## INFO## text`, often inside `\x1b[33m` ... `\x1b[0m`; the name is the
  origin, the file the subsystem, `function@L0012` is kept apart (shown on hover), and the text is what follows
  the marker. The program's UDP log carries such lines too and they are read the same way. Aroma's own lines
  before its modules, `[file] function@L0012: text`, are named `aroma`.
- Subsystem: the word a line starts with before a colon (`MCP:`, `FSA:`, `UHS0 Trace:`, `DIAG:text`, `ProcUI:`) or
  before `()` (`VPADInit()`). It starts with a capital letter and is at most 20 characters of letters, digits and
  `_`. `UHS0 Trace:` and `UHS0 Error:` are the subsystem `UHS0`; `Error:`, `INFO:` and `WARNING:` are levels, not
  subsystems.
- Level: error for `##ERROR##`, `Error:`, a `CoreN:` crash cause line, `unrecoverable error`; warning for
  `##WARN ##`, a `WARNING` anywhere in the message, `Warning:`; otherwise a red ANSI colour is an error and a
  yellow one a warning.

### Wall time

Each processor has its own clock. The wall time of a line is its uptime plus an offset, the lowest
(receive time minus uptime) seen since the clock started, since lines are only received late. A clock starts over
when its uptime is more than 5 s lower than the one before, which is a restart of the console or of the PowerPC.
Receive times have a resolution of a second, so a wall time is exact to about that.

### Entries

`logs::Log` keeps the last 100 000 lines as entries:

- Consecutive lines of the same kind are one entry with a count. Kind: the origin, the subsystem and the message
  with every number written as `#`; a number is a word that has a digit and only hexadecimal digits, with or
  without `0x`.
- A crash report is one entry. It starts at a `CoreN:` cause line, or at `COS encountered unrecoverable error` when
  none came before, and ends after MCP's `life time number of fatal errors` line, 12 lines after the fatal error
  line, at the toolkit's next note or `Starting System Log`, or at 400 lines. `report::Report` reads its text for
  the title.
- `logs::Filter` selects entries: origins switched off, a level (all, warnings and errors, errors), one subsystem,
  and a search that ignores case and looks in the origin tag, the subsystem and the message of every line of an
  entry.

### Legacy receiver

This section describes `logs::start`, retained for existing callers. The desktop uses the finite
capture API described above.

`logs::start` replaces `console_logs.py` and writes the same files in the same format, so other tools keep
working: `aroma.log` and `game.log` in `~/workspace/celeste-wiiu/build/console` (all paths, ports and the
command FIFO in `app/logs/src/paths.rs`), one line each as `HH:MM:SS <line>` and notes as
`HH:MM:SS ==== text ====`. The error text in a note is the operating system's, so it reads `Connection timed out
(os error 110)` where Python wrote `[Errno 110] Connection timed out`.

- While no console is connected a beacon goes to UDP 4445 of the console every 0.5 s. The console connects to TCP
  7965; only its address is accepted, with `TCP_USER_TIMEOUT` of 30 s, and it is sent a NUL byte every second.
  Text is cut at `\r` and `\n`, NULs are removed.
- The program's log arrives on UDP 4405 and is cut at `\n`.
- The command FIFO (`commands.fifo`) is created when it is missing. Each line written to it, and each command typed
  through this legacy receiver, goes to the console as the first 253 bytes and `\r\n`; a note says whether it was sent or dropped
  because no console was connected. The files keep `console_logs.py`'s wording (`connected from ADDRESS`,
  `command sent: LINE`); the view shows each note as a short phrase ("Connected from ADDRESS", "Command LINE sent").
- When the syslog port or the program port is taken, which is the case while `console_logs.py` runs, nothing is
  bound, the FIFO and the files are left alone, and the app follows the two files instead.
- Both modes first send the last 20 000 lines of each file, merged by time of day (a time much earlier than the one
  before it is the next day).
- `Config::raw` is called for every line the receiver writes to the files and for every note, before parsing. The app
  records from it, so nothing is recorded while another receiver's files are followed.

## History

`app/history` depends on `logs`, `report`, `libc`, `serde` 1.0.229 and `serde_json` 1.0.154.

### Recording

`history::Recorder` writes sessions under `$XDG_DATA_HOME/wiiu-debug/sessions/` (else
`~/.local/share/wiiu-debug/sessions/`), one directory for each boot of the console, named by its start
(`2026-11-08_21-18-01`, with `-2`, `-3` when two start in one second):

| File | Holds |
|---|---|
| `syslog.log`, `program.log` | One row for each line received: an ISO 8601 local time to the millisecond (`2026-11-08T21:18:01.234+01:00`), a space, and the line as received, so `logs::Parser` reads it again. The receiver's notes are rows too, written `==== connected from 192.168.1.20 ====` |
| `crashes/<n>.txt` | The raw text of crash `n` of the session, from 1. The agent's `CrashReport` text when the app has it, else the crash block of the log |
| `crashes/<n>.json` | `n`, `time`, `title`, `detail`, `program`, `lifetime_number` (MCP's count, or null) and `agent_number` when the agent's text was recorded |
| `session.json` | `start`, `end`, `console`, `last_uptime_ms` (the last IOSU uptime), `programs` (`name`, `time`, from MCP's `Preparing <name>.rpx` lines) and `crashes` (the records of `crashes/<n>.json`) |

Files are written as lines arrive. `session.json` is written when a program or crash is added and otherwise every
5 s, and when the app quits.

- A session starts at the first line, and again when the IOSU uptime goes more than 5 s back. After each new
  connection (a "connected from" note) and at the start, lines wait for the first IOSU uptime, at most 200 lines or
  10 s. The lines then continue the last session only when the uptime grew by the time since its last line, within
  90 s, which also lets a new run of the app continue the boot it finds. Otherwise they start a session. The PowerPC
  restarting alone starts none.
- Crash blocks come from the `logs::Log` the recorder keeps for each session, the same grouping the Log tab uses. A
  block that starts at MCP's fatal error line (an abort has no line naming its cause) is written with the up to 300
  lines before it, which hold the registers and stack trace. A block that takes more lines, such as MCP's count, is
  written again.
- The agent's report is matched to a crash of the session found in the log by MCP's count, else by title, program
  and a time within 2 min, and replaces its text. The same agent number is recorded once. A report that arrives before
  the session is known waits for it.
- A directory that cannot be written stops the recording with one line on stderr.

`history::Store` lists the sessions (newest first), every crash, a crash's text and a session's lines as `logs::Line`s.

### History tab

- Sessions: a list with the start, duration, programs and crash count of each, and for the one picked (the newest at
  first) its duration, console, programs and crashes. A crash opens in the Crash tab, "Open log" shows the session
  in the Log tab as read only under "Recorded session" with "Back to live". Lines that arrive meanwhile are added
  when it closes.
- Crashes: every recorded crash with time, program and title, "Crash #n" when known, and a chip for each program to
  show only its crashes. The crash count of a session sits at the right edge of its row. Titles are the report's
  (`Fatal error`), set in the interface font so that a capital F does not read as a small one in the data font.
- Console archive: the crashes of the console's own fatal log archive, in the rows of the Crashes list and with the
  same program chips. "Fetch archive" (then "Fetch again") is there only while the agent is connected, and the view
  says "Fetching 42 of 201", then "Fetched 201 files, 3 changed", or why it failed. A quiet line says that the
  console keeps only its last 100 crashes. Before a fetch the view says "The console archive has not been
  fetched". A row opens in the Crash tab as a recorded crash, "Recorded crash from <date>, console archive".
- The lists are read again every 3 s and when the tab opens.

### Console archive

The archive is the agent's `ListSystemLogs` and `ReadSystemLog` (`System logs`, `research.md`). The connection thread
fetches it when the Console archive view asks: it lists the files, reads those named `meta.bin`, `<n>.log` or
`<n>.dsc` (`history::is_archive_name`) and writes each into `<data>/wiiu-debug/archive/<console address>/`, where
`<data>` is `$XDG_DATA_HOME` or `~/.local/share` and unusual characters of the address are `_`. A file is written
only when its bytes differ from the copy there, so a fetch reports how many changed. A refusal of the agent or a
file that cannot be written ends the fetch with a message and keeps the connection. The raw files stay as the
console has them.

`history::Store::archive_crashes` reads the copy:

- The lifetime number comes from `meta.bin` (the count, big-endian) and the file number: `<meta % 100>.log` is the
  newest, `meta` itself, and each file before it in the ring is one lower, wrapping at 100. A file number the ring
  has not reached when the count is below 100, and a log that is empty or only NULs, are left out.
- The boot is the first line of the log, the real-time clock's `YYYY-MM-DD HH:MM:SS`, read as local time of the PC.
  The crash time is the boot plus the uptime `report::Report` finds in the log (the fatal error line's), else
  the boot.
- Title, detail and program come from `report::Report::parse` of the log text without its NUL padding. The list is
  newest first by lifetime number.

## Log view

- A row has the time, the origin tag, the subsystem (as wide as its text, left out when there is none) and the
  message, in the tints of `design.md`; warnings are
  `value` and errors `nose`. The message shows the colours of the console's ANSI codes and ends in `…` where
  it does not fit, with the full text on hover. "Time" and "Uptime" switch the time column between the wall
  time and the console's uptime.
- A count badge (`×583`) opens the repeats of an entry. A crash report is one row with its title, detail and
  facts from `report`, "Open Crash tab", and its line count, which opens its lines.
- Filters: a chip for each origin seen, three level chips, a click on a subsystem in a row to show only it, and a
  search with the matches highlighted. "N of M lines" counts lines.
- The list follows the end until the wheel scrolls up; "Jump to latest" follows again. "Jump to last crash" scrolls
  to the last crash report, clearing the filters when they hide it.
- The command field sends a line to the console's shell through the app's receiver, and is hidden while another
  receiver holds the ports. The reply arrives in the syslog. A quiet word at the right of the filters says
  "Receiving", "Waiting" or "Following files".

## Design

`design.md` is the standard; the code is in `app/toolkit/src`:

- `theme.rs`: light system surfaces, cyan outlines, local system-font loading and scalable fonts. Geist and Geist Mono are
  bundled in `app/toolkit/assets/fonts/` under SIL OFL 1.1. Both include Regular, Medium and Bold.
  Geist Mono has a 0.6 em advance for aligned data columns. System fonts are used if loading fails,
  with a diagnostic on stderr. The console crash screen retains its separate Spleen fonts.
- `widgets.rs`: buttons, chips, panels, the tooltip, labelled fields, the line above a view that shows recorded
  data, and the empty state. The empty state is one sentence over the middle of the whole tab, so it sits in the same
  place on every tab, and the controls under it keep working. A view that has one is `relative` and fills the tab.
- `scrollbar.rs`: GPUI has no scrollbar, so this reads a scroll handle (a `uniform_list`'s or a scrolling div's).
  Every scrollable area has one over its right edge while its content is taller than it: a thumb in `muted` at low
  opacity, wider on hover, that can be dragged, and a click in the track moves it there. Dragging the Log tab's
  thumb stops following the end.
- The sidebar shows connection state. Console shows agent diagnostics and both boot and lifetime crash counts when available.

## Console power controls and agent updates

Console provides Reset console, Power off and Update agent. Each operation requires an explicit
confirmation showing the connected console. Power off is a low-level IOSU shutdown; it does not ask
Cafe OS applications to save or exit. It is enabled only for identified agent builds supporting the
new command. An acknowledged power-off request pauses reconnection.

Start Wii Mode does not use the agent. After a confirmation it uploads `vwii-launch.wuhb`
(`samples/vwii-launch`) through the built-in uploader, like a Launch run, and waits for the log line
`vwii-launch: launching`. The launcher initializes WPAD, checks the screen with `CMPTCheckScreenState`
and calls `CMPTLaunchMenu`, which starts the vWii System Menu through MCP. It never sets the screen
type. If the check fails (for example no TV detected) or the call returns an error, the line never
appears and the run times out after 30 seconds; Launch then opens with the run, and the launcher's
lines are in its `game.log`. The
desktop stays disconnected afterwards because the agent does not run in Wii Mode. The launcher is found
in `$WIIU_WII_MODE_DIR`, then `wii-mode/` next to the desktop, then `build/vwii-launch`. Build it with
`powerpc-eabi-cmake -S samples/vwii-launch -B build/vwii-launch -G Ninja && cmake --build build/vwii-launch`
inside the Wii U development shell. Hardware: a launch from `samples/vwii-launch` reached
`MCP_EnterCompatMode()` and the vWii System Menu appeared on 2026-11-14; the desktop button itself
has host tests only.

Power off uses syscall `0x72(0)`. The captured zero-type branch at `0xffffde74..0xffffdf54`
source-correlates with minute's power-off sequence; see the
[shutdown analysis](architecture/research-groups/findings/iosu-high-memory-startup.md#61-shutdown-sequence).
The new command has host protocol checks and a local ARM build, but has not been tested on hardware.

Build the local update package inside the Wii U development shell:

```sh
nix develop --no-write-lock-file ~/flake#wiiu --command bash scripts/build-agent-update.sh
```

This builds MochaPayload and the installer, then writes `build/agent-update/manifest.json` and
`toolkit-install.wuhb`. The build shell needs `bwrap` on PATH, as the MochaPayload build already does.
For a distributed desktop, place that directory beside the executable as `agent-update`, or set
`WIIU_AGENT_UPDATE_DIR`. Development builds also look in this repository's `build/agent-update`.
No package is downloaded from the internet by the desktop.

The desktop compares the agent's reported source fingerprint with the bundled package. A legacy
unversioned agent offers an update; a different fingerprint is described as a different build,
because fingerprints do not establish version ordering. Unknown agents do not offer installation.
The source fingerprint covers agent and MochaPayload inputs, not the wire protocol version.

Update agent verifies the local installer SHA-256 and uploads a verified per-run copy through the
existing Aroma WIILOAD loader. It is bound to the connected console, even if the address field has
been edited without connecting. Current program paths, ELF symbols and capture preferences do not
change the installer run. The installer backs up the SD setup module, verifies the backup, replaces
the module and verifies the new bytes. Its build-specific completion marker confirms installation.
It returns to the menu without resetting. The dialog shows "Updating the agent" with the installer's
stage. When the completion marker arrives, the desktop reconnects and resets the console itself to
activate the update; only a matching agent build reported after that reset closes the dialog and
confirms activation. If the build still differs, a notice asks for another reset or a retry. A run
without the marker closes the dialog and opens Launch with the installer's result, and no reset is
sent. The module SHA-256 in the manifest describes the
built artifact, not an independent post-reset hash of console storage.

During installation, power and launch controls are blocked. Once the installer is running, closing
the desktop cannot stop it. If completion is not confirmed, a saved installation guard keeps power
controls blocked across desktop restarts. Inspect the console and explicitly confirm that the
installer has finished before unlocking them. Failure to save this recovery state blocks upload.

Host evidence is under `build/dashboard-controls/`: screenshots, synthetic installer transfers,
completion markers and power requests. These checks do not deploy an agent or validate hardware
shutdown behavior.
