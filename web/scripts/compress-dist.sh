#!/usr/bin/env bash
# Precompress the built SPA's static assets so word0-server can serve a `.br`
# (brotli) or `.gz` sibling via ServeDir's precompressed support — the ~60 MB
# wasm engine goes out as ~10 MB brotli. Originals are kept (clients that send
# no Accept-Encoding, and the hashed filenames, are unchanged).
#
# Run after `vite build` (the `build` script does). Needs the `brotli` and
# `gzip` CLIs; a missing one is skipped with a warning rather than failing.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"   # web/
assets="$here/dist/assets"

if [ ! -d "$assets" ]; then
  echo "compress-dist: $assets not found — run 'vite build' first" >&2
  exit 0
fi

have_br=0; command -v brotli >/dev/null 2>&1 && have_br=1 || echo "compress-dist: brotli not found — skipping .br"
have_gz=0; command -v gzip   >/dev/null 2>&1 && have_gz=1 || echo "compress-dist: gzip not found — skipping .gz"

shopt -s nullglob
for f in "$assets"/*.js "$assets"/*.css "$assets"/*.wasm "$assets"/*.json "$assets"/*.svg; do
  [ "$have_br" = 1 ] && brotli -f -q 11 -o "$f.br" "$f"
  [ "$have_gz" = 1 ] && gzip  -f -9 -k -c "$f" > "$f.gz"
done

echo "compress-dist: done"
du -h "$assets"/*.wasm "$assets"/*.wasm.br "$assets"/*.wasm.gz 2>/dev/null || true
