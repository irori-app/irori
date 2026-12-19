#!/usr/bin/env bash
# Validate packaging/nobara-fedora/irori.spec using spectool, fedpkg, mock
# (against Nobara's or Fedora's current mock .cfg), and rpmlint.
#
# Usage:
#   bash packaging/nobara-fedora/validate.sh [options]
#
# Options:
#   --nobara-release <ver>   Fedora/Nobara major version (default: 44)
#   --arch <arch>            Target architecture (default: uname -m)
#   --mock-cfg <cfg-or-path> Explicit mock root or path to nobara-<ver>-<arch>.cfg
#   --srpm-only              Stop after building and linting the SRPM
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
SPEC_DIR="$ROOT/packaging/nobara-fedora"
SPEC="$SPEC_DIR/irori.spec"

NOBARA_RELEASE="44"
TARGET_ARCH="$(uname -m)"
MOCK_CFG=""
SRPM_ONLY=0

while [ "$#" -gt 0 ]; do
  case "$1" in
    --nobara-release)
      NOBARA_RELEASE="${2:?missing value for --nobara-release}"
      shift 2
      ;;
    --arch)
      TARGET_ARCH="${2:?missing value for --arch}"
      shift 2
      ;;
    --mock-cfg)
      MOCK_CFG="${2:?missing value for --mock-cfg}"
      shift 2
      ;;
    --srpm-only)
      SRPM_ONLY=1
      shift
      ;;
    -h|--help)
      sed -n '2,14p' "$0"
      exit 0
      ;;
    *)
      echo "error: unknown option: $1" >&2
      exit 2
      ;;
  esac
done

missing=()
for tool in spectool rpmlint; do
  command -v "$tool" >/dev/null 2>&1 || missing+=("$tool")
done
if ! command -v fedpkg >/dev/null 2>&1 && ! command -v rpmbuild >/dev/null 2>&1; then
  missing+=("fedpkg (or rpmbuild)")
fi
if [ "$SRPM_ONLY" -eq 0 ] && ! command -v mock >/dev/null 2>&1; then
  missing+=("mock")
fi

if [ "${#missing[@]}" -gt 0 ]; then
  cat >&2 <<EOF
error: missing RPM packaging tools: ${missing[*]}
Install them on Fedora or Nobara:
  sudo dnf install fedpkg mock rpmdevtools rpmlint zstd
  sudo usermod -aG mock "\$USER"
EOF
  exit 1
fi

VERSION=$(awk '/^Version:/ { print $2; exit }' "$SPEC")
WORK_DIR=$(mktemp -d "${TMPDIR:-/tmp}/irori-rpm-validate.XXXXXX")
RESULT_DIR="$WORK_DIR/results"
cleanup() { rm -rf "$WORK_DIR"; }
trap cleanup EXIT

mkdir -p "$WORK_DIR/pkg" "$RESULT_DIR"
cp "$SPEC" "$WORK_DIR/pkg/irori.spec"

echo "==> Linting spec with rpmlint"
rpmlint "$WORK_DIR/pkg/irori.spec" || true

echo "==> Downloading Source0 with spectool"
(
  cd "$WORK_DIR/pkg"
  spectool -g --source 0 irori.spec
)

VENDOR_ARCHIVE="$SPEC_DIR/irori-${VERSION}-vendor.tar.zst"
if [ -f "$VENDOR_ARCHIVE" ]; then
  echo "==> Reusing existing vendor archive: $VENDOR_ARCHIVE"
  cp "$VENDOR_ARCHIVE" "$WORK_DIR/pkg/"
else
  echo "==> Generating offline vendor archive via vendor.sh"
  bash "$SPEC_DIR/vendor.sh" --source-tarball "$WORK_DIR/pkg/irori-${VERSION}.tar.gz" "$WORK_DIR/pkg"
fi

echo "==> Building SRPM"
(
  cd "$WORK_DIR/pkg"
  if command -v fedpkg >/dev/null 2>&1; then
    fedpkg --release "f${NOBARA_RELEASE}" srpm
  else
    rpmbuild -bs --define "_sourcedir $PWD" --define "_srcrpmdir $PWD" irori.spec
  fi
)

SRPM=$(echo "$WORK_DIR"/pkg/irori-"$VERSION"-*.src.rpm)
echo "==> Linting SRPM: $SRPM"
rpmlint "$SRPM" || true

if [ "$SRPM_ONLY" -eq 1 ]; then
  echo "==> SRPM-only validation complete"
  exit 0
fi

if [ -z "$MOCK_CFG" ]; then
  if [ -f "/etc/mock/nobara-${NOBARA_RELEASE}-${TARGET_ARCH}.cfg" ]; then
    MOCK_CFG="nobara-${NOBARA_RELEASE}-${TARGET_ARCH}"
  else
    MOCK_CFG="fedora-${NOBARA_RELEASE}-${TARGET_ARCH}"
    echo "note: nobara-${NOBARA_RELEASE}-${TARGET_ARCH}.cfg not found in /etc/mock; falling back to ${MOCK_CFG}"
    echo "      Pass --mock-cfg /path/to/rpm-sources/mock/nobara-${NOBARA_RELEASE}-${TARGET_ARCH}.cfg to test against Nobara's exact mock config."
  fi
fi

echo "==> Building offline RPMs in mock ($MOCK_CFG)"
mock -r "$MOCK_CFG" --rebuild --resultdir="$RESULT_DIR" "$SRPM"

echo "==> Running rpmlint on generated RPMs"
rpmlint "$RESULT_DIR"/*.rpm

echo "==> All Nobara/Fedora RPM checks passed"
