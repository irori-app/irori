#!/usr/bin/env python3
"""Package already-built Irori binaries using only Python's standard library.

    cargo build --locked --release -p irori -p irori-sign-in
    python3 packaging/package.py --platform macos --binary-dir target/release --output dist

`--appimage` (Linux) also writes an AppImage with appimagetool, and `--portable`
(Windows) a zip whose Irori keeps everything in its own folder.

The architecture is read from the binaries: x86-64 or arm64. x86-64 packages
keep their plain names (`Irori-X.Y.Z-linux.tar.gz`, `Irori-X.Y.Z-windows.zip`),
so the links and package managers made for them keep working; arm64 ones add
`-arm64` (`-aarch64` for the AppImage, as AppImages are named).

Signing is deliberately separate: use a Developer ID for public macOS releases
and Authenticode for Windows. CI packages are unsigned test artifacts.
"""
import argparse
import os
from pathlib import Path
import plistlib
import shutil
import stat
import struct
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile


def validate_macos_dependencies(binary: Path) -> None:
    """Fail rather than ship an app that only runs on its build machine."""
    linked = subprocess.run(["otool", "-L", str(binary)], check=True, capture_output=True, text=True)
    for line in linked.stdout.splitlines():
        if not line.startswith("\t"):
            continue
        dependency = line.strip().split(" (compatibility version", 1)[0]
        if not dependency.startswith(("/System/Library/", "/usr/lib/")):
            raise RuntimeError(
                f"{binary.name} depends on a library outside macOS: {dependency}. "
                "Enable static linking or explicitly bundle and relocate that dependency."
            )


def macos_arch(binary: Path) -> str:
    """`arm64`, `x86_64` or `universal`, read from the binary rather than the build host."""
    archs = subprocess.run(["lipo", "-archs", str(binary)], check=True, capture_output=True, text=True).stdout.split()
    return "universal" if len(archs) > 1 else archs[0]


# Windows files Irori opens in a game's Wine prefix
# (`irori_runtime::windows_file::EXTENSIONS`).
WINDOWS_FILE_EXTENSIONS = ["exe", "msi", "bat", "cmd", "reg"]


def macos_info(version: str) -> dict:
    """Info.plist of Irori.app: the `irori://` scheme, and Windows files
    offered under Finder's "Open With" ("Alternate": Irori never takes them
    over from the user's current app)."""
    return {
        "CFBundleName": "Irori", "CFBundleDisplayName": "Irori",
        "CFBundleIdentifier": "app.irori.Irori", "CFBundleExecutable": "irori",
        "CFBundlePackageType": "APPL", "CFBundleVersion": version,
        "CFBundleShortVersionString": version, "LSMinimumSystemVersion": "12.0",
        "LSApplicationCategoryType": "public.app-category.games",
        "NSHighResolutionCapable": True,
        "NSPrincipalClass": "NSApplication",
        "CFBundleURLTypes": [{"CFBundleURLName": "Irori game launcher",
            "CFBundleTypeRole": "Viewer", "CFBundleURLSchemes": ["irori"]}],
        "CFBundleDocumentTypes": [{"CFBundleTypeName": "Windows program",
            "CFBundleTypeRole": "Viewer", "LSHandlerRank": "Alternate",
            "CFBundleTypeExtensions": WINDOWS_FILE_EXTENSIONS}],
        "NSDownloadsFolderUsageDescription": (
            "Irori reads downloaded installers and game archives you choose from your Downloads folder."
        ),
        "NSDesktopFolderUsageDescription": (
            "Irori accesses game installers and files you select from your Desktop."
        ),
        "NSDocumentsFolderUsageDescription": (
            "Irori accesses game saves, configs, and installers you select from your Documents folder."
        ),
    }


def macos_entitlements_for(root: Path, target: Path) -> Path:
    """Entitlements plist for a macOS codesign target.

    `irori-ext-host` embeds QuickJS (interpreter only, zero JIT), so it is
    signed with minimal entitlements that omit `com.apple.security.cs.allow-jit`.
    """
    if target.name == "irori-ext-host":
        return root / "packaging/macos-ext-host.entitlements"
    return root / "packaging/macos.entitlements"


def macos_codesign_command(root: Path, target: Path, identity: str) -> list[str]:
    """Build the `codesign` argv for a macOS helper binary or `.app` bundle."""
    command = ["codesign", "--force", "--sign", identity]
    if identity != "-":
        command += [
            "--options",
            "runtime",
            "--timestamp",
            "--entitlements",
            str(macos_entitlements_for(root, target)),
        ]
    return [*command, str(target)]


def make_dmg(app: Path, dmg: Path, identity: str) -> None:
    """A compressed disk image showing the app beside a link to /Applications."""
    with tempfile.TemporaryDirectory() as temporary:
        folder = Path(temporary) / "Irori"
        folder.mkdir()
        subprocess.run(["ditto", str(app), str(folder / app.name)], check=True)
        (folder / "Applications").symlink_to("/Applications")
        subprocess.run(["hdiutil", "create", "-quiet", "-volname", "Irori", "-srcfolder", str(folder),
                        "-fs", "HFS+", "-format", "UDZO", str(dmg)], check=True)
    if identity != "-":
        subprocess.run(["codesign", "--force", "--sign", identity, "--timestamp", str(dmg)], check=True)


