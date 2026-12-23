#!/bin/bash
# Release build that also runs on older distros (glibc 2.31+). Needs cargo-zigbuild and zig.
set -e
cd "$(dirname "$0")"
cargo test
export RUSTFLAGS="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$PWD=/src"
cargo zigbuild --release --target x86_64-unknown-linux-gnu.2.31
echo "${CARGO_TARGET_DIR:-target}/x86_64-unknown-linux-gnu/release/speaker-tuner"
