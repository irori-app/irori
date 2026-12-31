#!/usr/bin/env python3
"""Package already-built Irori binaries using only Python's standard library.

    cargo build --locked --release -p irori -p irori-sign-in
    python3 packaging/package.py --platform macos --binary-dir target/release --output dist

`--appimage` (Linux) also writes an AppImage with sharun and uruntime, and `--portable`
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


from macos_plist import WINDOWS_FILE_EXTENSIONS, macos_info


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

# The AppImage sets no LD_LIBRARY_PATH or LD_PRELOAD, so nothing leaks into
# the games Irori starts. Modern glibc hosts (glibc >= 2.39: Bazzite, Fedora,
# Arch, CachyOS, openSUSE, Debian 13+, Ubuntu 24.04+) run `usr/host/bin/irori`
# directly via the host dynamic linker and host glibc, finding the small set of
# non-core libraries in `usr/host/lib` through `$ORIGIN` `DT_RUNPATH`. Older
# glibc hosts (Ubuntu 22.04, Debian 12), musl systems (Alpine), and non-FHS
# hosts automatically fall back to `usr/bin/irori`, a hardlink to `usr/sharun`
# that runs `usr/shared/bin/irori` via `userland-execve` and bundled glibc 2.39
# + `cross-libc-dlopen.so`. Hardlinks between `usr/host/` and `usr/shared/`
# keep `/proc/self/exe` inside `$APPDIR` (for `Layout::AppImage` and adjacent
# helper lookup) with zero duplicate binary or library bytes in SquashFS.
# `irori-sign-in` stays an unwrapped ELF using host WebKitGTK: without it the
# window fails to start and Irori signs in through the browser instead.
APPIMAGE_RUN = """\
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
case "${IRORI_APPIMAGE_RUNTIME:-auto}" in
  host)
    exec "$here/usr/host/bin/irori" "$@" ;;
  bundled)
    exec "$here/usr/bin/irori" "$@" ;;
esac
if LD_BIND_NOW=1 "$here/usr/host/bin/irori" --version >/dev/null 2>&1; then
  exec "$here/usr/host/bin/irori" "$@"
