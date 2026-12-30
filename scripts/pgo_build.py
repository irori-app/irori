#!/usr/bin/env python3
"""Three-stage Linux LLVM PGO + lld startup `.text` build helper for Irori.

Runs:
1. Instrumented release build of `irori` into a separate target dir
   (`target-pgo-gen`, using matching `fat` LTO by default and temporal
   profiling `-pgo-temporal-instrumentation` so 1-call startup functions are
   captured).
2. Deterministic offline training via `scripts/pgo_train.py` -> `merged.profdata`,
   immediately freeing `target-pgo-gen` before stage 3 unless `--keep-gen` is set.
3. Final release build of `irori` with `-C profile-use=...`,
   `-C force-unwind-tables=no`, bundled `rust-lld`, `--icf=safe`,
   `packaging/linux/discard-eh-frame.ld` (drops sysroot-LTO `.eh_frame` on
   stripped `panic = "abort"` Linux release builds), `--irpgo-profile`,
   `--bp-startup-sort=function`, `--call-graph-profile-sort=cdsort`, and (when
   host glibc >= 2.36 or `--dt-relr` is requested)
   `-Wl,-z,pack-relative-relocs` (`DT_RELR`).
"""

from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EH_FRAME_LINKER_SCRIPT = ROOT / "packaging" / "linux" / "discard-eh-frame.ld"
SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import pgo_train  # noqa: E402


def detect_host_glibc() -> tuple[int, int] | None:
    """Return `(major, minor)` of the host glibc from `ldd --version`, or None."""
    try:
        out = subprocess.check_output(
            ["ldd", "--version"], text=True, stderr=subprocess.STDOUT
        )
    except (OSError, subprocess.SubprocessError):
        return None
    first = out.splitlines()[0] if out else ""
    if "glibc" not in first.lower() and "gnu libc" not in first.lower():
        return None
    match = re.search(r"(\d+)\.(\d+)\s*$", first.strip())
    if not match:
        return None
    return int(match.group(1)), int(match.group(2))


def glibc_supports_dt_relr(version: tuple[int, int] | None) -> bool:
    """Return True when glibc supports `DT_RELR` (`>= 2.36`)."""
    return version is not None and version >= (2, 36)


def encode_rustflags(flags: list[str]) -> str:
    """Encode rustc arguments for `CARGO_ENCODED_RUSTFLAGS` (0x1f-separated)."""
    return "\x1f".join(flags)


def build_stage1_flags(profraw_dir: Path, lld_args: list[str]) -> list[str]:
    """Return rustc flags for stage-1 temporal PGO instrumentation."""
    return [
        "-C",
        f"profile-generate={profraw_dir}",
        "-C",
        "llvm-args=-pgo-temporal-instrumentation",
        *lld_args,
    ]


def build_stage3_flags(
    profdata: Path,
    lld_args: list[str],
    *,
    use_dt_relr: bool,
    eh_frame_script: Path = EH_FRAME_LINKER_SCRIPT,
) -> list[str]:
    """Return rustc flags for stage-3 PGO-optimized + lld startup-sorted release build."""
    flags = [
        "-C",
        f"profile-use={profdata}",
        "-C",
        "force-unwind-tables=no",
        *lld_args,
        "-C",
        "link-arg=-Wl,--icf=safe",
        "-C",
        f"link-arg=-Wl,-T,{eh_frame_script}",
        "-C",
        f"link-arg=-Wl,--irpgo-profile={profdata}",
        "-C",
        "link-arg=-Wl,--bp-startup-sort=function",
        "-C",
        "link-arg=-Wl,--call-graph-profile-sort=cdsort",
    ]
    if use_dt_relr:
        flags.extend(["-C", "link-arg=-Wl,-z,pack-relative-relocs"])
    return flags


