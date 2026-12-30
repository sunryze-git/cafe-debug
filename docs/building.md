# Building

The repository has two halves that build with different toolchains:

- The PC side, a Cargo workspace in `crates/`: the `cafe-debug` command line, the `cafe-debug-toolkit`
  desktop app and the `cafe-debug-mcp` server. It builds on Linux x86_64 and Windows x86_64.
- The console side in `console/`: the Stroopwafel agent, Aroma plugins and small Wii U programs. It
  builds on Linux with devkitPro.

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
| devkitPro devkitPPC and wut, with `powerpc-eabi-cmake` | Wii U programs and packages |
| devkitPro devkitARM (`arm-none-eabi-gcc`) | Stroopwafel agent IPX files |
| CMake, Ninja, GNU Make | The console builds |
| Python 3 | Build ID, font conversion and packaging scripts |
| Git | Fetching pinned build dependencies |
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

`scripts/build-agent.sh` uses `~/.rustup/toolchains/stable-x86_64-unknown-linux-gnu` unless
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

`scripts/build-console.sh` builds the console release packages and prints their SHA-256 sums:

| Output | What it is |
|---|---|
| `build/agent/9cafe.ipx` | The Cafe Debug Stroopwafel agent |
| `build/agent/9smoke.ipx` | The small smoke-test agent IPX |
| `build/agent-update/toolkit-install.wuhb`, `manifest.json` | The update package the desktop app installs |
| `build/agent-installer/agent-installer.wuhb` | The standalone SD installer for the latest stable release |
| `build/vwii-launch/vwii-launch.wuhb` | The Wii Mode launcher |
| `build/cpu-flusher/cpu-flusher.wps` | The optional Aroma plugin for current CPU readings |
| `build/remote-control/remote-control.wps` | The optional Aroma plugin for screenshots and GamePad input |

It runs the scripts below, which can also be run on their own.

### scripts/build-agent.sh

Builds two big-endian ARM926 Stroopwafel agent IPX files in `build/agent`. `9smoke.ipx` is a compact
startup and logging diagnostic. `9cafe.ipx` includes the Cafe Debug agent, its Rust core and the
converted Spleen font. Both are checked by `scripts/check-ipx.py`. The full build records the source
fingerprint in `build/agent/build-id.txt` if the sources stayed unchanged. Use `--smoke-only` to build
just `9smoke.ipx` without Rust or font dependencies.

### scripts/agent-build-id.py

Prints the agent's build ID, a SHA-256 over the paths and contents of files in `console/agent`. The
agent reports it in its Hello name, and the desktop app compares it with the update package.

### scripts/build-agent-update.sh

Runs `build-agent.sh`, checks that the build ID still matches the sources, builds the
`toolkit-install` target of `console/toolkit-maintenance` with `9cafe.ipx` embedded, and writes
`build/agent-update/toolkit-install.wuhb` and `manifest.json`:

```json
{
  "schema": 2,
  "build_id": "<64 hex digits>",
  "installer_sha256": "<64 hex digits>",
  "plugin_sha256": "<64 hex digits>"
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
Optional PPC tests and the LED diagnostic need libmocha for development. Fetch and pin it with
`git clone https://github.com/wiiu-env/libmocha.git build/deps/libmocha` followed by
`git -C build/deps/libmocha checkout 50fefdf8307a875c63bdbdcf6c973779d4ddac92`.

From the repository root, configure each program in its own build directory:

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

powerpc-eabi-cmake -S console/toolkit-maintenance -B build/led-diagnostic -G Ninja \
    -DLIBMOCHA_DIR="$PWD/build/deps/libmocha" -DMODULE_FILE="$PWD/build/agent/9cafe.ipx"
cmake --build build/led-diagnostic --target toolkit-maintenance_wuhb

powerpc-eabi-cmake -S console/plugin-install -B build/plugin-install -G Ninja \
    -DPLUGIN_FILE="$PWD/build/cpu-flusher/cpu-flusher.wps"
