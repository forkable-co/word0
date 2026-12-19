#!/usr/bin/env bash
# Shrink the built wasm for release: strip the name/debug and producers sections
# (debug-only; ~9 MB of the ~63 MB raw module, which speeds browser compile and
# instantiation and trims the brotli a little). Run after build-wasm.sh and before
# `vite build`, so the optimised module is what gets hashed into dist/.
#
# Uses wasm-opt from the `binaryen` devDependency (node_modules/.bin), falling
# back to a wasm-opt on PATH. A heavier `-Oz` is intentionally NOT used: rustc
# already builds at opt-level 3, so its extra over-the-wire win is marginal while
# the JS build of binaryen is very slow on a module this size.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"   # web/
wasm="$here/src/wasm/word0_wasm_bg.wasm"

if [ ! -f "$wasm" ]; then
  echo "optimise-wasm: $wasm not found — run build-wasm.sh first" >&2
  exit 1
fi

opt="$here/node_modules/.bin/wasm-opt"
[ -x "$opt" ] || opt="$(command -v wasm-opt || true)"
if [ -z "$opt" ]; then
  echo "optimise-wasm: wasm-opt not found (install the 'binaryen' devDependency) — skipping" >&2
  exit 0
fi

before=$(wc -c < "$wasm")
"$opt" --strip-debug --strip-producers "$wasm" -o "$wasm"
after=$(wc -c < "$wasm")
awk -v b="$before" -v a="$after" 'BEGIN{printf "optimise-wasm: %.1f MB -> %.1f MB raw\n", b/1048576, a/1048576}'
