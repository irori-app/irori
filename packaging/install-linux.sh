#!/bin/sh
# Universal Linux installer for Irori.
#
#   curl -fsSL https://packages.irori.app/install.sh | sh
#   curl -fsSL https://packages.irori.app/install.sh | sh -s -- --user
#
# On mutable distributions (Debian/Ubuntu/Mint/Pop!_OS, Fedora, openSUSE,
# Arch/CachyOS/Manjaro/EndeavourOS), this configures the signed
# packages.irori.app repository idempotently and installs `irori` (plus
# `irori-sign-in` on Arch). On immutable / image-based distributions (SteamOS,
# Bazzite, Fedora Atomic, NixOS) or when `--user` is passed, it installs a
# SHA-256 verified AppImage (falling back to the tarball if FUSE is missing)
# under `$HOME/.local` with desktop integration and built-in self-updates.
set -eu

PACKAGES_URL="${IRORI_PACKAGES_URL:-https://packages.irori.app}"
REPO="${IRORI_REPO:-irori-app/irori}"
GITHUB_API="${IRORI_GITHUB_API:-https://api.github.com}"
GITHUB_DOWNLOAD="${IRORI_GITHUB_DOWNLOAD:-https://github.com}"
GPG_FINGERPRINT="${IRORI_GPG_FINGERPRINT:-6DD7B72703FE3BD5C719F4CE6FE681AB798DF656}"
OS_RELEASE="${IRORI_OS_RELEASE:-/etc/os-release}"
OSTREE_MARKER="${IRORI_OSTREE_MARKER:-/run/ostree-booted}"
PACMAN_CONF="${IRORI_PACMAN_CONF:-/etc/pacman.conf}"
USER_PREFIX="${IRORI_USER_PREFIX:-$HOME/.local}"

MODE="auto"
USER_FORMAT="auto"
PIN_VERSION=""
DRY_RUN=0
UNINSTALL=0
TMP_DIR=""

usage() {
    cat <<'EOF'
Install Irori on Linux.

Usage:
  install.sh [options]

Options:
  --user              Install for the current user under ~/.local (no sudo,
                      built-in in-app updates via AppImage or tarball)
  --system            Install through the distribution's package manager
  --appimage          With --user, require the AppImage format
  --tarball           With --user, install the Linux tarball instead of AppImage
  --version X.Y.Z     Pin a release version (user-space mode only)
  --uninstall         Remove a user-space install (or print package removal command)
  --dry-run           Print planned steps without making changes
  -h, --help          Show this help text
EOF
}

say() {
    printf '%s\n' "$*"
}

warn() {
    printf 'Warning: %s\n' "$*" >&2
}

die() {
    printf 'Error: %s\n' "$*" >&2
    exit 1
}

cleanup() {
    if [ -n "$TMP_DIR" ] && [ -d "$TMP_DIR" ]; then
        rm -rf "$TMP_DIR"
    fi
}
trap cleanup EXIT INT TERM

need_tmp() {
    if [ -z "$TMP_DIR" ]; then
        TMP_DIR=$(mktemp -d "${TMPDIR:-/tmp}/irori-install.XXXXXX")
    fi
}

run_cmd() {
    if [ "$DRY_RUN" -eq 1 ]; then
        printf '[dry-run]'
        for arg in "$@"; do
            printf ' %s' "$arg"
        done
        printf '\n'
        return 0
    fi
    "$@"
}

have_cmd() {
    command -v "$1" >/dev/null 2>&1
}

fetch_to() {
    url=$1
    dest=$2
    if have_cmd curl; then
        curl -fsSL "$url" -o "$dest"
    elif have_cmd wget; then
        wget -qO "$dest" "$url"
    else
        die "Neither curl nor wget is installed. Install curl and try again."
    fi
}

fetch_stdout() {
    url=$1
    if have_cmd curl; then
        curl -fsSL "$url"
    elif have_cmd wget; then
        wget -qO- "$url"
    else
        die "Neither curl nor wget is installed. Install curl and try again."
    fi
}

