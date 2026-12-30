"""SignPath's artifact configurations match what release.yml sends it."""
import fnmatch
from pathlib import Path
import re
import unittest
import xml.etree.ElementTree as ET

import release_manifests

ROOT = Path(__file__).resolve().parent.parent
CONFIGS = ROOT / ".signpath" / "artifact-configurations"
WORKFLOW = ROOT / ".github" / "workflows" / "release.yml"
NS = "{http://signpath.io/artifact-configuration/v1}"


def slugs() -> set[str]:
    text = WORKFLOW.read_text(encoding="utf-8")
    return set(re.findall(r"artifact-configuration-slug:\s*(\S+)", text))


def signed_paths(slug: str) -> list[str]:
    """The paths of the zip's files the configuration signs, in order."""
    root = ET.parse(CONFIGS / f"{slug}.xml").getroot()
    if root.tag != f"{NS}artifact-configuration":
        raise AssertionError(f"{slug}.xml: unexpected root {root.tag}")
    (archive,) = list(root)
    if archive.tag != f"{NS}zip-file":
        raise AssertionError(f"{slug}.xml: GitHub artifacts arrive as a zip, not {archive.tag}")
    paths = []
    for file in archive:
        if file.tag != f"{NS}pe-file":
            raise AssertionError(f"{slug}.xml: unexpected {file.tag}")
        if file.find(f"{NS}authenticode-sign") is None:
            raise AssertionError(f"{slug}.xml: {file.get('path')} is not signed")
        if file.get("product-name") != "Irori":
            raise AssertionError(f"{slug}.xml: {file.get('path')} has no product-name constraint")
        paths.append(file.get("path"))
    return paths


class SignPathTests(unittest.TestCase):
    def test_every_slug_the_workflow_names_has_a_configuration(self):
        self.assertEqual(slugs(), {"executables", "installer"})
        on_disk = {path.stem for path in CONFIGS.glob("*.xml")}
        self.assertEqual(on_disk, slugs())

    def test_executables_sign_all_windows_programs(self):
        self.assertEqual(
            signed_paths("executables"),
            [
                "irori.exe",
                "irori-sign-in.exe",
                "irori-ext-host.exe",
                "irori-bnet-gamelogin.exe",
            ],
        )

    def test_workflow_uploads_and_verifies_every_signed_executable(self):
        text = WORKFLOW.read_text(encoding="utf-8")
        for exe in signed_paths("executables"):
            self.assertIn(f"target/release/{exe}", text)
            self.assertIn(f"'{exe}'", text)

    def test_installer_matches_each_setup_and_nothing_else(self):
        (pattern,) = signed_paths("installer")
        names = release_manifests.artifact_names("1.2.3")
        for key, name in names.items():
            with self.subTest(name=name):
                self.assertEqual(fnmatch.fnmatch(name, pattern), key.endswith("-setup"))

    def test_release_workflow_preflights_metainfo_signpath_and_macos_assets(self):
        text = WORKFLOW.read_text(encoding="utf-8")
        self.assertIn("SIGNPATH_ORGANIZATION_ID must be a valid UUID", text)
        self.assertIn("app.irori.Irori.metainfo.xml", text)
        self.assertIn("scripts/prepare_release.py", text)
        self.assertIn("Release tags must build all targets without repackage_tag", text)
        self.assertIn("needs.linux-appimage.result == 'success'", text)
        self.assertEqual(text.count("CARGO_PROFILE_RELEASE_LTO: thin"), 2)
        self.assertEqual(text.count("CARGO_PROFILE_RELEASE_CODEGEN_UNITS: '16'"), 2)
        self.assertIn("--rustc-wrapper sccache", text)
        self.assertIn("CMAKE_C_COMPILER_LAUNCHER=sccache", text)
        for name in (
            "Irori-$VERSION-macos-arm64.dmg",
            "Irori-$VERSION-macos-arm64.zip",
            "Irori-$VERSION-macos-x86_64.dmg",
            "Irori-$VERSION-macos-x86_64.zip",
        ):
            self.assertIn(name, text)


if __name__ == "__main__":
    unittest.main()
