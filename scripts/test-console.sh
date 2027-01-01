#!/usr/bin/env bash
# Run on the host after build-console.sh, using the same devkitPro headers.
set -euo pipefail
cd "$(dirname "$0")/.."
agent=console/agent
out=build/host-tests
flags=(-std=gnu11 -O2 -Wall -Wextra -Wno-int-to-pointer-cast
    -ffunction-sections -fdata-sections -Wl,--gc-sections)
mkdir -p "$out"
test_program() {
    local name=$1
    shift
    gcc "${flags[@]}" "$@" -o "$out/$name-test"
    "$out/$name-test"
}

for name in server net bsp led screen fault config; do
    test_program "$name" -Ibuild/agent "$agent/$name-test.c"
done
test_program boot -Ibuild/agent "$agent/boot-test.c" "$agent/title.c" "$agent/render.c" "$agent/truetype.c" \
    "$agent/demangle.c"
test_program title "$agent/title-test.c"
test_program render "$agent/render-test.c" "$agent/render.c" "$agent/truetype.c" "$agent/demangle.c"
test_program demangle "$agent/demangle-test.c" "$agent/demangle.c"
test_program truetype "$agent/truetype-test.c" "$agent/truetype.c"
test_program file-transaction console/installer-common/file-transaction-test.c
gcc "${flags[@]}" console/installer-common/agent-install-test.c -o "$out/agent-install-test"
python3 -I - <<'PY'
from pathlib import Path
from subprocess import run
from tempfile import TemporaryDirectory
with TemporaryDirectory() as sd:
    run([Path("build/host-tests/agent-install-test").resolve(), Path("build/agent/9cafe.ipx").resolve()],
        cwd=sd, check=True)
PY
plugin=console/remote-control
headers=(-Ibuild/deps/prefix/wups/include -Ibuild/deps/prefix/wums/include -idirafter "$DEVKITPRO/wut/include")
test_program input "${headers[@]}" "$plugin/input-test.c"
test_program remote-server -std=gnu99 "${headers[@]}" "$plugin/server-test.c" "$plugin/src/input.c" -pthread
test_program capture -std=gnu99 "${headers[@]}" "$plugin/capture-test.c"
test_program vwii -std=gnu99 "${headers[@]}" console/vwii-launch/launch-test.c
