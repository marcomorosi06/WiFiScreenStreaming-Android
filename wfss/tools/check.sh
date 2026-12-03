#!/bin/sh
# Every check of the WFSS Rust workspace, in order; any failure stops it.
#
#   tools/check.sh          everything, with "make check" of WFAS v3 and a
#                           short run of every fuzz target (minutes)
#   tools/check.sh --quick  everything but "make check" of WFAS v3 and the
#                           fuzz runs
#
# The test vectors (vectors/WFSS_VECTORS.txt) are checked by the tests in
# debug and in release, in part again from the formulas of the specification
# (spec/WFSS_PROTOCOL.md, by tools/vectors_check.py), and against the SHA-256
# that section 41 of the specification gives.
#
# The Kani harnesses (cfg(kani), never in a normal build) run as randomized
# tests in a scratch copy (tools/kani_shim.py), so they cannot rot unseen;
# the proofs themselves need Kani (README.md).
#
# Needs: cargo and rustc (1.97 or later) with clippy and rustfmt, a C
# compiler (gcc and clang for WFAS v3), python3; cargo-deny and cargo-vet for
# the dependency checks (skipped with a message if missing: the CI must have
# them); for "make check" of WFAS v3 also cppcheck, kyber-py 1.2.0 and, if
# installed, valgrind; for the fuzz runs cargo-fuzz 0.13.2 (skipped with a
# message if missing), WFSS_FUZZ_SECONDS seconds per target (default 30, 0
# skips them), with a nightly toolchain if rustup has one, otherwise on the
# stable one with RUSTC_BOOTSTRAP=1 for that command only (the AddressSanitizer
# runtime ships with the stable toolchain of rustup).
#
# SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here"

echo "== vendored WFAS v3"
python3 -I tools/vendor_check.py crates/wfas3-sys
echo "== sources"
python3 -I tools/source_check.py .
echo "== Unicode tables of TEXT against the UCD 18.0.0 file"
python3 -I tools/gen_unicode.py check
echo "== constants of the core against Appendices C to F of the specification, and the key codes"
python3 -I tools/spec_consts_check.py spec/WFSS_PROTOCOL.md
echo "== rustfmt"
cargo fmt --all -- --check
cargo fmt --manifest-path fuzz/Cargo.toml -- --check
echo "== clippy"
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy -p wfss-wire --features fuzz-api --locked -- -D warnings
cargo clippy -p wfss-core --features fuzz-api --locked -- -D warnings
cargo clippy --manifest-path fuzz/Cargo.toml --locked -- -D warnings
echo "== tests (debug, then release)"
cargo test --workspace --locked
cargo test --workspace --locked --release
echo "== test vectors: a partial check from the formulas of the specification, and its SHA-256"
python3 -I tools/vectors_check.py vectors/WFSS_VECTORS.txt spec/WFSS_PROTOCOL.md
echo "== Kani harnesses as randomized tests (not a proof: Kani needs a nightly toolchain)"
python3 -I tools/kani_shim.py "$here"
echo "== documentation"
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
echo "== dependencies"
if command -v cargo-deny >/dev/null 2>&1; then
    cargo deny --locked check
    (cd fuzz && cargo deny --locked check)
else
    echo "cargo-deny not installed: skipped"
fi
if command -v cargo-vet >/dev/null 2>&1; then
    cargo vet --locked
    (cd fuzz && cargo vet --locked)
else
    echo "cargo-vet not installed: skipped"
fi
if [ "${1:-}" != "--quick" ]; then
    echo "== make check of WFAS v3"
    sh tools/check_wfas3.sh
    echo "== fuzz targets"
    secs=${WFSS_FUZZ_SECONDS:-30}
    if [ "$secs" = 0 ]; then
        echo "WFSS_FUZZ_SECONDS=0: skipped"
    elif ! command -v cargo-fuzz >/dev/null 2>&1; then
        echo "cargo-fuzz not installed: skipped"
    else
        python3 -I tools/fuzz_seeds.py fuzz/corpus
        if rustup toolchain list 2>/dev/null | grep -q '^nightly'; then
            fuzz() { cargo +nightly fuzz "$@"; }
        else
            fuzz() { RUSTC_BOOTSTRAP=1 cargo fuzz "$@"; }
        fi
        for t in handshake chain records control media video archive ingress pair session media_r media_t grant writer; do
            fuzz run -O "$t" -- -max_total_time="$secs" -rss_limit_mb=2048
        done
    fi
fi
echo "check: all passed"
