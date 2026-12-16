#!/usr/bin/env python3
"""Deterministic, offline LLVM PGO training driver for Irori on Linux.

Seeds an isolated temporary IRORI_HOME with a synthetic sideload library and
drives an instrumented `irori` binary through hot daily UI flows only (startup,
Library Grid settle, Game Page views, return to Grid, optional X11 scroll /
command palette, Focus layout, and CLI `list`), explicitly avoiding cold paths
(`comet`, `depot`, installers, emulation scans, recomp installs, Big Picture,
and settings tabs) so LLVM + lld `--call-graph-profile-sort` pack hot startup
and browsing code contiguously at the front of `.text`.

Never reads or writes the user's real `~/.config/irori`.
"""

from __future__ import annotations

import argparse
import glob
import json
import os
import select
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import time
import zlib
from pathlib import Path


def _png_chunk(tag: bytes, data: bytes) -> bytes:
    crc = zlib.crc32(tag + data) & 0xFFFFFFFF
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)


def write_png(path: Path, index: int, width: int, height: int) -> None:
    """Write a distinct patterned RGB PNG image using only the stdlib."""
    c1 = bytes(((index * 53 + 40) % 256, (index * 97 + 80) % 256, (index * 149 + 120) % 256))
    c2 = bytes(((c1[0] + 65) % 256, (c1[1] + 45) % 256, (c1[2] + 85) % 256))
    c3 = bytes(((c1[0] + 130) % 256, (c1[1] + 95) % 256, (c1[2] + 35) % 256))
    half_w = width // 2
    row_a = b"\x00" + c1 * half_w + c2 * (width - half_w)
    row_b = b"\x00" + c2 * half_w + c3 * (width - half_w)
    row_c = b"\x00" + c3 * width
    h1 = height // 3
    h2 = (2 * height) // 3
    raw = row_a * h1 + row_b * (h2 - h1) + row_c * (height - h2)
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    png = (
        b"\x89PNG\r\n\x1a\n"
        + _png_chunk(b"IHDR", ihdr)
        + _png_chunk(b"IDAT", zlib.compress(raw, level=1))
        + _png_chunk(b"IEND", b"")
    )
    path.write_bytes(png)


def write_settings(irori_home: Path, layout: str) -> None:
    """Write offline, update-free settings selecting the requested library layout."""
    cfg_dir = irori_home / "config"
    cfg_dir.mkdir(parents=True, exist_ok=True)
    settings = {
        "checkForUpdatesOnStartup": False,
        "iroriCheckForAppUpdates": False,
        "iroriNetworkMode": "offline",
        "iroriUi": {
            "libraryLayout": layout,
            "reduceMotion": True,
        },
    }
    (cfg_dir / "settings.json").write_text(json.dumps(settings, indent=2), encoding="utf-8")


