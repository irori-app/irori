"""Tests for ci_affected.py: python3 -m unittest discover -s .github/scripts"""

from __future__ import annotations

import contextlib
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from ci_affected import (  # noqa: E402
    compute_cargo_scope,
    has_library_targets,
    load_workspace_graph,
    local_changed_paths,
    main,
    transitive_reverse_deps,
)

REPO_ROOT = SCRIPT_DIR.parents[1]


def _write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")


def _make_sample_workspace(root: Path) -> None:
    _write(
        root / "Cargo.toml",
        '\n'.join([
            '[workspace]',
            'members = ["crates/*"]',
            'exclude = ["crates/vendored"]',
        ]) + '\n',
    )
    _write(
        root / "crates/core/Cargo.toml",
        '[package]\nname = "irori-core"\nversion = "0.1.0"\n',
    )
    _write(
        root / "crates/store-zoom/Cargo.toml",
        '[package]\nname = "irori-zoom"\nversion = "0.1.0"\n\n[dependencies]\nirori-core = { workspace = true }\n',
    )
    _write(
        root / "crates/store-epic/Cargo.toml",
        '[package]\nname = "irori-epic"\nversion = "0.1.0"\n\n[dependencies]\nirori-core = { workspace = true }\n',
    )
    _write(
        root / "crates/app/Cargo.toml",
        '[package]\nname = "irori"\nversion = "0.1.0"\n\n[dependencies]\nirori-zoom = { workspace = true }\nirori-epic = { workspace = true }\n',
    )
    _write(
        root / "crates/vendored/Cargo.toml",
        '[package]\nname = "gpui-pre-windows"\nversion = "0.3.9"\n',
    )


