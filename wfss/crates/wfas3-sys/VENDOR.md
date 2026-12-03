# WFAS v3 in wfas3-sys

SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

`wfas-v3/` is WFAS v3, draft 8: its specification (`WFAS_V3_PROTOCOL.md`),
the C core, the command-line client, the tests, the model and the
third-party primitives with their licenses (`NOTICE`): 93 files, no symbolic
link. The library uses it as it is; a change to WFAS v3 is made there, with
its own tests, and then the manifest is written again.

- `WFAS_V3_DRAFT8.sha256` lists every file with its SHA-256. `build.rs` checks
  it at every build (a changed, missing or extra file stops the build), and
  `tools/vendor_check.py` checks it without cargo.
- `build.rs` compiles `wfas.c`, `wfas_tp.c`, `wfas_tp_mlkem.c` and the HACL*
  sources with the options of the WFAS v3 `Makefile`, with one difference:
  `-fPIC` instead of `-fPIE`, so the static library can also go into a shared
  object (Android). No option comes from the environment except the compiler
  and the archiver (`CC`, `AR`, or `TARGET_CC`, `TARGET_AR`).
- `csrc/wfss_sys_layout.c` has no code: tables of sizes, alignments, offsets
  and constants of `wfas.h`, which `selftest()` compares with the Rust
  mirrors before the library is used.
- `tools/check_wfas3.sh` runs `make check` of WFAS v3 on a scratch copy under
  `target/`. cppcheck 2.13 reports one style finding, wfas.c:8475
  (`constParameterPointer`); that one finding, by identifier, file and line,
  is the only one accepted.
