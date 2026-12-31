"""Offline tests for the seven local progress extensions.

Set IRORI_BIN to a build with its matching irori-ext-host for archive checks.
Node, if installed, also exercises richer synthetic histories and queue states.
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
PERMISSIONS = {
    "journal": {"sessions_read"},
    "rhythm": {"sessions_read"},
    "laurels": {"achievements_read"},
    "highlights": {"sessions_read", "achievements_read"},
    "milestone": set(),
    "queue": {"downloads_read", "downloads_control"},
    "bandwidth": {"downloads_read"},
}


class ProgressExtensions(unittest.TestCase):
    def test_least_privilege(self):
        for name, grants in PERMISSIONS.items():
            with self.subTest(extension=name):
                manifest = json.loads((ROOT / name / "extension.json").read_text("utf-8"))
                self.assertEqual(manifest["id"], "irori." + name)
                slot = "sidebar_page" if "downloads_read" in grants else "game_page_section"
                self.assertEqual(manifest["permissions"], {
                    "ui_slots": [slot], "library_read": True, **dict.fromkeys(grants, True),
                })
                hooks = {"ui.slot", "ui.action"}
                if name == "milestone":
                    hooks.add("collection.filter")
                self.assertEqual(set(manifest["events"]), hooks)

    @unittest.skipUnless(shutil.which("node"), "Node needed for synthetic history tests")
    def test_interactive_panels(self):
        subprocess.run(["node", Path(__file__).with_name("progress53.cjs")], check=True, timeout=15)

    @unittest.skipUnless(os.environ.get("IRORI_BIN"), "set IRORI_BIN for real worker tests")
    def test_archives(self):
        binary = Path(os.environ["IRORI_BIN"]).resolve()
        with tempfile.TemporaryDirectory() as temp:
            folder = Path(temp)
            env = {**os.environ, **isolated_paths(folder / "profile")}

            def run(*args):
                return subprocess.run(
                    [binary, "ext", *args], check=True, timeout=30,
                    cwd=folder, env=env, stdout=subprocess.PIPE, text=True, encoding="utf-8",
                ).stdout

            def click(name, payload):
                fixture = folder / "input.json"
                fixture.write_text(json.dumps(payload), encoding="utf-8")
                outcome = run("test", folder / (name + ".irori-ext.zip"), "--event",
                              "ui.action", "--input", fixture, "--json")
                return json.loads(outcome)["results"]["ui.action"]["node"]["children"]

            for name in PERMISSIONS:
                with self.subTest(extension=name):
                    archive = folder / (name + ".irori-ext.zip")
                    run("build", ROOT / name, "--output", archive)
                    run("check", archive, "--hub")
                    for mode in ("normal", "empty", "unavailable", "denied"):
                        result = json.loads(run("test", archive, "--scenario", mode, "--json"))
                        self.assertTrue(result["ok"])
                        self.assertTrue(result["action_returned"])
                        self.assertEqual(result["results"]["ui.slot"]["type"], "card")
                        self.assertLessEqual(result["inspector"]["calls"], 2)

            paused = click("queue", dict(slot="sidebar_page", action_id="pause"))
            self.assertEqual(paused[1]["action_id"], "resume")
            progress = click("milestone", dict(slot="game_page_section", action_id="progress",
                                               game=dict(runner="steam", app_name="1")))
            self.assertEqual(progress[0]["type"], "progress")
            self.assertAlmostEqual(progress[0]["value"], 47 / 600)


if __name__ == "__main__":
    unittest.main()
