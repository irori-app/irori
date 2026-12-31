# Source-built RPM specification for Nobara Linux (Nobara-Project/rpm-sources)
# and Fedora Copr, compatible with fedpkg and offline mock chroots.
#
# Vendoring vs Fedora official unbundling:
# - This spec uses a locked `cargo vendor` archive (Source1, created by
#   `packaging/nobara-fedora/vendor.sh`) so `mock` builds completely offline
#   without `--enable-network`.
# - Why vendored for Nobara and Copr: Irori resolves ~600+ crates including
#   GPUI (`gpui-pre*`, `gpui-kit`) and 8 local `[patch.crates-io]` forks
#   (`gpui-pre`, `gpui-pre-linux`, `gpui-pre-wgpu`, `gpui-pre-windows`,
#   `gilrs`, `gilrs-core`, `zed-xim`, `xim-ctext`) plus bundled C crates
#   (`rusqlite`, `libmimalloc-sys`, `zstd-sys`, `xz2`).
# - Fedora official repositories enforce strict unbundling (`rust2rpm`) and do
#   not accept vendored tarballs without an approved FESCo exception; submitting
#   directly to Fedora official repos would require packaging and maintaining
#   hundreds of missing `rust-*` packages and unbundling those C libraries.

Name:           irori
Version:        1.7.1
Release:        1%{?dist}
Summary:        Every game you own, around one fire

# First-party code is GPL-3.0-or-later; bundled Cargo crates are statically
# linked (see THIRD-PARTY-NOTICES.md and Cargo.lock for full crate licenses).
License:        GPL-3.0-or-later
URL:            https://irori.app
Source0:        https://github.com/irori-app/irori/archive/refs/tags/v%{version}/irori-%{version}.tar.gz
# Generated reproducibly with: bash packaging/nobara-fedora/vendor.sh
Source1:        irori-%{version}-vendor.tar.zst

ExclusiveArch:  x86_64 aarch64

BuildRequires:  cargo >= 1.95
BuildRequires:  rust >= 1.95
BuildRequires:  gcc
BuildRequires:  pkgconf-pkg-config
BuildRequires:  zstd
BuildRequires:  pkgconfig(fontconfig)
BuildRequires:  pkgconfig(freetype2)
BuildRequires:  pkgconfig(gtk+-3.0)
BuildRequires:  pkgconfig(libudev)
BuildRequires:  pkgconfig(wayland-client)
BuildRequires:  pkgconfig(webkit2gtk-4.1)
BuildRequires:  pkgconfig(xcb)
BuildRequires:  pkgconfig(xkbcommon)
BuildRequires:  pkgconfig(xkbcommon-x11)
BuildRequires:  desktop-file-utils
BuildRequires:  appstream

# Runtime dlopen and icon-theme dependencies not captured by ELF DT_NEEDED.
# Use the SONAME provide for libwayland-client so rpmlint accepts it.
Requires:       hicolor-icon-theme
Requires:       libwayland-client.so.0()(64bit)
Requires:       vulkan-loader

# Keep WebKitGTK optional: Irori falls back to the system browser when
# irori-sign-in is not installed. aria2 powers opt-in BitTorrent downloads.
Recommends:     irori-sign-in = %{version}-%{release}
Recommends:     aria2
Suggests:       irori-session = %{version}-%{release}
Suggests:       wine
Suggests:       umu-launcher
Suggests:       gamemode
Suggests:       mangohud

%description
Irori is a native, GPU-rendered game launcher written in Rust (GPUI). It
gathers Epic Games, GOG, Amazon Games, ZOOM Platform, itch.io, installed Steam
games, emulated games, and manually added titles into one library.

%package sign-in
Summary:        Irori's store sign-in window
Requires:       irori = %{version}-%{release}

%description sign-in
Optional WebKitGTK helper window that lets Irori show store sign-in pages
directly instead of opening them in the system browser.

%package session
Summary:        Standalone Wayland gaming session for Irori Big Picture
Requires:       irori = %{version}-%{release}
Requires:       (kwin-wayland or sway or gamescope)

%description session
Optional Wayland display-manager session that launches Irori directly in Big
Picture mode without starting a full desktop environment.

%prep
%autosetup -n irori-%{version}
tar --zstd -xf %{SOURCE1}
# Some vendored crates (e.g. brotli, ash) ship .rs files with +x bits;
# brp-mangle-shebangs otherwise mistakes `#![...]` attributes in debugsource
# for invalid Unix shebangs.
find vendor -type f -name '*.rs' -exec chmod a-x {} +

