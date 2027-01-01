"""Run the desktop guide examples offline with IRORI_BIN and its matching helper."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


EXAMPLES = Path(__file__).resolve().parents[1] / "examples/extensions"


@unittest.skipUnless(os.environ.get("IRORI_BIN"), "set IRORI_BIN to the desktop executable")
class ExtensionExamples(unittest.TestCase):
    def setUp(self):
        home = tempfile.TemporaryDirectory()
        self.addCleanup(home.cleanup)
        self.root = Path(home.name)
        self.bin = Path(os.environ["IRORI_BIN"]).resolve()

    def run_ext(self, *args):
        return subprocess.run(
            [self.bin, "ext", *args],
            cwd=self.root,
            env={**os.environ, "IRORI_HOME": str(self.root / "home")},
            check=True,
            timeout=30,
            stdout=subprocess.PIPE,
            text=True,
        ).stdout

    def compare(self, source, *options):
        archive = self.root / f"{source.name}.irori-ext.zip"
        self.run_ext("check", source, "--hub")
        self.run_ext("build", source, "--output", archive)

        def results(path):
            return json.loads(self.run_ext("test", path, *options, "--json"))["results"]

        actual = results(archive)
        self.assertEqual(results(source), actual)
        return actual

    def test_offline_picks(self):
        picks = EXAMPLES / "official"
        backlog = self.compare(picks / "backlog")
        self.assertEqual(backlog["collection.filter"][0]["metric"], 2)
        pulse = self.compare(picks / "pulse")
        self.assertEqual(pulse["collection.filter"][0]["id"], "played")
        bridge = self.compare(picks / "bridge")
        self.assertIn({"type": "transfer"}, bridge["ui.slot"]["children"])
        news = self.compare(picks / "community")
        self.assertEqual(news["feed.items"][0]["title"], "Demo")
        reviews = self.compare(picks / "insights")
        self.assertEqual(reviews["ui.action"]["node"]["children"][0]["value"], "80%")

    def test_studio_copies_preserve_offline_results(self):
        for slug in ("backlog", "pulse", "bridge", "community", "insights"):
            with self.subTest(slug=slug):
                source = EXAMPLES / "official" / slug
                project = self.root / f"community.example.{slug}"
                project.mkdir()
                manifest = json.loads((source / "extension.json").read_text())
                manifest["id"] = project.name
                manifest["name"] += f" ({project.name})"
                (project / "extension.json").write_text(json.dumps(manifest))
                (project / "index.js").write_bytes((source / "index.js").read_bytes())
                self.assertEqual(self.compare(project), self.compare(source))

    def test_desktop_samples(self):
        samples = EXAMPLES / "desktop"
        games = ("--event", "collection.filter", "--input", samples / "games.json")
        minutes = self.compare(samples / "minutes", *games)["collection.filter"][0]
        self.assertEqual(minutes["game_keys"], ["steam:3", "steam:2"])
        self.assertEqual(minutes["values"]["steam:3"], "47 min")
        session = self.compare(samples / "first-session", *games)["collection.filter"][0]
        self.assertEqual(session["game_keys"], ["steam:1"])
        wiki = self.compare(samples / "wiki", "--event", "ui.action", "--input", samples / "question.json")
        self.assertTrue(wiki["ui.action"]["notice"].startswith("Orbital Station"))


if __name__ == "__main__":
    unittest.main()
