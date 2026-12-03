#!/usr/bin/env python3
# Run the Kani harnesses as randomized tests, where Kani cannot run (no
# nightly toolchain): NOT a proof. The harnesses live under `cfg(kani)`, so a
# normal build never compiles them and they could rot unseen; this keeps them
# compiled and their assertions exercised.
#
# A scratch copy of the workspace (without target/ and fuzz/) gets, in every
# crate that has `src/proofs.rs`, a stand-in for the kani crate
# (`src/kani_shim.rs`): `kani::any()` draws values from a seeded generator
# with a bias to the edges (0, 1, the maximum, small numbers, all-zero and
# all-0xFF arrays), `kani::assume(false)` discards the iteration, and a
# `char` is drawn in order, so a harness on one `char` sees every Unicode
# scalar value. Every `#[kani::proof]` becomes a `#[test]` that runs its body
# ITERATIONS times (a harness on a `char`: once per scalar value); a harness
# whose every iteration is discarded fails; one that discards most goes on,
# up to 100 times ITERATIONS, until a tenth of ITERATIONS is kept. The copy is built in release mode
# offline, and the tests run there; the tree is never changed.
#
# Usage: python3 -I tools/kani_shim.py [WORKSPACE] [ITERATIONS]
#   WORKSPACE defaults to the parent of this script's directory;
#   ITERATIONS defaults to 20000 per harness.
#
# Python standard library only.
#
# SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

import os
import re
import shutil
import subprocess
import sys
import tempfile

# The license line of the file written below, put together here so that
# this script holds the line once (tools/source_check.py, S-2).
LICENSE_LINE = "// SPDX-" + "License-Identifier: MIT (the WFSS project license, file LICENSE)."

SHIM = r"""// Stand-in for the kani crate, written by tools/kani_shim.py into a scratch
// copy: randomized values, not a proof.
//
@LICENSE@

extern crate std;

use core::cell::Cell;

std::thread_local! {
    static STATE: Cell<u64> = const { Cell::new(0) };
    static INDEX: Cell<u32> = const { Cell::new(0) };
}

/// The payload of a discarded iteration.
pub(crate) struct Rejected;

fn next() -> u64 {
    STATE.with(|s| {
        // splitmix64
        let mut z = s.get().wrapping_add(0x9E37_79B9_7F4A_7C15);
        s.set(z);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    })
}

/// A value of a type, as `kani::any` gives one.
pub(crate) trait Arbitrary: Sized {
    fn any() -> Self;
}

/// A value: random, with a bias to the edges.
pub(crate) fn any<T: Arbitrary>() -> T {
    T::any()
}

/// Discard the iteration unless `c` holds.
pub(crate) fn assume(c: bool) {
    if !c {
        std::panic::panic_any(Rejected);
    }
}

fn edge(max: u64) -> u64 {
    let r = next();
    match r % 8 {
        0 => 0,
        1 => 1,
        2 => max,
        3 => max - 1,
        4 => (r >> 8) % 17,
        5 => (r >> 8) % 256 & max,
        6 => (r >> 8) % 8192 & max,
        _ => (r >> 8) & max,
    }
}

macro_rules! uint {
    ($($t:ty),*) => {$(
        impl Arbitrary for $t {
            #[allow(clippy::cast_possible_truncation, clippy::as_conversions)]
            fn any() -> Self {
                if next() % 4 == 0 {
                    edge(<$t>::MAX as u64) as $t
                } else {
                    next() as $t
                }
            }
        }
    )*};
}
uint!(u8, u16, u32, u64, usize);

macro_rules! sint {
    ($($t:ty),*) => {$(
        impl Arbitrary for $t {
            #[allow(clippy::cast_possible_truncation, clippy::as_conversions)]
            fn any() -> Self {
                let r = next();
                match r % 8 {
                    0 => <$t>::MIN,
                    1 => <$t>::MAX,
                    2 => 0,
                    3 => -1,
                    4 => 1,
                    5 => (((r >> 8) % 512) as i64 - 256) as $t,
                    _ => (r >> 8) as $t,
                }
            }
        }
    )*};
}
sint!(i8, i16, i32, i64);

impl Arbitrary for bool {
    fn any() -> Self {
        next() & 1 == 1
    }
}

impl Arbitrary for char {
    fn any() -> Self {
        let i = INDEX.with(Cell::get);
        match char::from_u32(i) {
            Some(c) => c,
            None => std::panic::panic_any(Rejected),
        }
    }
}

impl<const N: usize> Arbitrary for [u8; N] {
    #[allow(clippy::cast_possible_truncation, clippy::as_conversions)]
    fn any() -> Self {
        let mut b = [0u8; N];
        match next() % 8 {
            0 => {}
            1 => b = [0xFF; N],
            2 => {
                for x in &mut b {
                    *x = edge(0xFF) as u8;
                }
            }
            _ => {
                for x in &mut b {
                    *x = next() as u8;
                }
            }
        }
        b
    }
}

/// Run `f` `iterations` times, each with its own seed; fail if every
/// iteration was discarded.
pub(crate) fn run(name: &str, iterations: u32, f: fn()) {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(std::boxed::Box::new(move |info| {
            if !info.payload().is::<Rejected>() {
                default(info);
            }
        }));
    });
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for b in name.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3);
    }
    let mut kept = 0u32;
    let mut i = 0u32;
    // Go on past `iterations`, up to 100 times as many, until a tenth of
    // them is kept: a harness that discards most inputs still gets cases.
    while i < iterations || (kept < iterations / 10 && i < iterations.saturating_mul(100)) {
        STATE.with(|s| s.set(h ^ u64::from(i).wrapping_mul(0xA24B_AED4_963E_E407)));
        INDEX.with(|x| x.set(i));
        match std::panic::catch_unwind(f) {
            Ok(()) => kept += 1,
            Err(p) if p.is::<Rejected>() => {}
            Err(p) => std::panic::resume_unwind(p),
        }
        i += 1;
    }
    assert!(kept > 0, "{name}: every iteration was discarded");
    std::eprintln!("{name}: {kept} of {i} iterations kept");
}
"""

