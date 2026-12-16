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
| `0x04` Restart | none | `0x84` | none. The agent then closes the connection and restarts the console with `IOS_Shutdown(1)` |
| `0x05` ListSystemLogs | none | `0x85` | `u32` status, `u32` count, then per file: `u32` size, the 8-byte created and 8-byte modified words of the directory entry, and the name. At most 256 files |
| `0x06` ReadSystemLog | `u32` offset, `u32` length (at most `0x10000`), name | `0x86` | `u32` status, then on status 0 the bytes read, fewer than asked at the end of the file |
| `0x07` MemoryRegions | none | `0x87` | `u32` count, then per range: `u32` start, `u32` end (exclusive), `u32` read method (0 kernel read32, 1 MCP loads) |
| `0x08` LedStatus | none | `0x88` | `u32` state (0 waiting, 1 starting, 2 alternating, 3 failed, 4 disabled by `crash_led = off`), `i32` last error, `u32` verified transitions, `u32` last verified LED byte (0 to 255) |
| `0x09` ListSd | `u32` offset, `u16` limit (must be 16), path | `0x89` | `u32` status, `u32` next offset (`0xffffffff` at the end), `u32` count (at most 16), then per entry: `u32` size, `u32` directory flag (0 or 1), name |
| `0x0a` ReadSd | `u32` offset, `u32` length (at most `0x10000`), path | `0x8a` | `u32` status; on status 0, `u32` size of the whole file, then the bytes read, fewer at the end of the file |
| `0x0b` ReadBsp | `u32` attribute ID | `0x8b` | `i32` BSP status; on status 0, the attribute's bytes (exactly its catalog size) |
| `0x0c` PulseLed | `u32` LED byte (`0x00` to `0x3f`), `u32` duration in ms (100 to 5000, or 0 to hold until restored) | `0x8c` | `i32` status, `u32` ticket (0 unless status is 0) |
| `0x0d` BspLedStatus | none | `0x8d` | `u32` ticket, `u32` state, `i32` last error, `u32` requested byte, `u32` original byte, `u32` requested duration in ms |
| `0x0e` PowerOff | none | `0x8e` | none. The agent then closes the connection and turns the console off with `IOS_Shutdown(0)` |
| `0x0f` CpuTimes | none | `0x8f` | `u32` count (3), then per core 20 bytes: `u32` status, `u64` idle ticks, `u64` idle start time |
| `0x10` RestoreLed | `u32` ticket | `0x90` | `i32` status: 0 when the ticket's queued or active preview will restore the original byte, `-1004` otherwise |
| `0x11` WriteMemory | `u32` address (4-byte aligned), `u32` length (4 to 64, a multiple of 4), then exactly that many bytes | `0x91` | `u32` status (0 written, 1 refused), then on status 0 the bytes read back after the write |
| `0x12` FindThreads | `u32` start, `u32` end (exclusive), `u32` maximum count (1 to 256) | `0x92` | `u32` status (0 scanned, 1 refused), `u32` next, `u32` count, then `count` `u32` thread addresses in ascending order |
| `0x13` WriteSd | `u32` offset, `u32` length (at most `0x8000`), path, then exactly `length` data bytes | `0x93` | `u32` status, `u32` file size after the request (0 unless status is 0) |
| `0x14` RemoveSd | path | `0x94` | `u32` status |
| `0x15` RenameSd | old path, new path | `0x95` | `u32` status |
| `0x16` MakeSdDirectory | path | `0x96` | `u32` status |
| `0x17` DisplayTrace | `u32` action: 0 reads the last trace, any other value arms a trace of the next title switch | `0x97` | `u32` revision, `u32` count (0 when arming, at most 64), count records of 120 bytes, `u32` revision again (see [Display trace](#display-trace)) |
| `0x18` ResetDrh | `u32` mode: 1 release, 3 hold, 4 reset | `0x98` | `i32` status (see [DRH reset](#drh-reset)) |
| `0x19` SetFanMode | `u32` value, 0 or 1 | `0x99` | `i32` status (see [Fan control](#fan-control)) |
| `0x1a` StartDrcPairing | `u32` slot (0 or 1), `u32` seconds (1 to 600) | `0x9a` | `i32` status, then the pairing code (see [GamePad pairing](#gamepad-pairing)) |
| `0x1b` StopDrcPairing | none | `0x9b` | `i32` status |
| `0x1c` DrcPairingStatus | none | `0x9c` | `i32` status, `u32` WPS status, `u32` GamePads served, then the pairing code |
| `0x1d` DrcWlanSettings | none | `0x9d` | `i32` status, the 113 bytes of the DRH's WLAN settings, 3 bytes of padding (see [GamePad network](#gamepad-network)) |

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
| StartDrcPairing, StopDrcPairing, DrcPairingStatus | 0 success, `-1004` refused slot or timeout, `-1` no shared memory, other negative values are from opening `/dev/ccr_cdc` or IOS-PAD's answer (`0xffe31b5e` a window is already open, `0xffe31b5a` no window is open) |
| DrcWlanSettings | 0 success, `-1` no shared memory, other negative values are from opening `/dev/ccr_cdc` or IOS-PAD's answer |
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
title switch; see [Display trace](#display-trace)). MCP's stores there were measured to work on
2026-11-27. The whole `[address, address + length)` must lie inside it, the address must
be 4-byte aligned and the length 4 to 64 bytes in whole words; anything else is answered with status 1.
A payload whose size does not match its length field is answered with error 2.

The agent stores each word, flushes the IOSU data cache over the written lines so the bytes reach RAM,
then invalidates the lines and reads the range back into the reply. The PowerPC's caches are not
touched, so a PowerPC core can keep using a stale cached copy of the line until it is evicted. The
read-back shows what IOSU sees, not proof that the program sees the new bytes. The client refuses a
write of the wrong shape before sending it.

### Display trace

`DisplayTrace` records what the display controllers do during a title switch. Once armed, the agent waits
for the next `KiPrepareTitleAsync` line in the system log. Then for 8 s it reads these registers of the
TV's (D1) and the GamePad's (D2) controller every 5 ms: GRPH enable (`0x6100`), control (`0x6104`), swap
control (`0x610c`), primary surface address (`0x6110`), pitch (`0x6120`) and X/Y end (`0x6134`,
`0x6138`). It keeps a record whenever one of them changed, at most 64, and stops early when a crash
starts so that the crash screen follows as usual. One arm records one switch. When not armed it reads no
display register.

A record is `u32` step (5 ms each since the switch's first line), `u32` system log ring offset, 6 `u32`
registers for the TV then 6 for the GamePad (enable, control, swap control, surface address, pitch, and
X end << 16 | Y end), and the system log line written before the change, zero-padded to 64 bytes. The
revision is odd while a trace records. The two revision words differ when a new trace started while the
reply was sent.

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
`protocol::BspAttribute`). There is no generic BSP access, and no request sets fans, clocks, power,
EEPROM or boot state. The only BSP writes are the notification LED, the DRH reset line and the fan control.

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
board. The value stays until the next write or restart. MCP does not name the attribute, but whether another
process rewrites it is not known.

## GamePad pairing

The pairing requests send the `/dev/ccr_cdc` ioctls that nn_ccr's `CCRSysStartPairing`,
`CCRSysStopPairing` and `CCRSysGetPincode` send through nsysccr (`console/agent/ccr.c`). IOS-PAD
forwards them to the DRH, the console's GamePad radio:

| ioctl | nsysccr | DRH service/method | Use |
|---|---|---|---|
| 201 | `CCRCDCGetMacAddress(DRH)` | 2/1 | The DRH's MAC, for the PIN |
| 206 | `CCRCDCWpsStartEx` | 2/6 | Opens the WPS registrar |
| 207 | `CCRCDCWpsStop` | 2/7 | Closes it |
| 208 | `CCRCDCWpsStatus` | 2/8 | WPS status |
| 212 | `CCRCDCGetMultiDrc` | 2/14 | GamePads the DRH serves |

The pairing code is `u32` code, the DRH's 6-byte MAC and 2 bytes of padding. The code is the PIN the TV
shows after SYNC: the four 2-bit fields of the MAC's last byte, high bits first, each a digit from 0 to 3
(spade, heart, diamond, club). It is fixed for a console. The WPS PIN the registrar uses is the code
followed by `5678`, which is also what Vanilla sends. StartDrcPairing reports the code once the MAC was
read, even when the window did not open.

WPS status is 0 while no window is open and 1 while one is open; it returns to 0 when the window times
out, and within about 2 seconds of StopDrcPairing. wut names 0, 1 and 2 paired, searching and pairing;
2 has not been seen.

The slot is `CCRCDCWpsArgs.pairDestination` minus 2: slot 0 is `DRC0`, the main GamePad, and slot 1 is
`DRC1`, the second GamePad of two-GamePad games. What the code shows about existing pairings, not yet
confirmed with a device pairing:

- The DRH keeps one paired MAC per slot, and nn_ccr's `CCRSysInvalidatePairing` forgets the main GamePad
  only by setting slot 0's station ID to a dummy MAC. A device that pairs in slot 0 therefore takes the
  main GamePad's place, and that GamePad has to be synced again. Pairing in slot 1 leaves slot 0 alone.
- The DRH accepts the slot 1 GamePad only while it serves two GamePads (DrcPairingStatus's count is 2),
  which games that use two GamePads set. With a count of 1, a device paired in slot 1 is not expected to
  get a session or a video stream.
- nn_ccr writes no pairing data to the console's settings; the pairing lives in the DRH.

The agent does not show the pairing message on connected GamePads or mute their screens, which
`CCRSysStartPairing` also does.

## GamePad network

DrcWlanSettings sends ioctl 105, nsysccr's `CCRCDCGetWlanSettings`, which IOS-PAD forwards to the DRH as
service 1 method 5 with a 0xc8-byte block instead of 0x128. The DRH answers with its copy of the
console's `slc:ccr.cdc.config.wlan_settings`, which IOS-PAD sends it with method 2 every time the DRH
attaches. The settings are zero unless the status is 0. Their layout, from the field names IOS-PAD reads:

| Offset | Size | Field |
|---|---|---|
| 0 | 1 each | `enable_radio`, `tx_power_level`, `rx_threshold`, `rate_adaption`, `packet_retry`, `packet_aggregation` |
| 6 | 3 | `country_code` |
| 9 | 1 each | `country_code_length`, `country_code_revision`, `channel_assignment`, `antenna_select`, `authentication_method`, `encryption_method` |
| 15 | 32 | `network_name`, the SSID |
| 47 | 1 | `network_name_length` |
| 48 | 64 | `network_key` |
| 112 | 1 | `network_key_length` |

On the console used for testing the network name is `WiiU` followed by the DRH's MAC in hex, and the key
is 64 hex digits. The DRH gives its radio the key with `WLC_SET_WSEC_PMK` as a 64-character
passphrase, which Broadcom's firmware, like wpa_supplicant, takes as the hex PSK; Vanilla also keeps the
key from a WPS sync as 32 raw bytes. Decrypting a capture of the link with this PSK has not been tried
yet. It needs the 4-way handshake of the GamePad's association as well.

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

## Bad requests

- A request with the wrong payload length for its type, a `ReadMemory`, `ReadSystemLog`, `ReadSd` or
  `WriteSd` length above `0x8000`, a `ListSd` limit other than 16, or an unknown type: the agent answers with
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
