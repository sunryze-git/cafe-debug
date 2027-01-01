# Command line

```
cafe-debug [--console ADDR] <command> [arguments]
```

`ADDR` is a host or IP, with an optional `:port` (default 7970). Set `WIIU_CONSOLE` to skip
`--console`:

```sh
export WIIU_CONSOLE=192.168.1.20
```

Numbers can be decimal or `0x` hex. `cafe-debug help` prints the usage.

| Exit code | Meaning |
|---|---|
| 0 | Success |
| 1 | The command failed |
| 2 | Bad arguments |
| 124 | `run` timed out |

## Commands

| Command | Does |
|---|---|
| [`info`](#info) | Agent name, protocol version, crash count |
| [`crash`](#crash) | The last crash |
| [`watch`](#watch) | Print crashes as they happen |
| [`launch`](#launch) | Upload and start a program |
| [`run`](#run) | Upload a program, record logs, wait for a marker |
| [`read`](#read) | Dump console memory |
| [`write`](#write) | Write to the running program's memory |
| [`threads`](#threads) | List the program's threads |
| [`regions`](#regions) | Memory ranges the agent can read |
| [`sd`](#sd) | Browse, download and change console storage |
| [`archive`](#archive) | The console's crash archive |
| [`cpu`](#cpu) | Per-core CPU use |
| [`bsp`](#bsp) | Hardware readings and LED control |
| [`led`](#led) | Crash LED status |
| [`restart`](#restart) | Restart the console |

If a command fails with "this agent needs an updated toolkit MochaPayload", the agent on the console
is too old. [Update it](install.md#updating-the-agent).

### info

```sh
cafe-debug info
```

### crash

```sh
cafe-debug crash
cafe-debug crash --elf build/game.elf                    # add source lines
cafe-debug crash --raw                                   # the raw log text
cafe-debug crash --file crash.txt --elf build/game.elf   # parse a saved log, no console needed
```

Prints the last crash since boot: what happened, where, the stack trace and registers.

### watch

```sh
cafe-debug watch
```

Stays connected and prints each crash as it happens. Exits with 1 when the connection drops.

### screenshot

```sh
cafe-debug screenshot tv tv.png
cafe-debug screenshot gamepad gamepad.png
```

Saves the next frame the program shows on that screen as a PNG. It doesn't overwrite a file. Needs the
[`remote-control` plugin](install.md#remote-control), but not the agent.

### input

```sh
cafe-debug input a
cafe-debug input l+r:500 wait:200 touch=427,240 left=0,1:1000
```

Sends GamePad input to the running program, one step after the other, and prints how many GamePad samples
of the program had it. Needs the [`remote-control` plugin](install.md#remote-control).

A step is what to hold, joined by `+`, then optionally `:` and a time in ms (20 or more, 100 by default).
All steps together last at most 60 seconds.

| Part | Holds |
|---|---|
| `a` `b` `x` `y` `l` `r` `zl` `zr` `plus` `minus` `home` `tv` | A button. `home` does not open the HOME Menu |
| `up` `down` `left` `right` | The D-pad |
| `stick_l` `stick_r` | A stick pressed in |
| `left=X,Y` `right=X,Y` | A stick's position, from -1 to 1. Right and up are positive |
| `touch=X,Y` | A touch, in pixels of the 854x480 GamePad screen |
| `wait` | Nothing |

### launch

```sh
cafe-debug launch build/app.wuhb
cafe-debug launch build/app.rpx --timeout 20
```

Uploads a `.wuhb` or `.rpx` through Aroma's WIILOAD plugin. WIILOAD doesn't report whether the program
started. Use `run` if you need to know.

### run

```sh
cafe-debug run build/app.wuhb --until 'app: done' --out runs/test1
```

Uploads a program, records the system and program logs, and waits until the `--until` text shows up in
the program's log. It then waits a little longer (`--settle`) to make sure there's no crash right
after.

| Option | Default | |
|---|---|---|
| `--until TEXT` | required | Literal text to wait for in the program log |
| `--out DIR` | required | New folder for the results |
| `--timeout SECONDS` | 60 | Give up after this long |
| `--settle SECONDS` | 2 | How long to watch for a crash after the match |
| `--elf FILE` | | Your program's ELF, for source lines in crash reports |
| `--wiiload PATH` | built-in | Use an external uploader |

The output folder has `result.json`, `aroma.log` (system log), `game.log` (program log), and
`crash.txt` / `crash-report.txt` after a crash.

The `outcome` in `result.json` is one of `matched`, `crashed`, `timeout`, `upload_failed`,
`connection_lost` or `failed`. The exit code is 0 for `matched`, 124 for `timeout` and 1 for anything
else, so `run` works well in CI.

Notes:

- Close the desktop app first. `run` needs the agent connection and the log ports to itself.
- Pick a marker only your program prints. The program log doesn't say which program sent a line.
- A timeout doesn't stop the program on the console.

### read

```sh
cafe-debug read 0x50000000 0x100                    # hex dump
cafe-debug read 0x50000000 0x200000 --out app.bin   # raw bytes to a file
```

The range has to be inside one of the ranges `regions` lists.

### write

```sh
cafe-debug write 0x50098d28 d1e0d1e0          # dry run: shows what it would write
cafe-debug write 0x50098d28 d1e0d1e0 --yes
```

Writes whole 32-bit words (4 to 64 bytes) into the running program, at `0x50000000..0x90000000`. The
address must be 4-byte aligned. It reads the bytes back afterwards and fails if they don't match.

The PowerPC caches aren't flushed, so a core may keep using its cached copy for a while.

### threads

```sh
cafe-debug threads
cafe-debug threads --start 0x50000000 --end 0x51000000 --context
```

Scans memory for `OSThread` structures and prints each thread's address, state, ID, priority, entry
point, stack and name. `--context` adds `srr0`, `lr` and `r1` from its saved context.

### regions

```sh
cafe-debug regions
```

Lists the IOSU address ranges the agent can read. These are physical addresses, not Cafe OS virtual
addresses.

### sd

```sh
cafe-debug sd list
cafe-debug sd list /vol/external01/wiiu/apps
cafe-debug sd get /vol/external01/wiiu/apps/example.wuhb ./example.wuhb
cafe-debug sd pull /vol/system_slc/rights ./dumps/system/rights
cafe-debug sd put ./example.wuhb /vol/external01/wiiu/apps/example.wuhb
cafe-debug sd mkdir /vol/external01/backup
cafe-debug sd mv /vol/external01/wiiu/apps/example.wuhb /vol/external01/backup/example.wuhb
cafe-debug sd rm /vol/external01/backup/example.wuhb
```

`list` defaults to the SD card (`/vol/external01`). `get` never overwrites a local file. `list`, `get`
and `pull` work on other storage roots too ([protocol.md](protocol.md#storage)).

`pull` copies a directory tree, including empty folders, into a local folder:

- A local file with the same size as the console's is kept. Contents are not compared, so pull into a
  new folder to get files that changed without changing size.
- A local file with a different size is replaced.
- Each download goes to `<name>.part` and gets its name once it is complete, so an interrupted pull can
  be run again.
- A file or folder that cannot be read or written is reported, the rest are still copied, and the
  command fails. A lost connection stops it.
- Entries that the agent leaves out of listings ([protocol.md](protocol.md#storage)) are not copied and
  not reported.

`put`, `rm`, `mv` and `mkdir` work only below `/vol/external01`; the other roots are read-only. `put`
replaces an existing file and reads it back to check it. `rm` removes a file or an empty folder, `mv`
fails if the target exists, and `mkdir` needs the parent to exist. Older agents fail with "the
console's agent is too old for SD writes. Update it".

### archive

```sh
cafe-debug archive list
cafe-debug archive fetch ./fatal-logs
```

The console keeps logs of its last 100 fatal errors. `fetch` copies them all into a folder.

### cpu

```sh
cafe-debug cpu       # 5 seconds
cafe-debug cpu 30
```

Prints how busy each PowerPC core is, once a second. This includes everything on the core, not just
your program. Install the `cpu-flusher` plugin for accurate numbers when the program is mostly idle.

### bsp

```sh
cafe-debug bsp list                     # works offline
cafe-debug bsp read system_clock
cafe-debug bsp led pulse blue           # 1 second
cafe-debug bsp led pulse red 3000
cafe-debug bsp led pulse orange hold    # until restored
cafe-debug bsp led restore 2            # ticket number from pulse
cafe-debug bsp led status
cafe-debug bsp drh reset                # reset the GamePad radio
cafe-debug bsp drh hold                 # hold it in reset
cafe-debug bsp drh release
cafe-debug bsp fan 1                    # set the fan control; `bsp read fan_mode` shows it
```

`bsp read` prints raw bytes. `system_clock` isn't the CPU speed, and `fan_mode` isn't the fan speed.

LED colors are `blue`, `red`, `purple`, `orange` or a raw byte `0x00`–`0x3f`. Purple is the console's
normal color, so it often looks like nothing changed.

`bsp drh` drives the reset line of the DRH, the console's GamePad radio (see
[DRH reset](protocol.md#drh-reset)).

`bsp fan` sets the fan control to 0 or 1 until the next change or restart. Which value is fast is not
known yet, so check the fan's sound and the console's temperature after changing it.

### led

```sh
cafe-debug led
```

Shows whether the crash LED (blinking blue/red after a crash) is running, and any error.

### restart

```sh
cafe-debug restart
```

Restarts the console, including after a crash. IOSU finishes writing to storage first. If that takes
more than 15 seconds, the console restarts anyway.

```sh
cafe-debug restart --force
```

Resets the console at once, without waiting for IOSU. Anything it has not written to storage yet is lost,
and files that are being written can be damaged. The agent must still answer. An agent that is too old
for `--force` refuses it, and the console keeps running.
