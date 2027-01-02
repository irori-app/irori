"""The local gallery only indexes immutable samples reviewed offline."""
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_theme_gallery as gallery


class GalleryTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.samples = root / "projects"
        self.shots = root / "shots"
        self.out = root / "gallery"
        self.shots.mkdir()
        (self.samples / "review").mkdir(parents=True)
        for name in gallery.SAMPLES:
            self.example(name)
            for width in gallery.VIEWS:
                header = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"
                header += width.to_bytes(4, "big") + gallery.VIEWS[width][2].to_bytes(4, "big")
                (self.shots / f"{name}-{width}.png").write_bytes(header)

    def example(self, name, **overrides):
        ident = "community." + name.lower()
        fields = dict(id=ident, name=name, version="0.1.0")
        manifest = dict(fields, author="Irori contributors", license="MIT", manifest_version=2, bigpicture={}, targets=["desktop", "bigpicture"],
                        scenes={key: {} for key in gallery.SCREENS})
        package = self.samples / (ident + ".irori-pack.zip")
        with zipfile.ZipFile(package, "w") as archive:
            archive.writestr("manifest.json", json.dumps(manifest))
            archive.writestr("preview.png", b"png")
        raw = package.read_bytes()
        review = dict(fields, kind="pack", action="release", author="Irori contributors",
                      details=dict(license="MIT", compatibility=">=1.6.8", dependencies=[]),
                      permissions=None, size_bytes=len(raw), sha256=hashlib.sha256(raw).hexdigest(),
                      preview_sha256=hashlib.sha256(b"png").hexdigest())
        review.update(overrides)
        with zipfile.ZipFile(self.samples / "review" / (ident + ".review.zip"), "w") as packet:
            packet.writestr("review.json", json.dumps(review))
            packet.writestr("package.irori-pack.zip", raw)
        (self.samples / f"{name}.irori-draft").write_text("{}")

    def build(self):
        gallery.build(self.samples, self.shots, self.out)

    def test_local_links_and_no_replacement(self):
        self.build()
        page = (self.out / "index.html").read_text(encoding="utf8")
        self.assertEqual(page.count("<article "), 6)
        self.assertNotIn("https:", page)
        self.assertEqual(len(list(self.out.glob("*.png"))), 36)
        with self.assertRaises(ValueError):
            self.build()

    def test_rejects_a_wide_capture_with_a_wrong_height_or_inconsistent_scale(self):
        path = self.shots / "Bolso-2560.png"
        sig = path.read_bytes()[:16]
        for width, height in [(2560, 1080), (5120, 720), (2560, 0)]:
            path.write_bytes(sig + width.to_bytes(4, "big") + height.to_bytes(4, "big"))
            with self.assertRaises(ValueError):
                self.build()
            self.assertFalse(self.out.exists())
        path.write_bytes(sig + (5120).to_bytes(4, "big") + (1440).to_bytes(4, "big"))
        self.build()

    def test_incomplete_evidence_stays_outside_the_gallery(self):
        (self.shots / "Orion-2560.png").unlink()
        with self.assertRaises(FileNotFoundError):
            self.build()
        self.assertFalse(self.out.exists())

    def test_no_privilege_or_content_drift(self):
        for changes in (dict(permissions=["read"]), dict(sha256="x"), dict(action="withdraw"),
                        dict(details=dict(license="MIT", dependencies=["community.x@*"]))):
            with self.subTest(change=changes):
                self.example("Farol", **changes)
                with self.assertRaises(ValueError):
                    self.build()
                self.assertFalse(self.out.exists())


if __name__ == "__main__":
    unittest.main()
