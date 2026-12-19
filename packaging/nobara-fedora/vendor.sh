#!/usr/bin/env bash
# Generate the offline vendored crates archive (`irori-<version>-vendor.tar.zst`)
# required by packaging/nobara-fedora/irori.spec for offline mock builds.
#
# Usage:
#   bash packaging/nobara-fedora/vendor.sh [--source-tarball <path>] [output-dir]
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
SOURCE_TARBALL=""
OUT_ARG=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --source-tarball)
      SOURCE_TARBALL="${2:?missing value for --source-tarball}"
      shift 2
      ;;
    -h|--help)
      sed -n '2,6p' "$0"
      exit 0
      ;;
    *)
      OUT_ARG="$1"
      shift
      ;;
  esac
done

OUT_DIR=$(mkdir -p "${OUT_ARG:-$ROOT/packaging/nobara-fedora}" && cd "${OUT_ARG:-$ROOT/packaging/nobara-fedora}" && pwd)

WORK_DIR=$(mktemp -d "${TMPDIR:-/tmp}/irori-rpm-vendor.XXXXXX")
cleanup() { rm -rf "$WORK_DIR"; }
trap cleanup EXIT

SRC_ROOT="$ROOT"
if [ -n "$SOURCE_TARBALL" ]; then
  mkdir -p "$WORK_DIR/src"
  tar -xf "$SOURCE_TARBALL" -C "$WORK_DIR/src"
  SRC_ROOT=$(find "$WORK_DIR/src" -mindepth 1 -maxdepth 1 -type d | head -n 1)
  if [ -z "$SRC_ROOT" ] || [ ! -f "$SRC_ROOT/Cargo.toml" ]; then
    echo "error: could not locate Cargo.toml inside $SOURCE_TARBALL" >&2
    exit 1
  fi
fi

VERSION=$(python3 -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["workspace"]["package"]["version"])' "$SRC_ROOT/Cargo.toml")
ARCHIVE="$OUT_DIR/irori-${VERSION}-vendor.tar.zst"

echo "==> Vendoring locked Cargo dependencies for Irori ${VERSION}"
mkdir -p "$WORK_DIR/.cargo"
(
  cd "$SRC_ROOT"
  cargo vendor --locked "$WORK_DIR/vendor" > "$WORK_DIR/.cargo/config.toml"
)

# Rewrite absolute temporary path emitted by `cargo vendor` to relative `vendor`.
sed -i "s|$WORK_DIR/vendor|vendor|g" "$WORK_DIR/.cargo/config.toml"

# Clear executable bits on vendored .rs files so RPM brp-mangle-shebangs never
# misreads `#![...]` attributes in debugsource as broken Unix shebangs.
find "$WORK_DIR/vendor" -type f -name '*.rs' -exec chmod a-x {} +

echo "==> Archiving vendored crates to $ARCHIVE"
if command -v zstd >/dev/null 2>&1; then
  tar -C "$WORK_DIR" --sort=name --mtime='@0' --owner=0 --group=0 --numeric-owner \
    -cf - vendor .cargo/config.toml | zstd -f -T0 -19 -o "$ARCHIVE"
else
  echo "error: zstd is required to create $ARCHIVE" >&2
  exit 1
fi

sha256sum "$ARCHIVE"
