#!/usr/bin/env bash
set -euo pipefail

# Packages clean, shareable Koosuto release artifacts (WITHOUT your personal ./data folder!)
# and generates latest.json with SHA-256 hashes for GitHub Releases or GitHub Pages in-app updates.
#
# Usage:
#   bash scripts/pack-release.sh [release-notes]
#   gh release create v1.0.0 release/* --title "Koosuto v1.0.0"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PORTABLE="$ROOT/target/Koosuto-Portable"
OUT="$ROOT/release"
REPO="${KOOSUTO_GITHUB_REPO:-29380482390/koosuto}"
VERSION="$(python3 -c 'import sys,tomllib; print(tomllib.load(open(sys.argv[1],"rb"))["workspace"]["package"]["version"])' "$ROOT/Cargo.toml")"
NOTES="${1:-Koosuto v${VERSION} portable release for Linux & Windows.}"
PUB_DATE="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

if [[ ! -f "$PORTABLE/koosuto" || ! -f "$PORTABLE/koosuto.exe" ]]; then
  echo "Portable binaries missing in $PORTABLE — running scripts/build-portable.sh first..."
  bash "$ROOT/scripts/build-portable.sh"
fi
test -s "$PORTABLE/koosuto.exe" || { echo "Windows binary missing" >&2; exit 1; }

rm -rf "$OUT"
mkdir -p "$OUT"

echo "==> Packaging clean portable binaries for v${VERSION} (excluding ./data)..."
cp "$PORTABLE/koosuto" "$OUT/koosuto-linux-x86_64"
cp "$PORTABLE/koosuto.exe" "$OUT/koosuto-windows-x86_64.exe"

# Clean friend-ready archives (no ./data folder, no AniList token!)
STAGE_LIN="$OUT/_stage_linux/Koosuto"
STAGE_WIN="$OUT/_stage_win/Koosuto"
mkdir -p "$STAGE_LIN" "$STAGE_WIN"

cp "$PORTABLE/koosuto" "$PORTABLE/Launch-Linux.sh" "$STAGE_LIN/"
chmod +x "$STAGE_LIN/koosuto" "$STAGE_LIN/Launch-Linux.sh"
tar -C "$OUT/_stage_linux" -czf "$OUT/Koosuto-v${VERSION}-linux-x86_64.tar.gz" Koosuto

cp "$PORTABLE/koosuto.exe" "$PORTABLE/Launch-Windows.bat" "$STAGE_WIN/"
if command -v zip >/dev/null 2>&1; then
  (cd "$OUT/_stage_win" && zip -q -r "$OUT/Koosuto-v${VERSION}-windows-x86_64.zip" Koosuto)
else
  python3 - "$OUT/_stage_win" "$OUT/Koosuto-v${VERSION}-windows-x86_64.zip" <<'PY'
import os, sys, zipfile
root, dest = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(dest, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as zf:
    for dirpath, _, filenames in os.walk(root):
        for fn in sorted(filenames):
            full = os.path.join(dirpath, fn)
            zf.write(full, os.path.relpath(full, root))
PY
fi

rm -rf "$OUT/_stage_linux" "$OUT/_stage_win"

SHA_LIN="$(sha256sum "$OUT/koosuto-linux-x86_64" | awk '{print $1}')"
SHA_WIN="$(sha256sum "$OUT/koosuto-windows-x86_64.exe" | awk '{print $1}')"
SIZE_LIN="$(stat -c%s "$OUT/koosuto-linux-x86_64")"
SIZE_WIN="$(stat -c%s "$OUT/koosuto-windows-x86_64.exe")"

BASE_URL="https://github.com/${REPO}/releases/download/v${VERSION}"

cat > "$OUT/latest.json" <<EOF
{
  "version": "${VERSION}",
  "notes": $(python3 -c 'import json,sys; print(json.dumps(sys.argv[1]))' "$NOTES"),
  "pubDate": "${PUB_DATE}",
  "releaseUrl": "https://github.com/${REPO}/releases/tag/v${VERSION}",
  "platforms": {
    "linux-x86_64": {
      "url": "${BASE_URL}/koosuto-linux-x86_64",
      "sha256": "${SHA_LIN}",
      "sizeBytes": ${SIZE_LIN}
    },
    "windows-x86_64": {
      "url": "${BASE_URL}/koosuto-windows-x86_64.exe",
      "sha256": "${SHA_WIN}",
      "sizeBytes": ${SIZE_WIN}
    }
  }
}
EOF

echo ""
echo "==> Clean release artifacts ready in: $OUT"
ls -lh "$OUT"
echo ""
echo "Publish to GitHub Releases with:"
echo "  gh release create v${VERSION} release/* --title \"Koosuto v${VERSION}\" --notes \"${NOTES}\""
