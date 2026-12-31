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

`bsp-test.c`, `led-test.c` and `config-test.c` build the same way. `screen-test.c` and
`fault-test.c` also need `-Ibuild/agent`, for the font data that `scripts/build-mochapayload.sh`
generates. Run the checks for the parts you changed, and say in the pull request which ones you ran.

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
- Check desktop app changes against the [UI self-review checklist](docs/design.md#self-review-checklist).

## Branches and pull requests

- Branch from an up-to-date `main`. Never commit or push to `main` directly; every change goes
  through a pull request.
- Name branches `<type>/<short-topic>` in lowercase with hyphens. The types are `feat`, `fix`,
  `docs`, `ci`, `refactor` and `release`, for example `feat/agent-installer` or `release/0.3.0`.
- One topic per branch. Put a changelog entry in the commit of the change it describes, not in a
  separate branch or pull request.
- To pick up new work from `main`, run `git fetch` and `git rebase origin/main`. Do not merge `main`
  into a branch. Force-push a rebased branch only with `--force-with-lease`, and only your own.
- Set the pull request's milestone to the release it ships in, and add its changelog entry under
  `[Unreleased]`. A CI check fails pull requests without a milestone.
- Pull requests are merged with a merge commit. Squash and rebase merges are disabled.
- Pull requests need the `linux`, `windows`, `c-format`, `console` and `milestone` CI checks to pass.
- GitHub deletes the branch when the pull request merges. Delete the local copy with
  `git fetch --prune` and `git branch -d <branch>`.
- Keep one checkout of `main` and use `git worktree` for extra checkouts. Remove a worktree with
  `git worktree remove` when you are done with it.

## Releases

Each release has a GitHub milestone named `X.Y.Z`. Create the milestone for the next release as soon
as the current one ships. A feature that is not in the milestone does not ship in that release; move
it to the next milestone on purpose instead of letting it slip.

1. Run `scripts/release-check.sh X.Y.Z`. It fails while pull requests or issues in the milestone are
   still open, or when pull requests merged since the last tag have no milestone.
2. Branch `release/X.Y.Z` from `main`.
3. In one commit titled `Release X.Y.Z`, set the version in `Cargo.toml`, update `Cargo.lock`, and
   rename `[Unreleased]` in `CHANGELOG.md` to `[X.Y.Z] - date`, with a new empty `[Unreleased]`
   above it.
4. Open a pull request and merge it once CI passes.
5. Tag the merge commit `vX.Y.Z` and push the tag. The release workflow builds and publishes it.
6. Close the milestone and create the next one.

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
  settings. The agent writes files only on the SD card, and at most mounts it. The only requests
  that change the console's state are memory writes to the running program, SD card file changes,
  the LED, the DRH reset line, the fan control, restart, forced restart and power off, and each one checks its
  arguments.
- New memory ranges, BSP attributes and file paths go into the agent's fixed allowlists. A read of
  unmapped memory makes IOSU panic, so a range belongs in the table only when it is known to be
  mapped.
- Describe in the pull request what you tested on hardware and what was only tested on the host.
  A successful build or host test is not a hardware test.
