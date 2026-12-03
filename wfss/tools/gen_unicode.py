#!/usr/bin/env python3
# The Unicode tables of TEXT (section 33.7 of the specification): from the
# General_Category of the Unicode Character Database
# 18.0.0 (extracted/DerivedGeneralCategory.txt), the ranges of code points
# that close a session (controls but tab and line feed, format characters
# but ZWNJ and ZWJ, private use, surrogates, line and paragraph separators)
# and of those not assigned in that version (General_Category Cn), written
# as crates/wfss-wire/src/unicode.rs.
#
# The UCD file is in crates/wfss-wire/data/ucd-18.0.0/ with its SHA-256 in
# UCD.sha256 next to it; the CI downloads nothing.
#
# Standard library only. ASCII only.
# SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).
#
# Usage:
#   python3 -I tools/gen_unicode.py check        the SHA-256 of the UCD file,
#       and unicode.rs equal to what the file gives (the full check)
#   python3 -I tools/gen_unicode.py write        write unicode.rs again
#   python3 -I tools/gen_unicode.py compare DIR  the UCD file equal, byte for
#       byte, to DIR/extracted/DerivedGeneralCategory.txt (a copy of the UCD
#       18.0.0 from unicode.org, to confirm the one in the repository)
# Exit 0 if every check holds, 1 otherwise.

import hashlib
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.join(HERE, "..")
DATA = os.path.join(ROOT, "crates", "wfss-wire", "data", "ucd-18.0.0")
UCD = os.path.join(DATA, "DerivedGeneralCategory.txt")
SUMS = os.path.join(DATA, "UCD.sha256")
OUT = os.path.join(ROOT, "crates", "wfss-wire", "src", "unicode.rs")
VERSION = (18, 0, 0)
NAME = "DerivedGeneralCategory-18.0.0.txt"
# General categories that close, and the code points of them allowed.
DANGER_GC = {"Cc", "Cf", "Co", "Cs", "Zl", "Zp"}
ALLOWED_CP = {0x0009, 0x000A, 0x200C, 0x200D}
MAX_CP = 0x10FFFF


def sha256(path):
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


def recorded():
    with open(SUMS, encoding="ascii") as f:
        for line in f:
            m = re.match(r"^([0-9a-f]{64})  DerivedGeneralCategory\.txt$", line.strip())
            if m:
                return m.group(1)
    return None


def categories(path):
    """Code point -> General_Category, for every code point of the file."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    if ("# " + NAME) not in text.splitlines()[0]:
        raise ValueError("not " + NAME)
    gc = {}
    for line in text.splitlines():
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        cps, cat = [x.strip() for x in line.split(";")]
        if ".." in cps:
            a, b = [int(x, 16) for x in cps.split("..")]
        else:
            a = b = int(cps, 16)
        for cp in range(a, b + 1):
            if cp in gc:
                raise ValueError("code point twice: %04X" % cp)
            gc[cp] = cat
    if len(gc) != MAX_CP + 1:
        raise ValueError("%d code points, not %d" % (len(gc), MAX_CP + 1))
    return gc


def ranges(cps):
    out = []
    for cp in sorted(cps):
        if out and out[-1][1] + 1 == cp:
            out[-1][1] = cp
        else:
            out.append([cp, cp])
    return out


def lit(v):
    """A Rust literal of a code point, with the separator clippy wants."""
    if v > 0xFFFF:
        return "0x%04X_%04X" % (v >> 16, v & 0xFFFF)
    return "0x%04X" % v


def render(gc, digest):
    danger = ranges(cp for cp, c in gc.items() if c in DANGER_GC and cp not in ALLOWED_CP)
    cn = ranges(cp for cp, c in gc.items() if c == "Cn")
    lines = [
        "// The Unicode tables of TEXT (section 33.7 of the specification),",
        "// written by tools/gen_unicode.py from %s" % NAME,
        "// (SHA-256 %s)," % digest,
        "// in crates/wfss-wire/data/ucd-18.0.0/. Do not edit: run the script.",
        "//",
        "// The data are derived from the Unicode Character Database, copyright",
        "// Unicode, Inc., under the Unicode License v3 (SPDX Unicode-3.0), whose",
        "// text is in THIRD_PARTY_NOTICES.md.",
        "//",
        # Split so that this script carries the SPDX line only once (S-2).
        "// SPDX-License-" + "Identifier: MIT (the WFSS project license, file LICENSE).",
        "",
        "//! The ranges of the code points of TEXT that close and that are skipped.",
        "",
        "/// The version of the Unicode Character Database of the tables.",
        "pub const VERSION: (u8, u8, u8) = (%d, %d, %d);" % VERSION,
        "",
        "/// The code points that close with BYE 4: `General_Category` Cc but tab",
        "/// and line feed, Cf but ZWNJ and ZWJ, Co, Cs, Zl and Zp; sorted,",
        "/// disjoint, inclusive.",
        "pub static DANGER: [(u32, u32); %d] = [" % len(danger),
    ]
    lines += ["    (%s, %s)," % (lit(a), lit(b)) for a, b in danger]
    lines += [
        "];",
        "",
        "/// The code points not assigned in this version (`General_Category` Cn),",
        "/// noncharacters included: skipped without closing; sorted, disjoint,",
        "/// inclusive.",
        "pub static UNASSIGNED: [(u32, u32); %d] = [" % len(cn),
    ]
    lines += ["    (%s, %s)," % (lit(a), lit(b)) for a, b in cn]
    lines += ["];", ""]
    return "\n".join(lines)


def main():
    if len(sys.argv) < 2 or sys.argv[1] not in ("check", "write", "compare"):
        print("usage: gen_unicode.py check | write | compare DIR")
        return 1
    mode = sys.argv[1]
    try:
        digest = sha256(UCD)
        want = recorded()
    except OSError as e:
        print("FAIL cannot read: %s" % e)
        return 1
    if mode == "compare":
        if len(sys.argv) < 3:
            print("usage: gen_unicode.py compare DIR")
            return 1
        other = os.path.join(sys.argv[2], "extracted", "DerivedGeneralCategory.txt")
        try:
            got = sha256(other)
        except OSError as e:
            print("FAIL cannot read: %s" % e)
            return 1
        same = got == digest
        print(("ok   " if same else "FAIL ") + "U-3 %s is the file of the repository (%s)" % (other, got))
        return 0 if same else 1
    bad = 0
    ok = want == digest
    print(("ok   " if ok else "FAIL ") + "U-1 SHA-256 of %s as in UCD.sha256 (%s)" % (NAME, digest))
    bad += not ok
    try:
        text = render(categories(UCD), digest)
    except ValueError as e:
        print("FAIL U-2 %s" % e)
        return 1
    if mode == "write":
        with open(OUT, "w", encoding="ascii", newline="\n") as f:
            f.write(text)
        print("written: %s" % os.path.relpath(OUT, ROOT))
        return 1 if bad else 0
    try:
        with open(OUT, encoding="ascii") as f:
            have = f.read()
    except (OSError, UnicodeDecodeError) as e:
        print("FAIL cannot read: %s" % e)
        return 1
    ok = have == text
    print(("ok   " if ok else "FAIL ") + "U-2 crates/wfss-wire/src/unicode.rs is what the UCD file gives")
    bad += not ok
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
