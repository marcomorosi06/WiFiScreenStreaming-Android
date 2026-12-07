#!/usr/bin/env bash
# Installs the pinned Rust toolchain with the two Android targets, for the
# release build (.github/workflows/release.yml) and for IzzyOnDroid's
# reproducible build (.github/izzyondroid/): the same compiler in both, or the
# two APKs differ.
#
# rustup-init is downloaded from static.rust-lang.org and checked against the
# SHA-256 below; rustup then checks every component it downloads against the
# signed manifest of the channel. Installs into $CARGO_HOME and $RUSTUP_HOME
# (by default ~/.cargo and ~/.rustup), never system-wide.
#
# To move to another rustup: set RUSTUP_VERSION, and RUSTUP_INIT_SHA256 to the
# content of
#   https://static.rust-lang.org/rustup/archive/<version>/x86_64-unknown-linux-gnu/rustup-init.sha256
# compared with a second source (the rustup release notes, or the hash of a
# rustup-init you already trust).

set -euo pipefail

RUST_VERSION=1.97.0
RUSTUP_VERSION=1.28.2
RUSTUP_INIT_SHA256="20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c"
TARGETS=aarch64-linux-android,x86_64-linux-android

die() { echo "error: $*" >&2; exit 1; }

[[ -n "$RUSTUP_INIT_SHA256" ]] || die "RUSTUP_INIT_SHA256 is not set in scripts/install-rust.sh (see its header)"
[[ "$(uname -s)-$(uname -m)" == "Linux-x86_64" ]] || die "only for Linux x86-64 (the release builders)"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
url="https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/x86_64-unknown-linux-gnu/rustup-init"
if command -v curl > /dev/null; then
    curl --proto '=https' --tlsv1.2 -fsSL -o "$work/rustup-init" -- "$url"
else
    wget -q --https-only -O "$work/rustup-init" -- "$url"
fi
sha256sum -c <<< "$RUSTUP_INIT_SHA256  $work/rustup-init"
chmod +x "$work/rustup-init"
"$work/rustup-init" -y --no-modify-path --profile minimal --default-toolchain "$RUST_VERSION" --target "$TARGETS"
"${CARGO_HOME:-$HOME/.cargo}/bin/rustc" --version