# The Visual C++ runtime Irori's executables import. vcruntime140_1.dll
# holds x64's exception handling only: arm64 programs never import it, and
# the copy in Visual Studio's arm64 redistributable folder is itself x64
# (for emulated programs), so arm64 packages ship without it.
WINDOWS_CRT_FILES = ("vcruntime140.dll", "vcruntime140_1.dll")
WINDOWS_ARM64_CRT_FILES = ("vcruntime140.dll",)
BNET_GAMELOGIN_NAME = "irori-bnet-gamelogin.exe"


def windows_crt_files(arch: str) -> tuple[str, ...]:
    """The redistributable DLLs a package for `arch` bundles."""
    return WINDOWS_ARM64_CRT_FILES if arch == "arm64" else WINDOWS_CRT_FILES

# Read by `irori_core::paths::portable_root`; its text is for whoever opens it.
PORTABLE_MARKER = "portable"
PORTABLE_NOTE = """\
While this file is here, Irori keeps its settings, logins, downloads, Wine
builds and caches in this folder, and leaves the rest of Windows alone: no
Start menu shortcut, no irori:// links, no registry entries.

Logins are encrypted with a key kept in this Windows account's Credential
Manager, so on another computer you sign in to your stores again.

Delete this file to use the usual folders in your user profile instead.
"""

# The AppImage sets no LD_LIBRARY_PATH, so nothing leaks into the games Irori
# starts. Irori uses the system's GPU and window libraries, as the tarball
# does, and the sign-in window the system's WebKitGTK: without it the window
# fails to start and Irori signs in through the browser instead. The few
# libraries in `APPIMAGE_BUNDLED` are carried and found through `irori`'s own
# RUNPATH.
APPIMAGE_RUN = """\
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
exec "$here/usr/bin/irori" "$@"
"""
# Libraries Irori must start without (AGENTS.md, "WebKitGTK must stay optional").
SIGN_IN_ONLY_LIBRARIES = ("libwebkit2gtk", "libjavascriptcoregtk", "libgtk-3", "libsoup")

# Libraries every system an AppImage runs on is expected to have: AppImage's
# excludelist (github.com/AppImageCommunity/pkg2appimage, `excludelist`), plus
# arm64's loader. Shipping a copy of one of these breaks more systems than it
# helps (glibc, the GPU driver's libraries).
APPIMAGE_EXCLUDED = frozenset({
    "ld-linux.so.2", "ld-linux-x86-64.so.2", "ld-linux-aarch64.so.1", "libanl.so.1",
    "libBrokenLocale.so.1", "libcidn.so.1", "libc.so.6", "libdl.so.2", "libm.so.6",
    "libmvec.so.1", "libnss_compat.so.2", "libnss_dns.so.2", "libnss_files.so.2",
    "libnss_hesiod.so.2", "libnss_nisplus.so.2", "libnss_nis.so.2", "libpthread.so.0",
    "libresolv.so.2", "librt.so.1", "libthread_db.so.1", "libutil.so.1", "libstdc++.so.6",
    "libGL.so.1", "libEGL.so.1", "libGLdispatch.so.0", "libGLX.so.0", "libOpenGL.so.0",
    "libdrm.so.2", "libglapi.so.0", "libgbm.so.1", "libxcb.so.1", "libX11.so.6",
    "libX11-xcb.so.1", "libwayland-client.so.0", "libasound.so.2", "libfontconfig.so.1",
    "libfreetype.so.6", "libharfbuzz.so.0", "libcom_err.so.2", "libexpat.so.1",
    "libgcc_s.so.1", "libgpg-error.so.0", "libICE.so.6", "libSM.so.6", "libusb-1.0.so.0",
    "libuuid.so.1", "libz.so.1", "libjack.so.0", "libpipewire-0.3.so.0",
    "libxcb-dri3.so.0", "libxcb-dri2.so.0", "libfribidi.so.0", "libgmp.so.10",
})
# Libraries `irori` links that the excludelist leaves out. A minimal system (a
# Wayland-only install without X11's keyboard libraries, a container or an
# immutable image without udev's library) lacks them, and then the dynamic
# loader stops Irori before it can show anything. They are small, keep a
# stable ABI and read only data every distribution keeps in the same place
# (`/usr/share/X11/xkb`, `/run/udev`), so a copy is safe. They go into
# `usr/lib`, found through RUNPATH, which, unlike LD_LIBRARY_PATH, no program
# Irori starts inherits. Anything else `irori` links fails the build, so a new
# native dependency is a decision, not an accident.
APPIMAGE_BUNDLED = frozenset({
    "libxkbcommon.so.0", "libxkbcommon-x11.so.0", "libxcb-xkb.so.1", "libudev.so.1",
    # What some builds of libudev link in turn.
    "libcap.so.2",
})
# Shared libraries an AppImage-bundled `aria2c` may carry in its own private
# `usr/lib/aria2` directory (never visible to `irori` itself).
ARIA2_APPIMAGE_BUNDLED = frozenset({"libssl.so.3", "libcrypto.so.3"})
# Wrapper for an AppImage-bundled `aria2c` linked against OpenSSL 3. aria2 loads
# OpenSSL's `legacy` provider at startup (`OSSL_PROVIDER_load(NULL, "legacy")`),
# which fails on non-Ubuntu distros if `libcrypto.so.3` searches Ubuntu's
# compiled-in `MODULESDIR`. Scoping these variables to the `aria2c` child keeps
# `irori` and launched games completely untouched.
ARIA2_APPIMAGE_RUN = """\
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
export OPENSSL_MODULES="$here/../lib/aria2/ossl-modules"
export OPENSSL_CONF=/dev/null
if [ -z "${SSL_CERT_FILE:-}" ]; then
  for ca in /etc/ssl/certs/ca-certificates.crt \\
            /etc/pki/tls/certs/ca-bundle.crt \\
            /etc/ssl/ca-bundle.pem \\
            /etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem \\
            /etc/ssl/cert.pem; do
    if [ -r "$ca" ]; then
      export SSL_CERT_FILE="$ca"
      break
    fi
  done
fi
exec "$here/../lib/aria2/aria2c" "$@"
"""
# The build system's root; tests point it at a folder of stand-in libraries.
SYSTEM_ROOT = Path("/")
LINUX_TRIPLETS = {"x86_64": "x86_64-linux-gnu", "aarch64": "aarch64-linux-gnu"}

