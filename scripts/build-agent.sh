#!/usr/bin/env bash
set -euo pipefail

export DEVKITARM=$DEVKITPRO/devkitARM
export PATH=$DEVKITARM/bin:$PATH

root=$(cd "$(dirname "$0")/.." && pwd)
deps=$root/build/deps
agent=$root/console/agent
agent_work=$root/build/agent
agent_build_id=$(python3 -I "$root/scripts/agent-build-id.py")

SPLEEN_URL=https://github.com/fcambus/spleen.git
SPLEEN_REV=2db6bed91a82b7dd193a513df21717161f5c0afc

fetch() {
    local url=$1 rev=$2 dir=$deps/$3
    if [ ! -d "$dir/.git" ]; then
        git clone -q "$url" "$dir"
    fi
    git -C "$dir" checkout -q "$rev"
}

bin2h() {
    cmake -DINPUT="$1" -DOUTPUT="$2" -DNAME="$3" -P "$agent/bin2h.cmake"
}

# Rust parts of the agent: core only, built for the big-endian ARM926 of IOS-MCP. The toolchain
# needs rust-src, which the flake's rustc lacks.
build_rust() {
    local toolchain=${RUST_TOOLCHAIN:-$HOME/.rustup/toolchains/stable-x86_64-unknown-linux-gnu}
    PATH=$toolchain/bin:$PATH RUSTC_BOOTSTRAP=1 cargo build --release \
        --manifest-path "$agent/rust/Cargo.toml" --target-dir "$agent_work/rust" \
        -Zjson-target-spec -Zbuild-std=core,compiler_builtins -Zbuild-std-features=compiler-builtins-mem \
        --target "$agent/rust/armebv5te-mcp.json"
}

link_ipx() {
    local name=$1
    shift
    arm-none-eabi-gcc -mbig-endian -mcpu=arm926ej-s -marm -mfloat-abi=soft -Os -std=gnu11 \
        -Wall -Wextra -Werror -ffreestanding -fno-delete-null-pointer-checks -fno-builtin -fno-tree-loop-distribute-patterns \
        -ffunction-sections -fdata-sections -fPIE -fvisibility=hidden -nostdlib -nostartfiles \
        -Wl,-EB,-pie,--no-dynamic-linker,-z,noexecstack,--no-warn-rwx-segments,--gc-sections,-Bsymbolic,--no-undefined \
        -Wl,--export-dynamic-symbol=kern_entry,--export-dynamic-symbol=mcp_entry,--exclude-libs,ALL \
        -T agent.ld -I"$agent_work" "-DAGENT_BUILD_ID=\"$agent_build_id\"" \
        -o "$agent_work/$name.elf" entry.S plugin.c "$@"
    arm-none-eabi-strip -s -o "$agent_work/$name.ipx" "$agent_work/$name.elf"
    python3 -I "$root/scripts/check-ipx.py" "$agent_work/$name.ipx"
    sha256sum "$agent_work/$name.ipx"
}

mkdir -p "$agent_work"
cd "$agent"
link_ipx 9smoke -DCAFE_SMOKE
if [[ ${1:-} == --smoke-only ]]; then exit 0; fi

mkdir -p "$deps"
fetch "$SPLEEN_URL" "$SPLEEN_REV" spleen
python3 -I font.py "$deps/spleen/spleen-8x16.bdf" "$agent_work/font.bin"
bin2h "$agent_work/font.bin" "$agent_work/font_blob.h" font_blob
build_rust
link_ipx 9cafe kernel.c screen.c fault.c server.c config.c net.c shared.c fsa.c bsp.c led.c title.c render.c truetype.c \
    "$agent_work/rust/armebv5te-mcp/release/libagent_rust.a" -Wl,-u,rust_demangle,--defsym=demangle=rust_demangle

if [ "$(python3 -I "$root/scripts/agent-build-id.py")" != "$agent_build_id" ]; then
    echo "agent source changed during build; refusing to write build ID" >&2
    exit 1
fi
printf '%s\n' "$agent_build_id" > "$agent_work/build-id.txt"
