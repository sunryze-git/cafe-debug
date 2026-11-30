# MCP server

`cafe-debug-mcp` lets AI agents (Claude Code, Cursor, and others) read crashes, memory and files on
your console, and run programs on it. It speaks MCP over stdio.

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

The server connects to the console only while a tool is running. The agent accepts one client at a
time, so disconnect the desktop app and stop `cafe-debug watch` first.

## Tools

| Tool | Does | Changes the console |
|---|---|---|
| `console_info` | Agent name, protocol version, crash count | |
| `crash_report` | Raw text of the last crash | |
| `memory_regions` | Readable memory ranges | |
| `read_memory` | Read up to 16 KiB | |
| `list_sd` | List an SD card folder | |
| `download_sd_file` | Download a file from the SD card | |
| `bsp_catalog` | List the hardware values that can be read (works offline) | |
| `bsp_read` | Read one hardware value | |
| `bsp_led_status` | Status of the last LED change | |
| `bsp_pulse_led` | Set the notification LED for a while | LED |
| `bsp_restore_led` | Put the LED back | LED |
| `launch_program` | Upload and start a `.wuhb` or `.rpx` | starts a program |
| `run_program` | Like [`cafe-debug run`](cli.md#run): run and wait for a log line | starts a program |

`launch_program` and `run_program` need Aroma's WIILOAD plugin. `run_program` also needs ports 7965
and 4405 free on the PC.

The server can't write memory, restart or power off the console. Use the CLI or the app for those.

`crash_report` returns the raw log text. To turn it into a readable report, save it to a file and run
`cafe-debug crash --file crash.txt`.