# ELF machine numbers, and the names Linux gives those architectures
# (`uname -m`, which AppImages and appimagetool's `ARCH` use too).
ELF_X86_64, ELF_AARCH64 = 62, 183
LINUX_ARCHES = {ELF_X86_64: "x86_64", ELF_AARCH64: "aarch64"}
PT_LOAD, PT_DYNAMIC = 1, 2
DT_NEEDED, DT_STRTAB = 1, 5


def elf_machine(binary: Path) -> int:
    """The machine a 64-bit little-endian ELF executable is built for."""
    with binary.open("rb") as file:
        header = file.read(20)
    if len(header) < 20 or header[:4] != b"\x7fELF" or header[4] != 2 or header[5] != 1:
        raise ValueError(f"Not a 64-bit Linux executable: {binary}")
    return struct.unpack_from("<H", header, 18)[0]


def elf_needed(binary: Path) -> list[str]:
    """The libraries a 64-bit little-endian ELF executable links (`DT_NEEDED`)."""
    elf_machine(binary)
    data = binary.read_bytes()
    phoff, = struct.unpack_from("<Q", data, 32)
    phentsize, phnum = struct.unpack_from("<HH", data, 54)
    loads, dynamic = [], None
    for index in range(phnum):
        kind, _, offset, address, _, size = struct.unpack_from("<IIQQQQ", data, phoff + index * phentsize)
        if kind == PT_LOAD:
            loads.append((address, offset, size))
        elif kind == PT_DYNAMIC:
            dynamic = (offset, size)
    if dynamic is None:
        return []
    entries = [struct.unpack_from("<qQ", data, dynamic[0] + at) for at in range(0, dynamic[1], 16)]
    strtab = next((value for tag, value in entries if tag == DT_STRTAB), None)
    base = next((offset + strtab - address for address, offset, size in loads
                 if strtab is not None and address <= strtab < address + size), None)
    if base is None:
        raise ValueError(f"No dynamic string table in {binary}")
    return [data[base + value:data.index(b"\0", base + value)].decode() for tag, value in entries if tag == DT_NEEDED]


def validate_linux(binaries: list[Path]) -> str:
    """The architecture both programs are built for (`x86_64` or `aarch64`).
    Never mix two in one package, nor let Irori itself depend on the sign-in
    window's libraries."""
    arches = set()
    for binary in binaries:
        machine = elf_machine(binary)
        if machine not in LINUX_ARCHES:
            raise ValueError(f"Linux packages are for x86-64 and arm64 only: {binary}")
        arches.add(LINUX_ARCHES[machine])
        if binary.name in ("irori", "irori-session", "irori-ext-host"):
            for library in elf_needed(binary):
                if library.startswith(SIGN_IN_ONLY_LIBRARIES):
                    raise RuntimeError(f"{binary.name} links {library}, so it would not start without WebKitGTK. "
                                       "Only irori-sign-in may link it.")
    if len(arches) > 1:
        raise ValueError(f"irori and irori-sign-in are built for different architectures: {', '.join(sorted(arches))}")
    return arches.pop()


def find_system_library(name: str, arch: str) -> Path:
    """The build system's copy of the library `name` (a soname)."""
    triplet = LINUX_TRIPLETS[arch]
    for directory in (f"usr/lib/{triplet}", f"lib/{triplet}", "usr/lib64", "lib64", "usr/lib", "lib"):
        candidate = SYSTEM_ROOT / directory / name
        if candidate.is_file():
            return candidate
    raise FileNotFoundError(f"The AppImage bundles {name}, but this system has none. Install it "
                            "(see the Linux system libraries in .github/workflows/release.yml).")


