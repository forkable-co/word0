#!/usr/bin/env bash
# Build the client-side engine (crates/word0-wasm) to a wasm-bindgen package the
# SPA imports. Output lands in web/src/wasm/ (git-ignored build artifact).
#
# Run via `pnpm build:wasm`; `pnpm dev`/`pnpm build` run it first. Requires the
# wasm32-unknown-unknown target and wasm-bindgen CLI. wasm-opt (binaryen) is used
# to shrink the module when present; without it the build still works (larger).
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"   # web/
crate="$here/../crates/word0-wasm"
out="$here/src/wasm"
wasm="$crate/target/wasm32-unknown-unknown/release/word0_wasm.wasm"

echo "building word0-wasm (release, wasm32)…"
( cd "$crate" && cargo build --release --target wasm32-unknown-unknown )

echo "generating bindings → $out"
rm -rf "$out"
wasm-bindgen "$wasm" --out-dir "$out" --target web

# Size optimisation (strip the debug/name + producers sections) is a separate,
# opt-in step so `pnpm dev` stays fast; the production `build` script runs it via
# `optimise-wasm.sh`. Kept out of here deliberately.
echo "done: $(du -h "$out/word0_wasm_bg.wasm" | cut -f1) wasm (unoptimised; run optimise-wasm.sh for release)"
