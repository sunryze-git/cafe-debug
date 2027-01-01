# Desktop app

`cafe-debug-toolkit` connects to one console and records everything it logs, so you can look at
crashes, memory, files and hardware state.

## Connecting

Enter the console's address (or pick a recent one) and press Connect. If `WIIU_CONSOLE` is set, the
address is filled in for you. The app retries every 2 seconds until the agent answers.

The dot in the header shows the connection: green is connected, amber is connecting, red means the
console crashed, gray is disconnected. Click it to switch consoles or disconnect.

## Getting around

Home shows six areas. The dock at the bottom and the shortcuts work from anywhere.

| Area | Shortcut | What's in it |
|---|---|---|
| Dashboard | Ctrl+1 | Connection, console controls, agent status |
| Launch | Ctrl+2 | Upload and run programs, browse run results |
| Terminal | Ctrl+3 | Live logs and the console shell |
| Inspect | Ctrl+4 | Memory viewer, CPU and hardware monitor |
| Files | Ctrl+5 | Console storage |
| History | Ctrl+6 | Crash reports, sessions, the console's crash archive |

Esc goes back to Home, Ctrl+Tab switches between tabs, and Ctrl+, opens Settings.

## Dashboard

![Dashboard](images/dashboard.png)

The Dashboard shows the connection, the agent's version and crash count, and whether logs are arriving.

