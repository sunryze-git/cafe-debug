# Contributing

Bug reports, fixes and new features are welcome. For larger changes, open an issue first so the
approach can be discussed before you spend time on it.

## Building

[docs/building.md](docs/building.md) lists the toolchains and the build commands for the PC programs,
the agent and MochaPayload fork, the agent update package and the console programs.

## Tests

The PC side is a Cargo workspace. Run its tests from the repository root:

```sh
cargo test --workspace
```

The tests use mock agents and loopback sockets and need no console.

The agent has host checks in `console/agent/*-test.c`. They compile the agent's C files for the PC
and run without IOSU. For example:

```sh
mkdir -p build/agent-checks
gcc -std=gnu11 -O2 -Wall -Wextra -Wno-int-to-pointer-cast \
    -ffunction-sections -fdata-sections -Wl,--gc-sections \
    console/agent/server-test.c -o build/agent-checks/server-test
build/agent-checks/server-test
```

`bsp-test.c` and `led-test.c` build the same way. `screen-test.c` also needs `-Ibuild/agent`, for the
font data that `scripts/build-mochapayload.sh` generates. Run the checks for the parts you changed,
and say in the pull request which ones you ran.

`scripts/preview-crash-screen.sh` renders the crash screen on the PC from saved syslog text, which is
useful when changing the screen's layout.

## Code style

CI checks formatting and lints, so run these before you push:

```sh
cargo fmt --all
cargo fmt --manifest-path console/agent/rust/Cargo.toml
cargo clippy --workspace --all-targets -- -D warnings
git ls-files 'console/*.c' 'console/*.h' 'console/*.cpp' ':!console/mochapayload' | xargs clang-format -i
```

CI uses Rust 1.98.1 and clang-format 21.1.8 (`pipx install clang-format==21.1.8`). Other versions can
format slightly differently.

- C: the style is in `console/.clang-format`: tabs, a space before the opening parenthesis of a call,
  and short comments above the code they explain.
- `console/mochapayload` is a fork of an upstream project. Keep changes there small and list each one
  in `console/mochapayload/TOOLKIT.md`.
- Keep comments short. Explain constraints and workarounds the code cannot show.

## Commits

Write one commit per logical change. Subject lines are short, imperative and capitalized, with no
trailing period, like the existing history:

```
Turn the console off with POWER after a crash
Read SD paths through MochaPayload's MCP mount
Let the plugin installer choose its install folder
```

Add a body when the reason for the change is not obvious from the subject.

## Testing on a console

The agent runs inside IOSU. A mistake there can hang or crash the console, and a crash in IOSU can
lose the state the agent is meant to show. Some requests, such as memory writes and LED changes,
change the console's state.

- Test new agent code with the host checks first, then on a console you can recover. Keep a copy of
  the stock `00_mocha.rpx` and a way to put it back on the SD card.
- Do not add requests that write to NAND (SLC or MLC), the boot chain, OTP, SEEPROM or system
  settings. The agent opens files read-only and at most mounts the SD card. The only requests that change the console's state are
  memory writes to the running program, LED changes, restart and power off, and each one checks its
  arguments.
- New memory ranges, BSP attributes and file paths go into the agent's fixed allowlists. A read of
  unmapped memory makes IOSU panic, so a range belongs in the table only when it is known to be
  mapped.
- Describe in the pull request what you tested on hardware and what was only tested on the host.
  A successful build or host test is not a hardware test.
