"""Offline unit tests for scripts/prepare_release.py and scripts/build_aria2c.py."""

from __future__ import annotations

import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import build_aria2c  # noqa: E402
import prepare_release  # noqa: E402


def _seed_fake_repo(root: Path, version: str = "1.7.1") -> None:
    (root / "crates" / "core").mkdir(parents=True)
    (root / "crates" / "vendored").mkdir(parents=True)
    (root / "packaging" / "linux").mkdir(parents=True)
    (root / "packaging" / "cachyos").mkdir(parents=True)
    (root / "packaging" / "nobara-fedora").mkdir(parents=True)

    (root / "Cargo.toml").write_text(
        f"""[workspace]
members = ["crates/*"]
exclude = ["crates/vendored"]

[workspace.package]
version = "{version}"
edition = "2024"
""",
        encoding="utf-8",
    )
    (root / "crates" / "core" / "Cargo.toml").write_text(
        """[package]
name = "irori-core"
version.workspace = true
""",
        encoding="utf-8",
    )
    (root / "crates" / "vendored" / "Cargo.toml").write_text(
        """[package]
name = "vendored-lib"
version = "0.2.0"
""",
        encoding="utf-8",
    )
    (root / "Cargo.lock").write_text(
        f"""version = 4

[[package]]
name = "irori-core"
version = "{version}"
dependencies = ["serde"]

[[package]]
name = "serde"
version = "1.0.219"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "deadbeef"

[[package]]
name = "vendored-lib"
version = "0.2.0"
""",
        encoding="utf-8",
    )
    (root / "packaging" / "linux" / "app.irori.Irori.metainfo.xml").write_text(
        f"""<?xml version="1.0" encoding="UTF-8"?>
<component type="desktop-application">
  <id>app.irori.Irori</id>
  <releases>
    <release version="{version}" date="2026-12-29">
      <description>
        <p>Initial release summary.</p>
      </description>
    </release>
  </releases>
</component>
""",
        encoding="utf-8",
    )
    (root / "packaging" / "cachyos" / "PKGBUILD").write_text(
        f"""pkgbase=irori
pkgver={version}
pkgrel=2
""",
        encoding="utf-8",
    )
    (root / "packaging" / "nobara-fedora" / "irori.spec").write_text(
        f"""Name:           irori
Version:        {version}
Release:        2%{{?dist}}

%changelog
* Tue Dec 29 2026 Irori developers <https://github.com/irori-app/irori> - {version}-1
- Release {version}: previous entry
""",
        encoding="utf-8",
    )


class PrepareReleaseTests(unittest.TestCase):
    def test_check_passes_on_real_repository(self) -> None:
        version = prepare_release.tomllib.loads(
            (prepare_release.ROOT / "Cargo.toml").read_text(encoding="utf-8")
        )["workspace"]["package"]["version"]
        self.assertEqual(prepare_release.check_release_files(prepare_release.ROOT, version), [])

    def test_prepare_updates_all_five_files_with_english_rpm_date_and_escaped_xml(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _seed_fake_repo(root, "1.7.1")

            rc = prepare_release.main([
                "v1.7.2",
                "--root",
                str(root),
                "--date",
                "2026-12-30",
                "--summary",
                "Faster release builds & hybrid AppImage fixes",
                "--note",
                "Added host-glibc fast path",
            ])
            self.assertEqual(rc, 0)
            self.assertEqual(prepare_release.check_release_files(root, "1.7.2"), [])

            lock_text = (root / "Cargo.lock").read_text(encoding="utf-8")
            self.assertIn('name = "irori-core"\nversion = "1.7.2"', lock_text)
            self.assertIn('name = "serde"\nversion = "1.0.219"', lock_text)
            self.assertIn('name = "vendored-lib"\nversion = "0.2.0"', lock_text)

            pkgbuild = (root / "packaging/cachyos/PKGBUILD").read_text(encoding="utf-8")
            self.assertIn("pkgver=1.7.2\n", pkgbuild)
            self.assertIn("pkgrel=1\n", pkgbuild)

            spec = (root / "packaging/nobara-fedora/irori.spec").read_text(encoding="utf-8")
            self.assertIn("Version:        1.7.2\n", spec)
            self.assertIn("Release:        1%{?dist}\n", spec)
            self.assertIn(
                "* Wed Dec 30 2026 Irori developers <https://github.com/irori-app/irori> - 1.7.2-1",
                spec,
            )

            metainfo = (root / "packaging/linux/app.irori.Irori.metainfo.xml").read_text(encoding="utf-8")
            self.assertIn("<p>Faster release builds &amp; hybrid AppImage fixes</p>", metainfo)
            self.assertIn("<li>Added host-glibc fast path</li>", metainfo)

    def test_prepare_refuses_empty_metainfo_release_without_summary(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _seed_fake_repo(root, "1.7.1")
            rc = prepare_release.main(["1.7.2", "--root", str(root), "--date", "2026-12-30"])
            self.assertEqual(rc, 1)

    def test_check_catches_missing_description_or_stale_distro_manifest(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _seed_fake_repo(root, "1.7.1")
            (root / "packaging/cachyos/PKGBUILD").write_text("pkgver=1.7.0\npkgrel=1\n", encoding="utf-8")
            (root / "packaging/linux/app.irori.Irori.metainfo.xml").write_text(
                '<component><releases><release version="1.7.1" date="2026-12-29"/></releases></component>',
                encoding="utf-8",
            )
            errors = prepare_release.check_release_files(root, "1.7.1")
            self.assertTrue(any("PKGBUILD" in e for e in errors), errors)
            self.assertTrue(any("<description>" in e for e in errors), errors)


class BuildAria2cTests(unittest.TestCase):
    def test_configure_args_differ_for_linux_and_macos(self) -> None:
        linux_args = build_aria2c.configure_args("linux")
        self.assertIn("--with-openssl", linux_args)
        self.assertNotIn("--with-appletls", linux_args)

        macos_args = build_aria2c.configure_args("darwin")
        self.assertIn("--with-appletls", macos_args)
        self.assertIn("--without-openssl", macos_args)

    def test_cached_binary_reuses_cache_and_writes_github_env(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cache_dir = root / "cache"
            cache_dir.mkdir()
            fake_bin = cache_dir / "aria2c"
            fake_bin.write_text("#!/bin/sh\necho 'aria2 version 1.37.0 BitTorrent HTTPS'\n", encoding="utf-8")
            fake_bin.chmod(0o755)
            gh_env = root / "github_env"

            with mock.patch.object(build_aria2c.sys, "platform", "linux"):
                rc = build_aria2c.main(["--cache-dir", str(cache_dir), "--github-env", str(gh_env)])
            self.assertEqual(rc, 0)
            self.assertEqual(gh_env.read_text(encoding="utf-8").strip(), f"IRORI_ARIA2_BIN={fake_bin}")

    def test_sha256_verification_rejects_tampered_archive(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            sample = Path(tmp) / "aria2.tar.xz"
            sample.write_bytes(b"corrupted")
            with self.assertRaisesRegex(RuntimeError, "SHA-256 mismatch"):
                build_aria2c.verify_sha256(sample, build_aria2c.ARIA2_SHA256)


if __name__ == "__main__":
    unittest.main()
