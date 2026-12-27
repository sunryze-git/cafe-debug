#!/usr/bin/env bash
# Builds the optional Aroma plugins, build/cpu-flusher/cpu-flusher.wps and
# build/remote-control/remote-control.wps
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
deps=$root/build/deps
prefix=$deps/prefix
WUPS_URL=https://github.com/wiiu-env/WiiUPluginSystem.git
WUPS_REV=0e26d9fd2d9db6c356c973a1a79000757802d883
LIBMAPPEDMEMORY_URL=https://github.com/wiiu-env/libmappedmemory.git
LIBMAPPEDMEMORY_REV=8a2273bfa47d7c207bda81f3e823026c5be72f92
LIBRPXLOADER_URL=https://github.com/wiiu-env/librpxloader.git
LIBRPXLOADER_REV=7b055f15f2c0e31af5b0a4ceda44ecb1ec39cc34

# Fetches and builds a library and copies it to its own prefix
library() {
    local url=$1 rev=$2 dir=$deps/$3 out=$prefix/$4
    if [ ! -d "$dir/.git" ]; then
        git clone -q "$url" "$dir"
    fi
    git -C "$dir" checkout -q "$rev"
    # Not in parallel: libmappedmemory's linker script and archive come from one build
    make -j1 -C "$dir"
    mkdir -p "$out"
    cp -r "$dir/include" "$dir/lib" "$out/"
    # librpxloader has no linker script
    if [ -d "$dir/share" ]; then
        cp -r "$dir/share" "$out/"
    fi
}

plugin() {
    local name=$1 source=$root/console/$1 out=$root/build/$1
    mkdir -p "$out"
    make -C "$source" clean
    make -C "$source" WUPS_ROOT="$prefix/wups" WUMS_ROOT="$prefix/wums"
    cp "$source/$name.wps" "$source/$name.elf" "$out/"
    make -C "$source" clean
    sha256sum "$out/$name.wps"
}

library "$WUPS_URL" "$WUPS_REV" wups wups
library "$LIBMAPPEDMEMORY_URL" "$LIBMAPPEDMEMORY_REV" libmappedmemory wums
library "$LIBRPXLOADER_URL" "$LIBRPXLOADER_REV" librpxloader wums
plugin cpu-flusher
plugin remote-control