PROOF = re.compile(
    r"#\[kani::proof\]\s*\n((?:\s*#\[kani::[a-z_]+\([^)]*\)\]\s*\n)*)(\s*)fn ([a-z0-9_]+)\(\) \{"
)


def transform(src, iterations):
    names = []

    def repl(m):
        indent, name = m.group(2), m.group(3)
        names.append(name)
        return "%sfn %s_body() {" % (indent, name)

    out = PROOF.sub(repl, src)
    if not names:
        return out, names
    tests = []
    for n in names:
        body = out.split("fn %s_body() {" % n, 1)[1].split("\n}\n", 1)[0]
        count = 0x110000 if re.search(r":\s*char\s*=\s*kani::any\(\)", body) else iterations
        tests.append(
            "#[test]\nfn %s() {\n    kani::run(\"%s\", %d, %s_body);\n}\n" % (n, n, count, n)
        )
    head = "#[allow(unused_imports)]\nuse crate::kani_shim as kani;\n\n"
    return head + out + "\n" + "\n".join(tests), names


def main():
    here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    ws = os.path.abspath(sys.argv[1]) if len(sys.argv) > 1 else here
    iterations = int(sys.argv[2]) if len(sys.argv) > 2 else 20000
    scratch = tempfile.mkdtemp(prefix="wfss_kani_shim_")
    try:
        ignore = shutil.ignore_patterns("target", "fuzz", ".git", "__pycache__")
        shutil.copytree(ws, os.path.join(scratch, "ws"), ignore=ignore)
        root = os.path.join(scratch, "ws")
        crates = []
        total = 0
        for c in sorted(os.listdir(os.path.join(root, "crates"))):
            src = os.path.join(root, "crates", c, "src")
            proofs = os.path.join(src, "proofs.rs")
            if not os.path.isfile(proofs):
                continue
            with open(proofs) as f:
                text, names = transform(f.read(), iterations)
            if not names:
                continue
            with open(proofs, "w") as f:
                f.write(text)
            with open(os.path.join(src, "kani_shim.rs"), "w") as f:
                f.write(SHIM.replace("@LICENSE@", LICENSE_LINE))
            lib = os.path.join(src, "lib.rs")
            with open(lib) as f:
                l = f.read()
            if l.count("#[cfg(kani)]\nmod proofs;") != 1:
                sys.exit("kani_shim: %s: expected one `#[cfg(kani)]\\nmod proofs;`" % c)
            l = l.replace(
                "#[cfg(kani)]\nmod proofs;",
                "#[cfg(test)]\nmod kani_shim;\n#[cfg(test)]\nmod proofs;",
            )
            with open(lib, "w") as f:
                f.write(l)
            crates.append(c)
            total += len(names)
            print("kani_shim: %s: %d harnesses" % (c, len(names)))
        if not crates:
            sys.exit("kani_shim: no harness found")
        env = dict(os.environ, CARGO_TARGET_DIR=os.path.join(scratch, "target"))
        for c in crates:
            r = subprocess.run(
                ["cargo", "test", "--release", "--offline", "-q", "-p", c, "--lib", "proofs::",
                 "--", "--nocapture", "--test-threads", "4"],
                cwd=root,
                env=env,
                capture_output=True,
                text=True,
            )
            for line in (r.stdout + r.stderr).splitlines():
                if ("iterations kept" in line or "panicked" in line or "error" in line
                        or line.startswith("warning")):
                    print("kani_shim:   " + line)
            if r.returncode != 0:
                sys.stdout.write(r.stdout[-4000:] + r.stderr[-4000:])
                sys.exit("kani_shim: %s: the harnesses failed" % c)
        print("kani_shim: %d harnesses as randomized tests (not a proof): ok" % total)
    finally:
        shutil.rmtree(scratch, ignore_errors=True)


if __name__ == "__main__":
    main()
