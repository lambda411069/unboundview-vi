#!/usr/bin/env python3
"""Check that the GTA VI executable matches the offsets and bytes UnboundView VI was built for.

Usage:
    python3 verify_title.py [path/to/game_scarlett_master.exe]

The mod only uses image offsets (RVAs), so the base address does not matter.
Exit status 0 means every checked site matched; 1 means a mismatch.
"""
from __future__ import annotations

import struct
import sys
from pathlib import Path

# Keep these in sync with src/camera.rs.
EVALUATE_RVA = 0x0F603F0
EVALUATE_BYTES = bytes.fromhex(
    "41 57 41 56 41 55 41 54 56 57 55 53 48 81 ec 88 00 00 00"
)
EVALUATE_CALL_RVA = 0x0C6CAFB
EVALUATE_CALL_BYTES = bytes.fromhex("e8 f0 38 2f 00")

FOCUS_RVA = 0x275FF60
FOCUS_BYTES = bytes.fromhex("c7 05 b6 6f 3f 08 02 00 00 00 c5")
CLEAR_FOCUS_RVA = 0x5885500
CLEAR_FOCUS_BYTES = bytes.fromhex("c7 05 16 1a 2d 05 00 00 00 00 c3")
CREATE_ALLOWED_RVA = 0x0AB7F998
TITLE_TIMESTAMP = 1_794_606_036
# RENDER_SCRIPT_CAMS handler entry, used by the guard's native watch. The watch
# API resolves handlers by native hash; this is a build sanity check only.
RENDER_SCRIPT_CAMS_HANDLER_RVA = 0x3CD5EE0
RENDER_SCRIPT_CAMS_HANDLER_BYTES = bytes.fromhex("56 57 48 83 ec 38 83 79 10 00 48 89 ce 78 50 48")


class Image:
    def __init__(self, data: bytes):
        self.data = data
        if data[:2] != b"MZ":
            raise ValueError("not a PE image (no MZ header)")
        self.pe = struct.unpack_from("<I", data, 0x3C)[0]
        if data[self.pe : self.pe + 4] != b"PE\0\0":
            raise ValueError("not a PE image (no PE signature)")
        self.machine, self.sections = struct.unpack_from("<HH", data, self.pe + 4)
        self.timestamp = struct.unpack_from("<I", data, self.pe + 8)[0]
        self.optional_size = struct.unpack_from("<H", data, self.pe + 20)[0]
        self.section_count = struct.unpack_from("<H", data, self.pe + 6)[0]
        optional = self.pe + 24
        self.image_base = struct.unpack_from("<Q", data, optional + 24)[0]
        self.size_of_image = struct.unpack_from("<I", data, optional + 56)[0]
        self.sections = []
        for i in range(self.section_count):
            at = optional + self.optional_size + 40 * i
            name = data[at : at + 8].rstrip(b"\0").decode("ascii", "replace")
            virtual_size, virtual_address, raw_size, raw_pointer = struct.unpack_from(
                "<IIII", data, at + 8
            )
            self.sections.append(
                {
                    "name": name,
                    "virtual_size": virtual_size,
                    "rva": virtual_address,
                    "raw_size": raw_size,
                    "raw": raw_pointer,
                }
            )

    def contains_rva(self, rva: int, size: int = 1) -> bool:
        return any(
            section["rva"] <= rva
            and rva + size <= section["rva"] + section["virtual_size"]
            for section in self.sections
        )

    def read_rva(self, rva: int, size: int) -> bytes | None:
        for section in self.sections:
            if section["rva"] <= rva and rva + size <= section["rva"] + section["virtual_size"]:
                offset = section["raw"] + (rva - section["rva"])
                if offset + size <= len(self.data):
                    return self.data[offset : offset + size]
                return None
        return None


def find_callers(image: Image, target: int) -> list[int]:
    hits = []
    for section in image.sections:
        if section["name"] != ".text":
            continue
        start = section["raw"]
        end = start + section["raw_size"]
        blob = image.data[start:end]
        pos = 0
        while True:
            index = blob.find(b"\xe8", pos)
            if index < 0 or index + 5 > len(blob):
                break
            rel = struct.unpack_from("<i", blob, index + 1)[0]
            va = section["rva"] + index
            if (va + 5 + rel) & 0xFFFFFFFFFFFFFFFF == target:
                hits.append(va)
            pos = index + 1
    return hits


def check(name: str, ok: bool, detail: str = "") -> bool:
    print(f"[{'OK' if ok else 'FAIL'}] {name}" + (f" — {detail}" if detail else ""))
    return ok


def main() -> int:
    path = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("game_scarlett_master.exe")
    if len(sys.argv) <= 1 and not path.exists():
        print("usage: python3 tools/verify_title.py path/to/game_scarlett_master.exe")
        return 2
    try:
        image = Image(path.read_bytes())
    except OSError as error:
        print(f"cannot read {path}: {error}")
        return 1
    except ValueError as error:
        print(f"cannot parse {path}: {error}")
        return 1

    print(f"image: {path}")
    print(f"PE timestamp: {image.timestamp} (expected {TITLE_TIMESTAMP})")
    print(f"image base: {image.image_base:#x}  size: {image.size_of_image:#x}")
    sections = ", ".join(f"{s['name']}@{s['rva']:#x}" for s in image.sections[:4])
    print(f"sections: {sections}")

    ok = True
    ok &= check("title timestamp", image.timestamp == TITLE_TIMESTAMP,
                f"{image.timestamp:#x}")
    for name, rva, expected in [
        ("final-view evaluator", EVALUATE_RVA, EVALUATE_BYTES),
        ("streaming focus", FOCUS_RVA, FOCUS_BYTES),
        ("clear focus", CLEAR_FOCUS_RVA, CLEAR_FOCUS_BYTES),
        ("RENDER_SCRIPT_CAMS handler", RENDER_SCRIPT_CAMS_HANDLER_RVA,
         RENDER_SCRIPT_CAMS_HANDLER_BYTES),
    ]:
        actual = image.read_rva(rva, len(expected))
        same = actual == expected
        detail = f"+{rva:#x}"
        if actual is not None and not same:
            detail += f" got {actual.hex(' ')}"
        ok &= check(name, same, detail)

    call = image.read_rva(EVALUATE_CALL_RVA, len(EVALUATE_CALL_BYTES))
    ok &= check("final-view call site", call == EVALUATE_CALL_BYTES,
                f"+{EVALUATE_CALL_RVA:#x}")
    callers = find_callers(image, EVALUATE_RVA)
    ok &= check("final-view evaluator has one direct caller", callers == [EVALUATE_CALL_RVA],
                ", ".join(f"+{c:#x}" for c in callers) or "none")
    ok &= check("script-camera create gate is in the image",
                image.contains_rva(CREATE_ALLOWED_RVA),
                f"+{CREATE_ALLOWED_RVA:#x} (zero-initialized data)")
    print("result:", "compatible" if ok else "DOES NOT MATCH this build")
    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
