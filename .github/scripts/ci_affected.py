#!/usr/bin/env python3
"""Compute affected Cargo workspace packages for pull-request CI scoping.

Parses root ``Cargo.toml`` and each active member's ``Cargo.toml`` with stdlib
``tomllib`` (zero ``cargo metadata`` startup overhead), builds the transitive
reverse-dependency graph across workspace members, and returns either:

- ``--workspace`` on non-PR triggers or whenever shared build/config/asset/
  vendored files change, or
- ``-p <pkg1> -p <pkg2> ...`` for the exact set of touched crates plus their
  transitive reverse workspace dependents.
"""

from __future__ import annotations

import argparse
from collections import deque
from collections.abc import Iterable
import glob
import json
from pathlib import Path
import subprocess
import sys
import tomllib

from ci_changes import _normalize_path, is_docs_only_path

# Runtime helper binaries spawned by tests without a Cargo manifest dependency.
# Including the helper package in `cargo nextest` causes Cargo to compile its
# binary artifact (via its integration tests) before any test runs.
RUNTIME_HELPER_DEPS: dict[str, tuple[str, ...]] = {
    "irori-extensions": ("irori-ext-host",),
    "irori-store-extension": ("irori-ext-host",),
}


def _extract_dep_names(table: object) -> set[str]:
    if not isinstance(table, dict):
        return set()
    names: set[str] = set()
    for dep_key, dep_val in table.items():
        if isinstance(dep_val, dict) and isinstance(dep_val.get("package"), str):
            names.add(dep_val["package"])
        else:
            names.add(str(dep_key))
    return names


def load_workspace_graph(
    repo_root: Path,
) -> tuple[dict[str, str], dict[str, set[str]]]:
    """Return ``(dir_to_pkg, reverse_deps)`` for active workspace members.

    ``dir_to_pkg`` maps posix relative paths like ``crates/core`` to Cargo
    package names like ``irori-core``. ``reverse_deps`` maps each workspace
    package name to the set of workspace packages that directly depend on it
    (including ``dev-dependencies``, ``build-dependencies``, and target-gated
    dependency sections).
    """
    cargo_path = repo_root / "Cargo.toml"
    manifest = tomllib.loads(cargo_path.read_text(encoding="utf-8"))
    workspace = manifest.get("workspace", {})
    member_patterns = workspace.get("members", [])
    excluded = {
        Path(p).as_posix().rstrip("/") for p in workspace.get("exclude", [])
    }

    member_dirs: set[Path] = set()
    for pattern in member_patterns:
        for match_str in glob.glob(str(repo_root / pattern)):
            match_path = Path(match_str)
            if match_path.is_dir() and (match_path / "Cargo.toml").is_file():
                rel = match_path.relative_to(repo_root).as_posix().rstrip("/")
                if rel not in excluded:
                    member_dirs.add(match_path)

    dir_to_pkg: dict[str, str] = {}
    raw_deps: dict[str, set[str]] = {}
    for crate_dir in sorted(member_dirs):
        rel = crate_dir.relative_to(repo_root).as_posix().rstrip("/")
        crate_toml = tomllib.loads(
            (crate_dir / "Cargo.toml").read_text(encoding="utf-8")
        )
        pkg_name = crate_toml.get("package", {}).get("name")
        if not isinstance(pkg_name, str) or not pkg_name:
            continue
        dir_to_pkg[rel] = pkg_name

        deps: set[str] = set()
        for section in ("dependencies", "dev-dependencies", "build-dependencies"):
            deps |= _extract_dep_names(crate_toml.get(section))
        targets = crate_toml.get("target", {})
        if isinstance(targets, dict):
            for target_cfg in targets.values():
                if isinstance(target_cfg, dict):
                    for section in ("dependencies", "dev-dependencies", "build-dependencies"):
                        deps |= _extract_dep_names(target_cfg.get(section))
        raw_deps[pkg_name] = deps

    workspace_pkgs = set(dir_to_pkg.values())
    reverse_deps: dict[str, set[str]] = {pkg: set() for pkg in workspace_pkgs}
    for pkg, deps in raw_deps.items():
        for dep in deps & workspace_pkgs:
            if dep != pkg:
                reverse_deps[dep].add(pkg)

    return dir_to_pkg, reverse_deps


def transitive_reverse_deps(
    touched_pkgs: Iterable[str],
    reverse_deps: dict[str, set[str]],
) -> list[str]:
    """Return sorted ``touched_pkgs`` plus all transitive workspace dependents."""
    affected: set[str] = set()
    queue: deque[str] = deque()
    for pkg in touched_pkgs:
        if pkg in reverse_deps and pkg not in affected:
            affected.add(pkg)
            queue.append(pkg)
    while queue:
        cur = queue.popleft()
        for dependent in reverse_deps.get(cur, ()):
            if dependent not in affected:
                affected.add(dependent)
                queue.append(dependent)
    return sorted(affected)


