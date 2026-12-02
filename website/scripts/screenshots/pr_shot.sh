#!/usr/bin/env bash
# Capture dark (Irori Night) and light (Irori Day) screenshots of a single
# Irori route on a headless Linux X server using an isolated demo IRORI_HOME.
#
# Usage:
#   website/scripts/screenshots/pr_shot.sh [--preset <name>] <irori-bin> <route> <out-dir> [width] [height]
#
# Presets (--preset <name>):
#   16:9          1920x1080  (standard desktop / TV)       -> 16x9-{dark,light}.png
#   21:9          2560x1080  (ultrawide)                   -> 21x9-{dark,light}.png
#   21:9-qhd      3440x1440  (ultrawide QHD)               -> 21x9-qhd-{dark,light}.png
#   16:10         1280x800   (Steam Deck / handheld)       -> 16x10-{dark,light}.png
#   16:10-laptop  1440x900   (16:10 laptop)                -> 16x10-laptop-{dark,light}.png
#   32:9          5120x1440  (super-ultrawide)             -> 32x9-{dark,light}.png
#   narrow        960x600    (minimum desktop window)      -> narrow-{dark,light}.png
#   half          960x1080   (side-by-side half-screen)    -> half-{dark,light}.png
#   matrix        16:9, 21:9, 16:10, 32:9, narrow, half    -> <slug>-{dark,light}.png
#
# Examples:
#   cargo build --locked --profile quick -p irori
#   website/scripts/screenshots/pr_shot.sh target/quick/irori irori://library /tmp/pr-shots
#   website/scripts/screenshots/pr_shot.sh target/quick/irori irori://game/hero /tmp/pr-shots 1440 900
#   website/scripts/screenshots/pr_shot.sh --preset 21:9 target/quick/irori irori://wine /tmp/pr-shots
#   website/scripts/screenshots/pr_shot.sh --preset matrix target/quick/irori irori://library /tmp/pr-shots

set -euo pipefail

usage() {
  cat <<'EOF'
Usage: website/scripts/screenshots/pr_shot.sh [--preset <name>] <irori-bin> <route> <out-dir> [width] [height]

Capture dark (Irori Night) and light (Irori Day) screenshots of an Irori route
under an isolated demo IRORI_HOME on headless Xvfb.

Options:
  --preset <name>  Viewport preset (cannot be combined with explicit width/height):
                     16:9          1920x1080  (16x9-dark.png, 16x9-light.png)
                     21:9          2560x1080  (21x9-dark.png, 21x9-light.png)
                     21:9-qhd      3440x1440  (21x9-qhd-dark.png, 21x9-qhd-light.png)
                     16:10         1280x800   (16x10-dark.png, 16x10-light.png)
                     16:10-laptop  1440x900   (16x10-laptop-dark.png, 16x10-laptop-light.png)
                     32:9          5120x1440  (32x9-dark.png, 32x9-light.png)
                     narrow        960x600    (narrow-dark.png, narrow-light.png)
                     half          960x1080   (half-dark.png, half-light.png)
                     matrix        16:9, 21:9, 16:10, 32:9, narrow, half
  -h, --help       Show this help text and exit.
EOF
}

PRESET=""
POSITIONAL=()

while [ "$#" -gt 0 ]; do
  case "$1" in
    -h|--help)
      usage
      exit 0
      ;;
    --preset)
      if [ "$#" -lt 2 ] || [ -z "${2:-}" ]; then
        echo "error: --preset requires a preset name (see --help)" >&2
        exit 2
      fi
      PRESET=$2
      shift 2
      ;;
    --preset=*)
      PRESET=${1#--preset=}
      if [ -z "$PRESET" ]; then
        echo "error: --preset requires a preset name (see --help)" >&2
        exit 2
      fi
      shift
      ;;
    --*)
      echo "error: unknown option: $1 (see --help)" >&2
      exit 2
      ;;
    *)
      POSITIONAL+=("$1")
      shift
      ;;
  esac
done

