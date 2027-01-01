"""Tests for ci_changes.py: python3 -m unittest discover -s .github/scripts"""

import io
import json
import os
import re
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

import ci_changes
from ci_changes import (
    ZERO_SHA,
    is_docs_only_path,
    is_nix_lint_path,
    is_nix_macos_path,
    is_nix_path,
    is_packaging_path,
    needs_code_ci,
    needs_nix_ci,
    needs_nix_lint,
    needs_nix_macos_ci,
    needs_packaging_ci,
)


class CiChangesTests(unittest.TestCase):
    def test_docs_skills_templates_and_pr_scripts_skip_rust_ci(self):
        self.assertFalse(
            needs_code_ci([
                "AGENTS.md",
                "README.md",
                "CONTRIBUTING.md",
                "docs/ARCHITECTURE.md",
                "docs/FEATURE_MAP.md",
                ".agents/skills/irori-gpui-ui/SKILL.md",
                ".github/copilot-instructions.md",
                ".github/PULL_REQUEST_TEMPLATE.md",
                "fuzz/README.md",
                "tests/postman/README.md",
                ".github/ISSUE_TEMPLATE/bug_report.yml",
                ".github/scripts/pr_rules.py",
                ".github/workflows/pr-rules.yml",
                ".github/workflows/pr-large-label.yml",
                ".github/workflows/website.yml",
                ".github/workflows/check-aria2-release.yml",
                ".github/workflows/deals-feed.yml",
                ".github/workflows/discord-i18n.yml",
                ".github/workflows/engine-catalog.yml",
                ".github/workflows/publish.yml",
                "scripts/build_deals_feed.py",
                "scripts/test_build_deals_feed.py",
                "scripts/build_engine_catalog.py",
                "scripts/test_build_engine_catalog.py",
                "scripts/prepare_release.py",
                "scripts/test_prepare_release.py",
                "scripts/prune_target.py",
                "scripts/test_prune_target.py",
                "website/src/data/site.ts",
            ])
        )

    def test_code_manifests_packaging_and_workflows_require_rust_ci(self):
        code_paths = [
            "crates/core/src/lib.rs",
            "crates/feature-library/locales/en.json",
            "Cargo.toml",
            "Cargo.lock",
            "deny.toml",
            "clippy.toml",
            ".config/nextest.toml",
            "rust-toolchain.toml",
            "packaging/package.py",
            "assets/engines/systems.json",
            ".github/workflows/ci.yml",
            ".github/workflows/release.yml",
            ".github/actions/windows-arm64-tools/action.yml",
            "tests/postman/simulations/runtime-releases.sim.yaml",
            "fuzz/fuzz_targets/pe_parse.rs",
        ]
        for path in code_paths:
            with self.subTest(path=path):
                self.assertTrue(needs_code_ci(["AGENTS.md", path]))

    def test_packaging_detection(self):
        self.assertFalse(
            needs_packaging_ci([
                "crates/feature-library/src/view.rs",
                "crates/services/src/lib.rs",
                "AGENTS.md",
            ])
        )
        for path in [
            "packaging/package.py",
            "packaging/install-linux.sh",
            ".github/workflows/ci.yml",
            ".github/actions/windows-arm64-tools/action.yml",
            "crates/irori/Cargo.toml",
            "crates/sign-in/Cargo.toml",
            "scripts/build_aria2c.py",
        ]:
            with self.subTest(path=path):
                self.assertTrue(is_packaging_path(path))
                self.assertTrue(needs_packaging_ci(["crates/core/src/lib.rs", path]))

    def test_nix_only_changes_skip_rust_ci_but_run_nix_ci(self):
        nix_only = [
            "flake.nix",
            "flake.lock",
            "nix/irori-unwrapped.nix",
            "nix/irori.nix",
            ".github/workflows/update-flake-lock.yml",
        ]
        self.assertFalse(needs_code_ci(nix_only + ["README.md"]))
        self.assertTrue(needs_nix_ci(nix_only))
        for path in nix_only:
            with self.subTest(path=path):
                self.assertTrue(is_nix_path(path))
                self.assertTrue(needs_code_ci([path, "crates/core/src/lib.rs"]))

    def test_nix_detection_covers_flake_inputs(self):
        for path in [
            ".cargo/config.toml",
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            "crates/irori/Cargo.toml",
            "crates/store-zoom/Cargo.toml",
            "packaging/app.irori.Irori.desktop",
            "packaging/app.irori.Irori.svg",
            "packaging/app.irori.Irori-symbolic.svg",
            "packaging/linux/app.irori.Irori.metainfo.xml",
        ]:
            with self.subTest(path=path):
                self.assertTrue(is_nix_path(path))
                self.assertFalse(is_nix_lint_path(path))
                self.assertTrue(needs_code_ci([path]))
        self.assertFalse(
            needs_nix_ci([
                "crates/core/src/lib.rs",
                ".config/nextest.toml",
                ".github/workflows/deals-feed.yml",
                ".github/workflows/release.yml",
                "scripts/build_deals_feed.py",
                "packaging/package.py",
                "packaging/irori.icns",
                "README.md",
                "nixos.md",
            ])
        )

    def test_nix_macos_detection_covers_flake_and_macos_packaging(self):
        for path in [
            "flake.nix",
            "flake.lock",
            "nix/irori-unwrapped.nix",
            "packaging/irori.icns",
            "packaging/macos_plist.py",
        ]:
            with self.subTest(path=path):
                self.assertTrue(is_nix_macos_path(path))
                self.assertTrue(needs_nix_macos_ci([path]))
        self.assertFalse(
            needs_nix_macos_ci([
                "Cargo.toml",
                "Cargo.lock",
                "rust-toolchain.toml",
                "packaging/app.irori.Irori.desktop",
                "packaging/package.py",
                "crates/core/src/lib.rs",
            ])
        )
        self.assertTrue(needs_nix_macos_ci([]))
        self.assertTrue(is_nix_macos_path("../outside"))

    def test_nix_lint_runs_only_for_nix_files_and_lock(self):
        for path in [
            "flake.nix",
            "flake.lock",
            "nix/irori.nix",
            "nix/irori-unwrapped.nix",
        ]:
            with self.subTest(path=path):
                self.assertTrue(is_nix_lint_path(path))
                self.assertTrue(needs_nix_lint([path]))
        self.assertFalse(
            needs_nix_lint([
                "Cargo.toml",
                "Cargo.lock",
                "rust-toolchain.toml",
                ".github/workflows/update-flake-lock.yml",
                "packaging/app.irori.Irori.desktop",
            ])
        )

    def test_empty_or_traversal_paths_fail_safe_to_code_ci(self):
        self.assertTrue(needs_code_ci([]))
        self.assertTrue(needs_packaging_ci([]))
        self.assertTrue(needs_nix_ci([]))
        self.assertTrue(needs_nix_lint([]))
        self.assertTrue(is_nix_path("../outside"))
        self.assertTrue(is_nix_lint_path("../outside"))
        self.assertFalse(is_docs_only_path("docs/../crates/core/src/lib.rs"))
        self.assertFalse(is_docs_only_path("/etc/passwd"))
        self.assertTrue(is_packaging_path("../outside"))

    def test_push_event_skips_rust_ci_on_docs_only_commits(self):
        with tempfile.TemporaryDirectory() as tmp:
            out_file = Path(tmp) / "github_output"
            with (
                mock.patch.dict(os.environ, {"GITHUB_OUTPUT": str(out_file)}),
                mock.patch.object(
                    ci_changes,
                    "git_changed_paths",
                    return_value=["README.md", "website/src/data/site.ts"],
                ) as mocked,
                redirect_stdout(io.StringIO()),
            ):
                rc = ci_changes.main(
                    ["--event", "push", "--base-sha", "aaa", "--head-sha", "bbb"]
                )
            self.assertEqual(rc, 0)
            mocked.assert_called_once_with("aaa", "bbb", event="push")
            self.assertEqual(
                out_file.read_text(encoding="utf-8").splitlines(),
                [
                    "code_changed=false",
                    "packaging_changed=false",
                    "cargo_scope_args=--workspace",
                    "has_lib_targets=true",
                    "nix_changed=false",
                    "nix_macos_changed=false",
                    "nix_lint_changed=false",
                    "feature_matrix_changed=false",
                    "version_bump_only=false",
                ],
            )

    def test_push_event_zero_sha_fails_safe(self):
        with tempfile.TemporaryDirectory() as tmp:
            out_file = Path(tmp) / "github_output"
            with (
                mock.patch.dict(os.environ, {"GITHUB_OUTPUT": str(out_file)}),
                redirect_stdout(io.StringIO()),
            ):
                rc = ci_changes.main(
                    ["--event", "push", "--base-sha", ZERO_SHA, "--head-sha", "bbb"]
                )
            self.assertEqual(rc, 0)
            self.assertEqual(
                out_file.read_text(encoding="utf-8").splitlines(),
                [
                    "code_changed=true",
                    "packaging_changed=true",
                    "cargo_scope_args=--workspace",
                    "has_lib_targets=true",
                    "nix_changed=true",
                    "nix_macos_changed=true",
                    "nix_lint_changed=true",
                    "feature_matrix_changed=true",
                    "version_bump_only=false",
                ],
            )

    def test_pr_event_emits_scoped_cargo_package_args(self):
        with tempfile.TemporaryDirectory() as tmp:
            out_file = Path(tmp) / "github_output"
            with (
                mock.patch.dict(os.environ, {"GITHUB_OUTPUT": str(out_file)}),
                mock.patch.object(
                    ci_changes,
                    "git_changed_paths",
                    return_value=["crates/store-zoom/src/lib.rs"],
                ),
                redirect_stdout(io.StringIO()),
            ):
                rc = ci_changes.main(
                    ["--event", "pull_request", "--base-sha", "aaa", "--head-sha", "bbb"]
                )
            self.assertEqual(rc, 0)
            lines = out_file.read_text(encoding="utf-8").splitlines()
            self.assertEqual(lines[0], "code_changed=true")
            self.assertEqual(lines[1], "packaging_changed=false")
            self.assertTrue(lines[2].startswith("cargo_scope_args=-p "), lines)
            self.assertIn("-p irori-zoom", lines[2])
            self.assertIn("-p irori", lines[2])
            self.assertEqual(lines[3], "has_lib_targets=true")
            self.assertEqual(lines[4], "nix_changed=false")
            self.assertEqual(lines[5], "nix_macos_changed=false")
            self.assertEqual(lines[6], "nix_lint_changed=false")
            self.assertEqual(lines[7], "feature_matrix_changed=false")
            self.assertEqual(lines[8], "version_bump_only=false")

    def test_pr_event_binary_only_crate_marks_no_lib_targets(self):
        with tempfile.TemporaryDirectory() as tmp:
            out_file = Path(tmp) / "github_output"
            with (
                mock.patch.dict(os.environ, {"GITHUB_OUTPUT": str(out_file)}),
                mock.patch.object(
                    ci_changes,
                    "git_changed_paths",
                    return_value=["crates/session/src/main.rs"],
                ),
                redirect_stdout(io.StringIO()),
            ):
                rc = ci_changes.main(
                    ["--event", "pull_request", "--base-sha", "aaa", "--head-sha", "bbb"]
                )
            self.assertEqual(rc, 0)
            self.assertEqual(
                out_file.read_text(encoding="utf-8").splitlines(),
                [
                    "code_changed=true",
                    "packaging_changed=false",
                    "cargo_scope_args=-p irori-session",
                    "has_lib_targets=false",
                    "nix_changed=false",
                    "nix_macos_changed=false",
                    "nix_lint_changed=false",
                    "feature_matrix_changed=false",
                    "version_bump_only=false",
                ],
            )

    def test_version_bump_only_pr_detection_and_rejection(self):
        valid_cargo_toml = "\n".join([
            "@@ -10,4 +10,4 @@",
            " [workspace.package]",
            '-version = "1.7.1"',
            '+version = "1.7.2"',
            ' edition = "2024"',
        ])
        base_lock = "\n".join([
            'version = 4',
            '',
            '[[package]]',
            'name = "irori-core"',
            'version = "1.7.1"',
            'dependencies = ["serde"]',
            '',
            '[[package]]',
            'name = "serde"',
            'version = "1.0.200"',
            'source = "registry+https://github.com/rust-lang/crates.io-index"',
            'checksum = "aaa"',
        ])
        head_lock = base_lock.replace('version = "1.7.1"', 'version = "1.7.2"')
        valid_pkgbuild = "\n".join([
            "@@ -3,4 +3,4 @@",
            " pkgbase=irori",
            "-pkgver=1.7.1",
            "+pkgver=1.7.2",
            " pkgrel=1",
        ])
        valid_spec = "\n".join([
            "@@ -18,4 +18,4 @@",
            " Name:           irori",
            "-Version:        1.7.1",
            "+Version:        1.7.2",
            " Release:        1%{?dist}",
            "@@ -152,3 +152,6 @@",
            " %changelog",
            "+* Wed Dec 30 2026 Irori developers <https://github.com/irori-app/irori> - 1.7.2-1",
            "+- Release 1.7.2: routine update",
            "+",
            " * Tue Dec 29 2026 Irori developers <https://github.com/irori-app/irori> - 1.7.1-1",
        ])
        release_files = [
            "Cargo.toml",
            "Cargo.lock",
            "packaging/linux/app.irori.Irori.metainfo.xml",
            "packaging/cachyos/PKGBUILD",
            "packaging/nobara-fedora/irori.spec",
            "packaging/DISTRIBUTION_CHECKLIST.md",
        ]
        diff_map = {
            "Cargo.toml": valid_cargo_toml,
            "packaging/cachyos/PKGBUILD": valid_pkgbuild,
            "packaging/nobara-fedora/irori.spec": valid_spec,
        }
        for event in ("pull_request", "push"):
            with self.subTest(event=event), tempfile.TemporaryDirectory() as tmp:
                out_file = Path(tmp) / "github_output"
                with (
                    mock.patch.dict(os.environ, {"GITHUB_OUTPUT": str(out_file)}),
                    mock.patch.object(ci_changes, "git_changed_paths", return_value=release_files),
                    mock.patch.object(ci_changes, "git_merge_base", return_value="mb"),
                    mock.patch.object(
                        ci_changes,
                        "git_file_diff",
                        side_effect=lambda _b, _h, rel, **_kw: diff_map[rel],
                    ),
                    mock.patch.object(
                        ci_changes,
                        "git_file_content",
                        side_effect=lambda rev, _rel: head_lock if rev == "bbb" else base_lock,
                    ),
                    redirect_stdout(io.StringIO()),
                ):
                    rc = ci_changes.main(
                        ["--event", event, "--base-sha", "aaa", "--head-sha", "bbb"]
                    )
                self.assertEqual(rc, 0)
                self.assertEqual(
                    out_file.read_text(encoding="utf-8").splitlines(),
                    [
                        "code_changed=true",
                        "packaging_changed=false",
                        "cargo_scope_args=--workspace",
                        "has_lib_targets=true",
                        "nix_changed=true",
                        "nix_macos_changed=false",
                        "nix_lint_changed=false",
                        "feature_matrix_changed=false",
                        "version_bump_only=true",
                    ],
                )

        # Adding a dependency or changing a checksum in Cargo.lock must reject fast-path.
        dep_lock_head = head_lock.replace('version = "1.0.200"', 'version = "1.0.201"').replace(
            'checksum = "aaa"', 'checksum = "bbb"'
        )
        self.assertFalse(
            ci_changes._is_version_only_cargo_lock_change(base_lock, dep_lock_head, "1.7.1", "1.7.2")
        )
        bad_pkgbuild = "\n".join([
            "@@ -3,4 +3,5 @@",
            "-pkgver=1.7.1",
            "+pkgver=1.7.2",
            "+makedepends+=(extra-lib)",
        ])
        self.assertFalse(ci_changes._is_version_only_pkgbuild_diff(bad_pkgbuild, "1.7.2"))
        bad_spec = "\n".join([
            "@@ -18,4 +18,5 @@",
            "-Version:        1.7.1",
            "+Version:        1.7.2",
            "+BuildRequires:  extra-devel",
        ])
        self.assertFalse(ci_changes._is_version_only_rpm_spec_diff(bad_spec, "1.7.2"))
        self.assertFalse(
            ci_changes.is_version_bump_only_diff(
                "aaa",
                "bbb",
                ["Cargo.toml", "crates/core/src/lib.rs"],
                event="pull_request",
            )
        )
        self.assertFalse(
            ci_changes.is_version_bump_only_diff(
                "aaa",
                "bbb",
                ["Cargo.toml"],
                event="schedule",
            )
        )


class CiWorkflowTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        workflow_path = Path(__file__).resolve().parents[1] / "workflows" / "ci.yml"
        cls.workflow_text = workflow_path.read_text(encoding="utf-8")

    def _job_block(self, job_id: str) -> str:
        match = re.search(
            rf"^  {re.escape(job_id)}:\n(.*?)(?=^  [a-z0-9_-]+:\n|\Z)",
            self.workflow_text,
            flags=re.MULTILINE | re.DOTALL,
        )
        self.assertIsNotNone(match, f"missing job {job_id!r} in ci.yml")
        return match.group(1)

    def test_pull_request_triggers_on_ready_for_review(self):
        match = re.search(
            r"^  pull_request:\n    types: \[([^\]]+)\]",
            self.workflow_text,
            flags=re.MULTILINE,
        )
        self.assertIsNotNone(match, "pull_request.types must be explicit in ci.yml")
        types = [item.strip() for item in match.group(1).split(",")]
        for required in ("opened", "synchronize", "reopened", "ready_for_review"):
            self.assertIn(required, types)

    def test_check_matrix_skips_non_linux_on_drafts(self):
        changes_block = self._job_block("changes")
        self.assertIn("check_matrix: ${{ steps.filter.outputs.check_matrix }}", changes_block)
        self.assertIn("PR_DRAFT: ${{ github.event.pull_request.draft }}", changes_block)

        matrices = [
            json.loads(raw)
            for raw in re.findall(r"check_matrix='([^']+)'", changes_block)
        ]
        self.assertEqual(len(matrices), 2)
        self.assertEqual(
            matrices[0],
            {"include": [{"os": "ubuntu-24.04", "platform": "linux"}]},
        )
        self.assertEqual(
            matrices[1],
            {
                "include": [
                    {"os": "ubuntu-24.04", "platform": "linux"},
                    {"os": "macos-15-intel", "platform": "macos"},
                    {"os": "windows-2022", "platform": "windows"},
                ]
            },
        )

        check_block = self._job_block("check")
        self.assertIn("name: check (${{ matrix.os }}, ${{ matrix.platform }})", check_block)
        self.assertIn(
            "matrix: ${{ fromJSON(needs.changes.outputs.check_matrix) }}",
            check_block,
        )

    def test_nix_jobs_skip_draft_pull_requests(self):
        for job_id in ("nix", "nix-macos"):
            with self.subTest(job=job_id):
                block = self._job_block(job_id)
                self.assertRegex(
                    block,
                    r"(?m)^    if: .*!github\.event\.pull_request\.draft",
                )

    def test_check_extended_keeps_apple_silicon_macos(self):
        changes_block = self._job_block("changes")
        self.assertIn(
            "extended_matrix: ${{ steps.filter.outputs.extended_matrix }}",
            changes_block,
        )
        matrices = [
            json.loads(raw)
            for raw in re.findall(r"extended_matrix='([^']+)'", changes_block)
        ]
        self.assertEqual(len(matrices), 2)
        self.assertEqual(
            matrices[0],
            {
                "include": [
                    {"os": "ubuntu-24.04-arm", "platform": "linux"},
                    {"os": "macos-15", "platform": "macos"},
                    {"os": "windows-11-arm", "platform": "windows"},
                ]
            },
        )
        self.assertEqual(
            matrices[1],
            {
                "include": [
                    {"os": "ubuntu-24.04-arm", "platform": "linux"},
                    {"os": "windows-11-arm", "platform": "windows"},
                ]
            },
        )

        extended_block = self._job_block("check-extended")
        self.assertIn(
            "matrix: ${{ fromJSON(needs.changes.outputs.extended_matrix) }}",
            extended_block,
        )
        self.assertNotIn("macos-15-intel", extended_block)
        self.assertIn("-fuse-ld=lld", extended_block)
        self.assertIn("retention-days: 7", extended_block)

    def test_check_uses_deps_only_rust_cache_and_artifact_retention(self):
        check_block = self._job_block("check")
        self.assertNotIn("Swatinem/rust-cache", check_block)
        self.assertIn("python .github/scripts/ci_rust_cache.py key --normalize-vendored-mtimes", check_block)
        self.assertIn("python .github/scripts/ci_rust_cache.py clean --target-dir target/ci", check_block)
        self.assertIn("actions/cache/restore@", check_block)
        self.assertIn("actions/cache/save@", check_block)
        self.assertIn("id: rust_cache_clean", check_block)
        self.assertIn("steps.rust_cache_clean.outcome == 'success'", check_block)
        self.assertIn("--compresslevel 1", check_block)
        self.assertIn("retention-days: 7", check_block)
        self.assertIn("timeout-minutes: 90", check_block)
        self.assertIn("version_bump_only", check_block)

    def test_nix_keeps_both_linux_runners_for_ruleset_and_skips_arm64_on_cargo_only_pr(self):
        nix_block = self._job_block("nix")
        self.assertIn("os: [ubuntu-24.04, ubuntu-24.04-arm]", nix_block)
        self.assertIn("Skip arm64 Nix build on Cargo-only or version-bump pull request", nix_block)

    def test_version_bump_push_skips_extended_and_nix_macos_and_schedule_warms_aria2c(self):
        extended_block = self._job_block("check-extended")
        self.assertIn("needs.changes.outputs.version_bump_only != 'true'", extended_block)
        self.assertIn("needs.changes.outputs.cargo_scope_args", extended_block)
        self.assertIn("scripts/build_aria2c.py", extended_block)

        nix_macos_block = self._job_block("nix-macos")
        self.assertIn("needs.changes.outputs.version_bump_only != 'true'", nix_macos_block)
        self.assertIn("github.event_name == 'schedule'", nix_macos_block)
        self.assertNotIn("github.event_name != 'pull_request' && needs.changes.outputs.nix_changed == 'true'", nix_macos_block)

        check_block = self._job_block("check")
        self.assertIn("scripts/build_aria2c.py", check_block)
        self.assertIn("aria2c-1.37.0-${{ matrix.os }}-${{ runner.arch }}", check_block)


if __name__ == "__main__":
    unittest.main()
