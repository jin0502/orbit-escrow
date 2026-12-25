#!/usr/bin/env python3
"""No-toolchain integrity fallback (python3 stdlib only).

INTEGRITY-ONLY: this verifies artifact hashes/pins; it is NOT a test
rerun and proves nothing about contract behavior. Use scripts/verify.sh
(with scripts/bootstrap-toolchain.sh if cargo is absent) for the rerun.

Checks, exiting nonzero on any mismatch:
  - every SHA256SUMS entry matches the file on disk
  - MANIFEST lists exactly the shipped files (excluding build output)
  - shipped wasm is 20562 bytes, sha256 86a09a80... (full pin below)
  - Cargo.lock sha256 matches its pin
Equivalent shell check for the first item: `sha256sum -c SHA256SUMS`.
"""
import hashlib
import os
import sys

WASM_BYTES = 20562
WASM_SHA256 = "86a09a809b7fd10bbb5b577bc64e9112b2d30ddea5c3407c4cf0855dd2f88dce"
CARGO_LOCK_SHA256 = "59cee564b5abb1ca88bfb0e034faea6ee94f8b05083f024e85272889eba75e76"

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def main():
    failures = []

    sums = {}
    with open(os.path.join(ROOT, "SHA256SUMS")) as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            digest, name = line.split(None, 1)
            sums[name.lstrip("*")] = digest
    for name, digest in sorted(sums.items()):
        path = os.path.join(ROOT, name)
        if not os.path.isfile(path):
            failures.append(f"missing file listed in SHA256SUMS: {name}")
        elif sha256(path) != digest:
            failures.append(f"SHA256SUMS mismatch: {name}")
    print(f"SHA256SUMS: {len(sums)} entries checked")

    with open(os.path.join(ROOT, "MANIFEST")) as f:
        manifest = [ln.strip() for ln in f if ln.strip()]
    for name in manifest:
        if not os.path.isfile(os.path.join(ROOT, name)):
            failures.append(f"missing file listed in MANIFEST: {name}")
    shipped = []
    for dirpath, dirnames, filenames in os.walk(ROOT):
        dirnames[:] = [d for d in dirnames
                       if d not in ("target", ".toolchain", "__pycache__")]
        for fn in filenames:
            rel = os.path.relpath(os.path.join(dirpath, fn), ROOT)
            shipped.append(rel)
    if sorted(shipped) != sorted(manifest):
        failures.append(
            f"MANIFEST != shipped files: manifest={sorted(manifest)} "
            f"shipped={sorted(shipped)}")
    print(f"MANIFEST: {len(manifest)} files listed")

    wasm = os.path.join(ROOT, "orbit-escrow", "orbit_escrow.wasm")
    size = os.path.getsize(wasm)
    digest = sha256(wasm)
    print(f"wasm: {size} bytes sha256 {digest}")
    if size != WASM_BYTES or digest != WASM_SHA256:
        failures.append("wasm pin mismatch")

    lock = os.path.join(ROOT, "orbit-escrow", "Cargo.lock")
    lock_digest = sha256(lock)
    print(f"Cargo.lock sha256 {lock_digest}")
    if lock_digest != CARGO_LOCK_SHA256:
        failures.append("Cargo.lock pin mismatch")

    if failures:
        for failure in failures:
            print(f"FAIL: {failure}", file=sys.stderr)
        print("INTEGRITY FAIL (integrity-only check, not a test rerun)")
        return 1
    print("INTEGRITY PASS (integrity-only check, not a test rerun)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