parse_args() {
    while [ $# -gt 0 ]; do
        case "$1" in
            --user)
                MODE="user"
                ;;
            --system)
                MODE="system"
                ;;
            --appimage)
                MODE="user"
                USER_FORMAT="appimage"
                ;;
            --tarball)
                MODE="user"
                USER_FORMAT="tarball"
                ;;
            --version)
                shift
                [ $# -gt 0 ] || die "--version requires a value (for example 1.4.0)"
                PIN_VERSION=${1#v}
                ;;
            --version=*)
                PIN_VERSION=${1#--version=}
                PIN_VERSION=${PIN_VERSION#v}
                ;;
            --dry-run)
                DRY_RUN=1
                ;;
            --uninstall)
                UNINSTALL=1
                ;;
            -h|--help)
                usage
                exit 0
                ;;
            *)
                die "Unknown option: $1 (run with --help for usage)"
                ;;
        esac
        shift
    done
}

detect_arch() {
    raw="${IRORI_ARCH:-$(uname -m)}"
    case "$raw" in
        x86_64|amd64)
            printf 'x86_64\n'
            ;;
        aarch64|arm64)
            printf 'aarch64\n'
            ;;
        *)
            die "Unsupported Linux architecture: $raw (Irori ships x86_64 and aarch64 builds)."
            ;;
    esac
}

os_release_ids() {
    [ -r "$OS_RELEASE" ] || return 0
    for key in ID ID_LIKE VARIANT_ID; do
        line=$(grep -E "^[[:space:]]*${key}=" "$OS_RELEASE" 2>/dev/null | head -n 1 || true)
        [ -n "$line" ] || continue
        val=${line#*=}
        val=$(printf '%s' "$val" | tr -d "\"'" | tr '[:upper:]' '[:lower:]')
        for token in $val; do
            printf '%s\n' "$token"
        done
    done
}

is_immutable_distro() {
    if [ -e "$OSTREE_MARKER" ]; then
        return 0
    fi
    for id in $(os_release_ids); do
        case "$id" in
            steamos|bazzite|silverblue|kinoite|sericea|onyx|aurora|bluefin|nixos|*-atomic)
                return 0
                ;;
        esac
    done
    return 1
}

detect_pkg_manager() {
    if is_immutable_distro; then
        printf '\n'
        return 0
    fi
    for id in $(os_release_ids); do
        case "$id" in
            arch|manjaro|endeavouros|cachyos|garuda)
                printf 'pacman\n'
                return 0
                ;;
            debian|ubuntu|pop|linuxmint|elementary|zorin)
                printf 'apt\n'
                return 0
                ;;
            fedora|rhel|centos|rocky|almalinux|nobara|ultramarine)
                printf 'dnf\n'
                return 0
                ;;
            opensuse|opensuse-tumbleweed|opensuse-leap|suse)
                printf 'zypper\n'
                return 0
                ;;
        esac
    done
    if have_cmd pacman; then
        printf 'pacman\n'
    elif have_cmd apt-get; then
        printf 'apt\n'
    elif have_cmd dnf; then
        printf 'dnf\n'
    elif have_cmd zypper; then
        printf 'zypper\n'
    else
        printf '\n'
    fi
}

detect_escalator() {
    if [ "$(id -u)" -eq 0 ]; then
        printf 'root\n'
    elif have_cmd sudo; then
        printf 'sudo\n'
    elif have_cmd doas; then
        printf 'doas\n'
    else
        printf '\n'
    fi
}

as_root() {
    esc=$(detect_escalator)
    case "$esc" in
        root)
            run_cmd "$@"
            ;;
        sudo)
            run_cmd sudo "$@"
            ;;
        doas)
            run_cmd doas "$@"
            ;;
        *)
            die "Root privileges are required for system installation (neither sudo nor doas was found). Re-run with --user instead."
            ;;
    esac
}

install_apt() {
    say "Configuring Irori apt repository ($PACKAGES_URL)..."
    if [ "$DRY_RUN" -eq 1 ]; then
        as_root install -Dm644 /tmp/irori.gpg /usr/share/keyrings/irori.gpg
        as_root install -Dm644 /tmp/irori.list /etc/apt/sources.list.d/irori.list
        as_root apt-get update
        as_root apt-get install -y irori
        return 0
    fi
    need_tmp
    fetch_to "$PACKAGES_URL/irori.gpg" "$TMP_DIR/irori.gpg"
    fetch_to "$PACKAGES_URL/irori.list" "$TMP_DIR/irori.list"
    as_root install -Dm644 "$TMP_DIR/irori.gpg" /usr/share/keyrings/irori.gpg
    as_root install -Dm644 "$TMP_DIR/irori.list" /etc/apt/sources.list.d/irori.list
    as_root apt-get update
    as_root apt-get install -y irori
    say "Installed Irori via apt. Updates arrive with 'sudo apt update && sudo apt install irori'."
}

