# Agent protocol

The IOSU agent listens on TCP port 7970 of the console and serves one client at a time. The PC side
of the protocol is `crates/protocol` (`frame.rs`, `message.rs`, `client.rs`); the agent side is
`console/agent/protocol.h` and `console/agent/server.c`. This page describes protocol version 1.

The console's log output does not use this connection. The PC sends a beacon to UDP 4445 of the
console, the console connects back to TCP 7965 with its system log, and programs send their own log to
UDP 4405 on the PC (see [install.md](install.md#ports)).

## Frames

Every message is a frame: an 8-byte header followed by `length` bytes of payload. All numbers are
big-endian.

| Offset | Size | Field |
|---|---|---|
| 0 | 2 | magic `0x5744` ("WD") |
| 2 | 1 | protocol version, 1 |
| 3 | 1 | message type |
| 4 | 4 | payload length, at most `0x10010` |

The PC sends requests. The agent answers each request with exactly one reply, whose type is the
request type with bit 7 set (`0x01` is answered by `0x81`, and so on), or with an `Error` message.
The agent also sends `Crash` events on its own.

## Requests and replies

`u8`, `u16`, `u32` and `u64` are unsigned, `i32` is signed. "Name" and "path" fields are a `u8`
length followed by that many bytes, with no terminator.

| Request | Request payload | Reply | Reply payload |
|---|---|---|---|
| `0x01` Hello | none | `0x81` | `u16` protocol version, `u16` 0, then the agent's name in ASCII |
| `0x02` ReadMemory | `u32` address, `u32` length (at most `0x10000`) | `0x82` | `u32` status (0 read, 1 refused), then on status 0 exactly `length` bytes |
| `0x03` CrashReport | none | `0x83` | `u32` crash number since the agent started (0: none yet), then the system log text the agent saved for it (at most 12 KiB) |
| `0x04` Restart | none | `0x84` | none. The agent then closes the connection and restarts the console: MCP suspends IOSU's services first, and `IOS_Shutdown(1)` ends it if that has not worked after 15 seconds |
| `0x05` ListSystemLogs | none | `0x85` | `u32` status, `u32` count, then per file: `u32` size, the 8-byte created and 8-byte modified words of the directory entry, and the name. At most 256 files |
| `0x06` ReadSystemLog | `u32` offset, `u32` length (at most `0x10000`), name | `0x86` | `u32` status, then on status 0 the bytes read, fewer than asked at the end of the file |
| `0x07` MemoryRegions | none | `0x87` | `u32` count, then per range: `u32` start, `u32` end (exclusive), `u32` read method (0 kernel read32, 1 MCP loads) |
| `0x08` LedStatus | none | `0x88` | `u32` state (0 waiting, 1 starting, 2 alternating, 3 failed, 4 disabled by `crash_led = off`), `i32` last error, `u32` verified transitions, `u32` last verified LED byte (0 to 255) |
| `0x09` ListSd | `u32` offset, `u16` limit (must be 16), path | `0x89` | `u32` status, `u32` next offset (`0xffffffff` at the end), `u32` count (at most 16), then per entry: `u32` size, `u32` directory flag (0 or 1), name |
| `0x0a` ReadSd | `u32` offset, `u32` length (at most `0x10000`), path | `0x8a` | `u32` status; on status 0, `u32` size of the whole file, then the bytes read, fewer at the end of the file |
| `0x0b` ReadBsp | `u32` attribute ID | `0x8b` | `i32` BSP status; on status 0, the attribute's bytes (exactly its catalog size) |
| `0x0c` PulseLed | `u32` LED byte (`0x00` to `0x3f`), `u32` duration in ms (100 to 5000, or 0 to hold until restored) | `0x8c` | `i32` status, `u32` ticket (0 unless status is 0) |
| `0x0d` BspLedStatus | none | `0x8d` | `u32` ticket, `u32` state, `i32` last error, `u32` requested byte, `u32` original byte, `u32` requested duration in ms |
| `0x0e` PowerOff | none | `0x8e` | none. The agent then closes the connection and turns the console off, in the same way as Restart |
| `0x0f` CpuTimes | none | `0x8f` | `u32` count (3), then per core 20 bytes: `u32` status, `u64` idle ticks, `u64` idle start time |
| `0x10` RestoreLed | `u32` ticket | `0x90` | `i32` status: 0 when the ticket's queued or active preview will restore the original byte, `-1004` otherwise |
| `0x11` WriteMemory | `u32` address (4-byte aligned), `u32` length (4 to 64, a multiple of 4), then exactly that many bytes | `0x91` | `u32` status (0 written, 1 refused), then on status 0 the bytes read back after the write |
| `0x12` FindThreads | `u32` start, `u32` end (exclusive), `u32` maximum count (1 to 256) | `0x92` | `u32` status (0 scanned, 1 refused), `u32` next, `u32` count, then `count` `u32` thread addresses in ascending order |
| `0x13` WriteSd | `u32` offset, `u32` length (at most `0x8000`), path, then exactly `length` data bytes | `0x93` | `u32` status, `u32` file size after the request (0 unless status is 0) |
| `0x14` RemoveSd | path | `0x94` | `u32` status |
| `0x15` RenameSd | old path, new path | `0x95` | `u32` status |
| `0x16` MakeSdDirectory | path | `0x96` | `u32` status |
| `0x18` ResetDrh | `u32` mode: 1 release, 3 hold, 4 reset | `0x98` | `i32` status (see [DRH reset](#drh-reset)) |
| `0x19` SetFanMode | `u32` value, 0 or 1 | `0x99` | `i32` status (see [Fan control](#fan-control)) |
| `0x1a` DisplayHeads | none | `0x9a` | for the TV's display controller and then the GamePad's, 7 `u32` registers (see [Display](#display)) |

Type `0x17` was DisplayTrace in 0.3.0 and 0.4.0 and is not reused.

Messages the agent sends without a request:

| Type | Payload | When |
|---|---|---|
| `0xc1` Crash | `u32` crash number | The crash screen has drawn a new crash; `CrashReport` returns its text |
| `0xff` Error | `u32` code | The agent cannot answer a request (see [Bad requests](#bad-requests)) |

A `Crash` event reaches only the client that is connected when the crash screen draws the crash. When
a client connects, the agent treats the current crash number as already announced, so a client that
connects later reads `CrashReport` instead.

## Status codes

| Reply | Status |
|---|---|
| ReadMemory, WriteMemory, FindThreads | 0 success, 1 refused. A refused reply carries only the status (FindThreads may also send `next` = start and count 0) |
| ListSystemLogs, ReadSystemLog | 0 success, 1 refused name, any other value is the console file system's (FSA) status |
| ListSd, ReadSd | 0 success, 1 refused path, any other value is the FSA status. A failed list has next offset `0xffffffff` and count 0; a failed read carries only the status |
| WriteSd, RemoveSd, RenameSd, MakeSdDirectory | 0 success, 1 refused (a path that is not below `/vol/external01`, or for WriteSd an offset that is not the file's current size), any other value is the FSA status. A WriteSd reply has size 0 unless the status is 0 |
| ReadBsp | 0 success, `-1002` unknown attribute, other nonzero values are the BSP service's errors |
| PulseLed, RestoreLed, BspLedStatus error | `-1003` busy (a preview is queued or active), `-1004` invalid value, duration or ticket, `-1005` unavailable after a crash or a failed LED worker |
| ResetDrh, SetFanMode | 0 success, `-1004` refused value, other nonzero values are the BSP service's errors |
| LedStatus last error | `-1001` means a readback did not match the written byte; other values are BSP errors |
| CpuTimes, per core | 0 ok, 1 idle contexts not found, 2 unreadable, 3 bad tag, 4 unstable. Ticks are 0 unless the status is 0 |
| Error code | 1 unknown type, 2 bad length, 3 bad magic or version |

BspLedStatus states: 0 idle, 1 queued, 2 active, 3 restored, 4 failed, 5 cancelled. The original byte
is valid once the LED worker has read it, so a preview cancelled or restored before it started can
report 0 there. Tickets skip 0 when they wrap.

## Memory access

Addresses are physical addresses in IOSU's view, not Cafe OS effective addresses. To inspect an
application buffer, get its physical address with `OSEffectiveToPhysical` on the PowerPC and flush it
with `DCFlushRange` before reading it through the agent. Reads are not an atomic snapshot.

### Readable ranges

`ReadMemory` refuses anything outside these ranges, because a read of unmapped memory makes IOSU
panic and loses the state the read was meant to show:

| Range (end exclusive) | Contents | Read with |
|---|---|---|
| `0x00000000..0x02000000` | MEM1 | the IOSU kernel's 32-bit read |
| `0x14000000..0x1d000000` | MEM2, the PowerPC's region below the IOS heap | MCP's own loads |
| `0x50000000..0x90000000` | MEM2, the foreground program's 1 GiB | MCP's own loads |

A read must lie inside one range; a read that crosses a boundary is refused. A length of 0 inside a
range returns no bytes. `MemoryRegions` returns this table without reading the ranges. The client
rejects truncated replies, wrong counts, empty or reversed ranges and unknown methods.

### Writable ranges

`WriteMemory` has its own table: the PowerPC application area, `0x50000000..0x90000000`, and root's
splash buffers, `0x17500000..0x17a64000` (TV at `0x17500000`, GamePad at `0x178c0000`, measured during a
title switch). MCP's stores there were measured to work on
2026-11-27. The whole `[address, address + length)` must lie inside it, the address must
be 4-byte aligned and the length 4 to 64 bytes in whole words; anything else is answered with status 1.
A payload whose size does not match its length field is answered with error 2.

The agent stores each word, flushes the IOSU data cache over the written lines so the bytes reach RAM,
then invalidates the lines and reads the range back into the reply. The PowerPC's caches are not
touched, so a PowerPC core can keep using a stale cached copy of the line until it is evicted. The
read-back shows what IOSU sees, not proof that the program sees the new bytes. The client refuses a
write of the wrong shape before sending it.

### Display

`DisplayHeads` returns GRPH_ENABLE, GRPH_CONTROL, GRPH_SWAP_CONTROL, GRPH_PRIMARY_SURFACE_ADDRESS, GRPH_PITCH,
GRPH_X_END and GRPH_Y_END of each display controller, as the hardware holds them. They say which buffer is on
the screen, whoever drew it: a program, the HOME Menu, a loading splash or the crash screen. The PC reads the
buffer with `ReadMemory`, undoes the GPU's tiling and orders the channels (`crates/protocol/src/display.rs`).
The agent closes the connection without a reply when one of its threads was stopped while it used the registers.

Reading takes longer than a frame lasts, so a moving picture can mix parts of several frames.

### Finding threads

`FindThreads` scans `[start, end)` for the word `0x74487244` ("tHrD"), the tag at offset `0x320` of an
`OSThread`, at 4-byte aligned addresses `p` with `p - 0x320 >= start`, and reports `p - 0x320`. Both
bounds must be 4-byte aligned, the span at most 64 MiB (`0x04000000`), and the range must lie inside one
readable range that is read with MCP loads (not MEM1). The agent yields to MCP's other threads after
every 1 MiB scanned. It stops after the requested count; `next` is then the first address not yet
scanned, or `end` when the whole range was scanned.

A scan does not report a thread whose tag lies past where it stopped, and a scan that starts at `next`
skips a thread that begins before it. The CLI therefore resumes `0x320` bytes before `next`. The tag word
also occurs in data that is not a thread, so callers filter the results (see `threads` in
[cli.md](cli.md#threads)).

## Files

### The fatal log archive

IOS-MCP keeps the logs of fatal errors in `/vol/system/logs`: `<n>.log` and `<n>.dsc`, with `n` the
console's lifetime count of fatal errors modulo 100, and `meta.bin`, which holds the count as a
big-endian `u32`. Only the last 100 crashes are kept.

- `ListSystemLogs` lists the regular files whose names `ReadSystemLog` accepts.
- `ReadSystemLog` accepts `meta.bin` and `<digits>.log` or `<digits>.dsc` with 1 to 3 digits, nothing
  else. The agent builds the path itself. Any other name is answered with status 1.
- The time words are passed on as the file system returns them; their unit and epoch are not known.
- Both requests open `/dev/fsa` for the request and close it and every handle afterwards. They open
  files with mode `"r"` and send only the FSA commands that open, read and close directories and files,
  `StatFile` and `SetPosFile`.

### Storage

`ListSd` and `ReadSd` read files below these roots, read-only:

| Root | Storage |
|---|---|
| `/vol/external01` | SD card |
| `/vol/storage_mlc01` | Internal storage (MLC) |
| `/vol/storage_usb01` | USB storage |
| `/vol/system` | System files |
| `/vol/system_slc` | System storage (SLC) |
| `/vol/storage_slccmpt01` | Wii storage |

A path must be ASCII, at most 255 bytes, start with one of the roots, and have no empty, `.` or `..`
components, backslashes or control bytes. A path ending in `/` is refused. Entries whose names fall
outside printable ASCII, or contain `/` or `\`, are left out of listings. A listing makes at most 1024
directory reads, then one more to check for the end; a longer folder returns an error.

Pagination reopens the folder and skips the earlier entries, so a folder that changes between pages can
show duplicates or omissions. Size checks across chunks cannot detect a change that keeps the size.

`/vol/external01` is mounted only for PowerPC processes. The agent reads the SD card through
MochaPayload's own mount in MCP, `/vol/storage_iosu_homebrew`, and mounts it there itself if it is
missing. Paths on the wire stay `/vol/external01`. Agents built before the other roots were added
answer them with status 1. The other roots are never written, renamed or deleted.

### Changing the SD card

`WriteSd`, `RemoveSd`, `RenameSd` and `MakeSdDirectory` change files below `/vol/external01` only.
Their paths follow the rules above, and the card root itself is refused: it cannot be removed, renamed,
replaced or created. Every other root is answered with status 1.

- `WriteSd` at offset 0 creates the file, or truncates it if it exists (FSA mode `"w"`), then writes the
  data; a length of 0 creates an empty file. At an offset above 0 the file must exist and its size must
  equal the offset (append only), otherwise the answer is status 1 and nothing is written. An upload
  sends consecutive chunks at offsets 0, then each chunk's end. The agent closes the file after each
  request, and the reply's size is the file's size after the write.
- `RemoveSd` removes a file or an empty folder.
- `RenameSd` renames or moves a file or folder within the card; it fails if the target exists.
- `MakeSdDirectory` creates one folder whose parent must exist.

The data of one `WriteSd` is at most `0x8000` bytes, so the whole frame stays within the frame limit
and an agent without SD writes can still answer with an unknown-type error.

## Hardware (BSP)

`ReadBsp` reads one attribute of a fixed catalog through `/dev/bsp` (`console/agent/bsp.c`,
`protocol::BspAttribute`). There is no generic BSP access, and no request sets clocks, power, EEPROM
or boot state. The only BSP writes are the notification LED, the DRH reset line and the fan control.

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
| 13 | `ppc_core0_properties` | `PPC[0]/CoreProperties` (cached) | 21 |
| 14 | `ppc_core1_properties` | `PPC[1]/CoreProperties` (cached) | 21 |
| 15 | `ppc_core2_properties` | `PPC[2]/CoreProperties` (cached) | 21 |
| 16 | `os_version` | `Sys/osVer` | 148 |
| 17 | `system_clock` | `Sys/ClockInfo` | 8 |
| 18 | `fan_mode` | `GPIO/FanSpeed` | 4 |
| 19 | `fan_power` | `GPIO/FanPower` | 4 |
| 20 | `power_failure_state` | `SMC/PowerFailureState` | 1 |
| 21 | `rtc_sram` | `RTC/RTC_SRAM` | 64 |
| 22 | `system_error` | `SMC/SystemError` | 8 |
| 23 | `drh_reset_support` | `CCRH/Summary` | 4 |
| 24 | `wake_timer` | `RTC/ONTMR_SET` | 4 |
| 25 | `wake_timer_enabled` | `RTC/ONTMR_EN` | 4 |
| 26 | `woke_by_timer` | `RTC/PONTMR_DTCT` | 4 |
| 27 | `off_timer` | `RTC/OFFTMR_SET` | 4 |
| 28 | `off_timer_enabled` | `RTC/OFFTMR_EN` | 4 |
| 29 | `ddr_counters` | `ddrperf/ctr_val` | 64 |

Values are raw bytes. `system_clock` is the `Sys/ClockInfo` result, not an Espresso CPU or GPU
frequency. `fan_mode` and `fan_power` are GPIO control states, not measured fan speed. No temperature
reading is exposed. `power_failure_state` holds the error bits MCP's event poller logs: 0x01 front USB,
0x02 rear USB, 0x04 POWER button and 0x08 EJECT button.

`rtc_sram` is the RTC's battery-backed memory, where MCP's fatal power-management handler saves a
diagnostic; its layout is not decoded. `system_error` reads SMC registers `0x61` to `0x68`, whose meaning
is not documented, nor whether reading them clears them. `drh_reset_support` is the flag IOS-BSP computes at startup from the board type and
revision; wiiubrew describes it as whether the board supports a DRH reset.

`wake_timer`, `wake_timer_enabled` and `woke_by_timer` are the RTC's power-on timer, its enable flag and
the flag for a power-on caused by it; `off_timer` and `off_timer_enabled` are the power-off timer, which
MCP uses as a watchdog by setting it to `rtc_counter` plus a period. Reading them is meant to establish
the timers' units; nothing writes them. `ddr_counters` holds the memory controller's 16 performance
counters as big-endian values; which events they count is not decoded.

### Notification LED previews

`PulseLed` queues a change of the notification LED to the agent's LED worker. The byte's bits are blue
on `0x20`, blue blink `0x10`, red on `0x08`, red blink `0x04`, orange on `0x02` and orange blink `0x01`
(the layout documented on wiiubrew); a blink shows only with its color bit set. The worker saves the
original byte, writes and reads back the requested byte, then restores and verifies the original when
the duration ends. Duration 0 holds the byte until `RestoreLed` with the preview's ticket, which also
ends a timed preview early; a queued preview that is restored is never written. Only one preview can be
queued or active at a time. A crash cancels the preview, because crash indication takes priority. A BSP
failure disables further LED writes after one attempt to restore the original byte. The worker runs
independently of the client connection.

`LedStatus` reports the crash LED, which alternates blue and red every 500 ms after a PowerPC crash
(see [console/agent/README.md](../console/agent/README.md)).

### DRH reset

`ResetDrh` writes the mode to `CCRH/Reset`, the reset line of the DRH, the console's GamePad radio host.
IOS-BSP drives the line through GPIO `CCRIO3` and `CCRIO12` with timing that depends on the board
revision; on some boards the write does nothing (wiiubrew's `/dev/bsp/CCRH` page). Mode 4 resets the
DRH and releases it, which is the value the system writes at startup. Mode 3 holds it in reset until
mode 1 or 4. The agent refuses mode 2, which puts the DRH in firmware-update mode, and any other value.
The reply comes after IOS-BSP finishes the sequence. The effect on connected GamePads has not been
tested.

### Fan control

`SetFanMode` writes 0 or 1 to `GPIO/FanSpeed`, the value `fan_mode` reads. It is a binary fan control;
which value is fast and which is slow has not been established, and the pin's polarity depends on the
board. The value stays until the next write or restart. MCP does not name the attribute, and it is not
known whether another process rewrites it.

## CPU times

`CpuTimes` returns, for each of the three PowerPC cores, the idle time Cafe OS accumulates in the idle
contexts it keeps in coreinit's data. The agent finds them by their tag `iDlEcNtX` and reads them
through the application-area range; it writes nothing. Ticks are in PowerPC timebase units,
62,156,250 Hz. Idle ticks cover finished idle periods; the idle start time is nonzero while the core's
idle loop is running. The agent has no PowerPC clock, so callers measure elapsed time with their own
clock between replies (`protocol::CpuMeter`).

The idle contexts live in the PowerPC's write-back cache, which IOSU does not see. The values are
current while something writes those lines back to RAM; under a light application they can be stale.
The optional `cpu-flusher` Aroma plugin writes them back every 100 ms.

A core reports a nonzero status while its contexts cannot be read, for example briefly while the
foreground application changes.

## Remote control

The optional `remote-control` Aroma plugin (`console/remote-control`, client in `crates/remote`) listens on
TCP port 7972 of the console while a program runs. It is not part of the agent, but uses the same frames.
It serves one client at a time and drops one that is silent for 30 seconds.

| Request | Request payload | Reply | Reply payload |
|---|---|---|---|
| `0x20` Hello | none | `0xa0` | `u32` version (1), `u64` title ID, then since the program started: `u32` GamePad reads, `u32` TV frames, `u32` GamePad frames. Then the plugin's name in ASCII |
| `0x21` Capture | `u32` screen (0 TV, 1 GamePad), `u32` how long to wait for a frame in ms (at most 10000) | `0xa1` | `u32` status, `u32` width, `u32` height, `u32` 1 if the values are linear light and need sRGB encoding, else 0 |
| `0x22` CaptureRows | `u32` first row, `u32` count | `0xa2` | `u32` status, then on status 0 the rows, 3 bytes (red, green, blue) per pixel. The rows must fit one frame |
| `0x23` Input | 1 to 256 steps of 24 bytes | `0xa3` | `u32` status, `u32` GamePad samples the program read with this input. Sent when the input has ended |
| `0x24` Program | none | `0xa4` | `u32` how long the program has run in ms, `u32` 1 when it is in front or 0 when the HOME Menu or a system message covers it, its name, its path from the root of the SD card. The name is empty for homebrew, the path for anything else |
| `0x25` Titles | `u32` first, `u32` limit (1 to 16) | `0xa5` | `u32` status, `u32` number of titles, `u32` count in this reply, then per title: `u64` ID, `u32` kind (0 game, 1 demo, 2 system, 3 Wii), name |
| `0x26` StartTitle | `u64` title ID, or 0 for the Wii U Menu | `0xa6` | `u32` status |
| `0x27` StartFile | a path from the root of the SD card, 1 to 255 bytes without a terminator | `0xa7` | `u32` status |

`Capture` copies the next frame the program hands to the display and keeps it for `CaptureRows` until the
next `Capture` or the end of the connection.

Each input step is:

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | duration in ms, at least 20. All steps together last at most 60000 |
| 4 | 4 | buttons, as `VPADButtons` of wut. SYNC and the stick direction bits are refused |
| 8 | 8 | left x, left y, right x, right y as `i16`, -32767 to 32767. Right and up are positive |
| 16 | 4 | touch x (0 to 853) and y (0 to 479) as `u16` |
| 20 | 4 | 1 to touch, else 0 |

A step ends when its time is over and the program has read it at least once. Input ends early, and
everything is released, when the client disconnects or sends anything else.

| Reply | Status |
|---|---|
| Capture, CaptureRows | 0 success, 1 the program drew no frame in time, 2 no memory for the copy, 3 refused |
| Input | 0 done, 1 refused, 2 ended because the program did not read the GamePad for 3 seconds, 3 the console gave no touch calibration |
| Titles | 0 success, 1 refused limit, 2 the console could not list them |
| StartTitle | 0 accepted, 1 no such title in Titles, 2 a Wii title, 3 the console could not list its titles, 5 the program is covered |
| StartFile | 0 accepted, 4 refused length or a NUL in the path, 5 as for StartTitle |

`Titles` leaves out what a user could not start, such as updates, add-on content, applets, account apps and the system updater. A program that the HOME Menu or a
system message covers would crash when it starts another one, so the plugin refuses with status 5. Names are
UTF-8, a `u8` length and that many bytes. Requests `0x24` to `0x27` came with version 0.2 of the plugin. An
older one answers them with `Error` code 1.

The plugin replies to `StartTitle` and `StartFile` before it asks the running program to exit, which then
closes the connection. A client sees the new program when Program reports less time than has passed since
the request. `StartFile` does not check that the file exists.

An unknown type, a wrong payload length and a bad header are answered as in [Bad requests](#bad-requests),
but every bad header, also one with too long a payload, gets `Error` code 3 and ends the connection.

## Bad requests

- A request with the wrong payload length for its type, a `ReadMemory`, `ReadSystemLog` or `ReadSd`
  length above `0x10000`, a `WriteSd` length above `0x8000`, a `ListSd` limit other than 16, or an unknown type: the agent answers with
  `Error` and keeps the connection.
- Bad magic or version: the agent answers `Error` code 3 and closes the connection. A payload length
  above `0x10010`: `Error` code 2, then it closes the connection, since it cannot find the next frame.

## Compatibility

Requests were added over time. An agent that predates a request answers it with `Error` code 1 (unknown
type) and keeps the connection, so clients can probe optional features. The CLI reports this as "this
agent needs an updated toolkit MochaPayload".

The Hello name has the form `cafe-debug iosu agent build:<build id>`, where the build ID is the SHA-256
fingerprint of the `console/agent` and `console/mochapayload` sources (`scripts/agent-build-id.py`). It
does not change with the protocol version, and it does not order builds.
