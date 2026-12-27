# Building

The repository has two halves that build with different toolchains:

- The PC side, a Cargo workspace in `crates/`: the `cafe-debug` command line, the `cafe-debug-toolkit`
  desktop app and the `cafe-debug-mcp` server. It builds on Linux x86_64 and Windows x86_64.
- The console side in `console/`: the IOSU agent, the MochaPayload fork that installs it, and small Wii
  U programs. It builds on Linux with devkitPro.

Build outputs go to `target/` (Cargo) and `build/` (everything else). Both are ignored by Git.

## Quick start: PC programs only

You only need Rust and a few system libraries. On Debian or Ubuntu:

```sh
sudo apt-get install libasound2-dev libfontconfig-dev libfreetype-dev libvulkan-dev libwayland-dev \
    libx11-xcb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev pkg-config
cargo build --release
cargo run -p toolkit
```

On Windows, install Rust and run the same `cargo` commands; you need no extra libraries. The
command FIFO (`logs/<console>/commands.fifo`) exists only on Unix, and `run --wiiload PATH` stops only
the uploader process itself on Windows, not programs it starts.

The rest of this page covers the console side, which needs devkitPro.

## Toolchains

| Tool | Needed for |
|---|---|
| Rust stable, with Cargo | The PC side |
| Rust stable from rustup, with the `rust-src` component | The agent's `no_std` Rust part (`console/agent/rust`), built with `-Zbuild-std` |
| devkitPro devkitPPC and wut, with `powerpc-eabi-cmake` | MochaPayload and every Wii U program |
| devkitPro devkitARM (`arm-none-eabi-gcc`) | The agent |
| CMake, Ninja, GNU Make | The console builds |
| Python 3 | Build ID, font conversion and packaging scripts |
| Git, rsync | Fetching pinned dependencies, staging the MochaPayload build |
| bubblewrap (`bwrap`), or a writable `/project` folder | The MochaPayload build (see below) |
| A host C compiler (`gcc`) | The agent's host tests and the crash screen preview |

On Linux the desktop app also needs the development files for ALSA, fontconfig, FreeType, Vulkan,
Wayland, X11/XCB and xkbcommon, plus `pkg-config`. On Debian or Ubuntu:

```sh
sudo apt-get install libasound2-dev libfontconfig-dev libfreetype-dev libvulkan-dev libwayland-dev \
    libx11-xcb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev pkg-config
```

At run time the app loads the Vulkan loader and the Wayland or X11 libraries.

For the agent's Rust part, install a stable toolchain with `rust-src`:

```sh
rustup toolchain install stable --component rust-src
```

`scripts/build-mochapayload.sh` uses `~/.rustup/toolchains/stable-x86_64-unknown-linux-gnu` unless
`RUST_TOOLCHAIN` names another toolchain folder. It builds with `RUSTC_BOOTSTRAP=1`, so a stable
compiler accepts the unstable `-Zbuild-std` flags. CI pins the agent toolchain to a fixed stable
version.

