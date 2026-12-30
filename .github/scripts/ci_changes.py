#!/usr/bin/env python3
"""Classify whether a pull request or push requires Rust/packaging CI.

Outputs ``code_changed=true|false``, ``packaging_changed=true|false``,
``nix_changed=true|false``, ``nix_macos_changed=true|false``, and
``nix_lint_changed=true|false`` to
``$GITHUB_OUTPUT`` (and stdout) so ``.github/workflows/ci.yml`` can skip heavy
native Rust builds on docs, skills, issue template, PR script, website, and
Nix-only changes while still reporting every required Ruleset check green, only
run full archive packaging/install smoke steps on PRs that touch packaging
inputs, only lint Nix expressions when flake files change, and only build the
Nix flake on PRs that touch the flake or the files it builds from.
"""

from __future__ import annotations

import argparse
from collections.abc import Iterable
import os
from pathlib import Path
import subprocess
import sys

ZERO_SHA = "0" * 40

DOCS_ONLY_EXACT = frozenset({
    "AGENTS.md",
    "CLAUDE.md",
    "README.md",
    "CONTRIBUTING.md",
    "SECURITY.md",
    "CODE_OF_CONDUCT.md",
    "THIRD-PARTY-NOTICES.md",
    "fuzz/README.md",
    "tests/postman/README.md",
    ".github/PULL_REQUEST_TEMPLATE.md",
    ".github/copilot-instructions.md",
    ".github/CODEOWNERS",
    ".github/workflows/pr-rules.yml",
    ".github/workflows/pr-large-label.yml",
    ".github/workflows/website.yml",
    ".github/workflows/check-aria2-release.yml",
    ".github/workflows/deals-feed.yml",
    ".github/workflows/discord-i18n.yml",
    ".github/workflows/engine-catalog.yml",
    "scripts/build_deals_feed.py",
    "scripts/test_build_deals_feed.py",
    "scripts/build_engine_catalog.py",
    "scripts/test_build_engine_catalog.py",
    "scripts/prune_target.py",
    "scripts/test_prune_target.py",
})

DOCS_ONLY_PREFIXES = (
    "docs/",
    ".agents/",
    ".github/ISSUE_TEMPLATE/",
    ".github/scripts/",
    "website/",
)

PACKAGING_EXACT = frozenset({
    ".github/workflows/ci.yml",
    "crates/ext-host/Cargo.toml",
    "crates/irori/Cargo.toml",
    "crates/sign-in/Cargo.toml",
})

PACKAGING_PREFIXES = (
    "packaging/",
    ".github/actions/",
)

# Nix flake files: they get the `nix` job instead of the Rust matrix.
NIX_ONLY_EXACT = frozenset({
    "flake.nix",
    "flake.lock",
    ".github/workflows/update-flake-lock.yml",
})

NIX_ONLY_PREFIXES = ("nix/",)

# Cargo manifests, toolchain pin, and repo files the flake reads directly.
NIX_INPUT_EXACT = frozenset({
    ".cargo/config.toml",
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "packaging/app.irori.Irori.desktop",
    "packaging/app.irori.Irori.svg",
    "packaging/app.irori.Irori-symbolic.svg",
    "packaging/linux/app.irori.Irori.metainfo.xml",
    "packaging/linux/discard-eh-frame.ld",
    ".github/workflows/release.yml",
})

# Repo files read only by the macOS Nix flake build.
NIX_MACOS_INPUT_EXACT = frozenset({
    "packaging/irori.icns",
    "packaging/package.py",
})

NIX_LINT_EXACT = frozenset({
    "flake.nix",
    "flake.lock",
})


def _normalize_path(raw_path: str) -> str | None:
    path = raw_path.strip().replace("\\", "/")
    if not path or path.startswith("/") or ".." in Path(path).parts:
        return None
    return path


def is_docs_only_path(raw_path: str) -> bool:
    """Return True only for paths verified outside Rust/packaging CI."""
    path = _normalize_path(raw_path)
    if path is None:
        return False
    if path in DOCS_ONLY_EXACT:
        return True
    return any(path.startswith(prefix) for prefix in DOCS_ONLY_PREFIXES)


def is_packaging_path(raw_path: str) -> bool:
    """Return True for paths that affect native archive packaging or installers."""
    path = _normalize_path(raw_path)
    if path is None:
        return True
    if path in PACKAGING_EXACT:
        return True
    return any(path.startswith(prefix) for prefix in PACKAGING_PREFIXES)


def is_nix_only_path(raw_path: str) -> bool:
    """Return True for Nix flake files that only the `nix` job checks."""
    path = _normalize_path(raw_path)
    if path is None:
        return False
    if path in NIX_ONLY_EXACT:
        return True
    return any(path.startswith(prefix) for prefix in NIX_ONLY_PREFIXES)


def is_nix_lint_path(raw_path: str) -> bool:
    """Return True for Nix flake files checked by nixfmt, deadnix, and statix."""
    path = _normalize_path(raw_path)
    if path is None:
        return True
    if path in NIX_LINT_EXACT:
        return True
    return any(path.startswith(prefix) for prefix in NIX_ONLY_PREFIXES)


def is_nix_path(raw_path: str) -> bool:
    """Return True for paths that can break the Nix flake build."""
    path = _normalize_path(raw_path)
    if path is None:
        return True
    if is_nix_only_path(path) or path in NIX_INPUT_EXACT:
        return True
    return path.startswith("crates/") and path.endswith("/Cargo.toml")


def is_nix_macos_path(raw_path: str) -> bool:
    """Return True for paths that trigger the macOS Nix build on pull requests."""
    path = _normalize_path(raw_path)
    if path is None:
        return True
    return is_nix_only_path(path) or path in NIX_MACOS_INPUT_EXACT


