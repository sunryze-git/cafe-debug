# MCP server

`cafe-debug-mcp` is a Model Context Protocol server for AI clients and scripts. It offers the agent's
inspection functions, program launches and storage downloads as MCP tools. (Not to be confused with
IOS-MCP, the IOSU process the agent runs in.)

The server speaks newline-delimited JSON-RPC 2.0 over stdin and stdout, with MCP protocol version
`2024-11-05`. It supports `initialize`, `ping`, `tools/list` and `tools/call`, accepts batches, and
ignores the `notifications/initialized` and `notifications/cancelled` notifications. Input lines are
limited to 1 MiB. Tool calls run one at a time.

## Configuration

The server reads the console address from `WIIU_CONSOLE` in its environment: a host or `host:port`,
port 7970 by default. There is no built-in address; without it every tool except `bsp_catalog` fails
with "WIIU_CONSOLE is not set". Starting the server does not contact the console. It connects only when a
console tool is called, and closes the connection after each call.

For a client that takes an `mcpServers` object, with the release folder's binary:

```json
{
  "mcpServers": {
    "cafe-debug": {
      "command": "/path/to/cafe-debug-0.1.0-linux-x86_64/cafe-debug-mcp",
      "env": { "WIIU_CONSOLE": "192.168.1.20" }
    }
  }
}
```

With Claude Code, for example:

```sh
claude mcp add cafe-debug -e WIIU_CONSOLE=192.168.1.20 -- /path/to/cafe-debug-mcp
```

The agent serves one client at a time. Disconnect the desktop app (Change console or Disconnect) and stop
`cafe-debug watch` before using console tools. `run_program` and `launch_program` also need Aroma's
WIILOAD plugin on the console, and `run_program` needs the log ports 7965 (TCP) and 4405 (UDP) free on
the PC.

## Results and errors

A successful call returns the result as JSON twice: as text in `content` and as `structuredContent`. A
failed call returns `isError: true` with the error message as text. Arguments are checked before the
console is contacted; unknown argument names are refused.

## Tools

| Tool | Changes the console | Arguments |
|---|---|---|
| `console_info` | no | none |
| `crash_report` | no | none |
| `memory_regions` | no | none |
| `read_memory` | no | `address`, `length` |
| `list_sd` | no | `path`, `offset` |
| `download_sd_file` | no | `path`, `local_path`, `max_bytes` |
| `bsp_catalog` | no (offline) | none |
| `bsp_read` | no | `attribute` |
| `bsp_pulse_led` | LED | `color` or `value`, `duration_ms` |
| `bsp_restore_led` | LED | `ticket` |
| `bsp_led_status` | no | none |
| `launch_program` | starts a program | `program`, `timeout_seconds` |
| `run_program` | starts a program | `program`, `until`, `out`, `timeout_seconds`, `settle_seconds` |

The server has no tools to write memory, restart or power off the console; use the
[command line](cli.md) or the desktop app for those.

### console_info

Returns `agent` (the agent's name and build ID), `protocol_version` and `crashes_since_agent_start`.

### crash_report

Returns `crash_number` (0 when there was no crash since the agent started) and `text`, the system log
text the agent saved for the crash. Parse it with the [command line](cli.md#crash) (`crash --file`) for
a readable report.

### memory_regions

Returns `address_space` (`"IOSU"`) and `regions`, each with `start`, `end_exclusive` (hexadecimal
strings) and `method` (`kernel_read32` or `mcp_loads`).

### read_memory

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `address` | string | yes | IOSU address, decimal or `0x` hexadecimal, 1 to 10 characters |
| `length` | integer | yes | 0 to 16384 bytes |

Returns `address`, `length` and `hex` (bytes separated by spaces). The range must lie inside one range
from `memory_regions`; the agent refuses others ([protocol.md](protocol.md#readable-ranges)).

### list_sd

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `path` | string | yes | A canonical ASCII path, `/vol/external01` or below, at most 255 bytes |
| `offset` | integer | no | Where to continue, from a previous `next_offset`; default 0 |

Returns one page of at most 16 entries: `path`, `next_offset` (null at the end) and `entries`, each with
`name`, `directory` and `size`. Call again with `next_offset` for the next page.

### download_sd_file

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `path` | string | yes | A file below `/vol/external01` |
| `local_path` | string | yes | A new local file, 1 to 4096 bytes |
| `max_bytes` | integer | yes | Largest file accepted, at most 134217728 (128 MiB) |

Returns `remote_path`, `local_path` and `bytes_written`. The download has a five-minute deadline. It
never replaces an existing local path, fails when the file is larger than `max_bytes` or changes size
during the download, and removes the local file it created when it fails.

The MCP tools accept SD card paths only, although the agent and the command line also read the other
storage roots.

### bsp_catalog

Returns the fixed BSP attribute catalog: for each attribute its `id`, `name`, `entity` (BSP path) and
`size`. It does not contact the console. [protocol.md](protocol.md#hardware-bsp) has the table.

### bsp_read

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `attribute` | string | yes | A catalog name, such as `system_clock` or `os_version` |

Returns `attribute`, `id`, `entity`, `size` and `bytes_hex`. Values are raw: `system_clock` is not a
CPU or GPU frequency, and `fan_mode` is a control state, not a fan speed.

### bsp_pulse_led

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `color` | string | one of these two | `blue`, `red`, `purple` or `orange` |
| `value` | integer | one of these two | A raw LED byte, 0 to 63 (`0x3f`) |
| `duration_ms` | integer | no | 100 to 5000, or 0 to hold until `bsp_restore_led`; default 1000 |

Changes the physical notification LED, then restores the byte captured before the change when the
duration ends. Returns the `ticket`, `color`, `color_raw`, `duration_ms`, `held` and `state` (`queued`).
Agents built before held previews accept only blue, red and purple for 100 to 5000 ms.

### bsp_restore_led

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `ticket` | integer | yes | A ticket from `bsp_pulse_led`, 1 to 4294967295 |

Ends that queued or active preview early and writes back the original byte. Returns `ticket` and
`restore_requested`.

### bsp_led_status

Returns the last preview's `ticket`, `state` (`idle`, `queued`, `active`, `restored`, `failed` or
`cancelled`), `error`, `color_raw`, `original_raw` and `duration_ms`.

### launch_program

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `program` | string | yes | Local path to a `.rpx` or `.wuhb` |
| `timeout_seconds` | number | no | Greater than 0, at most 600; default 60 |

Uploads the program through Aroma's WIILOAD receiver with the built-in uploader, after checking that the
console has not crashed. Returns `program`, `bytes`, `elapsed_ms` and `execution_confirmed`, which is
always false: WIILOAD does not acknowledge that the program started. Use `run_program` to wait for the
program's output.

### run_program

| Argument | Type | Required | Meaning |
|---|---|---|---|
| `program` | string | yes | Local path to a `.rpx` or `.wuhb` |
| `until` | string | yes | Literal text the program writes to its log |
| `out` | string | yes | A new local folder for the logs and the result |
| `timeout_seconds` | number | no | Greater than 0, at most 600; default 60 |
| `settle_seconds` | number | no | 0 or more, less than the timeout; default 2 |

Runs the same engine as [`cafe-debug run`](cli.md#run) with the built-in uploader and the default
ports, and saves the same result folder. Returns `outcome`, `exit_code`, `elapsed_ms`,
`output_directory`, `matched_line` and `error`. It does not restart the console, and a timeout does not
stop the program.
