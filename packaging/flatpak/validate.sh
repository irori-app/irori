#!/usr/bin/env bash
# Validate Irori's desktop entry, AppStream metadata, Flatpak manifest, and
# offline Flathub build locally using org.flatpak.Builder and flatpak-builder-lint.
#
# Usage:
#   bash packaging/flatpak/validate.sh [--lint-only] [--keep-cargo-sources]
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
MANIFEST="$ROOT/packaging/flatpak/app.irori.Irori.yml"
DESKTOP="$ROOT/packaging/app.irori.Irori.desktop"
METAINFO="$ROOT/packaging/linux/app.irori.Irori.metainfo.xml"
CARGO_SOURCES="$ROOT/packaging/flatpak/cargo-sources.json"

LINT_ONLY=0
KEEP_CARGO_SOURCES=0

for arg in "$@"; do
  case "$arg" in
    --lint-only) LINT_ONLY=1 ;;
    --keep-cargo-sources) KEEP_CARGO_SOURCES=1 ;;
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

echo "==> Validating desktop entry"
if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "$DESKTOP"
else
  echo "warning: desktop-file-validate not installed; skipping local desktop check" >&2
fi

echo "==> Validating AppStream metadata"
if command -v appstreamcli >/dev/null 2>&1; then
  appstreamcli validate --pedantic --explain "$METAINFO"
else
  echo "warning: appstreamcli not installed; skipping local appstreamcli check" >&2
fi

if ! command -v flatpak >/dev/null 2>&1; then
  echo "error: flatpak is not installed." >&2
  exit 1
fi

if ! flatpak info org.flatpak.Builder >/dev/null 2>&1; then
  cat >&2 <<'EOF'
error: org.flatpak.Builder is not installed.
Install it from Flathub and re-run this script:
  flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
  flatpak install --user flathub org.flatpak.Builder
EOF
  exit 1
fi

CREATED_CARGO_SOURCES=0
WORK_DIR=""
cleanup() {
  if [ "$CREATED_CARGO_SOURCES" -eq 1 ] && [ "$KEEP_CARGO_SOURCES" -eq 0 ]; then
    rm -f "$CARGO_SOURCES"
  fi
  if [ -n "$WORK_DIR" ] && [ -d "$WORK_DIR" ]; then
    rm -rf "$WORK_DIR"
  fi
}
trap cleanup EXIT

if [ ! -f "$CARGO_SOURCES" ]; then
  echo "==> Generating cargo-sources.json from Cargo.lock"
  bash "$ROOT/packaging/flatpak/generate-cargo-sources.sh" "$CARGO_SOURCES"
  CREATED_CARGO_SOURCES=1
fi

echo "==> Running flatpak-builder-lint (appstream)"
flatpak run --command=flatpak-builder-lint org.flatpak.Builder appstream "$METAINFO"

echo "==> Running flatpak-builder-lint (manifest)"
flatpak run --command=flatpak-builder-lint org.flatpak.Builder manifest "$MANIFEST"

if [ "$LINT_ONLY" -eq 1 ]; then
  echo "==> Lint-only checks completed"
  exit 0
fi

WORK_BASE="${TMPDIR:-${XDG_CACHE_HOME:-$HOME/.cache}/irori-flatpak-validate}"
mkdir -p "$WORK_BASE"
WORK_DIR=$(mktemp -d "$WORK_BASE/run.XXXXXX")
STAGE_DIR="$WORK_DIR/stage"
REPO_DIR="$WORK_DIR/repo"

# org.flatpak.Builder --sandbox forbids `path: ../..` escaping the manifest
# directory, so stage the checkout alongside the manifest with `path: .`.
mkdir -p "$STAGE_DIR"
tar -C "$ROOT" \
  --exclude=.git \
  --exclude=target \
  --exclude=dist \
  --exclude=website \
  --exclude=packaging/flatpak/cargo-sources.json \
  -cf - . | tar -C "$STAGE_DIR" -xf -
sed 's|^[[:space:]]*path: \.\./\.\.$|        path: .|' "$MANIFEST" > "$STAGE_DIR/app.irori.Irori.yml"
cp "$CARGO_SOURCES" "$STAGE_DIR/cargo-sources.json"

echo "==> Running offline Flatpak build via flathub-build (org.flatpak.Builder)"
(
  cd "$WORK_DIR"
  flatpak run --filesystem="$WORK_DIR" --command=flathub-build org.flatpak.Builder \
    "$STAGE_DIR/app.irori.Irori.yml"
)

echo "==> Running flatpak-builder-lint (repo)"
flatpak run --filesystem="$WORK_DIR" --command=flatpak-builder-lint org.flatpak.Builder repo "$REPO_DIR"

echo "==> All Flathub checks passed"