def seed_training_profile(irori_home: Path, game_count: int) -> list[str]:
    """Seed an isolated offline IRORI_HOME with `game_count` synthetic sideload games."""
    store_dir = irori_home / "config" / "stores" / "sideload"
    state_dir = irori_home / "config" / "state"
    covers_dir = irori_home / "seed-covers"
    heroes_dir = irori_home / "seed-heroes"
    games_dir = irori_home / "seed-games"
    for directory in (store_dir, state_dir, covers_dir, heroes_dir, games_dir):
        directory.mkdir(parents=True, exist_ok=True)

    dummy_exe = games_dir / "game.sh"
    dummy_exe.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
    dummy_exe.chmod(0o755)

    hero_paths: list[str] = []
    for hero_idx in range(min(12, max(1, game_count))):
        hero_path = heroes_dir / f"hero-{hero_idx:02d}.png"
        write_png(hero_path, hero_idx + 1000, width=960, height=540)
        hero_paths.append(str(hero_path))

    # Generate a compact pool of distinct cover images and reuse them across the
    # synthetic catalog so seeding stays fast while exercising real PNG decoding.
    cover_pool_size = min(48, max(1, game_count))
    cover_paths: list[str] = []
    for cover_idx in range(cover_pool_size):
        cover_path = covers_dir / f"cover-{cover_idx:04d}.png"
        write_png(cover_path, cover_idx, width=300, height=450)
        cover_paths.append(str(cover_path))

    apps = []
    app_names: list[str] = []
    genres_pool = ["Action", "RPG", "Strategy", "Adventure", "Indie", "Simulation", "Puzzle"]
    for idx in range(game_count):
        app_name = f"pgo{idx:06d}"
        app_names.append(app_name)
        g1 = genres_pool[idx % len(genres_pool)]
        g2 = genres_pool[(idx + 2) % len(genres_pool)]
        g3 = genres_pool[(idx + 4) % len(genres_pool)]
        year = 2015 + (idx % 11)
        month = (idx % 12) + 1
        day = (idx % 28) + 1
        dev = f"Northwind Interactive {(idx % 15) + 1}"
        description = (
            f"Training Game {idx + 1:04d} is a {g1.lower()} and {g2.lower()} title by {dev}. "
            f"Exercises library text shaping, detail-page layout, filter indexing, and cover decoding "
            f"across {g1}, {g2}, and {g3} categories without external network requests."
        )
        apps.append(
            {
                "app_name": app_name,
                "title": f"Training Game {idx + 1:04d}",
                "executable": str(dummy_exe),
                "platform": "linux",
                "cover_art": cover_paths[idx % len(cover_paths)],
                "background_art": hero_paths[idx % len(hero_paths)],
                "install_folder": str(games_dir),
                "launcher_args": "",
                "description": description,
                "developer": dev,
                "release_date": f"{year:04d}-{month:02d}-{day:02d}",
                "genres": [g1, g2, g3],
            }
        )

    (store_dir / "library.json").write_text(
        json.dumps({"version": 1, "apps": apps}), encoding="utf-8"
    )
    (state_dir / "onboarding-done").write_text("done\n", encoding="utf-8")
    (state_dir / "getting-started.json").write_text(
        json.dumps({"look": True, "play": True}), encoding="utf-8"
    )
    favourites = [f"sideload:{name}" for name in app_names[:8]]
    playtime = {
        f"sideload:{name}": {
            "total_minutes": (idx + 1) * 45,
            "extra_seconds": 0,
            "last_played": f"2026-11-{(idx % 20) + 1:02d}T18:00:00Z",
            "first_played": f"2026-01-{(idx % 20) + 1:02d}T12:00:00Z",
        }
        for idx, name in enumerate(app_names[:16])
    }
    (state_dir / "library.json").write_text(
        json.dumps(
            {
                "favourites": favourites,
                "hidden": [],
                "recent": list(playtime.keys()),
                "categories": {
                    "Action": [f"sideload:{name}" for name in app_names[:12]],
                    "RPG": [f"sideload:{name}" for name in app_names[5:18]],
                },
                "playtime": playtime,
                "play_status": {
                    f"sideload:{name}": {"status": "playing", "since": "2026-10-01T00:00:00Z"}
                    for name in app_names[:6]
                },
                "ratings": {f"sideload:{name}": 5 for name in app_names[:4]},
                "first_seen": {},
            }
        ),
        encoding="utf-8",
    )
    write_settings(irori_home, "grid")
    return app_names


def find_llvm_profdata(explicit: str | None = None) -> Path:
    """Locate `llvm-profdata`, preferring the active rustc toolchain's llvm-tools."""
    if explicit:
        path = Path(explicit)
        if path.is_file() and os.access(path, os.X_OK):
            return path
        raise FileNotFoundError(f"explicit llvm-profdata not executable: {explicit}")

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
            bundled = Path(sysroot) / "lib" / "rustlib" / host / "bin" / "llvm-profdata"
            if bundled.is_file() and os.access(bundled, os.X_OK):
                return bundled
    except (OSError, subprocess.SubprocessError):
        pass

    system = shutil.which("llvm-profdata")
    if system:
        return Path(system)
    raise FileNotFoundError(
        "llvm-profdata not found (install rustup component `llvm-tools` or system LLVM)"
    )