cmake --build build/plugin-install
```

| Program | Does |
|---|---|
| `console/agent-installer` | Downloads the agent IPX from the latest stable GitHub release, checks its SHA-256, backs up and replaces the SD card's module, and restarts the console. Needs `wiiu-curl` and `CA_BUNDLE`, a PEM file of trusted root certificates (`scripts/build-console.sh` uses the system's) |
| `console/vwii-launch` | Asks the system to start the vWii System Menu; used by Start Wii Mode |
| `console/toolkit-maintenance` | `toolkit-install.wuhb` installs the embedded `9cafe.ipx` into the Stroopwafel agent location after a verified backup. `toolkit-maintenance.wuhb` runs a short notification LED test and restores the original byte. Neither reboots the console |
| `console/plugin-install` | Copies an embedded plugin (`PLUGIN_FILE`) into `SD:/wiiu/environments/aroma/plugins/`, keeping a backup of an existing file |
| `console/test-apps/runner-target` | Exits cleanly after a log line; a target for `cafe-debug run` |
| `console/test-apps/memory-target` | Publishes a buffer with a known pattern for `scripts/test-memory-target.py` |
| `console/test-apps/cafe-crash` | A GamePad menu that triggers CPU exceptions, panics and fatal error screens ([README](../console/test-apps/cafe-crash/README.md)) |

The maintenance and installer programs embed their payload at build time instead of taking program
arguments, which did not arrive through WIILOAD and Aroma when tested.

## Console host tests

Run `bash scripts/build-console.sh` followed by `bash scripts/test-console.sh`. The test script runs
the native C host suite for the agent, installers, remote-control plugin and vWii launcher. It needs
the generated agent font and plugin headers from the build. These tests
do not access a console.

The optional IPX execution checks use Unicorn 2.1.4. Install it with `python3 -m pip install
Unicorn==2.1.4`, then run `python3 scripts/test-ipx.py` after building the agent. `check-ipx.py` runs
automatically for each output of `build-agent.sh`.

For the extra boot display checks, pass the path to `source/font_data.c` in a local checkout of
[minute b021630](https://github.com/StroopwafelCFW/minute_minute/tree/b021630). The emulator
uses it to reproduce minute's final line in synthetic RAM. The build does not use that font.

```sh
python3 scripts/test-ipx.py /path/to/minute_minute/source/font_data.c
```

| Test | Checks |
|---|---|
| Agent tests | Server requests, network parsing, BSP, LED, boot and title switch logs, crash screen, IOSU faults, config, rendering, demangling and TrueType parsing |
| Installer tests | File transactions and installation of the built agent IPX into a temporary SD card tree |
| Remote-control tests | Input merging, the socket server and capture behavior |
| vWii test | The launcher request and error paths |

`scripts/test-memory-target.py` is a test against a real console: it uploads `memory-target.wuhb` with
the external `wiiload` tool, then compares agent reads with the known pattern. It needs a console and is
not part of the host tests.

## Previewing the crash screen

```sh
bash scripts/preview-crash-screen.sh saved-syslog.txt
bash scripts/preview-crash-screen.sh --log saved-syslog.txt
```

The script runs the demangler test, builds `console/agent/preview.c` with `render.c` for the host,
and renders the crash screen (or the boot log with `--log`) for each saved system log text file into
`build/preview/<name>-1080.png`, `-720.png` and `-480.png`. It needs `build/agent/font.bin` from
`scripts/build-agent.sh`. Like the agent, the preview parses only the last 12 KiB of the
text. With `--fault` or `--panic` in place of the files, it renders the screen of a made-up IOSU
fault or panic into `build/preview/iosu-fault-*.png` or `iosu-panic-*.png`. These are host renders,
not captures of the console. Set `WIIU_FONT` to a copy of the console's `CafeStd.ttf` to draw with
the console's font, as the agent does. Without it, the built-in font is used.
