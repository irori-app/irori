"""Exercise the eight library add-ons against the isolated Irori fixture worker.

Set IRORI_BIN to the desktop executable with its matching irori-ext-host.
"""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from extension_profiles import isolated_paths

ROOT = Path(__file__).resolve().parents[2] / "examples/extensions/official"
PACKAGES = ("copies", "couch", "curator", "compass", "atlas", "shuffle", "pin", "scorecard")


def game(key, title=None, *, tags=(), genres=(), installed=False, minutes=0):
    runner, app_name = key.split(":", 1)
    return dict(key=key, title=title or key, runner=runner, app_name=app_name, tags=tags,
                genres=genres, is_installed=installed, playtime_mins=minutes)


class AccessTests(unittest.TestCase):
    def test_minimal_grants_and_no_automatic_writes(self):
        for name in PACKAGES:
            with self.subTest(name=name):
                doc = json.loads((ROOT / name / "extension.json").read_text("utf-8"))
                access = {"library_read": True}
                events = ["collection.filter"]
                if name in ("atlas", "shuffle"):
                    access["ui_slots"] = ["sidebar_page"]
                if name in ("pin", "scorecard"):
                    access["ui_slots"] = ["game_page_section"]
                if name == "pin":
                    access.update(collections_read=True, collections_write=True)
                if name == "scorecard":
                    access["library_write"] = True
                if name == "atlas":
                    events.append("ui.slot")
                if name in ("shuffle", "pin", "scorecard"):
                    events = ["ui.slot", "ui.action"]
                self.assertEqual(doc["permissions"], access)
                self.assertCountEqual(doc["events"], events)
                self.assertEqual(doc["id"], "irori." + name)


