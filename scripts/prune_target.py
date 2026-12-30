#!/usr/bin/env python3
"""Selectively prune stale hashed Cargo artifacts in ``target/`` without losing warm cache.

Unlike ``cargo clean``, this script keeps the most recently modified build hash
for every crate inside ``deps/``, ``.fingerprint/``, and ``incremental/``,
reclaiming accumulated multi-GB build churn from repeated builds, test binary
hashes, and obsolete local ``target/ci`` directories.

Examples:
    python3 scripts/prune_target.py --dry-run
    python3 scripts/prune_target.py --drop-local-ci
    python3 scripts/prune_target.py --scan-worktrees ../scratch --dry-run
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import os
from pathlib import Path
import re
import shutil
import sys

HASHED_ENTRY_RE = re.compile(r"^(?P<prefix>.+?)-(?P<hash>[0-9a-f]{16})(?P<ext>(?:\.[A-Za-z0-9_]+)*)$")
INCR_CRATE_RE = re.compile(r"^(?P<prefix>.+?)-(?P<hash>[0-9a-zA-Z]{8,})$")
DEFAULT_KEEP_HOURS = 1.0
CARGO_TARGET_MARKERS = ("CACHEDIR.TAG", ".rustc_info.json", ".cargo-lock")


@dataclass
class PruneReport:
    target_dir: Path
    removed_files: int = 0
    removed_dirs: int = 0
    reclaimed_bytes: int = 0


def _entry_size(path: Path) -> int:
    if path.is_symlink():
        return 0
    if path.is_file():
        try:
            return path.stat().st_size
        except OSError:
            return 0
    total = 0
    if path.is_dir():
        for root, _dirs, files in os.walk(path):
            for fname in files:
                try:
                    total += (Path(root) / fname).stat().st_size
                except OSError:
                    continue
    return total


def _entry_mtime(path: Path) -> float:
    try:
        return path.stat().st_mtime
    except OSError:
        return 0.0


def _delete_path(path: Path, report: PruneReport, *, dry_run: bool) -> None:
    size = _entry_size(path)
    is_dir = path.is_dir() and not path.is_symlink()
    if not dry_run:
        try:
            if is_dir:
                shutil.rmtree(path)
            else:
                path.unlink()
        except OSError:
            return
    report.reclaimed_bytes += size
    if is_dir:
        report.removed_dirs += 1
    else:
        report.removed_files += 1


def _normalize_deps_prefix(prefix: str) -> str:
    """Group Windows ``libfoo-<h>.rlib`` and companion ``foo-<h>.d``/``.pdb`` together."""
    if prefix.startswith("lib") and len(prefix) > 3:
        return prefix[3:]
    return prefix


def _is_valid_target_dir(resolved: Path) -> bool:
    """Return True if ``resolved`` is named ``target`` or carries standard Cargo markers."""
    if resolved.name == "target":
        return True
    return any((resolved / marker).is_file() for marker in CARGO_TARGET_MARKERS)


def _prune_deps_dir(
    deps_dir: Path,
    report: PruneReport,
    *,
    dry_run: bool,
    keep_window_secs: float = DEFAULT_KEEP_HOURS * 3600.0,
) -> None:
    """Keep the newest build hash (and active hashes within ``keep_window_secs``) per crate in ``deps/``."""
    if not deps_dir.is_dir():
        return
    # Group by (normalized prefix, hash) so companion files (.rlib, .rmeta, .d, .pdb, .exe)
    # of the same build hash stay together or are pruned together across platforms.
    groups: dict[str, dict[str, list[Path]]] = {}
    for entry in deps_dir.iterdir():
        match = HASHED_ENTRY_RE.match(entry.name)
        if not match:
            continue
        prefix = _normalize_deps_prefix(match.group("prefix"))
        h = match.group("hash")
        groups.setdefault(prefix, {}).setdefault(h, []).append(entry)

    window = max(0.0, keep_window_secs)
    for _prefix, hash_map in groups.items():
        if len(hash_map) <= 1:
            continue
        ranked = sorted(
            ((h, paths, max(_entry_mtime(p) for p in paths)) for h, paths in hash_map.items()),
            key=lambda item: item[2],
            reverse=True,
        )
        newest_mtime = ranked[0][2]
        cutoff = newest_mtime - window
        for _old_hash, paths, mtime in ranked[1:]:
            if window > 0.0 and mtime >= cutoff:
                continue
            for path in paths:
                _delete_path(path, report, dry_run=dry_run)


def _prune_fingerprint_dir(
    fp_dir: Path,
    report: PruneReport,
    *,
    dry_run: bool,
    keep_window_secs: float = DEFAULT_KEEP_HOURS * 3600.0,
) -> None:
    """Keep the newest ``<crate>-<16hex>`` dir (and active hashes within ``keep_window_secs``) in ``.fingerprint/``."""
    if not fp_dir.is_dir():
        return
    groups: dict[str, list[Path]] = {}
    for entry in fp_dir.iterdir():
        if not entry.is_dir():
            continue
        match = HASHED_ENTRY_RE.match(entry.name)
        if not match:
            continue
        groups.setdefault(match.group("prefix"), []).append(entry)

    window = max(0.0, keep_window_secs)
    for _prefix, dirs in groups.items():
        if len(dirs) <= 1:
            continue
        ranked = sorted(((d, _entry_mtime(d)) for d in dirs), key=lambda item: item[1], reverse=True)
        cutoff = ranked[0][1] - window
        for old_dir, mtime in ranked[1:]:
            if window > 0.0 and mtime >= cutoff:
                continue
            _delete_path(old_dir, report, dry_run=dry_run)


def _prune_incremental_dir(
    incr_dir: Path,
    report: PruneReport,
    *,
    dry_run: bool,
    keep_window_secs: float = DEFAULT_KEEP_HOURS * 3600.0,
) -> None:
    """Keep active crate incremental dirs and their newest ``s-*`` sessions."""
    if not incr_dir.is_dir():
        return
    groups: dict[str, list[Path]] = {}
    for entry in incr_dir.iterdir():
        if not entry.is_dir():
            continue
        match = INCR_CRATE_RE.match(entry.name)
        prefix = match.group("prefix") if match else entry.name
        groups.setdefault(prefix, []).append(entry)

    window = max(0.0, keep_window_secs)
    for _prefix, dirs in groups.items():
        ranked = sorted(((d, _entry_mtime(d)) for d in dirs), key=lambda item: item[1], reverse=True)
        cutoff = ranked[0][1] - window
        kept_dirs: list[Path] = [ranked[0][0]]
        for old_dir, mtime in ranked[1:]:
            if window > 0.0 and mtime >= cutoff:
                kept_dirs.append(old_dir)
                continue
            _delete_path(old_dir, report, dry_run=dry_run)
        for kept in kept_dirs:
            sessions = [
                child
                for child in kept.iterdir()
                if child.is_dir() and child.name.startswith("s-")
            ]
            if len(sessions) > 1:
                sess_ranked = sorted(sessions, key=_entry_mtime, reverse=True)
                for old_sess in sess_ranked[1:]:
                    _delete_path(old_sess, report, dry_run=dry_run)


def prune_target_dir(
    target_dir: Path,
    *,
    dry_run: bool = False,
    drop_local_ci: bool = False,
    keep_hours: float = DEFAULT_KEEP_HOURS,
) -> PruneReport:
    """Selectively prune stale hashed artifacts inside a single Cargo ``target/`` directory."""
    resolved = target_dir.resolve()
    report = PruneReport(target_dir=resolved)
    if not resolved.is_dir():
        return report
    if not _is_valid_target_dir(resolved):
        raise ValueError(
            f"Refusing to prune directory not named 'target' and missing Cargo markers ({', '.join(CARGO_TARGET_MARKERS)}): {resolved}"
        )

    if drop_local_ci:
        ci_dir = resolved / "ci"
        if ci_dir.is_dir():
            _delete_path(ci_dir, report, dry_run=dry_run)

    keep_window_secs = max(0.0, keep_hours) * 3600.0
    for profile_dir in sorted(resolved.iterdir()):
        if not profile_dir.is_dir() or profile_dir.is_symlink():
            continue
        if drop_local_ci and profile_dir.name == "ci":
            continue
        _prune_deps_dir(profile_dir / "deps", report, dry_run=dry_run, keep_window_secs=keep_window_secs)
        _prune_fingerprint_dir(profile_dir / ".fingerprint", report, dry_run=dry_run, keep_window_secs=keep_window_secs)
        _prune_incremental_dir(profile_dir / "incremental", report, dry_run=dry_run, keep_window_secs=keep_window_secs)

    return report


def discover_worktree_targets(worktrees_dir: Path) -> list[Path]:
    """Find ``<child>/target`` directories under ``worktrees_dir``."""
    if not worktrees_dir.is_dir():
        return []
    found: list[Path] = []
    for child in sorted(worktrees_dir.iterdir()):
        cand = child / "target"
        if child.is_dir() and cand.is_dir() and not cand.is_symlink():
            found.append(cand)
    return found


def _format_bytes(num_bytes: int) -> str:
    if num_bytes >= 1024 ** 3:
        return f"{num_bytes / (1024 ** 3):.2f} GiB"
    if num_bytes >= 1024 ** 2:
        return f"{num_bytes / (1024 ** 2):.2f} MiB"
    if num_bytes >= 1024:
        return f"{num_bytes / 1024:.1f} KiB"
    return f"{num_bytes} B"


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parents[1],
        help="Repository root containing target/.",
    )
    parser.add_argument(
        "--target-dir",
        type=Path,
        default=None,
        help="Explicit target/ directory to prune (overrides --root/target).",
    )
    parser.add_argument(
        "--scan-worktrees",
        type=Path,
        default=None,
        help="Also scan child directories under this path for sibling target/ directories.",
    )
    parser.add_argument(
        "--drop-local-ci",
        action="store_true",
        help="Delete obsolete local target/ci profile directory completely.",
    )
    parser.add_argument(
        "--keep-hours",
        type=float,
        default=DEFAULT_KEEP_HOURS,
        help="Preserve sibling hashes built within this many hours of the newest hash (protects active multi-version/clippy+test builds; pass 0 for strict newest-only).",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Report reclaimable files and bytes without deleting anything.",
    )
    args = parser.parse_args(argv)

    targets: list[Path] = []
    primary = args.target_dir.resolve() if args.target_dir else (args.root.resolve() / "target")
    if primary.is_dir():
        targets.append(primary)
    if args.scan_worktrees is not None:
        for wt_target in discover_worktree_targets(args.scan_worktrees.resolve()):
            if wt_target.resolve() not in {t.resolve() for t in targets}:
                targets.append(wt_target)

    if not targets:
        print("No target/ directories found to prune.")
        return 0

    mode = "DRY-RUN" if args.dry_run else "PRUNED"
    total_bytes = 0
    total_files = 0
    total_dirs = 0
    for target in targets:
        rep = prune_target_dir(
            target,
            dry_run=args.dry_run,
            drop_local_ci=args.drop_local_ci,
            keep_hours=args.keep_hours,
        )
        total_bytes += rep.reclaimed_bytes
        total_files += rep.removed_files
        total_dirs += rep.removed_dirs
        print(
            f"[{mode}] {rep.target_dir}: {_format_bytes(rep.reclaimed_bytes)} "
            f"({rep.removed_files} file(s), {rep.removed_dirs} dir(s))"
        )

    if len(targets) > 1:
        print(
            f"[{mode}] TOTAL: {_format_bytes(total_bytes)} "
            f"({total_files} file(s), {total_dirs} dir(s))"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