install_dnf() {
    say "Configuring Irori dnf repository ($PACKAGES_URL)..."
    if [ "$DRY_RUN" -eq 1 ]; then
        as_root install -Dm644 /tmp/irori.repo /etc/yum.repos.d/irori.repo
        as_root dnf install -y irori
        return 0
    fi
    need_tmp
    fetch_to "$PACKAGES_URL/irori.repo" "$TMP_DIR/irori.repo"
    as_root install -Dm644 "$TMP_DIR/irori.repo" /etc/yum.repos.d/irori.repo
    as_root dnf install -y irori
    say "Installed Irori via dnf. Updates arrive with 'sudo dnf upgrade irori'."
}

install_zypper() {
    say "Configuring Irori zypper repository ($PACKAGES_URL)..."
    if [ "$DRY_RUN" -eq 1 ]; then
        as_root rpm --import /tmp/irori.asc
        as_root install -Dm644 /tmp/irori.repo /etc/zypp/repos.d/irori.repo
        as_root zypper --non-interactive --gpg-auto-import-keys refresh
        as_root zypper --non-interactive install irori
        return 0
    fi
    need_tmp
    fetch_to "$PACKAGES_URL/irori.asc" "$TMP_DIR/irori.asc"
    fetch_to "$PACKAGES_URL/irori.repo" "$TMP_DIR/irori.repo"
    as_root rpm --import "$TMP_DIR/irori.asc"
    as_root install -Dm644 "$TMP_DIR/irori.repo" /etc/zypp/repos.d/irori.repo
    as_root zypper --non-interactive --gpg-auto-import-keys refresh
    as_root zypper --non-interactive install irori
    say "Installed Irori via zypper. Updates arrive with 'sudo zypper refresh && sudo zypper update irori'."
}

install_pacman() {
    say "Configuring Irori pacman repository ($PACKAGES_URL)..."
    if [ "$DRY_RUN" -eq 1 ]; then
        as_root pacman-key --add /tmp/irori.asc
        as_root pacman-key --lsign-key "$GPG_FINGERPRINT"
        if ! grep -Eq '^[[:space:]]*\[irori\][[:space:]]*$' "$PACMAN_CONF" 2>/dev/null; then
            say "[dry-run] append [irori] repository block to $PACMAN_CONF"
        else
            say "[dry-run] [irori] section already present in $PACMAN_CONF (skipping append)"
        fi
        as_root pacman -Syu --noconfirm --needed irori irori-sign-in
        return 0
    fi
    need_tmp
    if ! pacman-key --list-keys "$GPG_FINGERPRINT" >/dev/null 2>&1; then
        fetch_to "$PACKAGES_URL/irori.asc" "$TMP_DIR/irori.asc"
        as_root pacman-key --add "$TMP_DIR/irori.asc"
        as_root pacman-key --lsign-key "$GPG_FINGERPRINT"
    fi
    if ! grep -Eq '^[[:space:]]*\[irori\][[:space:]]*$' "$PACMAN_CONF" 2>/dev/null; then
        printf '\n[irori]\nServer = %s/arch/$arch\n' "$PACKAGES_URL" > "$TMP_DIR/pacman-snippet"
        as_root sh -c 'cat "$1" >> "$2"' sh "$TMP_DIR/pacman-snippet" "$PACMAN_CONF"
    fi
    as_root pacman -Syu --noconfirm --needed irori irori-sign-in
    say "Installed Irori and irori-sign-in via pacman. Updates arrive with 'sudo pacman -Syu irori'."
}

