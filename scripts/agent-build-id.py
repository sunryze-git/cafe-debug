#!/usr/bin/env python3
"""Print a stable SHA-256 fingerprint for the agent and Mocha payload sources."""

import hashlib
import os
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
SOURCE_DIRS = ("console/agent", "console/mochapayload")
GENERATED_DIRS = {".git", "build", "__pycache__"}


def fingerprint() -> str:
    digest = hashlib.sha256()
    for source_dir in SOURCE_DIRS:
        base = ROOT / source_dir
        for current, dirs, files in os.walk(base):
            dirs[:] = sorted(name for name in dirs if name not in GENERATED_DIRS)
            for filename in sorted(files):
                path = Path(current) / filename
                if not path.is_file():
                    continue
                relative = path.relative_to(ROOT).as_posix().encode("utf-8")
                content = path.read_bytes()
                digest.update(len(relative).to_bytes(8, "big"))
                digest.update(relative)
                digest.update(len(content).to_bytes(8, "big"))
                digest.update(content)
    return digest.hexdigest()


if __name__ == "__main__":
    print(fingerprint())
