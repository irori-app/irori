"""Tests for scripts/prune_target.py: python3 -m unittest discover -s scripts -p "test_prune_target.py"."""

from __future__ import annotations

import contextlib
import io
import os
from pathlib import Path
import sys
import tempfile
import unittest

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import prune_target  # noqa: E402


def _write_sized(path: Path, size: int, mtime: float) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"x" * size)
    os.utime(path, (mtime, mtime))


class PruneTargetTests(unittest.TestCase):
    def test_prunes_older_hashes_keeps_newest_and_respects_dry_run(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp) / "target"
            debug = target / "debug"
            # deps: stale hash (> 1h older) vs two concurrent active hashes (e.g. dual semver or clippy+test),
            # including Windows companion naming (libirori_core-*.rlib paired with irori_core-*.d).
            old_rlib = debug / "deps/libirori_core-1111111111111111.rlib"
            old_d = debug / "deps/irori_core-1111111111111111.d"
            active_sibling = debug / "deps/libirori_core-2222222222222222.rlib"
            new_rlib = debug / "deps/libirori_core-3333333333333333.rlib"
            unhashed = debug / "deps/keep_me.txt"
            _write_sized(old_rlib, 1024, 1000.0)
            _write_sized(old_d, 128, 1000.0)
            _write_sized(active_sibling, 512, 9800.0)
            _write_sized(new_rlib, 2048, 10_000.0)
            _write_sized(unhashed, 64, 500.0)

            # .fingerprint: stale hash (> 1h older) vs newest
            old_fp = debug / ".fingerprint/irori-core-1111111111111111/invoked.timestamp"
            new_fp = debug / ".fingerprint/irori-core-3333333333333333/invoked.timestamp"
            _write_sized(old_fp, 256, 1000.0)
            _write_sized(new_fp, 256, 10_000.0)
            os.utime(old_fp.parent, (1000.0, 1000.0))
            os.utime(new_fp.parent, (10_000.0, 10_000.0))

            # incremental: stale crate dir (> 1h older) and two sessions inside newest
            old_inc = debug / "incremental/irori-aaaaaaaaaa/s-old/work.bin"
            new_inc_old_sess = debug / "incremental/irori-bbbbbbbbbb/s-001/work.bin"
            new_inc_new_sess = debug / "incremental/irori-bbbbbbbbbb/s-002/work.bin"
            _write_sized(old_inc, 512, 1000.0)
            _write_sized(new_inc_old_sess, 300, 9500.0)
            _write_sized(new_inc_new_sess, 400, 10_000.0)
            os.utime(old_inc.parent.parent, (1000.0, 1000.0))
            os.utime(new_inc_old_sess.parent, (9500.0, 9500.0))
            os.utime(new_inc_new_sess.parent, (10_000.0, 10_000.0))
            os.utime(new_inc_new_sess.parent.parent, (10_000.0, 10_000.0))

            # Dry run reports stale savings without touching concurrent active sibling.
            dry = prune_target.prune_target_dir(target, dry_run=True)
            self.assertEqual(dry.reclaimed_bytes, 1024 + 128 + 256 + 512 + 300)
            self.assertTrue(old_rlib.exists())
            self.assertTrue(active_sibling.exists())

            # Default run removes stale hashes and keeps concurrent active sibling + newest.
            real = prune_target.prune_target_dir(target, dry_run=False)
            self.assertEqual(real.reclaimed_bytes, dry.reclaimed_bytes)
            self.assertFalse(old_rlib.exists())
            self.assertFalse(old_d.exists())
            self.assertTrue(active_sibling.exists())
            self.assertTrue(new_rlib.exists())
            self.assertTrue(unhashed.exists())
            self.assertFalse(old_fp.parent.exists())
            self.assertTrue(new_fp.exists())
            self.assertFalse(old_inc.parent.parent.exists())
            self.assertFalse(new_inc_old_sess.parent.exists())
            self.assertTrue(new_inc_new_sess.exists())

            # Aggressive mode (--keep-hours 0) removes the active sibling too.
            aggr = prune_target.prune_target_dir(target, dry_run=False, keep_hours=0.0)
            self.assertEqual(aggr.reclaimed_bytes, 512)
            self.assertFalse(active_sibling.exists())
            self.assertTrue(new_rlib.exists())

    def test_drop_local_ci_and_scan_worktrees_and_custom_cargo_target_dir(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            wt_a = root / "scratch/wt-a/target"
            _write_sized(wt_a / "ci/deps/foo-1111111111111111.rlib", 4096, 1000.0)

            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                rc = prune_target.main([
                    "--root", str(root / "empty-repo"),
                    "--scan-worktrees", str(root / "scratch"),
                    "--drop-local-ci",
                ])
            self.assertEqual(rc, 0)
            self.assertFalse((wt_a / "ci").exists())
            self.assertIn("4.0 KiB", out.getvalue())

            # Custom shared CARGO_TARGET_DIR with CACHEDIR.TAG is accepted.
            shared = root / "irori-shared-cache"
            _write_sized(shared / "CACHEDIR.TAG", 43, 1000.0)
            _write_sized(shared / "debug/deps/libbar-1111111111111111.rlib", 1024, 1000.0)
            _write_sized(shared / "debug/deps/libbar-2222222222222222.rlib", 1024, 10_000.0)
            shared_rep = prune_target.prune_target_dir(shared, dry_run=False)
            self.assertEqual(shared_rep.reclaimed_bytes, 1024)

            # Safety guard still refuses arbitrary directories without Cargo markers.
            not_target = root / "not_target"
            not_target.mkdir()
            with self.assertRaises(ValueError):
                prune_target.prune_target_dir(not_target)


if __name__ == "__main__":
    unittest.main()
