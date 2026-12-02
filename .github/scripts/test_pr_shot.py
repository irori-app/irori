"""Tests for website/scripts/screenshots/pr_shot.sh CLI and preset validation."""

from __future__ import annotations

import os
from pathlib import Path
import shutil
import subprocess
import sys
import unittest

REPO_ROOT = Path(__file__).resolve().parents[2]
PR_SHOT = REPO_ROOT / "website" / "scripts" / "screenshots" / "pr_shot.sh"


class PrShotScriptTests(unittest.TestCase):
    def test_script_exists_and_uses_lf_line_endings(self) -> None:
        self.assertTrue(PR_SHOT.is_file(), f"missing {PR_SHOT}")
        raw = PR_SHOT.read_bytes()
        normalized = raw.replace(b"\r\n", b"\n")
        self.assertTrue(normalized.startswith(b"#!/usr/bin/env bash\n"))
        if os.name != "nt":
            self.assertNotIn(
                b"\r\n",
                raw,
                "pr_shot.sh must keep LF line endings so the bash shebang works on Linux",
            )
        elif shutil.which("git") is not None:
            eol = subprocess.run(
                [
                    "git",
                    "-C",
                    str(REPO_ROOT),
                    "ls-files",
                    "--eol",
                    "website/scripts/screenshots/pr_shot.sh",
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            if eol.returncode == 0 and eol.stdout.strip():
                self.assertTrue(
                    eol.stdout.startswith("i/lf"),
                    f"pr_shot.sh must be stored as LF in git index, got: {eol.stdout!r}",
                )

    @unittest.skipUnless(
        sys.platform == "linux" and shutil.which("bash") is not None,
        "bash CLI execution tests run on Linux runners",
    )
    def test_help_and_preset_argument_validation(self) -> None:
        syntax = subprocess.run(
            ["bash", "-n", str(PR_SHOT)],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(syntax.returncode, 0, syntax.stderr)

        help_res = subprocess.run(
            ["bash", str(PR_SHOT), "--help"],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(help_res.returncode, 0, help_res.stderr)
        for expected in ("16:9", "21:9", "16:10", "32:9", "narrow", "half", "matrix"):
            self.assertIn(expected, help_res.stdout)

        bad_preset = subprocess.run(
            [
                "bash",
                str(PR_SHOT),
                "--preset",
                "4:3-crt",
                "/nonexistent/irori",
                "irori://library",
                "/tmp/out",
            ],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(bad_preset.returncode, 2)
        self.assertIn("unknown --preset", bad_preset.stderr)

        mixed_args = subprocess.run(
            [
                "bash",
                str(PR_SHOT),
                "--preset",
                "21:9",
                "/nonexistent/irori",
                "irori://library",
                "/tmp/out",
                "1920",
                "1080",
            ],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(mixed_args.returncode, 2)
        self.assertIn("cannot be combined", mixed_args.stderr)

        missing_args = subprocess.run(
            ["bash", str(PR_SHOT)],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(missing_args.returncode, 2)


if __name__ == "__main__":
    unittest.main()