class CiAffectedTests(unittest.TestCase):
    def test_leaf_crate_scopes_to_self_and_reverse_dependents(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _make_sample_workspace(root)

            scope, affected = compute_cargo_scope(
                root,
                ["crates/store-zoom/src/lib.rs", "docs/ARCHITECTURE.md"],
                event="pull_request",
            )
            self.assertEqual(affected, ["irori", "irori-zoom"])
            self.assertEqual(scope, "-p irori -p irori-zoom")

    def test_root_crate_expands_to_full_workspace(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _make_sample_workspace(root)

            scope, affected = compute_cargo_scope(
                root,
                ["crates/core/src/lib.rs"],
                event="pull_request",
            )
            self.assertEqual(scope, "--workspace")
            self.assertEqual(affected, ["irori", "irori-core", "irori-epic", "irori-zoom"])

    def test_global_vendored_or_non_pr_falls_back_to_workspace(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _make_sample_workspace(root)

            for paths, event in [
                (["Cargo.toml"], "pull_request"),
                (["Cargo.lock"], "pull_request"),
                ([".gitattributes"], "pull_request"),
                (["crates/vendored/src/window.rs"], "pull_request"),
                (["assets/themes/night.json"], "pull_request"),
                ([".github/workflows/ci.yml"], "pull_request"),
                (["crates/store-zoom/src/lib.rs"], "push"),
                ([], "pull_request"),
            ]:
                with self.subTest(paths=paths, event=event):
                    scope, _ = compute_cargo_scope(root, paths, event=event)
                    self.assertEqual(scope, "--workspace")

    def test_target_gated_and_dev_dependencies_are_included(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _make_sample_workspace(root)
            _write(
                root / "crates/helper/Cargo.toml",
                '[package]\nname = "irori-helper"\nversion = "0.1.0"\n',
            )
            _write(
                root / "crates/app/Cargo.toml",
                '[package]\nname = "irori"\nversion = "0.1.0"\n\n'
                '[target.\'cfg(windows)\'.dependencies]\nirori-helper = { workspace = true }\n',
            )
            _, rdeps = load_workspace_graph(root)
            self.assertEqual(
                transitive_reverse_deps(["irori-helper"], rdeps),
                ["irori", "irori-helper"],
            )

    def test_live_repository_leaf_crate_scoping(self) -> None:
        scope, affected = compute_cargo_scope(
            REPO_ROOT,
            ["crates/store-zoom/src/lib.rs"],
            event="pull_request",
        )
        self.assertIn("irori-zoom", affected)
        self.assertIn("irori", affected)
        self.assertNotIn("irori-library", affected)
        self.assertNotIn("irori-settings", affected)
        self.assertTrue(scope.startswith("-p "))
        self.assertTrue(has_library_targets(REPO_ROOT, affected))

    def test_native_host_change_also_checks_the_editor_and_scene_contract(self) -> None:
        for crate in ("feature-library", "feature-game", "feature-bp-overlay",
                      "feature-bigpicture", "settings-registry", "ui-bigpicture",
                      "irori", "ui"):
            with self.subTest(crate=crate):
                scope, affected = compute_cargo_scope(
                    REPO_ROOT, [f"crates/{crate}/src/lib.rs"], event="pull_request"
                )
                for package in ("irori-extensions-ui", "irori-packs", "irori-ui-widgets"):
                    self.assertIn(package, affected)
                    self.assertIn(f" -p {package} ", f" {scope} ")
        _, store = compute_cargo_scope(REPO_ROOT, ["crates/store-zoom/src/lib.rs"])
        self.assertNotIn("irori-extensions-ui", store)

    def test_rail_edits_schedule_the_native_effect_tests(self) -> None:
        # A green editor projection alone cannot prove the host consumes gap.
        for path, host in (
            ("irori/src/shell/render.rs", "irori"),
            ("settings-registry/src/layout/tabs.rs", "irori"),
            ("feature-bp-overlay/src/quick_access/view.rs", "irori-bigpicture"),
            ("ui-bigpicture/src/look/scenes.rs", "irori-bigpicture"),
        ):
            with self.subTest(path=path):
                _, packages = compute_cargo_scope(
                    REPO_ROOT, [f"crates/{path}"], event="pull_request"
                )
                self.assertTrue(
                    {host, "irori-packs", "irori-extensions-ui", "irori-studio", "irori-ui-widgets"}
                    <= set(packages)
                )

    def test_live_repository_binary_only_crate_has_no_lib_targets(self) -> None:
        scope, affected = compute_cargo_scope(
            REPO_ROOT,
            ["crates/irori/src/shell.rs"],
            event="pull_request",
        )
        self.assertFalse(has_library_targets(REPO_ROOT, ["irori"]))
        # The shell itself is binary-only, but a shell edit also exercises
        # navigation in the shared Studio matrix and the offline contracts.
        self.assertEqual(
            affected,
            ["irori", "irori-extensions-ui", "irori-packs", "irori-studio", "irori-ui-widgets"],
        )
        self.assertEqual(
            scope,
            "-p irori -p irori-extensions-ui -p irori-packs -p irori-studio -p irori-ui-widgets",
        )
        self.assertTrue(has_library_targets(REPO_ROOT, affected))

    def test_live_repository_core_change_includes_ext_host_runtime_helper(self) -> None:
        scope, affected = compute_cargo_scope(
            REPO_ROOT,
            ["crates/core/src/lib.rs"],
            event="pull_request",
        )
        self.assertIn("irori-extensions", affected)
        self.assertIn("irori-store-extension", affected)
        self.assertIn("irori-ext-host", affected)
        self.assertIn(" -p irori-ext-host ", f" {scope} ")

    def test_runtime_helper_added_for_extension_crates_only(self) -> None:
        for path in [
            "crates/extensions/src/lib.rs",
            "crates/store-extension/src/lib.rs",
        ]:
            with self.subTest(path=path):
                scope, affected = compute_cargo_scope(
                    REPO_ROOT,
                    [path],
                    event="pull_request",
                )
                self.assertIn("irori-ext-host", affected)
                self.assertIn(" -p irori-ext-host ", f" {scope} ")

        _, zoom_affected = compute_cargo_scope(
            REPO_ROOT,
            ["crates/store-zoom/src/lib.rs"],
            event="pull_request",
        )
        self.assertNotIn("irori-ext-host", zoom_affected)

    def test_ext_host_change_includes_extension_supervisors(self) -> None:
        scope, affected = compute_cargo_scope(
            REPO_ROOT,
            ["crates/ext-host/src/main.rs"],
            event="pull_request",
        )
        self.assertIn("irori-ext-host", affected)
        self.assertIn("irori-extensions", affected)
        self.assertIn("irori-store-extension", affected)
        self.assertNotEqual(scope, "--workspace")

    def test_cross_crate_locales_and_assets_include_build_consumers(self) -> None:
        _, loc_affected = compute_cargo_scope(
            REPO_ROOT,
            ["crates/feature-library/locales/en.json"],
            event="pull_request",
        )
        self.assertIn("irori-library", loc_affected)
        self.assertIn("irori-ui", loc_affected)

        _, bp_intro_affected = compute_cargo_scope(
            REPO_ROOT,
            ["crates/feature-bigpicture/assets/intro-logs.png"],
            event="pull_request",
        )
        self.assertIn("irori-bigpicture", bp_intro_affected)
        self.assertIn("irori-ui-bigpicture", bp_intro_affected)

        _, layers_affected = compute_cargo_scope(
            REPO_ROOT,
            ["crates/feature-wine/src/wine/layers.svg"],
            event="pull_request",
        )
        self.assertIn("irori-wine", layers_affected)
        self.assertIn("irori-ui", layers_affected)

    def test_known_external_assets_and_release_workflow_scope_precisely(self) -> None:
        rel_scope, rel_affected = compute_cargo_scope(
            REPO_ROOT,
            [".github/workflows/release.yml"],
            event="pull_request",
        )
        self.assertIn("irori-app-update", rel_affected)
        self.assertIn("irori", rel_affected)
        self.assertNotIn("irori-zoom", rel_affected)
        self.assertNotEqual(rel_scope, "--workspace")

        eng_scope, eng_affected = compute_cargo_scope(
            REPO_ROOT,
            ["assets/engines/systems.json"],
            event="pull_request",
        )
        self.assertIn("irori-engines", eng_affected)
        self.assertNotIn("irori-epic-api", eng_affected)
        self.assertNotEqual(eng_scope, "--workspace")

        svg_scope, svg_affected = compute_cargo_scope(
            REPO_ROOT,
            ["assets/brand/stores/scummvm.svg"],
            event="pull_request",
        )
        self.assertIn("irori-ui", svg_affected)
        self.assertNotIn("irori-core", svg_affected)
        self.assertNotEqual(svg_scope, "--workspace")

        # Vendored GPUI font assets must still fall back to --workspace.
        lilex_scope, _ = compute_cargo_scope(
            REPO_ROOT,
            ["assets/fonts/lilex/Lilex-Regular.ttf"],
            event="pull_request",
        )
        self.assertEqual(lilex_scope, "--workspace")

    def test_local_cli_computes_scope_from_git_changes_and_untracked(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _make_sample_workspace(root)
            _write(root / "crates/store-zoom/src/lib.rs", "pub fn a() {}\n")
            env = {
                **subprocess.os.environ,
                "GIT_AUTHOR_NAME": "Test",
                "GIT_AUTHOR_EMAIL": "test@example.com",
                "GIT_COMMITTER_NAME": "Test",
                "GIT_COMMITTER_EMAIL": "test@example.com",
            }
            def git(*args: str) -> str:
                return subprocess.run(
                    ["git", *args], cwd=root, env=env, check=True, capture_output=True, text=True
                ).stdout.strip()

            git("init", "-b", "main")
            git("add", ".")
            git("commit", "-m", "init")

            # Add an untracked Rust file in store-zoom.
            _write(root / "crates/store-zoom/src/new_mod.rs", "pub fn b() {}\n")
            changed = local_changed_paths(root, base="main")
            self.assertIn("crates/store-zoom/src/new_mod.rs", changed)

            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                rc = main(["--local", "--base", "main", "--root", str(root)])
            self.assertEqual(rc, 0)
            self.assertEqual(out.getvalue().strip(), "-p irori -p irori-zoom")

            json_out = io.StringIO()
            with contextlib.redirect_stdout(json_out):
                rc2 = main(["--local", "--base", "main", "--root", str(root), "--json"])
            self.assertEqual(rc2, 0)
            payload = json.loads(json_out.getvalue())
            self.assertEqual(payload["affected_packages"], ["irori", "irori-zoom"])


if __name__ == "__main__":
    unittest.main()