fi
exec "$here/usr/bin/irori" "$@"
"""
# Libraries Irori must start without (AGENTS.md, "WebKitGTK must stay optional").
SIGN_IN_ONLY_LIBRARIES = ("libwebkit2gtk", "libjavascriptcoregtk", "libgtk-3", "libsoup")

# Core libc and GCC C/C++ runtime libraries excluded from `usr/host/lib` so the
# native host-glibc path always uses the host's own glibc and libgcc_s rather
# than shadowing them with Ubuntu 24.04 copies.
APPIMAGE_CORE_RUNTIME_PREFIXES = (
    "ld-linux",
    "ld64",
    "ld-musl",
    "libc.so.",
    "libm.so.",
    "libmvec.so.",
    "libdl.so.",
    "libpthread.so.",
    "librt.so.",
    "libresolv.so.",
    "libutil.so.",
    "libanl.so.",
    "libBrokenLocale.so.",
    "libthread_db.so.",
    "libnss_",
    "libgcc_s.so.",
    "libstdc++.so.",
)


def is_core_runtime_library(name: str) -> bool:
    """True when `name` belongs to the glibc or GCC runtime family that must
    stay on the host on the native host-glibc AppImage path."""
    return name.startswith(APPIMAGE_CORE_RUNTIME_PREFIXES)

# Dynamic linkers bundled into `usr/shared/lib` so `sharun` runs glibc-built
# binaries across glibc versions and musl distributions (such as Alpine).
LINUX_INTERPRETERS = {
    "x86_64": "ld-linux-x86-64.so.2",
    "aarch64": "ld-linux-aarch64.so.1",
}

# Virtual kernel DSOs, GPU/Vulkan/OpenGL driver libraries, and Wayland client
# libraries that must stay on the host (never bundled into `usr/shared/lib`).
# Host Mesa Vulkan ICDs (`libvulkan_radeon.so`, `libvulkan_intel.so`,
# `libvulkan_lvp.so`) directly link `libwayland-client.so.0` and require newer
# Wayland symbols (such as `wl_display_create_queue_with_name` and
# `wl_fixes_interface` in Wayland 1.23+/1.24+), so bundling an older
# `libwayland-client.so.0` shadows the host copy and breaks Vulkan ICD loading.
# Keeping Wayland and GPU libraries on the host lets `irori` and host Mesa
# share the host copy (bridged across glibc/musl by `cross-libc-dlopen` with
# bundled glibc >= 2.36 for native `DT_RELR` support).
APPIMAGE_HOST_ONLY = frozenset({
    "linux-vdso.so.1", "linux-vdso64.so.1",
    "libGL.so.1", "libEGL.so.1", "libGLESv2.so.2", "libGLdispatch.so.0", "libGLX.so.0",
    "libOpenGL.so.0", "libglapi.so.0", "libgbm.so.1", "libdrm.so.2",
    "libvulkan.so.1",
    "libwayland-client.so.0", "libwayland-egl.so.1",
})
# Symbol version proving bundled glibc >= 2.36 with native `DT_RELR` support.
SHARUN_REQUIRED_GLIBC_VERSION = "GLIBC_ABI_DT_RELR"

# Wrapper for an AppImage-bundled `aria2c` linked against OpenSSL 3. aria2 loads
# OpenSSL's `legacy` provider at startup (`OSSL_PROVIDER_load(NULL, "legacy")`),
# which fails on non-Ubuntu distros if `libcrypto.so.3` searches Ubuntu's
# compiled-in `MODULESDIR`. `SHARUN_EXTRA_LIBRARY_PATH` is consumed and unset by
# `sharun` before exec, and OpenSSL variables stay scoped to the `aria2c` child
# so `irori` and launched games are completely untouched.
ARIA2_APPIMAGE_RUN = """\
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
export SHARUN_EXTRA_LIBRARY_PATH="$here/../lib/aria2"
export OPENSSL_MODULES="$here/../lib/aria2/ossl-modules"
export OPENSSL_CONF=/dev/null
export CROSS_LIBC_DLOPEN=0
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
exec "$here/../sharun" aria2c-bin "$@"
"""
ARIA2_PRIVATE_RUN = """\
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
export SHARUN_EXTRA_LIBRARY_PATH="$here/../lib/aria2"
export CROSS_LIBC_DLOPEN=0
exec "$here/../sharun" aria2c-bin "$@"
"""
# The build system's root; tests point it at a folder of stand-in libraries.
SYSTEM_ROOT = Path("/")
LINUX_TRIPLETS = {"x86_64": "x86_64-linux-gnu", "aarch64": "aarch64-linux-gnu"}

# ELF machine numbers, and the names Linux gives those architectures
# (`uname -m`, which AppImages use too).
ELF_X86_64, ELF_AARCH64 = 62, 183
LINUX_ARCHES = {ELF_X86_64: "x86_64", ELF_AARCH64: "aarch64"}
PT_LOAD, PT_DYNAMIC = 1, 2
DT_NEEDED, DT_STRTAB = 1, 5
DT_VERDEF, DT_VERDEFNUM = 0x6FFFFFFC, 0x6FFFFFFD
VER_FLG_BASE = 1


def elf_machine(binary: Path) -> int:
    """The machine a 64-bit little-endian ELF executable is built for."""
    with binary.open("rb") as file:
        header = file.read(20)
    if len(header) < 20 or header[:4] != b"\x7fELF" or header[4] != 2 or header[5] != 1:
        raise ValueError(f"Not a 64-bit Linux executable: {binary}")
    return struct.unpack_from("<H", header, 18)[0]


def _elf_vaddr_to_offset(loads: list[tuple[int, int, int]], vaddr: int) -> int | None:
    return next(
        (offset + vaddr - address for address, offset, size in loads
         if address <= vaddr < address + size),
        None,
    )


def _elf_dynamic_view(binary: Path) -> tuple[bytes, list[tuple[int, int, int]], list[tuple[int, int]], int] | None:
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
        return None
    entries: list[tuple[int, int]] = []
    for at in range(0, dynamic[1], 16):
        tag, value = struct.unpack_from("<qQ", data, dynamic[0] + at)
        if tag == 0:
            break
        entries.append((tag, value))
    strtab = next((value for tag, value in entries if tag == DT_STRTAB), None)
    base = _elf_vaddr_to_offset(loads, strtab) if strtab is not None else None
    if base is None:
        raise ValueError(f"No dynamic string table in {binary}")
    return data, loads, entries, base


def elf_needed(binary: Path) -> list[str]:
    """The libraries a 64-bit little-endian ELF executable links (`DT_NEEDED`)."""
    view = _elf_dynamic_view(binary)
    if view is None:
        return []
    data, _, entries, base = view
    return [data[base + value:data.index(b"\0", base + value)].decode() for tag, value in entries if tag == DT_NEEDED]


def elf_verdefs(binary: Path) -> set[str]:
    """Symbol version names defined by a 64-bit little-endian ELF (`DT_VERDEF`)."""
    view = _elf_dynamic_view(binary)
    if view is None:
        return set()
    data, loads, entries, strtab_base = view
    verdef_vaddr = next((value for tag, value in entries if tag == DT_VERDEF), None)
    verdef_num = next((value for tag, value in entries if tag == DT_VERDEFNUM), None)
    if verdef_vaddr is None or not verdef_num:
        return set()
    offset = _elf_vaddr_to_offset(loads, verdef_vaddr)
    if offset is None:
        return set()
    versions: set[str] = set()
    pos = offset
    for _ in range(verdef_num):
        if pos + 20 > len(data):
            break
        vd_version, vd_flags, _, vd_cnt, _, vd_aux, vd_next = struct.unpack_from("<HHHHIII", data, pos)
        if vd_version != 1:
            break
        if not (vd_flags & VER_FLG_BASE) and vd_cnt > 0 and vd_aux:
            aux_pos = pos + vd_aux
            if aux_pos + 8 <= len(data):
                vda_name, _ = struct.unpack_from("<II", data, aux_pos)
                name_start = strtab_base + vda_name
                if name_start < len(data):
                    name_end = data.index(b"\0", name_start)
                    versions.add(data[name_start:name_end].decode())
        if not vd_next:
            break
        pos += vd_next
    return versions


def validate_sharun_glibc(libraries: dict[str, Path]) -> None:
    """Require bundled glibc >= 2.36 (`GLIBC_ABI_DT_RELR`) for `sharun` AppImages.

    Modern distributions compile shared libraries (Wayland, Vulkan ICDs, LLVM)
    with `-Wl,-z,pack-relative-relocs` (`DT_RELR`). When `cross-libc-dlopen.so`
    strips `DT_VERNEED`, glibc <= 2.35 ignores `DT_RELR` and segfaults on
    unrelocated pointers.
    """
    libc = libraries.get("libc.so.6")
    if libc is None:
        return
    if SHARUN_REQUIRED_GLIBC_VERSION not in elf_verdefs(libc.resolve()):
        raise RuntimeError(
            f"Bundled {libc} lacks {SHARUN_REQUIRED_GLIBC_VERSION} (glibc < 2.36). "
            "Package the sharun AppImage on glibc >= 2.36 (for example Ubuntu 24.04+) "
            "so host DT_RELR libraries (Vulkan ICDs, Wayland, libffi) do not segfault."
        )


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


def find_system_library(name: str, arch: str, extra_dirs: tuple[Path, ...] = ()) -> Path:
    """The build system's copy of the library `name` (a soname)."""
    triplet = LINUX_TRIPLETS[arch]
    candidates = [
        *(directory / name for directory in extra_dirs),
        *(SYSTEM_ROOT / directory / name
          for directory in (f"usr/lib/{triplet}", f"lib/{triplet}", "usr/lib64", "lib64", "usr/lib", "lib")),
    ]
    for candidate in candidates:
        if candidate.is_file():
            return candidate
    raise FileNotFoundError(f"The AppImage bundles {name}, but this system has none. Install it "
                            "(see the Linux system libraries in .github/workflows/release.yml).")


