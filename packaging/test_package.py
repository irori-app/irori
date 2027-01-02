"""Packaging regressions that can run on every build host."""
import json
import os
from pathlib import Path
import plistlib
import re
import struct
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import unittest
from unittest.mock import patch
import zipfile

import package
import release_manifests

# AppDirs hold relative symlinks (`app.irori.Irori.desktop`, `.DirIcon`), which Windows
# can't follow; AppImages are only built on Linux.
needs_posix_links = unittest.skipIf(os.name == "nt", "AppDirs need POSIX symlinks")


def write_pe(path: Path, machine: int = 0x8664) -> None:
    data = bytearray(70)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 60, 64)
    data[64:68] = b"PE\0\0"
    struct.pack_into("<H", data, 68, machine)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


def write_elf(path: Path, needed: list[str], machine: int = package.ELF_X86_64,
              verdefs: tuple[str, ...] | list[str] = ()) -> None:
    """A minimal executable header for `machine` that links `needed` and
    optionally defines `verdefs` (`DT_VERDEF`)."""
    base, phoff, phnum = 0x400000, 64, 2
    strtab = b"\0" + b"".join(name.encode() + b"\0" for name in (*needed, *verdefs))
    strtab_offset = phoff + 56 * phnum
    names, at = [], 1
    for name in needed:
        names.append(at)
        at += len(name) + 1
    verdef_names = []
    for name in verdefs:
        verdef_names.append(at)
        at += len(name) + 1
    verdef_offset = strtab_offset + len(strtab)
    verdef_bytes = bytearray()
    for idx, name_off in enumerate(verdef_names):
        entry_size = 20 + 8
        vd_next = entry_size if idx + 1 < len(verdef_names) else 0
        verdef_bytes += struct.pack("<HHHHIII", 1, 0, idx + 2, 1, 0, 20, vd_next)
        verdef_bytes += struct.pack("<II", name_off, 0)
    dynamic_offset = verdef_offset + len(verdef_bytes)
    dynamic = b"".join(struct.pack("<qQ", package.DT_NEEDED, offset) for offset in names)
    dynamic += struct.pack("<qQ", package.DT_STRTAB, base + strtab_offset)
    if verdef_names:
        dynamic += struct.pack("<qQ", package.DT_VERDEF, base + verdef_offset)
        dynamic += struct.pack("<qQ", package.DT_VERDEFNUM, len(verdef_names))
    dynamic += struct.pack("<qQ", 0, 0)
    size = dynamic_offset + len(dynamic)
    header = bytearray(64)
    header[:6] = b"\x7fELF\x02\x01"
    struct.pack_into("<H", header, 18, machine)
    struct.pack_into("<Q", header, 32, phoff)
    struct.pack_into("<HH", header, 54, 56, phnum)
    load = struct.pack("<IIQQQQQQ", package.PT_LOAD, 5, 0, base, base, size, size, 0x1000)
    dyn = struct.pack("<IIQQQQQQ", package.PT_DYNAMIC, 6, dynamic_offset, base + dynamic_offset,
                      base + dynamic_offset, len(dynamic), len(dynamic), 8)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(bytes(header) + load + dyn + strtab + bytes(verdef_bytes) + dynamic)


class LinuxPackagingTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.binaries = self.root / "built binaries"
        write_elf(self.binaries / "irori", ["libxkbcommon.so.0", "libc.so.6"])
        write_elf(self.binaries / "irori-sign-in", ["libwebkit2gtk-4.1.so.0", "libgtk-3.so.0", "libc.so.6"])
        write_elf(self.binaries / "irori-ext-host", ["libc.so.6"])
        write_elf(self.binaries / "irori-session", ["libc.so.6"])
        self.sharun = self.root / "sharun-x86_64-lite"
        write_elf(self.sharun, [])
        self.uruntime = self.root / "uruntime-appimage-squashfs-lite-x86_64"
        write_elf(self.uruntime, [])
        self.cross_libc = self.root / "x86_64-cross-libc-dlopen.so"
        write_elf(self.cross_libc, ["libdl.so.2", "libc.so.6"])
        self.patchelf = self.root / "patchelf"
        self.patchelf.write_text("")
        self.mksquashfs = self.root / "mksquashfs"
        self.mksquashfs.write_text("")
        self.zsyncmake = self.root / "zsyncmake"
        self.zsyncmake.write_text("")
        environment = patch.dict(os.environ, {
            "IRORI_SHARUN": str(self.sharun),
            "IRORI_URUNTIME": str(self.uruntime),
            "IRORI_CROSS_LIBC_DLOPEN": str(self.cross_libc),
            "IRORI_PATCHELF": str(self.patchelf),
            "IRORI_MKSQUASHFS": str(self.mksquashfs),
            "IRORI_ZSYNCMAKE": str(self.zsyncmake),
        })
        environment.start()
        self.addCleanup(environment.stop)
        # The build system's libraries, as Ubuntu 24.04 lays them out (glibc >= 2.36).
        self.system = self.root / "system"
        lib = self.system / "usr/lib/x86_64-linux-gnu"
        write_elf(self.system / "lib64/ld-linux-x86-64.so.2", [])
        write_elf(lib / "libc.so.6", ["ld-linux-x86-64.so.2"], verdefs=["GLIBC_2.39", "GLIBC_ABI_DT_RELR"])
        write_elf(lib / "libdl.so.2", ["libc.so.6"])
        write_elf(lib / "libffi.so.8", ["libc.so.6"])
        write_elf(lib / "libwayland-client.so.0", ["libffi.so.8", "libc.so.6"])
        write_elf(lib / "libwayland-egl.so.1", ["libc.so.6"])
        write_elf(lib / "libxkbcommon.so.0.0.0", ["libc.so.6"])
        if os.name != "nt":
            (lib / "libxkbcommon.so.0").symlink_to("libxkbcommon.so.0.0.0")
        else:
            # Windows can't make the soname link without privileges; a copy
            # stands in for it.
            write_elf(lib / "libxkbcommon.so.0", ["libc.so.6"])
        write_elf(lib / "libxkbcommon-x11.so.0", ["libxcb.so.1", "libxcb-xkb.so.1", "libxkbcommon.so.0", "libc.so.6"])
        write_elf(lib / "libxcb.so.1", ["libc.so.6"])
        write_elf(self.system / "lib/x86_64-linux-gnu/libxcb-xkb.so.1", ["libxcb.so.1", "libc.so.6"])
        write_elf(lib / "libudev.so.1", ["libc.so.6"])
        write_elf(lib / "libfontconfig.so.1", ["libc.so.6"])
        write_elf(lib / "libgcc_s.so.1", ["libc.so.6"])
        write_elf(lib / "libz.so.1", ["libc.so.6"])
        write_elf(lib / "libstdc++.so.6", ["libc.so.6"])
        arm_lib = self.system / "usr/lib/aarch64-linux-gnu"
        write_elf(self.system / "lib/ld-linux-aarch64.so.1", [], machine=package.ELF_AARCH64)
        write_elf(arm_lib / "libc.so.6", ["ld-linux-aarch64.so.1"], machine=package.ELF_AARCH64,
                  verdefs=["GLIBC_2.39", "GLIBC_ABI_DT_RELR"])
        write_elf(arm_lib / "libdl.so.2", ["libc.so.6"], machine=package.ELF_AARCH64)
        write_elf(arm_lib / "libffi.so.8", ["libc.so.6"], machine=package.ELF_AARCH64)
        write_elf(arm_lib / "libwayland-client.so.0", ["libffi.so.8", "libc.so.6"], machine=package.ELF_AARCH64)
        write_elf(arm_lib / "libwayland-egl.so.1", ["libc.so.6"], machine=package.ELF_AARCH64)
        write_elf(arm_lib / "libxkbcommon.so.0", ["libc.so.6"], machine=package.ELF_AARCH64)
        system_root = patch.object(package, "SYSTEM_ROOT", self.system)
        system_root.start()
        self.addCleanup(system_root.stop)
        self.zsync = True

    def build_appimage(self, aria2: Path | None = None, bnet_gamelogin: Path | None = None,
                       appimage_only: bool = False, version_override: str | None = None):
        """Package with stand-in patchelf, uruntime, mksquashfs, and zsyncmake;
        returns the tarball (or AppImage when `appimage_only=True`) and what
        the AppDir and commands looked like."""
        seen: dict = {"commands": [], "patchelf": []}

        def fake_run(command, check, env=None, cwd=None):
            seen["commands"].append(command)
            if command[0] == str(self.patchelf):
                seen["patchelf"].append(command)
                return subprocess.CompletedProcess(command, 0)
            if "--appimage-addupdinfo" in command:
                seen["addupdinfo"] = command
                return subprocess.CompletedProcess(command, 0)
            if command[0] == str(self.mksquashfs):
                appdir, squashfs = Path(command[1]), Path(command[2])
                seen["mksquashfs"] = command
                seen["files"] = {
                    p.relative_to(appdir).as_posix(): p for p in appdir.rglob("*")
                }
                seen["inodes"] = {
                    rel: p.stat().st_ino
                    for rel, p in seen["files"].items()
                    if p.is_file() and not p.is_symlink()
                }
                seen["modes"] = {
                    rel: p.stat().st_mode
                    for rel, p in seen["files"].items()
                    if p.is_file() and not p.is_symlink()
                }
                seen["symlinks"] = {
                    rel: os.readlink(p)
                    for rel, p in seen["files"].items()
                    if p.is_symlink()
                }
                seen["desktop"] = (appdir / "app.irori.Irori.desktop").read_text()
                seen["icon"] = (appdir / ".DirIcon").read_bytes()
                seen["run"] = ((appdir / "AppRun").read_text(), (appdir / "AppRun").stat().st_mode)
                seen["lib_path"] = (appdir / "usr/shared/lib/lib.path").read_text()
                preload = appdir / "usr/.preload"
                seen["preload"] = preload.read_text() if preload.is_file() else None
                aria2_run = appdir / "usr/bin/aria2c"
                if aria2_run.is_file() and aria2_run.stat().st_ino != (appdir / "usr/sharun").stat().st_ino:
                    seen["aria2_run"] = aria2_run.read_text()
                squashfs.write_bytes(b"hsqsFAKE")
                return subprocess.CompletedProcess(command, 0)
            if command[0] == str(self.zsyncmake):
                seen["zsyncmake"] = command
                seen["zsync_cwd"] = cwd
                zsync_out = Path(command[command.index("-o") + 1])
                if self.zsync:
                    zsync_out.write_text("zsync: 0.6.2\n")
                return subprocess.CompletedProcess(command, 0)
            raise AssertionError(f"Unexpected subprocess command: {command}")

        with patch.object(package.subprocess, "run", side_effect=fake_run):
            tarball = package.package(
                "linux", self.binaries, self.root / "output", appimage=True, aria2=aria2,
                bnet_gamelogin=bnet_gamelogin, appimage_only=appimage_only,
                version_override=version_override,
            )
        return tarball, seen

    def test_tarball_holds_every_file_the_distribution_packages_install(self):
        """The AUR PKGBUILD and the COPR spec install from the tarball by name."""
        helper = self.root / "irori-bnet-gamelogin.exe"
        write_pe(helper)
        tarball = package.package("linux", self.binaries, self.root / "output", bnet_gamelogin=helper)
        with tarfile.open(tarball) as tar:
            names = set(tar.getnames())
        spec = release_manifests.spec("1.2.3", "irori-app/irori")
        wanted = set(re.findall(r"\bIrori/([\w.-]+)", spec))
        pkgbuild = release_manifests.pkgbuild("1.2.3", "irori-app/irori", "0" * 64)
        wanted |= set(re.findall(r"install -Dm\d+ ([\w.-]+) ", pkgbuild))
        self.assertGreaterEqual(wanted, {"irori", "irori-sign-in", "irori-ext-host", "irori-session",
                                         "irori-bnet-gamelogin.exe",
                                         "app.irori.Irori.desktop", "irori-session.desktop", "app.irori.Irori.svg",
                                         "app.irori.Irori.metainfo.xml", "LICENSE"})
        for name in wanted:
            self.assertIn(f"Irori/{name}", names)

    def test_tarball_supports_fast_ci_compresslevel_and_rejects_invalid_levels(self):
        helper = self.root / "irori-bnet-gamelogin.exe"
        write_pe(helper)
        tarball = package.package(
            "linux", self.binaries, self.root / "output-fast", bnet_gamelogin=helper, compresslevel=1
        )
        with tarfile.open(tarball, "r:gz") as tar:
            names = set(tar.getnames())
        self.assertIn("Irori/irori", names)
        self.assertIn("Irori/irori-ext-host", names)
        with self.assertRaises(ValueError):
            package.package("linux", self.binaries, self.root / "output-bad", compresslevel=0)
        with self.assertRaises(ValueError):
            package.package("linux", self.binaries, self.root / "output-bad2", compresslevel=10)

    def test_elf_needed_reads_the_linked_libraries(self):
        self.assertEqual(package.elf_needed(self.binaries / "irori"), ["libxkbcommon.so.0", "libc.so.6"])

    @unittest.skipUnless(sys.platform == "linux" and Path("/bin/sh").is_file(), "needs a Linux executable")
    def test_elf_needed_reads_a_real_executable(self):
        self.assertIn("libc.so.6", package.elf_needed(Path("/bin/sh").resolve()))

    @unittest.skipUnless(sys.platform == "linux", "needs Linux host libc")
    def test_elf_verdefs_reads_real_host_libc(self):
        for candidate in (
            Path("/usr/lib/libc.so.6"),
            Path("/lib/x86_64-linux-gnu/libc.so.6"),
            Path("/lib/aarch64-linux-gnu/libc.so.6"),
            Path("/lib64/libc.so.6"),
        ):
            if candidate.is_file():
                verdefs = package.elf_verdefs(candidate.resolve())
                self.assertTrue(any(v.startswith("GLIBC_") for v in verdefs), f"no GLIBC_ verdefs in {candidate}")
                return
        self.skipTest("no glibc libc.so.6 found on host")

    @needs_posix_links
    def test_appimage_stages_sharun_hardlinks_host_sign_in_and_metadata(self):
        tarball, seen = self.build_appimage()
        output = self.root / "output"
        self.assertEqual(tarball, output / f"Irori-{self.version()}-linux.tar.gz")
        appimage = output / f"Irori-{self.version()}-x86_64.AppImage"
        self.assertTrue(appimage.is_file())
        self.assertTrue(os.access(appimage, os.X_OK))
        # Final AppImage concatenates uruntime + SquashFS payload.
        self.assertEqual(appimage.read_bytes(), self.uruntime.read_bytes() + b"hsqsFAKE")
        for name in (
            "usr/sharun",
            "usr/bin/irori",
            "usr/bin/irori-ext-host",
            "usr/bin/irori-sign-in",
            "usr/shared/bin/irori",
            "usr/shared/bin/irori-ext-host",
            "usr/shared/lib/ld-linux-x86-64.so.2",
            "usr/shared/lib/libc.so.6",
            "usr/shared/lib/libxkbcommon.so.0",
            "usr/shared/lib/cross-libc-dlopen.so",
            "usr/shared/lib/lib.path",
            "usr/host/bin/irori",
            "usr/host/bin/irori-ext-host",
            "usr/host/bin/irori-sign-in",
            "usr/host/lib/libxkbcommon.so.0",
            "usr/.preload",
            "lib",
            "usr/share/applications/app.irori.Irori.desktop",
            "usr/share/icons/hicolor/scalable/apps/app.irori.Irori.svg",
            "usr/share/metainfo/app.irori.Irori.metainfo.xml",
            "usr/share/doc/irori/LICENSE",
            "app.irori.Irori.desktop",
            "app.irori.Irori.svg",
            ".DirIcon",
            "AppRun",
        ):
            self.assertIn(name, seen["files"])
        # Hardlinks keep /proc/self/exe inside $APPDIR on both the sharun
        # fallback path (usr/bin) and native host-glibc path (usr/host/bin),
        # with zero duplicate binary or library bytes in SquashFS.
        self.assertEqual(seen["inodes"]["usr/bin/irori"], seen["inodes"]["usr/sharun"])
        self.assertEqual(seen["inodes"]["usr/bin/irori-ext-host"], seen["inodes"]["usr/sharun"])
        self.assertEqual(seen["inodes"]["usr/host/bin/irori"], seen["inodes"]["usr/shared/bin/irori"])
        self.assertEqual(seen["inodes"]["usr/host/bin/irori-ext-host"], seen["inodes"]["usr/shared/bin/irori-ext-host"])
        self.assertEqual(seen["inodes"]["usr/host/bin/irori-sign-in"], seen["inodes"]["usr/bin/irori-sign-in"])
        self.assertEqual(seen["inodes"]["usr/host/lib/libxkbcommon.so.0"], seen["inodes"]["usr/shared/lib/libxkbcommon.so.0"])
        self.assertNotEqual(seen["inodes"]["usr/bin/irori-sign-in"], seen["inodes"]["usr/sharun"])
        self.assertNotIn("usr/shared/bin/irori-sign-in", seen["files"])
        self.assertNotIn("usr/bin/irori-session", seen["files"])
        self.assertNotIn("usr/share/wayland-sessions/irori-session.desktop", seen["files"])
        # Core glibc/GCC runtime and cross-libc-dlopen never enter usr/host/lib.
        for excluded_from_host in (
            "usr/host/lib/libc.so.6",
            "usr/host/lib/libdl.so.2",
            "usr/host/lib/ld-linux-x86-64.so.2",
            "usr/host/lib/libgcc_s.so.1",
            "usr/host/lib/cross-libc-dlopen.so",
        ):
            self.assertNotIn(excluded_from_host, seen["files"])
        rpaths = {(Path(cmd[-1]).name, cmd[2]) for cmd in seen["patchelf"]}
        self.assertIn(("irori", "$ORIGIN/../lib"), rpaths)
        self.assertIn(("irori-ext-host", "$ORIGIN/../lib"), rpaths)
        self.assertIn(("libxkbcommon.so.0", "$ORIGIN"), rpaths)
        self.assertNotIn(("libc.so.6", "$ORIGIN"), rpaths)
        self.assertEqual(seen["lib_path"], "+\n")
        self.assertEqual(seen["preload"], "cross-libc-dlopen.so\n")
        self.assertEqual(seen["symlinks"]["lib"], "usr/shared/lib")
        self.assertTrue(seen["modes"]["usr/shared/lib/ld-linux-x86-64.so.2"] & 0o111)
        self.assertIn("Exec=irori %u", seen["desktop"])
        self.assertIn(b"<svg", seen["icon"])
        run, mode = seen["run"]
        self.assertTrue(run.startswith("#!/bin/sh\n"))
        self.assertIn('LD_BIND_NOW=1 "$here/usr/host/bin/irori" --version', run)
        self.assertIn('exec "$here/usr/host/bin/irori" "$@"', run)
        self.assertIn('exec "$here/usr/bin/irori" "$@"', run)
        self.assertIn("IRORI_APPIMAGE_RUNTIME", run)
        self.assertTrue(mode & 0o111)
        # Never leak loader environment variables into child games.
        self.assertNotIn("LD_LIBRARY_PATH", run)
        self.assertNotIn("LD_PRELOAD", run)
        # Bundled libraries are materialized files (not dangling symlinks).
        self.assertNotIn("usr/shared/lib/libxkbcommon.so.0", seen["symlinks"])
        self.assertNotIn("usr/host/lib/libxkbcommon.so.0", seen["symlinks"])

    @needs_posix_links
    def test_appimage_bundles_transitive_libs_and_keeps_gpu_and_wayland_libs_on_host(self):
        write_elf(self.binaries / "irori", [
            "libxkbcommon-x11.so.0", "libudev.so.1", "libfontconfig.so.1",
            "libgcc_s.so.1", "libc.so.6", "libvulkan.so.1", "libGL.so.1", "libGLESv2.so.2",
            "libdrm.so.2", "libwayland-client.so.0", "libwayland-egl.so.1",
        ])
        libraries = package.appimage_libraries([self.binaries / "irori", self.binaries / "irori-ext-host"], "x86_64")
        self.assertEqual(set(libraries), {
            "ld-linux-x86-64.so.2", "libc.so.6", "libxkbcommon-x11.so.0",
            "libxcb-xkb.so.1", "libxcb.so.1", "libxkbcommon.so.0",
            "libudev.so.1", "libfontconfig.so.1", "libgcc_s.so.1",
        })
        self.assertEqual(libraries["libxcb-xkb.so.1"], self.system / "lib/x86_64-linux-gnu/libxcb-xkb.so.1")
        for host_only in (
            "libvulkan.so.1", "libGL.so.1", "libGLESv2.so.2", "libdrm.so.2",
            "libwayland-client.so.0", "libwayland-egl.so.1",
        ):
            self.assertNotIn(host_only, libraries)

    @needs_posix_links
    def test_appimage_keeps_wayland_on_host_so_newer_mesa_icds_are_never_shadowed(self):
        _, seen = self.build_appimage()
        for name in (
            "usr/shared/lib/libwayland-client.so.0",
            "usr/shared/lib/libwayland-egl.so.1",
            "usr/shared/lib/libffi.so.8",
        ):
            self.assertNotIn(name, seen["files"])

    @needs_posix_links
    def test_appimage_rejects_bundled_glibc_without_dt_relr(self):
        # Ubuntu 22.04 (glibc 2.35) lacks GLIBC_ABI_DT_RELR, which makes
        # cross-libc-dlopen segfault on modern host DT_RELR libraries.
        lib = self.system / "usr/lib/x86_64-linux-gnu"
        write_elf(lib / "libc.so.6", ["ld-linux-x86-64.so.2"], verdefs=["GLIBC_2.35"])
        with self.assertRaisesRegex(RuntimeError, r"lacks GLIBC_ABI_DT_RELR.*glibc >= 2\.36"):
            self.build_appimage()

    @needs_posix_links
    def test_appimage_only_skips_tarball_and_session_binary(self):
        (self.binaries / "irori-session").unlink()
        result, seen = self.build_appimage(appimage_only=True, version_override="9.8.7")
        output = self.root / "output"
        expected = output / "Irori-9.8.7-x86_64.AppImage"
        self.assertEqual(result, expected)
        self.assertTrue(expected.is_file())
        self.assertTrue((output / f"{expected.name}.zsync").is_file())
        self.assertFalse((output / "Irori-9.8.7-linux.tar.gz").exists())
        self.assertFalse((output / "Irori").exists())
        self.assertIn("usr/shared/lib/libc.so.6", seen["files"])
        self.assertIn("usr/host/bin/irori", seen["files"])
        self.assertNotIn("usr/host/lib/libc.so.6", seen["files"])
        self.assertNotIn("usr/shared/lib/libwayland-client.so.0", seen["files"])

    def test_appimage_refuses_webkitgtk_even_transitively(self):
        write_elf(self.system / "usr/lib/x86_64-linux-gnu/libudev.so.1", ["libgtk-3.so.0", "libc.so.6"])
        write_elf(self.binaries / "irori", ["libudev.so.1", "libc.so.6"])
        with self.assertRaisesRegex(RuntimeError, r"libudev\.so\.1 links libgtk-3\.so\.0.*without WebKitGTK"):
            package.appimage_libraries([self.binaries / "irori"], "x86_64")

    def test_appimage_library_missing_on_the_build_system_is_explained(self):
        write_elf(self.binaries / "irori", ["libudev.so.1", "libc.so.6"], machine=package.ELF_AARCH64)
        with self.assertRaisesRegex(FileNotFoundError, r"bundles libudev\.so\.1, but this system has none"):
            package.appimage_libraries([self.binaries / "irori"], "aarch64")

    @needs_posix_links
    def test_appimage_embeds_zsync_update_info_and_generates_zsync_file(self):
        _, seen = self.build_appimage()
        upd = seen["addupdinfo"]
        self.assertEqual(upd[upd.index("--appimage-addupdinfo") + 1],
                         "gh-releases-zsync|irori-app|irori|latest|Irori-*-x86_64.AppImage.zsync")
        mksq = seen["mksquashfs"]
        self.assertEqual(mksq[0], str(self.mksquashfs))
        self.assertEqual(mksq[mksq.index("-comp") + 1], "zstd")
        self.assertEqual(mksq[mksq.index("-b") + 1], "128K")
        zsync_cmd = seen["zsyncmake"]
        expected_name = f"Irori-{self.version()}-x86_64.AppImage"
        self.assertEqual(zsync_cmd[zsync_cmd.index("-u") + 1], expected_name)
        self.assertTrue((self.root / f"output/{expected_name}.zsync").is_file())

    @needs_posix_links
    def test_appimage_bundles_cross_libc_dlopen_dependencies(self):
        # Even when irori itself does not link libdl.so.2 (glibc >= 2.34 folds
        # dlopen into libc), preloaded cross-libc-dlopen.so declares DT_NEEDED
        # libdl.so.2 and must resolve it from usr/shared/lib rather than the host.
        _, seen = self.build_appimage()
        self.assertIn("usr/shared/lib/cross-libc-dlopen.so", seen["files"])
        self.assertIn("usr/shared/lib/libdl.so.2", seen["files"])

    @needs_posix_links
    def test_appimage_works_without_optional_cross_libc_dlopen(self):
        with patch.dict(os.environ, {"IRORI_CROSS_LIBC_DLOPEN": ""}):
            _, seen = self.build_appimage()
        self.assertIsNone(seen["preload"])
        self.assertNotIn("usr/shared/lib/cross-libc-dlopen.so", seen["files"])
        self.assertNotIn("usr/shared/lib/libdl.so.2", seen["files"])
        self.assertNotIn("lib", seen["files"])

    @needs_posix_links
    def test_arm64_packages_are_named_for_their_architecture(self):
        write_elf(self.binaries / "irori", ["libxkbcommon.so.0", "libc.so.6"], machine=package.ELF_AARCH64)
        write_elf(self.binaries / "irori-sign-in", ["libc.so.6"], machine=package.ELF_AARCH64)
        write_elf(self.binaries / "irori-ext-host", ["libc.so.6"], machine=package.ELF_AARCH64)
        write_elf(self.binaries / "irori-session", ["libc.so.6"], machine=package.ELF_AARCH64)
        arm_sharun = self.root / "sharun-aarch64-lite"
        arm_uruntime = self.root / "uruntime-aarch64"
        arm_cld = self.root / "aarch64-cross-libc-dlopen.so"
        for p in (arm_sharun, arm_uruntime, arm_cld):
            write_elf(p, [], machine=package.ELF_AARCH64)
        with patch.dict(os.environ, {
            "IRORI_SHARUN": str(arm_sharun),
            "IRORI_URUNTIME": str(arm_uruntime),
            "IRORI_CROSS_LIBC_DLOPEN": str(arm_cld),
        }):
            tarball, seen = self.build_appimage()
        output = self.root / "output"
        self.assertEqual(tarball, output / f"Irori-{self.version()}-linux-arm64.tar.gz")
        self.assertTrue((output / f"Irori-{self.version()}-aarch64.AppImage").is_file())
        self.assertIn("usr/shared/lib/ld-linux-aarch64.so.1", seen["files"])
        # An arm64 AppImage never updates itself to the x86-64 one.
        upd = seen["addupdinfo"]
        self.assertEqual(upd[upd.index("--appimage-addupdinfo") + 1],
                         "gh-releases-zsync|irori-app|irori|latest|Irori-*-aarch64.AppImage.zsync")

    @needs_posix_links
    def test_update_information_needs_its_zsync_file(self):
        self.zsync = False
        with self.assertRaisesRegex(RuntimeError, "zsyncmake"):
            self.build_appimage()

    def test_irori_must_start_without_webkitgtk(self):
        write_elf(self.binaries / "irori", ["libwebkit2gtk-4.1.so.0", "libc.so.6"])
        with self.assertRaisesRegex(RuntimeError, "without WebKitGTK"):
            self.build_appimage()
        self.assertFalse((self.root / "output").exists())

    def test_ext_host_must_start_without_webkitgtk(self):
        write_elf(self.binaries / "irori-ext-host", ["libwebkit2gtk-4.1.so.0", "libc.so.6"])
        with self.assertRaisesRegex(RuntimeError, "irori-ext-host links libwebkit2gtk"):
            self.build_appimage()
        self.assertFalse((self.root / "output").exists())

    @needs_posix_links
    def test_appimage_refuses_missing_library_linked_by_ext_host(self):
        write_elf(self.binaries / "irori-ext-host", ["libsomething.so.3", "libc.so.6"])
        with self.assertRaisesRegex(FileNotFoundError, r"libsomething\.so\.3"):
            self.build_appimage()

    @needs_posix_links
    def test_appimage_bundles_ext_host_libraries_for_sharun(self):
        lib = self.system / "usr/lib/x86_64-linux-gnu"
        write_elf(lib / "libcap.so.2", ["libc.so.6"])
        write_elf(self.binaries / "irori-ext-host", ["libcap.so.2", "libc.so.6"])
        _, seen = self.build_appimage()
        self.assertIn("usr/shared/lib/libcap.so.2", seen["files"])
        self.assertIn("usr/shared/bin/irori-ext-host", seen["files"])
        self.assertEqual(seen["inodes"]["usr/bin/irori-ext-host"], seen["inodes"]["usr/sharun"])

    @needs_posix_links
    def test_make_appimage_requires_ext_host_binary(self):
        root = Path(package.__file__).resolve().parent.parent
        output = self.root / "output-missing-ext"
        output.mkdir()
        with self.assertRaisesRegex(FileNotFoundError, "irori-ext-host"):
            package.make_appimage(
                root,
                [self.binaries / "irori", self.binaries / "irori-sign-in"],
                output,
                self.version(),
                "x86_64",
            )

    def test_mixed_and_other_architectures_are_rejected(self):
        write_elf(self.binaries / "irori-sign-in", ["libc.so.6"], machine=package.ELF_AARCH64)
        with self.assertRaisesRegex(ValueError, "different architectures: aarch64, x86_64"):
            self.build_appimage()
        write_elf(self.binaries / "irori-sign-in", ["libc.so.6"], machine=243)  # RISC-V
        with self.assertRaisesRegex(ValueError, "x86-64 and arm64 only"):
            self.build_appimage()
        (self.binaries / "irori-sign-in").write_text("#!/bin/sh\n")
        with self.assertRaisesRegex(ValueError, "Not a 64-bit Linux executable"):
            self.build_appimage()

    @needs_posix_links
    def test_mismatched_sharun_or_uruntime_architecture_is_rejected(self):
        arm_bin = self.root / "arm64-tool"
        write_elf(arm_bin, [], machine=package.ELF_AARCH64)
        with patch.dict(os.environ, {"IRORI_SHARUN": str(arm_bin)}):
            with self.assertRaisesRegex(ValueError, "sharun is aarch64, but the AppImage is x86_64"):
                self.build_appimage()
        with patch.dict(os.environ, {"IRORI_URUNTIME": str(arm_bin)}):
            with self.assertRaisesRegex(ValueError, "uruntime is aarch64, but the AppImage is x86_64"):
                self.build_appimage()

    def test_missing_appimage_tools_are_explained(self):
        for env_var, pattern in (
            ("IRORI_SHARUN", "sharun"),
            ("IRORI_URUNTIME", "uruntime"),
            ("IRORI_PATCHELF", "patchelf"),
            ("IRORI_MKSQUASHFS", "mksquashfs"),
            ("IRORI_ZSYNCMAKE", "zsyncmake"),
        ):
            with patch.dict(os.environ, {env_var: "", "PATH": str(self.root / "absent")}):
                with self.assertRaisesRegex(FileNotFoundError, pattern):
                    self.build_appimage()

    def test_options_belong_to_their_platform(self):
        with self.assertRaisesRegex(ValueError, "--appimage for Linux"):
            package.package("windows", self.binaries, self.root / "output", appimage=True)
        self.assertFalse((self.root / "output").exists())

    @needs_posix_links
    def test_appimage_bundles_aria2c_under_sharun_with_isolated_openssl_legacy_provider(self):
        lib = self.system / "usr/lib/x86_64-linux-gnu"
        write_elf(lib / "libcrypto.so.3", ["libc.so.6"])
        write_elf(lib / "libssl.so.3", ["libcrypto.so.3", "libc.so.6"])
        write_elf(lib / "ossl-modules/legacy.so", ["libcrypto.so.3", "libc.so.6"])
        aria2 = self.root / "aria2c"
        write_elf(aria2, ["libssl.so.3", "libcrypto.so.3", "libstdc++.so.6", "libz.so.1", "libc.so.6"])

        tarball, seen = self.build_appimage(aria2=aria2)
        with tarfile.open(tarball) as tar:
            self.assertNotIn("Irori/aria2c", tar.getnames())
        self.assertIn("usr/bin/aria2c", seen["files"])
        self.assertEqual(seen["symlinks"]["usr/host/bin/aria2c"], "../../bin/aria2c")
        self.assertIn("usr/shared/bin/aria2c-bin", seen["files"])
        self.assertIn("usr/lib/aria2/libssl.so.3", seen["files"])
        self.assertIn("usr/lib/aria2/libcrypto.so.3", seen["files"])
        self.assertIn("usr/lib/aria2/libstdc++.so.6", seen["files"])
        self.assertIn("usr/lib/aria2/ossl-modules/legacy.so", seen["files"])
        # OpenSSL and libstdc++ stay isolated from irori's usr/shared/lib.
        self.assertNotIn("usr/shared/lib/libssl.so.3", seen["files"])
        self.assertNotIn("usr/shared/lib/libcrypto.so.3", seen["files"])
        self.assertNotIn("usr/shared/lib/libstdc++.so.6", seen["files"])
        # Shared libc/ld-linux are reused from usr/shared/lib, not duplicated.
        self.assertNotIn("usr/lib/aria2/libc.so.6", seen["files"])
        aria2_run = seen["aria2_run"]
        self.assertIn('SHARUN_EXTRA_LIBRARY_PATH="$here/../lib/aria2"', aria2_run)
        self.assertIn('OPENSSL_MODULES="$here/../lib/aria2/ossl-modules"', aria2_run)
        self.assertIn("OPENSSL_CONF=/dev/null", aria2_run)
        self.assertIn("CROSS_LIBC_DLOPEN=0", aria2_run)
        self.assertIn('exec "$here/../sharun" aria2c-bin "$@"', aria2_run)
        self.assertNotIn("LD_LIBRARY_PATH", aria2_run)

    @needs_posix_links
    def test_appimage_rejects_mismatched_aria2c_architecture(self):
        aria2 = self.root / "aria2c-arm64"
        write_elf(aria2, ["libc.so.6"], machine=package.ELF_AARCH64)
        with self.assertRaisesRegex(ValueError, "aria2c is aarch64, but the AppImage is x86_64"):
            self.build_appimage(aria2=aria2)

    def test_release_workflow_pins_sharun_uruntime_and_tests_alpine_without_fuse(self):
        root = Path(package.__file__).resolve().parent.parent
        release = (root / ".github/workflows/release.yml").read_text(encoding="utf-8")
        self.assertIn("https://github.com/VHSgunzo/sharun/releases/download/$sharun_ver/sharun-$ARCH-lite", release)
        self.assertIn(
            "https://github.com/VHSgunzo/uruntime/releases/download/$uruntime_ver/uruntime-appimage-squashfs-lite-$ARCH",
            release,
        )
        self.assertIn('cld_ver="v0.2.15"', release)
        self.assertIn("patchelf", release)
        self.assertIn("repackage_tag:", release)
        self.assertIn("*/usr/host/bin/irori", release)
        self.assertIn("IRORI_APPIMAGE_RUNTIME=host", release)
        self.assertIn("  linux-appimage:\n", release)
        self.assertIn("runner: ubuntu-24.04", release)
        self.assertIn("runner: ubuntu-24.04-arm", release)
        self.assertIn("GLIBC_ABI_DT_RELR", release)
        self.assertIn("WAYLAND_DISPLAY=wayland-0", release)
        self.assertIn("The wayland library could not be loaded", release)
        self.assertIn("lvp_icd", release)
        self.assertIn("sha256sum -c", release)
        self.assertNotIn("appimagetool", release)
        self.assertNotIn("type2-runtime", release)
        self.assertIn("alpine:latest", release)
        self.assertIn("unset APPIMAGE_EXTRACT_AND_RUN", release)

    @needs_posix_links
    def test_linux_bundles_bnet_gamelogin_in_tarball_and_appimage_without_elf_checks(self):
        helper = self.root / "helper" / "irori-bnet-gamelogin.exe"
        write_pe(helper, package.PE_X64)
        tarball, seen = self.build_appimage(bnet_gamelogin=helper)
        with tarfile.open(tarball) as tar:
            self.assertIn("Irori/irori-bnet-gamelogin.exe", tar.getnames())
        self.assertIn("usr/libexec/irori/irori-bnet-gamelogin.exe", seen["files"])
        self.assertEqual(seen["symlinks"]["usr/host/libexec"], "../libexec")
        self.assertNotIn("usr/bin/irori-bnet-gamelogin.exe", seen["files"])
        self.assertNotIn("usr/shared/bin/irori-bnet-gamelogin.exe", seen["files"])
        self.assertNotEqual(
            seen["inodes"]["usr/libexec/irori/irori-bnet-gamelogin.exe"],
            seen["inodes"]["usr/sharun"],
        )

    @needs_posix_links
    def test_linux_bnet_gamelogin_resolves_from_env_and_binary_dir_and_rejects_non_pe(self):
        helper = self.root / "env-helper.exe"
        write_pe(helper, package.PE_X64)
        with patch.dict(os.environ, {"IRORI_BNET_GAMELOGIN_BIN": str(helper)}):
            tarball = package.package("linux", self.binaries, self.root / "out-env")
        with tarfile.open(tarball) as tar:
            self.assertIn("Irori/irori-bnet-gamelogin.exe", tar.getnames())

        write_pe(self.binaries / "irori-bnet-gamelogin.exe", package.PE_X64)
        tarball = package.package("linux", self.binaries, self.root / "out-fallback")
        with tarfile.open(tarball) as tar:
            self.assertIn("Irori/irori-bnet-gamelogin.exe", tar.getnames())

        bad = self.root / "not-a-pe.exe"
        write_elf(bad, ["libc.so.6"])
        with self.assertRaisesRegex(ValueError, "Not a Windows executable"):
            package.package("linux", self.binaries, self.root / "out-bad", bnet_gamelogin=bad)

        arm64_helper = self.root / "arm64-helper.exe"
        write_pe(arm64_helper, package.PE_ARM64)
        with self.assertRaisesRegex(ValueError, "arm64, but Linux and macOS require the x64 helper"):
            package.package("linux", self.binaries, self.root / "out-arm64-helper", bnet_gamelogin=arm64_helper)

    def version(self):
        return tomllib.loads((Path(package.__file__).resolve().parent.parent / "Cargo.toml").read_text())["workspace"]["package"]["version"]


