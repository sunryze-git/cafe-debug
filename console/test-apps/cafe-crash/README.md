# Cafe crash laboratory

A GamePad menu that triggers CPU exceptions, panics and Cafe OS fatal error screens on purpose, for
testing the crash screen, the crash report and the toolkit's crash history. It also has a controlled
exception callback test that catches a prepared null read and returns to the Wii U Menu.

The app opens on a paged list of 6 CPU tests and 29 fatal screen presets. It runs nothing at startup.

## Build

This optional PPC diagnostic needs libmocha's development headers and library. Fetch and pin the
development dependency from the repository root:

```sh
git clone https://github.com/wiiu-env/libmocha.git build/deps/libmocha
git -C build/deps/libmocha checkout 50fefdf8307a875c63bdbdcf6c973779d4ddac92
powerpc-eabi-cmake -S console/test-apps/cafe-crash -B build/cafe-crash -G Ninja \
    -DLIBMOCHA_DIR="$PWD/build/deps/libmocha"
cmake --build build/cafe-crash
```

The outputs are `build/cafe-crash/cafe-crash.rpx` and `cafe-crash.wuhb`. Send one to the console with
`cafe-debug launch` or the desktop app's Launch area.

`-DCAFE_CAUGHT_TEST=ON` builds a separate automatic variant, "Cafe caught-null test": it runs only the
caught null read, three seconds after it starts, and offers no other action. Use a separate build folder
for it.

## Requirements

The app needs Aroma with Mocha. Before any action it calls `SetPanicBehavior(1)` through Mocha, so that a
following IOSU panic resets the console instead of halting it; if that fails, the action is blocked. The
setting lasts for the current boot. It does not make every hang or fatal screen reset automatically.

## Controls

- Up and Down select an action.
- Left and Right change pages; L and R switch between the fatal screens and the CPU tests.
- A arms the selected action. X runs it, as a separate press; B cancels.
- On a fatal screen, Y edits its seven-digit error code: Left and Right select a digit, Up and Down change
  it, A saves and B discards the edit. X restores the preset code while nothing is armed. Changing the
  selection also restores the preset code.
- Plus returns to the Wii U Menu. HOME is handled by ProcUI.

Arming locks the selection, page, section and code until the action runs or is cancelled. Nothing runs
while a code is being edited.

## CPU tests

| Action | What it does |
|---|---|
| Catch null read, then request Menu | Installs a DSI callback for the thread, runs the prepared read, and returns to the Menu if it was caught |
| Unhandled null read (DSI) | `lwz r3,4(r3)` with r3 zero |
| Invalid instruction fetch (ISI) | Branches to address zero |
| Illegal instruction (Program) | Executes the instruction word zero |
| OSPanic | Panics with a demo message |
| OSFatal text screen | Shows demo text, then panics |

The caught null read is a controlled continuation test, not crash recovery. The callback accepts only
the prepared instruction (`demo_null_fault` in `faults.S`) with DAR equal to 4. It stores PC, DAR and DSISR
in globals, moves SRR0 to `demo_null_resume` and returns; the continuation is a `blr`, so the app goes on
through its normal ProcUI loop. The test thread runs on a single core and its previous callback is
restored afterwards. The callback does no logging, allocation or IPC. It does not recover arbitrary
threads, unwind C++ state or end a crashed application.

## Fatal screens

Each preset calls `OSSendFatalError` with a message type and an error code. The list covers the ten
message types wut names in [`coreinit/debug.h`](https://github.com/devkitPro/wut/blob/master/include/coreinit/debug.h)
and type 10, which Cafe OS uses for disc media errors. Other presets repeat requests that Cafe OS itself
makes for file system, loader, launch and debug errors.

| Type | Category | Preset codes |
|---|---|---|
| 0 | Unknown | 160-0101 |
| 1 | General | 160-0101, 160-0106, 160-2200, 160-2202, 160-3201, 000-0002 |
| 2 | Corruption (unspecified) | 160-2200, 160-2203, 160-0103, 160-0104, 160-0105, 160-0108 |
| 3 | Fatal system or USB | 160-2200 |
| 4 | Internal storage (SLC) corruption | 160-2200 |
| 5 | USB corruption | 160-2200, 160-4205 |
| 6 | Storage removed | 160-2200 |
| 7 | Disc removed | 160-2200 |
| 8 | Disc corruption | 160-2200, 160-3204 |
| 9 | Write-protected media | 160-2200 |
| 10 | Disc media error | 160-1400, 160-1401, 160-1402 |

The four file system codes under type 2 (160-0103, 160-0104, 160-0105 and 160-0108) each have a
media-error and a data-corrupted preset, which also fill in the volume (`mlc`, `slc`, `usb` or `odd`) and
its state the way Cafe OS does. Editing their code keeps that volume information. Every preset accepts an
edited code from 000-0000 to 999-9999.

The message shown depends on both the type and the code, so the category names describe the request, not
necessarily the text on screen. The requests do not create the storage conditions the screens describe,
and the app does not change storage on purpose, although the system's normal fatal error handling stores
crash logs.
