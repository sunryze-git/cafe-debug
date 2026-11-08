#!/usr/bin/env bash
# Renders the crash screen for saved syslog text: <name>-1080.png and <name>-480.png next to each input
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
agent=$root/agent
fonts=$root/build/agent/fonts.bin
work=$root/build/preview

[ -f "$fonts" ] || { echo "$fonts is missing: run scripts/build-mochapayload.sh first" >&2; exit 1; }
mkdir -p "$work"
gcc -O2 -std=gnu11 -o "$work/preview" "$agent/preview.c" "$agent/render.c"

for text in "$@"; do
    name=${text%.*}
    for size in "1920 1080" "854 480"; do
        set -- $size
        "$work/preview" "$fonts" "$text" "$1" "$2" "$work/out.ppm"
        python3 -I "$agent/png.py" "$work/out.ppm" "$name-$2.png"
    done
done