resolve_latest_version() {
    if [ -n "$PIN_VERSION" ]; then
        printf '%s\n' "$PIN_VERSION"
        return 0
    fi
    body=$(fetch_stdout "$GITHUB_API/repos/$REPO/releases/latest")
    tag=$(printf '%s\n' "$body" | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"v\([0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*\)".*/\1/p' | head -n 1)
    [ -n "$tag" ] || die "Could not determine the latest Irori release version from $GITHUB_API."
    printf '%s\n' "$tag"
}

expected_sha256() {
    sums_file=$1
    asset_name=$2
    awk -v target="$asset_name" '
        {
            file = $2
            sub(/^\*/, "", file)
            if (file == target && length($1) == 64) {
                print tolower($1)
                exit
            }
        }
    ' "$sums_file"
}

compute_sha256() {
    file=$1
    if have_cmd sha256sum; then
        sha256sum "$file" | awk '{print tolower($1)}'
    elif have_cmd shasum; then
        shasum -a 256 "$file" | awk '{print tolower($1)}'
    elif have_cmd openssl; then
        openssl dgst -sha256 "$file" | awk '{print tolower($NF)}'
    else
        die "No SHA-256 verification tool found (install coreutils or openssl)."
    fi
}

verify_asset_sha256() {
    sums_file=$1
    asset_name=$2
    asset_path=$3
    want=$(expected_sha256 "$sums_file" "$asset_name")
    [ -n "$want" ] || die "Release SHA256SUMS does not list $asset_name; aborting installation."
    got=$(compute_sha256 "$asset_path")
    [ "$want" = "$got" ] || die "SHA-256 mismatch for $asset_name (expected $want, got $got)."
}

write_desktop_entry() {
    exec_path=$1
    apps_dir="$USER_PREFIX/share/applications"
    mkdir -p "$apps_dir"
    cat > "$apps_dir/app.irori.Irori.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Irori
GenericName=Game Launcher
Comment=Play your Epic, GOG, Amazon and ZOOM games on Linux
Exec="$exec_path" %u
Icon=app.irori.Irori
Terminal=false
Categories=Game;
Keywords=epic;gog;amazon;zoom;launcher;wine;proton;heroic;
MimeType=x-scheme-handler/irori;application/x-msdownload;application/x-ms-dos-executable;application/vnd.microsoft.portable-executable;application/x-msi;application/x-bat;text/x-ms-regedit;
StartupWMClass=app.irori.Irori
SingleMainWindow=true
Actions=QuickLaunch;BigPicture;Downloads;Settings;

[Desktop Action QuickLaunch]
Name=Quick Launcher
Icon=system-search
Exec="$exec_path" --quick-launch

[Desktop Action BigPicture]
Name=Big Picture
Icon=input-gaming
Exec="$exec_path" --big-picture

[Desktop Action Downloads]
Name=Downloads
Icon=folder-download
Exec="$exec_path" irori://downloads

[Desktop Action Settings]
Name=Settings
Icon=preferences-system
Exec="$exec_path" irori://settings
EOF
    rm -f "$apps_dir/irori.desktop"
    if have_cmd update-desktop-database; then
        update-desktop-database "$apps_dir" >/dev/null 2>&1 || true
    fi
    if have_cmd xdg-mime; then
        xdg-mime default app.irori.Irori.desktop x-scheme-handler/irori >/dev/null 2>&1 || true
    fi
}

install_user_tarball() {
    version=$1
    arch=$2
    sums_file=$3
    suffix=""
    if [ "$arch" = "aarch64" ]; then
        suffix="-arm64"
    fi
    asset="Irori-${version}-linux${suffix}.tar.gz"
    url="$GITHUB_DOWNLOAD/$REPO/releases/download/v${version}/${asset}"
    say "Downloading $asset..."
    fetch_to "$url" "$TMP_DIR/$asset"
    verify_asset_sha256 "$sums_file" "$asset" "$TMP_DIR/$asset"

    mkdir -p "$TMP_DIR/unpacked"
    tar -xzf "$TMP_DIR/$asset" -C "$TMP_DIR/unpacked"
    [ -f "$TMP_DIR/unpacked/Irori/irori" ] || die "The downloaded archive did not contain Irori/irori."
    # Validate the payload before replacing any working installation. Older
    # pinned releases can predate the out-of-process extension runtime.
    case "$version" in
        0.*|1.[0-6].*|1.7.0) ;;
        *) [ -f "$TMP_DIR/unpacked/Irori/irori-ext-host" ] ||
            die "The archive is missing Irori/irori-ext-host. Download the complete Irori package." ;;
    esac

    install_dir="$USER_PREFIX/lib/irori"
    bin_dir="$USER_PREFIX/bin"
    icon_dir="$USER_PREFIX/share/icons/hicolor/scalable/apps"
    mkdir -p "$install_dir" "$bin_dir" "$icon_dir"

    install -m755 "$TMP_DIR/unpacked/Irori/irori" "$install_dir/irori"
    if [ -f "$TMP_DIR/unpacked/Irori/irori-ext-host" ]; then
        install -m755 "$TMP_DIR/unpacked/Irori/irori-ext-host" "$install_dir/irori-ext-host"
        ln -sf "$install_dir/irori-ext-host" "$bin_dir/irori-ext-host"
    fi
    if [ -f "$TMP_DIR/unpacked/Irori/irori-sign-in" ]; then
        install -m755 "$TMP_DIR/unpacked/Irori/irori-sign-in" "$install_dir/irori-sign-in"
        ln -sf "$install_dir/irori-sign-in" "$bin_dir/irori-sign-in"
    fi
    if [ -f "$TMP_DIR/unpacked/Irori/irori-bnet-gamelogin.exe" ]; then
        install -m644 "$TMP_DIR/unpacked/Irori/irori-bnet-gamelogin.exe" "$install_dir/irori-bnet-gamelogin.exe"
    fi
    if [ -f "$TMP_DIR/unpacked/Irori/app.irori.Irori.svg" ]; then
        install -m644 "$TMP_DIR/unpacked/Irori/app.irori.Irori.svg" "$icon_dir/app.irori.Irori.svg"
        rm -f "$icon_dir/irori.svg"
    elif [ -f "$TMP_DIR/unpacked/Irori/irori.svg" ]; then
        install -m644 "$TMP_DIR/unpacked/Irori/irori.svg" "$icon_dir/app.irori.Irori.svg"
        rm -f "$icon_dir/irori.svg"
    fi
    ln -sf "$install_dir/irori" "$bin_dir/irori"
    write_desktop_entry "$install_dir/irori"
    say "Installed Irori $version (tarball) to $install_dir/irori."
    say "Built-in in-app updates are enabled automatically."
}