def find_lavapipe_icd() -> str | None:
    """Return Mesa's software Vulkan (lavapipe) ICD manifest path when installed."""
    candidates = sorted(glob.glob("/usr/share/vulkan/icd.d/lvp_icd.*.json"))
    if candidates:
        return candidates[0]
    fallback = Path("/usr/share/vulkan/icd.d/lvp_icd.json")
    return str(fallback) if fallback.is_file() else None


def build_isolated_env(
    home_dir: Path,
    irori_home: Path,
    profraw_dir: Path,
    *,
    force_software_vulkan: bool = False,
) -> dict[str, str]:
    """Construct a clean environment isolated from the user's real home/config."""
    env = dict(os.environ)
    for key in list(env):
        upper = key.upper()
        if upper.startswith("MANGOHUD") or upper in (
            "ENABLE_VKBASALT",
            "OBS_VKCAPTURE",
            "GALLIUM_HUD",
        ):
            env.pop(key, None)
    # Strip Wayland when running under Xvfb so GPUI reliably binds the virtual X11 display.
    env.pop("WAYLAND_DISPLAY", None)
    env.update(
        HOME=str(home_dir),
        XDG_CONFIG_HOME=str(home_dir / ".config"),
        XDG_DATA_HOME=str(home_dir / ".local" / "share"),
        XDG_CACHE_HOME=str(home_dir / ".cache"),
        XDG_STATE_HOME=str(home_dir / ".local" / "state"),
        XDG_RUNTIME_DIR=str(home_dir / "runtime"),
        IRORI_HOME=str(irori_home),
        LLVM_PROFILE_FILE=str(profraw_dir / "irori-%p-%m.profraw"),
    )
    (home_dir / "runtime").mkdir(parents=True, exist_ok=True)
    (home_dir / "runtime").chmod(0o700)

    has_dri = bool(glob.glob("/dev/dri/renderD*"))
    if (force_software_vulkan or not has_dri) and "VK_ICD_FILENAMES" not in env:
        lvp = find_lavapipe_icd()
        if lvp:
            env["VK_ICD_FILENAMES"] = lvp
            env.setdefault("VK_DRIVER_FILES", lvp)
    return env


