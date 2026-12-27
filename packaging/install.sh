#!/bin/sh
# Install Irori for the current user: binaries, desktop entry, icon, URL scheme.
set -eu
if [ "$(uname -s)" != "Linux" ]; then
    echo "Use packaging/package.py for macOS and Windows; see docs/PLATFORMS.md." >&2
    exit 1
fi
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
cargo build --release --manifest-path "$ROOT/Cargo.toml" -p irori -p irori-ext-host
install -Dm755 "$ROOT/target/release/irori" "$PREFIX/bin/irori"
install -Dm755 "$ROOT/target/release/irori-ext-host" "$PREFIX/bin/irori-ext-host"
BNET_HELPER="${IRORI_BNET_GAMELOGIN_BIN:-$ROOT/target/release/irori-bnet-gamelogin.exe}"
if [ -f "$BNET_HELPER" ]; then
    install -Dm644 "$BNET_HELPER" "$PREFIX/libexec/irori/irori-bnet-gamelogin.exe"
fi
# The sign-in window needs WebKitGTK; without it, store logins use the browser.
if cargo build --release --manifest-path "$ROOT/Cargo.toml" -p irori-sign-in; then
    install -Dm755 "$ROOT/target/release/irori-sign-in" "$PREFIX/bin/irori-sign-in"
else
    echo "Skipped the sign-in window (WebKitGTK 4.1 development files missing); logins will use the browser."
fi
install -Dm644 "$ROOT/packaging/app.irori.Irori.desktop" "$PREFIX/share/applications/app.irori.Irori.desktop"
install -Dm644 "$ROOT/packaging/app.irori.Irori.svg" "$PREFIX/share/icons/hicolor/scalable/apps/app.irori.Irori.svg"
rm -f "$PREFIX/share/applications/irori.desktop" "$PREFIX/share/icons/hicolor/scalable/apps/irori.svg"
command -v update-desktop-database >/dev/null && update-desktop-database "$PREFIX/share/applications" || true
command -v xdg-mime >/dev/null && xdg-mime default app.irori.Irori.desktop x-scheme-handler/irori || true
echo "Installed Irori to $PREFIX/bin/irori"
