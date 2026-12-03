#!/bin/sh
# Build the compiler for the playground: website/rustim.wasm. After this,
# the website directory is the whole site; serve it as static files.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
cargo build --release --locked -p rustim-wasm --target wasm32-unknown-unknown --manifest-path "$root/Cargo.toml"
cat "$root/target/wasm32-unknown-unknown/release/rustim_wasm.wasm" > "$root/website/rustim.wasm"
echo "Built website/rustim.wasm. To try the site: python3 -m http.server -d website"
