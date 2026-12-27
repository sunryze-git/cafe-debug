# MCP server

`cafe-debug-mcp` lets AI agents (Claude Code, Cursor, and others) read crashes, memory and files on
your console, run programs on it, and see and use what is on its screens. It speaks MCP over stdio.

## Setup

Point your client at the binary and set `WIIU_CONSOLE`.

Claude Code:

```sh
claude mcp add cafe-debug -e WIIU_CONSOLE=192.168.1.20 -- /path/to/cafe-debug-mcp
```

Clients that use an `mcpServers` config:

```json
{
  "mcpServers": {
    "cafe-debug": {
      "command": "/path/to/cafe-debug-mcp",
      "env": { "WIIU_CONSOLE": "192.168.1.20" }
    }
  }
}
```

The server answers several calls at once and lets a client cancel one. It connects to the console only while a
tool is running, except for `read_logs`, which keeps receiving the logs for 10 minutes after its last call.
The agent and the `remote-control` plugin each accept one client at a time, so disconnect the desktop app and stop
`cafe-debug watch` first. The desktop app does not use the plugin, so the tools that need only the plugin work
while it is connected.

## Tools

"Plugin" tools need the `remote-control` plugin ([setup](install.md#remote-control)), version 0.2 for starting
and listing titles. Aroma's WIILOAD plugin receives the uploads of `launch_program` and `run_program`.

| Tool | Does | Needs | Changes the console |
|---|---|---|---|
| `console_status` | What is running, whether it draws, and what to do when something is wrong. Never fails | | |
| `screenshot` | What is on the TV or the GamePad, as an image | agent or plugin | |
| `press_buttons`, `move_stick`, `touch`, `input_sequence` | GamePad input, and a screenshot after it when asked | plugin | GamePad input |
| `list_titles` | Installed titles with names and IDs | plugin | |
| `start_title` | Start an installed title | plugin | leaves the program |
| `start_sd_program` | Start homebrew that is on the SD card | agent, plugin | leaves the program |
| `go_to_menu` | Return to the Wii U Menu | plugin | leaves the program |
| `launch_program` | Upload and start a `.wuhb` or `.rpx` | agent, WIILOAD | leaves the program |
| `run_program` | Like [`cafe-debug run`](cli.md#run): upload, start and wait for a log line | agent, WIILOAD, log ports | leaves the program |
| `read_logs` | The console's log since the last call | log ports | |
| `crash_report` | Why the program crashed, or an earlier crash from the console's archive | agent | |
| `restart_console` | Restart, and wait until the menu is back | agent | restarts it |
| `memory_regions`, `read_memory` | Read up to 16 KiB of physical memory | agent | |
| `list_sd`, `download_sd_file` | List and copy files from the SD card | agent | |
| `bsp_catalog`, `bsp_read` | Raw hardware values. The catalog works offline | agent | |
| `bsp_pulse_led`, `bsp_restore_led`, `bsp_led_status` | Show a colour on the front LED for a while | agent | LED |

`run_program` and `read_logs` need ports 7965 and 4405 free on the PC, so only one program on the PC can
receive the logs. `run_program` ends the receiving that `read_logs` started.

### Seeing and using a program

- Input is merged with the real GamePad, which keeps working. It works only in programs that read the
  GamePad. A program that reads only a Wii Remote or a Pro Controller does not see it.
- Each input tool returns once the program has read the input, with the number of GamePad samples that had
  it. Input lasts at most 60 seconds, and ends when the call is cancelled.
- A press lasts 100 ms unless `duration_ms` says otherwise. Every step reaches the program at least once,
  however slowly it runs.
- Touch positions are pixels of the 854x480 GamePad screen, and GamePad images always have that size.
- `home` reaches the program, but does not open the HOME Menu. `go_to_menu` leaves a program instead.
- Calls that show, use or change the program run in the order they are sent.
- `screenshot` returns a frame of the program when it draws one. While a program loads, behind the HOME Menu and after
  a crash, it returns what the screen shows, and `note` says so. The agent reads that from the display's buffer in
  about 5 seconds for the TV, so a moving picture can mix parts of several frames.

### Starting and leaving programs

The tools that start something return once it draws its first frame. When that takes longer than `wait_seconds`
(50 unless given), they return with `drawing` or `started` false, and `console_status` shows how it goes on.
Whatever the running program has not saved is lost. Wii titles can't be started, since neither the agent nor
the plugin runs in Wii mode.

While the HOME Menu or a system message, such as a required update, covers the program, `console_status` says
`covered`. Input does not reach the message and nothing can be started, because that would crash the program. A person
must close it, or `restart_console` ends it.

A start or an upload first waits until the change before it is over. When the plugin is off, `launch_program` and
`run_program` can't tell that the program is covered, and Aroma's WIILOAD plugin then crashes it.

Homebrew runs inside Health and Safety Information. When that title itself is started straight from homebrew, Aroma
still gives the homebrew's path, so `program` names the homebrew although Health and Safety Information runs.

`list_titles` leaves out the account apps, such as User Settings and Notifications. They expect arguments from
the system: without them, some crash or leave an error that only a restart ends.

After a crash, `restart_console` makes the console usable again. The server can't write memory, change the SD card
or power off the console. Use the CLI or the app for those.
