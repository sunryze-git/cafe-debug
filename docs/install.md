# Installing Cafe Debug

## Requirements

- A Wii U running [Aroma](https://aroma.foryour.cafe/), with its SD card.
- A PC running Linux x86_64 or macOS arm64, on the same local network as the console. Windows is not
  supported yet.
- A way to copy files to the SD card, such as a card reader.
- Aroma's WIILOAD plugin, if you want to run programs from the PC, update the agent from the desktop
  app or start Wii Mode. Reading crashes, logs, memory and the SD card does not need it.

## Download

Each release on the GitHub releases page has four assets. For version 0.1.0:

| Asset | Contents |
|---|---|
| `cafe-debug-0.1.0-linux-x86_64.tar.gz` | The PC programs for Linux |
| `cafe-debug-0.1.0-macos-arm64.tar.gz` | The PC programs for macOS on Apple silicon |
| `cafe-debug-0.1.0-sd-card.zip` | The files for the console's SD card |
| `SHA256SUMS` | SHA-256 checksums of the other assets |

Download the archive for your PC, the SD card zip and `SHA256SUMS` into one folder, then check them:

```sh
sha256sum --check --ignore-missing SHA256SUMS      # Linux
shasum -a 256 --check --ignore-missing SHA256SUMS  # macOS
```

Each file you downloaded should be reported as `OK`.

Unpack the PC archive. It holds a folder `cafe-debug-0.1.0-<platform>/` with:

| Path | What |
|---|---|
| `cafe-debug` | The command line tool |
| `cafe-debug-toolkit` | The desktop app |
| `cafe-debug-mcp` | The MCP server for AI clients |
| `agent-update/` | `toolkit-install.wuhb` and `manifest.json`, used by the desktop app to update the agent |
| `wii-mode/` | `vwii-launch.wuhb`, used by the desktop app to start Wii Mode |
| `README.md`, `LICENSE`, `THIRD_PARTY_NOTICES.md` | Documentation and licenses |

Keep `agent-update/` and `wii-mode/` next to `cafe-debug-toolkit`. The desktop app looks for them in
the folder that holds its executable. `WIIU_AGENT_UPDATE_DIR` and `WIIU_WII_MODE_DIR` point it to
other folders.

On macOS, Gatekeeper may block binaries downloaded from the internet that are not notarized. You can
allow them under System Settings, Privacy & Security, or remove the quarantine attribute:

```sh
xattr -dr com.apple.quarantine cafe-debug-0.1.0-macos-arm64
```

## Install on the console

The SD card zip contains:

```
wiiu/environments/aroma/modules/setup/00_mocha.rpx
optional/wiiu/environments/aroma/plugins/cpu-flusher.wps
LICENSE
THIRD_PARTY_NOTICES.md
```

`00_mocha.rpx` is MochaPayload with the Cafe Debug agent built in. It replaces the `00_mocha.rpx` that
Aroma ships. It still does what the stock module does, and it also starts the agent at every boot.

1. Turn the console off and put its SD card in your PC.
2. Back up the stock module. Copy `wiiu/environments/aroma/modules/setup/00_mocha.rpx` from the card
   to your PC. Keep this copy: you need it to uninstall.
3. Copy the zip's `wiiu` folder to the root of the SD card and let it replace `00_mocha.rpx`. Leave
   the `optional` folder out for now (see [CPU readings](#cpu-readings)).
4. Put the card back and boot the console into Aroma.

## First connection

Find the console's IP address, for example in your router's list of clients or in the console's
internet settings. The examples here use `192.168.1.20`.

The agent listens on TCP port 7970. Connect to `192.168.1.20` or `192.168.1.20:7970`.

### Desktop app

Start `cafe-debug-toolkit`. It opens with a console picker. Enter the address and connect. The app
remembers the last eight consoles it connected to. Once connected, the Dashboard shows the agent's
version and the crash count.

### Command line

The CLI has no built-in console address. Pass `--console` or set `WIIU_CONSOLE`:

```sh
./cafe-debug --console 192.168.1.20 info
export WIIU_CONSOLE=192.168.1.20
./cafe-debug info
```

`info` prints the agent's name, protocol version and crash count. An agent from a release prints a
name like `cafe-debug iosu agent build:<build id>`.

The agent serves one client at a time. Close the desktop app, or use Change console in it, before you
use the CLI or the MCP server, and the other way around.

### MCP server

`cafe-debug-mcp` reads the console address from `WIIU_CONSOLE` in its environment. See
[mcp.md](mcp.md) to register it with an AI client.

## Updating the agent

Later releases of the PC programs come with a newer agent in `agent-update/`. The desktop app
compares the build the console reports with that package and shows the result on the Dashboard,
next to Update agent. The button is enabled when the builds differ.

Update agent asks for confirmation, then sends `toolkit-install.wuhb` to the console through
Aroma's WIILOAD plugin. The installer on the console:

1. backs up the current `00_mocha.rpx` on the SD card as
   `00_mocha.rpx.before-led-<CRC32>.bak` in the same folder, and checks the backup,
2. writes the new module and reads it back to check it,
3. returns to the menu.

The desktop app then resets the console and reconnects. The update is confirmed when the agent
reports the new build after the reset. If it still reports the old one, the app asks you to reset
again or retry.

The power controls stay blocked while the installer runs. If the app cannot confirm that the
installer finished, they stay blocked after a restart of the app too. Check that the console is back
at its menu, then confirm "The installer has finished" in the app to unlock them.

The app only installs from the local `agent-update/` folder. It downloads nothing. It does not offer
an update when the console's agent is unknown, for example when the console runs the stock Mocha.
Install from the SD card zip in that case.

## Aroma updates

An Aroma update can bring back the stock `00_mocha.rpx`, which removes the agent. The console then
works as before, but nothing answers on port 7970. Copy the release's `00_mocha.rpx` to the card
again to reinstall.

If you update Aroma, check its release notes for changes to MochaPayload. Cafe Debug's module is a
fork of a specific MochaPayload version, and replacing a newer stock module with it puts that older
MochaPayload back.

## Uninstalling

1. Turn the console off and put its SD card in your PC.
2. Copy the stock `00_mocha.rpx` you backed up to `wiiu/environments/aroma/modules/setup/`,
   replacing Cafe Debug's. If you have no backup, take `00_mocha.rpx` from the Aroma release you use.
3. Delete the `.bak` files next to it if the desktop app made any, and
   `wiiu/environments/aroma/plugins/cpu-flusher.wps` if you installed it.
4. On the PC, delete the program folder. To remove saved data too, delete
   `$XDG_DATA_HOME/cafe-debug` (default `~/.local/share/cafe-debug`) and
   `$XDG_CONFIG_HOME/cafe-debug` (default `~/.config/cafe-debug`).

## CPU readings

The agent measures how busy each PowerPC core is from the idle times Cafe OS keeps in memory. The
PowerPC holds those values in its cache, so the agent can read stale values while the running program
uses little memory. The optional `cpu-flusher` plugin writes them back to memory every 100 ms in every
application, which keeps the readings accurate.

To install it, copy `optional/wiiu/environments/aroma/plugins/cpu-flusher.wps` from the zip to
`wiiu/environments/aroma/plugins/` on the SD card. It takes effect after Aroma loads its plugins
again, for example after a reboot. Without it, the CPU monitor still works but can read wrong under
light loads.

## Where data is kept

| What | Where |
|---|---|
| Settings | `$XDG_CONFIG_HOME/cafe-debug/toolkit.json`, default `~/.config/cafe-debug/toolkit.json` |
| Sessions, logs, runs, the console archive | `$XDG_DATA_HOME/cafe-debug/`, default `~/.local/share/cafe-debug/` |
| Console UI sounds and fonts (optional) | `system-ui/` in the data folder, or the folder in `WIIU_UI_ASSETS` |

Folders named `wiiu-debug` from earlier versions are moved to `cafe-debug` once.

Cafe Debug does not ship the console's UI sounds. Without them the desktop app plays generated tones
for short cues. If you have the sound files, put them in the `system-ui` folder or import them in
Settings.

## Troubleshooting

### Connection refused, or the connection times out

- Check the address. The desktop app shows it in the header, the CLI uses `--console` or
  `WIIU_CONSOLE`. `WIIU_CONSOLE` also overrides the console the desktop app saved.
- Check that the console has booted into Aroma and is at its menu or running a program. The agent
  does not run in Wii Mode.
- Check that Cafe Debug's `00_mocha.rpx` is on the card. After an Aroma update the stock one may be
  back (see [Aroma updates](#aroma-updates)).
- Only one client can be connected. Close other copies of the desktop app, the CLI's `watch` and
  MCP servers that use the same console.
- `nc -vz 192.168.1.20 7970` tests the port without the toolkit.

### Wrong address

The console's address can change when the router hands out a new lease. Reserve an address for the
console in the router, or look it up again. A host name works too if your network resolves it. Use
`host:port` only if the agent listens on a port other than 7970.

### No logs, or "port in use"

The console's system log and the program's log are sent to the PC, so the PC listens on two ports:

| Port | Protocol | Carries |
|---|---|---|
| 7965 | TCP | The console's system log. The PC sends a beacon to UDP 4445 on the console, and the console connects back to the PC on this port |
| 4405 | UDP | The program's own log, for example from WHBLogUdp |

Allow incoming TCP 7965 and UDP 4405 from the console's address in your PC's firewall. On Linux with
firewalld, for example:

```sh
sudo firewall-cmd --add-port=7965/tcp --add-port=4405/udp
```

On macOS, allow incoming connections for `cafe-debug-toolkit` and `cafe-debug` when the system asks.

Only one program on the PC can hold these ports. If another log receiver is running, the desktop app
reports the busy port, and `cafe-debug run` refuses to start. Close the other receiver first.

The PC also connects out to the console on TCP 7970 (agent), TCP 4299 (WIILOAD uploads) and UDP 7971
(the live frame stream of instrumented applications in the Monitor view). Firewalls that block
outgoing traffic need to allow these.

### Uploads fail

Program runs, agent updates and Wii Mode use Aroma's WIILOAD plugin on TCP 4299. Check that the plugin
is installed and enabled in Aroma. Uploads also refuse to start when the agent reports an earlier
crash: restart the console first.

### Update agent is dimmed

The button is enabled only when the app finds `agent-update/` (or `WIIU_AGENT_UPDATE_DIR`) and the
console's agent reports a known build that differs from the package, or an older agent without a
build ID. The text next to it says which
case applies. If the console runs the stock Mocha or an unknown agent, install from the SD card zip.
