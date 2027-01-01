#!/usr/bin/env bash
# Renders the crash screen for saved syslog text into build/preview/: <name>-1080.png, <name>-720.png and
# <name>-480.png for each input, after running the demangler test. --log previews the boot log.
# --fault and --panic render a sample IOSU fault or panic into iosu-fault-*.png or iosu-panic-*.png.
# WIIU_FONT names a copy of the console's CafeStd.ttf to draw with; without it, the built-in font is used.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
agent=$root/console/agent
font=$root/build/agent/font.bin
work=$root/build/preview

[ -f "$font" ] || { echo "$font is missing: run scripts/build-agent.sh first" >&2; exit 1; }
mkdir -p "$work"
gcc -Wall -Wextra -O2 -std=gnu11 -o "$work/demangle-test" "$agent/demangle-test.c" "$agent/demangle.c"
"$work/demangle-test"
gcc -Wall -Wextra -O2 -std=gnu11 -o "$work/preview" "$agent/preview.c" "$agent/render.c" "$agent/truetype.c" "$agent/demangle.c"

mode=()
if [ "${1:-}" = --log ]; then
    mode=(--log)
    shift
elif [ "${1:-}" = --fault ] || [ "${1:-}" = --panic ]; then
    mode=("$1")
    set -- "iosu-${1#--}"
    : > "$work/empty.txt"
fi

for text in "$@"; do
    name=$work/$(basename "${text%.*}")
    if [[ ${mode[0]:-} == --fault || ${mode[0]:-} == --panic ]]; then text=$work/empty.txt; fi
    for size in "1920 1080" "1280 720" "854 480"; do
        set -- $size
        "$work/preview" "${mode[@]}" "$font" "$text" "$1" "$2" "$work/out.ppm"
        python3 -I "$agent/png.py" "$work/out.ppm" "$name-$2.png"
    done
done
