#!/usr/bin/env python3
"""Build and cache pinned aria2c 1.37.0 (opt-in BitTorrent engine) for Linux and macOS.

Shared between `.github/workflows/release.yml` (AppImage + macOS bundle) and
`.github/workflows/ci.yml` (daily scheduled cache warming on `refs/heads/main`)
so release tags always inherit a warm `~1 MiB` binary cache without duplicating
shell build logic.
"""

from __future__ import annotations

import argparse
import hashlib
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile

ARIA2_VERSION = "1.37.0"
ARIA2_URL = f"https://github.com/aria2/aria2/releases/download/release-{ARIA2_VERSION}/aria2-{ARIA2_VERSION}.tar.xz"
ARIA2_SHA256 = "60a420ad7085eb616cb6e2bdf0a7206d68ff3d37fb5a956dc44242eb2f79b66b"


def configure_args(platform_name: str) -> list[str]:
    """Return minimal `./configure` flags for Linux (OpenSSL) or macOS (AppleTLS)."""
    common = [
        "--enable-bittorrent",
        "--disable-metalink",
        "--disable-nls",
        "--without-gnutls",
        "--without-libnettle",
        "--without-libgmp",
        "--without-libgcrypt",
        "--without-libcares",
        "--without-libssh2",
        "--without-sqlite3",
        "--without-libuv",
        "--without-libxml2",
        "--without-libexpat",
        "--with-libz",
    ]
    if platform_name == "darwin":
        return ["--with-appletls", "--without-openssl", *common]
    return ["--with-openssl", *common]


def verify_sha256(path: Path, expected_hex: str) -> None:
    """Verify the SHA-256 digest of `path` matches `expected_hex`."""
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        while chunk := fh.read(65536):
            digest.update(chunk)
    actual = digest.hexdigest()
    if actual != expected_hex:
        raise RuntimeError(
            f"SHA-256 mismatch for {path.name}: expected {expected_hex}, got {actual}"
        )


def _macos_arch_matches(cache_bin: Path) -> bool:
    host_arch = platform.machine()
    proc = subprocess.run(
        ["lipo", "-archs", str(cache_bin)],
        capture_output=True,
        text=True,
        check=False,
    )
    return proc.returncode == 0 and host_arch in proc.stdout.split()


def _verify_aria2_features(cache_bin: Path) -> None:
    out = subprocess.check_output([str(cache_bin), "--version"], text=True)
    for feature in ("BitTorrent", "HTTPS"):
        if feature not in out:
            raise RuntimeError(f"{cache_bin} is missing required feature {feature!r}")


def ensure_aria2c(cache_dir: Path) -> Path:
    """Return an executable, verified `aria2c` in `cache_dir`, building from source on miss."""
    cache_dir = cache_dir.resolve()
    cache_bin = cache_dir / "aria2c"
    is_macos = sys.platform == "darwin"

    if cache_bin.is_file() and os.access(cache_bin, os.X_OK):
        if is_macos and not _macos_arch_matches(cache_bin):
            print(f"Cached aria2c does not match {platform.machine()}; rebuilding")
            cache_bin.unlink()

    if not (cache_bin.is_file() and os.access(cache_bin, os.X_OK)):
        cache_dir.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="irori-aria2-build-") as tmp:
            work = Path(tmp)
            tarball = work / f"aria2-{ARIA2_VERSION}.tar.xz"
            subprocess.run(["curl", "-fsSLo", str(tarball), ARIA2_URL], check=True)
            verify_sha256(tarball, ARIA2_SHA256)
            subprocess.run(["tar", "-xf", str(tarball), "-C", str(work)], check=True)
            src_dir = work / f"aria2-{ARIA2_VERSION}"

            env = dict(os.environ)
            if is_macos:
                env["PKG_CONFIG"] = "/usr/bin/false"
                env["CFLAGS"] = "-O2 -mmacosx-version-min=12.0"
                env["CXXFLAGS"] = "-O2 -mmacosx-version-min=12.0"

            subprocess.run(
                ["./configure", *configure_args("darwin" if is_macos else "linux")],
                cwd=src_dir,
                env=env,
                check=True,
            )
            jobs = str(os.cpu_count() or 2)
            subprocess.run(["make", f"-j{jobs}"], cwd=src_dir, env=env, check=True)
            built = src_dir / "src" / "aria2c"
            subprocess.run(["strip", str(built)], check=True)

            staged = cache_dir / f".aria2c.{os.getpid()}.tmp"
            shutil.copy2(built, staged)
            staged.chmod(0o755)
            staged.replace(cache_bin)

    _verify_aria2_features(cache_bin)
    return cache_bin


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--cache-dir",
        type=Path,
        default=Path.home() / ".cache" / "irori-aria2c" / ARIA2_VERSION,
        help="Directory holding the cached aria2c binary",
    )
    parser.add_argument(
        "--github-env",
        type=Path,
        default=Path(os.environ["GITHUB_ENV"]) if os.environ.get("GITHUB_ENV") else None,
        help="Optional GITHUB_ENV file to append IRORI_ARIA2_BIN=...",
    )
    args = parser.parse_args(argv)

    cache_bin = ensure_aria2c(args.cache_dir)
    if args.github_env is not None:
        with args.github_env.open("a", encoding="utf-8") as fh:
            fh.write(f"IRORI_ARIA2_BIN={cache_bin}\n")
    print(f"aria2c ready: {cache_bin}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
