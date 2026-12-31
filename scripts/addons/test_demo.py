"""Offline tests for the opt-in Linux rehearsal profile."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

if __package__:
    from . import demo
else:
    import demo

from extension_profiles import isolated_paths


def read(path):
    return json.loads(path.read_text("utf-8"))


class DemoTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.kit = Path(tmp.name) / "Kit de demonstração"
        self.seed = self.kit / "demo"
        demo.prepare(self.seed)
        self.profile = self.kit / "perfis/demo"

    def test_seed_is_portable_and_contains_no_launch_targets(self):
        with self.assertRaises(FileExistsError):
            demo.prepare(self.seed)
        settings = read(self.seed / "config/settings.json")
        self.assertEqual(settings["iroriNetworkMode"], "offline")
        self.assertFalse(settings["iroriCheckForAppUpdates"])
        self.assertFalse(settings["checkForUpdatesOnStartup"])
        for path in self.seed.rglob("*"):
            if path.is_file():
                self.assertFalse(path.stat().st_mode & 0o111)
                if path.suffix in (".json", ".jsonl"):
                    text = path.read_text("utf-8")
                    self.assertNotIn("://", text)
                    self.assertNotIn(str(self.kit), text)
        for app in read(self.seed / "config/stores/sideload/library.json")["apps"]:
            self.assertEqual(set(app), {"app_name", "title", "platform", "genres",
                                       "description", "cover_art", "background_art"})
            for field in ("cover_art", "background_art"):
                art = self.seed / "usuario" / app[field].removeprefix("~/")
                self.assertTrue(art.read_bytes().startswith(b"RIFF"))
        gog, = read(self.seed / "cache/stores/gog/library.json")
        self.assertFalse(gog["installable"])
        self.assertFalse(gog.get("install"))

    def test_session_and_achievement_totals_agree(self):
        state = self.seed / "config/state"
        history = (state / "sessions.jsonl").read_text("utf-8")
        sessions = [json.loads(row) for row in history.splitlines()]
        times = read(state / "library.json")["playtime"]
        self.assertEqual(times["sideload:r53tide"]["total_minutes"], 540)
        self.assertEqual(times["sideload:r53summit"]["total_minutes"], 720)
        for key, record in times.items():
            rows = [row for row in sessions if row["game"] == key]
            self.assertEqual(sum(row["seconds"] for row in rows), 60 * record["total_minutes"])
            self.assertEqual(rows[0]["started"], record["first_played"])
            self.assertEqual(rows[-1]["started"], record["last_played"])
        earned = read(state / "achievements.json")["games"]["sideload:r53tide"]
        self.assertEqual(len(earned["history"]), earned["unlocked"])

    def launcher(self, *args, fail=False):
        # Observe the final launch parameters without opening a window.
        (self.kit / "catalogo/08-full").mkdir(parents=True, exist_ok=True)
        launcher = self.kit / "Testar-Irori.sh"
        shutil.copyfile(Path(__file__).with_name("launch-rehearsal.sh"), launcher)
        stub = self.kit / "irori"
        stub.write_text('#!/bin/sh\nprintf "%s\\n" "$IRORI_HOME" "$HOME" "$1"\n', encoding="utf-8")
        stub.chmod(0o700)
        shutil.copy(stub, self.kit / "irori-ext-host")
        result = subprocess.run(["sh", launcher, *args], env={**os.environ, **isolated_paths(self.kit / "empty")},
                                capture_output=True, text=True, encoding="utf-8", timeout=20)
        self.assertEqual(result.returncode, int(fail), result.stderr)
        if not fail:
            expected = self.profile if args else self.kit / "perfis/galeria"
            self.assertEqual(result.stdout.splitlines()[-3:],
                             [str(expected), str(expected / "usuario"), "irori://settings/addons"])

    @unittest.skipUnless(sys.platform == "linux", "Linux rehearsal launcher")
    def test_demo_is_opt_in_and_reuses_user_changes(self):
        self.launcher()
        self.assertFalse(self.profile.exists())
        gallery = self.kit / "perfis/galeria/config"
        self.assertFalse((gallery / "stores").exists())
        self.launcher("demo")
        library = self.profile / "config/state/library.json"
        self.assertEqual(read(library), read(self.seed / "config/state/library.json"))
        library.write_text('{"ratings": {}}', encoding="utf-8")
        self.launcher("demo")
        self.assertEqual(read(library), {"ratings": {}})
        self.assertTrue(read(self.seed / "config/state/library.json")["ratings"])
        self.assertFalse((gallery / "stores").exists())

    @unittest.skipUnless(sys.platform == "linux", "Linux rehearsal launcher")
    def test_demo_will_not_seed_an_existing_directory_or_symlink(self):
        self.profile.mkdir(parents=True)
        self.launcher("demo", fail=True)
        self.assertEqual(list(self.profile.iterdir()), [])
        self.profile.rmdir()
        self.profile.symlink_to(self.seed, target_is_directory=True)
        self.launcher("demo", fail=True)

    @unittest.skipUnless(sys.platform == "linux", "Linux rehearsal launcher")
    def test_missing_or_linked_seed_is_never_promoted(self):
        art = self.seed / "usuario/capas"
        (art / "other.webp").symlink_to(art / "tide-cover.webp")
        self.launcher("demo", fail=True)
        self.assertFalse(self.profile.exists())
        (art / "other.webp").unlink()
        (self.seed / "config/stores/sideload/library.json").unlink()
        self.launcher("demo", fail=True)
        self.assertFalse(self.profile.exists())

    @unittest.skipUnless(os.environ.get("IRORI_BIN"), "set IRORI_BIN to the desktop executable")
    def test_cli_list_and_collection_hooks(self):
        binary = Path(os.environ["IRORI_BIN"]).resolve()
        shutil.copytree(self.seed, self.profile)
        env = {**os.environ, **isolated_paths(self.profile), "HOME": str(self.profile / "usuario")}

        def run(*args):
            result = subprocess.run([binary, *args], cwd=self.profile, env=env,
                                    capture_output=True, text=True, encoding="utf-8", timeout=30)
            self.assertEqual(result.returncode, 0, result.stderr + result.stdout)
            return result.stdout

        listed = run("list").splitlines()
        self.assertEqual(len(listed), 10)
        self.assertEqual({row.split()[0] for row in listed if row.strip().endswith("Tide")}, {"Other", "GOG"})
        local = read(self.profile / "config/stores/sideload/library.json")["apps"]
        gog = read(self.profile / "cache/stores/gog/library.json")
        times = read(self.profile / "config/state/library.json")["playtime"]
        games = []
        for app in local + gog:
            runner = app.get("runner", "sideload")
            key = runner + ":" + app["app_name"]
            games.append(dict(key=key, runner=runner, app_name=app["app_name"], title=app["title"],
                              genres=app["genres"], tags=[], is_installed=False,
                              playtime_mins=times.get(key, {}).get("total_minutes", 0)))
        fixture = self.kit / "snapshot.json"
        fixture.write_text(json.dumps({"games": games}), encoding="utf-8")

        def groups(name):
            source = Path(__file__).resolve().parents[2] / "examples/extensions/official" / name
            result = json.loads(run("ext", "test", source, "--json", "--event", "collection.filter",
                                    "--input", fixture))
            return {row["id"]: row["game_keys"] for row in result["results"]["collection.filter"]}

        self.assertEqual(groups("copies")["matches"], ["sideload:r53tide", "gog:r53tidealt"])
        self.assertEqual(groups("couch")["local"], ["sideload:r53tide", "sideload:r53summit2"])
        self.assertEqual(groups("curator")["empty"], ["sideload:r53tide3", "sideload:r53dawn3"])
        self.assertEqual(len(groups("compass")["matches"]), 4)
        self.assertEqual(groups("milestone"), {"close": ["sideload:r53tide"], "reached": ["sideload:r53summit"]})


if __name__ == "__main__":
    unittest.main()
