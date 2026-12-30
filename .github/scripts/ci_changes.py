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
import re
import subprocess
import sys
import tomllib

ZERO_SHA = "0" * 40
SEMVER_VERSION_LINE_RE = re.compile(
    r'^version\s*=\s*"(\d+\.\d+\.\d+(?:[-+][A-Za-z0-9.-]+)?)"$'
)

VERSION_BUMP_ALLOWED_EXACT = frozenset({
    "Cargo.toml",
    "Cargo.lock",
    "packaging/linux/app.irori.Irori.metainfo.xml",
    "packaging/cachyos/PKGBUILD",
    "packaging/nobara-fedora/irori.spec",
    "packaging/DISTRIBUTION_CHECKLIST.md",
    "CHANGELOG.md",
})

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
    ".github/workflows/publish.yml",
    "scripts/build_deals_feed.py",
    "scripts/test_build_deals_feed.py",
    "scripts/build_engine_catalog.py",
    "scripts/test_build_engine_catalog.py",
    "scripts/prepare_release.py",
    "scripts/test_prepare_release.py",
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
    "scripts/build_aria2c.py",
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
})

# Repo files read only by the macOS Nix flake build.
NIX_MACOS_INPUT_EXACT = frozenset({
    "packaging/irori.icns",
    "packaging/macos_plist.py",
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


def git_file_diff(
    base_sha: str,
    head_sha: str,
    rel_path: str,
    *,
    event: str = "pull_request",
) -> str:
    diff_range = f"{base_sha}...{head_sha}" if event == "pull_request" else f"{base_sha}..{head_sha}"
    proc = subprocess.run(
        ["git", "diff", "-U5", diff_range, "--", rel_path],
        check=True,
        capture_output=True,
        text=True,
    )
    return proc.stdout


def git_merge_base(base_sha: str, head_sha: str) -> str:
    proc = subprocess.run(
        ["git", "merge-base", base_sha, head_sha],
        check=True,
        capture_output=True,
        text=True,
    )
    return proc.stdout.strip()


def git_file_content(rev: str, rel_path: str) -> str:
    proc = subprocess.run(
        ["git", "show", f"{rev}:{rel_path}"],
        check=True,
        capture_output=True,
        text=True,
    )
    return proc.stdout


def _parse_version_only_cargo_toml_diff(diff_text: str) -> tuple[str, str] | None:
    """Return `(old_version, new_version)` only when Cargo.toml changes solely `[workspace.package].version`."""
    removed: list[str] = []
    added: list[str] = []
    saw_workspace_package = False
    for line in diff_text.splitlines():
        if line.startswith(("diff --git ", "index ", "--- ", "+++ ")):
            continue
        if line.startswith("@@"):
            if "[workspace.package]" in line:
                saw_workspace_package = True
            continue
        if line.startswith(" "):
            if line[1:].strip() == "[workspace.package]":
                saw_workspace_package = True
            continue
        if line.startswith("-"):
            removed.append(line[1:].strip())
        elif line.startswith("+"):
            added.append(line[1:].strip())
    if not saw_workspace_package or len(removed) != 1 or len(added) != 1:
        return None
    old_match = SEMVER_VERSION_LINE_RE.match(removed[0])
    new_match = SEMVER_VERSION_LINE_RE.match(added[0])
    if not old_match or not new_match:
        return None
    old_ver, new_ver = old_match.group(1), new_match.group(1)
    if old_ver == new_ver:
        return None
    return old_ver, new_ver


def _is_version_only_cargo_toml_diff(diff_text: str) -> bool:
    """Return True only when Cargo.toml changes solely `[workspace.package].version`."""
    return _parse_version_only_cargo_toml_diff(diff_text) is not None


def _is_version_only_cargo_lock_diff(diff_text: str) -> bool:
    """Return True only when Cargo.lock diff lines change solely package `version = "..."` entries."""
    removed: list[str] = []
    added: list[str] = []
    for line in diff_text.splitlines():
        if line.startswith(("diff --git ", "index ", "--- ", "+++ ", "@@", " ")):
            continue
        if line.startswith("-"):
            removed.append(line[1:].strip())
        elif line.startswith("+"):
            added.append(line[1:].strip())
    if not removed or len(removed) != len(added):
        return False
    return all(SEMVER_VERSION_LINE_RE.match(item) for item in (*removed, *added))


def _canonical_lock_pkg(pkg: dict) -> tuple:
    deps = tuple(sorted(str(d) for d in (pkg.get("dependencies") or ())))
    extra = tuple(
        sorted(
            (k, repr(v))
            for k, v in pkg.items()
            if k not in ("name", "version", "source", "checksum", "dependencies")
        )
    )
    return (
        str(pkg.get("name", "")),
        str(pkg.get("version", "")),
        str(pkg.get("source", "")),
        str(pkg.get("checksum", "")),
        deps,
        extra,
    )


def _is_version_only_cargo_lock_change(
    base_lock_text: str,
    head_lock_text: str,
    old_version: str,
    new_version: str,
) -> bool:
    """Verify structurally via tomllib that Cargo.lock changes only workspace member versions."""
    try:
        base_data = tomllib.loads(base_lock_text)
        head_data = tomllib.loads(head_lock_text)
    except tomllib.TOMLDecodeError:
        return False
    base_pkgs = base_data.get("package")
    head_pkgs = head_data.get("package")
    if not isinstance(base_pkgs, list) or not isinstance(head_pkgs, list):
        return False

    base_ext = sorted(_canonical_lock_pkg(p) for p in base_pkgs if p.get("source") is not None)
    head_ext = sorted(_canonical_lock_pkg(p) for p in head_pkgs if p.get("source") is not None)
    if base_ext != head_ext:
        return False

    base_local: dict[str, dict] = {}
    for pkg in base_pkgs:
        if pkg.get("source") is None:
            name = str(pkg.get("name", ""))
            if not name or name in base_local:
                return False
            base_local[name] = pkg

    head_local: dict[str, dict] = {}
    for pkg in head_pkgs:
        if pkg.get("source") is None:
            name = str(pkg.get("name", ""))
            if not name or name in head_local:
                return False
            head_local[name] = pkg

    if set(base_local) != set(head_local):
        return False

    changed_count = 0
    for name, b_pkg in base_local.items():
        h_pkg = head_local[name]
        b_copy = {k: v for k, v in b_pkg.items() if k != "version"}
        h_copy = {k: v for k, v in h_pkg.items() if k != "version"}
        if b_copy != h_copy:
            return False
        b_ver = str(b_pkg.get("version", ""))
        h_ver = str(h_pkg.get("version", ""))
        if b_ver != h_ver:
            if b_ver != old_version or h_ver != new_version:
                return False
            changed_count += 1
    return changed_count > 0


def _is_version_only_pkgbuild_diff(diff_text: str, new_version: str) -> bool:
    """Return True only when packaging/cachyos/PKGBUILD changes pkgver, pkgrel=1, or sha256sums."""
    removed: list[str] = []
    added: list[str] = []
    for line in diff_text.splitlines():
        if line.startswith(("diff --git ", "index ", "--- ", "+++ ", "@@", " ")):
            continue
        if line.startswith("-"):
            removed.append(line[1:].strip())
        elif line.startswith("+"):
            added.append(line[1:].strip())
    if not removed or not added:
        return False
    allowed_prefixes = ("pkgver=", "pkgrel=", "sha256sums=")
    if not all(item.startswith(allowed_prefixes) for item in (*removed, *added)):
        return False
    if f"pkgver={new_version}" not in added:
        return False
    for item in added:
        if item.startswith("pkgrel=") and item != "pkgrel=1":
            return False
    return True


def _is_version_only_rpm_spec_diff(diff_text: str, new_version: str) -> bool:
    """Return True only when packaging/nobara-fedora/irori.spec updates Version/Release and appends %changelog."""
    version_re = re.compile(rf"^Version:\s+{re.escape(new_version)}$")
    release_re = re.compile(r"^Release:\s+1%\{\?dist\}$")
    in_changelog = False
    saw_new_version = False
    saw_any_change = False
    for line in diff_text.splitlines():
        if line.startswith(("diff --git ", "index ", "--- ", "+++ ")):
            continue
        if line.startswith("@@"):
            in_changelog = "%changelog" in line
            continue
        if line.startswith(" "):
            if line[1:].strip() == "%changelog":
                in_changelog = True
            continue
        if line.startswith("-"):
            saw_any_change = True
            if in_changelog:
                return False
            body = line[1:].strip()
            if not (body.startswith("Version:") or body.startswith("Release:")):
                return False
        elif line.startswith("+"):
            saw_any_change = True
            body = line[1:].strip()
            if in_changelog:
                if body and not (body.startswith("* ") or body.startswith("- ")):
                    return False
                continue
            if version_re.match(body):
                saw_new_version = True
            elif release_re.match(body):
                continue
            else:
                return False
    return saw_any_change and saw_new_version


def is_version_bump_only_diff(
    base_sha: str,
    head_sha: str,
    changed_paths: Iterable[str],
    *,
    event: str = "pull_request",
) -> bool:
    """Return True for pull_request or push diffs that only bump the workspace version and release metadata."""
    if event not in ("pull_request", "push"):
        return False
    norm_paths: list[str] = []
    for raw in changed_paths:
        norm = _normalize_path(raw)
        if norm is None:
            return False
        norm_paths.append(norm)
    if "Cargo.toml" not in norm_paths:
        return False
    if any(p not in VERSION_BUMP_ALLOWED_EXACT and not is_docs_only_path(p) for p in norm_paths):
        return False
    try:
        cargo_toml_diff = git_file_diff(base_sha, head_sha, "Cargo.toml", event=event)
        versions = _parse_version_only_cargo_toml_diff(cargo_toml_diff)
        if versions is None:
            return False
        old_version, new_version = versions
        if "Cargo.lock" in norm_paths:
            lock_base_rev = git_merge_base(base_sha, head_sha) if event == "pull_request" else base_sha
            base_lock = git_file_content(lock_base_rev, "Cargo.lock")
            head_lock = git_file_content(head_sha, "Cargo.lock")
            if not _is_version_only_cargo_lock_change(base_lock, head_lock, old_version, new_version):
                return False
        if "packaging/cachyos/PKGBUILD" in norm_paths:
            pkgbuild_diff = git_file_diff(base_sha, head_sha, "packaging/cachyos/PKGBUILD", event=event)
            if not _is_version_only_pkgbuild_diff(pkgbuild_diff, new_version):
                return False
        if "packaging/nobara-fedora/irori.spec" in norm_paths:
            spec_diff = git_file_diff(base_sha, head_sha, "packaging/nobara-fedora/irori.spec", event=event)
            if not _is_version_only_rpm_spec_diff(spec_diff, new_version):
                return False
    except subprocess.CalledProcessError:
        return False
    return True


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
    version_bump_only = False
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
            version_bump_only = is_version_bump_only_diff(
                args.base_sha,
                args.head_sha,
                paths,
                event=args.event,
            )
            if version_bump_only:
                changed = True
                packaging_changed = False
                nix_changed = True
                nix_macos_changed = False
                nix_lint_changed = False
                feature_matrix_changed = False
                cargo_scope_args = "--workspace"
                has_lib_targets = True
            else:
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
            version_bump_only = False
            cargo_scope_args = "--workspace"
            has_lib_targets = True

    code_val = "true" if changed else "false"
    pkg_val = "true" if packaging_changed else "false"
    lib_val = "true" if has_lib_targets else "false"
    nix_val = "true" if nix_changed else "false"
    nix_macos_val = "true" if nix_macos_changed else "false"
    nix_lint_val = "true" if nix_lint_changed else "false"
    feat_val = "true" if feature_matrix_changed else "false"
    bump_val = "true" if version_bump_only else "false"
    print(f"code_changed={code_val}")
    print(f"packaging_changed={pkg_val}")
    print(f"cargo_scope_args={cargo_scope_args}")
    print(f"has_lib_targets={lib_val}")
    print(f"nix_changed={nix_val}")
    print(f"nix_macos_changed={nix_macos_val}")
    print(f"nix_lint_changed={nix_lint_val}")
    print(f"feature_matrix_changed={feat_val}")
    print(f"version_bump_only={bump_val}")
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
            fh.write(f"version_bump_only={bump_val}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
