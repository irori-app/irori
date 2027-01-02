#!/usr/bin/env python3
"""Deterministic Rust CI cache key generator and target-dir pruner.

Replaces ``Swatinem/rust-cache`` in ``.github/workflows/ci.yml`` so vendored
``[patch.crates-io]`` path crates listed under ``[workspace].exclude``
(``crates/gpui-pre*``, ``crates/gilrs*``, ``crates/comet``, ``crates/zed-xim``,
``crates/xim-ctext``) are both hashed into the cache key and preserved in
``target/ci`` alongside external ``crates.io`` dependencies, while active
workspace members (``irori-*``), test executables, and rustdoc HTML are always
pruned before saving on ``main``.
"""

from __future__ import annotations

import argparse
from collections.abc import Iterable
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tomllib

CACHE_VERSION = "ci-rust-deps-v6"
ENV_HASH_LEN = 8
DEPS_HASH_LEN = 12
VENDORED_MTIME_BASE_SEC = 1_577_836_800  # 2020-01-01T00:00:00Z
VENDORED_MTIME_SPAN_SEC = 100_000_000    # [2020-01-01, 2023-03-03)

SKIP_VENDORED_EXCLUDES = frozenset({"fuzz"})
SKIP_WALK_DIRS = frozenset({".git", "target", "__pycache__"})
SKIP_WALK_FILES = frozenset({".DS_Store"})

LIB_TARGET_KINDS = frozenset({"lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"})
PROC_MACRO_OR_DYLIB_KINDS = frozenset({"proc-macro", "dylib", "cdylib"})
BUILD_AND_FP_KINDS = LIB_TARGET_KINDS | frozenset({"custom-build"})

KEEP_PROFILE_TOP_ENTRIES = frozenset({"deps", "build", ".fingerprint", "CACHEDIR.TAG"})
ALLOWED_LIB_EXTENSIONS = (".rlib", ".rmeta", ".so", ".dylib", ".a", ".lib")
ALLOWED_PROC_MACRO_EXTENSIONS = (
    ".dll",
    ".dll.lib",
    ".dll.exp",
    ".pdb",
    ".so",
    ".dylib",
    ".dSYM",
)


def _normalize_runner_os(env: dict[str, str]) -> str:
    raw = env.get("RUNNER_OS") or platform.system()
    low = raw.strip().lower()
    if low in ("darwin", "macos"):
        return "macOS"
    if low.startswith("win"):
        return "Windows"
    if low == "linux":
        return "Linux"
    return raw.strip() or "unknown"


def _normalize_runner_arch(env: dict[str, str]) -> str:
    raw = env.get("RUNNER_ARCH") or platform.machine()
    low = raw.strip().lower()
    if low in ("x86_64", "amd64", "x64"):
        return "X64"
    if low in ("aarch64", "arm64"):
        return "ARM64"
    return raw.strip().upper() or "UNKNOWN"


def _rustc_fields() -> dict[str, str]:
    out = subprocess.check_output(
        ["rustc", "-vV"],
        text=True,
        encoding="utf-8",
        stderr=subprocess.DEVNULL,
    )
    fields: dict[str, str] = {}
    for line in out.splitlines():
        if ":" in line:
            k, v = line.split(":", 1)
            fields[k.strip()] = v.strip()
    return fields


def _rustc_identity() -> str:
    fields = _rustc_fields()
    return f"{fields.get('release', '')}|{fields.get('host', '')}|{fields.get('commit-hash', '')}"


def _rustc_host_triple() -> str:
    host = _rustc_fields().get("host", "")
    if not host:
        raise RuntimeError("could not determine host target triple from `rustc -vV`")
    return host


def _env_fingerprint(rustc_id: str, env: dict[str, str]) -> str:
    hasher = hashlib.sha256()
    hasher.update(rustc_id.encode("utf-8"))
    hasher.update(b"\0")
    relevant_keys = sorted(
        k
        for k, v in env.items()
        if v
        and (
            k in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CC", "CXX", "CFLAGS", "CXXFLAGS")
            or (k.startswith("CARGO_TARGET_") and k.endswith("_LINKER"))
        )
    )
    for k in relevant_keys:
        hasher.update(f"{k}={env[k]}\0".encode("utf-8"))
    return hasher.hexdigest()[:ENV_HASH_LEN]


