#!/usr/bin/env python3
# Checks of the project sources of the WFSS Rust workspace, outside the
# vendored WFAS v3 (crates/wfas3-sys/wfas-v3/, checked by vendor_check.py):
#
#   S-1  every project file is ASCII only;
#   S-2  every project file carries the SPDX line of the project (LICENSE,
#        Cargo.lock and the files of supply-chain/ and fuzz/supply-chain/,
#        which cargo-vet writes and strips of comments, excepted);
#        S-1 and S-2 leave out the third-party data kept byte for byte
#        (VENDORED_DATA: the UCD file, whose SHA-256 gen_unicode.py checks);
#   S-3  unsafe code only in crates/wfas3-sys: the keyword "unsafe" appears
#        in no Rust file of another crate nor of fuzz/, every other crate
#        root has #![forbid(unsafe_code)], and so has every fuzz target;
#   S-4  no logging: no print, eprint, dbg or log macros in library sources
#        (build scripts and tests may print);
#   S-5  the dependencies in Cargo.lock are exactly the allowed list below,
#        each with its version, and those in fuzz/Cargo.lock (the fuzz
#        targets, a workspace of their own, never in a build of the library)
#        exactly the second list: a new dependency needs its line here, in
#        THIRD_PARTY_NOTICES.md, in deny.toml and cargo-vet (fuzz/deny.toml
#        and fuzz/supply-chain/ for the fuzz targets);
#   S-6  no reference to texts that are not published with the project: the
#        code and its documents cite the specification (spec/) by section,
#        not working notes, reviews or models kept elsewhere.
#
# Standard library only. ASCII only.
# SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).
#
# Usage: python3 -I tools/source_check.py [workspace root]
# Exit 0 if every check holds, 1 otherwise.

import os
import re
import sys

SPDX = "SPDX-License-" + "Identifier: MIT (the WFSS project license, file LICENSE)."
SKIP_DIRS = {"target", ".git", "wfas-v3", "corpus", "artifacts"}
NO_SPDX = {"LICENSE", "Cargo.lock"}
# Files that cargo-vet writes and formats itself: it removes every comment,
# so they cannot carry the SPDX line (they are under the project license,
# as README.md says).
NO_SPDX_DIRS = {"supply-chain"}
# Third-party data kept byte for byte, with its own SHA-256 checked by
# another script: the UCD 18.0.0 file of the Unicode tables of TEXT
# (tools/gen_unicode.py, U-1), which carries the notice of Unicode, Inc.
VENDORED_DATA = {os.path.join("crates", "wfss-wire", "data", "ucd-18.0.0", "DerivedGeneralCategory.txt")}
TEXT_EXT = {".rs", ".toml", ".py", ".sh", ".c", ".h", ".md", ".txt", ".lock", ".sha256", ""}
# S-6: references to texts kept outside the project. Written in pieces so
# that this file does not match them itself.
INTERNAL = re.compile("|".join([
    r"\b(?:A" + r"U|M" + r"F|O" + r"P|E" + r"N|X)-[0-9]+",
    r"\b[Pp]ropos" + r"als? [0-9]",
    "Itali" + "an",
    "HAND" + "OFF",
    r"\.t" + r"la\b",
    r"\bmod" + r"els/",
    "WFSS_revi" + "sione",
]))
# name -> version of every package in Cargo.lock that is not a workspace member.
ALLOWED = {
    "zeroize": "1.8.2",
}
# The same for fuzz/Cargo.lock (28 November 2026): the newest versions that
# the audits imported by cargo-vet cover (fuzz/Cargo.toml).
ALLOWED_FUZZ = {
    "arbitrary": "1.4.2",
    "cc": "1.0.83",
    "jobserver": "0.1.26",
    "libc": "0.2.176",
    "libfuzzer-sys": "0.4.7",
    "once_cell": "1.21.4",
    "zeroize": "1.8.2",
}
MEMBERS_UNSAFE_OK = {"wfas3-sys"}


def files(root):
    for d, dirs, fs in os.walk(root):
        dirs[:] = [x for x in dirs if x not in SKIP_DIRS]
        for f in fs:
            yield os.path.join(d, f)


def main():
    root = sys.argv[1] if len(sys.argv) > 1 else "."
    bad = []
    for p in files(root):
        rel = os.path.relpath(p, root)
        base = os.path.basename(p)
        ext = os.path.splitext(p)[1]
        if ext not in TEXT_EXT or rel in VENDORED_DATA:
            continue
        with open(p, "rb") as f:
            raw = f.read()
        try:
            text = raw.decode("ascii")
        except UnicodeDecodeError:
            bad.append("S-1 non-ASCII: " + rel)
            continue
        parts = rel.split(os.sep)
        vet_file = parts[0] in NO_SPDX_DIRS or parts[:2] == ["fuzz", "supply-chain"]
        if base not in NO_SPDX and not vet_file and text.count(SPDX) != 1:
            bad.append("S-2 SPDX line missing or repeated: " + rel)
        if not vet_file and base != "Cargo.lock":
            m = INTERNAL.search(text)
            if m:
                bad.append("S-6 %r: %s" % (m.group(0), rel))
        if ext == ".rs":
            crate = rel.split(os.sep)[1] if rel.startswith("crates" + os.sep) else ""
            if crate not in MEMBERS_UNSAFE_OK and re.search(r"\bunsafe\b", text.replace("unsafe_code", "")):
                bad.append("S-3 unsafe outside wfas3-sys: " + rel)
            if crate and crate not in MEMBERS_UNSAFE_OK and rel.endswith(os.path.join("src", "lib.rs")):
                if "#![forbid(unsafe_code)]" not in text:
                    bad.append("S-3 no #![forbid(unsafe_code)]: " + rel)
            if rel.startswith(os.path.join("fuzz", "fuzz_targets") + os.sep) and "#![forbid(unsafe_code)]" not in text:
                bad.append("S-3 no #![forbid(unsafe_code)]: " + rel)
            lib_src = os.sep + "src" + os.sep in rel and not rel.endswith("build.rs")
            if lib_src and re.search(r"\b(e?print(ln)?|dbg)!|\blog::|\btracing::", text):
                bad.append("S-4 logging in library source: " + rel)
    members = set()
    for d in ("crates", "fuzz"):
        for p in files(os.path.join(root, d)):
            if os.path.basename(p) == "Cargo.toml":
                with open(p, encoding="ascii") as f:
                    m = re.search(r'^name = "([^"]+)"', f.read(), re.M)
                if m:
                    members.add(m.group(1))
    for lock, allowed in ((os.path.join(root, "Cargo.lock"), ALLOWED),
                          (os.path.join(root, "fuzz", "Cargo.lock"), ALLOWED_FUZZ)):
        rel = os.path.relpath(lock, root)
        if os.path.exists(lock):
            with open(lock, encoding="ascii") as f:
                pk = re.findall(r'\[\[package\]\]\nname = "([^"]+)"\nversion = "([^"]+)"', f.read())
            deps = {n: v for n, v in pk if n not in members}
            if deps != allowed:
                bad.append("S-5 %s: dependencies %r differ from the allowed list %r" % (rel, deps, allowed))
        else:
            bad.append("S-5 no " + rel)
    for b in bad:
        print("FAIL " + b)
    print("sources: %s" % ("ok" if not bad else "%d failure(s)" % len(bad)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
