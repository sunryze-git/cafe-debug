#!/usr/bin/env bash
# Usage: package-release.sh VERSION PLATFORM
# PLATFORM linux-x86_64 packs the release binaries from target/release and the console
# packages from build/ into build/release/cafe-debug-VERSION-PLATFORM.tar.gz, and windows-x86_64
# into cafe-debug-VERSION-PLATFORM.zip; sd-card packs
# build/release/cafe-debug-VERSION-sd-card.zip, and places the module and the agent installer beside
# it as cafe-debug-VERSION-9cafe.ipx and cafe-debug-VERSION-agent-installer.wuhb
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
mkdir -p "$out"
staging=$(mktemp -d "$out/stage.XXXXXXXX")
stage=$staging/$name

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
    install -m 644 "$source" "$destination"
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
            tar -C "$staging" -czf "$archive" "$name"
        else
            archive=$staging/$name.zip
            # GitHub's Windows runners have 7-Zip but no zip
            if command -v zip >/dev/null; then
                (cd "$staging" && zip -qrX "$archive" "$name")
            else
                (cd "$staging" && 7z a -tzip -bso0 "$archive" "$name")
            fi
        fi
        ;;
    sd-card)
        module=$build/agent/9cafe.ipx
        smoke=$build/agent/9smoke.ipx
        installer=$build/agent-installer/agent-installer.wuhb
        plugins=("$build/cpu-flusher/cpu-flusher.wps" "$build/remote-control/remote-control.wps")
        documents=("$root/LICENSE" "$root/THIRD_PARTY_NOTICES.md")
        require "$module" "$smoke" "$installer" "${plugins[@]}" "${documents[@]}"
        for file in "${documents[@]}"; do
            place "$file" "$stage/$(basename "$file")"
        done
        # Copying the zip's wiiu/ tree must not activate an IPX alongside the old fork.
        place "$module" "$stage/manual/9cafe.ipx"
        place "$smoke" "$stage/manual/9smoke.ipx"
        place "$root/docs/install.md" "$stage/INSTALL.md"
        place "$installer" "$stage/wiiu/apps/cafe-debug-agent-installer.wuhb"
        for file in "${plugins[@]}"; do
            place "$file" "$stage/optional/wiiu/environments/aroma/plugins/$(basename "$file")"
        done
        # The installer finds the module by this name in the latest release
        place "$module" "$out/cafe-debug-$version-9cafe.ipx"
        place "$installer" "$out/cafe-debug-$version-agent-installer.wuhb"
        archive=$staging/$name.zip
        (cd "$stage" && zip -qrX "$archive" wiiu optional manual INSTALL.md LICENSE THIRD_PARTY_NOTICES.md)
        ;;
    *)
        echo "unknown platform: $platform" >&2
        exit 2
        ;;
esac

if [[ $archive == "$staging/"* ]]; then
    place "$archive" "$out/$(basename "$archive")"
fi
python3 -I -c 'import shutil, sys; shutil.rmtree(sys.argv[1])' "$staging"
printf '%s\n' "$out/$(basename "$archive")"
