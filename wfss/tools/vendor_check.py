#!/usr/bin/env python3
# Checks that crates/wfas3-sys/wfas-v3/ is byte for byte WFAS v3 draft 8 as
# recorded in crates/wfas3-sys/WFAS_V3_DRAFT8.sha256: every listed file with
# its SHA-256, no file missing, no file added, no symbolic link. build.rs
# makes the same check at every build; this script makes it without cargo.
# Standard library only. ASCII only.
# SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).
#
# Usage: python3 -I tools/vendor_check.py crates/wfas3-sys
# Exit 0 if every check holds, 1 otherwise.

import hashlib
import os
import sys


def main():
    crate = sys.argv[1] if len(sys.argv) > 1 else "crates/wfas3-sys"
    vendor = os.path.join(crate, "wfas-v3")
    want = {}
    with open(os.path.join(crate, "WFAS_V3_DRAFT8.sha256"), encoding="ascii") as f:
        for line in f:
            line = line.rstrip("\n")
            if not line or line.startswith("#"):
                continue
            h, name = line.split("  ", 1)
            if len(h) != 64 or ".." in name or name.startswith("/") or name in want:
                print("FAIL bad manifest line: " + line)
                return 1
            want[name] = h
    seen = set()
    for root, dirs, files in os.walk(vendor):
        for d in dirs:
            if os.path.islink(os.path.join(root, d)):
                print("FAIL symbolic link: " + os.path.join(root, d))
                return 1
        for fn in files:
            p = os.path.join(root, fn)
            if os.path.islink(p) or not os.path.isfile(p):
                print("FAIL not a regular file: " + p)
                return 1
            seen.add(os.path.relpath(p, vendor))
    ok = True
    for name in sorted(set(want) ^ seen):
        print("FAIL %s: %s" % ("missing" if name in want else "not in the manifest", name))
        ok = False
    for name in sorted(set(want) & seen):
        with open(os.path.join(vendor, name), "rb") as f:
            if hashlib.sha256(f.read()).hexdigest() != want[name]:
                print("FAIL changed: " + name)
                ok = False
    print("vendor: %d files, %s" % (len(want), "ok" if ok else "FAILED"))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
