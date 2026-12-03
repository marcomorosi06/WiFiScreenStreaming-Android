# WFSS

SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

WFSS shares the screen of a computer with paired devices on the same local
network, and WFSS-control lets a paired device control it, on top of the
pairs and keys of WFAS v3. This repository holds the specification and a
reference implementation of the protocol: a Rust library without I/O
(sans-IO), as the WFAS v3 C library is for WFAS v3.

**Status: experimental, not for release.** Section 0.3 of the
specification lists what a release needs; it is not met yet.

## Layout

- `spec/WFSS_PROTOCOL.md`: the specification of WFSS and WFSS-control.
- `vectors/WFSS_VECTORS.txt`: its test vectors (section 41), from one pair
  to its archive, with every random draw.
- `crates/wfas3-sys`: WFAS v3 draft 8 (`wfas-v3/`: its specification, the
  C library, its tests and its third-party primitives) and the boundary to
  it. The only crate with `unsafe`.
- `crates/wfss-wire`: every format of WFSS, byte by byte: the handshake
  messages, the chain and pair records, the archive, the records of the
  control channel, the media datagrams, the checks of a video frame before
  the decoder, the commands of WFSS-control, the key codes and the classes
  of the characters of TEXT. `no_std`, no `unsafe`.
- `crates/wfss-core`: the protocol core, sans-IO, no `unsafe`: the Noise
  handshake, the keys, the entry of T and the machine of R on a chain, the
  control channel on either side, the media machines of R and of T with the
  multicast group, WFSS-control on either side, and the writer of the
  archive as logic. The application gives it the instants and the bytes and
  carries out the actions it returns.
- `fuzz/`: the fuzz targets (cargo-fuzz), a workspace of its own, never in
  a build of the library.
- `tools/`: the checks (`check.sh` runs them all).
- `THIRD_PARTY_NOTICES.md`: the third-party components and their licenses.
- `supply-chain/` and `fuzz/supply-chain/`: the cargo-vet stores. cargo-vet
  writes these files and removes any comment, so they carry no SPDX line;
  they are under the project license, like every other file here.

## Building and checking

`tools/check.sh` runs every check: the pinned files of WFAS v3, the rules
of the sources, the Unicode tables, the constants of the code against the
appendices of the specification, rustfmt, clippy (pedantic, warnings as
errors), the tests in debug and in release, the test vectors, the Kani
harnesses as randomized tests, the documentation, cargo-deny and cargo-vet,
`make check` of WFAS v3 and a short run of every fuzz target.
`tools/check.sh --quick` leaves out the last two.

It needs cargo and rustc 1.97 or later with clippy and rustfmt, gcc and
clang, and python3; cargo-deny and cargo-vet for the dependency checks; for
`make check` of WFAS v3 also cppcheck, kyber-py 1.2.0 and, if installed,
valgrind; cargo-fuzz 0.13.2 for the fuzz runs. A missing optional tool is
skipped with a message.

The Kani proofs (`src/proofs.rs` of `wfss-wire` and `wfss-core`, under
`cfg(kani)`) run with `cargo kani -p wfss-wire` and `cargo kani -p
wfss-core`, which need Kani and its nightly toolchain;
`tools/kani_shim.py` runs the same harnesses as randomized tests, which is
not a proof.

## License

Copyright (c) 2026 Marco Morosi. MIT License, file `LICENSE`. WFAS v3 has
the same author and license; its third-party primitives keep their own
licenses, listed in `THIRD_PARTY_NOTICES.md`.
