#!/bin/sh
# Runs "make check" of WFAS v3 draft 8 (crates/wfas3-sys/wfas-v3) in a
# scratch copy under target/, so its tree stays untouched.
#
# One finding of cppcheck 2.13 is known and accepted by name:
# wfas.c:8475, constParameterPointer ("Parameter 'dev' can be declared as
# pointer to const"). A wrapper put first in PATH runs the real cppcheck
# with exactly that suppression; every other finding still fails the check.
# make check also needs python3 with kyber-py 1.2.0 (WFAS v3 tests) and
# uses valgrind if installed.
#
# SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
python3 -I "$here/tools/vendor_check.py" "$here/crates/wfas3-sys"
work="$here/target/wfas3-check"
rm -rf "$work"
mkdir -p "$work/shim"
cp -R "$here/crates/wfas3-sys/wfas-v3" "$work/wfas-v3"
real=$(command -v cppcheck || true)
if [ -n "$real" ]; then
    printf '#!/bin/sh\nexec "%s" --suppress=constParameterPointer:wfas.c:8475 "$@"\n' "$real" > "$work/shim/cppcheck"
    chmod 755 "$work/shim/cppcheck"
fi
cd "$work/wfas-v3"
PATH="$work/shim:$PATH" make check