def resolve_lld_link_args(shim_dir: Path) -> list[str]:
    """Return rustc `-C link-arg=...` flags selecting `ld.lld`.

    Prefers rustc's bundled `rust-lld` (version-matched to rustc's LLVM so
    `--bp-startup-sort=function`, `--irpgo-profile`, and `--call-graph-profile-sort=cdsort`
    are consistently supported even on older distros like Ubuntu 22.04), falling
    back to system `ld.lld` if bundled `rust-lld` is unavailable.
    """
    try:
        sysroot = subprocess.check_output(
            ["rustc", "--print", "sysroot"], text=True, stderr=subprocess.DEVNULL
        ).strip()
        host_info = subprocess.check_output(
            ["rustc", "-vV"], text=True, stderr=subprocess.DEVNULL
        )
        host = next(
            (
                line.split(":", 1)[1].strip()
                for line in host_info.splitlines()
                if line.startswith("host:")
            ),
            "",
        )
        if sysroot and host:
            base = Path(sysroot) / "lib" / "rustlib" / host / "bin"
            gcc_ld = base / "gcc-ld"
            if (gcc_ld / "ld.lld").is_file():
                return ["-C", f"link-arg=-B{gcc_ld}", "-C", "link-arg=-fuse-ld=lld"]
            rust_lld = base / "rust-lld"
            if rust_lld.is_file():
                shim_dir.mkdir(parents=True, exist_ok=True)
                link = shim_dir / "ld.lld"
                if link.exists() or link.is_symlink():
                    link.unlink()
                link.symlink_to(rust_lld)
                return ["-C", f"link-arg=-B{shim_dir}", "-C", "link-arg=-fuse-ld=lld"]
    except (OSError, subprocess.SubprocessError):
        pass

    if shutil.which("ld.lld"):
        return ["-C", "link-arg=-fuse-ld=lld"]

    raise FileNotFoundError("neither rustc's bundled rust-lld nor system ld.lld was found")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Build a PGO-optimized Linux release `irori` binary."
    )
    parser.add_argument(
        "--target-dir",
        type=Path,
        default=ROOT / "target",
        help="Target directory for the final PGO-optimized release build (default: target).",
    )
    parser.add_argument(
        "--gen-target-dir",
        type=Path,
        default=ROOT / "target-pgo-gen",
        help="Separate target directory for the stage-1 instrumented build.",
    )
    parser.add_argument(
        "--games",
        type=int,
        default=300,
        help="Synthetic game count for offline PGO training (default: 300).",
    )
    parser.add_argument(
        "--settle",
        type=float,
        default=5.0,
        help="Settle seconds per PGO training phase (default: 5.0).",
    )
    parser.add_argument(
        "--gen-lto",
        default="fat",
        choices=("thin", "fat", "off"),
        help="LTO mode for stage-1 instrumented build (default: fat for 100%% CGU symbol match).",
    )
    parser.add_argument(
        "--dt-relr",
        dest="dt_relr",
        action="store_true",
        default=None,
        help="Force-enable -Wl,-z,pack-relative-relocs (DT_RELR, requires glibc >= 2.36).",
    )
    parser.add_argument(
        "--no-dt-relr",
        dest="dt_relr",
        action="store_false",
        help="Disable DT_RELR (keep glibc 2.35 / Ubuntu 22.04 compatibility).",
    )
    parser.add_argument(
        "--keep-gen",
        action="store_true",
        help="Keep stage-1 target-pgo-gen artifacts after completion.",
    )
    parser.add_argument(
        "--software-vulkan",
        action="store_true",
        help="Force lavapipe software Vulkan during training.",
    )
    parser.add_argument(
        "--rustc-wrapper",
        default="",
        help="Optional RUSTC_WRAPPER (for example sccache) to reuse host proc-macros across stages.",
    )
    args = parser.parse_args(argv)

    use_dt_relr = (
        args.dt_relr
        if args.dt_relr is not None
        else glibc_supports_dt_relr(detect_host_glibc())
    )

    with tempfile.TemporaryDirectory(prefix="irori-pgo-build-") as tmp:
        work = Path(tmp)
        lld_args = resolve_lld_link_args(work / "lld-shim")
        llvm_profdata = pgo_train.find_llvm_profdata()
        gen_target_dir = args.gen_target_dir.resolve()
        profraw_dir = work / "pgo-profraw"
        profdata = work / "merged.profdata"
        profraw_dir.mkdir(parents=True, exist_ok=True)

        # Stage 1: Instrumented build with temporal profiling so lld's
        # `--bp-startup-sort=function` can pack 1-call startup functions too.
        gen_env = dict(os.environ)
        gen_env.pop("RUSTFLAGS", None)
        gen_env["RUSTC_WRAPPER"] = args.rustc_wrapper
        gen_env["LLVM_PROFILE_FILE"] = os.devnull
        gen_env["CARGO_TARGET_DIR"] = str(gen_target_dir)
        gen_env["CARGO_PROFILE_RELEASE_LTO"] = args.gen_lto
        if args.gen_lto != "fat":
            gen_env["CARGO_PROFILE_RELEASE_CODEGEN_UNITS"] = "16"
        gen_env["CARGO_ENCODED_RUSTFLAGS"] = encode_rustflags(
            build_stage1_flags(profraw_dir, lld_args)
        )

        print(f"[1/3] Building instrumented irori (lto={args.gen_lto}, temporal PGO)...")
        subprocess.run(
            ["cargo", "build", "--locked", "--release", "-p", "irori"],
            cwd=ROOT,
            env=gen_env,
            check=True,
        )

        # Stage 2: Deterministic offline PGO training.
        print("[2/3] Running deterministic offline PGO training...")
        train_cmd = [
            sys.executable,
            str(ROOT / "scripts" / "pgo_train.py"),
            "--binary",
            str(gen_target_dir / "release" / "irori"),
            "--output",
            str(profdata),
            "--llvm-profdata",
            str(llvm_profdata),
            "--games",
            str(args.games),
            "--settle",
            str(args.settle),
        ]
        if args.software_vulkan:
            train_cmd.append("--software-vulkan")
        subprocess.run(train_cmd, cwd=ROOT, check=True)

        # Free stage-1 build artifacts (~6-8 GiB) before stage-3 fat-LTO link
        # so CI runners with limited disk space never hold both target trees at once.
        if args.keep_gen:
            shutil.copy2(profdata, gen_target_dir / "merged.profdata")
        elif gen_target_dir.exists():
            shutil.rmtree(gen_target_dir, ignore_errors=True)

        # Stage 3: Final PGO-optimized + lld balanced-partitioning startup sort + cdsort build.
        use_env = dict(os.environ)
        use_env.pop("RUSTFLAGS", None)
        use_env["RUSTC_WRAPPER"] = args.rustc_wrapper
        use_env["CARGO_TARGET_DIR"] = str(args.target_dir.resolve())
        use_env["CARGO_ENCODED_RUSTFLAGS"] = encode_rustflags(
            build_stage3_flags(profdata, lld_args, use_dt_relr=use_dt_relr)
        )

        print(f"[3/3] Building final PGO release binary (DT_RELR={use_dt_relr})...")
        subprocess.run(
            ["cargo", "build", "--locked", "--release", "-p", "irori"],
            cwd=ROOT,
            env=use_env,
            check=True,
        )

    final_bin = args.target_dir.resolve() / "release" / "irori"
    size_mib = final_bin.stat().st_size / (1024 * 1024)
    print(f"Built PGO release binary: {final_bin} ({size_mib:.2f} MiB)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