def needs_code_ci(changed_paths: Iterable[str]) -> bool:
    """Return True unless every changed path is a verified docs/governance or Nix-only path."""
    paths = [p.strip() for p in changed_paths if p.strip()]
    if not paths:
        # Fail safe when no file list is available (for example non-PR triggers).
        return True
    return any(not (is_docs_only_path(p) or is_nix_only_path(p)) for p in paths)


def needs_nix_ci(changed_paths: Iterable[str]) -> bool:
    """Return True when any changed path touches the flake or the files it builds from."""
    paths = [p.strip() for p in changed_paths if p.strip()]
    if not paths:
        return True
    return any(is_nix_path(p) for p in paths)


def needs_nix_macos_ci(changed_paths: Iterable[str]) -> bool:
    """Return True when any changed path touches flake files or macOS packaging inputs."""
    paths = [p.strip() for p in changed_paths if p.strip()]
    if not paths:
        return True
    return any(is_nix_macos_path(p) for p in paths)


def needs_nix_lint(changed_paths: Iterable[str]) -> bool:
    """Return True when any changed path touches flake.nix, flake.lock, or nix/."""
    paths = [p.strip() for p in changed_paths if p.strip()]
    if not paths:
        return True
    return any(is_nix_lint_path(p) for p in paths)


def needs_packaging_ci(changed_paths: Iterable[str]) -> bool:
    """Return True when any changed path touches packaging or binary manifests."""
    paths = [p.strip() for p in changed_paths if p.strip()]
    if not paths:
        return True
    return any(is_packaging_path(p) for p in paths)


def git_changed_paths(base_sha: str, head_sha: str, *, event: str = "pull_request") -> list[str]:
    diff_range = f"{base_sha}...{head_sha}" if event == "pull_request" else f"{base_sha}..{head_sha}"
    proc = subprocess.run(
        ["git", "diff", "--name-only", diff_range],
        check=True,
        capture_output=True,
        text=True,
    )
    return [line.strip() for line in proc.stdout.splitlines() if line.strip()]


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--event", default=os.environ.get("GITHUB_EVENT_NAME", "push"))
    parser.add_argument("--base-sha", default=os.environ.get("PR_BASE_SHA"))
    parser.add_argument("--head-sha", default=os.environ.get("PR_HEAD_SHA"))
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[2])
    args = parser.parse_args(argv)

    from check_feature_matrix import needs_feature_matrix_check
    from ci_affected import compute_cargo_scope, has_library_targets

    cargo_scope_args = "--workspace"
    has_lib_targets = True
    feature_matrix_changed = True
    if (
        args.event not in ("pull_request", "push")
        or not args.base_sha
        or not args.head_sha
        or args.base_sha == ZERO_SHA
    ):
        changed = True
        packaging_changed = True
        nix_changed = True
        nix_macos_changed = True
        nix_lint_changed = True
        feature_matrix_changed = True
    else:
        try:
            paths = git_changed_paths(args.base_sha, args.head_sha, event=args.event)
            changed = needs_code_ci(paths)
            packaging_changed = needs_packaging_ci(paths)
            nix_changed = needs_nix_ci(paths)
            nix_macos_changed = needs_nix_macos_ci(paths)
            nix_lint_changed = needs_nix_lint(paths)
            feature_matrix_changed = needs_feature_matrix_check(paths)
            if changed:
                cargo_scope_args, affected = compute_cargo_scope(
                    args.root.resolve(),
                    paths,
                    event=args.event,
                )
                has_lib_targets = (
                    True
                    if cargo_scope_args == "--workspace"
                    else has_library_targets(args.root.resolve(), affected)
                )
        except subprocess.CalledProcessError as exc:
            print(
                f"warning: git diff failed ({exc}); defaulting to code_changed=true",
                file=sys.stderr,
            )
            changed = True
            packaging_changed = True
            nix_changed = True
            nix_macos_changed = True
            nix_lint_changed = True
            feature_matrix_changed = True
            cargo_scope_args = "--workspace"
            has_lib_targets = True

    code_val = "true" if changed else "false"
    pkg_val = "true" if packaging_changed else "false"
    lib_val = "true" if has_lib_targets else "false"
    nix_val = "true" if nix_changed else "false"
    nix_macos_val = "true" if nix_macos_changed else "false"
    nix_lint_val = "true" if nix_lint_changed else "false"
    feat_val = "true" if feature_matrix_changed else "false"
    print(f"code_changed={code_val}")
    print(f"packaging_changed={pkg_val}")
    print(f"cargo_scope_args={cargo_scope_args}")
    print(f"has_lib_targets={lib_val}")
    print(f"nix_changed={nix_val}")
    print(f"nix_macos_changed={nix_macos_val}")
    print(f"nix_lint_changed={nix_lint_val}")
    print(f"feature_matrix_changed={feat_val}")
    github_output = os.environ.get("GITHUB_OUTPUT")
    if github_output:
        with open(github_output, "a", encoding="utf-8") as fh:
            fh.write(f"code_changed={code_val}\n")
            fh.write(f"packaging_changed={pkg_val}\n")
            fh.write(f"cargo_scope_args={cargo_scope_args}\n")
            fh.write(f"has_lib_targets={lib_val}\n")
            fh.write(f"nix_changed={nix_val}\n")
            fh.write(f"nix_macos_changed={nix_macos_val}\n")
            fh.write(f"nix_lint_changed={nix_lint_val}\n")
            fh.write(f"feature_matrix_changed={feat_val}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
