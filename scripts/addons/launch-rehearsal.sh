#!/bin/sh
# Distributed as Testar-Irori.sh beside the two binaries and signed fixtures.
# All writes stay in a disposable profile under the extracted directory.
set -eu
umask 077
base=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd -P)
mode=${1:-galeria}
case "$mode" in
  galeria) stage=08-full; profile=galeria ;;
  1|01) stage=01-initial; profile=piloto ;;
  2|02) stage=02-update; profile=piloto ;;
  3|03) stage=03-reordered; profile=piloto ;;
  4|04) stage=04-permission; profile=piloto ;;
  5|05) stage=05-advisory; profile=piloto ;;
  6|06) stage=06-revoked; profile=piloto ;;
  7|07) stage=07-recovery; profile=piloto ;;
  8|08) stage=08-full; profile=piloto ;;
  9|09) stage=09-rotation; profile=piloto ;;
  offline) stage=offline; profile=piloto ;;
  verificar) stage=08-full; profile=verificacao ;;
  *) echo 'Use ./Testar-Irori.sh [galeria | 1..9 | offline | verificar]' >&2; exit 2 ;;
esac
cd "$base"
if [ ! -x ./irori ] || [ ! -x ./irori-ext-host ] || [ ! -d "catalogo/$stage" ]; then
  echo 'Extraia a pasta completa do arquivo .tar.gz antes de testar.' >&2
  exit 1
fi
if [ "$mode" = verificar ]; then
    mkdir -p "$base/perfis"
    profile=$(mktemp -d "$base/perfis/verificacao.XXXXXXXX")
    export IRORI_HOME="$profile"
    trap 'rm -rf -- "$profile"' EXIT
else
    export IRORI_HOME="$base/perfis/$profile"
fi
export IRORI_REHEARSAL_DIR="$base/catalogo/$stage"
if [ -z "${XAUTHORITY:-}" ] && [ -f "${HOME:-}/.Xauthority" ]; then
  export XAUTHORITY="$HOME/.Xauthority"
fi
export HOME="$IRORI_HOME/usuario"
export XDG_DATA_HOME="$HOME/.local/share" XDG_CONFIG_HOME="$HOME/.config"
export XDG_CACHE_HOME="$HOME/.cache" XDG_STATE_HOME="$HOME/.local/state"
unset APPIMAGE APPDIR APPIMAGE_PORTABLE_HOME APPIMAGE_PORTABLE_CONFIG
mkdir -p "$HOME" "$IRORI_HOME/config"
if [ ! -e "$IRORI_HOME/config/settings.json" ]; then
    printf '%s\n' '{"uiLanguage":"pt_BR","iroriNetworkMode":"offline","iroriCheckForAppUpdates":false,"checkForUpdatesOnStartup":false}' > "$IRORI_HOME/config/settings.json"
fi
if [ "$mode" = verificar ]; then
    sha256sum -c SHA256SUMS
    ./irori --version
    health=$(./irori ext doctor --probe --json)
    printf '%s\n' "$health"
    case "$health" in
        *process_hardening*) printf '%s\n' 'A sandbox do sistema não está ativa. Use apenas os exemplos revisados do kit.' >&2 ;;
    esac
    for chapter in catalogo/0[1-9]-*; do
        printf '%s  ' "${chapter#catalogo/}"
        IRORI_REHEARSAL_DIR="$base/$chapter" ./irori ext catalog-check
    done
    for zip in catalogo/08-full/v1/packages/irori.*.zip; do
        ./irori ext check "$zip" --hub
        ./irori ext test "$zip" --json
    done
    if [ -d exemplos ]; then
        for zip in exemplos/*.irori-ext.zip; do
            [ -e "$zip" ] || continue
            ./irori ext check "$zip" --hub
            ./irori ext test "$zip" --json
        done
    fi
    sha256sum ./irori ./irori-ext-host
    exit 0
fi
printf 'Irori R51 · %s\n' "$stage"
exec ./irori irori://settings/addons