def _validate_elf_arch(binary: Path, arch: str, label: str) -> None:
    found = LINUX_ARCHES.get(elf_machine(binary))
    if found != arch:
        raise ValueError(f"{label} is {found or 'unsupported'}, but the AppImage is {arch}: {binary}")


def _collect_sharun_libraries(binaries: list[Path], arch: str,
                              already_bundled: frozenset[str] = frozenset(),
                              include_interpreter: bool = True) -> dict[str, Path]:
    """Walk the transitive `DT_NEEDED` closure of `binaries` for `sharun`.
    Refuses WebKitGTK/GTK3/libsoup anywhere in the closure and leaves host GPU
    and Wayland libraries (`APPIMAGE_HOST_ONLY`) on the host."""
    bundled: dict[str, Path] = {}
    pending: list[tuple[str, str, tuple[Path, ...]]] = []
    if include_interpreter:
        interp = LINUX_INTERPRETERS[arch]
        pending.append(("sharun", interp, ()))
    for binary in binaries:
        pending.extend((binary.name, name, ()) for name in elf_needed(binary))
    while pending:
        parent, name, extra_dirs = pending.pop()
        if name.startswith(SIGN_IN_ONLY_LIBRARIES):
            raise RuntimeError(
                f"{parent} links {name}, so it would not start without WebKitGTK. "
                "Only irori-sign-in may link it."
            )
        if name in APPIMAGE_HOST_ONLY or name in already_bundled or name in bundled:
            continue
        found = find_system_library(name, arch, extra_dirs=extra_dirs)
        bundled[name] = found
        resolved = found.resolve()
        next_extra = (resolved.parent,) if resolved.parent.is_dir() else ()
        pending.extend((name, needed, next_extra) for needed in elf_needed(resolved))
    return bundled