if [ "${#POSITIONAL[@]}" -lt 3 ] || [ "${#POSITIONAL[@]}" -gt 5 ]; then
  usage >&2
  exit 2
fi

if [ -n "$PRESET" ] && [ "${#POSITIONAL[@]}" -gt 3 ]; then
  echo "error: --preset cannot be combined with explicit [width] [height] arguments" >&2
  exit 2
fi

# Each target entry has format "<prefix>:<width>:<height>" (empty prefix writes dark.png / light.png).
TARGETS=()

add_preset() {
  case "$1" in
    16:9)         TARGETS+=("16x9:1920:1080") ;;
    21:9)         TARGETS+=("21x9:2560:1080") ;;
    21:9-qhd)     TARGETS+=("21x9-qhd:3440:1440") ;;
    16:10)        TARGETS+=("16x10:1280:800") ;;
    16:10-laptop) TARGETS+=("16x10-laptop:1440:900") ;;
    32:9)         TARGETS+=("32x9:5120:1440") ;;
    narrow)       TARGETS+=("narrow:960:600") ;;
    half)         TARGETS+=("half:960:1080") ;;
    matrix)
      TARGETS+=(
        "16x9:1920:1080"
        "21x9:2560:1080"
        "16x10:1280:800"
        "32x9:5120:1440"
        "narrow:960:600"
        "half:960:1080"
      )
      ;;
    *)
      echo "error: unknown --preset '$1' (expected: 16:9, 21:9, 21:9-qhd, 16:10, 16:10-laptop, 32:9, narrow, half, matrix)" >&2
      exit 2
      ;;
  esac
}

BIN=${POSITIONAL[0]}
ROUTE=${POSITIONAL[1]}
OUT_DIR=${POSITIONAL[2]}

if [ -n "$PRESET" ]; then
  add_preset "$PRESET"
else
  WIDTH=${POSITIONAL[3]:-1440}
  HEIGHT=${POSITIONAL[4]:-900}
  if ! [[ "$WIDTH" =~ ^[0-9]+$ ]] || ! [[ "$HEIGHT" =~ ^[0-9]+$ ]] || [ "$WIDTH" -lt 320 ] || [ "$HEIGHT" -lt 240 ]; then
    echo "error: width and height must be positive integers (>= 320x240), got '${WIDTH}x${HEIGHT}'" >&2
    exit 2
  fi
  TARGETS+=(":${WIDTH}:${HEIGHT}")
fi

SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
REPO_ROOT=$(cd "$SCRIPT_DIR/../../.." && pwd)
SEED_SCRIPT="$SCRIPT_DIR/seed_demo.py"
COVERS_JSON="$REPO_ROOT/website/src/data/game-covers.json"

if [ ! -x "$BIN" ]; then
  echo "error: Irori binary not found or not executable: $BIN" >&2
  echo "Build it first with: cargo build --locked --profile quick -p irori" >&2
  exit 1
fi

missing=()
for cmd in Xvfb xdotool import python3; do
  if ! command -v "$cmd" >/dev/null 2>&1; then
    missing+=("$cmd")
  fi
done
if [ "${#missing[@]}" -gt 0 ]; then
  echo "error: missing required Linux screenshot tools: ${missing[*]}" >&2
  echo "Install Xvfb, xdotool, and ImageMagick (import), or capture manually with IRORI_HOME." >&2
  exit 1
fi

TMP_ROOT=$(mktemp -d "${TMPDIR:-/tmp}/irori-pr-shot.XXXXXX")
DEMO_HOME="$TMP_ROOT/home"
GAMES_DIR="$TMP_ROOT/games"
LOG_FILE="$TMP_ROOT/irori.log"
XVFB_PID=""
APP_PID=""

stop_xvfb() {
  if [ -n "$XVFB_PID" ]; then
    kill "$XVFB_PID" 2>/dev/null || true
    wait "$XVFB_PID" 2>/dev/null || true
    XVFB_PID=""
  fi
}

