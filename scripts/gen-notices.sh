#!/usr/bin/env bash
# Regenerate THIRD-PARTY-NOTICES.txt — the attribution for third-party code
# (incl. the WordCraft engine) compiled into word0's binaries and wasm bundle.
# One-time: cargo install cargo-about --features cli
set -euo pipefail
cd "$(dirname "$0")/.."
cargo about generate about.hbs -o THIRD-PARTY-NOTICES.txt
echo "wrote THIRD-PARTY-NOTICES.txt ($(grep -c '  \* ' THIRD-PARTY-NOTICES.txt) crates)"
