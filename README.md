# Wii U homebrew development and research

A workspace for Wii U homebrew development and low-level research into IOSU firmware, Cafe OS,
hardware and Aroma. It holds research notes, console experiments and tools built from those findings.
Research is useful in its own right and is not limited to the debug toolkit's roadmap.

The debug toolkit is one project here: system-wide debugging and remote control built on Aroma,
with an IOSU agent and companion PC tools. `docs/vision.md` describes what it is meant to become,
`docs/roadmap.md` its implementation progress, and `docs/research.md` the existing findings and open
questions.

Current references:

- [Boot chain](docs/architecture/boot-chain.md): boot0 through IOSU and Cafe OS,
  alternate paths, handoffs and the remaining instruction-coverage gaps.
- [Repository state](docs/repository-state.md): research coverage, implemented
  toolkit features, current checks and unfinished work.

## Debug toolkit goals

- **Crash information** for every kind of failure: CPU exceptions in a program, aborts (`OSFatal`,
  `KeAppPanic`), system fatal errors, and hard locks, with the network still up afterwards so the
  state can be read and the console restarted remotely.
- **Live information**: memory, threads, CPU utilization, console information.
- **Remote control** at a low level, everywhere: memory, threads, breakpoints.
- **Recovery** without a power cycle, ideally by restarting the PowerPC side from IOSU.

## Debug toolkit layers

1. A crash handler that captures the PowerPC state and keeps the console usable.
2. A live inspector on the idle core 0, over the network.
3. Debugging through GDB; Aroma's `gdbstub_plugin` already covers much of it.
4. An IOSU agent on the ARM processor (Starbuck), which outlives the PowerPC: post-mortem reads of
   PowerPC memory, a watchdog for hard locks, possibly a PowerPC restart and output on screen.

## Layout

- `docs/`: the vision, the tools the toolkit could offer, the roadmap, the application, the research,
  and recovery.
- `experiments/`: one console experiment each, as `research.md` describes them.
- `agent/`: the toolkit's IOSU code, built into MochaPayload by `scripts/build-mochapayload.sh`; `scripts/preview-crash-screen.sh`
  renders its crash screen on the PC.
- `app/`: the toolkit's PC side, a cargo workspace: the `protocol`, `report`, `logs`, `runner`, `mcp` and `history` crates (`history` records the logs and crashes into sessions under `~/.local/share/wiiu-debug/sessions/`), the `wiiu-debug`
  command line, the stdio MCP server and the GPUI desktop application (`docs/app.md`).
- `mochapayload/`: the MochaPayload fork with toolkit integration, loaded through the homebrew
  environment. `scripts/build-mochapayload.sh` builds it to `build/mochapayload/00_mocha.rpx`, inside
  `nix develop ~/flake#wiiu`.

Shared Wii U facts are in `~/workspace/wiiu-dev/platform.md`.

## Development utility

The desktop has a built-in program uploader, run-and-wait capture, crash and memory views, and an
SD file browser. Hardware adds clock/fan-state graphs, named BSP readings and timed LED previews.
Thermals and fan RPM have no verified acquisition route yet. The desktop uses a Wii U styled light shell with channel navigation, transitions and optional local font/sound assets; bundled fonts and generated sound cues are fallbacks. The CLI
and stdio MCP server expose the same runner and SD download protocol. See [application usage](docs/app.md)
for commands, AI client setup and validation limits. SD browsing requires the updated IOSU agent.

```sh
nix develop --no-write-lock-file ~/flake#wiiu --command cargo run --manifest-path app/Cargo.toml -p toolkit
```