def _canonical_external_lock_packages(lock_text: str) -> list[dict]:
    data = tomllib.loads(lock_text)
    pkgs = data.get("package")
    if not isinstance(pkgs, list):
        return []
    external = []
    for pkg in pkgs:
        if not isinstance(pkg, dict):
            continue
        if pkg.get("source") is None and pkg.get("checksum") is None:
            continue
        external.append(
            {
                "name": str(pkg.get("name", "")),
                "version": str(pkg.get("version", "")),
                "source": str(pkg.get("source", "")),
                "checksum": str(pkg.get("checksum", "")),
                "dependencies": sorted(str(d) for d in (pkg.get("dependencies") or ())),
            }
        )
    external.sort(key=lambda p: (p["name"], p["version"], p["source"], p["checksum"]))
    return external


def _vendored_exclude_dirs(root: Path, root_manifest: dict) -> list[Path]:
    workspace = root_manifest.get("workspace", {})
    raw_excludes = workspace.get("exclude", [])
    dirs: list[Path] = []
    if not isinstance(raw_excludes, list):
        return dirs
    for item in sorted(str(x).strip().rstrip("/") for x in raw_excludes if str(x).strip()):
        if item in SKIP_VENDORED_EXCLUDES:
            continue
        candidate = (root / item).resolve()
        try:
            candidate.relative_to(root.resolve())
        except ValueError:
            continue
        if candidate.is_dir():
            dirs.append(candidate)
    return dirs


def _content_mtime_ns(data: bytes) -> int:
    """Derive a deterministic cross-FS mtime (1 us granularity) from file bytes.

    Using content-derived timestamps in the past ensures identical vendored
    sources checked out on fresh runners keep the exact mtime recorded in
    restored Cargo fingerprints while any 1-byte edit produces a different mtime
    so Cargo always recompiles even after a ``restore-keys`` fallback.
    """
    digest = hashlib.sha256(data).digest()
    sec_offset = int.from_bytes(digest[:4], "big") % VENDORED_MTIME_SPAN_SEC
    usec = int.from_bytes(digest[4:8], "big") % 1_000_000
    return (VENDORED_MTIME_BASE_SEC + sec_offset) * 1_000_000_000 + usec * 1_000


def _hash_tree(
    hasher: hashlib._Hash,
    root: Path,
    subdir: Path,
    *,
    normalize_mtimes: bool = False,
) -> None:
    resolved_root = root.resolve()
    files: list[Path] = []
    for cur_dir, dirnames, filenames in os.walk(subdir):
        dirnames[:] = sorted(d for d in dirnames if d not in SKIP_WALK_DIRS)
        cur_path = Path(cur_dir)
        for fname in sorted(filenames):
            if fname in SKIP_WALK_FILES:
                continue
            fpath = cur_path / fname
            if fpath.is_file():
                files.append(fpath)
    for fpath in files:
        rel = fpath.relative_to(resolved_root).as_posix()
        data = fpath.read_bytes()
        if normalize_mtimes:
            ts_ns = _content_mtime_ns(data)
            os.utime(fpath, ns=(ts_ns, ts_ns))
        hasher.update(rel.encode("utf-8"))
        hasher.update(b"\0")
        hasher.update(data)
        hasher.update(b"\0")


def compute_cache_keys(
    root: Path,
    *,
    env: dict[str, str] | None = None,
    rustc_id: str | None = None,
    normalize_vendored_mtimes: bool = False,
) -> tuple[str, str]:
    """Return ``(key, restore_key)`` for the Rust CI dependency + vendored cache."""
    resolved_root = root.resolve()
    active_env = dict(os.environ) if env is None else dict(env)
    active_rustc = _rustc_identity() if rustc_id is None else rustc_id

    runner_os = _normalize_runner_os(active_env)
    runner_arch = _normalize_runner_arch(active_env)
    env_hash = _env_fingerprint(active_rustc, active_env)

    deps_hasher = hashlib.sha256()

    for rel in (".cargo/config.toml", "rust-toolchain.toml"):
        path = resolved_root / rel
        if path.is_file():
            deps_hasher.update(rel.encode("utf-8"))
            deps_hasher.update(b"\0")
            deps_hasher.update(path.read_bytes())
            deps_hasher.update(b"\0")

    cargo_toml_path = resolved_root / "Cargo.toml"
    root_manifest = tomllib.loads(cargo_toml_path.read_text(encoding="utf-8"))
    workspace_cfg = root_manifest.get("workspace", {})
    manifest_subset = {
        "resolver": workspace_cfg.get("resolver"),
        "exclude": workspace_cfg.get("exclude"),
        "profile": root_manifest.get("profile", {}),
        "patch": root_manifest.get("patch", {}),
    }
    deps_hasher.update(b"Cargo.toml\0")
    deps_hasher.update(
        json.dumps(manifest_subset, sort_keys=True, separators=(",", ":")).encode("utf-8")
    )
    deps_hasher.update(b"\0")

    cargo_lock_path = resolved_root / "Cargo.lock"
    if cargo_lock_path.is_file():
        external_pkgs = _canonical_external_lock_packages(
            cargo_lock_path.read_text(encoding="utf-8")
        )
        deps_hasher.update(b"Cargo.lock\0")
        deps_hasher.update(
            json.dumps(external_pkgs, sort_keys=True, separators=(",", ":")).encode("utf-8")
        )
        deps_hasher.update(b"\0")

    for vendored_dir in _vendored_exclude_dirs(resolved_root, root_manifest):
        _hash_tree(
            deps_hasher,
            resolved_root,
            vendored_dir,
            normalize_mtimes=normalize_vendored_mtimes,
        )

    deps_hash = deps_hasher.hexdigest()[:DEPS_HASH_LEN]
    restore_key = f"{CACHE_VERSION}-{runner_os}-{runner_arch}-{env_hash}-"
    key = f"{restore_key}{deps_hash}"
    return key, restore_key