For devkitPro, follow its [getting started guide](https://devkitpro.org/wiki/Getting_Started) and
install `wiiu-dev` and `devkitARM`, or use the `ghcr.io/wiiu-env/devkitppc` container image as CI does.
Set `DEVKITPRO` to the devkitPro root (usually `/opt/devkitpro`); the scripts derive `devkitPPC` and
`devkitARM` from it.

## PC side

```sh
cargo build --release
cargo test --workspace
```

The binaries are `target/release/cafe-debug`, `cafe-debug-toolkit` and `cafe-debug-mcp`. To run one
from the source tree:

```sh
cargo run -p cli -- --console 192.168.1.20 info
cargo run -p toolkit
cargo run -p mcp
```

The history, logs and runner crates require exactly `libc = "=0.2.186"` because GPUI 0.2.2 depends on
`xattr` 0.2.3, which does not build with later `libc` releases. Keep the pin until that is fixed upstream.

The tests need no console. The protocol client runs against a mock agent (`crates/protocol/tests`), and
the CLI's `write`, `threads` and `run` run against mock agents and receivers (`crates/cli/tests`).

## Console side

```sh
export DEVKITPRO=/opt/devkitpro
bash scripts/build-console.sh
```

`scripts/build-console.sh` builds every console package the release ships and prints their SHA-256
sums:

| Output | What it is |
|---|---|
| `build/mochapayload/00_mocha.rpx` | The MochaPayload fork with the agent, the Aroma setup module that goes on the SD card |
| `build/agent-update/toolkit-install.wuhb`, `manifest.json` | The update package the desktop app installs |
| `build/vwii-launch/vwii-launch.wuhb` | The Wii Mode launcher |
| `build/cpu-flusher/cpu-flusher.wps` | The optional Aroma plugin for current CPU readings |
| `build/remote-control/remote-control.wps` | The optional Aroma plugin for screenshots, GamePad input and starting programs |

It runs the scripts below, which can also be run on their own.

### scripts/build-mochapayload.sh

Fetches the pinned libmocha, libstroopwafel and Spleen sources into `build/deps`, builds the two
libraries, then builds the agent:

1. The Rust part as a static library for the big-endian ARM926 target in
   `console/agent/rust/armebv5te-mcp.json`.
2. The Spleen font converted by `console/agent/font.py` into `build/agent/font.bin`.
3. The C sources linked by `console/agent/agent.ld` into `build/agent/agent.elf`, then a raw
   `agent.bin`, embedded as `agent_blob.h` with its entry points in `agent_layout.h`.

It then copies `console/mochapayload` into `build/mochapayload`, adds the two headers and runs the fork's
Makefile. The upstream build runs in `/project`, and that path ends up in assert messages and shifts
every address, so the script builds there too: in a `bwrap` sandbox when `bwrap` is available, otherwise
in an existing writable `/project` (as in the devkitPro container). Finally it writes the agent's build ID
to `build/agent/build-id.txt`, unless the sources changed during the build.

### scripts/agent-build-id.py

Prints the agent's build ID: a SHA-256 over the paths and contents of every file in `console/agent` and
`console/mochapayload`. The agent reports it in its Hello name, and the desktop app compares it with the
update package.

### scripts/build-agent-update.sh

Runs `build-mochapayload.sh`, checks that the build ID still matches the sources, builds the
`toolkit-install` target of `console/toolkit-maintenance` with the new `00_mocha.rpx` embedded, and writes
`build/agent-update/toolkit-install.wuhb` and `manifest.json`:

```json
{
  "schema": 1,
  "build_id": "<64 hex digits>",
  "installer_sha256": "<64 hex digits>",
  "module_sha256": "<64 hex digits>"
}
```

To use a package with a development build of the app, set `WIIU_AGENT_UPDATE_DIR`, or put the folder
next to the executable as `agent-update/`. A build run from the source tree also finds
`build/agent-update`.

### scripts/build-plugins.sh

Fetches and builds the pinned Wii U Plugin System (WUPS) and libmappedmemory into `build/deps`, then
builds `console/cpu-flusher` and `console/remote-control` into `build/<plugin>/<plugin>.wps`.

### Other console programs

Each program is a CMake project for wut. `powerpc-eabi-cmake` is in `$DEVKITPRO/portlibs/wiiu/bin`.
From the repository root, after `build-mochapayload.sh` has fetched libmocha:

```sh
powerpc-eabi-cmake -S console/vwii-launch -B build/vwii-launch -G Ninja
cmake --build build/vwii-launch

powerpc-eabi-cmake -S console/test-apps/runner-target -B build/runner-target -G Ninja
cmake --build build/runner-target

powerpc-eabi-cmake -S console/test-apps/memory-target -B build/memory-target -G Ninja \
    -DLIBMOCHA_DIR="$PWD/build/deps/libmocha"
cmake --build build/memory-target

powerpc-eabi-cmake -S console/test-apps/cafe-crash -B build/cafe-crash -G Ninja \
    -DLIBMOCHA_DIR="$PWD/build/deps/libmocha"
cmake --build build/cafe-crash

powerpc-eabi-cmake -S console/plugin-install -B build/plugin-install -G Ninja \
    -DPLUGIN_FILE="$PWD/build/cpu-flusher/cpu-flusher.wps"
cmake --build build/plugin-install
```

| Program | Does |
|---|---|
| `console/agent-installer` | Downloads `00_mocha.rpx` from the latest stable GitHub release, checks it against `SHA256SUMS`, backs up and replaces the SD card's module, and restarts the console. Needs `wiiu-curl` and `CA_BUNDLE`, a PEM file of trusted root certificates (`scripts/build-console.sh` uses the system's) |
| `console/vwii-launch` | Asks the system to start the vWii System Menu; used by Start Wii Mode |
| `console/toolkit-maintenance` | `toolkit-install.wuhb` installs the embedded `00_mocha.rpx` into `SD:/wiiu/environments/aroma/modules/setup/` after a verified backup. `toolkit-maintenance.wuhb` runs a short notification LED test and restores the original byte. Neither reboots the console |
| `console/plugin-install` | Copies an embedded plugin (`PLUGIN_FILE`) into `SD:/wiiu/environments/aroma/plugins/`, keeping a backup of an existing file |
| `console/test-apps/runner-target` | Exits cleanly after a log line; a target for `cafe-debug run` |
| `console/test-apps/memory-target` | Publishes a buffer with a known pattern for `scripts/test-memory-target.py` |
| `console/test-apps/cafe-crash` | A GamePad menu that triggers CPU exceptions, panics and fatal error screens ([README](../console/test-apps/cafe-crash/README.md)) |

The maintenance and installer programs embed their payload at build time instead of taking program
arguments, which did not arrive through WIILOAD and Aroma when tested.