install_user_appimage() {
    version=$1
    arch=$2
    sums_file=$3
    asset="Irori-${version}-${arch}.AppImage"
    url="$GITHUB_DOWNLOAD/$REPO/releases/download/v${version}/${asset}"
    say "Downloading $asset..."
    fetch_to "$url" "$TMP_DIR/$asset"
    verify_asset_sha256 "$sums_file" "$asset" "$TMP_DIR/$asset"
    chmod 755 "$TMP_DIR/$asset"

    if ! "$TMP_DIR/$asset" --version >/dev/null 2>&1; then
        if [ "$USER_FORMAT" = "appimage" ]; then
            die "The AppImage could not start (FUSE may be missing on this system). Re-run with --tarball instead."
        fi
        warn "AppImage could not start (FUSE may be missing); falling back to the Linux tarball."
        install_user_tarball "$version" "$arch" "$sums_file"
        return 0
    fi

    bin_dir="$USER_PREFIX/bin"
    icon_dir="$USER_PREFIX/share/icons/hicolor/scalable/apps"
    mkdir -p "$bin_dir" "$icon_dir"
    dest="$bin_dir/Irori.AppImage"
    mv -f "$TMP_DIR/$asset" "$dest"
    ln -sf "$dest" "$bin_dir/irori"

    icon_src="usr/share/icons/hicolor/scalable/apps/app.irori.Irori.svg"
    legacy_icon_src="usr/share/icons/hicolor/scalable/apps/irori.svg"
    mkdir -p "$TMP_DIR/extract"
    extracted_icon=""
    for candidate_src in "$icon_src" "$legacy_icon_src"; do
        if (cd "$TMP_DIR/extract" && "$dest" --appimage-extract "$candidate_src" >/dev/null 2>&1); then
            for extract_root in squashfs-root AppDir; do
                if [ -f "$TMP_DIR/extract/$extract_root/$candidate_src" ]; then
                    extracted_icon="$TMP_DIR/extract/$extract_root/$candidate_src"
                    break
                fi
            done
        fi
        [ -n "$extracted_icon" ] && break
    done
    if [ -n "$extracted_icon" ]; then
        install -m644 "$extracted_icon" "$icon_dir/app.irori.Irori.svg"
        rm -f "$icon_dir/irori.svg"
    else
        warn "Could not extract application icon from $dest."
    fi
    write_desktop_entry "$dest"
    say "Installed Irori $version (AppImage) to $dest."
    say "Built-in in-app updates are enabled automatically."
}