def _collect_appimage_libraries(binary: Path, arch: str, allowlist: frozenset[str],
                                list_name: str) -> dict[str, Path]:
    """Walk `binary`'s `DT_NEEDED` graph and collect non-excluded libraries in `allowlist`."""
    bundled: dict[str, Path] = {}
    pending = [(binary.name, name) for name in elf_needed(binary)]
    unknown = []
    while pending:
        parent, name = pending.pop()
        if name in APPIMAGE_EXCLUDED or name in bundled:
            continue
        if name not in allowlist:
            unknown.append(f"{name} (linked by {parent})")
            continue
        bundled[name] = find_system_library(name, arch)
        pending.extend((name, needed) for needed in elf_needed(bundled[name].resolve()))
    if unknown:
        raise RuntimeError("The AppImage would not start on systems without " + ", ".join(sorted(unknown))
                           + f". Bundle it ({list_name} in packaging/package.py) or stop linking it.")
    return bundled


def appimage_libraries(binary: Path, arch: str) -> dict[str, Path]:
    """The libraries the AppImage must carry for `binary`, by soname: those it
    links, directly or through another bundled library, that the excludelist
    doesn't cover. A library on neither list fails the build."""
    return _collect_appimage_libraries(binary, arch, APPIMAGE_BUNDLED, "APPIMAGE_BUNDLED")


def aria2_appimage_libraries(binary: Path, arch: str) -> dict[str, Path]:
    """The private shared libraries an AppImage-bundled `aria2c` carries."""
    return _collect_appimage_libraries(binary, arch, ARIA2_APPIMAGE_BUNDLED, "ARIA2_APPIMAGE_BUNDLED")


def patchelf_command() -> str:
    """patchelf, which gives `irori` and its bundled libraries their RUNPATH.
    `IRORI_PATCHELF` names it, else `patchelf` on PATH."""
    tool = os.environ.get("IRORI_PATCHELF") or shutil.which("patchelf")
    if not tool:
        raise FileNotFoundError("Install patchelf or set IRORI_PATCHELF to build the AppImage.")
    return tool


def bundle_libraries(appdir: Path, libraries: dict[str, Path]) -> None:
    """Copies `libraries` into the AppDir's `usr/lib` and points `irori`'s
    RUNPATH there, and each library's at its own folder for the libraries they
    link in turn. `$ORIGIN` keeps both right wherever the AppImage is mounted."""
    if not libraries:
        return
    tool = patchelf_command()
    lib = appdir / "usr/lib"
    lib.mkdir(parents=True, exist_ok=True)
    for name, path in sorted(libraries.items()):
        target = lib / name
        shutil.copyfile(path.resolve(), target)
        target.chmod(0o644)
        subprocess.run([tool, "--set-rpath", "$ORIGIN", str(target)], check=True)
    # patchelf writes DT_RUNPATH (not DT_RPATH) unless told `--force-rpath`:
    # a user's LD_LIBRARY_PATH still comes first, and no child inherits it.
    subprocess.run([tool, "--set-rpath", "$ORIGIN/../lib", str(appdir / "usr/bin/irori")], check=True)


def find_openssl_legacy_provider(libcrypto: Path, arch: str) -> Path:
    """Locate OpenSSL 3's `ossl-modules/legacy.so` matching `libcrypto`."""
    beside = libcrypto.resolve().parent / "ossl-modules/legacy.so"
    if beside.is_file():
        return beside
    return find_system_library("ossl-modules/legacy.so", arch)


def bundle_aria2_appimage(appdir: Path, aria2: Path, arch: str) -> None:
    """Bundle `aria2c` into `usr/bin/aria2c` alongside its own isolated
    `usr/lib/aria2` directory so `irori` never loads aria2's OpenSSL libraries."""
    machine = elf_machine(aria2)
    found = LINUX_ARCHES.get(machine)
    if found != arch:
        raise ValueError(f"aria2c is {found or machine}, but the AppImage is {arch}: {aria2}")
    libraries = aria2_appimage_libraries(aria2, arch)
    if not libraries:
        target_bin = appdir / "usr/bin/aria2c"
        shutil.copy2(aria2, target_bin)
        target_bin.chmod(0o755)
        return
    tool = patchelf_command()
    lib_dir = appdir / "usr/lib/aria2"
    lib_dir.mkdir(parents=True, exist_ok=True)
    for name, path in sorted(libraries.items()):
        target = lib_dir / name
        shutil.copyfile(path.resolve(), target)
        target.chmod(0o644)
        subprocess.run([tool, "--set-rpath", "$ORIGIN", str(target)], check=True)
    if "libcrypto.so.3" in libraries:
        legacy_src = find_openssl_legacy_provider(libraries["libcrypto.so.3"], arch)
        modules_dir = lib_dir / "ossl-modules"
        modules_dir.mkdir(parents=True, exist_ok=True)
        legacy_dst = modules_dir / "legacy.so"
        shutil.copyfile(legacy_src.resolve(), legacy_dst)
        legacy_dst.chmod(0o644)
        subprocess.run([tool, "--set-rpath", "$ORIGIN/..", str(legacy_dst)], check=True)
        real_bin = lib_dir / "aria2c"
        shutil.copy2(aria2, real_bin)
        real_bin.chmod(0o755)
        subprocess.run([tool, "--set-rpath", "$ORIGIN", str(real_bin)], check=True)
        wrapper = appdir / "usr/bin/aria2c"
        wrapper.write_text(ARIA2_APPIMAGE_RUN)
        wrapper.chmod(0o755)
    else:
        target_bin = appdir / "usr/bin/aria2c"
        shutil.copy2(aria2, target_bin)
        target_bin.chmod(0o755)
        subprocess.run([tool, "--set-rpath", "$ORIGIN/../lib/aria2", str(target_bin)], check=True)


