"""The website image builds with only website/ as its Docker context."""
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class AddonGuides(unittest.TestCase):
    def test_site_has_the_same_offline_handbook_as_the_desktop(self):
        handbook = ROOT / "assets/docs/handbook.json"
        site = ROOT / "website/src/data/handbook.json"
        self.assertEqual(site.read_bytes(), handbook.read_bytes(),
                         "Copy assets/docs/handbook.json into website/src/data/ after edits")

    def test_publication_guide_covers_both_package_types(self):
        guide = (ROOT / "docs/EXTENSIONS.md").read_text()
        for kind in ("ext", "pack"):
            for action in ("submit", "withdraw"):
                self.assertIn(f"irori {kind} {action}", guide)
        self.assertIn("--confirm DIGEST --output", guide)
