#!/usr/bin/env bash
# Builds every console artifact into build/: the agent update package with 9cafe.ipx,
# agent-installer.wuhb, vwii-launch.wuhb and the plugins cpu-flusher.wps and remote-control.wps. CA_BUNDLE is the PEM file of root
# certificates the installer trusts, by default the system's.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)

: "${DEVKITPRO:?set DEVKITPRO to the devkitPro root}"
export PATH=$DEVKITPRO/portlibs/wiiu/bin:$DEVKITPRO/devkitPPC/bin:$PATH

require() {
    if [[ ! -s "$1" ]]; then
        echo "missing build output: $1" >&2
        exit 1
    fi
}

bash "$root/scripts/build-agent-update.sh"

ca_bundle=${CA_BUNDLE:-${NIX_SSL_CERT_FILE:-/etc/ssl/certs/ca-certificates.crt}}
powerpc-eabi-cmake -S "$root/console/agent-installer" -B "$root/build/agent-installer" -G Ninja \
    -DCA_BUNDLE="$ca_bundle"
cmake --build "$root/build/agent-installer"

powerpc-eabi-cmake -S "$root/console/vwii-launch" -B "$root/build/vwii-launch" -G Ninja
cmake --build "$root/build/vwii-launch"

bash "$root/scripts/build-plugins.sh"

for output in agent/9cafe.ipx agent/9smoke.ipx agent-update/toolkit-install.wuhb agent-update/manifest.json \
    agent-installer/agent-installer.wuhb vwii-launch/vwii-launch.wuhb cpu-flusher/cpu-flusher.wps \
    remote-control/remote-control.wps; do
    require "$root/build/$output"
done
sha256sum "$root/build/agent/9cafe.ipx" "$root/build/agent/9smoke.ipx" "$root/build/agent-update/toolkit-install.wuhb" \
    "$root/build/agent-installer/agent-installer.wuhb" "$root/build/vwii-launch/vwii-launch.wuhb" "$root/build/cpu-flusher/cpu-flusher.wps" \
    "$root/build/remote-control/remote-control.wps"
