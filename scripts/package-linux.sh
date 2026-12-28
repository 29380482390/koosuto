#!/usr/bin/env bash
set -euo pipefail

# Builds a portable Linux tarball & AppImage for Koosuto.
# Portable mode automatically uses ./data next to the binary or AppImage.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

echo "==> Building Koosuto frontend + Tauri Linux release..."
npm run tauri -- build --bundles appimage

DIST_DIR="$ROOT_DIR/release/koosuto-linux-portable"
rm -rf "$DIST_DIR"
mkdir -p "$DIST_DIR/data"

cp "$ROOT_DIR/src-tauri/target/release/koosuto" "$DIST_DIR/koosuto"
chmod +x "$DIST_DIR/koosuto"

echo "==> Bundling FlareSolverr + static Xvfb (Linux x64)..."
"$ROOT_DIR/scripts/bundle-flaresolverr.sh" linux "$DIST_DIR/data/engine"

TARBALL="$ROOT_DIR/release/koosuto-linux-x64-portable.tar.gz"
tar -C "$ROOT_DIR/release" -czf "$TARBALL" "koosuto-linux-portable"

echo "==> Portable tarball created: $TARBALL"
echo "==> AppImage(s) in: $ROOT_DIR/src-tauri/target/release/bundle/appimage/"
