#!/usr/bin/env bash
set -euo pipefail

# Builds a portable Linux tarball for Koosuto.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> Building Koosuto Linux release..."
cargo build --locked --release -p koosuto-desktop

DIST_DIR="$ROOT_DIR/release/koosuto-linux-portable"
rm -rf "$DIST_DIR"
mkdir -p "$DIST_DIR/data"

cp "$ROOT_DIR/target/release/koosuto-desktop" "$DIST_DIR/koosuto"
chmod +x "$DIST_DIR/koosuto"

echo "==> Bundling FlareSolverr + static Xvfb (Linux x64)..."
"$ROOT_DIR/scripts/bundle-flaresolverr.sh" linux "$DIST_DIR/data/engine"

TARBALL="$ROOT_DIR/release/koosuto-linux-x64-portable.tar.gz"
tar -C "$ROOT_DIR/release" -czf "$TARBALL" "koosuto-linux-portable"

echo "==> Portable tarball created: $TARBALL"