%build
export CARGO_HOME="$PWD/.cargo-home"
export CARGO_NET_OFFLINE=true
# Preserve distro CFLAGS/CXXFLAGS/LDFLAGS/RUSTFLAGS; defer stripping to rpmbuild
# so find-debuginfo can emit valid debuginfo packages cleanly.
export CARGO_PROFILE_RELEASE_STRIP=false
export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only
cargo build --offline --locked --release -p irori -p irori-sign-in -p irori-session -p irori-ext-host

%install
install -Dm755 target/release/irori %{buildroot}%{_bindir}/irori
install -Dm755 target/release/irori-ext-host %{buildroot}%{_bindir}/irori-ext-host
install -Dm755 target/release/irori-sign-in %{buildroot}%{_bindir}/irori-sign-in
install -Dm755 target/release/irori-session %{buildroot}%{_bindir}/irori-session
# Optional Windows helper for Battle.net auto-login inside Wine/Proton;
# offline Linux mock chroots skip it unless supplied in target/release/.
: > bnet-gamelogin.files
if [ -f target/release/irori-bnet-gamelogin.exe ]; then
  install -Dm644 target/release/irori-bnet-gamelogin.exe \
    %{buildroot}%{_libexecdir}/irori/irori-bnet-gamelogin.exe
  cat <<'EOF' > bnet-gamelogin.files
%dir %{_libexecdir}/irori
%{_libexecdir}/irori/irori-bnet-gamelogin.exe
EOF
fi
install -Dm644 packaging/app.irori.Irori.desktop %{buildroot}%{_datadir}/applications/app.irori.Irori.desktop
install -Dm644 packaging/session/irori-session.desktop \
  %{buildroot}%{_datadir}/wayland-sessions/irori-session.desktop
install -Dm644 packaging/app.irori.Irori.svg \
  %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/app.irori.Irori.svg
install -Dm644 packaging/app.irori.Irori-symbolic.svg \
  %{buildroot}%{_datadir}/icons/hicolor/symbolic/apps/app.irori.Irori-symbolic.svg
install -Dm644 packaging/linux/app.irori.Irori.metainfo.xml \
  %{buildroot}%{_metainfodir}/app.irori.Irori.metainfo.xml

%check
test -x %{buildroot}%{_bindir}/irori-ext-host
desktop-file-validate %{buildroot}%{_datadir}/applications/app.irori.Irori.desktop
# Wayland display-manager session files legitimately use DesktopNames=, which
# desktop-file-validate rejects because it checks only application entries.
test -f %{buildroot}%{_datadir}/wayland-sessions/irori-session.desktop
appstreamcli validate --no-net %{buildroot}%{_metainfodir}/app.irori.Irori.metainfo.xml

%files -f bnet-gamelogin.files
%license LICENSE
%doc README.md THIRD-PARTY-NOTICES.md
%{_bindir}/irori
%{_bindir}/irori-ext-host
%{_datadir}/applications/app.irori.Irori.desktop
%{_datadir}/icons/hicolor/scalable/apps/app.irori.Irori.svg
%{_datadir}/icons/hicolor/symbolic/apps/app.irori.Irori-symbolic.svg
%{_metainfodir}/app.irori.Irori.metainfo.xml

%files sign-in
%license LICENSE
%{_bindir}/irori-sign-in

%files session
%license LICENSE
%{_bindir}/irori-session
%{_datadir}/wayland-sessions/irori-session.desktop

%changelog
* Tue Dec 29 2026 Irori developers <https://github.com/irori-app/irori> - 1.7.1-1
- Release 1.7.1: fix Linux AppImage startup on Wayland and modern DT_RELR distros, restore HowLongToBeat searches, and add keyless PCGamingWiki fallback

* Mon Dec 28 2026 Irori developers <https://github.com/irori-app/irori> - 1.7.0-1
- Release 1.7.0: Big Screen, Windows and Linux in-game overlay, direct Battle.net, Google Drive sync, cheats and HD textures, Nexus Collections, and MangoHud Next

* Sun Dec 20 2026 Irori developers <https://github.com/irori-app/irori> - 1.6.8-1
- Release 1.6.8: bug fixes, Flathub sandbox and portal readiness, and architecture hardening

* Sat Dec 19 2026 Irori developers <https://github.com/irori-app/irori> - 1.6.7-1
- Initial source-built RPM specification for Nobara and Fedora mock chroots
