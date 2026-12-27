#!/usr/bin/env bash
# Usage: package-release.sh VERSION PLATFORM
# PLATFORM linux-x86_64 packs the release binaries from target/release and the console
# packages from build/ into build/release/cafe-debug-VERSION-PLATFORM.tar.gz, and windows-x86_64
# into cafe-debug-VERSION-PLATFORM.zip; sd-card packs
# build/release/cafe-debug-VERSION-sd-card.zip, and places the module and the agent installer beside
# it as cafe-debug-VERSION-00_mocha.rpx and cafe-debug-VERSION-agent-installer.wuhb
set -euo pipefail

if [[ $# -ne 2 ]]; then
    echo "usage: $0 VERSION linux-x86_64|windows-x86_64|sd-card" >&2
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
    linux-x86_64 | windows-x86_64)
        suffix=
        [[ $platform == windows-x86_64 ]] && suffix=.exe
        binaries=("$target/cafe-debug$suffix" "$target/cafe-debug-toolkit$suffix" "$target/cafe-debug-mcp$suffix")
        documents=("$root/README.md" "$root/LICENSE" "$root/THIRD_PARTY_NOTICES.md")
        packages=("$build/agent-update/toolkit-install.wuhb" "$build/agent-update/manifest.json"
            "$build/vwii-launch/vwii-launch.wuhb")
        require "${binaries[@]}" "${documents[@]}" "${packages[@]}"
        rm -rf "$stage"
        mkdir -p "$stage"
        for file in "${binaries[@]}" "${documents[@]}"; do
            place "$file" "$stage/$(basename "$file")"
        done
        place "${packages[0]}" "$stage/agent-update/toolkit-install.wuhb"
        place "${packages[1]}" "$stage/agent-update/manifest.json"
        place "${packages[2]}" "$stage/wii-mode/vwii-launch.wuhb"
        if [[ $platform == linux-x86_64 ]]; then
            chmod 755 "$stage/cafe-debug" "$stage/cafe-debug-toolkit" "$stage/cafe-debug-mcp"
            archive=$out/$name.tar.gz
            rm -f "$archive"
            tar -C "$out/stage" -czf "$archive" "$name"
        else
            archive=$out/$name.zip
            rm -f "$archive"
            # GitHub's Windows runners have 7-Zip but no zip
            if command -v zip >/dev/null; then
                (cd "$out/stage" && zip -qrX "$archive" "$name")
            else
                (cd "$out/stage" && 7z a -tzip -bso0 "$archive" "$name")
            fi
        fi
        ;;
    sd-card)
        module=$build/mochapayload/00_mocha.rpx
        installer=$build/agent-installer/agent-installer.wuhb
        plugins=("$build/cpu-flusher/cpu-flusher.wps" "$build/remote-control/remote-control.wps")
        documents=("$root/LICENSE" "$root/THIRD_PARTY_NOTICES.md")
        require "$module" "$installer" "${plugins[@]}" "${documents[@]}"
        rm -rf "$stage"
        for file in "${documents[@]}"; do
            place "$file" "$stage/$(basename "$file")"
        done
        place "$module" "$stage/wiiu/environments/aroma/modules/setup/00_mocha.rpx"
        place "$installer" "$stage/wiiu/apps/cafe-debug-agent-installer.wuhb"
        for file in "${plugins[@]}"; do
            place "$file" "$stage/optional/wiiu/environments/aroma/plugins/$(basename "$file")"
        done
        # The installer finds the module by this name in the latest release
        place "$module" "$out/cafe-debug-$version-00_mocha.rpx"
        place "$installer" "$out/cafe-debug-$version-agent-installer.wuhb"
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