def appimage_libraries(binaries: Path | list[Path], arch: str) -> dict[str, Path]:
    """All shared libraries (plus the dynamic linker) `sharun` must carry in
    `usr/shared/lib` for `binaries`."""
    targets = [binaries] if isinstance(binaries, Path) else list(binaries)
    bundled = _collect_sharun_libraries(
        targets,
        arch,
        include_interpreter=True,
    )
    validate_sharun_glibc(bundled)
    return bundled


def aria2_appimage_libraries(binary: Path, arch: str,
                             shared: dict[str, Path] | None = None) -> dict[str, Path]:
    """Private shared libraries an AppImage-bundled `aria2c` carries in
    `usr/lib/aria2` (anything beyond what `usr/shared/lib` already holds)."""
    return _collect_sharun_libraries(
        [binary],
        arch,
        already_bundled=frozenset(shared or ()),
        include_interpreter=False,
    )


def sharun_binary(arch: str) -> Path:
    """Pinned `sharun` binary (`IRORI_SHARUN` or `sharun` on PATH)."""
    raw = os.environ.get("IRORI_SHARUN") or shutil.which("sharun")
    if not raw:
        raise FileNotFoundError("Install sharun or set IRORI_SHARUN to build the AppImage.")
    path = Path(raw)
    if not path.is_file():
        raise FileNotFoundError(f"IRORI_SHARUN does not exist: {path}")
    _validate_elf_arch(path, arch, "sharun")
    return path


def uruntime_binary(arch: str) -> Path:
    """Pinned `uruntime` binary (`IRORI_URUNTIME` or `uruntime` on PATH)."""
    raw = os.environ.get("IRORI_URUNTIME") or shutil.which("uruntime")
    if not raw:
        raise FileNotFoundError("Install uruntime or set IRORI_URUNTIME to build the AppImage.")
    path = Path(raw)
    if not path.is_file():
        raise FileNotFoundError(f"IRORI_URUNTIME does not exist: {path}")
    _validate_elf_arch(path, arch, "uruntime")
    return path


