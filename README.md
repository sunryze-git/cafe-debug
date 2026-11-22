# Cafe Debug

Cafe Debug is a debug toolkit for Wii U homebrew developers. It runs a small agent inside IOSU,
the system that runs on the console's ARM processor, and talks to it from a PC. The PowerPC side
of the console can crash, but IOSU keeps running, so the agent can still show what went wrong and
answer requests from the PC afterwards.

The console needs [Aroma](https://aroma.foryour.cafe/). The agent is installed by replacing
Aroma's MochaPayload setup module, `00_mocha.rpx`, with a modified MochaPayload that starts the agent
at every boot.

## Features

On the console:

- After a PowerPC crash it draws a crash screen on the TV and the GamePad. The screen shows what
  kind of crash it was, where it happened, the stack trace and the registers.
- After a crash it silences the TV and GamePad audio, and the notification LED alternates
  between blue and red.
- After a crash, a press of POWER turns the console off once the system has stored the crash
  log.
- It serves a TCP protocol on port 7970, which keeps working after a crash.

On the PC there is a command line tool (`cafe-debug`), a desktop app (`cafe-debug-toolkit`) and an
MCP server for AI agents (`cafe-debug-mcp`). Between them they can:

- Show the last crash with its stack trace and registers, and add source lines from the program's
  ELF file.
- Record logs and crashes into sessions, one for each boot of the console, and fetch the console's
  own archive of its last 100 fatal error logs.
- Receive the console's system log and the program's UDP log live, with filters and search, and
  send commands to the console's shell.
- Read console memory as hex, typed values or text, and search it. The CLI can also write to the
  running program's memory and list its threads.
- Browse the SD card and download files from it.
- Read a fixed set of hardware values through IOSU's BSP, and set the notification LED for a
  moment or until it is restored.
- Show how busy each PowerPC core is. The optional `cpu-flusher` Aroma plugin makes the figures
  accurate under light loads.
- Upload a `.wuhb` or `.rpx` over WIILOAD, capture its logs, and wait for a marker in its log
  output. Each run is saved as a folder with its logs and any crash.
- Restart the console, turn it off (desktop app), update the agent (desktop app), and start Wii
  Mode (desktop app).

The MCP server offers 13 tools to AI clients: console info, crash reports, memory regions and
reads, program launches and runs, SD listing and download, and BSP reads and LED control.

## Status

Cafe Debug is early software. The first release is 0.1.0. The protocol, command line and data
formats can still change.

Released builds are for Linux x86_64 and macOS arm64. Windows is not supported yet, because parts
of the PC code use Unix-only APIs.

## Quick start

1. Download the release for your PC and the SD card zip from the GitHub releases page, and check
   them against `SHA256SUMS`.
2. Back up `wiiu/environments/aroma/modules/setup/00_mocha.rpx` from your SD card, then copy the
   zip's `wiiu` folder onto the card.
3. Boot the console into Aroma.
4. Start `cafe-debug-toolkit` and enter the console's IP address, or run the CLI:

   ```sh
   cafe-debug --console 192.168.1.20 info
   ```

[docs/install.md](https://github.com/sunryze-git/cafe-debug/blob/main/docs/install.md) covers each step, updating the agent, uninstalling and
troubleshooting.

## Documentation

- [Installation](https://github.com/sunryze-git/cafe-debug/blob/main/docs/install.md)
- [Command line](https://github.com/sunryze-git/cafe-debug/blob/main/docs/cli.md)
- [Desktop app](https://github.com/sunryze-git/cafe-debug/blob/main/docs/toolkit.md)
- [MCP server](https://github.com/sunryze-git/cafe-debug/blob/main/docs/mcp.md)
- [Agent protocol](https://github.com/sunryze-git/cafe-debug/blob/main/docs/protocol.md)
- [Building from source](https://github.com/sunryze-git/cafe-debug/blob/main/docs/building.md)
- [Design](https://github.com/sunryze-git/cafe-debug/blob/main/docs/design.md)
- [Roadmap](https://github.com/sunryze-git/cafe-debug/blob/main/docs/roadmap.md)
- [Contributing](https://github.com/sunryze-git/cafe-debug/blob/main/CONTRIBUTING.md)
- [Changelog](https://github.com/sunryze-git/cafe-debug/blob/main/CHANGELOG.md)

## License

Cafe Debug is licensed under the GNU General Public License, version 2 or (at your option) any later
version. See [LICENSE](LICENSE). The desktop app, `00_mocha.rpx` and the console plugins link components
that require GPL version 3, so those binaries are distributed under GPL-3.0.
Third-party components and their licenses are listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Credits

- [MochaPayload](https://github.com/wiiu-env/MochaPayload) and the rest of
  [wiiu-env](https://github.com/wiiu-env), by Maschell and contributors. `console/mochapayload` is
  a fork of MochaPayload; [console/mochapayload/TOOLKIT.md](console/mochapayload/TOOLKIT.md) lists
  the changes.
- [Aroma](https://aroma.foryour.cafe/), the homebrew environment Cafe Debug runs in.
- [Spleen](https://github.com/fcambus/spleen) by Frederic Cambus, the font of the console crash
  screen (BSD 2-clause).
- [Geist and Geist Mono](https://github.com/vercel/geist-font) by the Geist Project Authors, the
  fonts of the desktop app (SIL Open Font License 1.1).
