#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
build_script=$root/scripts/build-mochapayload.sh
fingerprint_script=$root/scripts/agent-build-id.py
agent_work=$root/build/agent
module_file=$root/build/mochapayload/00_mocha.rpx
package_build=$root/build/agent-update/installer-build
package_dir=$root/build/agent-update

bash "$build_script"

build_id=$(python3 -I "$fingerprint_script")
recorded_id=$(cat "$agent_work/build-id.txt")
if [[ "$build_id" != "$recorded_id" ]]; then
    echo "agent source fingerprint differs from the completed build" >&2
    exit 1
fi
if [[ ! -s "$module_file" ]]; then
    echo "Mocha RPX was not produced: $module_file" >&2
    exit 1
fi

powerpc-eabi-cmake -S "$root/console/toolkit-maintenance" -B "$package_build" -G Ninja \
    -DLIBMOCHA_DIR="$root/build/deps/libmocha" \
    -DMODULE_FILE="$module_file" \
    -DTOOLKIT_INSTALL_BUILD_ID="$build_id"
cmake --build "$package_build" --target toolkit-install_wuhb

installer=$package_build/toolkit-install.wuhb
if [[ ! -s "$installer" ]]; then
    echo "installer bundle was not produced: $installer" >&2
    exit 1
fi

mkdir -p "$package_dir"
cp "$installer" "$package_dir/toolkit-install.wuhb"
python3 -I - "$fingerprint_script" "$agent_work/build-id.txt" "$module_file" \
    "$package_dir/toolkit-install.wuhb" "$package_dir/manifest.json" <<'PY'
import hashlib
import json
import subprocess
import sys
from pathlib import Path

fingerprint_script, build_id_file, module_file, installer_file, manifest_file = map(Path, sys.argv[1:])
build_id = build_id_file.read_text(encoding="ascii").strip()
current_id = subprocess.check_output(
    [sys.executable, "-I", str(fingerprint_script)], text=True
).strip()
if build_id != current_id:
    raise SystemExit("agent source changed while packaging")

def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()

manifest = {
    "schema": 1,
    "build_id": build_id,
    "installer_sha256": sha256(installer_file),
    "module_sha256": sha256(module_file),
}
manifest_file.write_text(json.dumps(manifest, indent=2) + "\n", encoding="ascii")
PY

printf 'Agent update package: %s\n' "$package_dir"
cat "$package_dir/manifest.json"
