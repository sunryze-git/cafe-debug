#!/usr/bin/env bash
set -euo pipefail

export DEVKITARM=$DEVKITPRO/devkitARM
export PATH=$DEVKITARM/bin:$PATH

root=$(cd "$(dirname "$0")/.." && pwd)
deps=$root/build/deps
prefix=$deps/prefix/wut/usr
work=$root/build/mochapayload

LIBMOCHA_URL=https://github.com/wiiu-env/libmocha.git
LIBMOCHA_REV=50fefdf8307a875c63bdbdcf6c973779d4ddac92
LIBSTROOPWAFEL_URL=https://github.com/StroopwafelCFW/libstroopwafel.git
LIBSTROOPWAFEL_REV=a516bef932edf91415f94b106df3002891530082

fetch() {
    local url=$1 rev=$2 dir=$deps/$3
    if [ ! -d "$dir/.git" ]; then
        git clone -q "$url" "$dir"
    fi
    git -C "$dir" checkout -q "$rev"
}

build_library() {
    local dir=$deps/$1
    make -C "$dir" clean
    make -C "$dir" -j"$(nproc)"
    mkdir -p "$prefix"
    cp -r "$dir/lib" "$dir/include" "$prefix"
}

mkdir -p "$deps"
fetch "$LIBMOCHA_URL" "$LIBMOCHA_REV" libmocha
fetch "$LIBSTROOPWAFEL_URL" "$LIBSTROOPWAFEL_REV" libstroopwafel
build_library libmocha
build_library libstroopwafel

mkdir -p "$work"
rsync -a --delete "$root/mochapayload/" "$work/"

# The official build runs in /project, whose path ends up in assert messages and shifts every address
bwrap --tmpfs / --dev /dev --proc /proc --ro-bind /nix /nix --ro-bind /etc /etc --ro-bind /run /run \
    --ro-bind /bin /bin --ro-bind /usr /usr --bind /tmp /tmp --bind /home /home --bind "$work" /project \
    make -C /project LIBDIRS="\$(PORTLIBS) \$(WUT_ROOT) $prefix"
