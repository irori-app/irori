"""Offline unit tests for scripts/pgo_train.py and scripts/pgo_build.py."""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import pgo_build  # noqa: E402
import pgo_train  # noqa: E402


class PgoTrainTests(unittest.TestCase):
    def test_seed_training_profile_creates_offline_library_and_art(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            irori_home = Path(tmp) / "irori"
            names = pgo_train.seed_training_profile(irori_home, 12)
            self.assertEqual(len(names), 12)

            lib = json.loads(
                (irori_home / "config" / "stores" / "sideload" / "library.json").read_text()
            )
            self.assertEqual(len(lib["apps"]), 12)
            first = lib["apps"][0]
            self.assertTrue(Path(first["cover_art"]).is_file())
            self.assertTrue(Path(first["background_art"]).is_file())
            self.assertTrue(Path(first["cover_art"]).read_bytes().startswith(b"\x89PNG\r\n\x1a\n"))

            settings = json.loads((irori_home / "config" / "settings.json").read_text())
            self.assertEqual(settings["iroriNetworkMode"], "offline")
            self.assertFalse(settings["checkForUpdatesOnStartup"])
            self.assertFalse(settings["iroriCheckForAppUpdates"])
            self.assertEqual(settings["iroriUi"]["libraryLayout"], "grid")
            self.assertTrue((irori_home / "config" / "state" / "onboarding-done").is_file())

    def test_build_isolated_env_redirects_home_and_strips_overlays(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            home = root / "home"
            irori_home = root / "irori-home"
            profraw = root / "profraw"
            home.mkdir()
            profraw.mkdir()

            with mock.patch.dict(
                "os.environ",
                {"MANGOHUD": "1", "WAYLAND_DISPLAY": "wayland-0"},
                clear=False,
            ):
                env = pgo_train.build_isolated_env(home, irori_home, profraw)
            self.assertEqual(env["HOME"], str(home))
            self.assertEqual(env["IRORI_HOME"], str(irori_home))
            self.assertNotIn("MANGOHUD", env)
            self.assertNotIn("WAYLAND_DISPLAY", env)
            self.assertTrue(env["LLVM_PROFILE_FILE"].startswith(str(profraw)))

    def test_merge_profraws_rejects_empty_dir(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            profraw = root / "profraw"
            profraw.mkdir()
            # Zero-byte file must be ignored and trigger an explicit error.
            (profraw / "empty.profraw").write_bytes(b"")
            with self.assertRaises(RuntimeError):
                pgo_train.merge_profraws(profraw, root / "merged.profdata", Path("/bin/true"))

    def test_glibc_dt_relr_gate(self) -> None:
        self.assertFalse(pgo_build.glibc_supports_dt_relr(None))
        self.assertFalse(pgo_build.glibc_supports_dt_relr((2, 35)))
        self.assertTrue(pgo_build.glibc_supports_dt_relr((2, 36)))
        self.assertTrue(pgo_build.glibc_supports_dt_relr((2, 39)))
        self.assertTrue(pgo_build.glibc_supports_dt_relr((2, 41)))


if __name__ == "__main__":
    unittest.main()
