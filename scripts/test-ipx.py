#!/usr/bin/env python3
"""Run Cafe Debug's own ARM code in Unicorn with synthetic memory and IOSU stubs."""
from pathlib import Path
import re
import sys
from struct import pack, unpack, unpack_from

from unicorn import Uc, UC_ARCH_ARM, UC_HOOK_CODE, UC_HOOK_MEM_READ, UC_MODE_ARM, UC_MODE_BIG_ENDIAN
from unicorn.arm_const import (UC_ARM_REG_LR, UC_ARM_REG_PC, UC_ARM_REG_R0, UC_ARM_REG_R1,
                               UC_ARM_REG_R2, UC_ARM_REG_R3, UC_ARM_REG_SP, UC_CPU_ARM_926)

OUT = Path(__file__).resolve().parents[1] / "build/agent"
SLOT, ORIGINAL = 0x08141BF4, 0x0812CD2C
STUBS, LOG, SLEEP = 0x050567EC, 0x0503DCF8, 0x050564E4
ARGS = (UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3)
TV, PAD, RESET, TIMER = 0x17500000, 0x178C0000, 0x0D800194, 0x0D800010
BOOT_LINE, BOOT_RECORD, CLEAN = 0x43444606, 0x050A2764, 0x08120160
TITLE_LINE, CRASHED, RING = 0x43444607, 0x050A275C, 0x05095ECC
SECOND = 1_900_000
# MCP's count of callers that hold power transitions off
HOLDS = 0x050702C0


def minute_text(cpu, address, pitch, y):
    # Use minute's own font as optional test input. No font data is bundled with the IPX or tests.
    source = Path(sys.argv[1]).read_text()
    source = re.sub(r"/\*.*?\*/", "", source, flags=re.S)
    font = bytes.fromhex("".join(re.findall(r"\\x([0-9a-fA-F]{2})", source)))
    for row in range(8):
        pixels = bytearray()
        for ch in b"Jumping to IOS... GO GO GO":
            bits = font[8 * (ch - 32) + row]
            for shift in range(7, -1, -1):
                pixels.extend(b"\xff" * 4 if bits & (1 << shift) else bytes(4))
        cpu.mem_write(address + 4 * ((y + row) * pitch + 10), bytes(pixels))


