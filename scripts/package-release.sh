#!/usr/bin/env bash
# Usage: package-release.sh VERSION PLATFORM
# PLATFORM linux-x86_64 or macos-arm64 packs the release binaries from target/release and the console
# packages from build/ into build/release/cafe-debug-VERSION-PLATFORM.tar.gz; sd-card packs
# build/release/cafe-debug-VERSION-sd-card.zip
set -euo pipefail

if [[ $# -ne 2 ]]; then
    echo "usage: $0 VERSION linux-x86_64|macos-arm64|sd-card" >&2
    exit 2
fi
version=$1
platform=$2
root=$(cd "$(dirname "$0")/.." && pwd)
build=$root/build
target=${CARGO_TARGET_DIR:-$root/target}/release
out=$build/release
name=cafe-debug-$version-$platform
stage=$out/stage/$name

require() {
    local path
    for path in "$@"; do
        if [[ ! -s "$path" ]]; then
            echo "missing release input: $path" >&2
            exit 1
        fi
    done
}

place() {
    local source=$1 destination=$2
    mkdir -p "$(dirname "$destination")"
    cp "$source" "$destination"
}

case $platform in
    linux-x86_64 | macos-arm64)
        binaries=("$target/cafe-debug" "$target/cafe-debug-toolkit" "$target/cafe-debug-mcp")
        documents=("$root/README.md" "$root/LICENSE" "$root/THIRD_PARTY_NOTICES.md")
        packages=("$build/agent-update/toolkit-install.wuhb" "$build/agent-update/manifest.json"
            "$build/vwii-launch/vwii-launch.wuhb")
        require "${binaries[@]}" "${documents[@]}" "${packages[@]}"
        rm -rf "$stage"
        mkdir -p "$stage"
        for file in "${binaries[@]}" "${documents[@]}"; do
            place "$file" "$stage/$(basename "$file")"
        done
        chmod 755 "$stage/cafe-debug" "$stage/cafe-debug-toolkit" "$stage/cafe-debug-mcp"
        place "${packages[0]}" "$stage/agent-update/toolkit-install.wuhb"
        place "${packages[1]}" "$stage/agent-update/manifest.json"
        place "${packages[2]}" "$stage/wii-mode/vwii-launch.wuhb"
        archive=$out/$name.tar.gz
        rm -f "$archive"
        # macOS tar would otherwise add AppleDouble files for extended attributes
        COPYFILE_DISABLE=1 tar -C "$out/stage" -czf "$archive" "$name"
        ;;
    sd-card)
        module=$build/mochapayload/00_mocha.rpx
        plugin=$build/cpu-flusher/cpu-flusher.wps
        documents=("$root/LICENSE" "$root/THIRD_PARTY_NOTICES.md")
        require "$module" "$plugin" "${documents[@]}"
        rm -rf "$stage"
        for file in "${documents[@]}"; do
            place "$file" "$stage/$(basename "$file")"
        done
        place "$module" "$stage/wiiu/environments/aroma/modules/setup/00_mocha.rpx"
        place "$plugin" "$stage/optional/wiiu/environments/aroma/plugins/cpu-flusher.wps"
        archive=$out/$name.zip
        rm -f "$archive"
        (cd "$stage" && zip -qrX "$archive" wiiu optional LICENSE THIRD_PARTY_NOTICES.md)
        ;;
    *)
        echo "unknown platform: $platform" >&2
        exit 2
        ;;
esac

rm -rf "$out/stage"
printf '%s\n' "$archive"