## Host tests of the agent

The agent's C code has host tests that compile the code under test with stubbed IOSU calls. Build them
with function and data sections and linker garbage collection, so unused IOSU-only code drops out:

```sh
agent=console/agent
out=build/host-tests
flags=(-std=gnu11 -O2 -Wall -Wextra -Wno-int-to-pointer-cast
    -ffunction-sections -fdata-sections -Wl,--gc-sections)
mkdir -p "$out"
gcc "${flags[@]}" "$agent/server-test.c" -o "$out/server-test"
gcc "${flags[@]}" "$agent/bsp-test.c" -o "$out/bsp-test"
gcc "${flags[@]}" "$agent/led-test.c" -o "$out/led-test"
gcc "${flags[@]}" -Ibuild/agent "$agent/screen-test.c" -o "$out/screen-test"
gcc "${flags[@]}" -Ibuild/agent "$agent/fault-test.c" -o "$out/fault-test"
gcc "${flags[@]}" "$agent/render-test.c" "$agent/render.c" "$agent/truetype.c" "$agent/demangle.c" -o "$out/render-test"
gcc "${flags[@]}" "$agent/demangle-test.c" "$agent/demangle.c" -o "$out/demangle-test"
gcc "${flags[@]}" "$agent/config-test.c" -o "$out/config-test"
gcc "${flags[@]}" "$agent/truetype-test.c" "$agent/truetype.c" -o "$out/truetype-test"
for test in server bsp led screen fault render demangle config truetype; do "$out/$test-test"; done
```

`screen-test.c` and `fault-test.c` include `screen.c`, which needs `build/agent/font_blob.h`, so run
`scripts/build-mochapayload.sh` first. `render-test` also accepts a saved system log as its argument and
checks it as an invalid memory access report.

| Test | Checks |
|---|---|
| `server-test.c` | The readable and writable range tables, reply frames, memory writes, thread scans and storage requests, with memory mapped at its physical address |
| `bsp-test.c` | The fixed BSP read allowlist, the DRH reset and fan writes and the shared-buffer layout |
| `led-test.c` | The named-attribute requests, crash LED error handling and LED previews |
| `screen-test.c` | POWER and EJECT handling after a crash |
| `fault-test.c` | `iosu_fault_screen` against a fake IOSU kernel: the setting off, faults in one or several threads, IOS-FS and IOS-BSP, calls of `IOS_Panic`, and a kernel that does not look as expected |
| `render-test.c` | Crash cause classification, the log screen, and that the IOSU fault screen shows every value |
| `demangle-test.c` | The C demangler |
| `truetype-test.c` | Reading letters from a TrueType font, with a made-up font and damaged copies of it. Also accepts a real font as its argument |
| `config-test.c` | Parsing `agent.cfg`, defaults without it, and the retries of `/dev/fsa` |

`scripts/test-memory-target.py` is a test against a real console: it uploads `memory-target.wuhb` with
the external `wiiload` tool, then compares agent reads with the known pattern. It needs a console and is
not part of the host tests.

## Host tests of the remote-control plugin

These need the headers of WUPS and wut, so run `scripts/build-plugins.sh` first:

```sh
plugin=console/remote-control
headers=(-Ibuild/deps/prefix/wups/include -idirafter "$DEVKITPRO/wut/include")
gcc -std=gnu11 -O2 -Wall -Wextra "${headers[@]}" "$plugin/input-test.c" -o build/host-tests/input-test
gcc -std=gnu99 -O2 -Wall -Wextra -ffunction-sections -fdata-sections -Wl,--gc-sections "${headers[@]}" \
    "$plugin/server-test.c" "$plugin/src/input.c" -pthread -o build/host-tests/remote-server-test
build/host-tests/input-test
build/host-tests/remote-server-test
```

`input-test.c` checks the limits of input steps and how they merge into GamePad samples.
`server-test.c` checks the replies over a socket, and that input ends when the client disconnects. Taking
a frame (`capture.c`) and listing and starting titles (`titles.c`) can only be tested on a console.

## Previewing the crash screen

```sh
bash scripts/preview-crash-screen.sh saved-syslog.txt
```

The script runs the demangler test, builds `console/agent/preview.c` with `render.c` for the host,
and renders the crash screen for each saved system log text file into
`build/preview/<name>-1080.png`, `-720.png` and `-480.png`. It needs `build/agent/font.bin` from
`scripts/build-mochapayload.sh`. Like the agent, the preview parses only the last 12 KiB of the
text. With `--fault` or `--panic` in place of the files, it renders the screen of a made-up IOSU
fault or panic into `build/preview/iosu-fault-*.png` or `iosu-panic-*.png`. These are host renders,
not captures of the console. Set `WIIU_FONT` to a copy of the console's `CafeStd.ttf` to draw with
the console's font, as the agent does. Without it, the built-in font is used.
