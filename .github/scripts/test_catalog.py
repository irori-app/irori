"""Tests for catalog.py: python3 -m unittest discover -s .github/scripts -p "test_*.py"."""

from __future__ import annotations

import contextlib
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import catalog  # noqa: E402

REPO_ROOT = SCRIPT_DIR.parents[1]


def _write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")


def _make_sample_repo(root: Path) -> None:
    _write(
        root / "Cargo.toml",
        '[workspace]\nresolver = "2"\nmembers = ["crates/*"]\nexclude = ["crates/vendored"]\n',
    )
    _write(
        root / "crates/core/Cargo.toml",
        '[package]\nname = "irori-core"\nversion = "0.1.0"\n',
    )
    _write(
        root / "crates/core/src/lib.rs",
        "//! Core domain types and path helpers.\n\n"
        "/// Collapse home prefix into tilde.\n"
        "pub fn shorten_home(path: &std::path::Path) -> String {\n"
        "    path.display().to_string()\n"
        "}\n\n"
        "#[cfg(test)]\n"
        "mod tests {\n"
        "    pub fn test_only_helper() {}\n"
        "}\n",
    )
    _write(
        root / "crates/ui-kit/Cargo.toml",
        '[package]\nname = "irori-ui-kit"\nversion = "0.1.0"\n',
    )
    _write(
        root / "crates/ui-kit/src/lib.rs",
        "//! Pure GPUI primitives.\n\n"
        "/// Small status indicator dot.\n"
        "pub fn status_dot(active: bool) -> &'static str {\n"
        '    if active { "on" } else { "off" }\n'
        "}\n",
    )
    _write(
        root / "crates/services/Cargo.toml",
        '[package]\nname = "irori-services"\nversion = "0.1.0"\n\n'
        "[dependencies]\nirori-core = { workspace = true }\n",
    )
    _write(
        root / "crates/services/src/lib.rs",
        "//! Backend facade.\n\npub fn refresh_library() {}\n",
    )
    _write(
        root / "crates/feature-game/Cargo.toml",
        '[package]\nname = "irori-game"\nversion = "0.1.0"\n\n'
        "[dependencies]\nirori-core = { workspace = true }\nirori-services = { workspace = true }\n",
    )
    _write(
        root / "crates/feature-game/src/lib.rs",
        "//! Game page feature — with em dash to test sanitization.\n\n"
        "pub fn open_game_page() {}\n",
    )
    _write(
        root / "crates/vendored/Cargo.toml",
        '[package]\nname = "vendored-lib"\nversion = "0.1.0"\ndescription = "Excluded upstream fork"\n',
    )
    _write(
        root / "crates/vendored/src/lib.rs",
        "//! Vendored crate.\n\npub fn vendored_secret_fn() {}\n",
    )


