"""Tests for check_unused_pub.py: python3 -m unittest discover -s .github/scripts -p "test_*.py"."""

from __future__ import annotations

import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import check_unused_pub as up  # noqa: E402

REPO_ROOT = SCRIPT_DIR.parents[1]


def _write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")


def _make_repo(root: Path, alpha_src: str, beta_src: str = "") -> None:
    _write(
        root / "Cargo.toml",
        '[workspace]\nresolver = "2"\nmembers = ["crates/*"]\nexclude = ["crates/vendored"]\n',
    )
    _write(root / "crates/alpha/Cargo.toml", '[package]\nname = "irori-alpha"\nversion = "0.1.0"\n')
    _write(root / "crates/alpha/src/lib.rs", alpha_src)
    _write(root / "crates/beta/Cargo.toml", '[package]\nname = "irori-beta"\nversion = "0.1.0"\n')
    _write(root / "crates/beta/src/lib.rs", beta_src)


class CheckUnusedPubTests(unittest.TestCase):
    def test_ignores_impl_methods_pub_use_macros_short_names_and_platform_cfg(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            alpha_src = """
pub use crate::inner::ReExportedThing;
pub fn tiny() {}
pub(crate) fn internal_helper_long() {}

pub struct UsedStruct;

impl UsedStruct {
    pub fn impl_method_not_checked(&self) {}
}

#[cfg(target_os = "linux")]
pub fn linux_only_helper() {}

#[cfg(unix)]
pub fn unix_only_helper() {}

#[cfg(windows)]
pub fn windows_only_helper() {}

#[cfg(feature = "extra")]
pub fn feature_gated_helper() {}

macro_rules! make_fn {
    () => {
        pub fn macro_generated_fn() {}
    };
}

some_macro! {
    pub fn inside_macro_call() {}
}

#[cfg(test)]
mod tests {
    pub fn test_only_pub_item() {}
}
"""
            beta_src = "use irori_alpha::UsedStruct;\n"
            _make_repo(root, alpha_src, beta_src)
            _write(
                root / "crates/alpha/src/platform_file.rs",
                "#![cfg(target_os = \"macos\")]\npub fn macos_file_fn() {}\n",
            )
            self.assertEqual(up.check_repo(root), [])

    def test_flags_unused_free_pub_items_and_passes_when_consumed(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            alpha_src = """
pub fn orphan_helper() {}
pub struct OrphanConfig;
pub enum OrphanKind { A }
pub trait OrphanTrait {}
pub type OrphanAlias = u32;
pub fn consumed_helper() {}
"""
            beta_src = "pub fn call() { irori_alpha::consumed_helper(); }\n"
            _make_repo(root, alpha_src, beta_src)

            problems = up.check_repo(root)
            joined = "\n".join(problems)
            self.assertEqual(len(problems), 5, problems)
            for name in ("orphan_helper", "OrphanConfig", "OrphanKind", "OrphanTrait", "OrphanAlias"):
                self.assertIn(name, joined)
            self.assertNotIn("consumed_helper", joined)

            # Consuming from integration test or fuzz target satisfies the check.
            _write(
                root / "crates/alpha/tests/integration.rs",
                "use irori_alpha::{orphan_helper, OrphanConfig, OrphanKind, OrphanTrait, OrphanAlias};\n",
            )
            self.assertEqual(up.check_repo(root), [])

    def test_baseline_ratchet_tightens_and_emits_pr_notice(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _make_repo(root, "pub fn orphan_helper() {}\n", "")
            up.write_initial_baseline(root)
            self.assertEqual(up.check_repo(root), [])

            _write(root / "crates/alpha/src/lib.rs", "pub(crate) fn orphan_helper() {}\n")
            notices: list[str] = []
            with mock.patch.dict(os.environ, {"GITHUB_EVENT_NAME": "pull_request"}):
                pr_problems = up.check_repo(root, notices=notices)
            self.assertEqual(pr_problems, [])
            self.assertEqual(len(notices), 1)

            changed = up.tighten_baseline(root)
            self.assertEqual(changed, 1)
            raw = json.loads((root / up.UNUSED_PUB_BASELINE_REL).read_text(encoding="utf-8"))
            self.assertEqual(raw, {})
            self.assertEqual(up.check_repo(root), [])

    def test_live_repository_passes(self) -> None:
        self.assertEqual(up.check_repo(REPO_ROOT), [])


if __name__ == "__main__":
    unittest.main()
