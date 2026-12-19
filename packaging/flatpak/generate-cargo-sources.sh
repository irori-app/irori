#!/usr/bin/env bash
# Regenerate packaging/flatpak/cargo-sources.json from Cargo.lock using the
# pinned flatpak-cargo-generator.py commit shared with release.yml and publish.yml.
#
# Usage:
#   bash packaging/flatpak/generate-cargo-sources.sh [output-path]
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUTPUT=${1:-"$ROOT/packaging/flatpak/cargo-sources.json"}
LOCKFILE="$ROOT/Cargo.lock"

GENERATOR_COMMIT="9d86d336a39b9af38b86f114b6ce5820fe260f91"
GENERATOR_URL="https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/${GENERATOR_COMMIT}/cargo/flatpak-cargo-generator.py"
GENERATOR_SHA256="0a2db6be87d75910facef28ab46d4d6460802e8419ab850d0caa6a364d26b380"

CACHE_DIR="${XDG_CACHE_HOME:-$HOME/.cache}/irori-flatpak-cargo-generator"
VENV_DIR="$CACHE_DIR/venv"
GENERATOR_SCRIPT="${FLATPAK_CARGO_GENERATOR:-$CACHE_DIR/flatpak-cargo-generator-${GENERATOR_COMMIT}.py}"

if [ ! -f "$LOCKFILE" ]; then
  echo "error: Cargo.lock not found at $LOCKFILE" >&2
  exit 1
fi

mkdir -p "$CACHE_DIR" "$(dirname "$OUTPUT")"

if [ ! -f "$GENERATOR_SCRIPT" ]; then
  if [ -n "${FLATPAK_CARGO_GENERATOR:-}" ]; then
    echo "error: FLATPAK_CARGO_GENERATOR does not exist: $GENERATOR_SCRIPT" >&2
    exit 1
  fi
  tmp_script=$(mktemp "$CACHE_DIR/flatpak-cargo-generator.XXXXXX.py")
  trap 'rm -f "$tmp_script"' EXIT
  curl -fsSLo "$tmp_script" "$GENERATOR_URL"
  printf '%s  %s\n' "$GENERATOR_SHA256" "$tmp_script" | sha256sum -c - >/dev/null
  mv "$tmp_script" "$GENERATOR_SCRIPT"
  trap - EXIT
fi

if [ ! -x "$VENV_DIR/bin/python" ]; then
  python3 -m venv "$VENV_DIR"
  "$VENV_DIR/bin/pip" install --quiet --upgrade pip
  "$VENV_DIR/bin/pip" install --quiet 'aiohttp>=3.9.5,<4' 'tomlkit>=0.13.3,<1' 'PyYAML>=6.0.2,<7'
fi

"$VENV_DIR/bin/python" "$GENERATOR_SCRIPT" "$LOCKFILE" -o "$OUTPUT"
echo "Wrote $OUTPUT"
