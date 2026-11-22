# Command line

`cafe-debug` talks to the agent on the console over the [agent protocol](protocol.md) and uploads
programs through Aroma's WIILOAD receiver.

```
cafe-debug [--console ADDR] <command> [arguments]
```

`ADDR` is a host name or IP address, optionally with `:port`; the port defaults to 7970. IPv6 addresses
work as `::1` or `[::1]:7970`. Without `--console`, the address comes from `$WIIU_CONSOLE`. There is no
built-in address: every command except `help` and `crash --file` fails without one.

`--console` may appear before or after the command. `-h`, `--help` and `help` print the usage text.
Numbers are decimal or `0x` hexadecimal (`0X` works too), up to `0xffffffff`.

Exit codes:

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | The command failed. One line goes to stderr, starting with `cafe-debug:` |
| 2 | The arguments are wrong. The error and the usage text go to stderr |
| 124 | `run` reached its timeout |

Examples on this page use `192.168.1.20` as the console:

```sh
export WIIU_CONSOLE=192.168.1.20
```

## Commands

| Command | Does |
|---|---|
| [`info`](#info) | Agent name, protocol version and crash count |
| [`regions`](#regions) | The IOSU address ranges the agent reads |
| [`led`](#led) | State of the crash LED worker |
| [`cpu [seconds]`](#cpu) | Busy share of each PowerPC core |
| [`read <address> <length> [--out FILE]`](#read) | Hex dump or raw copy of console memory |
| [`write <address> <hex bytes> [--yes]`](#write) | Write 4 to 64 bytes into the PowerPC application area |
| [`threads [--start ADDR] [--end ADDR] [--context]`](#threads) | Find `OSThread` structures |
| [`crash [--raw] [--elf FILE] [--file FILE]`](#crash) | The last crash report |
| [`restart`](#restart) | Restart the console |
| [`archive list`, `archive fetch <dir>`](#archive) | The console's fatal log archive |
| [`sd list [path]`, `sd get <path> <file>`](#sd) | Browse and download console storage |
| [`bsp ...`](#bsp) | Hardware attributes and notification LED previews |
| [`launch PROGRAM [--timeout SECONDS]`](#launch) | Upload and start a program |
| [`watch`](#watch) | Print each crash as it happens |
| [`run PROGRAM --until TEXT --out DIR [options]`](#run) | Upload a program, record its logs and wait for a marker |

Commands that need a newer agent than the one installed fail with "this agent needs an updated toolkit
MochaPayload". Install the matching agent (see [install.md](install.md)).

### info

```sh
cafe-debug info
```

Prints the agent's name (which includes its build ID), the protocol version and the number of crashes
since the agent started.

### regions

```sh
cafe-debug regions
```

Prints the agent's readable ranges with their exclusive ends and read methods. These are IOSU
addresses, not Cafe OS effective addresses ([protocol.md](protocol.md#readable-ranges)).

### led

```sh
cafe-debug led
```

Prints the crash LED worker's state (`waiting`, `starting`, `alternating` or `failed`), its last error,
the number of verified transitions and the last verified LED byte. Before a crash the state is
`waiting` with zero transitions and a byte of 0, which is a placeholder, not a reading.

### cpu

```sh
cafe-debug cpu        # 5 seconds
cafe-debug cpu 30
```

Prints the busy percentage of each of the three PowerPC cores once a second, for 1 to 3600 seconds
(default 5). The figure is time outside the idle loop for the whole core, including the system menu,
other processes and the kernel. While a core cannot be read, for example while an application starts,
a line says so and the measurement starts again when the reading returns. See
[protocol.md](protocol.md#cpu-times) for the source and its limits.

### read

```sh
cafe-debug read 0x50000000 0x100
cafe-debug read 0x50000000 0x200000 --out app.bin
```

Prints a hex dump of `length` bytes at `address`, or writes the raw bytes to `FILE` with `--out`.
Lengths above `0x10000` are read in several requests. The range must lie inside one readable range;
`regions` lists them.

### write

```sh
cafe-debug write 0x50098d28 d1e0d1e0          # prints what it would write, exits 1
cafe-debug write 0x50098d28 d1e0d1e0 --yes
```

Writes into the PowerPC application area, physical `0x50000000..0x90000000`. The address must be
4-byte aligned. The bytes are one string of 8 to 128 hex digits, a multiple of 8 (whole 32-bit words),
without `0x`.

Without `--yes` the command prints what it would write and exits with 1 without connecting. With
`--yes` it writes, prints the agent's read-back as a hex dump, and exits with 1 if the agent refused or
the read-back differs from the bytes written (it then prints both).

A write changes the running program. The PowerPC's caches are not touched, so a core can keep running
on its cached copy of the line; the read-back is IOSU's view after its own flush.

### threads

```sh
cafe-debug threads
cafe-debug threads --start 0x50000000 --end 0x51000000 --context
```

Finds `OSThread` structures in `0x50000000..0x90000000`, or in the range given by `--start` and `--end`
(4-byte aligned, end above start). It scans in pieces of 64 MiB with up to 256 threads each until the
end, and prints one line per thread:

- the physical address of the `OSThread`
- its state (byte `0x324`: none, ready, running, waiting or moribund), attr (`0x325`), id (`0x326`),
  suspend counter (`0x328`) and priority (`0x32c`)
- the entry point (`0x39c`) and the stack as `0x398-0x394` (end-start)
- the name. The name field (`0x5c0`) is an effective address; when it lies in `0x10000000..0x50000000`
  the CLI reads up to 64 bytes at physical +`0x40000000` and prints the string, otherwise the address in
  angle brackets

The tag the agent searches for also occurs in other data, so a hit is skipped unless its state is one
of the five above and its priority is 0 to 127. A summary of shown threads and tag hits goes to stderr.

`--context` adds `srr0` (`0x98`), `lr` (`0x8c`) and `r1` (`0x0c`) of the thread's saved context, and
marks the line when the context's `OSContxt` tag is missing.

### crash

```sh
cafe-debug crash
cafe-debug crash --elf build/game.elf
cafe-debug crash --raw
cafe-debug crash --file crash.txt --elf build/game.elf    # no console needed
```

Prints the last crash since the agent started, as the crash screen shows it: title, detail, location,
facts, stack trace, registers and MCP's lifetime crash count. If there was no crash it prints "no crash
since the agent started".

- `--raw` prints the crash number and the saved system log text instead.
- `--elf FILE` adds source files and lines from the program's ELF.
- `--file FILE` reads the system log text from a file and does not connect, so it needs no console
  address. With `--raw` it prints the file as text.

### restart

```sh
cafe-debug restart
```

Asks the agent to restart the console. It works after a PowerPC crash too.

### archive

```sh
cafe-debug archive list
cafe-debug archive fetch ./fatal-logs
```

The console keeps the logs of its last 100 fatal errors in `/vol/system/logs`
([protocol.md](protocol.md#the-fatal-log-archive)).

- `archive list` prints each file's name, size, and the created and modified time words of its
  directory entry in hexadecimal.
- `archive fetch <dir>` copies every listed file into `<dir>` (created when missing), overwriting files
  of the same name, and prints the lifetime count of fatal errors from `meta.bin`.

### sd

```sh
cafe-debug sd list
cafe-debug sd list /vol/external01/wiiu/apps
cafe-debug sd get /vol/external01/wiiu/apps/example.wuhb ./example.wuhb
```

- `sd list [path]` lists a folder, following all pages. The default is `/vol/external01`, the SD card.
  Each line shows `dir` or `file`, the size and the name.
- `sd get <path> <file>` downloads a file into a new local file. It refuses to overwrite an existing
  file, and fails if the remote size changes during the download.

Paths must be canonical (no `.`, `..`, empty components or trailing `/`). The SD card, internal storage,
USB storage, system storage and Wii storage roots are accepted; [protocol.md](protocol.md#storage) lists
them. Everything is read-only.

### bsp

```sh
cafe-debug bsp list                   # offline
cafe-debug bsp read system_clock
cafe-debug bsp read Sys/osVer
cafe-debug bsp led pulse blue         # 1000 ms
cafe-debug bsp led pulse red 3000
cafe-debug bsp led pulse 0x22 hold
cafe-debug bsp led restore 2
cafe-debug bsp led status
```

| Subcommand | Does |
|---|---|
| `bsp list` | Prints the fixed attribute catalog: ID, name, size and BSP path. Does not connect |
| `bsp read <name>` | Reads one attribute as raw hex bytes. `name` is a catalog name or its BSP path, such as `os_version` or `Sys/osVer` (the path is case-insensitive) |
| `bsp led pulse <color> [ms\|hold]` | Queues a notification LED preview and prints its ticket. `color` is `blue`, `red`, `purple`, `orange` or a raw byte from `0x00` to `0x3f`. The duration is 100 to 5000 ms (default 1000), or `hold` to keep it until restored |
| `bsp led restore <ticket>` | Ends that queued or active preview now and restores the original byte |
| `bsp led status` | Prints the last preview's ticket, state, error, requested byte, original byte and duration |

`pulse` and `restore` change the physical LED. `purple` is `0x28`, blue and red together, which is
the console's normal byte, so it often shows no change. Agents built before held previews accept only
blue, red and purple for 100 to 5000 ms and cannot restore early.

### launch

```sh
cafe-debug launch build/app.wuhb
cafe-debug launch build/app.rpx --timeout 20
```

Uploads a `.wuhb` or `.rpx` to Aroma's WIILOAD receiver (TCP 4299) with the built-in uploader, without
waiting for any log line and without opening log ports. It first checks with the agent that the console
has not crashed. The timeout is greater than 0 and at most 600 seconds (default 60) and accepts
fractions. It prints the bytes transferred; WIILOAD gives no acknowledgment, so it always reports that
execution was not confirmed. No result folder is written.

### watch

```sh
cafe-debug watch
```

Stays connected and prints each crash with its system log text when the agent announces it. It runs
until the connection is lost, which ends it with exit code 1. The agent serves one client at a time,
so no other client can connect while `watch` runs.

### run

```sh
cafe-debug run build/runner-target/runner-target.wuhb \
    --until 'runner-target: done' --timeout 25 --settle 3 --out runs/example
```

Uploads a program, records the console's logs, and waits for a literal text in the program's own log
followed by a settle window without a crash.

| Option | Default | Meaning |
|---|---|---|
| `--until TEXT` | required | Literal text to find in the program log (UDP 4405). Not a pattern. System log lines cannot satisfy it |
| `--out DIR` | required | A new folder for the results. An existing folder is refused; missing parents are created |
| `--timeout SECONDS` | 60 | Overall limit, greater than 0 and at most 86400. Fractions are accepted |
| `--settle SECONDS` | 2 | Time after both the match and upload completion that must pass without a crash. Must be less than the timeout |
| `--elf FILE` | none | The program's ELF, used for source lines in `crash-report.txt` |
| `--wiiload PATH` | `builtin` | An external uploader executable instead of the built-in one |
| `--syslog-port N` | 7965 | TCP port the console connects to with its system log |
| `--program-port N` | 4405 | UDP port for the program's log |
| `--beacon-port N` | 4445 | UDP port of the console that receives the log beacon (1 to 65535) |

Each option may be given once. The port options exist mainly for host tests. No shell command is built
from the arguments.

The timeout covers name resolution, the agent check, the upload and the wait; cleanup can add a short
delay. A timeout does not stop or restart the program on the console. If an upload is interrupted, the
receiver on the console can be left waiting, and the runner does not restart the console.

Before uploading, the runner binds the log ports and accepts log traffic only from the console's
address. Close other log receivers and agent clients first, including the desktop app; the runner
refuses a busy port rather than share it. It refuses to upload when the agent reports an existing
crash.

UDP log lines do not say which program sent them, so choose a marker specific to the program. Success
means the marker arrived and the settle window passed without a reported crash; it does not prove that
the program exited, or rule out a later crash.

The agent's crash events and a final crash-count check override a pending match. Then the run saves
`crash.txt` (the agent's text) and `crash-report.txt` (the readable report, with source lines when
`--elf` is given). They hold the text available when the crash was detected.

The result folder contains:

| File | Contents |
|---|---|
| `result.json` | Schema version 1: console, program, marker, timeout and settle, start time, elapsed time, `outcome`, whether the upload completed, the matched line, the crash number, the error and the list of artifacts |
| `aroma.log`, `game.log` | The system log and the program log, created when capture starts |
| `wiiload.stdout.log`, `wiiload.stderr.log` | Output of an external uploader, when one is used |
| `crash.txt`, `crash-report.txt` | Present after a crash |

Early failures, such as a refused agent check, can leave a result without log files. The outcome is
one of `matched`, `crashed`, `timeout`, `upload_failed`, `connection_lost`, `failed` or `cancelled`
(the last only from the desktop app). The CLI prints the outcome and the results folder, and exits
with 0 for `matched`, 124 for `timeout` and 1 otherwise.