The console controls are **Reset console**, **Force restart**, **Power off**, **Start Wii Mode** and **Update agent**. Each one
asks you to confirm first. Reset and Power off let IOSU finish writing to storage, but do not ask the
running program to save. Force restart resets the console at once, so writes to storage that have not
finished are lost. The current SD agent port requires Stroopwafel and 5.5.x firmware. See
[install.md](install.md#updating-the-agent) for update and recovery steps.

## Launch

Pick a `.wuhb` or `.rpx`, then:

- **Launch** uploads it and returns. WIILOAD doesn't confirm that the program started.
- **Run and wait** also records the logs and waits for a line you choose (the success marker) to
  appear in the program's log. The result, logs and any crash are saved to a folder under
  `~/.local/share/cafe-debug/runs`.

During a run the app gives the console to the runner, so it disconnects until you press Connect
again. **Cancel** stops the capture but not the program on the console.

**Run results** opens saved runs from the app or from [`cafe-debug run`](cli.md#run).

## Terminal

![Terminal](images/terminal.png)

The system log and your program's log, merged into one list. You can search and filter by origin,
level or subsystem. Repeated lines collapse into one row with a count, and a crash shows up as a
single row you can open.

The command field at the bottom sends a line to the console's shell. The reply shows up in the log.

Logs need TCP 7965 and UDP 4405 open on your PC (see [troubleshooting](install.md#no-logs)).

## Inspect

### Memory

![Memory viewer](images/memory.png)

The viewer reads up to 64 KiB of IOSU memory at a time. Click a byte to see it as different integer
and float types. You can also search for hex or text, take a snapshot to highlight changed bytes,
export to a file, and save up to 32 addresses.

Addresses are physical IOSU addresses. `cafe-debug regions` lists what's readable.

### Monitor

![Monitor](images/monitor.png)

- **CPU:** how busy each PowerPC core is, over the last 60 seconds. Install the `cpu-flusher` plugin
  for accurate readings when the program is mostly idle.
- **Hardware:** the bus clock and fan state from BSP, and a list of all 29 BSP values. Fan RPM and
  temperatures aren't available.
- **LED:** set the notification LED to a color for a few seconds, or until you restore it.
- **Frame captures:** per-frame timing from programs built to send it. **View demo** shows what it
  looks like with sample data.

## Files

![Files](images/files.png)

Browse the SD card, internal storage, USB and system storage, and download files. On the SD card you
can also upload files, create folders, and rename or delete entries; the other locations are
read-only. Delete asks first and removes a file or an empty folder. Uploads are checked on the card before they replace an existing file.
Cancellation or disconnect can leave a sibling file named `.cafe-debug-upload-*.tmp`. If the
connection drops during replacement, the previous file may have the matching `.bak` name.

## History

![Crash report](images/crash-report.png)

- **Crash report:** the latest crash, laid out like the console's crash screen. Pick your program's
  ELF to get source file and line for each frame. You can also open a saved crash log.
- **Crashes:** every recorded crash, filterable by program.
- **Sessions:** one entry per console boot, with its full log.
- **Console archive:** fetches the console's own archive of its last 100 fatal errors.

## Settings

Choose a light or dark theme, or follow the desktop with **System**, and an accent colour for
selection, headings and primary actions. **Text size** makes body text, labels and descriptions
Standard, Large (the default) or Larger. Turn interface sounds and
animations on or off, and pick the folders for run results.

Settings also opens before you connect: click **Settings** on the console picker, or press Ctrl+,.
**Back** or Esc returns to the picker.

When connected, **Agent** lets you change the crash handler, crash screen, crash LED and IOSU fault
screen. Each switch saves to [`agent.cfg` on the SD card](install.md#agent-settings). Restart the
console to apply changes. Turning off the handler keeps the crash screen choice for later. The
experimental `title_switch_log` can only be set in the file. If a save fails, reload the settings and inspect
the config and its `.new` and `.bak` recovery files on the SD card before editing by hand.

The app uses the Geist font and generated tones. If you have the console's own font (`CafeStd.ttf`)
or menu sounds (`SE_CMN_*.wav`, `SE_MEN_*.wav`), **Import font and sounds** uses them instead. Nothing
from the console is bundled.

## Environment variables

| Variable | Does |
|---|---|
| `WIIU_CONSOLE` | Default console address |
| `WIIU_AGENT_UPDATE_DIR` | Where to find the agent update, instead of `agent-update/` |
| `WIIU_WII_MODE_DIR` | Where to find `vwii-launch.wuhb`, instead of `wii-mode/` |
| `WIIU_UI_ASSETS` | Extra folder to look in for the font and sounds |
| `WIIU_UI_FONT_FAMILY` | Which family to use from `CafeStd.ttf` |

## Where data goes

Everything lives in `~/.local/share/cafe-debug/` (or `$XDG_DATA_HOME/cafe-debug`; on Windows
`%LOCALAPPDATA%\cafe-debug`):

| Folder | Contents |
|---|---|
| `sessions/` | One folder per console boot: `syslog.log`, `program.log`, `crashes/`, `session.json` |
| `archive/<console>/` | The console's fetched crash archive |
| `runs/` | Run results |
| `system-ui/` | Imported font and sounds |

<details>
<summary>Session file format</summary>

A new session starts when the console's uptime goes back by more than 5 seconds, which means it
rebooted. If the app restarts during the same boot, it keeps adding to the same session.

| File | Holds |
|---|---|
| `syslog.log`, `program.log` | One line per received line: local ISO 8601 time, a space, then the line. Receiver notes look like `==== text ====` |
| `crashes/<n>.txt` | The raw crash text |
| `crashes/<n>.json` | `n`, `time`, `title`, `detail`, `program`, `lifetime_number`, `agent_number` |
| `session.json` | `start`, `end`, `console`, `last_uptime_ms`, `programs`, `crashes` |

</details>

<details>
<summary>Frame capture format</summary>

Captures save as JSON, up to 8 MiB:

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

Times are in ticks at `tick_hz`. Frames don't overlap, and each zone falls inside a frame and names a
listed thread. Optional `resources` entries have `at`, `cpu_percent` (three values or null),
`mem1_used`, `mem1_total`, `mem2_used` and `mem2_total`. Limits: 5,000 frames, 20,000 zones,
256 threads.

The live UDP format isn't documented yet, and there's no client library yet.

</details>
