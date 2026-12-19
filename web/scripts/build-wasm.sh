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

if command -v wasm-opt >/dev/null 2>&1; then
  echo "optimising with wasm-opt…"
  wasm-opt -Oz "$out/word0_wasm_bg.wasm" -o "$out/word0_wasm_bg.wasm"
else
  echo "wasm-opt not found — skipping size optimisation (install binaryen to shrink the bundle)"
fi

echo "done: $(du -h "$out/word0_wasm_bg.wasm" | cut -f1) wasm"