class CatalogTests(unittest.TestCase):
    def test_search_finds_primitives_and_ignores_tests_and_excluded(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _make_sample_repo(root)

            hits = catalog.search_symbols(root, "shorten_home", layer="core")
            self.assertEqual(len(hits), 1)
            self.assertEqual(hits[0].rel_file, "crates/core/src/lib.rs")
            self.assertIn("Collapse home prefix", hits[0].doc)

            ui_hits = catalog.search_symbols(root, "status_dot", layer="ui")
            self.assertEqual(len(ui_hits), 1)
            self.assertEqual(ui_hits[0].package, "irori-ui-kit")

            # Layer filter excludes non-matching layers.
            self.assertEqual(catalog.search_symbols(root, "shorten_home", layer="ui"), [])

            # Ignores #[cfg(test)] and [workspace].exclude crates.
            self.assertEqual(catalog.search_symbols(root, "test_only_helper"), [])
            self.assertEqual(catalog.search_symbols(root, "vendored_secret_fn"), [])

            # Empty search returns exit 0 cleanly via CLI.
            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                rc = catalog.main(["--root", str(root), "search", "nonexistent_xyz_symbol"])
            self.assertEqual(rc, 0)
            self.assertIn("No matches found", buf.getvalue())

    def test_crate_resolution_handles_dir_slug_and_cargo_package_name(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _make_sample_repo(root)
            records, _ = catalog.load_crate_records(root)

            for query in ("crates/feature-game", "feature-game", "irori-game"):
                with self.subTest(query=query):
                    rec = catalog.resolve_crate(records, query)
                    self.assertIsNotNone(rec)
                    assert rec is not None
                    self.assertEqual(rec.rel_dir, "crates/feature-game")
                    self.assertEqual(rec.package, "irori-game")
                    self.assertEqual(rec.fan_out, ("crates/core", "crates/services"))

            buf = io.StringIO()
            with contextlib.redirect_stderr(buf):
                rc = catalog.main(["--root", str(root), "crate", "does-not-exist"])
            self.assertEqual(rc, 1)

    def test_suggest_diff_flags_reuse_candidates_and_skips_tests(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _make_sample_repo(root)
            diff = (
                "+++ b/crates/feature-game/src/helpers.rs\n"
                "@@ -0,0 +1,12 @@\n"
                "+fn shorten_home(p: &Path) -> String {\n"
                "+    p.display().to_string()\n"
                "+}\n"
                "+fn custom_status_dot(flag: bool) -> String {\n"
                "+    String::new()\n"
                "+}\n"
                "+#[cfg(test)]\n"
                "+fn status_dot(flag: bool) {}\n"
            )
            suggestions = catalog.suggest_reuse_for_diff(root, diff_text=diff)
            joined = "\n".join(suggestions)
            self.assertIn("shorten_home", joined)
            self.assertIn("crates/core/src/lib.rs", joined)
            self.assertIn("custom_status_dot", joined)
            self.assertIn("crates/ui-kit/src/lib.rs", joined)
            self.assertEqual(len(suggestions), 2, suggestions)

    def test_write_check_index_and_dump_json(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _make_sample_repo(root)

            self.assertTrue(catalog.check_crate_index(root))

            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                rc = catalog.main(["--root", str(root), "--write-index"])
            self.assertEqual(rc, 0)

            index_text = (root / catalog.CRATE_INDEX_REL).read_text(encoding="utf-8")
            self.assertIn("`crates/feature-game` | `irori-game`", index_text)
            self.assertIn("`crates/vendored` | `vendored-lib`", index_text)
            self.assertNotIn("\u2014", index_text)
            self.assertNotIn("\u2013", index_text)
            self.assertEqual(catalog.check_crate_index(root), [])

            # Mutating the index causes --check-index to fail.
            _write(root / catalog.CRATE_INDEX_REL, index_text + "\nstale\n")
            with contextlib.redirect_stdout(io.StringIO()):
                rc_stale = catalog.main(["--root", str(root), "--check-index"])
            self.assertEqual(rc_stale, 1)

            json_out = root / "out" / "catalog.json"
            with contextlib.redirect_stdout(io.StringIO()):
                rc_json = catalog.main(["--root", str(root), "--dump-json", str(json_out)])
            self.assertEqual(rc_json, 0)
            data = json.loads(json_out.read_text(encoding="utf-8"))
            self.assertEqual(len(data["crates"]), 4)
            self.assertEqual(len(data["excluded"]), 1)
            self.assertTrue(any(p["name"] == "shorten_home" for p in data["primitives"]))

    def test_hubs_report_lists_hubs_with_matching_api_metrics(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _make_sample_repo(root)
            _write(
                root / "crates/core/src/lib.rs",
                "//! Core domain types.\n\n"
                "pub struct GameId(pub u64);\n"
                "pub enum StoreKind { Steam }\n"
                "pub fn shorten_home() {}\n",
            )
            _write(
                root / ".github/scripts/hub_api_baseline.json",
                json.dumps({"crates/core": 3}),
            )
            _write(
                root / ".github/scripts/services_api_baseline.json",
                json.dumps({"crates/services": 1}),
            )
            report = catalog.format_hubs_report(root)
            self.assertIn("crates/core", report)
            self.assertIn("3/3", report)
            self.assertIn("crates/services", report)
            self.assertIn("1/1", report)

    def test_live_repository_resolves_irori_game(self) -> None:
        records, _ = catalog.load_crate_records(REPO_ROOT)
        rec = catalog.resolve_crate(records, "irori-game")
        self.assertIsNotNone(rec)
        assert rec is not None
        self.assertEqual(rec.rel_dir, "crates/feature-game")


if __name__ == "__main__":
    unittest.main()
