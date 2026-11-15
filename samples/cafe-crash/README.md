# Cafe crash laboratory

A GamePad menu for invoking application exceptions, panics and
Nintendo's fatal-error display. It also contains a controlled exception callback
test that requests the Wii U Menu after catching a prepared null read. The
interactive app opens on a paged list of 29 fatal-screen presets.

## Build

From the repository root, using the existing libmocha checkout:

```sh
nix develop --no-write-lock-file ~/flake#wiiu --command powerpc-eabi-cmake \
  -S samples/cafe-crash -B build/cafe-crash -G Ninja \
  -DLIBMOCHA_DIR="$PWD/build/deps/libmocha"
nix develop --no-write-lock-file ~/flake#wiiu --command cmake --build build/cafe-crash
```

Outputs: `build/cafe-crash/cafe-crash.rpx` and `cafe-crash.wuhb`.

`-DCAFE_CAUGHT_TEST=ON` creates a separate automatic test variant. It runs
only the caught-null case after three seconds and disables selection of other
faults. Use a separate build directory for it. The default interactive app
requires the controls below.

## Controls

- Up/Down selects an action.
- Left/Right changes pages; L/R switches between fatal screens and CPU tests.
- A arms that action. X runs it after a separate press; B cancels.
- On a fatal screen, Y edits its seven-digit error code. Left/Right selects a
  digit and Up/Down changes it. A saves; B discards the edit. X restores the
  preset code while unarmed. Changing selection also restores the preset code.
- Plus requests the Menu. HOME remains managed by ProcUI.

Arming locks the selection, page, section and code until cancellation or
execution. No error runs while editing a code.

The default app runs no action at startup. Before any fault, the app requires a successful
`SetPanicBehavior(1)` through Mocha, so a subsequent IOSU panic can reset the
console. This setting lasts for the current boot; it does not guarantee that every
hang or fatal screen resets automatically. Failure to set it blocks the action.

## Fatal screens

Each preset calls `OSSendFatalError` directly. The list covers all ten public
wut selectors and the additional selector 10 found in the saved coreinit.
The native filesystem, loader, launch and diagnostic code pairs are included
as individual presets. Every preset also accepts an edited code from
`000-0000` to `999-9999`.

| Selector | Request category | Preset codes |
|---|---|---|
| 0 | Unknown selector; rendering unverified | 160-0101 |
| 1 | General | 160-0101, 160-0106, 160-2200, 160-2202, 160-3201, 000-0002 |
| 2 | Unspecified corruption | 160-2200, 160-2203, 160-0103, 160-0104, 160-0105, 160-0108 |
| 3 | Fatal system or USB | 160-2200 |
| 4 | Internal storage (SLC) corruption | 160-2200 |
| 5 | USB corruption | 160-2200, 160-4205 |
| 6 | Storage removed | 160-2200 |
| 7 | Disc removed | 160-2200 |
| 8 | Disc corruption | 160-2200, 160-3204 |
| 9 | Write-protected media | 160-2200 |
| 10 | Disc media error | 160-1400, 160-1401, 160-1402 |

The four native filesystem codes under selector 2 each have separate
media-error and data-corrupted presets. These eight entries follow coreinit's
request layout: source state at `+0x54` and a zero-padded volume prefix
`mlc`, `slc`, `usb` or `odd` at `+0x58`.
Editing their code preserves that selected source payload.

These requests do not create the storage conditions described by the screens.
The renderer was subsequently acquired and its embedded text selection was
traced, as described below. The catalogue covers known requests for the captured
version; other components can supply selector/code values dynamically.
Multiple presets select the same body. Physical output for the presets remains
unverified.
The app does not deliberately modify storage; normal fatal handling may persist
crash logs.

## CPU exceptions and panics

| Action | Request |
|---|---|
| Catch null read | Install a thread DSI callback, execute the prepared read, then request the Menu if caught |
| Unhandled null read | `lwz r3,4(r3)` with r3 zero |
| Invalid instruction fetch | Branch to address zero |
| Illegal instruction | Execute instruction word zero |
| OSPanic | Panic with a demo message |
| OSFatal | Display arbitrary demo text, then panic |

