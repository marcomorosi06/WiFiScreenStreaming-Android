#!/usr/bin/env python3
# Checks that the constants of parts 2 to 5 in the code of the protocol core
# (crates/wfss-core/src/consts.rs) are exactly those of Appendices C to F of
# the specification (spec/WFSS_PROTOCOL.md): the same identifiers, each with
# the same value.
#
#   K-1  every identifier of Appendix C is a constant of the part 2 section of
#        consts.rs, and every constant of that section is in Appendix C; the
#        same for Appendix D and the part 3 section;
#   K-2  each value is the same (underscores in Rust literals ignored);
#   K-3  the table of the key codes of section 33.4 is that of
#        crates/wfss-wire/src/hid.rs: the same usages, in order, each with
#        the same evdev code;
#   K-4  the same for the buttons of BUTTON (section 33.4).
#
# Standard library only. ASCII only.
# SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).
#
# Usage: python3 -I tools/spec_consts_check.py <WFSS_PROTOCOL.md> [consts.rs]
# Exit 0 if every check holds, 1 otherwise (also if a file is missing).

import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
CONSTS_DEFAULT = os.path.join(HERE, "..", "crates", "wfss-core", "src", "consts.rs")
HID_DEFAULT = os.path.join(HERE, "..", "crates", "wfss-wire", "src", "hid.rs")


def main():
    if len(sys.argv) < 2:
        print("usage: spec_consts_check.py <WFSS_PROTOCOL.md> [consts.rs]")
        return 1
    spec_path = sys.argv[1]
    consts_path = sys.argv[2] if len(sys.argv) > 2 else CONSTS_DEFAULT
    try:
        with open(spec_path, encoding="ascii") as f:
            spec = f.read()
        with open(consts_path, encoding="ascii") as f:
            code = f.read()
    except (OSError, UnicodeDecodeError) as e:
        print("FAIL cannot read: %s" % e)
        return 1
    bad = []
    total = [0, 0]
    for letter, marker in (("C", "// Part 2: Appendix C."), ("D", "// Part 3: Appendix D."),
                           ("E", "// Part 4: Appendix E."), ("F", "// Part 5: Appendix F.")):
        parts = spec.split("## Appendix %s." % letter, 1)
        if len(parts) != 2:
            bad.append("K-1 no Appendix %s" % letter)
            continue
        app = parts[1].split("\n## ", 1)[0]
        table = dict(re.findall(r"^\| `([A-Z0-9_]+)` \| (\d+) \|", app, re.M))
        section = code.split(marker, 1)
        if len(section) != 2:
            bad.append("K-1 no section %r in consts.rs" % marker)
            continue
        body = section[1].split("\n// Part ", 1)[0]
        consts = {}
        for name, value in re.findall(r"^pub const ([A-Z0-9_]+): [a-z0-9]+ = ([0-9_]+);$", body, re.M):
            consts[name] = value.replace("_", "")
        missing = sorted(set(table) - set(consts))
        extra = sorted(set(consts) - set(table))
        if missing:
            bad.append("K-1 in Appendix %s, not in consts.rs: %s" % (letter, ", ".join(missing)))
        if extra:
            bad.append("K-1 in consts.rs, not in Appendix %s: %s" % (letter, ", ".join(extra)))
        for name in sorted(set(table) & set(consts)):
            if table[name] != consts[name]:
                bad.append("K-2 %s: Appendix %s %s, consts.rs %s" % (name, letter, table[name], consts[name]))
        total[0] += len(table)
        total[1] += len(consts)
    try:
        with open(HID_DEFAULT, encoding="ascii") as f:
            hid = f.read()
    except (OSError, UnicodeDecodeError) as e:
        print("FAIL cannot read: %s" % e)
        return 1
    spec_keys = [(int(u, 16), int(c)) for u, c in
                 re.findall(r"^\| `([0-9A-F]{2})` \| .* \| `KEY_[A-Z0-9]+` \| (\d+) \|$", spec, re.M)]
    code_keys = [(int(u, 16), int(c)) for u, c in
                 re.findall(r"^    \(0x([0-9A-F]{2}), (\d+)\), // KEY_[A-Z0-9]+$", hid, re.M)]
    if not spec_keys or spec_keys != code_keys:
        bad.append("K-3 the key codes of section 33.4 (%d rows) and of hid.rs (%d rows) differ"
                   % (len(spec_keys), len(code_keys)))
    spec_buttons = [(int(b), int(c, 16), n) for b, n, c in
                    re.findall(r"^\| ([1-5]) \| [a-z]+ \| `(BTN_[A-Z]+)` \| (0x[0-9a-f]+) \|$", spec, re.M)]
    code_buttons = [(int(b), int(c, 16), n) for b, c, n in
                    re.findall(r"^    \(([1-5]), (0x[0-9a-f]+)\), // (BTN_[A-Z]+)$", hid, re.M)]
    if len(spec_buttons) != 5 or spec_buttons != code_buttons:
        bad.append("K-4 the buttons of section 33.4 (%d rows) and of hid.rs (%d rows) differ"
                   % (len(spec_buttons), len(code_buttons)))
    for b in bad:
        print("FAIL " + b)
    print("constants: %d in Appendices C to F, %d in consts.rs, %d key codes, %d buttons, %s" % (
        total[0], total[1], len(code_keys), len(code_buttons),
        "ok" if not bad else "%d failure(s)" % len(bad)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
