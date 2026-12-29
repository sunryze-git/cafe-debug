<div align="center">

# Cafe Debug

**Crash screens, live logs and remote inspection for Wii U homebrew.**

[![CI](https://github.com/sunryze-git/cafe-debug/actions/workflows/ci.yml/badge.svg)](https://github.com/sunryze-git/cafe-debug/actions/workflows/ci.yml)
[![License: GPL v2+](https://img.shields.io/badge/license-GPL--2.0--or--later-blue)](LICENSE)
![Platform: Linux and Windows](https://img.shields.io/badge/PC-Linux%20%7C%20Windows%20x86__64-informational)
![Status: early](https://img.shields.io/badge/status-early-orange)

</div>

Cafe Debug is a debugging agent for the Wii U that runs inside of IOSU. It gives you low-level
system access and keeps working through PowerPC crashes. When the PowerPC dies, CafeOS goes down, but
IOSU stays running, so you can see what happened.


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
- **Crash history**, plus the console's own archive of its last 100 fatal errors.
- **Memory viewer** with search, typed values and snapshots.
- **SD card browser** with downloads, uploads, renames and deletes.
- **Run and wait**: upload a `.wuhb` or `.rpx`, capture its logs, and stop when a marker shows up.
  It requires WIILOAD and suits hardware tests in CI.
- **Remote control**: screenshots and GamePad input from the command line or an AI agent, with an optional
  plugin.
- **CPU monitor**, hardware readings and LED control.
- **Restart** the console, even after a crash.

Cafe Debug provides three interfaces:
- **Desktop App**: For GUI users and interactive debugging.
- **Command Line**: For power users and automated workflows.
- **Model Context Protocol**: For AI agents.

## Quick start

The agent requires [Stroopwafel](https://github.com/StroopwafelCFW/stroopwafel) and Aroma
on a Wii U with 5.5.x firmware. Without Stroopwafel, stay on [v0.5.0](https://github.com/sunryze-git/cafe-debug/releases/tag/v0.5.0). You also
need a Linux or Windows x86_64 PC on the same network.

1. Download `cafe-debug-<version>-linux-x86_64.tar.gz` (or `-windows-x86_64.zip`) and
   `cafe-debug-<version>-sd-card.zip` from
   [Releases](https://github.com/sunryze-git/cafe-debug/releases).
2. Follow [the install guide](docs/install.md) to verify stock Aroma MochaPayload and install the
   agent IPX. If you used an earlier release, restore stock `00_mocha.rpx` first.
3. Boot the console into Aroma through Stroopwafel.
4. Unpack the PC archive and start `./cafe-debug-toolkit`, or use the CLI:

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

Cafe Debug is early software. The protocol, CLI and file formats may still
change. Releases are for Linux and Windows x86_64. macOS support is
[planned](docs/roadmap.md).

## Contributing

Issues and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

GPL-2.0-or-later. The desktop app and some console binaries link GPL-3.0 components, so those
binaries are GPL-3.0. The SD agent is independent Cafe Debug IPX code and does not contain
MochaPayload source. Third-party notices are in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Credits

- [Stroopwafel](https://github.com/StroopwafelCFW/stroopwafel) and [Aroma](https://aroma.foryour.cafe/),
  the boot environment and homebrew environment used by Cafe Debug.
- [MochaPayload](https://github.com/wiiu-env/MochaPayload) by Maschell and contributors is Aroma's
  stock setup module. Cafe Debug requires the verified v0.2.5 file and leaves it unchanged.
- [Spleen](https://github.com/fcambus/spleen) by Frederic Cambus, the crash screen font.
- [Geist](https://github.com/vercel/geist-font), the desktop app's font.

## Disclosures
- AI tools were used in development.