def load_kept_packages(
    root: Path,
    *,
    host_triple: str | None = None,
    drop_vendored: bool = False,
) -> list[dict]:
    """Return metadata for every non-workspace package (external + vendored exclude).

    When ``drop_vendored`` is True, local path-patched crates (``source is None``)
    and any external packages that transitively depend on them are omitted so a
    ``restore-keys`` fallback always recompiles modified vendored crates instead
    of linking stale cached ``.rlib``s.
    """
    clean_env = dict(os.environ)
    clean_env.pop("CARGO_ENCODED_RUSTFLAGS", None)
    clean_env.pop("RUSTFLAGS", None)

    active_host = _rustc_host_triple() if host_triple is None else host_triple

    ws_meta = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--locked", "--offline", "--no-deps", "--format-version", "1"],
            cwd=root,
            env=clean_env,
            text=True,
            encoding="utf-8",
        )
    )
    active_ids = set(ws_meta.get("workspace_members") or ())

    full_meta = json.loads(
        subprocess.check_output(
            [
                "cargo",
                "metadata",
                "--locked",
                "--offline",
                "--filter-platform",
                active_host,
                "--format-version",
                "1",
            ],
            cwd=root,
            env=clean_env,
            text=True,
            encoding="utf-8",
        )
    )
    packages = [
        pkg
        for pkg in (full_meta.get("packages") or ())
        if isinstance(pkg, dict) and pkg.get("id") not in active_ids
    ]
    if not drop_vendored:
        return packages

    tainted: set[str] = {
        str(pkg["id"])
        for pkg in packages
        if pkg.get("id") and pkg.get("source") is None
    }
    rev_deps: dict[str, set[str]] = {}
    for node in (full_meta.get("resolve") or {}).get("nodes") or ():
        if not isinstance(node, dict):
            continue
        node_id = node.get("id")
        if not isinstance(node_id, str):
            continue
        for dep in node.get("dependencies") or ():
            if isinstance(dep, str):
                rev_deps.setdefault(dep, set()).add(node_id)
    stack = list(tainted)
    while stack:
        cur = stack.pop()
        for dependent in rev_deps.get(cur, ()):
            if dependent not in tainted:
                tainted.add(dependent)
                stack.append(dependent)
    return [pkg for pkg in packages if str(pkg.get("id", "")) not in tainted]


def _entry_size(path: Path) -> int:
    try:
        if path.is_symlink() or path.is_file():
            return path.lstat().st_size
        total = 0
        for cur_dir, _dirs, files in os.walk(path):
            cur = Path(cur_dir)
            for fname in files:
                try:
                    total += (cur / fname).lstat().st_size
                except OSError:
                    pass
        return total
    except OSError:
        return 0


def _remove_path(path: Path) -> int:
    size = _entry_size(path)
    try:
        if path.is_symlink() or path.is_file():
            path.unlink()
        elif path.is_dir():
            shutil.rmtree(path)
    except OSError:
        pass
    return size


def _split_cargo_hash_entry(name: str) -> tuple[str, str]:
    """Split ``<prefix>-<hash><ext>`` into ``(<prefix>, <ext>)``."""
    idx = name.rfind("-")
    if idx == -1:
        return name, ""
    prefix = name[:idx]
    tail = name[idx + 1 :]
    dot = tail.find(".")
    ext = tail[dot:] if dot != -1 else ""
    return prefix, ext


