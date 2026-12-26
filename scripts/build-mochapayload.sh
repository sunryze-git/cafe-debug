#!/usr/bin/env bash
set -euo pipefail

export DEVKITARM=$DEVKITPRO/devkitARM
export PATH=$DEVKITARM/bin:$PATH

root=$(cd "$(dirname "$0")/.." && pwd)
deps=$root/build/deps
prefix=$deps/prefix/wut/usr
agent=$root/console/agent
agent_work=$root/build/agent
work=$root/build/mochapayload
agent_build_id=$(python3 -I "$root/scripts/agent-build-id.py")

LIBMOCHA_URL=https://github.com/wiiu-env/libmocha.git
LIBMOCHA_REV=50fefdf8307a875c63bdbdcf6c973779d4ddac92
LIBSTROOPWAFEL_URL=https://github.com/StroopwafelCFW/libstroopwafel.git
LIBSTROOPWAFEL_REV=a516bef932edf91415f94b106df3002891530082
SPLEEN_URL=https://github.com/fcambus/spleen.git
SPLEEN_REV=2db6bed91a82b7dd193a513df21717161f5c0afc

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

bin2h() {
    cmake -DINPUT="$1" -DOUTPUT="$2" -DNAME="$3" -P "$agent/bin2h.cmake"
}

symbol_address() {
    arm-none-eabi-nm "$agent_work/agent.elf" | awk -v name="$1" '$3 == name { print "0x" $1 }'
}

write_agent_layout() {
    local stack_start stack_end
    stack_start=$(symbol_address __stack_start)
    stack_end=$(symbol_address __stack_end)
    cat > "$agent_work/agent_layout.h" <<LAYOUT
#define AGENT_ENTRY $(symbol_address run)
#define AGENT_READY $(symbol_address agent_ready)
#define AGENT_STACK_TOP $stack_end
#define AGENT_STACK_SIZE $((stack_end - stack_start))
LAYOUT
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

# The agent runs in IOS-MCP: big-endian ARM926
build_agent() {
    mkdir -p "$agent_work"
    build_rust
    python3 -I "$agent/fonts.py" "$deps/spleen/spleen-8x16.bdf" "$deps/spleen/spleen-16x32.bdf" "$agent_work/fonts.bin"
    bin2h "$agent_work/fonts.bin" "$agent_work/fonts_blob.h" fonts_blob
    arm-none-eabi-gcc -mbig-endian -mcpu=arm926ej-s -marm -msoft-float -mfloat-abi=soft -Os -std=gnu11 \
        -Wall -Wextra -ffreestanding -fno-builtin -fno-tree-loop-distribute-patterns -nostdlib -nostartfiles \
        -Wl,-EB,--no-warn-rwx-segments -T "$agent/agent.ld" -I"$agent_work" \
        "-DAGENT_BUILD_ID=\"$agent_build_id\"" -o "$agent_work/agent.elf" \
        "$agent/screen.c" "$agent/fault.c" "$agent/server.c" "$agent/config.c" "$agent/net.c" "$agent/shared.c" "$agent/fsa.c" "$agent/bsp.c" "$agent/led.c" "$agent/render.c" "$agent/truetype.c" \
        "$agent_work/rust/armebv5te-mcp/release/libagent_rust.a" -Wl,--gc-sections,-u,rust_demangle,--defsym=demangle=rust_demangle
    arm-none-eabi-objcopy -O binary "$agent_work/agent.elf" "$agent_work/agent.bin"
    bin2h "$agent_work/agent.bin" "$agent_work/agent_blob.h" agent_blob
    write_agent_layout
    arm-none-eabi-size "$agent_work/agent.elf"
}

mkdir -p "$deps"
fetch "$LIBMOCHA_URL" "$LIBMOCHA_REV" libmocha
fetch "$LIBSTROOPWAFEL_URL" "$LIBSTROOPWAFEL_REV" libstroopwafel
fetch "$SPLEEN_URL" "$SPLEEN_REV" spleen
build_library libmocha
build_library libstroopwafel
build_agent

mkdir -p "$work"
rsync -a --delete "$root/console/mochapayload/" "$work/"
cp "$agent_work/agent_blob.h" "$agent_work/agent_layout.h" "$work/source/"

# The official build runs in /project, whose path ends up in assert messages and shifts every address
libdirs="\$(PORTLIBS) \$(WUT_ROOT) $prefix"
if command -v bwrap >/dev/null; then
    bwrap --tmpfs / --dev /dev --proc /proc --ro-bind /nix /nix --ro-bind /etc /etc --ro-bind /run /run \
        --ro-bind /bin /bin --ro-bind /usr /usr --ro-bind-try /lib64 /lib64 --bind /tmp /tmp --bind /home /home --bind "$work" /project \
        make -C /project LIBDIRS="$libdirs"
elif [ -d /project ] && [ -w /project ]; then
    # Containers without bwrap provide /project themselves
    rsync -a --delete "$work/" /project/
    make -C /project LIBDIRS="$libdirs"
    rsync -a --delete /project/ "$work/"
else
    echo "building MochaPayload needs bwrap or a writable /project directory" >&2
    exit 1
fi

if [ "$(python3 -I "$root/scripts/agent-build-id.py")" != "$agent_build_id" ]; then
    echo "agent source changed during build; refusing to write build ID" >&2
    exit 1
fi
printf '%s\n' "$agent_build_id" > "$agent_work/build-id.txt"
