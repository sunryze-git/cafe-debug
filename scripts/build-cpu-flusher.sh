#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
deps=$root/build/deps
prefix=$deps/prefix/wups
WUPS_URL=https://github.com/wiiu-env/WiiUPluginSystem.git
WUPS_REV=0e26d9fd2d9db6c356c973a1a79000757802d883

if [ ! -d "$deps/wups/.git" ]; then
    git clone -q "$WUPS_URL" "$deps/wups"
fi
git -C "$deps/wups" checkout -q "$WUPS_REV"
make -C "$deps/wups" -j"$(nproc)"
mkdir -p "$prefix"
cp -r "$deps/wups/include" "$deps/wups/lib" "$deps/wups/share" "$prefix/"

out=$root/build/cpu-flusher
mkdir -p "$out"
make -C "$root/console/cpu-flusher" clean
make -C "$root/console/cpu-flusher" WUPS_ROOT="$prefix"
cp "$root/console/cpu-flusher/cpu-flusher.wps" "$root/console/cpu-flusher/cpu-flusher.elf" "$out/"
make -C "$root/console/cpu-flusher" clean
sha256sum "$out/cpu-flusher.wps"
