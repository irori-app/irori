#!/usr/bin/env bash
# Validate packaging/cachyos/PKGBUILD and .nvchecker.toml, optionally build in a
# clean chroot (pkgctl/extra-x86_64-build) or isolated makepkg directory, and
# run namcap on the PKGBUILD and produced .pkg.tar.zst archives.
#
# Usage:
#   bash packaging/cachyos/validate.sh [--lint-only | --makepkg | --chroot]
set -euo pipefail

PKG_DIR=$(cd "$(dirname "$0")" && pwd)
MODE="--lint-only"

for arg in "$@"; do
  case "$arg" in
    --lint-only|--makepkg|--chroot) MODE="$arg" ;;
    -h|--help)
      sed -n '2,8p' "$0"
      exit 0
      ;;
    *)
      echo "error: unknown option: $arg" >&2
      exit 2
      ;;
  esac
done

WORK_BASE="${TMPDIR:-${XDG_CACHE_HOME:-$HOME/.cache}/irori-cachyos-validate}"
mkdir -p "$WORK_BASE"
WORK_DIR=$(mktemp -d "$WORK_BASE/run.XXXXXX")
cleanup() { rm -rf "$WORK_DIR"; }
trap cleanup EXIT

cp "$PKG_DIR/PKGBUILD" "$PKG_DIR/.nvchecker.toml" "$WORK_DIR/"
cd "$WORK_DIR"

echo "==> Checking PKGBUILD flag hygiene"
if grep -qE 'target-cpu=native' PKGBUILD; then
  echo "error: PKGBUILD must not set target-cpu=native" >&2
  exit 1
fi
if grep -qE '^[[:space:]]*(export[[:space:]]+)?(CFLAGS|CXXFLAGS|LDFLAGS|RUSTFLAGS)=' PKGBUILD; then
  echo "error: PKGBUILD must not overwrite distro CFLAGS/CXXFLAGS/LDFLAGS/RUSTFLAGS" >&2
  exit 1
fi

echo "==> Generating and checking .SRCINFO via makepkg --printsrcinfo"
makepkg --printsrcinfo > .SRCINFO
grep -qx 'pkgbase = irori' .SRCINFO
grep -qx 'pkgname = irori' .SRCINFO
grep -qx 'pkgname = irori-sign-in' .SRCINFO
grep -qx 'pkgname = irori-session' .SRCINFO

if command -v nvchecker >/dev/null 2>&1; then
  echo "==> Checking .nvchecker.toml syntax"
  nvchecker --file .nvchecker.toml --logger both || true
else
  echo "note: nvchecker not installed; skipping live version check (install: sudo pacman -S nvchecker)"
fi

if command -v namcap >/dev/null 2>&1; then
  echo "==> Running namcap on PKGBUILD"
  namcap PKGBUILD
else
  echo "warning: namcap not installed (install: sudo pacman -S namcap)" >&2
  if [ "$MODE" = "--lint-only" ]; then
    echo "==> Static PKGBUILD and .SRCINFO checks passed (namcap skipped)"
    exit 0
  fi
fi

if [ "$MODE" = "--lint-only" ]; then
  echo "==> Lint-only checks passed"
  exit 0
fi

if [ "$MODE" = "--chroot" ]; then
  if command -v extra-x86_64-build >/dev/null 2>&1; then
    echo "==> Building in clean chroot via extra-x86_64-build"
    extra-x86_64-build
  elif command -v pkgctl >/dev/null 2>&1; then
    echo "==> Building in clean chroot via pkgctl build"
    pkgctl build
  else
    echo "error: install devtools (sudo pacman -S devtools) for clean chroot builds" >&2
    exit 1
  fi
else
  echo "==> Building source packages via makepkg -s --noconfirm"
  makepkg -s --noconfirm
fi

if ! command -v namcap >/dev/null 2>&1; then
  echo "error: namcap is required to inspect generated packages (sudo pacman -S namcap)" >&2
  exit 1
fi

echo "==> Running namcap on built packages"
for pkg in ./*.pkg.tar.zst; do
  echo "--- $pkg ---"
  namcap "$pkg"
done

echo "==> All CachyOS/AUR checks passed"