install_user() {
    arch=$1
    if [ "$DRY_RUN" -eq 1 ]; then
        target_fmt="$USER_FORMAT"
        [ "$target_fmt" = "auto" ] && target_fmt="appimage (with tarball fallback)"
        say "[dry-run] install user-space Irori ($target_fmt, $arch) under $USER_PREFIX"
        return 0
    fi
    need_tmp
    version=$(resolve_latest_version)
    sums_url="$GITHUB_DOWNLOAD/$REPO/releases/download/v${version}/SHA256SUMS"
    fetch_to "$sums_url" "$TMP_DIR/SHA256SUMS"
    if [ "$USER_FORMAT" = "tarball" ]; then
        install_user_tarball "$version" "$arch" "$TMP_DIR/SHA256SUMS"
    else
        install_user_appimage "$version" "$arch" "$TMP_DIR/SHA256SUMS"
    fi
    case ":${PATH:-}:" in
        *":$USER_PREFIX/bin:"*) ;;
        *)
            say "Note: add $USER_PREFIX/bin to PATH to run 'irori' from a terminal (menu shortcut is ready)."
            ;;
    esac
}

uninstall_irori() {
    removed=0
    for path in \
        "$USER_PREFIX/bin/Irori.AppImage" \
        "$USER_PREFIX/bin/Irori.AppImage.irori-old" \
        "$USER_PREFIX/bin/irori" \
        "$USER_PREFIX/bin/irori-ext-host" \
        "$USER_PREFIX/bin/irori-sign-in" \
        "$USER_PREFIX/libexec/irori/irori-bnet-gamelogin.exe" \
        "$USER_PREFIX/share/applications/app.irori.Irori.desktop" \
        "$USER_PREFIX/share/applications/irori.desktop" \
        "$USER_PREFIX/share/icons/hicolor/scalable/apps/app.irori.Irori.svg" \
        "$USER_PREFIX/share/icons/hicolor/scalable/apps/irori.svg"
    do
        if [ -e "$path" ] || [ -L "$path" ]; then
            run_cmd rm -f "$path"
            removed=1
        fi
    done
    if [ -d "$USER_PREFIX/libexec/irori" ]; then
        run_cmd rmdir "$USER_PREFIX/libexec/irori" 2>/dev/null || true
    fi
    if [ -d "$USER_PREFIX/lib/irori" ]; then
        run_cmd rm -rf "$USER_PREFIX/lib/irori"
        removed=1
    fi
    if [ "$removed" -eq 1 ]; then
        say "Removed user-space Irori installation from $USER_PREFIX (your games and settings were kept)."
    else
        pm=$(detect_pkg_manager)
        case "$pm" in
            pacman) say "No user-space install found. To remove the system package, run: sudo pacman -Rns irori irori-sign-in" ;;
            apt) say "No user-space install found. To remove the system package, run: sudo apt remove irori irori-sign-in" ;;
            dnf) say "No user-space install found. To remove the system package, run: sudo dnf remove irori" ;;
            zypper) say "No user-space install found. To remove the system package, run: sudo zypper remove irori" ;;
            *) say "No user-space Irori installation found under $USER_PREFIX." ;;
        esac
    fi
}

main() {
    [ "$(uname -s)" = "Linux" ] || die "This installer is for Linux only. See https://irori.app/download for macOS and Windows."
    parse_args "$@"
    if [ "$UNINSTALL" -eq 1 ]; then
        uninstall_irori
        exit 0
    fi
    arch=$(detect_arch)
    pm=$(detect_pkg_manager)

    if [ "$MODE" = "auto" ]; then
        if [ -n "$pm" ] && [ -n "$(detect_escalator)" ]; then
            # Arch repository serves x86_64 only; arm64 Arch falls back to user-space.
            if [ "$pm" = "pacman" ] && [ "$arch" != "x86_64" ]; then
                MODE="user"
            else
                MODE="system"
            fi
        else
            MODE="user"
        fi
    fi

    if [ "$MODE" = "user" ]; then
        install_user "$arch"
        exit 0
    fi

    [ -n "$pm" ] || die "No supported system package manager detected (or this is an immutable distro). Re-run with --user."
    case "$pm" in
        apt) install_apt ;;
        dnf) install_dnf ;;
        zypper) install_zypper ;;
        pacman)
            [ "$arch" = "x86_64" ] || die "The Arch pacman repository only serves x86_64. Re-run with --user."
            install_pacman
            ;;
        *)
            die "Unsupported package manager: $pm. Re-run with --user."
            ;;
    esac
}

main "$@"
