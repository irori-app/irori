"""Offline tests for the add-on fixture generator."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import wave

import extension_catalog as catalog
import extension_profiles as profiles


class ExtensionProfiles(unittest.TestCase):
    def test_home_layout_and_pins(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "fixtures"
            profiles.prepare(root, 0)
            launch = json.loads((root / "launch.json").read_text(encoding="utf-8"))
            self.assertEqual(set(launch), {"clean", "old", "conflict", "safe"})
            settings = {}
            for name, spec in launch.items():
                home = root / "profiles" / name
                self.assertEqual(Path(spec["env"]["IRORI_HOME"]), home)
                self.assertTrue(Path(spec["env"]["HOME"]).is_relative_to(home))
                self.assertEqual(spec["args"], ["--safe-mode"] if name == "safe" else [])
                data = json.loads((home / "config/settings.json").read_text(encoding="utf-8"))
                self.assertEqual(data["iroriNetworkMode"], "offline")
                settings[name] = data

            self.assertFalse((root / "profiles/clean/data/packs").exists())
            self.assertIn("emberUi", settings["old"])
            self.assertNotIn("iroriUi", settings["old"])
            self.assertEqual(settings["conflict"], settings["safe"])
            self.assertEqual(settings["safe"]["iroriUi"]["packSlots"], profiles.SLOTS)
            packs = root / "profiles/conflict/data/packs"
            self.assertEqual(set(profiles.SLOTS.values()), {p.name for p in packs.iterdir()})
            with wave.open(str(packs / "example.click/sounds/move.wav"), "rb") as wav:
                self.assertLess(wav.getnframes(), wav.getframerate())
            with self.assertRaises(FileExistsError):
                profiles.prepare(root, 300)

    def test_rejects_foreign_ids_even_with_matching_count(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with patch("extension_profiles.subprocess.run") as run:
                run.return_value.stdout = "Other unrelated Unrelated\n"
                with self.assertRaisesRegex(RuntimeError, "refusing timings"):
                    profiles.measure_list(Path("irori"), root, 1)
                self.assertFalse((root / "list.json").exists())


class SourceCatalog(unittest.TestCase):
    def test_index_and_version_changes(self):
        entries = catalog.source_index(catalog.ROOT)
        self.assertEqual(entries, json.loads((catalog.ROOT / catalog.INDEX).read_text("utf-8")))
        self.assertTrue({"irori." + x for x in ("pulse", "backlog", "insights", "bridge", "community")} <= entries.keys())
        item = entries["irori.pulse"].copy()
        item["permissions"] = {}
        with self.assertRaises(ValueError):
            catalog.check_updates(entries, {"irori.pulse": item})
        item["version"] = "9999.0.0"
        catalog.check_updates(entries, {"irori.pulse": item})

    def test_unexpected_files_never_enter_index(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "official").mkdir()
            project = root / "community" / "community.lantern"
            project.mkdir(parents=True)
            (project / "secrets.txt").write_text("example", encoding="utf-8")
            with self.assertRaises(ValueError):
                catalog.source_index(root)


if __name__ == "__main__":
    unittest.main()
