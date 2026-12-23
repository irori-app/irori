"""Tests for check_feature_matrix.py: python3 -m unittest discover -s .github/scripts"""

from pathlib import Path
import sys
import tempfile
import unittest

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parents[1]
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from check_feature_matrix import (  # noqa: E402
    PR_FEATURE_GROUPS,
    build_check_commands,
    load_optional_features,
    main,
    needs_feature_matrix_check,
)


def _write(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


class CheckFeatureMatrixTests(unittest.TestCase):
    def test_live_repository_loads_optional_features_and_pr_commands(self) -> None:
        features = load_optional_features(REPO_ROOT)
        self.assertGreaterEqual(len(features), 27)
        self.assertNotIn("default", features)

        pr_cmds = build_check_commands(REPO_ROOT, mode="pr")
        self.assertEqual(len(pr_cmds), 1 + len(PR_FEATURE_GROUPS))
        self.assertEqual(
            pr_cmds[0],
            ["cargo", "check", "--locked", "-p", "irori", "--no-default-features", "--profile", "ci"],
        )

        full_cmds = build_check_commands(REPO_ROOT, mode="full")
        self.assertEqual(len(full_cmds), 1 + len(features))
        for feat, cmd in zip(features, full_cmds[1:], strict=True):
            self.assertEqual(
                cmd,
                [
                    "cargo",
                    "check",
                    "--locked",
                    "-p",
                    "irori",
                    "--no-default-features",
                    "--features",
                    feat,
                    "--profile",
                    "ci",
                ],
            )

    def test_trigger_path_classification(self) -> None:
        self.assertTrue(needs_feature_matrix_check([]))
        for path in (
            "crates/irori/Cargo.toml",
            "crates/irori/src/stores.rs",
            "crates/irori/src/pages.rs",
            "crates/services-mods/Cargo.toml",
            "crates/services-backups/Cargo.toml",
            ".github/scripts/check_feature_matrix.py",
        ):
            with self.subTest(path=path):
                self.assertTrue(needs_feature_matrix_check(["README.md", path]))

        self.assertFalse(
            needs_feature_matrix_check([
                "README.md",
                "crates/services/Cargo.toml",
                "crates/feature-library/src/view.rs",
                "crates/services-mods/src/lib.rs",
            ])
        )

    def test_fails_when_pr_feature_group_missing(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write(
                root / "crates/irori/Cargo.toml",
                '[package]\nname = "irori"\nversion = "0.1.0"\n\n'
                '[features]\ndefault = ["store-gog"]\nstore-gog = []\n',
            )
            with self.assertRaises(ValueError) as ctx:
                build_check_commands(root, mode="pr")
            self.assertIn("feature-mods", str(ctx.exception))

            full_cmds = build_check_commands(root, mode="full", profile="dev")
            self.assertEqual(len(full_cmds), 2)
            self.assertIn("--features", full_cmds[1])
            self.assertIn("store-gog", full_cmds[1])

    def test_dry_run_exits_zero(self) -> None:
        code = main(["--root", str(REPO_ROOT), "--mode", "pr", "--dry-run"])
        self.assertEqual(code, 0)


if __name__ == "__main__":
    unittest.main()