def cross_libc_dlopen_library(arch: str) -> Path | None:
    """Optional `cross-libc-dlopen.so` (`IRORI_CROSS_LIBC_DLOPEN`) preloaded via
    `usr/.preload` so bundled glibc can `dlopen` host Vulkan drivers across
    newer glibc and musl distributions without leaking `LD_PRELOAD`."""
    raw = os.environ.get("IRORI_CROSS_LIBC_DLOPEN", "").strip()
    if not raw:
        return None
    path = Path(raw)
    if not path.is_file():
        raise FileNotFoundError(f"IRORI_CROSS_LIBC_DLOPEN does not exist: {path}")
    _validate_elf_arch(path, arch, "cross-libc-dlopen.so")
    return path


def patchelf_command() -> str:
    """`patchelf` (`IRORI_PATCHELF` or `patchelf` on PATH) for stamping
    `$ORIGIN` `DT_RUNPATH` on the native host-glibc AppImage path."""
    tool = os.environ.get("IRORI_PATCHELF") or shutil.which("patchelf")
    if not tool:
        raise FileNotFoundError("Install patchelf or set IRORI_PATCHELF to build the AppImage.")
    return tool


def mksquashfs_command() -> str:
    """`mksquashfs` (`IRORI_MKSQUASHFS` or `mksquashfs` on PATH)."""
    tool = os.environ.get("IRORI_MKSQUASHFS") or shutil.which("mksquashfs")
    if not tool:
        raise FileNotFoundError("Install squashfs-tools (mksquashfs) or set IRORI_MKSQUASHFS to build the AppImage.")
    return tool


def zsyncmake_command() -> str:
    """`zsyncmake` (`IRORI_ZSYNCMAKE` or `zsyncmake` on PATH)."""
    tool = os.environ.get("IRORI_ZSYNCMAKE") or shutil.which("zsyncmake")
    if not tool:
        raise FileNotFoundError("Install zsync (zsyncmake) or set IRORI_ZSYNCMAKE to build the AppImage.")
    return tool


def bundle_sharun_libraries(appdir: Path, libraries: dict[str, Path], arch: str,
                            cross_libc_dlopen: Path | None = None,
                            patchelf: str | None = None) -> None:
    """Copy `libraries` into `usr/shared/lib`, hardlink non-core libraries into
    `usr/host/lib` with `$ORIGIN` `DT_RUNPATH`, and write `lib.path` for
    `sharun`. Never sets `LD_LIBRARY_PATH` or `LD_PRELOAD`."""
    lib = appdir / "usr/shared/lib"
    host_lib = appdir / "usr/host/lib"
    lib.mkdir(parents=True, exist_ok=True)
    host_lib.mkdir(parents=True, exist_ok=True)
    interpreter = LINUX_INTERPRETERS[arch]
    for name, path in sorted(libraries.items()):
        target = lib / name
        shutil.copyfile(path.resolve(), target)
        target.chmod(0o755 if name == interpreter else 0o644)
        if not is_core_runtime_library(name):
            if patchelf is not None:
                # Stamp DT_RUNPATH before hardlinking so both paths share one inode.
                subprocess.run([patchelf, "--set-rpath", "$ORIGIN", str(target)], check=True)
            os.link(target, host_lib / name)
    if cross_libc_dlopen is not None:
        preload_lib = lib / "cross-libc-dlopen.so"
        shutil.copyfile(cross_libc_dlopen.resolve(), preload_lib)
        preload_lib.chmod(0o644)
        (appdir / "usr/.preload").write_text("cross-libc-dlopen.so\n")
        # `cross-libc-dlopen.so` resolves bundled libraries under `$APPDIR/lib`.
        (appdir / "lib").symlink_to("usr/shared/lib")
    (lib / "lib.path").write_text("+\n")


