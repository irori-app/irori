"""Tests for check_vendored_and_advisories.py: python3 -m unittest discover -s .github/scripts"""

import datetime
from pathlib import Path
import sys
import tempfile
import unittest

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parents[1]
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from check_vendored_and_advisories import check_repo  # noqa: E402


def _write(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


class CheckVendoredAndAdvisoriesTests(unittest.TestCase):
    def test_live_repository_passes_without_errors(self) -> None:
        errors, warnings = check_repo(REPO_ROOT, today=datetime.date(2026, 12, 23))
        self.assertEqual(errors, [], "\n".join(errors))
        self.assertEqual(warnings, [], "\n".join(warnings))

    def test_detects_missing_and_stale_metadata(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write(
                root / "Cargo.toml",
                '[workspace]\nexclude = ["crates/vendored-ok", "crates/vendored-stale", "crates/vendored-missing", "fuzz"]\n',
            )
            _write(
                root / "crates/vendored-ok/PATCHES.md",
                "# ok\n\nreviewed: 2026-12-01\n",
            )
            _write(
                root / "crates/vendored-stale/README.md",
                "# stale\n\nreviewed: 2026-08-01\n",
            )
            _write(
                root / "crates/vendored-missing/PATCHES.md",
                "# missing date\n",
            )
            _write(
                root / "deny.toml",
                '[advisories]\nignore = [\n'
                '  { id = "RUSTSEC-2026-0001", reason = "ok (reviewed: 2026-12-01)" },\n'
                '  { id = "RUSTSEC-2026-0002", reason = "stale (reviewed: 2026-08-15)" },\n'
                '  { id = "RUSTSEC-2026-0003", reason = "missing metadata" },\n'
                '  "RUSTSEC-2026-0004",\n'
                ']\n',
            )

            errors, warnings = check_repo(root, today=datetime.date(2026, 12, 23))
            joined_err = "\n".join(errors)
            joined_warn = "\n".join(warnings)

            self.assertIn("crates/vendored-missing/PATCHES.md: missing `reviewed: YYYY-MM-DD`", joined_err)
            self.assertIn("RUSTSEC-2026-0003", joined_err)
            self.assertIn("RUSTSEC-2026-0004", joined_err)
            self.assertNotIn("vendored-ok", joined_err)
            self.assertNotIn("RUSTSEC-2026-0001", joined_err)

            self.assertIn("crates/vendored-stale/README.md: reviewed date 2026-08-01 is 144 days old", joined_warn)
            self.assertIn("deny.toml (RUSTSEC-2026-0002): reviewed date 2026-08-15 is 130 days old", joined_warn)

    def test_rejects_invalid_or_future_dates(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write(root / "Cargo.toml", '[workspace]\nexclude = ["crates/foo"]\n')
            _write(root / "crates/foo/PATCHES.md", "reviewed: 2026-02-30\n")
            _write(
                root / "deny.toml",
                '[advisories]\nignore = [{ id = "RUSTSEC-2026-9999", reason = "future (reviewed: 2027-01-15)" }]\n',
            )
            errors, warnings = check_repo(root, today=datetime.date(2026, 12, 23))
            joined_err = "\n".join(errors)
            self.assertIn("invalid reviewed date `2026-02-30`", joined_err)
            self.assertIn("is in the future", joined_err)
            self.assertEqual(warnings, [])


if __name__ == "__main__":
    unittest.main()
