"""Check the editable starter, portable pack and generated types together."""
import json
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1] / "crates"


class LibraryTemplates(unittest.TestCase):
    def test_soft_console_pack_matches_studio(self):
        template = ROOT / "ui-dialogs/src/pane_designer/templates/soft-console.json"
        manifest = ROOT / "packs/examples/soft-console/manifest.json"
        scene = json.loads(manifest.read_text())["scenes"]["desktop.library"]
        self.assertEqual(json.loads(template.read_text()), scene["widgets"])
        shelf = scene["widgets"]["desk"]["shelf"]
        self.assertEqual(shelf["console"]["columns"], 4)
        self.assertEqual(shelf["console"]["banner_span"], 3)
        sources = [tile["parts"][0]["source"] for tile in scene["widgets"]["tiles"]]
        self.assertEqual(sources, ["resume", "music", "selection", "friends"])