def find_openssl_legacy_provider(libcrypto: Path, arch: str) -> Path:
    """Locate OpenSSL 3's `ossl-modules/legacy.so` matching `libcrypto`."""
    beside = libcrypto.resolve().parent / "ossl-modules/legacy.so"
    if beside.is_file():
        return beside
    return find_system_library("ossl-modules/legacy.so", arch)


def bundle_aria2_appimage(appdir: Path, aria2: Path, arch: str,
                          shared: dict[str, Path]) -> None:
    """Bundle `aria2c` under `sharun` with its own isolated `usr/lib/aria2`
    directory so `irori` never loads aria2's OpenSSL libraries."""
    _validate_elf_arch(aria2, arch, "aria2c")
    libraries = aria2_appimage_libraries(aria2, arch, shared=shared)
    if not libraries:
        target_bin = appdir / "usr/shared/bin/aria2c"
        shutil.copy2(aria2, target_bin)
        target_bin.chmod(0o755)
        os.link(appdir / "usr/sharun", appdir / "usr/bin/aria2c")
        return
    lib_dir = appdir / "usr/lib/aria2"
    lib_dir.mkdir(parents=True, exist_ok=True)
    for name, path in sorted(libraries.items()):
        target = lib_dir / name
        shutil.copyfile(path.resolve(), target)
        target.chmod(0o644)
    real_bin = appdir / "usr/shared/bin/aria2c-bin"
    shutil.copy2(aria2, real_bin)
    real_bin.chmod(0o755)
    wrapper = appdir / "usr/bin/aria2c"
    if "libcrypto.so.3" in libraries:
        legacy_src = find_openssl_legacy_provider(libraries["libcrypto.so.3"], arch)
        modules_dir = lib_dir / "ossl-modules"
        modules_dir.mkdir(parents=True, exist_ok=True)
        legacy_dst = modules_dir / "legacy.so"
        shutil.copyfile(legacy_src.resolve(), legacy_dst)
        legacy_dst.chmod(0o644)
        wrapper.write_text(ARIA2_APPIMAGE_RUN)
    else:
        wrapper.write_text(ARIA2_PRIVATE_RUN)
    wrapper.chmod(0o755)


def appimage_update_information(arch: str) -> str:
    """Where AppImageUpdate finds new versions: the GitHub release marked
    latest, and its AppImage for the same architecture."""
    return f"gh-releases-zsync|irori-app|irori|latest|Irori-*-{arch}.AppImage.zsync"


