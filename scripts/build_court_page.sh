#!/bin/sh
# Builds docs/court/umbra_court.wasm, or the file named as the first argument.
# The same toolchain gives the same bytes wherever it runs.
set -eu
cd "$(dirname "$0")/.."
out=${1:-docs/court/umbra_court.wasm}
home=${CARGO_HOME:-$HOME/.cargo}
sysroot=$(rustc --print sysroot)
RUSTFLAGS="--remap-path-prefix=$PWD=. --remap-path-prefix=$home=cargo --remap-path-prefix=$sysroot=rust -C link-arg=--strip-all" \
  cargo build --release --locked --target wasm32-unknown-unknown -p umbra-court-web
cp target/wasm32-unknown-unknown/release/umbra_court_web.wasm "$out"
chmod 644 "$out"
sha256sum "$out"
