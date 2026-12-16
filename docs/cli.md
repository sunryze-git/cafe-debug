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
| [`display trace`](#display-trace) | Record the display controllers during a title switch |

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
cafe-debug sd put ./example.wuhb /vol/external01/wiiu/apps/example.wuhb
cafe-debug sd mkdir /vol/external01/backup
cafe-debug sd mv /vol/external01/wiiu/apps/example.wuhb /vol/external01/backup/example.wuhb
cafe-debug sd rm /vol/external01/backup/example.wuhb
```

`list` defaults to the SD card (`/vol/external01`). `get` never overwrites a local file. `list` and
`get` work on other storage roots too ([protocol.md](protocol.md#storage)).

`put`, `rm`, `mv` and `mkdir` work only below `/vol/external01`; the other roots are read-only. `put`
replaces an existing file and reads it back to check it. `rm` removes a file or an empty folder, `mv`
fails if the target exists, and `mkdir` needs the parent to exist. Older agents fail with "the
console's agent is too old for SD writes; update it".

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

### drc pair

```sh
cafe-debug drc pair start               # slot 1, 120 s
cafe-debug drc pair start --slot 0 --timeout 300
cafe-debug drc pair status
cafe-debug drc pair stop
```

`drc pair start` opens the console's GamePad pairing window, which pressing SYNC opens, and prints the
sync PIN the TV would show, with its symbols, the 8-digit WPS PIN and the DRH's MAC:

```
PIN: 2321 (diamond, club, diamond, heart)
WPS PIN: 23215678
DRH MAC: 18:2a:7b:cc:45:b9
Pairing window open for GamePad slot 1 (DRC1) for 120 s.
```

Give the PIN to the device that pairs, for example Vanilla's sync code. The window closes when a device
pairs, when the timeout ends, or with `drc pair stop`. Starting while a window is open fails with "a
pairing window is already open". See [GamePad pairing](protocol.md#gamepad-pairing) for what the slots
do to existing pairings.

### drc network

```sh
cafe-debug drc network
cafe-debug drc network --out gamepad-psk.txt
```

`drc network` prints the GamePad network's name (the SSID, `WiiU` and the DRH's MAC), its channel, the
authentication and encryption method numbers and the key's format, but never the key. `--out FILE`
writes the key and a newline to a new file, created with mode 0600 on Unix and default permissions on
Windows, and refuses to replace an existing one. On the tested console the key is 64 hex digits, which
are the WPA2 PSK itself, not a passphrase: give it to Wireshark as a `wpa-psk` key, or to wpa_supplicant
as `psk=` without quotes. The key comes from the
console's settings; whether syncing a GamePad changes it has not been checked, so read it again after a
sync.

### led

```sh
cafe-debug led
```

Shows whether the crash LED (blinking blue/red after a crash) is running, and any error.

### restart

```sh
cafe-debug restart
```

Restarts the console. Works after a crash too.

### display trace

```sh
cafe-debug display trace arm
cafe-debug display trace
```

`arm` asks the agent to record the display controllers through the next title switch
([protocol.md](protocol.md#display-trace)). Switch titles, then `display trace` prints each change:
its time after the switch began, the log line before it, and the TV's and GamePad's enable, control,
swap control, surface address, pitch and size.