def compute_cargo_scope(
    repo_root: Path,
    changed_paths: Iterable[str],
    *,
    event: str = "pull_request",
) -> tuple[str, list[str]]:
    """Compute ``(cargo_scope_args, affected_packages)`` for CI commands.

    Always returns ``("--workspace", [])`` for non-PR events, empty diffs,
    path-traversal anomalies, or any non-docs file outside an active workspace
    crate directory (such as root ``Cargo.toml``, ``Cargo.lock``, workflows,
    ``assets/``, ``packaging/``, or vendored ``crates/gpui-pre-*``).
    """
    if event != "pull_request":
        return "--workspace", []

    paths = [p.strip() for p in changed_paths if p.strip()]
    if not paths:
        return "--workspace", []

    try:
        dir_to_pkg, reverse_deps = load_workspace_graph(repo_root)
    except (OSError, tomllib.TOMLDecodeError):
        return "--workspace", []

    if not dir_to_pkg:
        return "--workspace", []

    # Sort longest prefixes first so nested paths match cleanly.
    crate_prefixes = sorted(
        ((rel + "/", pkg) for rel, pkg in dir_to_pkg.items()),
        key=lambda item: -len(item[0]),
    )

    touched_pkgs: set[str] = set()
    for raw in paths:
        norm = _normalize_path(raw)
        if norm is None:
            return "--workspace", []
        if is_docs_only_path(norm):
            continue
        matched_pkg: str | None = None
        for prefix, pkg in crate_prefixes:
            if norm.startswith(prefix):
                matched_pkg = pkg
                break
        if matched_pkg is None:
            # Global/shared/vendored/packaging file -> test the full workspace.
            return "--workspace", []
        touched_pkgs.add(matched_pkg)

    if not touched_pkgs:
        return "--workspace", []

    affected = transitive_reverse_deps(touched_pkgs, reverse_deps)
    if not affected:
        return "--workspace", affected

    workspace_pkgs = set(dir_to_pkg.values())
    extra_helpers = {
        helper
        for pkg in affected
        for helper in RUNTIME_HELPER_DEPS.get(pkg, ())
        if helper in workspace_pkgs
    }
    if extra_helpers:
        affected = sorted(set(affected) | extra_helpers)

    if len(affected) >= len(dir_to_pkg):
        return "--workspace", affected

    scope_args = " ".join(f"-p {pkg}" for pkg in affected)
    return scope_args, affected


def has_library_targets(
    repo_root: Path,
    affected_packages: Iterable[str],
) -> bool:
    """Return True if workspace or any affected crate exposes a Rust library target."""
    pkgs = set(affected_packages)
    if not pkgs:
        return True
    try:
        dir_to_pkg, _ = load_workspace_graph(repo_root)
    except (OSError, tomllib.TOMLDecodeError):
        return True
    for rel, pkg in dir_to_pkg.items():
        if pkg not in pkgs:
            continue
        crate_dir = repo_root / rel
        if (crate_dir / "src" / "lib.rs").is_file():
            return True
        try:
            crate_toml = tomllib.loads(
                (crate_dir / "Cargo.toml").read_text(encoding="utf-8")
            )
        except (OSError, tomllib.TOMLDecodeError):
            return True
        if isinstance(crate_toml.get("lib"), dict):
            return True
    return False


def _resolve_local_base(repo_root: Path, base: str | None) -> str:
    candidates = [base] if base else ["origin/main", "main"]
    for cand in candidates:
        if not cand:
            continue
        mb = subprocess.run(
            ["git", "merge-base", cand, "HEAD"],
            cwd=repo_root,
            check=False,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        if mb.returncode == 0 and mb.stdout.strip():
            return mb.stdout.strip()
        rev = subprocess.run(
            ["git", "rev-parse", "--verify", f"{cand}^{{commit}}"],
            cwd=repo_root,
            check=False,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        if rev.returncode == 0 and rev.stdout.strip():
            return rev.stdout.strip()
    return "HEAD"


def local_changed_paths(repo_root: Path, base: str | None = None) -> list[str]:
    """Return tracked + untracked paths changed locally against ``base`` (default ``origin/main``)."""
    base_rev = _resolve_local_base(repo_root, base)
    diff_proc = subprocess.run(
        ["git", "diff", "--name-only", base_rev],
        cwd=repo_root,
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    untracked_proc = subprocess.run(
        ["git", "ls-files", "--others", "--exclude-standard"],
        cwd=repo_root,
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    seen: set[str] = set()
    ordered: list[str] = []
    for raw in (*diff_proc.stdout.splitlines(), *untracked_proc.stdout.splitlines()):
        clean = raw.strip().replace("\\", "/")
        if clean and clean not in seen:
            seen.add(clean)
            ordered.append(clean)
    return ordered


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--local",
        action="store_true",
        help="Compute affected Cargo packages from local git changes (tracked + untracked).",
    )
    parser.add_argument(
        "--base",
        default=None,
        help="Base git revision for --local diff (defaults to origin/main, then main, then HEAD).",
    )
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parents[2],
        help="Repository root directory.",
    )
    parser.add_argument(
        "--json",
        action="store_true",
        help="Emit machine-readable JSON with scope args, affected packages, and changed paths.",
    )
    args = parser.parse_args(argv)
    root = args.root.resolve()

    if not args.local:
        parser.print_help()
        return 0

    try:
        changed = local_changed_paths(root, base=args.base)
    except (OSError, subprocess.SubprocessError) as exc:
        print(f"warning: git diff failed ({exc}); falling back to --workspace", file=sys.stderr)
        changed = []

    scope_args, affected = compute_cargo_scope(root, changed, event="pull_request")
    if args.json:
        print(
            json.dumps(
                {
                    "cargo_scope_args": scope_args,
                    "affected_packages": affected,
                    "changed_paths": changed,
                },
                indent=2,
            )
        )
    else:
        print(scope_args)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