def appimage_update_information(arch: str) -> str:
    """Where AppImageUpdate finds new versions: the GitHub release marked
    latest, and its AppImage for the same architecture."""
    return f"gh-releases-zsync|irori-app|irori|latest|Irori-*-{arch}.AppImage.zsync"


def appimagetool_command(appdir: Path, appimage: Path, arch: str) -> list[str]:
    """appimagetool's command line. `IRORI_APPIMAGETOOL` names the tool (else
    `appimagetool` on PATH) and `IRORI_APPIMAGE_RUNTIME` a pinned runtime
    (else the tool downloads its own)."""
    tool = os.environ.get("IRORI_APPIMAGETOOL") or shutil.which("appimagetool")
    if not tool:
        raise FileNotFoundError("Install appimagetool or set IRORI_APPIMAGETOOL to build the AppImage.")
    # zstd in 128 KiB blocks, appimagetool's default: smaller than its xz and
    # quicker to start than larger blocks (appimagetool issue 64).
    command = [tool, "--no-appstream", "--comp", "zstd", "--updateinformation", appimage_update_information(arch)]
    if runtime := os.environ.get("IRORI_APPIMAGE_RUNTIME"):
        command += ["--runtime-file", runtime]
    return [*command, str(appdir), str(appimage)]


def make_appimage(root: Path, binaries: list[Path], output: Path, version: str, arch: str,
                  aria2: Path | None = None, bnet_gamelogin: Path | None = None) -> Path:
    """`Irori-X.Y.Z-<arch>.AppImage` and, for AppImageUpdate, its `.zsync`.
    It carries `irori`'s libraries the excludelist leaves out (`APPIMAGE_BUNDLED`)."""
    appimage = output / f"Irori-{version}-{arch}.AppImage"
    if appimage.exists():
        raise FileExistsError(f"Never overwriting {appimage}")
    with tempfile.TemporaryDirectory() as temporary:
        appdir = Path(temporary) / "Irori.AppDir"
        for directory in ("usr/bin", "usr/share/applications", "usr/share/icons/hicolor/scalable/apps",
                          "usr/share/metainfo", "usr/share/doc/irori"):
            (appdir / directory).mkdir(parents=True)
        if not any(binary.name == "irori-ext-host" for binary in binaries):
            raise FileNotFoundError("The AppImage requires irori-ext-host alongside irori.")
        for binary in binaries:
            shutil.copy2(binary, appdir / "usr/bin" / binary.name)
        irori = next(binary for binary in binaries if binary.name == "irori")
        ext_host = next(binary for binary in binaries if binary.name == "irori-ext-host")
        bundle_libraries(
            appdir,
            {**appimage_libraries(irori, arch), **appimage_libraries(ext_host, arch)},
        )
        if aria2 is not None:
            bundle_aria2_appimage(appdir, aria2, arch)
        if bnet_gamelogin is not None:
            libexec = appdir / "usr/libexec/irori"
            libexec.mkdir(parents=True, exist_ok=True)
            helper_dst = libexec / BNET_GAMELOGIN_NAME
            shutil.copy2(bnet_gamelogin, helper_dst)
            helper_dst.chmod(0o644)
        shutil.copy2(root / "packaging/app.irori.Irori.desktop", appdir / "usr/share/applications/app.irori.Irori.desktop")
        shutil.copy2(root / "packaging/app.irori.Irori.svg", appdir / "usr/share/icons/hicolor/scalable/apps/app.irori.Irori.svg")
        shutil.copy2(root / "packaging/linux/app.irori.Irori.metainfo.xml", appdir / "usr/share/metainfo")
        shutil.copy2(root / "LICENSE", appdir / "usr/share/doc/irori/LICENSE")
        # appimagetool and desktop integrations read these from the AppDir's top.
        (appdir / "app.irori.Irori.desktop").symlink_to("usr/share/applications/app.irori.Irori.desktop")
        (appdir / "app.irori.Irori.svg").symlink_to("usr/share/icons/hicolor/scalable/apps/app.irori.Irori.svg")
        (appdir / ".DirIcon").symlink_to("app.irori.Irori.svg")
        run = appdir / "AppRun"
        run.write_text(APPIMAGE_RUN)
        run.chmod(0o755)
        environment = {**os.environ, "ARCH": arch, "VERSION": version,
                       # The tool is an AppImage itself; containers have no FUSE.
                       "APPIMAGE_EXTRACT_AND_RUN": "1"}
        subprocess.run(appimagetool_command(appdir, appimage, arch), check=True, env=environment, cwd=output)
    if not appimage.is_file():
        raise RuntimeError(f"appimagetool did not write {appimage}")
    if not appimage.with_name(appimage.name + ".zsync").is_file():
        raise RuntimeError(f"appimagetool wrote no {appimage.name}.zsync, so AppImageUpdate would find "
                           "nothing. Install zsync (zsyncmake) and package again.")
    appimage.chmod(appimage.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    return appimage


def make_portable_zip(staging: Path, archive: Path) -> None:
    """The Windows files without the installer script, plus the marker that
    keeps Irori's data beside it. Its folder has its own name, so unpacking
    it over the installable zip's folder can't make that one portable."""
    folder = "Irori-portable"
    with zipfile.ZipFile(archive, "x", zipfile.ZIP_DEFLATED) as zip_file:
        for file in sorted(staging.rglob("*")):
            if file.is_file() and file.name != "install.ps1":
                zip_file.write(file, f"{folder}/{file.relative_to(staging).as_posix()}")
        zip_file.writestr(f"{folder}/{PORTABLE_MARKER}", PORTABLE_NOTE)


# PE machine numbers, and the names Windows and its toolchain give those
# architectures (the Visual C++ redistributable's folders, Inno Setup's).
PE_X64, PE_ARM64 = 0x8664, 0xAA64
WINDOWS_ARCHES = {PE_X64: "x64", PE_ARM64: "arm64"}
# The Visual Studio component that installs each architecture's compiler and
# its redistributable.
WINDOWS_TOOLS_COMPONENT = {
    "x64": "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
    "arm64": "Microsoft.VisualStudio.Component.VC.Tools.ARM64",
}


def windows_arch(binary: Path) -> str:
    """`x64` or `arm64`, read from a Windows executable or DLL."""
    with binary.open("rb") as file:
        dos = file.read(64)
        if len(dos) != 64 or dos[:2] != b"MZ":
            raise ValueError(f"Not a Windows executable: {binary}")
        file.seek(struct.unpack_from("<I", dos, 60)[0])
        pe = file.read(6)
    if len(pe) != 6 or pe[:4] != b"PE\0\0":
        raise ValueError(f"Not a Windows executable: {binary}")
    machine = struct.unpack_from("<H", pe, 4)[0]
    if machine not in WINDOWS_ARCHES:
        raise ValueError(f"Windows packages are for x64 and arm64 only: {binary}")
    return WINDOWS_ARCHES[machine]


def validate_windows(binaries: list[Path], arch: str) -> None:
    """Never mix architectures, as an x64 Irori with an arm64 redistributable."""
    for binary in binaries:
        if (found := windows_arch(binary)) != arch:
            raise ValueError(f"{binary.name} is {found}, but the package is {arch}: {binary}")


def validate_bnet_gamelogin_x64(binary: Path) -> None:
    """Linux and macOS run `irori-bnet-gamelogin.exe` inside x86-64 Wine/Proton/GPTK prefixes."""
    found = windows_arch(binary)
    if found != "x64":
        raise ValueError(
            f"{binary.name} is {found}, but Linux and macOS require the x64 helper: {binary}"
        )


def windows_crt_directory(arch: str = "x64") -> Path:
    """Find the installed toolchain's redistributable for `arch`, never
    arbitrary system DLLs."""
    explicit = os.environ.get("IRORI_WINDOWS_CRT_DIR")
    if explicit:
        candidates = [Path(explicit)]
    else:
        roots = []
        if directory := os.environ.get("VCToolsRedistDir"):
            roots.append(Path(directory))
        vswhere = Path(os.environ.get("ProgramFiles(x86)", "C:/Program Files (x86)")) / "Microsoft Visual Studio/Installer/vswhere.exe"
        if vswhere.is_file():
            installation = subprocess.run(
                [str(vswhere), "-latest", "-products", "*", "-requires",
                 WINDOWS_TOOLS_COMPONENT[arch], "-property", "installationPath"],
                check=True, capture_output=True, text=True,
            ).stdout.strip()
            if installation:
                redist = Path(installation) / "VC/Redist/MSVC"
                versions = [p for p in redist.glob("*") if p.is_dir()]
                versions.sort(key=lambda p: tuple(int(x) for x in p.name.split(".") if x.isdecimal()), reverse=True)
                roots.extend(versions)
        candidates = [candidate for root in roots for candidate in root.glob(f"{arch}/Microsoft.VC*.CRT")]
    for candidate in candidates:
        if all((candidate / name).is_file() for name in windows_crt_files(arch)):
            return candidate
    raise FileNotFoundError(
        f"Missing {arch} Visual C++ redistributable DLLs. Install the Visual Studio C++ tools for {arch}, "
        f"or set IRORI_WINDOWS_CRT_DIR to their {arch} Microsoft.VC*.CRT directory."
    )


def name_suffix(arch: str) -> str:
    """What package names add for an architecture: nothing for x86-64, whose
    names predate arm64 packages and are what links and manifests point at."""
    return "" if arch in ("x86_64", "x64") else "-arm64"


def resolve_aria2_binary(aria2: Path | None) -> Path | None:
    """Return the optional `aria2c` binary from `--aria2` or `IRORI_ARIA2_BIN`."""
    raw = aria2 if aria2 is not None else (
        Path(val) if (val := os.environ.get("IRORI_ARIA2_BIN", "").strip()) else None
    )
    if raw is None:
        return None
    if not raw.is_file():
        raise FileNotFoundError(f"Bundled aria2c binary not found: {raw}")
    return raw


def resolve_bnet_gamelogin_binary(
    bnet_gamelogin: Path | None, binary_dir: Path, required: bool
) -> Path | None:
    """Return `irori-bnet-gamelogin.exe` from `--bnet-gamelogin`,
    `IRORI_BNET_GAMELOGIN_BIN`, or `binary_dir / irori-bnet-gamelogin.exe`."""
    raw = bnet_gamelogin if bnet_gamelogin is not None else (
        Path(val) if (val := os.environ.get("IRORI_BNET_GAMELOGIN_BIN", "").strip()) else None
    )
    if raw is not None:
        if not raw.is_file():
            raise FileNotFoundError(f"Bundled {BNET_GAMELOGIN_NAME} binary not found: {raw}")
        return raw
    fallback = binary_dir / BNET_GAMELOGIN_NAME
    if fallback.is_file():
        return fallback
    if required:
        raise FileNotFoundError(f"Build irori-bnet-gamelogin first: {fallback}")
    return None


def package(platform: str, binary_dir: Path, output: Path, dmg: bool = False,
            appimage: bool = False, portable: bool = False, aria2: Path | None = None,
            bnet_gamelogin: Path | None = None) -> Path:
    """Package the binaries and return the archive. Next to it, `dmg` also writes
    a macOS disk image, `appimage` a Linux AppImage and `portable` a portable
    Windows zip."""
    if dmg and platform != "macos" or appimage and platform != "linux" or portable and platform != "windows":
        raise ValueError("--dmg is for macOS, --appimage for Linux and --portable for Windows")
    root = Path(__file__).resolve().parent.parent
    version = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    suffix = ".exe" if platform == "windows" else ""
    binaries = [binary_dir / (name + suffix) for name in ("irori", "irori-sign-in", "irori-ext-host")]
    for binary in binaries:
        if not binary.is_file():
            raise FileNotFoundError(f"Build Irori, its sign-in helper, and irori-ext-host first: {binary}")
    aria2_bin = resolve_aria2_binary(aria2)
    bnet_gamelogin_bin = resolve_bnet_gamelogin_binary(
        bnet_gamelogin, binary_dir, required=(platform == "windows")
    )
    if platform == "macos":
        for binary in binaries:
            validate_macos_dependencies(binary)
        if aria2_bin is not None:
            validate_macos_dependencies(aria2_bin)
            irori_arch = macos_arch(binaries[0])
            aria2_arch = macos_arch(aria2_bin)
            if aria2_arch != irori_arch:
                raise ValueError(f"aria2c is {aria2_arch}, but irori is {irori_arch}: {aria2_bin}")
        if bnet_gamelogin_bin is not None:
            validate_bnet_gamelogin_x64(bnet_gamelogin_bin)
    linux_session = binary_dir / "irori-session" if platform == "linux" else None
    if linux_session is not None and not linux_session.is_file():
        raise FileNotFoundError(f"Build irori-session first for Linux packages: {linux_session}")
    linux_arch = validate_linux([*binaries, linux_session]) if linux_session is not None else None
    if platform == "linux" and bnet_gamelogin_bin is not None:
        validate_bnet_gamelogin_x64(bnet_gamelogin_bin)
    windows_runtime = []
    if platform == "windows":
        assert bnet_gamelogin_bin is not None
        arch = windows_arch(binaries[0])
        runtime_directory = windows_crt_directory(arch)
        windows_runtime = [runtime_directory / name for name in windows_crt_files(arch)]
        validate_windows([*binaries, bnet_gamelogin_bin, *windows_runtime], arch)
    output.mkdir(parents=True, exist_ok=True)
    staging = output / ("Irori.app" if platform == "macos" else "Irori")
    staging.mkdir()  # Never overwrite an existing package or unrelated files.
    destination = staging / "Contents/MacOS" if platform == "macos" else staging
    destination.mkdir(parents=True, exist_ok=True)
    for binary in binaries:
        shutil.copy2(binary, destination / binary.name)
    if platform == "macos":
        sign_targets = [destination / "irori-sign-in", destination / "irori-ext-host"]
        if aria2_bin is not None:
            aria2_dest = destination / "aria2c"
            shutil.copy2(aria2_bin, aria2_dest)
            aria2_dest.chmod(0o755)
            sign_targets.append(aria2_dest)
        sign_targets.append(staging)
        resources = staging / "Contents/Resources"
        resources.mkdir()
        shutil.copy2(root / "packaging/app.irori.Irori.svg", resources / "irori.svg")
        if bnet_gamelogin_bin is not None:
            # Kept in Contents/Resources/ (never Contents/MacOS/) and never
            # passed to codesign as a Mach-O binary so --deep --strict and
            # notarytool treat it as a sealed resource.
            helper_dest = resources / BNET_GAMELOGIN_NAME
            shutil.copy2(bnet_gamelogin_bin, helper_dest)
            helper_dest.chmod(0o644)
        info = macos_info(version)
        icon = root / "packaging/irori.icns"
        if icon.is_file():
            shutil.copy2(icon, resources)
            info["CFBundleIconFile"] = "irori.icns"
        with (staging / "Contents/Info.plist").open("wb") as file:
            plistlib.dump(info, file)
        # Sign nested helpers before the bundle. Signing CFBundleExecutable
        # directly promotes the operation to the whole app, so it must not run
        # while helpers are still unsigned (as they are on Intel builds).
        # Ad-hoc signatures are for local/CI validation, not distribution.
        identity = os.environ.get("IRORI_SIGN_IDENTITY", "-")
        for path in sign_targets:
            subprocess.run(macos_codesign_command(root, path, identity), check=True)
        subprocess.run(["codesign", "--verify", "--deep", "--strict", str(staging)], check=True)
        arch = macos_arch(destination / "irori")
        archive = output / f"Irori-{version}-macos-{arch}.zip"
        subprocess.run(["ditto", "-c", "-k", "--sequesterRsrc", "--keepParent", str(staging), str(archive)], check=True)
        if dmg:
            make_dmg(staging, output / f"Irori-{version}-macos-{arch}.dmg", identity)
    elif platform == "windows":
        assert bnet_gamelogin_bin is not None
        shutil.copy2(bnet_gamelogin_bin, staging / BNET_GAMELOGIN_NAME)
        for library in windows_runtime:
            shutil.copy2(library, staging / library.name)
        shutil.copy2(root / "packaging/install-windows.ps1", staging / "install.ps1")
        shutil.copy2(root / "packaging/app.irori.Irori.svg", staging / "irori.svg")
        shutil.copy2(root / "packaging/irori.ico", staging)
        shutil.copy2(root / "LICENSE", staging / "LICENSE.txt")
        archive = output / f"Irori-{version}-windows{name_suffix(arch)}.zip"
        with zipfile.ZipFile(archive, "x", zipfile.ZIP_DEFLATED) as zip_file:
            for file in staging.rglob("*"):
                if file.is_file():
                    zip_file.write(file, file.relative_to(output))
        if portable:
            make_portable_zip(staging, output / f"Irori-{version}-windows{name_suffix(arch)}-portable.zip")
    else:
        assert linux_session is not None
        shutil.copy2(linux_session, destination / linux_session.name)
        if bnet_gamelogin_bin is not None:
            helper_dest = staging / BNET_GAMELOGIN_NAME
            shutil.copy2(bnet_gamelogin_bin, helper_dest)
            helper_dest.chmod(0o644)
        shutil.copy2(root / "packaging/session/irori-session.desktop", staging)
        shutil.copy2(root / "packaging/app.irori.Irori.desktop", staging)
        shutil.copy2(root / "packaging/app.irori.Irori.svg", staging)
        shutil.copy2(root / "packaging/linux/app.irori.Irori.metainfo.xml", staging)
        shutil.copy2(root / "LICENSE", staging)
        archive = output / f"Irori-{version}-linux{name_suffix(linux_arch)}.tar.gz"
        with tarfile.open(archive, "x:gz") as tar:
            tar.add(staging, arcname="Irori")
        if appimage:
            make_appimage(root, binaries, output, version, linux_arch, aria2=aria2_bin,
                          bnet_gamelogin=bnet_gamelogin_bin)
    return archive


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--platform", choices=["linux", "macos", "windows"], required=True)
    parser.add_argument("--binary-dir", type=Path, default=Path("target/release"))
    parser.add_argument("--output", type=Path, default=Path("dist"))
    parser.add_argument("--dmg", action="store_true", help="macOS: also build a disk image")
    parser.add_argument("--appimage", action="store_true", help="Linux: also build an AppImage (needs appimagetool)")
    parser.add_argument("--portable", action="store_true", help="Windows: also build the portable zip")
    parser.add_argument("--aria2", type=Path, default=None,
                        help="Optional aria2c binary to bundle inside AppImage or macOS app")
    parser.add_argument("--bnet-gamelogin", type=Path, default=None,
                        help="Optional irori-bnet-gamelogin.exe helper (required on Windows unless in --binary-dir)")
    args = parser.parse_args()
    print(package(args.platform, args.binary_dir.resolve(), args.output.resolve(),
                  args.dmg, args.appimage, args.portable,
                  args.aria2.resolve() if args.aria2 else None,
                  args.bnet_gamelogin.resolve() if args.bnet_gamelogin else None))
