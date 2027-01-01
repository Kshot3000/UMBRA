#!/bin/sh
# Builds docs/veil/umbra_veil.wasm, or the file named as the first argument.
# Needs clang, for the WebAssembly build of the blst library.
set -eu
cd "$(dirname "$0")/../veil"
out=${1:-../docs/veil/umbra_veil.wasm}
home=${CARGO_HOME:-$HOME/.cargo}
sysroot=$(rustc --print sysroot)
CC_wasm32_wasip1=clang CFLAGS_wasm32_wasip1=--target=wasm32 \
RUSTFLAGS="--remap-path-prefix=$PWD=. --remap-path-prefix=$home=cargo --remap-path-prefix=$sysroot=rust -C link-arg=--strip-all" \
  cargo build --release --locked --target wasm32-wasip1 -p umbra-veil-web
cp target/wasm32-wasip1/release/umbra_veil_web.wasm "$out"
chmod 644 "$out"
sha256sum "$out"