@unittest.skipUnless(os.environ.get("IRORI_BIN"), "set IRORI_BIN to the desktop executable")
class LibraryTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.env = {**os.environ, **isolated_paths(self.root)}
        self.binary = Path(os.environ["IRORI_BIN"]).resolve()

    def invoke(self, name, event, value, scenario="normal", **options):
        source = ROOT / name
        if options:
            source = Path(tempfile.mkdtemp(dir=self.root)) / name
            shutil.copytree(ROOT / name, source)
            path = source / "extension.json"
            manifest = json.loads(path.read_text("utf-8"))
            fields = {field["id"]: field["control"] for field in manifest["options"]["fields"]}
            for key, default in options.items():
                fields[key]["default"] = default
            path.write_text(json.dumps(manifest), encoding="utf-8")
        fixture = self.root / "input.json"
        fixture.write_text(json.dumps(value), encoding="utf-8")
        run = subprocess.run(
            [self.binary, "ext", "test", source, "--json", "--event", event, "--input",
             fixture, "--scenario", scenario], cwd=self.root, env=self.env,
            capture_output=True, text=True, encoding="utf-8", timeout=30)
        self.assertEqual(run.returncode, 0, run.stderr + run.stdout)
        response = json.loads(run.stdout)
        self.assertTrue(response["ok"])
        return response["results"][event], response["inspector"]["calls"]

    def select(self, name, games, **options):
        rows, calls = self.invoke(name, "collection.filter", {"games": games}, **options)
        self.assertEqual(calls, 0)
        return {row["id"]: row for row in rows}

    def action(self, name, command, scenario="normal", key="steam:0"):
        payload = dict(slot="game_page_section", game=game(key), action_id=command)
        return self.invoke(name, "ui.action", payload, scenario)

    def test_copies_requires_distinct_sources_and_keeps_editions_separate(self):
        games = [
            game("gog:1", "Foo™"), game("steam:1", "FOO", installed=True),
            game("gog:2", "Foo Deluxe"), game("gog:3", "Foo Deluxe"),
            game("epic:4", "Second  Game", installed=True),
            game("gog:4", " second game ", installed=True),
            game("steam:5", " "), game("gog:5", " "),
        ]
        result = self.select("copies", games)
        self.assertEqual(result["matches"]["game_keys"], ["steam:1", "gog:1"])
        self.assertEqual(result["multiple"]["game_keys"], ["epic:4", "gog:4"])

    def test_couch_requires_local_multiplayer_and_ranks_installed_first(self):
        games = [
            game("steam:1", tags=["Multijogador local"]), game("gog:2", tags=["Online Co-op"]),
            game("epic:3", genres=["Shared/Split Screen Co-op"], installed=True),
            game("steam:4", tags=["Co-op", "Multiplayer"], installed=True),
        ]
        self.assertEqual(self.select("couch", games)["local"]["game_keys"], ["epic:3", "steam:1"])
        local = self.select("couch", games, installed_only=True, language="pt_BR")["local"]
        self.assertEqual((local["name"], local["game_keys"]), ("Para jogar no sofá", ["epic:3"]))

    def test_compass_prefers_played_genres_and_deduplicates_titles(self):
        games = [
            game("gog:0", minutes=100), game("gog:1", "Past", genres=["RPG"], minutes=60),
            game("gog:2", genres=["Action"], minutes=500),
            game("steam:1", "Past", genres=["RPG"]), game("steam:2", "Twin", genres=["rpg"]),
            game("gog:3", "Twin", genres=[" RPG "], installed=True),
            game("gog:4", genres=["sports"]), game("gog:5", genres=["action"]),
        ]
        picks = self.select("compass", games)["matches"]
        self.assertEqual(picks["game_keys"], ["gog:5", "gog:3"])
        picks = self.select("compass", games, installed_only=True)["matches"]
        self.assertEqual(picks["game_keys"], ["gog:3"])
        games.extend(game(f"epic:{i}", genres=["RPG"]) for i in range(1000))
        self.assertEqual(len(self.select("compass", games, limit=3)["matches"]["game_keys"]), 3)
        self.assertEqual(self.select("compass", games[-5:])["matches"]["game_keys"], [])

    def test_curator_queues_do_not_overlap(self):
        result = self.select("curator", [
            game("x:1", genres=[" "]), game("x:2", genres=["Action"]),
            game("x:3", tags=["Local"]), game("x:4", genres=["Action"], tags=["Local"])
        ])
        self.assertEqual({k: v["game_keys"] for k, v in result.items()},
                         {"empty": ["x:1"], "tags": ["x:2"], "genres": ["x:3"]})

    def test_atlas_uses_matching_scales_and_groups_other_stores(self):
        games = [game(f"runner{i}:0", installed=i % 2 == 0) for i in range(6)]
        games.append(game("runner0:1"))
        rows = self.select("atlas", games)
        self.assertEqual(rows["installed"]["series"], [1, 0, 1, 0, 1])
        self.assertEqual(rows["missing"]["series"], [1, 1, 0, 1, 1])
        self.assertEqual(rows["installed"]["caption"], rows["missing"]["caption"])
        for row in rows.values():
            self.assertEqual(sum(row["series"]), row["metric"])
            self.assertEqual(row["metric"], len(row["game_keys"]))

    def test_shuffle_is_bounded_and_handles_empty_library(self):
        payload = dict(slot="sidebar_page", action_id="refresh")
        result, calls = self.invoke("shuffle", "ui.action", payload)
        self.assertIn(calls, (1, 2))
        self.assertEqual(result["notice"], result["node"]["children"][0]["text"])
        result, calls = self.invoke("shuffle", "ui.action", payload, "empty")
        self.assertEqual(calls, 1)
        self.assertEqual(result["node"]["children"][0]["text"], "Empty library.")
        result, _ = self.invoke("shuffle", "ui.action", payload, "denied")
        self.assertEqual(result, {"notice": "Library unavailable."})

    def test_pin_add_remove_and_declined_access(self):
        for command, opposite in (("pin", "unpin"), ("unpin", "pin")):
            result, calls = self.action("pin", command)
            self.assertEqual(calls, 1)
            self.assertEqual(result["node"]["children"][0]["action_id"], opposite)
            declined, _ = self.action("pin", command, "denied")
            self.assertNotIn("node", declined)
            self.assertIn("Could not", declined["notice"])
        self.assertEqual(self.action("pin", "delete"), (None, 0))

    def test_scorecard_read_valid_scores_clear_and_failures(self):
        result, calls = self.action("scorecard", "show")
        self.assertEqual(calls, 1)
        self.assertEqual(result["node"]["children"][0]["text"], "Unrated")
        for stars in range(6):
            result, calls = self.action("scorecard", f"rate{stars}")
            self.assertEqual(calls, 1)
            self.assertEqual(result["node"]["children"][0]["text"], f"{stars}/5" if stars else "Unrated")
        for command in ("rate6", "rate-1", "rate30", "rate", "save"):
            self.assertEqual(self.action("scorecard", command), (None, 0))
        for action, mode in (("show", "unavailable"), ("rate5", "denied")):
            result, _ = self.action("scorecard", action, mode, key="steam:42")
            self.assertIn("unavailable", result["notice"])
            self.assertNotIn("node", result)


if __name__ == "__main__":
    unittest.main()