def _build_allowlists(
    kept_packages: Iterable[dict],
) -> tuple[set[str], set[str], set[str], set[str], set[str], set[str]]:
    keep_build_fp: set[str] = set()
    keep_lib_stems: set[str] = set()
    keep_proc_macro_stems: set[str] = set()
    keep_d_stems: set[str] = set()
    keep_crates: set[str] = set()
    keep_sys_src: set[str] = set()

    for pkg in kept_packages:
        pkg_name = str(pkg.get("name", ""))
        pkg_ver = str(pkg.get("version", ""))
        if not pkg_name:
            continue
        keep_build_fp.add(pkg_name)
        keep_build_fp.add(pkg_name.replace("-", "_"))
        if pkg_ver:
            keep_crates.add(f"{pkg_name}-{pkg_ver}.crate")
            if pkg_name.endswith("-sys") or pkg.get("links"):
                keep_sys_src.add(f"{pkg_name}-{pkg_ver}")

        for target in pkg.get("targets") or ():
            if not isinstance(target, dict):
                continue
            kinds = set(target.get("kind") or ())
            t_name = str(target.get("name", ""))
            if not t_name:
                continue
            snake = t_name.replace("-", "_")
            if kinds & BUILD_AND_FP_KINDS:
                keep_build_fp.add(t_name)
                keep_build_fp.add(snake)
            if kinds & LIB_TARGET_KINDS:
                keep_lib_stems.add(f"lib{snake}")
                keep_d_stems.add(snake)
                keep_d_stems.add(f"lib{snake}")
            if kinds & PROC_MACRO_OR_DYLIB_KINDS:
                keep_proc_macro_stems.add(snake)
                keep_proc_macro_stems.add(f"lib{snake}")

    return (
        keep_build_fp,
        keep_lib_stems,
        keep_proc_macro_stems,
        keep_d_stems,
        keep_crates,
        keep_sys_src,
    )


def _should_keep_dep_entry(
    entry: Path,
    keep_build_fp: set[str],
    keep_lib_stems: set[str],
    keep_proc_macro_stems: set[str],
    keep_d_stems: set[str],
) -> bool:
    name = entry.name
    if entry.is_dir():
        if name.endswith(".dSYM"):
            prefix, _ = _split_cargo_hash_entry(name)
            return prefix in keep_proc_macro_stems
        return name in keep_build_fp

    prefix, ext = _split_cargo_hash_entry(name)
    if ext == "" or ext.lower() == ".exe":
        # Never cache extensionless Unix executables or Windows `.exe` test/bin targets.
        return False
    if ext == ".d":
        return prefix in keep_d_stems
    if ext in ALLOWED_LIB_EXTENSIONS and prefix in keep_lib_stems:
        return True
    if ext in ALLOWED_PROC_MACRO_EXTENSIONS and prefix in keep_proc_macro_stems:
        return True
    return False


def clean_target_profile(target_profile_dir: Path, kept_packages: Iterable[dict]) -> dict[str, int]:
    """Prune workspace crates, test executables, and doc HTML from a Cargo profile dir."""
    stats = {"kept_entries": 0, "removed_entries": 0, "removed_bytes": 0}
    if not target_profile_dir.is_dir():
        return stats

    (
        keep_build_fp,
        keep_lib_stems,
        keep_proc_macro_stems,
        keep_d_stems,
        _keep_crates,
        _keep_sys_src,
    ) = _build_allowlists(kept_packages)

    for entry in sorted(target_profile_dir.iterdir()):
        if entry.name not in KEEP_PROFILE_TOP_ENTRIES:
            stats["removed_bytes"] += _remove_path(entry)
            stats["removed_entries"] += 1

    for sub in ("build", ".fingerprint"):
        sub_dir = target_profile_dir / sub
        if not sub_dir.is_dir():
            continue
        for entry in sorted(sub_dir.iterdir()):
            name = entry.name
            prefix, _ = _split_cargo_hash_entry(name)
            if name in keep_build_fp or prefix in keep_build_fp:
                stats["kept_entries"] += 1
            else:
                stats["removed_bytes"] += _remove_path(entry)
                stats["removed_entries"] += 1

    deps_dir = target_profile_dir / "deps"
    if deps_dir.is_dir():
        for entry in sorted(deps_dir.iterdir()):
            if _should_keep_dep_entry(
                entry,
                keep_build_fp,
                keep_lib_stems,
                keep_proc_macro_stems,
                keep_d_stems,
            ):
                stats["kept_entries"] += 1
            else:
                stats["removed_bytes"] += _remove_path(entry)
                stats["removed_entries"] += 1

    return stats


