"""Tests for check_duplication.py: python3 -m unittest discover -s .github/scripts -p "test_*.py"."""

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

import check_duplication as dup  # noqa: E402

REPO_ROOT = SCRIPT_DIR.parents[1]


def _write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")


def _make_repo(root: Path, crates: dict[str, str]) -> None:
    _write(
        root / "Cargo.toml",
        '[workspace]\nresolver = "2"\nmembers = ["crates/*"]\nexclude = []\n',
    )
    for rel, body in crates.items():
        slug = rel.removeprefix("crates/")
        _write(
            root / rel / "Cargo.toml",
            f'[package]\nname = "irori-{slug}"\nversion = "0.1.0"\n',
        )
        _write(root / rel / "src/lib.rs", body)


LONG_NON_UI_BODY_A = """
pub fn shorten_home_path(input: &std::path::Path, prefix: &str) -> String {
    let mut parts = Vec::new();
    let display = input.display().to_string();
    if display.starts_with(prefix) {
        let rest = display.trim_start_matches(prefix);
        parts.push(String::from("~"));
        for seg in rest.split('/') {
            if !seg.is_empty() && seg != "." {
                let cleaned = seg.trim().to_lowercase();
                if cleaned.len() > 2 {
                    parts.push(cleaned);
                } else {
                    parts.push(String::from("_"));
                }
            }
        }
    } else {
        for seg in display.split('/') {
            if !seg.is_empty() {
                parts.push(seg.to_string());
            }
        }
    }
    if parts.is_empty() {
        return String::from("/");
    }
    parts.join("/")
}
"""

LONG_NON_UI_BODY_B_RENAMED = """
pub fn compact_user_dir(path_val: &std::path::Path, home_str: &str) -> String {
    let mut chunks = Vec::new();
    let rendered = path_val.display().to_string();
    if rendered.starts_with(home_str) {
        let tail = rendered.trim_start_matches(home_str);
        chunks.push(String::from("~"));
        for piece in tail.split('/') {
            if !piece.is_empty() && piece != "." {
                let norm = piece.trim().to_lowercase();
                if norm.len() > 2 {
                    chunks.push(norm);
                } else {
                    chunks.push(String::from("_"));
                }
            }
        }
    } else {
        for piece in rendered.split('/') {
            if !piece.is_empty() {
                chunks.push(piece.to_string());
            }
        }
    }
    if chunks.is_empty() {
        return String::from("/");
    }
    chunks.join("/")
}
"""


class CheckDuplicationTests(unittest.TestCase):
    def test_ignores_trait_methods_gpui_render_and_tests(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            shared_ui_and_traits = """
pub fn new() -> u32 { 1 }
pub fn default() -> u32 { 0 }
pub fn fmt(&self) {}
pub fn from(x: u32) -> u32 { x }
pub fn clone(&self) -> u32 { 0 }
pub fn register() {}

pub fn render_header(x: u32) -> String {
    let a = x + 1;
    let b = a + 2;
    let c = b + 3;
    let d = c + 4;
    let e = d + 5;
    let f = e + 6;
    let g = f + 7;
    let h = g + 8;
    let i = h + 9;
    let j = i + 10;
    let k = j + 11;
    let l = k + 12;
    let m = l + 13;
    let n = m + 14;
    let o = n + 15;
    let p = o + 16;
    let q = p + 17;
    let r = q + 18;
    let s = r + 19;
    format!("{s}")
}

pub fn card_row(x: u32) -> impl IntoElement {
    let a = x + 1;
    let b = a + 2;
    let c = b + 3;
    let d = c + 4;
    let e = d + 5;
    let f = e + 6;
    let g = f + 7;
    let h = g + 8;
    let i = h + 9;
    let j = i + 10;
    let k = j + 11;
    let l = k + 12;
    let m = l + 13;
    let n = m + 14;
    let o = n + 15;
    let p = o + 16;
    let q = p + 17;
    let r = q + 18;
    let s = r + 19;
    s
}

pub fn badge_box() -> Stateful<Div> {
    todo_box()
}

pub fn any_tile() -> AnyElement {
    todo_tile()
}

impl Render for Panel {
    fn custom_layout(&self) -> u32 { 42 }
}

#[cfg(test)]
mod tests {
    fn repeated_test_helper(a: u32) -> u32 { a }
}
"""
            _make_repo(
                root,
                {
                    "crates/feature-a": shared_ui_and_traits,
                    "crates/feature-b": shared_ui_and_traits,
                    "crates/feature-c": shared_ui_and_traits,
                },
            )
            _write(root / "crates/feature-a/src/foo_tests.rs", "fn only_in_tests(a: u32) -> u32 { a }\n")
            _write(root / "crates/feature-b/src/foo_tests.rs", "fn only_in_tests(a: u32) -> u32 { a }\n")
            _write(root / "crates/feature-c/src/foo_tests.rs", "fn only_in_tests(a: u32) -> u32 { a }\n")

            self.assertEqual(dup.check_repo(root), [])

    def test_flags_new_homonymous_helper_across_three_crates(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            code = "pub fn sanitize_slug(input: &str) -> String { input.to_lowercase() }\n"
            _make_repo(
                root,
                {
                    "crates/feature-a": code,
                    "crates/feature-b": code,
                    "crates/feature-c": code,
                },
            )
            problems = dup.check_repo(root)
            self.assertEqual(len(problems), 1, problems)
            self.assertIn("feature:sanitize_slug/1", problems[0])

    def test_flags_renamed_structural_clone_between_two_crates(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _make_repo(
                root,
                {
                    "crates/feature-a": LONG_NON_UI_BODY_A,
                    "crates/feature-b": LONG_NON_UI_BODY_B_RENAMED,
                },
            )
            problems = dup.check_repo(root)
            self.assertEqual(len(problems), 1, problems)
            self.assertIn("structural clone", problems[0])
            self.assertIn("shorten_home_path", problems[0])
            self.assertIn("compact_user_dir", problems[0])

    def test_tighten_baseline_and_pr_notice_on_improvement(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            code = "pub fn sanitize_slug(input: &str) -> String { input.to_lowercase() }\n"
            _make_repo(
                root,
                {
                    "crates/feature-a": code,
                    "crates/feature-b": code,
                    "crates/feature-c": code,
                },
            )
            dup.write_initial_baseline(root)
            self.assertEqual(dup.check_repo(root), [])

            # Remove duplication in one crate (now 2 crates < 3 -> eliminated).
            _write(root / "crates/feature-c/src/lib.rs", "// cleaned\n")
            notices: list[str] = []
            with mock.patch.dict(os.environ, {"GITHUB_EVENT_NAME": "pull_request"}):
                pr_problems = dup.check_repo(root, notices=notices)
            self.assertEqual(pr_problems, [])
            self.assertEqual(len(notices), 1)

            # Non-PR run requires tightening; --update-baselines removes it cleanly.
            with mock.patch.dict(os.environ, {"GITHUB_EVENT_NAME": "push"}):
                push_problems = dup.check_repo(root)
            self.assertEqual(len(push_problems), 1)

            changed = dup.tighten_baseline(root)
            self.assertEqual(changed, 1)
            raw = json.loads((root / dup.DUPLICATION_BASELINE_REL).read_text(encoding="utf-8"))
            self.assertEqual(raw["homonyms"], {})
            self.assertEqual(dup.check_repo(root), [])

    def test_live_repository_passes(self) -> None:
        self.assertEqual(dup.check_repo(REPO_ROOT), [])


if __name__ == "__main__":
    unittest.main()
