<div align="center">

# Cafe Debug

**Crash screens, live logs and remote inspection for Wii U homebrew.**

[![CI](https://github.com/sunryze-git/cafe-debug/actions/workflows/ci.yml/badge.svg)](https://github.com/sunryze-git/cafe-debug/actions/workflows/ci.yml)
[![License: GPL v2+](https://img.shields.io/badge/license-GPL--2.0--or--later-blue)](LICENSE)
![Platform: Linux](https://img.shields.io/badge/PC-Linux%20x86__64-informational)
![Status: early](https://img.shields.io/badge/status-early-orange)

</div>

Cafe Debug runs a small agent inside IOSU, the Wii U's ARM side. When your game crashes, the
PowerPC goes down but IOSU keeps running, so the agent can still show you what happened and answer
your PC.

<p align="center">
  <img src="docs/images/dashboard.png" alt="The Cafe Debug desktop app's Dashboard" width="860">
</p>

<table>
  <tr>
    <td width="50%"><img src="docs/images/crash-screen.png" alt="Crash screen on the TV"><br><sub><b>On the console:</b> the crash screen on the TV and GamePad</sub></td>
    <td width="50%"><img src="docs/images/crash-report.png" alt="Crash report in the desktop app"><br><sub><b>On the PC:</b> the same crash, with source lines from your ELF</sub></td>
  </tr>
  <tr>
    <td><img src="docs/images/terminal.png" alt="Live log terminal"><br><sub>System and program logs, live</sub></td>
    <td><img src="docs/images/monitor.png" alt="CPU and hardware monitor"><br><sub>Per-core CPU and hardware readings</sub></td>
  </tr>
</table>

## Features

- **Crash screen** on the TV and GamePad, with demangled stack traces and registers.
- **Live logs** from the system and your program in one searchable view, recorded per boot.
- **Crash history**, including the console's own archive of its last 100 fatal errors.
- **Memory viewer** with search, typed values and snapshots.
- **SD card browser** with downloads.
- **Run and wait**: upload a `.wuhb` or `.rpx`, capture its logs, and stop when a marker shows up.
  Handy for hardware tests in CI.
- **CPU monitor**, hardware readings and LED control.
- **Restart** the console, even after a crash.

There are three ways to use it: a desktop app, a command line tool, and an MCP server for AI agents.

## Quick start

You need a Wii U running [Aroma](https://aroma.foryour.cafe/) and a Linux x86_64 PC on the same
network.

1. Download `cafe-debug-<version>-linux-x86_64.tar.gz` and `cafe-debug-<version>-sd-card.zip` from
   [Releases](https://github.com/sunryze-git/cafe-debug/releases).
2. On the SD card, back up `wiiu/environments/aroma/modules/setup/00_mocha.rpx`. Then copy the
   zip's `wiiu` folder onto the card.
3. Boot the console into Aroma.
4. Unpack the tarball and start `./cafe-debug-toolkit`, or use the CLI:

   ```sh
   ./cafe-debug --console 192.168.1.20 info
   ```

If it doesn't connect, see [troubleshooting](docs/install.md#troubleshooting).

## Documentation

| | |
|---|---|
| [Install](docs/install.md) | Setup, updating, uninstalling, troubleshooting |
| [Desktop app](docs/toolkit.md) | A tour of the app |
| [Command line](docs/cli.md) | Every `cafe-debug` command |
| [MCP server](docs/mcp.md) | Hooking it up to an AI client |
| [Building](docs/building.md) | Building from source |
| [Protocol](docs/protocol.md) | The agent's wire protocol |
| [Roadmap](docs/roadmap.md) | What's planned |

## Status

Early software. Version 0.1.0 is the first release, and the protocol, CLI and file formats may still
change. Only Linux is supported for now. Windows support is [planned](docs/roadmap.md).

## Contributing

Issues and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

GPL-2.0-or-later. The desktop app, `00_mocha.rpx` and the console plugins link GPL-3.0 components, so
those binaries are GPL-3.0. Third-party notices are in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Credits

- [MochaPayload](https://github.com/wiiu-env/MochaPayload) and [wiiu-env](https://github.com/wiiu-env)
  by Maschell and contributors. `console/mochapayload` is a fork; its changes are listed in
  [TOOLKIT.md](console/mochapayload/TOOLKIT.md).
- [Aroma](https://aroma.foryour.cafe/), the homebrew environment Cafe Debug runs in.
- [Spleen](https://github.com/fcambus/spleen) by Frederic Cambus, the crash screen font.
- [Geist](https://github.com/vercel/geist-font), the desktop app's font.
