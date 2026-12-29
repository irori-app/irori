"""Tests for ci_affected.py: python3 -m unittest discover -s .github/scripts"""

from __future__ import annotations

from pathlib import Path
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
                for package in ("irori-extensions-ui", "irori-packs", "irori-ui-studio"):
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
                self.assertTrue({host, "irori-packs", "irori-extensions-ui", "irori-ui-studio"} <= set(packages))

    def test_live_repository_binary_only_crate_has_no_lib_targets(self) -> None:
        scope, affected = compute_cargo_scope(
            REPO_ROOT,
            ["crates/irori/src/shell.rs"],
            event="pull_request",
        )
        self.assertFalse(has_library_targets(REPO_ROOT, ["irori"]))
        # The shell itself is binary-only, but a shell edit also exercises
        # navigation in the shared Studio matrix and the offline contracts.
        self.assertEqual(affected, ["irori", "irori-extensions-ui", "irori-packs", "irori-ui-studio"])
        self.assertEqual(scope, "-p irori -p irori-extensions-ui -p irori-packs -p irori-ui-studio")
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


if __name__ == "__main__":
    unittest.main()
