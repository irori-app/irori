#!/bin/sh
# Distributed as Testar-Irori.sh beside the two binaries and signed fixtures.
# All writes stay in a disposable profile under the extracted directory.
set -eu
umask 077
base=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd -P)
mode=${1:-galeria}
case "$mode" in
  demo) stage=08-full; profile=demo ;;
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
  *) echo 'Use ./Testar-Irori.sh [galeria | demo | 1..9 | offline | verificar]' >&2; exit 2 ;;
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
if [ "$mode" = demo ]; then
    if [ -L "$base/perfis" ] || [ -L "$IRORI_HOME" ]; then
        echo 'A demonstração precisa de uma pasta de perfis local.' >&2
        exit 1
    fi
    if [ ! -e "$IRORI_HOME" ]; then
        if [ ! -f "$base/demo/r53-demo" ] || [ ! -f "$base/demo/config/settings.json" ] ||
           [ ! -f "$base/demo/config/stores/sideload/library.json" ] ||
           [ ! -f "$base/demo/cache/stores/gog/library.json" ] ||
           [ -n "$(find "$base/demo" -type l -print -quit)" ]; then
            echo 'Faltam os dados de demonstração. Extraia o kit completo.' >&2
            exit 1
        fi
        mkdir -p "$base/perfis"
        # Stage a private copy. Never replace a profile, even on concurrent starts.
        draft=$(mktemp -d "$base/perfis/.demo.XXXXXXXX")
        trap 'rm -rf -- "$draft"' EXIT
        cp -R "$base/demo/." "$draft/"
        mv -Tn -- "$draft" "$IRORI_HOME"
        if [ -e "$draft" ]; then
            echo 'Outra janela já preparou a demonstração.' >&2
            exit 1
        fi
        trap - EXIT
    fi
    if [ ! -f "$IRORI_HOME/r53-demo" ] || [ ! -f "$IRORI_HOME/config/settings.json" ] ||
       [ -L "$IRORI_HOME/config" ] || [ -L "$IRORI_HOME/usuario" ]; then
        echo 'A pasta perfis/demo já existe e foi preservada. Extraia o kit em outra pasta.' >&2
        exit 1
    fi
    echo 'Demonstração local com jogos fictícios. Nenhum jogo pode ser iniciado.'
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
    # Run only paths from the kit inventory, never a ZIP added after extraction.
    while read -r digest zip; do
        case "$zip" in
            ./catalogo/08-full/v1/packages/irori.*.irori-ext.zip|./exemplos/*.irori-ext.zip)
                [ -f "$zip" ] && [ ! -L "$zip" ] || exit 1
                printf '%s  %s\n' "$digest" "$zip" | sha256sum --check --status
                ./irori ext check "$zip" --hub
                ./irori ext test "$zip" --json
                ;;
        esac
    done < SHA256SUMS
    sha256sum ./irori ./irori-ext-host
    exit 0
fi
printf 'Irori R53 · %s\n' "$stage"
exec ./irori irori://settings/addons