## Fatal-request evidence

Evidence classes: the public selector names are **External/source** from
[wut's debug header](https://github.com/devkitPro/wut/blob/master/include/coreinit/debug.h).
Native request values are **Original bytes**, from:

- `build/dumps/ppc/coreinit.rpl`, SHA-256
  `1a14f106f6ace318f79bac5355b1296dfee29411fb3e71e49bda4c042421f337`.
- `build/dumps/ppc/mem0-08000000.bin`, SHA-256
  `fd106264d1d084928d44938e8225800cb717e9ede2f413725b186030f1c168db`.

Coreinit addresses are unrelocated link addresses; kernel addresses use the
existing `0xffe00000` alias. They are not runtime patch addresses.
`OSSendFatalError` at `0x0202a630` forwards a 0xd4-byte request through syscall
`0x6c00`; kernel slot `0xffe85220` resolves to `0xfff16ba0`. The inspected
wrapper and kernel handoff do not normalize the message selector or error code.

The native request builders inspected were:

| Builder | Link address | Evidence |
|---|---|---|
| Filesystem volume-state handler | `0x02054844` | Type 2, codes 160-0103/0104/0105/0108, volume states 6 and 7 |
| Optical media-state handler | `0x02055010` | Type 10, codes 160-1400/1401/1402, media states 4/5/6 for `odd` |
| Loader builder | `0x0200e1d0` | Six fixed selector/code pairs represented in the menu |
| MCP fatal converter | `0x02059c18` call | Type 1, 160-0106 |
| User diagnostic | `0x020181a4` call | Type 1, code 2 |
| Kernel diagnostic | `0xfff08ebc` call | Type 1, code 2 |

The public header's range comment for types 2 through 9 is insufficient to
describe native requests: the captured coreinit emits type 2 with codes below
160-0200. The app therefore allows custom codes without enforcing that comment
as a validity rule. The later renderer analysis below establishes how this
captured version handles those values.

Reproduce the trace without accessing the console:

```sh
mkdir -p build/analysis
python3 scripts/research/cafe_fatal_trace.py > build/analysis/cafe-fatal-trace.json
```

## Custom-text patch investigation

The existing agent copied `error.rpx` and its preload list with ordinary
read-only FSA calls. No application was launched and no console files or memory
were written. The saved boot log identifies title `000500301001110A` and path
`/vol/storage_mlc01/sys/title/00050030/1001110a/code/error.rpx`.
The title's content directory returned an empty listing.

The acquired RPX is `build/acquisitions/error-display-20261114/error.rpx`,
159,680 bytes, SHA-256
`ffd9dc9917a561abb69b8614f6d19761fb89715449602ffc297bca7c7f852bfe`.
Its acquisition manifest is in the same directory. Decoded `.text` hashes to
`8b8714d47c41db28966c46c37e2fd1425cf80af387599893f4ef9672405aa3e6`;
`.rodata` hashes to
`e3aecdbb3169ff1efde2d1519f980edb1eb003eef20729c42a246e5eb873266e`.
The following claims are **Original bytes**, not patched-console results.

The message builder at link address `0x020008b0` reads the fatal code and
selector, chooses an embedded UTF-8 string and copies its newline-separated
rows through `0x02000adc..0x02000b40`. The draw path at `0x02000c8c` calls
text renderer `0x02002890`. `functionName` is logged, rather than selected as
the displayed body.

For codes 160-0200 through 160-9999, selectors 2 through 10 map to message
indices `[3,2,4,5,6,7,8,9,10]`; other selectors select index 1. Outside that
range, the last two code digits select indices 1 through 10, with index 1 as
fallback. Thus selector 1/code 160-0101 selects the general message, but
selector 1/code 000-0002 selects message 2. Selector names in the menu describe
the request field, not necessarily the eventual body.

US English's general body is at `.rodata+0xc9c` (link `0x10000c9c`), with
113 UTF-8 bytes followed by a NUL. A pointer-table slot at link `0x10009b34`
has an `R_PPC_ADDR32` relocation to `$DATA+0xc9c`; the load at `0x020009a8`
selects that pointer. Replacing the existing string in place preserves that
pointer and the section layout. European English uses a different string.

An offline prototype prepares the replacement and a byte-check manifest:

```sh
python3 scripts/research/error_display_patch.py \
  build/acquisitions/error-display-20261114/error.rpx \
  --message 'Custom Cafe OS error text.' \
  --output-dir build/analysis/error-display/my-text
python3 -m unittest discover -s scripts/research -p test_error_display_patch.py -v
```

The tool requires the exact source hash, checks the original string and limits
the replacement to 113 UTF-8 bytes. It preserves the terminator and all bytes
outside the slot. It refuses to overwrite prior outputs. The five tests passed
against the acquired input, including rejection of a modified source, a NUL and
a multibyte UTF-8 overflow. These checks do not validate glyph coverage, wrapping,
runtime address translation or console display behavior.

Outputs are a derived `.rodata` section and `patch.json`, not an installable RPX.
Subsequent live probes resolved this slot to physical `0x33502e9c` and verified
all original bytes. A separate guarded sample applied a temporary RAM replacement
and verified ARM readback, then returned to the Menu. Physical rendering remains
unverified. The [RAM patch sample](../cafe-error-text/README.md) records the mapping,
guards, exact inputs and live captures.
Arbitrary text supplied per request would require a further renderer hook;
an originating application's string pointer cannot be assumed valid in the
error process's separate address space.

## Recovery limits

The test requires its thread to have single-core affinity and restores that
thread's previous callback afterward. The callback accepts only the exact
instruction label `demo_null_fault` with
DAR equal to 4. It stores PC, DAR and DSISR in preallocated globals, redirects
SRR0 to `demo_null_resume` and returns true. The continuation is a `blr` in a leaf
assembly function, so the caller can request the Menu through its normal ProcUI
loop. No logging, allocation, IPC or application shutdown occurs in the callback.

This is a controlled continuation test. It does not recover arbitrary game
threads, unwind C++ state or implement forced application teardown. The firmware
investigation is in [Cafe crash recovery](../../docs/architecture/research-groups/findings/cafe-crash-recovery.md).

## Validation

The RPX and WUHB build with `-Wall -Wextra -Werror`. The linked instructions were
checked with `powerpc-eabi-objdump`; the prepared fault is followed immediately
by its `blr` continuation. Cemu displayed the menu and exercised selection,
arm/cancel and confirmation. Confirmation was blocked by Mocha initialization
failure (`-17`, `/dev/iosuhax` unavailable), without executing a fault.
The expanded menu was checked in Cemu for four-page navigation, section
switching, selection wrap, code editing/save/discard, preset restoration and
selection locking while armed. The final code edit and preset restoration
were visible in the captured logs and screenshots under `build/cafe-crash/`.
The caught-null case also passed once on the Aroma/Mocha console on 2026-11-14:
the callback recorded `PC=0x0c000804`, `DAR=4`, `DSISR=0x40000000`, then the app
exited through ProcUI and the Menu started without a console reboot. The agent's
crash count stayed at zero. Cemu is not evidence of retail exception handling.

The expanded interactive build was uploaded and started on 2026-11-14 at
18:09:40. Logs under `build/cafe-crash/expanded-launch-1/` show menu readiness
and controller-driven selection changes, then a selected disc-removed request
at 18:10:09 (`type=7`, `code=1602200`). The agent did not select or confirm a
fatal action. Screen rendering was not captured. The runner reported timeout
because its chosen marker was emitted only to the system log, whereas it matches
program-log markers; startup is established by the saved system log instead.

## First console test

The user approved only the controlled caught-null test. It ran automatically
from the separate test build. The capture, runner result, observations and exact
tested binaries are saved under
`build/cafe-crash-caught-test/hardware-run-1/`. The firmware finding records the
input hashes and event times. Later UI wording and cancellation-guard edits were
built locally; they were not included in the measured run.
