#!/usr/bin/env python3
"""Upload the memory sample and compare IOSU reads with its known byte pattern."""
import argparse
import os
from pathlib import Path
import re
import socket
import subprocess
import tempfile
import time


ROOT = Path(__file__).resolve().parent.parent
READY = re.compile(rb"memory-target: ready effective=([0-9a-f]{8}) physical=([0-9a-f]{8}) size=([0-9a-f]{8})")
CRASH_COUNT = re.compile(r"^crashes since the agent started: (\d+)$", re.MULTILINE)


def crash_count(command, display=False):
    result = subprocess.run(command + ["info"], check=True, capture_output=True, text=True, timeout=15)
    if display:
        print(result.stdout, end="", flush=True)
    match = CRASH_COUNT.search(result.stdout)
    if not match:
        raise RuntimeError("agent info did not contain a crash count")
    return int(match[1])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--console", default=os.environ.get("WIIU_CONSOLE"))
    parser.add_argument("--cli", type=Path, default=ROOT / "target/debug/cafe-debug")
    parser.add_argument("--sample", type=Path, default=ROOT / "build/memory-target/memory-target.wuhb")
    args = parser.parse_args()
    if not args.console:
        parser.error("give --console ADDR or set WIIU_CONSOLE")
    console_ip = socket.gethostbyname(args.console)
    for path in (args.cli, args.sample):
        if not path.is_file():
            parser.error(f"build first: {path} is missing")
    command = [str(args.cli), "--console", args.console]
    baseline = crash_count(command, display=True)

    # Bind before uploading so the first ready announcement is not lost.
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as log:
        log.bind(("0.0.0.0", 4405))
        log.settimeout(1)
        environment = dict(os.environ, WIILOAD=f"tcp:{console_ip}")
        subprocess.run(["wiiload", str(args.sample)], env=environment, check=True, timeout=60)
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            try:
                data, source = log.recvfrom(65535)
            except socket.timeout:
                continue
            match = READY.search(data) if source[0] == console_ip else None
            if match:
                effective, physical, size = (int(value, 16) for value in match.groups())
                ready_time = time.monotonic()
                break
        else:
            raise RuntimeError("no memory-target ready announcement within 30 seconds")

    if size != 0x10040 or not 0x50000000 <= physical <= 0x90000000 - size:
        raise RuntimeError("sample reported an unexpected buffer range")
    print(f"sample: Cafe {effective:#010x}, IOSU {physical:#010x}, {size} bytes", flush=True)
    with tempfile.TemporaryDirectory(prefix="wiiu-memory-test-") as directory:
        output = Path(directory) / "read.bin"
        for offset, length in ((0, 64), (3, 0x10021), (size - 17, 17)):
            subprocess.run(command + ["read", hex(physical + offset), hex(length), "--out", str(output)],
                           check=True, timeout=30)
            expected = bytes(((i * 37 + 11) & 255) for i in range(offset, offset + length))
            if output.read_bytes() != expected:
                raise RuntimeError(f"memory mismatch at buffer offset {offset:#x}, length {length:#x}")
            print(f"PASS offset={offset:#x} length={length:#x}", flush=True)

    refused = subprocess.run(command + ["read", "0x02000000", "4"], capture_output=True, text=True, timeout=15)
    if refused.returncode != 1 or "not inside one readable range" not in refused.stderr:
        raise RuntimeError(f"expected an unmapped-range refusal, got {refused}")
    print("PASS refused range; monitoring through the sample's 120-second exit", flush=True)
    deadline = ready_time + 135
    while True:
        current = crash_count(command)
        if current != baseline:
            subprocess.run(command + ["crash", "--raw"], check=False, timeout=15)
            raise RuntimeError(f"agent crash count changed from {baseline} to {current}")
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            break
        time.sleep(min(5, remaining))
    print("PASS no new agent-reported crash through the sample exit and 15-second grace period")


if __name__ == "__main__":
    main()