class MacPackagingTests(unittest.TestCase):
    def test_info_plist_offers_irori_for_windows_files_without_taking_them_over(self):
        info = package.macos_info("1.2.3")
        self.assertEqual(info["CFBundleURLTypes"][0]["CFBundleURLSchemes"], ["irori"])
        documents = info["CFBundleDocumentTypes"]
        self.assertEqual(len(documents), 1)
        self.assertEqual(documents[0]["LSHandlerRank"], "Alternate")
        self.assertEqual(documents[0]["CFBundleTypeRole"], "Viewer")
        self.assertEqual(documents[0]["CFBundleTypeExtensions"], ["exe", "msi", "bat", "cmd", "reg"])

    def test_info_plist_declares_macos_folder_usage_descriptions(self):
        info = package.macos_info("1.2.3")
        for key in (
            "NSDownloadsFolderUsageDescription",
            "NSDesktopFolderUsageDescription",
            "NSDocumentsFolderUsageDescription",
        ):
            self.assertIsInstance(info.get(key), str)
            self.assertTrue(info[key].strip(), f"{key} must be non-empty")

    def test_windows_file_extensions_match_the_runtime(self):
        source = (Path(package.__file__).resolve().parent.parent / "crates/core-io/src/windows_file.rs").read_text()
        line = next(l for l in source.splitlines() if l.startswith("pub const EXTENSIONS"))
        self.assertEqual(re.findall(r'"([a-z]+)"', line), package.WINDOWS_FILE_EXTENSIONS)

    def test_macos_ext_host_entitlements_omit_allow_jit(self):
        root = Path(package.__file__).resolve().parent.parent
        app_ent = plistlib.loads((root / "packaging/macos.entitlements").read_bytes())
        ext_ent = plistlib.loads((root / "packaging/macos-ext-host.entitlements").read_bytes())
        self.assertTrue(app_ent.get("com.apple.security.cs.allow-jit"))
        self.assertNotIn("com.apple.security.cs.allow-jit", ext_ent)
        self.assertEqual(ext_ent, {})

        identity = "Developer ID Application: Irori Test (ABCDE12345)"
        ext_cmd = package.macos_codesign_command(root, Path("Irori.app/Contents/MacOS/irori-ext-host"), identity)
        sign_in_cmd = package.macos_codesign_command(root, Path("Irori.app/Contents/MacOS/irori-sign-in"), identity)
        app_cmd = package.macos_codesign_command(root, Path("Irori.app"), identity)
        self.assertEqual(
            ext_cmd[ext_cmd.index("--entitlements") + 1],
            str(root / "packaging/macos-ext-host.entitlements"),
        )
        self.assertEqual(
            sign_in_cmd[sign_in_cmd.index("--entitlements") + 1],
            str(root / "packaging/macos.entitlements"),
        )
        self.assertEqual(
            app_cmd[app_cmd.index("--entitlements") + 1],
            str(root / "packaging/macos.entitlements"),
        )

        # Ad-hoc signing keeps omitting runtime/entitlements flags.
        adhoc_cmd = package.macos_codesign_command(root, Path("Irori.app/Contents/MacOS/irori-ext-host"), "-")
        self.assertNotIn("--entitlements", adhoc_cmd)

    def test_macos_package_signs_ext_host_with_no_jit_entitlements(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        tmp = Path(temporary.name)
        binaries = tmp / "bin"
        binaries.mkdir()
        for name in ("irori", "irori-sign-in", "irori-ext-host"):
            (binaries / name).write_bytes(b"macho")
        output = tmp / "out"
        codesign_calls = []

        def fake_run(command, check=False, capture_output=False, text=False):
            if command[0] == "otool":
                return subprocess.CompletedProcess(command, 0, stdout="\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0)\n")
            if command[0] == "lipo":
                return subprocess.CompletedProcess(command, 0, stdout="arm64\n")
            if command[0] == "codesign":
                codesign_calls.append(command)
                return subprocess.CompletedProcess(command, 0)
            if command[0] == "ditto":
                Path(command[-1]).write_bytes(b"zip")
                return subprocess.CompletedProcess(command, 0)
            raise AssertionError(f"unexpected subprocess call: {command}")

        identity = "Developer ID Application: Irori Test (ABCDE12345)"
        with patch.dict(os.environ, {"IRORI_SIGN_IDENTITY": identity}), \
             patch.object(package.subprocess, "run", side_effect=fake_run):
            package.package("macos", binaries, output)

        root = Path(package.__file__).resolve().parent.parent
        ext_calls = [c for c in codesign_calls if Path(c[-1]).name == "irori-ext-host"]
        self.assertEqual(len(ext_calls), 1)
        self.assertEqual(
            ext_calls[0][ext_calls[0].index("--entitlements") + 1],
            str(root / "packaging/macos-ext-host.entitlements"),
        )
        sign_in_calls = [c for c in codesign_calls if Path(c[-1]).name == "irori-sign-in"]
        self.assertEqual(len(sign_in_calls), 1)
        self.assertEqual(
            sign_in_calls[0][sign_in_calls[0].index("--entitlements") + 1],
            str(root / "packaging/macos.entitlements"),
        )

    def test_macos_places_bnet_gamelogin_in_resources_never_macos_or_codesign(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            binaries = root / "bin"
            binaries.mkdir()
            for name in ("irori", "irori-sign-in", "irori-ext-host"):
                (binaries / name).write_bytes(b"mach-o")
            helper = root / "irori-bnet-gamelogin.exe"
            write_pe(helper, package.PE_X64)
            output = root / "out"
            validated: list[Path] = []
            commands: list[list[str]] = []

            def fake_run(cmd, check=False, **kwargs):
                commands.append(list(cmd))
                if cmd[0] == "ditto":
                    Path(cmd[-1]).write_bytes(b"zip")
                return subprocess.CompletedProcess(cmd, 0)

            with (
                patch.object(package, "validate_macos_dependencies", side_effect=validated.append),
                patch.object(package, "macos_arch", return_value="arm64"),
                patch.object(package.subprocess, "run", side_effect=fake_run),
            ):
                package.package("macos", binaries, output, bnet_gamelogin=helper)

            app = output / "Irori.app"
            bundled = app / "Contents/Resources/irori-bnet-gamelogin.exe"
            self.assertTrue(bundled.is_file())
            self.assertEqual(bundled.read_bytes(), helper.read_bytes())
            self.assertFalse((app / "Contents/MacOS/irori-bnet-gamelogin.exe").exists())
            self.assertNotIn(helper, validated)
            codesign_calls = [cmd for cmd in commands if cmd[0] == "codesign"]
            self.assertTrue(codesign_calls)
            for cmd in codesign_calls:
                self.assertNotIn("irori-bnet-gamelogin.exe", " ".join(cmd))

    def test_macos_rejects_arm64_bnet_gamelogin_helper(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            binaries = root / "bin"
            binaries.mkdir()
            for name in ("irori", "irori-sign-in", "irori-ext-host"):
                (binaries / name).write_bytes(b"mach-o")
            arm64_helper = root / "irori-bnet-gamelogin.exe"
            write_pe(arm64_helper, package.PE_ARM64)
            with (
                patch.object(package, "validate_macos_dependencies"),
                patch.object(package, "macos_arch", return_value="arm64"),
            ):
                with self.assertRaisesRegex(
                    ValueError, "arm64, but Linux and macOS require the x64 helper"
                ):
                    package.package("macos", binaries, root / "out", bnet_gamelogin=arm64_helper)


class WindowsPackagingTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.binaries = self.root / "built binaries"
        self.runtime = self.root / "redistributable files"
        for name in ("irori.exe", "irori-sign-in.exe", "irori-ext-host.exe", "irori-bnet-gamelogin.exe"):
            write_pe(self.binaries / name)
        for name in package.WINDOWS_CRT_FILES:
            write_pe(self.runtime / name)
        environment = patch.dict(os.environ, {"IRORI_WINDOWS_CRT_DIR": str(self.runtime)})
        environment.start()
        self.addCleanup(environment.stop)

    def test_windows_archive_contains_runtime_next_to_both_executables(self):
        archive = package.package("windows", self.binaries, self.root / "output")
        with zipfile.ZipFile(archive) as zipped:
            for name in ("irori.exe", "irori-sign-in.exe", "irori-ext-host.exe", "irori-bnet-gamelogin.exe", "vcruntime140.dll", "vcruntime140_1.dll", "install.ps1"):
                self.assertIn("Irori/" + name, zipped.namelist())
            self.assertEqual(zipped.read("Irori/vcruntime140.dll"), (self.runtime / "vcruntime140.dll").read_bytes())

    def test_zip_matches_the_scoop_manifest(self):
        archive = package.package("windows", self.binaries, self.root / "output")
        manifest = json.loads(release_manifests.scoop("1.2.3", "irori-app/irori", "a" * 64, "b" * 64))
        with zipfile.ZipFile(archive) as zipped:
            names = zipped.namelist()
        for arch in manifest["architecture"].values():
            self.assertIn(f"{arch['extract_dir']}/{manifest['bin']}", names)
        for target, _ in manifest["shortcuts"]:
            self.assertIn(f"Irori/{target}", names)

    def test_portable_zip_keeps_data_beside_irori_and_installs_nothing(self):
        output = self.root / "output"
        installable = package.package("windows", self.binaries, output, portable=True)
        portable = next(output.glob("Irori-*-windows-portable.zip"))
        with zipfile.ZipFile(portable) as zipped:
            names = zipped.namelist()
            for name in ("irori.exe", "irori-sign-in.exe", "irori-ext-host.exe", "irori-bnet-gamelogin.exe", "vcruntime140.dll", "vcruntime140_1.dll", "LICENSE.txt"):
                self.assertIn("Irori-portable/" + name, names)
            self.assertIn("leaves the rest of Windows alone", zipped.read("Irori-portable/portable").decode())
            self.assertNotIn("Irori-portable/install.ps1", names)
            self.assertTrue(all(name.startswith("Irori-portable/") for name in names))
        with zipfile.ZipFile(installable) as zipped:
            self.assertNotIn("Irori/portable", zipped.namelist())
        # Inno Setup builds the setup from this folder.
        self.assertFalse((output / "Irori/portable").exists())

    def test_missing_bnet_gamelogin_fails_before_creating_output(self):
        (self.binaries / "irori-bnet-gamelogin.exe").unlink()
        with self.assertRaisesRegex(FileNotFoundError, "irori-bnet-gamelogin"):
            package.package("windows", self.binaries, self.root / "output")
        self.assertFalse((self.root / "output").exists())

    def test_mismatched_bnet_gamelogin_arch_is_rejected(self):
        write_pe(self.binaries / "irori-bnet-gamelogin.exe", package.PE_ARM64)
        with self.assertRaisesRegex(ValueError, "irori-bnet-gamelogin.exe is arm64, but the package is x64"):
            package.package("windows", self.binaries, self.root / "output")
        self.assertFalse((self.root / "output").exists())

    def test_missing_runtime_fails_before_creating_output(self):
        (self.runtime / "vcruntime140_1.dll").unlink()
        with self.assertRaisesRegex(FileNotFoundError, "redistributable DLLs"):
            package.package("windows", self.binaries, self.root / "output")
        self.assertFalse((self.root / "output").exists())

    def test_arm_runtime_cannot_be_bundled_with_x64_application(self):
        write_pe(self.runtime / "vcruntime140.dll", package.PE_ARM64)
        with self.assertRaisesRegex(ValueError, "vcruntime140.dll is arm64, but the package is x64"):
            package.package("windows", self.binaries, self.root / "output")
        self.assertFalse((self.root / "output").exists())

    def test_x86_application_is_rejected(self):
        write_pe(self.binaries / "irori.exe", 0x014C)
        with self.assertRaisesRegex(ValueError, "x64 and arm64 only"):
            package.package("windows", self.binaries, self.root / "output")

    def test_arm64_packages_are_named_for_their_architecture(self):
        for file in [*self.binaries.iterdir(), self.runtime / "vcruntime140.dll"]:
            write_pe(file, package.PE_ARM64)
        # Visual Studio's arm64 folder holds an x64 vcruntime140_1.dll, for
        # emulated programs; arm64 ones never import it.
        output = self.root / "output"
        archive = package.package("windows", self.binaries, output, portable=True)
        self.assertEqual(archive.name, f"Irori-{self.version()}-windows-arm64.zip")
        portable = output / f"Irori-{self.version()}-windows-arm64-portable.zip"
        self.assertTrue(portable.is_file())
        for path, folder in ((archive, "Irori"), (portable, "Irori-portable")):
            with zipfile.ZipFile(path) as zipped:
                names = zipped.namelist()
                self.assertIn(f"{folder}/irori.exe", names)
                self.assertIn(f"{folder}/irori-bnet-gamelogin.exe", names)
                self.assertIn(f"{folder}/vcruntime140.dll", names)
                self.assertNotIn(f"{folder}/vcruntime140_1.dll", names)

    def test_arm64_application_cannot_be_bundled_with_x64_runtime(self):
        for name in ("irori.exe", "irori-sign-in.exe", "irori-ext-host.exe", "irori-bnet-gamelogin.exe"):
            write_pe(self.binaries / name, package.PE_ARM64)
        with self.assertRaisesRegex(ValueError, "is x64, but the package is arm64"):
            package.package("windows", self.binaries, self.root / "output")

    def test_invalid_runtime_binary_is_rejected(self):
        (self.runtime / "vcruntime140.dll").write_text("not a DLL")
        with self.assertRaisesRegex(ValueError, "Not a Windows executable"):
            package.package("windows", self.binaries, self.root / "output")

    def test_developer_prompt_redist_directory_is_discovered(self):
        root = self.root / "toolchain redist"
        expected = root / "x64/Microsoft.VC143.CRT"
        for name in package.WINDOWS_CRT_FILES:
            write_pe(expected / name)
        arm = root / "arm64/Microsoft.VC143.CRT"
        for name in package.WINDOWS_ARM64_CRT_FILES:
            write_pe(arm / name, package.PE_ARM64)
        with patch.dict(os.environ, {"IRORI_WINDOWS_CRT_DIR": "", "VCToolsRedistDir": str(root), "ProgramFiles(x86)": str(self.root / "absent") }):
            self.assertEqual(package.windows_crt_directory(), expected)
            self.assertEqual(package.windows_crt_directory("arm64"), arm)

    def test_desktop_declares_kwin_screenshot2_and_flatpak_uses_portal(self):
        pkg_dir = Path(package.__file__).resolve().parent
        desktop = (pkg_dir / "app.irori.Irori.desktop").read_text(encoding="utf-8")
        flatpak = (pkg_dir / "flatpak" / "app.irori.Irori.yml").read_text(encoding="utf-8")
        self.assertIn("X-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2", desktop)
        self.assertNotIn("--talk-name=org.kde.KWin.ScreenShot2", flatpak)

    def test_windows_icon_uses_bmp_frames_below_256_and_png_at_256(self):
        ico = Path(package.__file__).resolve().parent / "irori.ico"
        data = ico.read_bytes()
        reserved, icon_type, count = struct.unpack_from("<HHH", data, 0)
        self.assertEqual((reserved, icon_type), (0, 1))
        found = {}
        for index in range(count):
            width, height, _, _, _, bpp, size, offset = struct.unpack_from("<BBBBHHII", data, 6 + index * 16)
            dim = (width or 256, height or 256)
            payload = data[offset:offset + size]
            self.assertEqual(len(payload), size)
            found[dim] = (bpp, payload)
        self.assertEqual(set(found), {(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)})
        for (width, height), (bpp, payload) in found.items():
            self.assertEqual(bpp, 32)
            if width == 256:
                self.assertTrue(payload.startswith(b"\x89PNG\r\n\x1a\n"))
            else:
                header_size, bmp_w, bmp_h, planes, bit_count = struct.unpack_from("<IiiHH", payload, 0)
                self.assertEqual((header_size, bmp_w, bmp_h, planes, bit_count), (40, width, height * 2, 1, 32))

    def version(self):
        return tomllib.loads((Path(package.__file__).resolve().parent.parent / "Cargo.toml").read_text())["workspace"]["package"]["version"]


if __name__ == "__main__":
    unittest.main()
