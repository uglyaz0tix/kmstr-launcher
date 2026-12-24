#!/usr/bin/env bash
# Builds the kamasutra launcher (Tauri v2) on Linux x86_64.
#   ./scripts/build-linux.sh
# Requirements (Debian/Ubuntu):
#   sudo apt install build-essential curl wget file libssl-dev libwebkit2gtk-4.1-dev \
#        libgtk-3-dev librsvg2-dev libayatana-appindicator3-dev patchelf
#   rustup (stable) + cargo
# The resulting binary is copied to dist/linux/kmstr-launcher.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT/src-tauri"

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

echo "[..] cargo build --release"
cargo build --release

OUT="$ROOT/dist/linux"
mkdir -p "$OUT"
cp -f target/release/kmstr-launcher "$OUT/kmstr-launcher"
chmod +x "$OUT/kmstr-launcher"
echo "[ok] $OUT/kmstr-launcher"