def _stop_cleanly(proc: subprocess.Popen[bytes], timeout: float = 15.0) -> None:
    """Ask `irori` to exit cleanly via SIGTERM so LLVM flushes `.profraw` in atexit()."""
    if proc.poll() is not None:
        return
    try:
        proc.send_signal(signal.SIGTERM)
    except ProcessLookupError:
        return
    try:
        proc.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(proc.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            proc.wait(timeout=5.0)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            proc.wait()


def _forward_uri(binary: Path, uri: str, env: dict[str, str]) -> None:
    """Forward a route or game URI to the running training instance."""
    subprocess.run(
        [str(binary), uri],
        env=env,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        timeout=15,
        check=False,
    )


def _maybe_drive_x11_inputs(env: dict[str, str]) -> None:
    """Optionally scroll Grid and open/close Command Palette when `xdotool` is available."""
    if not shutil.which("xdotool") or not env.get("DISPLAY"):
        return
    for cmd in (
        ["xdotool", "mousemove", "720", "450"],
        ["xdotool", "click", "--repeat", "4", "--delay", "120", "5"],
        ["xdotool", "click", "--repeat", "2", "--delay", "120", "4"],
        ["xdotool", "key", "ctrl+k"],
        ["xdotool", "type", "--delay", "40", "train"],
    ):
        subprocess.run(
            cmd,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=5,
            check=False,
        )
        time.sleep(0.4)
    subprocess.run(
        ["xdotool", "key", "Escape"],
        env=env,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        timeout=5,
        check=False,
    )
    time.sleep(0.5)


def _read_stderr_tail(path: Path, max_chars: int = 800) -> str:
    """Return the last `max_chars` of a stderr log file, ignoring decode errors."""
    try:
        text = path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return ""
    return text[-max_chars:]


def _start_xvfb(
    xvfb: str,
    stderr_path: Path,
    timeout: float = 10.0,
) -> tuple[subprocess.Popen[bytes], str]:
    """Launch Xvfb using `-displayfd` so it allocates a free display and signals readiness."""
    read_fd, write_fd = os.pipe()
    os.set_inheritable(write_fd, True)
    try:
        with open(stderr_path, "wb") as stderr_file:
            proc = subprocess.Popen(
                [
                    xvfb,
                    "-displayfd",
                    str(write_fd),
                    "-screen",
                    "0",
                    "1440x900x24",
                    "-nolisten",
                    "tcp",
                ],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=stderr_file,
                pass_fds=(write_fd,),
                start_new_session=True,
            )
    except Exception:
        os.close(read_fd)
        os.close(write_fd)
        raise

    os.close(write_fd)
    buf = bytearray()
    deadline = time.monotonic() + timeout
    try:
        while b"\n" not in buf:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                _stop_cleanly(proc, timeout=3.0)
                raise RuntimeError(
                    f"Xvfb timed out waiting for -displayfd: {_read_stderr_tail(stderr_path)}"
                )
            ready, _, _ = select.select([read_fd], [], [], remaining)
            if not ready:
                continue
            chunk = os.read(read_fd, 64)
            if not chunk:
                break
            buf.extend(chunk)
    finally:
        os.close(read_fd)

    display_text = buf.decode("ascii", errors="replace").strip()
    if not display_text.isdigit() or proc.poll() is not None:
        _stop_cleanly(proc, timeout=3.0)
        raise RuntimeError(
            f"Xvfb failed to start (code={proc.returncode}, displayfd={display_text!r}): "
            f"{_read_stderr_tail(stderr_path)}"
        )
    return proc, f":{display_text}"


def run_gui_training(
    binary: Path,
    app_names: list[str],
    irori_home: Path,
    env: dict[str, str],
    *,
    settle_seconds: float,
    log_dir: Path | None = None,
) -> None:
    """Run hot daily GUI flows (Grid, Game Pages, Focus) under Xvfb and exit cleanly."""
    # CLI fast paths (also exercise single-binary startup and store loading).
    for cli_args in (["--version"], ["list"]):
        subprocess.run(
            [str(binary), *cli_args],
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=30,
            check=True,
        )

    xvfb = shutil.which("Xvfb")
    if not xvfb:
        raise FileNotFoundError("Xvfb is required for headless PGO GUI training")

    logs = log_dir if log_dir is not None else irori_home.parent
    logs.mkdir(parents=True, exist_ok=True)
    xvfb_proc, display = _start_xvfb(xvfb, logs / "xvfb.stderr")
    gui_env = dict(env)
    gui_env["DISPLAY"] = display

    try:
        # Session 1: Startup -> Library Grid -> Game Pages -> Return to Grid -> scroll/search -> quit.
        write_settings(irori_home, "grid")
        grid_stderr = logs / "grid.stderr"
        with open(grid_stderr, "wb") as stderr_file:
            proc = subprocess.Popen(
                [str(binary)],
                env=gui_env,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=stderr_file,
                start_new_session=True,
            )
        try:
            time.sleep(settle_seconds)
            if proc.poll() is not None:
                raise RuntimeError(
                    f"instrumented irori exited early during Grid session (code={proc.returncode}): "
                    f"{_read_stderr_tail(grid_stderr)}"
                )
            _maybe_drive_x11_inputs(gui_env)
            for app in app_names[:2]:
                _forward_uri(binary, f"irori://game/sideload/{app}", gui_env)
                time.sleep(max(1.5, settle_seconds * 0.4))
            _forward_uri(binary, "irori://library", gui_env)
            time.sleep(max(1.5, settle_seconds * 0.35))
        finally:
            _stop_cleanly(proc)

        # Session 2: Focus layout (embedded game page beside cover rail) -> clean quit.
        write_settings(irori_home, "focus")
        focus_stderr = logs / "focus.stderr"
        with open(focus_stderr, "wb") as stderr_file:
            proc_focus = subprocess.Popen(
                [str(binary)],
                env=gui_env,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=stderr_file,
                start_new_session=True,
            )
        try:
            time.sleep(max(3.0, settle_seconds * 0.7))
            if proc_focus.poll() is not None:
                raise RuntimeError(
                    f"instrumented irori exited early during Focus session (code={proc_focus.returncode}): "
                    f"{_read_stderr_tail(focus_stderr)}"
                )
        finally:
            _stop_cleanly(proc_focus)
    finally:
        _stop_cleanly(xvfb_proc, timeout=5.0)


def merge_profraws(profraw_dir: Path, output_path: Path, llvm_profdata: Path) -> list[Path]:
    """Verify non-empty `.profraw` files exist and merge them into `output_path`."""
    profraws = sorted(
        p for p in profraw_dir.glob("*.profraw") if p.is_file() and p.stat().st_size > 0
    )
    if not profraws:
        raise RuntimeError(
            f"no non-empty .profraw files produced in {profraw_dir} "
            "(ensure binary was compiled with -C profile-generate and exited cleanly)"
        )
    output_path.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        [str(llvm_profdata), "merge", "-o", str(output_path), *(str(p) for p in profraws)],
        check=True,
    )
    if not output_path.is_file() or output_path.stat().st_size == 0:
        raise RuntimeError(f"llvm-profdata produced empty output at {output_path}")
    return profraws


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Run deterministic offline LLVM PGO training for Irori and merge profdata."
    )
    parser.add_argument(
        "--binary",
        required=True,
        type=Path,
        help="Path to the profile-generate instrumented `irori` binary.",
    )
    parser.add_argument(
        "--output",
        required=True,
        type=Path,
        help="Destination path for merged `.profdata` file.",
    )
    parser.add_argument(
        "--games",
        type=int,
        default=300,
        help="Number of synthetic sideload games to seed (default: 300).",
    )
    parser.add_argument(
        "--settle",
        type=float,
        default=5.0,
        help="Seconds to let Grid startup/covers settle before navigation (default: 5.0).",
    )
    parser.add_argument(
        "--llvm-profdata",
        default=None,
        help="Optional explicit path to `llvm-profdata`.",
    )
    parser.add_argument(
        "--software-vulkan",
        action="store_true",
        help="Force Mesa lavapipe software Vulkan ICD if installed.",
    )
    args = parser.parse_args(argv)

    binary = args.binary.resolve()
    if not binary.is_file() or not os.access(binary, os.X_OK):
        print(f"error: instrumented binary not found or not executable: {binary}", file=sys.stderr)
        return 2

    llvm_profdata = find_llvm_profdata(args.llvm_profdata)

    with tempfile.TemporaryDirectory(prefix="irori-pgo-train-") as tmp:
        root = Path(tmp)
        home_dir = root / "home"
        irori_home = root / "irori-home"
        profraw_dir = root / "profraw"
        home_dir.mkdir()
        profraw_dir.mkdir()

        app_names = seed_training_profile(irori_home, args.games)
        env = build_isolated_env(
            home_dir,
            irori_home,
            profraw_dir,
            force_software_vulkan=args.software_vulkan,
        )
        run_gui_training(
            binary,
            app_names,
            irori_home,
            env,
            settle_seconds=args.settle,
        )
        profraws = merge_profraws(profraw_dir, args.output.resolve(), llvm_profdata)
        total_kb = sum(p.stat().st_size for p in profraws) // 1024
        out_kb = args.output.resolve().stat().st_size // 1024
        print(
            f"PGO training complete: merged {len(profraws)} .profraw file(s) "
            f"({total_kb} KiB) into {args.output} ({out_kb} KiB)"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
