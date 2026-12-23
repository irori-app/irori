#!/usr/bin/env python3
"""Validate optional Cargo feature combinations on ``crates/irori/Cargo.toml``.

Runs in two modes:

- ``--mode pr`` (fast): verifies ``--no-default-features`` plus key feature
  groups (``feature-mods``, ``store-gog``, ``store-steam``, ``feature-bp-store``,
  ``feature-bp-tuning``).
- ``--mode full`` (scheduled): verifies ``--no-default-features`` plus every
  optional feature declared in ``crates/irori/Cargo.toml`` individually.

Usage:

    python3 .github/scripts/check_feature_matrix.py --mode pr
    python3 .github/scripts/check_feature_matrix.py --mode full
"""

from __future__ import annotations

import argparse
from collections.abc import Iterable
from pathlib import Path
import re
import subprocess
import sys
import tomllib

IRORI_MANIFEST_REL = "crates/irori/Cargo.toml"

PR_FEATURE_GROUPS = (
    "feature-mods",
    "store-gog",
    "store-steam",
    "feature-bp-store",
    "feature-bp-tuning",
)

TRIGGER_EXACT = frozenset({
    "crates/irori/Cargo.toml",
    "crates/irori/src/stores.rs",
    "crates/irori/src/pages.rs",
    ".github/scripts/check_feature_matrix.py",
})

SERVICES_SATELLITE_MANIFEST_RE = re.compile(r"^crates/services-[^/]+/Cargo\.toml$")


def _normalize_path(raw_path: str) -> str:
    path = raw_path.strip().replace("\\", "/")
    while path.startswith("./"):
        path = path[2:]
    return path


def needs_feature_matrix_check(changed_paths: Iterable[str]) -> bool:
    """Return True when any changed path can affect optional feature gating."""
    paths = [_normalize_path(p) for p in changed_paths if p and p.strip()]
    if not paths:
        return True
    for path in paths:
        if path in TRIGGER_EXACT or SERVICES_SATELLITE_MANIFEST_RE.match(path):
            return True
    return False


def load_optional_features(root: Path) -> list[str]:
    """Return sorted optional feature names from ``crates/irori/Cargo.toml``."""
    manifest_path = root / IRORI_MANIFEST_REL
    if not manifest_path.is_file():
        raise FileNotFoundError(f"Missing {IRORI_MANIFEST_REL} under {root}")
    data = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
    features = data.get("features")
    if not isinstance(features, dict):
        raise ValueError(f"{IRORI_MANIFEST_REL}: missing [features] table")
    return sorted(name for name in features if isinstance(name, str) and name != "default")


def build_check_commands(
    root: Path,
    *,
    mode: str,
    profile: str = "ci",
) -> list[list[str]]:
    """Build the ordered list of ``cargo check`` invocations for ``mode``."""
    if mode not in ("pr", "full"):
        raise ValueError(f"Unsupported mode: {mode!r}")

    optional = load_optional_features(root)
    optional_set = set(optional)

    if mode == "pr":
        missing = [feat for feat in PR_FEATURE_GROUPS if feat not in optional_set]
        if missing:
            raise ValueError(
                f"{IRORI_MANIFEST_REL}: PR feature group(s) not declared in [features]: {', '.join(missing)}"
            )
        selected = list(PR_FEATURE_GROUPS)
    else:
        selected = optional

    commands: list[list[str]] = [
        [
            "cargo",
            "check",
            "--locked",
            "-p",
            "irori",
            "--no-default-features",
            "--profile",
            profile,
        ]
    ]
    for feat in selected:
        commands.append(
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
                profile,
            ]
        )
    return commands


def git_changed_paths(root: Path, base_sha: str, head_sha: str) -> list[str]:
    proc = subprocess.run(
        ["git", "diff", "--name-only", f"{base_sha}...{head_sha}"],
        cwd=root,
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    return [line.strip() for line in proc.stdout.splitlines() if line.strip()]


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--mode",
        choices=("pr", "full"),
        default="pr",
        help="Check key PR feature groups ('pr') or every optional feature ('full').",
    )
    parser.add_argument(
        "--profile",
        default="ci",
        help="Cargo profile passed to `cargo check` (default: ci).",
    )
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parents[2],
        help="Repository root directory.",
    )
    parser.add_argument(
        "--only-if-changed",
        action="store_true",
        help="Skip checks when changed paths do not touch feature-gating files.",
    )
    parser.add_argument("--base-sha", default=None, help="Git base SHA for --only-if-changed.")
    parser.add_argument("--head-sha", default=None, help="Git head SHA for --only-if-changed.")
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Print planned cargo check commands without executing them.",
    )
    args = parser.parse_args(argv)
    root = args.root.resolve()

    if args.only_if_changed and args.base_sha and args.head_sha:
        try:
            changed = git_changed_paths(root, args.base_sha, args.head_sha)
        except subprocess.CalledProcessError as exc:
            print(
                f"warning: git diff failed ({exc}); running feature matrix check anyway",
                file=sys.stderr,
            )
        else:
            if not needs_feature_matrix_check(changed):
                print("Skipping feature matrix check: no feature-gating files changed.")
                return 0

    try:
        commands = build_check_commands(root, mode=args.mode, profile=args.profile)
    except (OSError, ValueError, tomllib.TOMLDecodeError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    for idx, cmd in enumerate(commands, start=1):
        rendered = " ".join(cmd)
        print(f"[{idx}/{len(commands)}] {rendered}")
        if args.dry_run:
            continue
        proc = subprocess.run(cmd, cwd=root)
        if proc.returncode != 0:
            print(f"error: feature matrix command failed (exit {proc.returncode}): {rendered}", file=sys.stderr)
            return proc.returncode

    print(f"OK: verified {len(commands)} feature matrix target(s) in {args.mode} mode")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
