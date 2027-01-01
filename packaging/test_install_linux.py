#!/usr/bin/env python3
"""Offline tests for packaging/install-linux.sh."""

from __future__ import annotations

import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import io
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import threading
import unittest


ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "packaging" / "install-linux.sh"

needs_sh = unittest.skipUnless(shutil.which("sh"), "sh required")
needs_linux = unittest.skipUnless(sys.platform == "linux", "install-linux.sh targets Linux")


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def make_tarball(version: str, *, include_bnet_gamelogin: bool = False, with_host: bool = False) -> bytes:
    entries = [
        ("Irori/irori", b"#!/bin/sh\necho 'irori " + version.encode() + b"'\n", 0o755),
        ("Irori/irori-sign-in", b"#!/bin/sh\necho 'sign-in'\n", 0o755),
        ("Irori/app.irori.Irori.svg", b"<svg xmlns='http://www.w3.org/2000/svg'/>\n", 0o644),
    ]
    if with_host:
        entries.append(("Irori/irori-ext-host", b"#!/bin/sh\nexit 0\n", 0o755))
    if include_bnet_gamelogin:
        entries.append(("Irori/irori-bnet-gamelogin.exe", b"MZ\x90\x00helper", 0o644))
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz") as tar:
        for name, content, mode in entries:
            info = tarfile.TarInfo(name)
            info.size = len(content)
            info.mode = mode
            tar.addfile(info, io.BytesIO(content))
    return buf.getvalue()


def make_fake_appimage(
    version: str,
    *,
    fail_version: bool = False,
    omit_icon: bool = False,
    extract_dir: str = "squashfs-root",
    symlink_squashfs_root: bool = False,
) -> bytes:
    if fail_version:
        return b"#!/bin/sh\nexit 1\n"
    symlink_line = b"      ln -s ./AppDir squashfs-root\n" if symlink_squashfs_root else b""
    icon_body = (
        b"      exit 0\n"
        if omit_icon
        else (
            f"      mkdir -p {extract_dir}/usr/share/icons/hicolor/scalable/apps\n".encode()
            + f"      printf '<svg/>\\n' > {extract_dir}/usr/share/icons/hicolor/scalable/apps/app.irori.Irori.svg\n".encode()
            + symlink_line
            + b"      exit 0\n"
        )
    )
    return (
        b"#!/bin/sh\n"
        b'if [ "$1" = "--version" ]; then echo "irori ' + version.encode() + b'"; exit 0; fi\n'
        b'if [ "$1" = "--appimage-extract" ]; then\n'
        b'  case "$2" in\n'
        b"    app.irori.Irori.svg)\n"
        + f"      mkdir -p {extract_dir}\n".encode()
        + f"      ln -sf usr/share/icons/hicolor/scalable/apps/app.irori.Irori.svg {extract_dir}/app.irori.Irori.svg\n".encode()
        + symlink_line
        + b"      exit 0\n"
        b"      ;;\n"
        b"    usr/share/icons/hicolor/scalable/apps/app.irori.Irori.svg)\n"
        + icon_body
        + b"      ;;\n"
        b"  esac\n"
        b"  exit 0\n"
        b"fi\n"
        b"exit 0\n"
    )


class StaticServer:
    def __init__(self, routes: dict[str, bytes]):
        self.routes = routes
        routes_ref = self.routes

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):  # noqa: N802
                payload = routes_ref.get(self.path)
                if payload is None:
                    self.send_response(404)
                    self.end_headers()
                    return
                self.send_response(200)
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

            def log_message(self, format, *args):  # noqa: A002
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        self.url = f"http://127.0.0.1:{self.server.server_port}"

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(timeout=2)


