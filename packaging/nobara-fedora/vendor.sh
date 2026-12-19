#!/usr/bin/env bash
# Generate the offline vendored crates archive (`irori-<version>-vendor.tar.zst`)
# required by packaging/nobara-fedora/irori.spec for offline mock builds.
#
# Usage:
#   bash packaging/nobara-fedora/vendor.sh [output-dir]
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUT_DIR=$(mkdir -p "${1:-$ROOT/packaging/nobara-fedora}" && cd "${1:-$ROOT/packaging/nobara-fedora}" && pwd)

VERSION=$(python3 -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["workspace"]["package"]["version"])' "$ROOT/Cargo.toml")

ARCHIVE="$OUT_DIR/irori-${VERSION}-vendor.tar.zst"
WORK_DIR=$(mktemp -d "${TMPDIR:-/tmp}/irori-rpm-vendor.XXXXXX")
cleanup() { rm -rf "$WORK_DIR"; }
trap cleanup EXIT

echo "==> Vendoring locked Cargo dependencies for Irori ${VERSION}"
mkdir -p "$WORK_DIR/.cargo"
(
  cd "$ROOT"
  cargo vendor --locked "$WORK_DIR/vendor" > "$WORK_DIR/.cargo/config.toml"
)

# Rewrite absolute temporary path emitted by `cargo vendor` to relative `vendor`.
sed -i "s|$WORK_DIR/vendor|vendor|g" "$WORK_DIR/.cargo/config.toml"

echo "==> Archiving vendored crates to $ARCHIVE"
if command -v zstd >/dev/null 2>&1; then
  tar -C "$WORK_DIR" --sort=name --mtime='@0' --owner=0 --group=0 --numeric-owner \
    -cf - vendor .cargo/config.toml | zstd -T0 -19 -o "$ARCHIVE"
else
  echo "error: zstd is required to create $ARCHIVE" >&2
  exit 1
fi

sha256sum "$ARCHIVE"
