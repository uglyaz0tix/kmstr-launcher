#!/usr/bin/env bash
# Builds the kamasutra launcher (Tauri v2) on macOS (Intel or Apple Silicon).
#   ./scripts/build-macos.sh
# Requirements: Xcode command line tools (xcode-select --install) + Rust (rustup).
# The resulting binary is copied to dist/macos/kmstr-launcher.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT/src-tauri"

if [ "$(uname -s)" != "Darwin" ]; then
    echo "[FAIL] this script builds on macOS only" >&2
    exit 1
fi
if ! command -v cargo >/dev/null 2>&1; then
    echo "[FAIL] cargo not found: install Rust (https://rustup.rs)" >&2
    exit 1
fi
for f in vendor/kmstr-patcher.jar vendor/kmstr-payload.jar; do
    if [ ! -f "$f" ]; then
        echo "[FAIL] missing src-tauri/$f (run scripts/build-vendor.ps1 on the client/Windows side)" >&2
        exit 1
    fi
done

echo "[..] cargo build --release ($(uname -m))"
cargo build --release

OUT="$ROOT/dist/macos"
mkdir -p "$OUT"
cp -f target/release/kmstr-launcher "$OUT/kmstr-launcher"
chmod +x "$OUT/kmstr-launcher"
echo "[ok] $OUT/kmstr-launcher"