def clean_cargo_home(cargo_home: Path, kept_packages: Iterable[dict]) -> dict[str, int]:
    """Prune credentials, unused `.crate` archives, and non-`-sys` unpacked sources."""
    stats = {"removed_entries": 0, "removed_bytes": 0}
    if not cargo_home.is_dir():
        return stats

    _a, _b, _c, _d, keep_crates, keep_sys_src = _build_allowlists(kept_packages)

    for cred in ("credentials", "credentials.toml"):
        cred_path = cargo_home / cred
        if cred_path.exists():
            stats["removed_bytes"] += _remove_path(cred_path)
            stats["removed_entries"] += 1

    cache_root = cargo_home / "registry" / "cache"
    if cache_root.is_dir():
        for reg_dir in sorted(cache_root.iterdir()):
            if not reg_dir.is_dir():
                continue
            for entry in sorted(reg_dir.iterdir()):
                if entry.is_file() and entry.name not in keep_crates:
                    stats["removed_bytes"] += _remove_path(entry)
                    stats["removed_entries"] += 1

    src_root = cargo_home / "registry" / "src"
    if src_root.is_dir():
        for reg_dir in sorted(src_root.iterdir()):
            if not reg_dir.is_dir():
                continue
            for entry in sorted(reg_dir.iterdir()):
                if entry.is_dir() and entry.name not in keep_sys_src:
                    stats["removed_bytes"] += _remove_path(entry)
                    stats["removed_entries"] += 1

    return stats


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parents[2],
        help="Repository root directory.",
    )
    sub = parser.add_subparsers(dest="command", required=True)

    key_parser = sub.add_parser("key", help="Compute and emit deterministic CI Rust cache keys.")
    key_parser.add_argument(
        "--normalize-vendored-mtimes",
        action="store_true",
        help="Stamp vendored excluded crate files with content-derived deterministic mtimes for Cargo fingerprint hits.",
    )

    clean_parser = sub.add_parser(
        "clean",
        help="Prune active workspace crates and test executables before saving cache.",
    )
    clean_parser.add_argument(
        "--target-dir",
        type=Path,
        default=Path("target/ci"),
        help="Cargo profile directory to prune (default: target/ci).",
    )
    clean_parser.add_argument(
        "--cargo-home",
        type=Path,
        default=None,
        help="Cargo home directory to clean (default: $CARGO_HOME or ~/.cargo).",
    )

    clean_vendored_parser = sub.add_parser(
        "clean-vendored",
        help="Prune cached vendored crates and their dependents on a cache-key fallback.",
    )
    clean_vendored_parser.add_argument(
        "--target-dir",
        type=Path,
        default=Path("target/ci"),
        help="Cargo profile directory to prune (default: target/ci).",
    )

    args = parser.parse_args(argv)
    root = args.root.resolve()

    if args.command == "key":
        key, restore_key = compute_cache_keys(
            root,
            normalize_vendored_mtimes=args.normalize_vendored_mtimes,
        )
        print(f"key={key}")
        print(f"restore_key={restore_key}")
        github_output = os.environ.get("GITHUB_OUTPUT")
        if github_output:
            with open(github_output, "a", encoding="utf-8") as fh:
                fh.write(f"key={key}\n")
                fh.write(f"restore_key={restore_key}\n")
        return 0

    target_profile = args.target_dir if args.target_dir.is_absolute() else (root / args.target_dir)
    if args.command == "clean-vendored":
        if not target_profile.is_dir():
            print("Skipping vendored cache invalidation (target dir absent).")
            return 0
        kept_packages = load_kept_packages(root, drop_vendored=True)
        t_stats = clean_target_profile(target_profile, kept_packages)
        removed_mib = t_stats["removed_bytes"] / (1024 * 1024)
        print(
            f"Invalidated vendored CI Rust cache ({len(kept_packages)} kept external packages): "
            f"kept {t_stats['kept_entries']} target entries, "
            f"removed {t_stats['removed_entries']} target entries ({removed_mib:.1f} MiB freed)."
        )
        return 0

    kept_packages = load_kept_packages(root)
    cargo_home = (
        args.cargo_home
        if args.cargo_home is not None
        else Path(os.environ.get("CARGO_HOME") or (Path.home() / ".cargo"))
    )

    t_stats = clean_target_profile(target_profile, kept_packages)
    c_stats = clean_cargo_home(cargo_home, kept_packages)
    removed_mib = (t_stats["removed_bytes"] + c_stats["removed_bytes"]) / (1024 * 1024)
    print(
        f"Pruned CI Rust cache ({len(kept_packages)} kept non-workspace packages): "
        f"kept {t_stats['kept_entries']} target entries, "
        f"removed {t_stats['removed_entries']} target entries and "
        f"{c_stats['removed_entries']} registry entries ({removed_mib:.1f} MiB freed)."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