def check_title_lines(cpu, command, put, read, cleaned):
    """The kernel's own limits on drawing into slot A, whatever the worker asks for."""
    ring = 0x050A3000

    def clock(ticks):
        put(TIMER, ticks & 0xFFFFFFFF)

    def watch(start, end):
        # The worker looks at least this often while nothing holds it up.
        for ticks in range(start, end, SECOND // 6):
            clock(ticks)
            command(TITLE_LINE, 0, 2, 0)
        clock(end)

    def opened(start=0xFFFF0000):
        put(RESET, 0x210)
        put(CRASHED, 0)
        put(HOLDS, 1)
        watch(start - SECOND, start)
        command(TITLE_LINE, 0, 0, 0)
        assert command(TITLE_LINE, 0, 1, 0) == 1
        cleaned.clear()

    def line(address=TV, y=0, seen=100, ring=ring):
        return command(TITLE_LINE, address, y, ring + 16 + seen)

    put(RING, ring)
    put(ring, 100)
    put(ring + 8, 0x40000)
    put(ring + 12, ring + 16)
    put(RESET, 0x210)
    cleaned.clear()
    put(HOLDS, 1)
    # The first look says nothing about what came before it.
    assert not line() and command(TITLE_LINE, 0, 2, 0) == 3 and command(TITLE_LINE, 0, 1, 0) == 3 and not line()
    opened()
    cpu.mem_write(TV + 719 * 5120, b"\xa5" * 5120)
    cpu.mem_write(PAD + 479 * 3584, b"\xa5" * 3584)
    assert line(TV, 719) == 1 and line(PAD, 479) == 1
    assert cleaned == [[TV + 719 * 5120, 5120], [PAD + 479 * 3584, 854 * 4]]
    # A title may fade in over this picture, so its black has to be opaque.
    assert cpu.mem_read(TV + 719 * 5120, 5120) == b"\0\0\0\xff" * 1280
    assert cpu.mem_read(PAD + 479 * 3584, 854 * 4) == b"\0\0\0\xff" * 854
    assert read(PAD + 479 * 3584 + 854 * 4) == 0xA5A5A5A5
    cleaned.clear()
    for address, y in ((TV, 720), (PAD, 480), (TV + 4, 0), (0x17A80000, 0), (TV, 0xFFFFFFFF)):
        assert not line(address, y)
    # Text the worker has not read may say that a title owns the memory.
    assert line(seen=99) == 2 and not cleaned and line() == 1
    put(RING, 0)
    assert not line()
    # Another ring that ends at the same offset has not been read either.
    other = ring + 0x100
    put(other, 100)
    put(other + 8, 0x40000)
    put(other + 12, other + 16)
    put(RING, other)
    assert line() == 2 and line(ring=other) == 1
    put(RING, ring)
    # Cafe OS takes a second hold when it loads the title. Its first one may also end, and neither reopens the slot.
    for holds, answer in ((2, 3), (0, 0), (3, 3), (0xFFFFFFFF, 0)):
        opened()
        assert line() == 1
        put(HOLDS, holds)
        assert not line()
        put(HOLDS, 1)
        assert not line() and command(TITLE_LINE, 0, 2, 0) == answer
        put(HOLDS, holds)
        assert command(TITLE_LINE, 0, 1, 0) == answer
        put(HOLDS, 1)
        assert not line()
        opened()
        put(HOLDS, holds)
        assert command(TITLE_LINE, 0, 2, 0) == answer
        put(HOLDS, 1)
        assert not line()
    # The time limit holds across the timer's wrap, and asking for the state does not move it.
    opened()
    watch(0xFFFF0000, 0xFFFF0000 + 30 * SECOND - 1)
    assert command(TITLE_LINE, 0, 2, 0) == 1 and line() == 1
    clock(0xFFFF0000 + 30 * SECOND)
    assert not line()
    assert command(TITLE_LINE, 0, 2, 0) == 0 and not line()
    # A stall that could have hidden the second hold ends the change, in a frame and between two.
    for ask, stalled in ((line, 0), (lambda: command(TITLE_LINE, 0, 2, 0), 3)):
        opened()
        clock(0xFFFF0000 + SECOND // 5 - 1)
        assert ask() == 1
        clock(0xFFFF0000 + 2 * (SECOND // 5) - 1)
        assert ask() == stalled and not line()
    # After a stall or a second hold, no handoff counts for half a second, and the worker is told to forget it.
    for stall in (True, False):
        opened()
        start = 0xFFFF0000 + (SECOND if stall else 0)
        clock(start)
        put(HOLDS, 1 if stall else 2)
        assert command(TITLE_LINE, 0, 2, 0) == 3
        put(HOLDS, 1)
        assert command(TITLE_LINE, 0, 1, 0) == 3 and not line()
        watch(start, start + SECOND // 2 - 1)
        assert command(TITLE_LINE, 0, 1, 0) == 3 and not line()
        clock(start + SECOND // 2)
        assert command(TITLE_LINE, 0, 2, 0) == 0 and not line()
        assert command(TITLE_LINE, 0, 1, 0) == 1 and line() == 1
    for address, value in ((CRASHED, 1), (RESET, 0)):
        opened()
        put(address, value)
        assert not line()
        put(CRASHED, 0)
        put(RESET, 0x210)
        assert not line()
    opened()
    assert command(TITLE_LINE, 0, 0, 0) == 0 and not line()
    opened()
    command(0x43444605, RESET, 0, 0)  # The crash screen's audio reset closes it too.
    assert not line()
    put(RESET, 0)
    put(HOLDS, 0)
    clock(0)


def run(name, base, known=True, create_ok=True, start_ok=True, log_ready=True, handoff=None):
    data = (OUT / f"{name}.ipx").read_bytes()
    cpu = Uc(UC_ARCH_ARM, UC_MODE_ARM | UC_MODE_BIG_ENDIAN)
    cpu.ctl_set_cpu_model(UC_CPU_ARM_926)
    for address, size in ((0, 0x1000), (base, 0x40000), (0x05000000, 0x100000), (0x08100000, 0x100000),
                          (0x0D800000, 0x1000), (0x30000000, 0x10000)):
        cpu.mem_map(address, size)
    cpu.mem_write(base, b"\xa5" * 0x40000)
    cpu.mem_write(base, data)

    def put(address, value):
        cpu.mem_write(address, pack(">I", value))

    def read(address):
        return int.from_bytes(cpu.mem_read(address, 4), "big")

    put(base + 0x210, 0x12345000)
    put(SLOT, ORIGINAL if known else 0x1234)
    put(ORIGINAL, 0xE3A00000)
    put(ORIGINAL + 4, 0xE12FFF1E)
    if handoff:
        put(TIMER, 0xFFFF0000)
    if handoff == "timer-reset":
        put(TIMER, 5_000_000)
    if handoff == "late-reset":
        put(RESET, 0x210)
    events = []
    cleaned = []
    workers = []

    def hook(uc, pc, size, _):
        args = [uc.reg_read(r) for r in ARGS]
        result = 0
        if pc == STUBS:
            worker, arg, top, length = args
            assert base < worker < base + len(data) and arg == 0
            assert base < top - length < top <= base + 0x40000 and top % 8 == 0
            assert not any(uc.mem_read(top - length, length))
            events.append("create")
            if create_ok:
                workers.append(worker)
            else:
                result = 0xFFFFFFFF
        elif pc == STUBS + 7 * 8:
            assert args[0] == 0
            events.append("start")
            result = 0 if start_ok else 0xFFFFFFFF
        elif pc == STUBS + 2 * 8:
            assert args[:2] == [0, 0]
            events.append("cancel")
        elif pc == STUBS + 0x28 * 8:
            events.append("alloc-failed")
        elif pc == CLEAN:
            cleaned.append(args[:2])
            if handoff == "launch" and len(cleaned) == 60:
                put(BOOT_RECORD, 0x5726)
        elif pc == SLEEP:
            events.append("sleep")
            if name == "9cafe" and events.count("sleep") == 32:
                uc.emu_stop()
            if name == "9smoke" and log_ready and events.count("sleep") == 3:
                put(0x05095ECC, 0x050A0000)
                put(0x050A0008, 0x40000)
                put(0x050A000C, 0x050A0010)
        elif pc == LOG:
            assert bytes(uc.mem_read(args[0], 64)).split(b"\0", 1)[0] == b"cafe-debug: smoke MCP thread started\n"
            events.append("log")
        elif pc == ORIGINAL:
            assert args == [2, 3, 4, 5]
            events.append("stock")
            result = 17
        uc.reg_write(UC_ARM_REG_R0, result)
        uc.reg_write(UC_ARM_REG_PC, uc.reg_read(UC_ARM_REG_LR))

    for address in (STUBS, STUBS + 56, STUBS + 16, STUBS + 0x28 * 8, SLEEP, LOG, ORIGINAL,
                    0x0812E778, 0x0812E78C, CLEAN):
        cpu.hook_add(UC_HOOK_CODE, hook, begin=address, end=address)

    def call(address, *args, limit=500000):
        for reg, value in zip(ARGS, args):
            cpu.reg_write(reg, value)
        cpu.reg_write(UC_ARM_REG_SP, 0x3000F000)
        cpu.reg_write(UC_ARM_REG_LR, 0x30000000)
        cpu.emu_start(address, 0x30000000, count=limit)
        assert cpu.reg_read(UC_ARM_REG_PC) == 0x30000000
        assert cpu.reg_read(UC_ARM_REG_SP) == 0x3000F000
        return cpu.reg_read(UC_ARM_REG_R0)

    call(base + 0x200)
    assert read(base + 0x210) == 0x12345000 and read(base + 0x214) == 1
    assert read(base + 0x218) == base and not events
    dynamic = unpack_from(">I", data, 52 + 32 + 4)[0]
    tags = {}
    while read(base + dynamic):
        tags[read(base + dynamic)] = read(base + dynamic + 4)
        dynamic += 8
    for offset in range(0, tags.get(18, 0), 8):
        target = read(base + tags[17] + offset)
        assert read(base + target) == base + unpack_from(">I", data, target)[0]
    # Only MCP can count on the buffers being mapped and BSP having initialized reset.
    if handoff == "late-reset":
        put(RESET, 0)
    if handoff == "timer-reset":
        # IOSU zeroes the timer between kern_entry and MCP startup.
        put(TIMER, 100_000)
    if handoff == "running":
        put(RESET, 0x210)  # Even reading a pixel would fault here.
    elif handoff == "launch-started":
        put(BOOT_RECORD, 0x5726)
    elif name == "9cafe" and known and create_ok:
        cpu.mem_map(TV, 0x384000)
        cpu.mem_map(PAD, 0x1A4000)
        if handoff and handoff != "title":
            minute_text(cpu, TV, 1280, 40)
            minute_text(cpu, PAD, 896, 460)
            if handoff == "partial":
                put(TV + 4 * (40 * 1280 + 12), 0)
    if handoff == "during-scan":
        def launch(*_):
            put(BOOT_RECORD, 0x5726)
        at = TV + 4 * (40 * 1280 + 12)
        cpu.hook_add(UC_HOOK_MEM_READ, launch, begin=at, end=at)
    call(base + 0x204)
    if not known:
        assert read(SLOT) == 0x1234 and not events
        return
    if not create_ok:
        assert events == ["create"] and not workers
        return
    assert events == (["create", "start"] if start_ok else ["create", "start", "cancel"])
    if name == "9smoke":
        assert read(SLOT) == ORIGINAL
        if start_ok:
            call(workers[0])
            assert events[2:] == (["sleep"] * 3 + ["log"] if log_ready else ["sleep"] * 300)
        return
    dispatch = read(SLOT)
    put(0x08173BA0, 0x08160000)
    put(0x08160054, 1)
    put(STUBS + 0x81 * 8, 0xE51FF004)  # ldr pc, [pc, #-4], redirect SVC stub to the actual dispatch.
    put(STUBS + 0x81 * 8 + 4, dispatch)
    if start_ok:
        # No shared heap and no syslog. Both other workers must have started before
        # the screen worker retries FSA and then sleeps waiting for the ring.
        cpu.reg_write(UC_ARM_REG_LR, 0x30000000)
        cpu.emu_start(workers[0], 0x30000000, count=500000)
        assert events[:6] == ["create", "start"] * 3
        assert events.count("alloc-failed") == 30 and events.count("sleep") == 32
        assert "log" not in events
    assert not cleaned and not read(0x0D800620)
    if handoff == "during-scan":
        assert read(BOOT_RECORD) == 0x5726
        put(BOOT_RECORD, 0)
    if handoff and handoff not in ("running", "launch-started", "during-scan", "title"):
        assert len(workers) == 4
        assert call(dispatch, BOOT_LINE, 0, 0, 0) == (2 if handoff == "partial" else 3)
        for address, row in ((TV, 720), (PAD, 480), (PAD + 4, 1), (TV, 0xFFFFFFFF)):
            assert call(dispatch, BOOT_LINE, address, row, 0) == 0
        assert not cleaned
        if handoff == "timer-reset":
            assert call(dispatch, BOOT_LINE, TV, 719, 0) == 1
            put(TIMER, 100_000 + 19_000_000)
        elif handoff == "launch":
            cpu.mem_write(TV + 659 * 5120, b"\xa5" * (61 * 5120))
            put(0x05095ECC, 0x050A0000)
            put(0x050A0008, 0x40000)
            put(0x050A000C, 0x050A0010)
            put(0x050A0000, 24)
            cpu.mem_write(0x050A0010, b"00;00;00;002: MCP: ready")
            call(workers[3], 0, limit=10_000_000)
            assert cleaned == [[TV + y * 5120, 5120] for y in range(719, 659, -1)]
            assert read(TV + 719 * 5120) == 0x00000000 and read(TV + 659 * 5120) == 0xA5A5A5A5
            # The displays read these buffers in the opposite byte order until Cafe OS sets them up.
            drawn = bytes(cpu.mem_read(TV + 660 * 5120, 60 * 5120))
            assert set(unpack(f"<{len(drawn) // 4}I", drawn)) == {0, 0x7C96A8FF, 0x72D8D2FF, 0xC9D1D4FF}
            put(BOOT_RECORD, 0)
        elif handoff == "partial":
            assert not call(dispatch, BOOT_LINE, TV, 0, 0)
            assert call(dispatch, BOOT_LINE, PAD, 479, 0) == 1
            assert cleaned == [[PAD + 479 * 896 * 4, 854 * 4]]
            put(TIMER, (0xFFFF0000 + 19000000) & 0xFFFFFFFF)
        else:
            put(RESET, 0x200)
        assert not call(dispatch, BOOT_LINE, 0, 0, 0)
        put(RESET, 0)
        put(TIMER, 0)
        assert not call(dispatch, BOOT_LINE, PAD, 0, 0)
        assert not read(0x0D800620)
    else:
        assert len(workers) == (3 if start_ok else 1)
        assert not call(dispatch, BOOT_LINE, 0, 0, 0)
    if handoff == "title":
        check_title_lines(cpu, lambda *args: call(dispatch, *args), put, read, cleaned)
    assert base < dispatch < base + len(data)
    assert call(dispatch, 2, 3, 4, 5) == 17 and events[-1] == "stock"
    put(0, 0x12345678)
    assert call(dispatch, 0x43444601, 0, 0, 0) == 0x12345678
    assert call(dispatch, 0x43444601, 0x2000000, 0, 0) == 0
    put(0x0D800194, 0x210)
    put(0x0D800624, 0x42)
    assert call(dispatch, 0x43444603, 0x6100, 0, 0) == 0
    assert read(0x0D800620) == 0
    put(0x0D800194, 0)
    assert call(dispatch, 0x43444603, 0x6100, 0, 0) == 0x42
    assert read(0x0D800620) == 0xC0006100
    put(0x08160054, 2)
    call(dispatch, 0x43444604, 0x6100, 1, 0)
    assert read(0x0D800624) == 0x42


for plugin in ("9smoke", "9cafe"):
    run(plugin, 0x27F62000)
    run(plugin, 0x27E09000, create_ok=False)
    run(plugin, 0x27E09000, start_ok=False)
run("9smoke", 0x27F62000, log_ready=False)
run("9cafe", 0x27F62000, known=False)
run("9cafe", 0x27F62000, handoff="running")
run("9cafe", 0x27F62000, handoff="launch-started")
run("9cafe", 0x27F62000, handoff="title")
if len(sys.argv) > 1:
    for mode in ("launch", "partial", "reset", "late-reset", "during-scan", "timer-reset"):
        run("9cafe", 0x27F62000, handoff=mode)
    print("Boot log handoff, scanline bounds, mid-frame release and deadline passed")
print("IPX startup, relocations, smoke log, stock forwarding and display guards passed")