class InstallLinuxTests(unittest.TestCase):
    def run_installer(self, *args: str, env: dict[str, str]) -> subprocess.CompletedProcess[str]:
        merged = os.environ.copy()
        merged.update(env)
        return subprocess.run(
            ["sh", str(SCRIPT), *args],
            env=merged,
            capture_output=True,
            text=True,
            check=False,
        )

    @needs_sh
    def test_posix_syntax(self) -> None:
        res = subprocess.run(["sh", "-n", str(SCRIPT)], capture_output=True, text=True, check=False)
        self.assertEqual(res.returncode, 0, res.stderr)

    @unittest.skipIf(sys.platform == "linux" or not shutil.which("sh"), "verifies non-Linux guard")
    def test_rejects_non_linux_host(self) -> None:
        res = self.run_installer("--dry-run", env={})
        self.assertNotEqual(res.returncode, 0)
        self.assertIn("This installer is for Linux only", res.stderr)

    @needs_linux
    def test_dry_run_detects_each_distro_and_immutable_fallback(self) -> None:
        cases = [
            ("ID=ubuntu\nID_LIKE=debian\n", "x86_64", "apt-get install -y irori"),
            ("ID=fedora\n", "x86_64", "dnf install -y irori"),
            ("ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n", "x86_64", "zypper --non-interactive install irori"),
            ("ID=arch\n", "x86_64", "pacman -Syu --noconfirm --needed irori irori-sign-in"),
            ("ID=arch\n", "aarch64", "install user-space Irori"),
            ("ID=bazzite\nID_LIKE=fedora\n", "x86_64", "install user-space Irori"),
            ("ID=steamos\nID_LIKE=arch\n", "x86_64", "install user-space Irori"),
            ("ID=fedora\nVARIANT_ID=silverblue\n", "x86_64", "install user-space Irori"),
        ]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            pacman_conf = root / "pacman.conf"
            pacman_conf.write_text("[options]\n", encoding="utf-8")
            for idx, (os_rel, arch, expected) in enumerate(cases):
                rel_file = root / f"os-release-{idx}"
                rel_file.write_text(os_rel, encoding="utf-8")
                res = self.run_installer(
                    "--dry-run",
                    env={
                        "IRORI_OS_RELEASE": str(rel_file),
                        "IRORI_OSTREE_MARKER": str(root / "no-ostree"),
                        "IRORI_PACMAN_CONF": str(pacman_conf),
                        "IRORI_ARCH": arch,
                    },
                )
                self.assertEqual(res.returncode, 0, f"case {idx} failed: {res.stderr}")
                self.assertIn(expected, res.stdout, f"case {idx} output: {res.stdout}")

    @needs_linux
    def test_pacman_dry_run_skips_duplicate_irori_section(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            os_rel = root / "os-release"
            os_rel.write_text("ID=cachyos\nID_LIKE=arch\n", encoding="utf-8")
            pacman_conf = root / "pacman.conf"
            pacman_conf.write_text("[irori]\nServer = https://packages.irori.app/arch/$arch\n", encoding="utf-8")
            res = self.run_installer(
                "--dry-run",
                env={
                    "IRORI_OS_RELEASE": str(os_rel),
                    "IRORI_OSTREE_MARKER": str(root / "no-ostree"),
                    "IRORI_PACMAN_CONF": str(pacman_conf),
                    "IRORI_ARCH": "x86_64",
                },
            )
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertIn("already present", res.stdout)

    @needs_linux
    def test_pacman_piped_install_uses_noconfirm(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            fake_bin = root / "bin"
            fake_bin.mkdir()
            pacman_log = root / "pacman-args.txt"
            os_rel = root / "os-release"
            os_rel.write_text("ID=cachyos\nID_LIKE=arch\n", encoding="utf-8")
            pacman_conf = root / "pacman.conf"
            pacman_conf.write_text("[options]\n", encoding="utf-8")

            for name, content in (
                ("sudo", "#!/bin/sh\nexec \"$@\"\n"),
                ("pacman-key", "#!/bin/sh\nexit 0\n"),
                (
                    "pacman",
                    f"#!/bin/sh\nprintf '%s\\n' \"$*\" > \"{pacman_log}\"\nexit 0\n",
                ),
            ):
                stub = fake_bin / name
                stub.write_text(content, encoding="utf-8")
                stub.chmod(0o755)

            env = os.environ.copy()
            env.update(
                {
                    "PATH": f"{fake_bin}:{env.get('PATH', '')}",
                    "IRORI_OS_RELEASE": str(os_rel),
                    "IRORI_OSTREE_MARKER": str(root / "no-ostree"),
                    "IRORI_PACMAN_CONF": str(pacman_conf),
                    "IRORI_ARCH": "x86_64",
                }
            )
            res = subprocess.run(
                ["sh"],
                input=SCRIPT.read_text(encoding="utf-8"),
                env=env,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertEqual(
                pacman_log.read_text(encoding="utf-8").strip(),
                "-Syu --noconfirm --needed irori irori-sign-in",
            )
            self.assertIn("[irori]", pacman_conf.read_text(encoding="utf-8"))

    @needs_linux
    def test_user_install_appimage_verifies_sha256_and_uninstalls(self) -> None:
        if not (shutil.which("curl") or shutil.which("wget")):
            self.skipTest("curl or wget required")
        version = "1.4.0"
        appimage = make_fake_appimage(version)
        asset = f"Irori-{version}-x86_64.AppImage"
        sums = f"{sha256_bytes(appimage)}  {asset}\n".encode()
        server = StaticServer(
            {
                "/repos/irori-app/irori/releases/latest": f'{{"tag_name": "v{version}"}}'.encode(),
                f"/irori-app/irori/releases/download/v{version}/SHA256SUMS": sums,
                f"/irori-app/irori/releases/download/v{version}/{asset}": appimage,
            }
        )
        try:
            with tempfile.TemporaryDirectory() as tmp:
                prefix = Path(tmp) / "local"
                legacy_desktop = prefix / "share" / "applications" / "irori.desktop"
                legacy_icon = prefix / "share" / "icons" / "hicolor" / "scalable" / "apps" / "irori.svg"
                legacy_desktop.parent.mkdir(parents=True, exist_ok=True)
                legacy_icon.parent.mkdir(parents=True, exist_ok=True)
                legacy_desktop.write_text("[Desktop Entry]\nName=Old\n", encoding="utf-8")
                legacy_icon.write_text("<svg/>", encoding="utf-8")
                res = self.run_installer(
                    "--user",
                    env={
                        "IRORI_GITHUB_API": server.url,
                        "IRORI_GITHUB_DOWNLOAD": server.url,
                        "IRORI_USER_PREFIX": str(prefix),
                        "IRORI_ARCH": "x86_64",
                    },
                )
                self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
                installed = prefix / "bin" / "Irori.AppImage"
                self.assertTrue(installed.is_file())
                self.assertTrue(os.access(installed, os.X_OK))
                self.assertTrue((prefix / "bin" / "irori").is_symlink())
                desktop = (prefix / "share" / "applications" / "app.irori.Irori.desktop").read_text(encoding="utf-8")
                self.assertIn(f'Exec="{installed}" %u', desktop)
                self.assertIn("Icon=app.irori.Irori", desktop)
                self.assertIn("StartupWMClass=app.irori.Irori", desktop)
                icon = prefix / "share" / "icons" / "hicolor" / "scalable" / "apps" / "app.irori.Irori.svg"
                self.assertTrue(icon.is_file())
                self.assertFalse(icon.is_symlink())
                self.assertFalse(legacy_desktop.exists())
                self.assertFalse(legacy_icon.exists())
                self.assertNotIn("Warning:", res.stderr)

                un = self.run_installer("--uninstall", env={"IRORI_USER_PREFIX": str(prefix)})
                self.assertEqual(un.returncode, 0, un.stderr)
                self.assertFalse(installed.exists())
                self.assertFalse((prefix / "share" / "applications" / "app.irori.Irori.desktop").exists())
                self.assertFalse(icon.exists())
        finally:
            server.close()

    @needs_linux
    def test_user_install_appimage_extracts_uruntime_appdir_icon(self) -> None:
        if not (shutil.which("curl") or shutil.which("wget")):
            self.skipTest("curl or wget required")
        version = "1.4.0"
        for symlink_root in (True, False):
            appimage = make_fake_appimage(
                version, extract_dir="AppDir", symlink_squashfs_root=symlink_root
            )
            asset = f"Irori-{version}-x86_64.AppImage"
            sums = f"{sha256_bytes(appimage)}  {asset}\n".encode()
            server = StaticServer(
                {
                    "/repos/irori-app/irori/releases/latest": f'{{"tag_name": "v{version}"}}'.encode(),
                    f"/irori-app/irori/releases/download/v{version}/SHA256SUMS": sums,
                    f"/irori-app/irori/releases/download/v{version}/{asset}": appimage,
                }
            )
            try:
                with tempfile.TemporaryDirectory() as tmp:
                    prefix = Path(tmp) / "local"
                    res = self.run_installer(
                        "--user",
                        env={
                            "IRORI_GITHUB_API": server.url,
                            "IRORI_GITHUB_DOWNLOAD": server.url,
                            "IRORI_USER_PREFIX": str(prefix),
                            "IRORI_ARCH": "x86_64",
                        },
                    )
                    self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
                    icon = prefix / "share" / "icons" / "hicolor" / "scalable" / "apps" / "app.irori.Irori.svg"
                    self.assertTrue(icon.is_file(), f"symlink_root={symlink_root}")
                    self.assertFalse(icon.is_symlink())
                    self.assertNotIn("Warning:", res.stderr)
            finally:
                server.close()

    @needs_linux
    def test_user_install_appimage_warns_when_icon_missing(self) -> None:
        if not (shutil.which("curl") or shutil.which("wget")):
            self.skipTest("curl or wget required")
        version = "1.4.0"
        appimage = make_fake_appimage(version, omit_icon=True)
        asset = f"Irori-{version}-x86_64.AppImage"
        sums = f"{sha256_bytes(appimage)}  {asset}\n".encode()
        server = StaticServer(
            {
                "/repos/irori-app/irori/releases/latest": f'{{"tag_name": "v{version}"}}'.encode(),
                f"/irori-app/irori/releases/download/v{version}/SHA256SUMS": sums,
                f"/irori-app/irori/releases/download/v{version}/{asset}": appimage,
            }
        )
        try:
            with tempfile.TemporaryDirectory() as tmp:
                prefix = Path(tmp) / "local"
                res = self.run_installer(
                    "--user",
                    env={
                        "IRORI_GITHUB_API": server.url,
                        "IRORI_GITHUB_DOWNLOAD": server.url,
                        "IRORI_USER_PREFIX": str(prefix),
                        "IRORI_ARCH": "x86_64",
                    },
                )
                self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
                self.assertIn("Could not extract application icon", res.stderr)
                self.assertFalse((prefix / "share" / "icons" / "hicolor" / "scalable" / "apps" / "app.irori.Irori.svg").exists())
        finally:
            server.close()

    @needs_linux
    def test_user_install_falls_back_to_tarball_when_appimage_cannot_run(self) -> None:
        if not (shutil.which("curl") or shutil.which("wget")):
            self.skipTest("curl or wget required")
        version = "1.4.0"
        bad_appimage = make_fake_appimage(version, fail_version=True)
        tarball = make_tarball(version)
        app_asset = f"Irori-{version}-x86_64.AppImage"
        tar_asset = f"Irori-{version}-linux.tar.gz"
        sums = (
            f"{sha256_bytes(bad_appimage)}  {app_asset}\n"
            f"{sha256_bytes(tarball)}  {tar_asset}\n"
        ).encode()
        server = StaticServer(
            {
                "/repos/irori-app/irori/releases/latest": f'{{"tag_name": "v{version}"}}'.encode(),
                f"/irori-app/irori/releases/download/v{version}/SHA256SUMS": sums,
                f"/irori-app/irori/releases/download/v{version}/{app_asset}": bad_appimage,
                f"/irori-app/irori/releases/download/v{version}/{tar_asset}": tarball,
            }
        )
        try:
            with tempfile.TemporaryDirectory() as tmp:
                prefix = Path(tmp) / "local"
                res = self.run_installer(
                    "--user",
                    env={
                        "IRORI_GITHUB_API": server.url,
                        "IRORI_GITHUB_DOWNLOAD": server.url,
                        "IRORI_USER_PREFIX": str(prefix),
                        "IRORI_ARCH": "x86_64",
                    },
                )
                self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
                self.assertIn("falling back to the Linux tarball", res.stderr)
                self.assertTrue((prefix / "lib" / "irori" / "irori").is_file())
                self.assertTrue((prefix / "lib" / "irori" / "irori-sign-in").is_file())
                self.assertEqual(
                    os.readlink(prefix / "bin" / "irori"),
                    str(prefix / "lib" / "irori" / "irori"),
                )
        finally:
            server.close()

    @needs_linux
    def test_user_install_rejects_bad_checksum(self) -> None:
        if not (shutil.which("curl") or shutil.which("wget")):
            self.skipTest("curl or wget required")
        version = "1.4.0"
        appimage = make_fake_appimage(version)
        asset = f"Irori-{version}-x86_64.AppImage"
        sums = f"{'0' * 64}  {asset}\n".encode()
        server = StaticServer(
            {
                "/repos/irori-app/irori/releases/latest": f'{{"tag_name": "v{version}"}}'.encode(),
                f"/irori-app/irori/releases/download/v{version}/SHA256SUMS": sums,
                f"/irori-app/irori/releases/download/v{version}/{asset}": appimage,
            }
        )
        try:
            with tempfile.TemporaryDirectory() as tmp:
                prefix = Path(tmp) / "local"
                res = self.run_installer(
                    "--user",
                    env={
                        "IRORI_GITHUB_API": server.url,
                        "IRORI_GITHUB_DOWNLOAD": server.url,
                        "IRORI_USER_PREFIX": str(prefix),
                        "IRORI_ARCH": "x86_64",
                    },
                )
                self.assertNotEqual(res.returncode, 0)
                self.assertIn("SHA-256 mismatch", res.stderr)
                self.assertFalse((prefix / "bin" / "Irori.AppImage").exists())
        finally:
            server.close()

    @needs_linux
    def test_incomplete_tarball_preserves_current_installation(self) -> None:
        if not (shutil.which("curl") or shutil.which("wget")):
            self.skipTest("curl or wget required")
        version = "1.7.1"
        tarball = make_tarball(version)
        tar_asset = f"Irori-{version}-linux.tar.gz"
        sums = f"{sha256_bytes(tarball)}  {tar_asset}\n".encode()
        server = StaticServer(
            {
                "/repos/irori-app/irori/releases/latest": f'{{"tag_name": "v{version}"}}'.encode(),
                f"/irori-app/irori/releases/download/v{version}/SHA256SUMS": sums,
                f"/irori-app/irori/releases/download/v{version}/{tar_asset}": tarball,
            }
        )
        try:
            with tempfile.TemporaryDirectory() as tmp:
                prefix = Path(tmp) / "local"
                installed = prefix / "lib" / "irori" / "irori"
                installed.parent.mkdir(parents=True)
                installed.write_bytes(b"original")
                res = self.run_installer(
                    "--user",
                    "--tarball",
                    env={
                        "IRORI_GITHUB_API": server.url,
                        "IRORI_GITHUB_DOWNLOAD": server.url,
                        "IRORI_USER_PREFIX": str(prefix),
                        "IRORI_ARCH": "x86_64",
                    },
                )
                self.assertNotEqual(res.returncode, 0)
                self.assertIn("irori-ext-host", res.stderr)
                self.assertEqual(installed.read_bytes(), b"original")
        finally:
            server.close()

    @needs_linux
    def test_user_tarball_installs_and_uninstalls_bnet_gamelogin_helper(self) -> None:
        if not (shutil.which("curl") or shutil.which("wget")):
            self.skipTest("curl or wget required")
        version = "1.7.1"
        tarball = make_tarball(version, include_bnet_gamelogin=True, with_host=True)
        tar_asset = f"Irori-{version}-linux.tar.gz"
        sums = f"{sha256_bytes(tarball)}  {tar_asset}\n".encode()
        server = StaticServer(
            {
                "/repos/irori-app/irori/releases/latest": f'{{"tag_name": "v{version}"}}'.encode(),
                f"/irori-app/irori/releases/download/v{version}/SHA256SUMS": sums,
                f"/irori-app/irori/releases/download/v{version}/{tar_asset}": tarball,
            }
        )
        try:
            with tempfile.TemporaryDirectory() as tmp:
                prefix = Path(tmp) / "local"
                res = self.run_installer(
                    "--user",
                    "--tarball",
                    env={
                        "IRORI_GITHUB_API": server.url,
                        "IRORI_GITHUB_DOWNLOAD": server.url,
                        "IRORI_USER_PREFIX": str(prefix),
                        "IRORI_ARCH": "x86_64",
                    },
                )
                self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
                host = prefix / "bin" / "irori-ext-host"
                self.assertTrue(os.access(host, os.X_OK))
                self.assertTrue(host.samefile(prefix / "lib" / "irori" / "irori-ext-host"))
                helper = prefix / "lib" / "irori" / "irori-bnet-gamelogin.exe"
                self.assertTrue(helper.is_file())
                self.assertEqual(helper.read_bytes(), b"MZ\x90\x00helper")

                # Also verify uninstall cleans up a libexec helper from install.sh.
                libexec_helper = prefix / "libexec" / "irori" / "irori-bnet-gamelogin.exe"
                libexec_helper.parent.mkdir(parents=True, exist_ok=True)
                libexec_helper.write_bytes(b"MZ")

                un = self.run_installer("--uninstall", env={"IRORI_USER_PREFIX": str(prefix)})
                self.assertEqual(un.returncode, 0, un.stderr)
                self.assertFalse(host.is_symlink())
                self.assertFalse(helper.exists())
                self.assertFalse(libexec_helper.exists())
                self.assertFalse(libexec_helper.parent.exists())
        finally:
            server.close()


if __name__ == "__main__":
    unittest.main()
