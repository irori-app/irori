"""Regression checks for Flathub, CachyOS/AUR source, and Nobara/Fedora RPM packaging."""
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tomllib
import unittest

ROOT = Path(__file__).resolve().parent.parent
WORKSPACE_VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]


class DistroPackagingTests(unittest.TestCase):
    def test_flatpak_manifest_drops_redundant_permissions_and_installs_symbolic_icon(self):
        manifest = (ROOT / "packaging/flatpak/app.irori.Irori.yml").read_text(encoding="utf-8")
        self.assertIn("runtime-version: '51'", manifest)
        self.assertNotIn("rename-desktop-file:", manifest)
        self.assertNotIn("rename-icon:", manifest)
        self.assertNotIn("--filesystem=xdg-data/applications", manifest)
        self.assertNotIn("--talk-name=org.freedesktop.Notifications", manifest)
        self.assertNotIn("--talk-name=org.freedesktop.Flatpak", manifest)
        self.assertNotIn("--talk-name=org.freedesktop.ScreenSaver", manifest)
        self.assertNotIn("--talk-name=org.freedesktop.PowerManagement.Inhibit", manifest)
        self.assertNotIn("--talk-name=org.kde.KWin.ScreenShot2", manifest)
        self.assertNotIn("--env=PATH=", manifest)
        self.assertNotIn("export RUSTFLAGS=", manifest)
        self.assertNotIn("--device=all", manifest)
        self.assertIn("--device=dri", manifest)
        self.assertIn("--device=input", manifest)
        self.assertIn("--device-if=all:!has-input-device", manifest)
        self.assertIn("--socket=wayland", manifest)
        self.assertIn("--socket=x11", manifest)
        self.assertNotIn("--socket=fallback-x11", manifest)
        self.assertIn("--allow=devel", manifest)
        self.assertIn("--allow=multiarch", manifest)
        self.assertIn("org.freedesktop.Platform.Compat.i386:", manifest)
        self.assertIn("versions: 26.08;26.08-extra;1.4", manifest)
        self.assertIn("egl/egl_external_platform.d", manifest)
        self.assertIn("lib/gbm", manifest)
        self.assertIn("autoprune-unless: active-gl-driver", manifest)
        self.assertNotIn("--talk-name=org.freedesktop.secrets", manifest)
        self.assertNotIn("--system-talk-name=org.freedesktop.login1", manifest)
        self.assertNotIn("--system-talk-name=org.freedesktop.NetworkManager", manifest)
        # Only BlueZ is needed on the system bus for Bluetooth discovery.
        self.assertEqual(
            re.findall(r"^\s*- --system-talk-name=(\S+)", manifest, re.MULTILINE),
            ["org.bluez"],
        )
        self.assertNotIn("--socket=system-bus", manifest)
        self.assertNotIn("--allow=bluetooth", manifest)
        self.assertNotIn("--talk-name=org.gnome.SessionManager", manifest)
        self.assertNotIn("--talk-name=org.kde.Shutdown", manifest)
        self.assertNotIn("--talk-name=org.kde.ksmserver", manifest)
        self.assertNotIn("--talk-name=org.kde.KWin", manifest)
        self.assertNotIn("--talk-name=org.xfce.SessionManager", manifest)
        self.assertFalse(manifest.startswith("#"))
        self.assertIn("packaging/app.irori.Irori.desktop", manifest)
        self.assertIn("packaging/app.irori.Irori.svg", manifest)
        self.assertIn("packaging/app.irori.Irori-symbolic.svg", manifest)
        self.assertIn("CARGO_NET_OFFLINE: 'true'", manifest)
        self.assertIn("irori-bnet-gamelogin.exe", manifest)

    def test_metainfo_declares_donation_url_for_flathub_and_bazzite_curation(self):
        metainfo = (ROOT / "packaging/linux/app.irori.Irori.metainfo.xml").read_text(encoding="utf-8")
        self.assertIn('<url type="donation">https://github.com/sponsors/countradooku</url>', metainfo)
        self.assertIn('<url type="contact">https://discord.gg/SxqY7ExZxY</url>', metainfo)

    def test_cachyos_source_pkgbuild_preserves_distro_flags_and_matches_version(self):
        pkgbuild = (ROOT / "packaging/cachyos/PKGBUILD").read_text(encoding="utf-8")
        self.assertIn("pkgbase=irori\n", pkgbuild)
        self.assertIn("pkgname=(irori irori-sign-in irori-session)\n", pkgbuild)
        self.assertIn(f"pkgver={WORKSPACE_VERSION}\n", pkgbuild)
        self.assertIn('cargo fetch --locked --target "$(rustc -vV | sed -n \'s/host: //p\')"', pkgbuild)
        self.assertIn("cargo build --frozen --release -p irori -p irori-sign-in -p irori-session", pkgbuild)
        self.assertNotIn("target-cpu=native", pkgbuild)
        self.assertNotRegex(pkgbuild, r"(?m)^\s*(export\s+)?(CFLAGS|CXXFLAGS|LDFLAGS|RUSTFLAGS)=")
        self.assertIn("app.irori.Irori-symbolic.svg", pkgbuild)
        self.assertIn("app.irori.Irori.metainfo.xml", pkgbuild)
        self.assertIn("if [ -f target/release/irori-bnet-gamelogin.exe ]; then", pkgbuild)
        self.assertIn('"$pkgdir/usr/libexec/irori/irori-bnet-gamelogin.exe"', pkgbuild)
        self.assertIn("libgcc", pkgbuild)
        self.assertNotIn("gcc-libs", pkgbuild)

        nvchecker = tomllib.loads((ROOT / "packaging/cachyos/.nvchecker.toml").read_text(encoding="utf-8"))
        self.assertEqual(nvchecker["irori"]["source"], "github")
        self.assertEqual(nvchecker["irori"]["github"], "irori-app/irori")
        self.assertEqual(nvchecker["irori"]["prefix"], "v")
        self.assertTrue(nvchecker["irori"]["use_latest_release"])

    def test_nobara_fedora_source_spec_uses_offline_vendor_build_and_validates_metadata(self):
        spec = (ROOT / "packaging/nobara-fedora/irori.spec").read_text(encoding="utf-8")
        self.assertIn(f"Version:        {WORKSPACE_VERSION}\n", spec)
        self.assertIn("Source1:        irori-%{version}-vendor.tar.zst\n", spec)
        self.assertIn("cargo build --offline --locked --release -p irori -p irori-sign-in -p irori-session", spec)
        self.assertIn("desktop-file-validate %{buildroot}%{_datadir}/applications/app.irori.Irori.desktop", spec)
        self.assertIn("appstreamcli validate --no-net %{buildroot}%{_metainfodir}/app.irori.Irori.metainfo.xml", spec)
        self.assertIn("find vendor -type f -name '*.rs' -exec chmod a-x {} +", spec)
        self.assertIn("%package sign-in", spec)
        self.assertIn("%package session", spec)
        self.assertNotIn("target-cpu=native", spec)
        self.assertIn("if [ -f target/release/irori-bnet-gamelogin.exe ]; then", spec)
        self.assertIn("%files -f bnet-gamelogin.files", spec)

        installed = set(re.findall(r"%\{buildroot\}(%\{_\w+\}/[\w./-]+)", spec))
        listed = set(re.findall(r"(?m)^(%\{_\w+\}/[\w./-]+)$", spec))
        self.assertEqual(installed, listed)

    def test_packaging_helper_scripts_have_valid_bash_syntax(self):
        scripts = (
            ROOT / "packaging/flatpak/generate-cargo-sources.sh",
            ROOT / "packaging/flatpak/validate.sh",
            ROOT / "packaging/cachyos/validate.sh",
            ROOT / "packaging/nobara-fedora/vendor.sh",
            ROOT / "packaging/nobara-fedora/validate.sh",
        )
        for script in scripts:
            self.assertTrue(script.is_file(), f"Missing script: {script}")
        if sys.platform == "win32" or not shutil.which("bash"):
            self.skipTest("POSIX bash required for bash -n syntax check")
        for script in scripts:
            result = subprocess.run(["bash", "-n", str(script)], capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, f"bash -n failed for {script}: {result.stderr}")

    def test_distribution_checklist_exists_and_has_no_em_or_en_dashes(self):
        checklist = (ROOT / "packaging/DISTRIBUTION_CHECKLIST.md").read_text(encoding="utf-8")
        self.assertNotIn("\u2014", checklist)
        self.assertNotIn("\u2013", checklist)
        self.assertIn("flathub/flathub", checklist)
        self.assertIn("chaotic-aur", checklist)
        self.assertIn("CachyOS/CachyOS-PKGBUILDS", checklist)
        self.assertIn("Nobara-Project/rpm-sources", checklist)


if __name__ == "__main__":
    unittest.main()
