#!/usr/bin/env bash
# Prepares the bundled FlareSolverr runtime for Koosuto portable builds.
#
# Usage: scripts/bundle-flaresolverr.sh <linux|windows|all> [engine-dir]
#
# Downloads (and caches + checksum-verifies) the official FlareSolverr v3.5.2
# release for each requested platform and extracts it into:
#   <engine-dir>/flaresolverr-<os>-x86_64
# The target name matches Rust's `flaresolverr-{OS}-{ARCH}` path convention.
#
# Linux also bundles the fully static Xvfb (no-glx) used by FlareSolverr and
# prunes bundled readline/tinfo + NSS/NSPR libraries that conflict with modern
# desktop distributions.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET="${1:-all}"
ENGINE_DIR="${2:-$ROOT_DIR/Koosuto-Portable/data/engine}"

FLARE_VERSION="3.5.2"
FLARE_LINUX_URL="https://github.com/FlareSolverr/FlareSolverr/releases/download/v${FLARE_VERSION}/flaresolverr_linux_x64.tar.gz"
FLARE_LINUX_SHA="84f6df48849b2e1742692841805c4f284118fe4e2798b49d3a78159e89a46a91"
FLARE_WINDOWS_URL="https://github.com/FlareSolverr/FlareSolverr/releases/download/v${FLARE_VERSION}/flaresolverr_windows_x64.zip"
FLARE_WINDOWS_SHA="309abd7c821546325ae6c509b40d969c5e39034be2314d21b3f5e0517feda7a7"
XVFB_URL="https://github.com/shkolnik/xvfb-static/releases/download/v21.1.24-r3/xvfb-static-no-glx-linux-x86_64.tar.gz"
XVFB_SHA="516b48830894fb55e18a96f666a9565b10cf174b9990adff3892f44b78cdaf16"

CACHE_DIR="${KOOSUTO_FLARE_CACHE:-$ROOT_DIR/.cache/flaresolverr}"
mkdir -p "$CACHE_DIR" "$ENGINE_DIR"

download_verified() {
  local url="$1" dest="$2" sha="$3"
  if [ ! -f "$dest" ]; then
    echo "  Downloading $(basename "$dest")..."
    if command -v curl >/dev/null 2>&1; then
      curl -fSL --retry 3 --retry-delay 2 -o "$dest.part" "$url"
    else
      wget -O "$dest.part" "$url"
    fi
    mv "$dest.part" "$dest"
  fi
  if command -v sha256sum >/dev/null 2>&1; then
    echo "$sha  $dest" | sha256sum -c - >/dev/null
  else
    echo "$sha  $dest" | shasum -a 256 -c - >/dev/null
  fi
}

prepare_linux() {
  local dest="$ENGINE_DIR/flaresolverr-linux-x86_64"
  if [ -x "$dest/flaresolverr" ] \
    && [ -x "$dest/xvfb/bin/Xvfb" ] \
    && [ "$(cat "$dest/version.txt" 2>/dev/null || true)" = "$FLARE_VERSION" ] \
    && [ ! -e "$dest/_internal/libreadline.so.8" ] \
    && [ ! -e "$dest/_internal/libtinfo.so.6" ] \
    && [ ! -e "$dest/_internal/libnss3.so" ]; then
    echo "==> FlareSolverr $FLARE_VERSION (linux-x86_64) already prepared at $dest"
    return
  fi

  local archive="$CACHE_DIR/flaresolverr_linux_x64.tar.gz"
  local xvfb="$CACHE_DIR/xvfb-static-no-glx-linux-x86_64.tar.gz"
  download_verified "$FLARE_LINUX_URL" "$archive" "$FLARE_LINUX_SHA"
  download_verified "$XVFB_URL" "$xvfb" "$XVFB_SHA"

  echo "==> Preparing FlareSolverr $FLARE_VERSION + static Xvfb (linux-x86_64)..."
  local tmp
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' RETURN
  tar -xzf "$archive" -C "$tmp"

  rm -rf "$dest"
  mkdir -p "$dest/xvfb"
  cp -a "$tmp/flaresolverr/." "$dest/"
  tar -xzf "$xvfb" -C "$dest/xvfb"

  # PyInstaller bundles old readline/tinfo (break host /bin/sh) and NSS/NSPR
  # copies (mismatch the host's NSS on modern distros). Use host libraries.
  rm -f "$dest/_internal/libreadline.so.8" "$dest/_internal/libtinfo.so.6"
  local lib
  for lib in "$dest/_internal"/libnss*.so* \
             "$dest/_internal"/libnspr*.so* \
             "$dest/_internal"/libsmime*.so* \
             "$dest/_internal"/libplc*.so* \
             "$dest/_internal"/libplds*.so*; do
    [ -e "$lib" ] && rm -f "$lib"
  done

  chmod 755 "$dest/flaresolverr" "$dest/xvfb/bin/Xvfb"
  printf '%s\n' "$FLARE_VERSION" > "$dest/version.txt"
  rm -rf "$tmp"
  trap - RETURN
  echo "    -> $dest ($(du -sh "$dest" | cut -f1))"
}

prepare_windows() {
  local dest="$ENGINE_DIR/flaresolverr-windows-x86_64"
  if [ -f "$dest/flaresolverr.exe" ] \
    && [ "$(cat "$dest/version.txt" 2>/dev/null || true)" = "$FLARE_VERSION" ]; then
    echo "==> FlareSolverr $FLARE_VERSION (windows-x86_64) already prepared at $dest"
    return
  fi

  local archive="$CACHE_DIR/flaresolverr_windows_x64.zip"
  download_verified "$FLARE_WINDOWS_URL" "$archive" "$FLARE_WINDOWS_SHA"

  echo "==> Preparing FlareSolverr $FLARE_VERSION (windows-x86_64)..."
  if ! command -v unzip >/dev/null 2>&1; then
    echo "ERROR: unzip is required to prepare the Windows FlareSolverr bundle." >&2
    exit 1
  fi
  local tmp
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' RETURN
  unzip -q "$archive" -d "$tmp"

  rm -rf "$dest"
  mkdir -p "$dest"
  cp -a "$tmp/flaresolverr/." "$dest/"
  printf '%s\n' "$FLARE_VERSION" > "$dest/version.txt"
  rm -rf "$tmp"
  trap - RETURN
  echo "    -> $dest ($(du -sh "$dest" | cut -f1))"
}

case "$TARGET" in
  linux) prepare_linux ;;
  windows) prepare_windows ;;
  all) prepare_linux; prepare_windows ;;
  *)
    echo "Usage: $0 <linux|windows|all> [engine-dir]" >&2
    exit 1
    ;;
esac
