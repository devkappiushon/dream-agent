#!/bin/sh
# Build the example WASM plugin and place it where `dream wasm run` finds it.
set -e
cd "$(dirname "$0")"
cargo build --target wasm32-unknown-unknown --release
cp target/wasm32-unknown-unknown/release/example_wasm.wasm ../example.wasm
echo "built plugins/example.wasm"