cleanup() {
  if [ -n "$APP_PID" ]; then
    kill "$APP_PID" 2>/dev/null || true
    wait "$APP_PID" 2>/dev/null || true
    APP_PID=""
  fi
  stop_xvfb
  rm -rf "$TMP_ROOT"
}
trap cleanup EXIT

mkdir -p "$OUT_DIR" "$DEMO_HOME" "$GAMES_DIR"
python3 "$SEED_SCRIPT" "$COVERS_JSON" "$DEMO_HOME" "$GAMES_DIR" >/dev/null

# Support shorthand `irori://game/hero` and `irori://game/timeline` from seed_demo.py.
case "$ROUTE" in
  irori://game/hero)
    ROUTE="irori://game/$(cat "$DEMO_HOME/.demo-hero")"
    ;;
  irori://game/timeline)
    ROUTE="irori://game/$(cat "$DEMO_HOME/.demo-timeline")"
    ;;
esac

pick_free_display() {
  local disp_num=88
  while [ -e "/tmp/.X${disp_num}-lock" ] || [ -e "/tmp/.X11-unix/X${disp_num}" ]; do
    disp_num=$((disp_num + 1))
  done
  echo ":${disp_num}"
}

patch_theme() {
  local mode=$1
  local w=$2
  local h=$3
  python3 - "$DEMO_HOME/config/settings.json" "$mode" "$w" "$h" <<'PY'
import json, sys
path, mode, w, h = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
with open(path, encoding="utf-8") as fh:
    data = json.load(fh)
data.setdefault("iroriUi", {}).update({
    "theme": mode,
    "themeName": "",
    "bigPictureFullscreen": False,
    "windowWidth": w,
    "windowHeight": h,
    "windowMaximized": False,
})
with open(path, "w", encoding="utf-8") as fh:
    json.dump(data, fh, indent=1)
PY
}

capture_mode() {
  local disp=$1
  local mode=$2
  local prefix=$3
  local w=$4
  local h=$5
  local out_png
  if [ -n "$prefix" ]; then
    out_png="$OUT_DIR/${prefix}-${mode}.png"
  else
    out_png="$OUT_DIR/${mode}.png"
  fi
  patch_theme "$mode" "$w" "$h"

  env -u WAYLAND_DISPLAY DISPLAY="$disp" IRORI_HOME="$DEMO_HOME" IRORI_LOG=warn \
    "$BIN" >"$LOG_FILE" 2>&1 &
  APP_PID=$!

  local wid=""
  for _ in $(seq 60); do
    wid=$(DISPLAY="$disp" xdotool search --onlyvisible --class irori 2>/dev/null | head -n 1 || true)
    if [ -n "$wid" ]; then
      break
    fi
    sleep 0.5
  done

  if [ -z "$wid" ]; then
    echo "error: Irori window did not appear under Xvfb (see log excerpt below):" >&2
    tail -n 30 "$LOG_FILE" >&2 || true
    exit 1
  fi

  DISPLAY="$disp" xdotool windowmove "$wid" 0 0 windowsize "$wid" "$w" "$h"
  sleep 4

  env -u WAYLAND_DISPLAY DISPLAY="$disp" IRORI_HOME="$DEMO_HOME" IRORI_LOG=warn \
    "$BIN" "$ROUTE" >/dev/null 2>&1 || true
  sleep 4

  DISPLAY="$disp" import -window root "$out_png"
  echo "Captured $out_png ($ROUTE, theme=$mode, ${w}x${h})"

  kill "$APP_PID" 2>/dev/null || true
  wait "$APP_PID" 2>/dev/null || true
  APP_PID=""
  sleep 1
}

for entry in "${TARGETS[@]}"; do
  IFS=':' read -r slug target_w target_h <<<"$entry"
  DISP=$(pick_free_display)
  Xvfb "$DISP" -screen 0 "${target_w}x${target_h}x24" -nolisten tcp >/dev/null 2>&1 &
  XVFB_PID=$!
  sleep 1

  capture_mode "$DISP" dark "$slug" "$target_w" "$target_h"
  capture_mode "$DISP" light "$slug" "$target_w" "$target_h"

  stop_xvfb
done
