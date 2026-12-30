# Install

## What you need

- A Wii U with 5.5.x firmware, booting [Stroopwafel](https://github.com/StroopwafelCFW/stroopwafel) and
  [Aroma](https://aroma.foryour.cafe/).
- A PC on the same network and a way to read the SD card.
- Aroma's WIILOAD plugin for launching programs, starting Wii Mode, or updating the agent from the
  desktop app.

Without Stroopwafel, stay on [v0.5.0](https://github.com/sunryze-git/cafe-debug/releases/tag/v0.5.0).
The IPX port has not been tested on hardware. Use a trusted network. The agent has no password.

## 1. Download

From [Releases](https://github.com/sunryze-git/cafe-debug/releases), get the PC archive and
`cafe-debug-<version>-sd-card.zip`. The PC archive is the Linux tarball or Windows zip. Unpack it and
keep `agent-update/` and `wii-mode/` beside `cafe-debug-toolkit`.

Check the archives against `SHA256SUMS` with `sha256sum` or `certutil -hashfile <file> SHA256`.
The SD archive includes `manual/9smoke.ipx` and `manual/9cafe.ipx`. First install only the smoke
module. Do not activate both modules together.

## 2. Verify the stock MochaPayload module

With the Wii U powered off, back up the SD card on a PC. Check
`wiiu/environments/aroma/modules/setup/00_mocha.rpx`. Verify that the existing file is stock Aroma
MochaPayload v0.2.5, then leave it in place. Both installers check its SHA256
`16921b4059bdc434b481c16ef8380e16c89ff8b2ad78da62d19a2d372d0bc529` before they proceed. If it does
not match, restore the stock file from the
[MochaPayload v0.2.5 release](https://github.com/wiiu-env/MochaPayload/releases/tag/v0.2.5) on the
PC, then check it again. Installing the IPX alongside an older Cafe Debug module would start two agents.

Keep existing `00core.ipx`, `5isfshax.ipx` and `5payldr.ipx` files in place. Never write to SLC.

## 3. Check the loader and install the agent

1. Move any `9cafe.ipx` off the SD card to the PC. Copy `manual/9smoke.ipx` to
   `SD:/wiiu/ios_plugins/9smoke.ipx`. Keep its filename.
2. In the desktop app, enter the Wii U's IP address and press **Connect** before booting
   through Stroopwafel. Leave the connection dialog open. The smoke worker never opens port 7970,
   so the app keeps trying to connect while it records system logs. Look for a new
   `cafe-debug: smoke MCP thread started` line in `logs/<IP>/aroma.log` under the
   [data folder](#files). The worker waits up to 30 seconds for MCP's log ring, prints once and
   exits. The log stream can miss an early message.
3. Power down. On the PC, remove `9smoke.ipx` to undo the test. If the console failed to boot
   or you cannot verify the message, check the boot logs before trying the full plugin.
4. Copy `manual/9cafe.ipx` to `SD:/wiiu/ios_plugins/9cafe.ipx`. Boot again and connect.
   To undo this step, power down and remove only `9cafe.ipx` on the PC. Leave stock Aroma in place.

On a boot that shows minute's text, the full plugin can replace it with the raw IOSU log
until MCP starts launching the PowerPC. The TV and GamePad are checked separately. If minute
boots without a display, uses a different layout or leaves too little time, you may see no log.
Use the connection check below to verify the agent.

## 4. Connect

- **Desktop app:** run `./cafe-debug-toolkit` and enter the console's address.
- **CLI:** `./cafe-debug --console 192.168.1.20 info`.
- **MCP server:** see [mcp.md](mcp.md).

Only one Cafe Debug client can connect at a time. Disconnect the app before using the CLI or MCP
server.

## Remote control

The optional `remote-control` plugin lets the CLI and AI agents take screenshots and send GamePad
input. Copy `optional/wiiu/environments/aroma/plugins/remote-control.wps` to the matching folder on
the card, then open Aroma's plugin menu (L + D-pad Down + Minus), choose **Cafe Debug remote
control** and set **Allow control from the network**. The setting is kept.

It has no password. While enabled, anyone on your network can see your screens and press buttons.
Turn it off when you do not need it and never forward its port.

## Updating the agent

Replace `SD:/wiiu/ios_plugins/9cafe.ipx` with the release's `manual/9cafe.ipx` from a PC, with the
console powered down. The desktop app's **Update agent** also installs the new agent when WIILOAD is
available. Neither route replaces stock `00_mocha.rpx`. The installer refuses to proceed unless
Stroopwafel's `00core.ipx` (or `wafel_core.ipx`) is present, the smoke plugin is absent
and the stock MochaPayload hash matches. A legacy agent needs the PC migration above.

The SD archive also contains `wiiu/apps/cafe-debug-agent-installer.wuhb`. Run it in Aroma to
install the latest stable release once that release includes an IPX. Press A to confirm or B to
cancel. Close other programs that write to SD while installing. The installer checks
`SHA256SUMS` and restarts on success. Both installers stage `9cafe.ipx.new`
and keep a verified `9cafe.ipx.<hash>.bak` of an existing plugin. After an interrupted install,
inspect the backup and `9cafe.ipx.rollback` on a PC before retrying. Restore a known good copy
as `9cafe.ipx` or leave the agent off the card.

## Agent settings

The agent reads `wiiu/cafe-debug/agent.cfg` at boot. Missing settings keep their defaults. Supported
keys are:

```ini
# Leave PowerPC crashes to the console
crash_handler = off
# Draw the crash report on the TV and GamePad after a crash
crash_screen = off
# Flash the power LED after a crash
crash_led = off
# Show a screen for an IOSU process fault or panic
iosu_fault_screen = on
# Show the system log while one title replaces another
title_switch_log = on
```

Each value is `on` or `off`. Lines starting with `#` or `;` are comments. Unknown keys are skipped.
Keep the file at or below 1024 bytes. Changes take effect at the next boot.

`title_switch_log` is experimental and off unless you turn it on here. The desktop app has no switch
for it. When you start or close a title through the HOME Menu, the log replaces HOME's last picture
on the TV and GamePad until the new title draws. It does not cover the boot logo, opening HOME, or
applets such as the browser. See [how it works](../console/agent/README.md#title-switch-log).

The desktop app saves settings through a temporary `.new` file. If there is an existing config, it
is renamed to `.bak` before the new file is published. On boot, if the live config is missing, the
agent reads `.bak`. If a save reports failure, reload settings and inspect `agent.cfg`, `agent.cfg.new`
and `agent.cfg.bak` on the SD card before editing them by hand. Do not delete a backup until the
live file is confirmed.

With `crash_handler = off`, the agent leaves MCP's normal PowerPC crash handling in place. It skips
the crash report, screen and LED pattern. `crash_screen = off` still allows the report to reach the
PC, and POWER and EJECT retain their shutdown and restart behavior.

### IOSU fault screen

IOSU is the console's operating system on the ARM processor. With `iosu_fault_screen = on`, a fault
or panic in a process can stop that thread and show its details on the TV and GamePad. A kernel
fault can leave IOSU less reliable. POWER turns the console off and EJECT restarts it. There is no
way to continue. If BSP stopped, the buttons may not respond. Kernel panics can still freeze the
console. Stroopwafel intercepts them by default, and MCP can later change the reset behavior.

## Uninstalling

Power down and use a PC to remove `9cafe.ipx` or `9smoke.ipx` from `SD:/wiiu/ios_plugins/`.
Keep `00core.ipx`, `5isfshax.ipx` and `5payldr.ipx` as they were. Remove optional Cafe Debug
plugins only if you installed them. On the PC, remove the program folder and Cafe Debug's config
and data folders if you no longer need them.

## Troubleshooting

### Agent does not start

- Confirm the console boots through Stroopwafel into Aroma and uses 5.5.x firmware.
- Confirm the stock MochaPayload file hash matches the value above.
- Confirm `9cafe.ipx` is the production module and that you did not install both agent modules.
- For recovery, power down and remove the Cafe Debug IPX on a PC. Leave stock Aroma in place.

### Can't connect

- Check that the console is booted into Aroma, not Wii Mode.
- Close any other Cafe Debug client.
- Test port 7970 with `nc -vz 192.168.1.20 7970`.

### No logs

Allow incoming TCP 7965 and UDP 4405 in the PC firewall. For the smoke test, press **Connect**
before boot and check the new lines in `logs/<IP>/aroma.log`. Terminal requires the full agent.

### Uploads fail

Launching programs and starting Wii Mode need Aroma's WIILOAD plugin on TCP 4299. Uploads are also
refused after a crash. Restart the console first.

## Ports

| Port | Direction | Used for |
|---|---|---|
| TCP 7970 | PC to console | The agent |
| TCP 7972 | PC to console | The `remote-control` plugin |
| TCP 4299 | PC to console | WIILOAD uploads |
| UDP 4445 | PC to console | Requests system log output |
| TCP 7965 | console to PC | System log |
| UDP 4405 | console to PC | Program log |
| UDP 7971 | PC to console | Frame captures |

## Files

| What | Where |
|---|---|
| Settings | `~/.config/cafe-debug/toolkit.json` |
| Sessions, logs, runs, crash archive | `~/.local/share/cafe-debug/` |

Both follow `XDG_CONFIG_HOME` and `XDG_DATA_HOME`. On Windows they default to
`%APPDATA%\\cafe-debug\\toolkit.json` and `%LOCALAPPDATA%\\cafe-debug\\`.
