# Install

## What you need

- A Wii U running [Aroma](https://aroma.foryour.cafe/), and a way to get at its SD card.
- A Linux x86_64 PC on the same network.
- Aroma's WIILOAD plugin, if you want to launch programs, update the agent or start Wii Mode from the
  PC. Everything else works without it.

## 1. Download

From [Releases](https://github.com/sunryze-git/cafe-debug/releases), get:

- `cafe-debug-<version>-linux-x86_64.tar.gz` or `cafe-debug-<version>-windows-x86_64.zip`: the PC
  programs
- `cafe-debug-<version>-sd-card.zip`: the files for the SD card
- `SHA256SUMS`

Check them and unpack the PC programs:

```sh
sha256sum --check SHA256SUMS
tar xf cafe-debug-*-linux-x86_64.tar.gz
```

On Windows, check the zip with `certutil -hashfile <file> SHA256` against `SHA256SUMS` and extract it.

Keep the `agent-update/` and `wii-mode/` folders next to `cafe-debug-toolkit` (`cafe-debug-toolkit.exe`
on Windows). The app needs them.

## 2. Set up the SD card

Cafe Debug replaces Aroma's `00_mocha.rpx` with a version that also starts the agent. Everything the
stock module does still works.

1. Put the console's SD card in your PC.
2. Copy `wiiu/environments/aroma/modules/setup/00_mocha.rpx` somewhere safe. You need it to
   uninstall.
3. Copy the zip's `wiiu` folder to the root of the card. This replaces `00_mocha.rpx`.
4. Optional: copy `optional/wiiu/environments/aroma/plugins/cpu-flusher.wps` to
   `wiiu/environments/aroma/plugins/`. Without it, CPU readings can be wrong when the running program
   is mostly idle.
5. Optional: copy `remote-control.wps` from the same folder to `wiiu/environments/aroma/plugins/`, for
   screenshots and GamePad input from the PC. See [Remote control](#remote-control).
6. Put the card back and boot into Aroma.

Instead of steps 2 and 3 you can install from the console: copy only
`wiiu/apps/cafe-debug-agent-installer.wuhb` from the zip to the card (or send it with WIILOAD), and
start **Cafe Debug agent installer** from the Wii U Menu. It needs the console online. It downloads
the agent from the latest release, checks it, backs up your `00_mocha.rpx` as
`00_mocha.rpx.<hash>.bak`, installs the new one and restarts the console.

## 3. Connect

Find the console's IP address in your router or in the console's internet settings.

- **Desktop app:** run `./cafe-debug-toolkit` and enter the address.
- **CLI:** `./cafe-debug --console 192.168.1.20 info`, or `export WIIU_CONSOLE=192.168.1.20` once.
- **MCP server:** see [mcp.md](mcp.md).

The agent accepts one client at a time. Disconnect the app before you use the CLI or the MCP server,
and the other way around.

## Remote control

The `remote-control` plugin lets the CLI and AI agents take screenshots and send GamePad input. After
copying it to the card, turn it on once: open Aroma's plugin menu (L + D-pad Down + Minus), choose
**Cafe Debug remote control** and set **Allow control from the network**. The setting is kept.

It has no password. While it is on, anyone on your network can see your screens and press buttons, so turn
it off when you don't need it, and never forward its port.

## Updating the agent

New releases ship a newer agent. When the console's agent differs from the one bundled with the app,
the Dashboard enables **Update agent**. It uploads an installer through WIILOAD, which backs up
`00_mocha.rpx`, writes the new one, and restarts the console.

If the app can't confirm the installer finished, it keeps the power buttons locked, even after a
restart. Once the console is back at its menu, confirm "The installer has finished" in the app.

If the console runs stock Mocha, or an agent the app doesn't recognize, run the agent installer on the
console ([step 2](#2-set-up-the-sd-card)) or install from the SD card zip.

## Agent settings

The agent reads `wiiu/cafe-debug/agent.cfg` on the SD card when the console boots. Without the file,
every feature is on except `iosu_fault_screen`. To change one, create the file with any of these lines:

```ini
# Leave PowerPC crashes to the console
crash_handler = off
# Draw the crash report on the TV and the GamePad after a crash
crash_screen = off
# Flash the power LED blue and red after a crash
crash_led = off
# Show the system log during title switches
title_switch_log = off
# Show a crash screen when a process of IOSU itself faults or panics (off by default, see below)
iosu_fault_screen = on
```

Each value is `on` or `off`. Lines starting with `#` are comments, and the agent skips keys and values
it doesn't know. Keep the file at or below 1024 bytes. Earlier agents read the first 1024 bytes
of larger files. This agent ignores the whole file to avoid reading a truncated value.
Changes take effect at the next boot.

With `crash_handler = off`, the agent leaves MCP's normal PowerPC crash handling in place. It skips
the program's crash report, screen and LED pattern and keeps the saved choices. The loading log is
independent. With just `crash_screen = off`, the report still reaches the PC, and POWER and EJECT
still turn the console off and restart it.

The separate `iosu_fault_screen` option still applies to IOSU panics. Whether it can catch a panic
in MCP after a PowerPC crash with the handler off has not been tested on hardware.

### IOSU fault screen

IOSU is the operating system on the console's ARM processor, and the agent runs inside it. By default,
a bad memory access or illegal instruction in any IOSU process makes IOSU panic and the console
restarts, or freeze until you hold POWER if the console boots through Stroopwafel. So does a process that
panics on purpose, by calling `IOS_Panic`. With `iosu_fault_screen = on`, only the thread that faulted or
panicked stops. The agent then stops the running program, silences the sound and shows the IOSU process, the thread, its registers and
a panic's message on the TV and the GamePad.
When a process's system call faults inside the IOSU kernel, the screen says "in the kernel". The kernel may have
stopped halfway through a change to its own data, so the rest of IOSU is less reliable than after other faults.
POWER turns the console off and EJECT restarts it. There is no way to continue.

With Stroopwafel, the setting also makes panics of the IOSU kernel restart the console again instead of freezing it.
The message is then at the start of the next boot's system log.

On a console, a bad read, a bad jump and a call of `IOS_Panic` in IOS-MCP have been tested. Faults and panics
in other processes, illegal instructions and `swi` instructions have not. It is off by default because the rest of IOSU keeps running
after the fault, where a panic would have stopped everything. Turn it on for debugging IOSU, not for everyday use.

It cannot show:

- a panic of the IOSU kernel itself, such as for a damaged heap, a thread that overran its stack or a memory
  protection violation. The console restarts;
- a fault that takes down something the agent needs. If the agent's own screen thread faults, IOSU panics
  as without the setting;
- the kind of fault and the address it was about, unless it was an illegal instruction. IOSU only keeps
  the registers;
- an IOSU fault after a PowerPC crash. The PowerPC's crash screen stays.

If the setting has no effect, look for `cafe-debug: IOSU fault screen` in the system log after a boot. The
agent leaves IOSU alone when its kernel does not look as expected, and says so there.

## Aroma updates

An Aroma update can put the stock `00_mocha.rpx` back, which removes the agent. Run the agent
installer again, or copy Cafe Debug's version onto the card. If the new Aroma includes MochaPayload changes, our module is an older
fork and will roll those back.

## Uninstalling

1. Put your backed-up `00_mocha.rpx` back in `wiiu/environments/aroma/modules/setup/`. If you lost
   it, take the one from your Aroma release.
2. Delete any `00_mocha.rpx.*.bak` files next to it, `cpu-flusher.wps` and `remote-control.wps` if you installed them, and
   `wiiu/cafe-debug/` if you created `agent.cfg`.
3. On the PC, delete the program folder, `~/.local/share/cafe-debug` and `~/.config/cafe-debug`.

## Troubleshooting

### Can't connect

- Make sure the console is booted into Aroma. The agent doesn't run in Wii Mode.
- Check that Cafe Debug's `00_mocha.rpx` is still on the card (see [Aroma updates](#aroma-updates)).
- Close other clients: another copy of the app, `cafe-debug watch`, or an MCP server.
- Test the port directly: `nc -vz 192.168.1.20 7970`.
- If the address keeps changing, reserve one for the console in your router.

### No logs

The console sends its logs to the PC, so your firewall must allow incoming **TCP 7965** and
**UDP 4405**. With firewalld:

```sh
sudo firewall-cmd --add-port=7965/tcp --add-port=4405/udp
```

Only one program can hold those ports at a time. Close any other log receiver.

### Uploads fail

Launching programs, updating the agent and starting Wii Mode need Aroma's WIILOAD plugin (TCP 4299).
Uploads are also refused after a crash. Restart the console first.

## Ports

| Port | Direction | Used for |
|---|---|---|
| TCP 7970 | PC to console | The agent |
| TCP 7972 | PC to console | The `remote-control` plugin |
| TCP 4299 | PC to console | WIILOAD uploads |
| UDP 4445 | PC to console | Asks the console to start sending its system log |
| TCP 7965 | console to PC | System log |
| UDP 4405 | console to PC | Program log (for example `WHBLogUdp`) |
| UDP 7971 | PC to console | Frame captures from instrumented programs |

## Files

| What | Where |
|---|---|
| Settings | `~/.config/cafe-debug/toolkit.json` |
| Sessions, logs, runs, crash archive | `~/.local/share/cafe-debug/` |

Both follow `XDG_CONFIG_HOME` and `XDG_DATA_HOME`. On Windows they default to
`%APPDATA%\cafe-debug\toolkit.json` and `%LOCALAPPDATA%\cafe-debug\`.
