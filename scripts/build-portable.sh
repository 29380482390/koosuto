#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="$ROOT_DIR/target/Koosuto-Portable"
cd "$ROOT_DIR"

mkdir -p "$OUT_DIR/data"

echo "==> [1/3] Building standalone Linux release binary..."
cargo build --locked --release -p koosuto-desktop
cp "$ROOT_DIR/target/release/koosuto-desktop" "$OUT_DIR/koosuto.tmp"
chmod +x "$OUT_DIR/koosuto.tmp"
mv -f "$OUT_DIR/koosuto.tmp" "$OUT_DIR/koosuto"

echo "==> [2/3] Cross-compiling standalone Windows x64 release binary (.exe)..."
if command -v rustup >/dev/null && rustup target list --installed | grep -q "x86_64-pc-windows-gnu" && command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1; then
  cargo build --locked --release -p koosuto-desktop --target x86_64-pc-windows-gnu
  cp "$ROOT_DIR/target/x86_64-pc-windows-gnu/release/koosuto-desktop.exe" "$OUT_DIR/koosuto.exe"
else
  echo "WARNING: Windows cross-compile toolchain not found; skipped koosuto.exe"
fi

echo "==> [3/3] Bundling FlareSolverr + static Xvfb (Linux & Windows x64)..."
"$ROOT_DIR/scripts/bundle-flaresolverr.sh" all "$OUT_DIR/data/engine"

cat > "$OUT_DIR/Launch-Linux.sh" << 'EOF'
#!/usr/bin/env bash
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "$DIR/koosuto" "$@"
EOF
chmod +x "$OUT_DIR/Launch-Linux.sh"

cat > "$OUT_DIR/Launch-Windows.bat" << 'EOF'
@echo off
start "" "%~dp0koosuto.exe" %*
EOF

cat > "$OUT_DIR/Koosuto.desktop" << EOF
[Desktop Entry]
Type=Application
Name=Koosuto
Comment=Portable AniList-First Manga Reader
Exec="$OUT_DIR/koosuto"
Icon=$ROOT_DIR/assets/icons/icon.png
Terminal=false
Categories=Utility;Graphics;Viewer;
EOF
chmod +x "$OUT_DIR/Koosuto.desktop"

echo ""
echo "==> Ready-to-run portable launchers built in: $OUT_DIR"
ls -lh "$OUT_DIR"
du -sh "$OUT_DIR/data/engine"/flaresolverr-* 2>/dev/null || true
