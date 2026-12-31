"""Release builds of the same source must produce the same files."""

from pathlib import Path
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[1]


class ReproducibleBuildTests(unittest.TestCase):
    def test_xim_hash_keys_are_not_generated_at_compile_time(self):
        for name in ("Cargo.toml", "Cargo.toml.orig"):
            with self.subTest(manifest=name):
                manifest = tomllib.loads(
                    (ROOT / "crates" / "zed-xim" / name).read_text(encoding="utf-8")
                )
                features = manifest["dependencies"]["ahash"]["features"]
                self.assertNotIn("compile-time-rng", features)
                self.assertIn("runtime-rng", features)


if __name__ == "__main__":
    unittest.main()