def make_appimage(root: Path, binaries: list[Path], output: Path, version: str, arch: str,
                  aria2: Path | None = None, bnet_gamelogin: Path | None = None) -> Path:
    """`Irori-X.Y.Z-<arch>.AppImage` and, for AppImageUpdate, its `.zsync`.
    Staged with `sharun` (`usr/sharun` + hardlinks in `usr/bin`) and assembled
    with `uruntime` + SquashFS (`zstd`, 128 KiB blocks)."""
    appimage = output / f"Irori-{version}-{arch}.AppImage"
    if appimage.exists():
        raise FileExistsError(f"Never overwriting {appimage}")
    sharun = sharun_binary(arch)
    runtime = uruntime_binary(arch)
    cross_libc = cross_libc_dlopen_library(arch)
    patchelf = patchelf_command()
    mksquashfs = mksquashfs_command()
    zsyncmake = zsyncmake_command()
    with tempfile.TemporaryDirectory() as temporary:
        tmp = Path(temporary)
        appdir = tmp / "Irori.AppDir"
        for directory in ("usr/bin", "usr/shared/bin", "usr/shared/lib",
                          "usr/host/bin", "usr/host/lib",
                          "usr/share/applications", "usr/share/icons/hicolor/scalable/apps",
                          "usr/share/metainfo", "usr/share/doc/irori"):
            (appdir / directory).mkdir(parents=True)
        sharun_dst = appdir / "usr/sharun"
        shutil.copyfile(sharun.resolve(), sharun_dst)
        sharun_dst.chmod(0o755)
        if not any(binary.name == "irori-ext-host" for binary in binaries):
            raise FileNotFoundError("The AppImage requires irori-ext-host alongside irori.")
        wrapped_binaries: list[Path] = []
        for binary in binaries:
            if binary.name == "irori-sign-in":
                # Keep `irori-sign-in` unwrapped so it uses host WebKitGTK/GTK3.
                dst = appdir / "usr/bin" / binary.name
                shutil.copy2(binary, dst)
                dst.chmod(0o755)
                os.link(dst, appdir / "usr/host/bin" / binary.name)
            else:
                real_dst = appdir / "usr/shared/bin" / binary.name
                shutil.copy2(binary, real_dst)
                real_dst.chmod(0o755)
                subprocess.run([patchelf, "--set-rpath", "$ORIGIN/../lib", str(real_dst)], check=True)
                os.link(sharun_dst, appdir / "usr/bin" / binary.name)
                os.link(real_dst, appdir / "usr/host/bin" / binary.name)
                wrapped_binaries.append(binary)
        closure_roots = list(wrapped_binaries)
        if cross_libc is not None:
            closure_roots.append(cross_libc)
        shared_libs = appimage_libraries(closure_roots, arch)
        bundle_sharun_libraries(
            appdir, shared_libs, arch, cross_libc_dlopen=cross_libc, patchelf=patchelf
        )
        if aria2 is not None:
            bundle_aria2_appimage(appdir, aria2, arch, shared=shared_libs)
            (appdir / "usr/host/bin/aria2c").symlink_to("../../bin/aria2c")
        if bnet_gamelogin is not None:
            libexec = appdir / "usr/libexec/irori"
            libexec.mkdir(parents=True, exist_ok=True)
            helper_dst = libexec / BNET_GAMELOGIN_NAME
            shutil.copy2(bnet_gamelogin, helper_dst)
            helper_dst.chmod(0o644)
            (appdir / "usr/host/libexec").symlink_to("../libexec")
        shutil.copy2(root / "packaging/app.irori.Irori.desktop", appdir / "usr/share/applications/app.irori.Irori.desktop")
        shutil.copy2(root / "packaging/app.irori.Irori.svg", appdir / "usr/share/icons/hicolor/scalable/apps/app.irori.Irori.svg")
        shutil.copy2(root / "packaging/linux/app.irori.Irori.metainfo.xml", appdir / "usr/share/metainfo")
        shutil.copy2(root / "LICENSE", appdir / "usr/share/doc/irori/LICENSE")
        # Desktop integrations read these from the AppDir's top.
        (appdir / "app.irori.Irori.desktop").symlink_to("usr/share/applications/app.irori.Irori.desktop")
        (appdir / "app.irori.Irori.svg").symlink_to("usr/share/icons/hicolor/scalable/apps/app.irori.Irori.svg")
        (appdir / ".DirIcon").symlink_to("app.irori.Irori.svg")
        run = appdir / "AppRun"
        run.write_text(APPIMAGE_RUN)
        run.chmod(0o755)

        runtime_copy = tmp / f"uruntime-{arch}"
        shutil.copyfile(runtime.resolve(), runtime_copy)
        runtime_copy.chmod(0o755)
        subprocess.run(
            [str(runtime_copy), "--appimage-addupdinfo", appimage_update_information(arch)],
            check=True,
        )
        # zstd in 128 KiB blocks: smaller than xz and quicker to start than
        # larger blocks.
        squashfs = tmp / f"Irori-{version}-{arch}.squashfs"
        subprocess.run(
            [mksquashfs, str(appdir), str(squashfs), "-root-owned", "-noappend", "-comp", "zstd", "-b", "128K"],
            check=True,
        )
        if not squashfs.is_file():
            raise RuntimeError(f"mksquashfs did not write {squashfs}")
        with appimage.open("wb") as out_file:
            for part in (runtime_copy, squashfs):
                with part.open("rb") as src_file:
                    shutil.copyfileobj(src_file, out_file)
        appimage.chmod(0o755)
        zsync_path = appimage.with_name(appimage.name + ".zsync")
        subprocess.run(
            [zsyncmake, "-u", appimage.name, "-o", str(zsync_path), str(appimage)],
            check=True,
            cwd=output,
        )
    if not appimage.is_file():
        raise RuntimeError(f"Failed to write {appimage}")
    if not appimage.with_name(appimage.name + ".zsync").is_file():
        raise RuntimeError(f"zsyncmake wrote no {appimage.name}.zsync, so AppImageUpdate would find "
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
            bnet_gamelogin: Path | None = None, appimage_only: bool = False,
            version_override: str | None = None, compresslevel: int = 9) -> Path:
    """Package the binaries and return the archive (or the AppImage when
    `appimage_only` is set). Next to it, `dmg` also writes a macOS disk image,
    `appimage` a Linux AppImage and `portable` a portable Windows zip."""
    if not 1 <= compresslevel <= 9:
        raise ValueError(f"compresslevel must be between 1 and 9, got {compresslevel}")
    if appimage_only:
        appimage = True
    if dmg and platform != "macos" or appimage and platform != "linux" or portable and platform != "windows":
        raise ValueError("--dmg is for macOS, --appimage for Linux and --portable for Windows")
    root = Path(__file__).resolve().parent.parent
    version = version_override or tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["version"]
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
    linux_session = binary_dir / "irori-session" if (platform == "linux" and not appimage_only) else None
    if linux_session is not None and not linux_session.is_file():
        raise FileNotFoundError(f"Build irori-session first for Linux packages: {linux_session}")
    linux_arch = (
        validate_linux([*binaries, linux_session] if linux_session is not None else binaries)
        if platform == "linux"
        else None
    )
    if platform == "linux" and bnet_gamelogin_bin is not None:
        validate_bnet_gamelogin_x64(bnet_gamelogin_bin)
    if appimage:
        assert linux_arch is not None
        sharun_binary(linux_arch)
        uruntime_binary(linux_arch)
        cross_libc_dlopen_library(linux_arch)
        patchelf_command()
        mksquashfs_command()
        zsyncmake_command()
    if appimage_only:
        assert linux_arch is not None
        output.mkdir(parents=True, exist_ok=True)
        return make_appimage(
            root, binaries, output, version, linux_arch, aria2=aria2_bin,
            bnet_gamelogin=bnet_gamelogin_bin,
        )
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
        with tarfile.open(archive, "x:gz", compresslevel=compresslevel) as tar:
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
    parser.add_argument("--appimage", action="store_true",
                        help="Linux: also build an AppImage (needs sharun, uruntime, patchelf, mksquashfs, zsyncmake)")
    parser.add_argument("--appimage-only", action="store_true",
                        help="Linux: build only the AppImage and .zsync without a tarball or irori-session")
    parser.add_argument("--version", default=None,
                        help="Override workspace version (for repackaging an already-published tag)")
    parser.add_argument("--portable", action="store_true", help="Windows: also build the portable zip")
    parser.add_argument("--aria2", type=Path, default=None,
                        help="Optional aria2c binary to bundle inside AppImage or macOS app")
    parser.add_argument("--bnet-gamelogin", type=Path, default=None,
                        help="Optional irori-bnet-gamelogin.exe helper (required on Windows unless in --binary-dir)")
    parser.add_argument("--compresslevel", type=int, choices=range(1, 10), default=9,
                        help="Gzip compression level (1-9) for Linux .tar.gz archives (default: 9)")
    args = parser.parse_args()
    print(package(args.platform, args.binary_dir.resolve(), args.output.resolve(),
                  args.dmg, args.appimage, args.portable,
                  args.aria2.resolve() if args.aria2 else None,
                  args.bnet_gamelogin.resolve() if args.bnet_gamelogin else None,
                  appimage_only=args.appimage_only,
                  version_override=args.version,
                  compresslevel=args.compresslevel))
