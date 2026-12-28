#!/usr/bin/env python3
"""Prepare fresh offline Irori profiles and exercise the real packaging CLI.

Run from the repository with a built desktop application. The output directory
must not exist. It contains no credentials, accounts or enabled extensions.
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import shutil
from statistics import median
import struct
import subprocess
import tempfile
import time
import wave

from pgo_train import seed_training_profile

OCEAN = dict(background="#10152A", surface="#202B45", foreground="#F6FAFF", accent="#5FE1CB")
EMBER = dict(background="#220E12", surface="#38171B", foreground="#FFF8E9", accent="#FFAC58")
SLOTS = dict(primaryPack="example.ember", desktopPack="example.ocean",
             iconPack="example.icons", soundPack="example.click")
ICON = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
<path d="M2 2L13 12L2 22Z M14 2L23 12L14 22Z" fill="currentColor"/></svg>"""


def write_json(path: Path, data: dict) -> None:
    path.parent.mkdir(exist_ok=True, parents=True)
    path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")


def create_packs(root: Path) -> None:
    """A warm v1 pack, a cool v2 pack and two resource-only v2 packs."""
    for name in ("ember", "ocean", "icons", "click"):
        path = root / f"example.{name}"
        doc = dict(manifest_version=2, name=name.title(), id=path.name,
                   version="1.0.0", author="Irori tests", license="MIT")
        if name == "ember":
            doc.update(manifest_version=1, targets=["desktop", "bigpicture"],
                       seed=EMBER, future_field={"keep": True})
        elif name == "ocean":
            doc.update(seed=OCEAN)
        elif name == "icons":
            (path / "icons").mkdir(parents=True)
            (path / "icons/play.svg").write_text(ICON, encoding="utf-8")
        else:
            (path / "sounds").mkdir(parents=True)
            # A very short, low level PCM click followed by silence.
            with wave.open(str(path / "sounds/move.wav"), "wb") as audio:
                audio.setparams((1, 2, 16000, 0, "NONE", "not compressed"))
                audio.writeframes(struct.pack("<4h", 1200, -1200, 600, -600) + bytes(1528))
        write_json(path / "manifest.json", doc)


def prepare(root: Path, count: int) -> None:
    root.mkdir(parents=True, exist_ok=False)
    bundles = root / "bundles"
    create_packs(bundles)
    write_json(bundles / "ember.irori-theme.json", dict(
        format="irori-bigpicture-theme", version=1, name="Legacy TV",
        layout="hearth", colors=EMBER, covers={"shape": "portrait"}))
    homes = root / "profiles"
    clean = homes / "clean"
    seed_training_profile(clean, count)
    # PGO stores absolute paths to its synthetic covers and game stub. Seed
    # each home separately so removing another home cannot affect it.
    for kind in ("old", "conflict", "safe"):
        home = homes / kind
        seed_training_profile(home, count)
        settings = home / "config/settings.json"
        config = json.loads(settings.read_text(encoding="utf-8"))
        if kind == "old":
            ui = config.pop("iroriUi")
            ui["packSlots"] = {"primaryPack": "example.ember"}
            config["emberUi"] = ui
            shutil.copytree(bundles / "example.ember", home / "data/packs/example.ember")
        else:
            config["iroriUi"]["packSlots"] = SLOTS
            for pack in bundles.glob("example.*"):
                shutil.copytree(pack, home / "data/packs" / pack.name)
        write_json(settings, config)
    write_json(root / "launch.json", {
        name: {"env": isolated_paths(homes / name), "args": ["--safe-mode"] if name == "safe" else []}
        for name in ("clean", "old", "conflict", "safe")
    })


def isolated_paths(home: Path) -> dict[str, str]:
    # IRORI_HOME alone does not isolate local Steam discovery on Linux.
    user = home / "user"
    user.mkdir(parents=True, exist_ok=True)
    return {
        "IRORI_HOME": str(home),
        "HOME": str(user),
        "XDG_CONFIG_HOME": str(user / ".config"),
        "XDG_DATA_HOME": str(user / ".local/share"),
        "XDG_CACHE_HOME": str(user / ".cache"),
        "XDG_STATE_HOME": str(user / ".local/state"),
    }


def measure_list(binary: Path, root: Path, count: int) -> None:
    """Linux CLI control only. Does not trigger GPUI, safe mode or a pack load."""
    timings = {}
    expected = {f"pgo{i:06d}" for i in range(count)}
    for profile in ("clean", "old", "conflict"):
        home = root / "profiles" / profile
        env = {**os.environ, **isolated_paths(home)}
        values = []
        for _ in range(6):
            start = time.perf_counter_ns()
            run = subprocess.run([binary, "list"], env=env, capture_output=True,
                                 cwd=home, text=True, check=True, timeout=60)
            elapsed = (time.perf_counter_ns() - start) / 1_000_000
            rows = [row.split() for row in run.stdout.splitlines() if row.strip()]
            if len(rows) != count or {row[1] for row in rows if len(row) > 1} != expected:
                raise RuntimeError(f"Unexpected library in {profile}, refusing timings")
            values.append(round(elapsed, 3))
        timings[profile] = {"first_ms": values[0], "warm_ms": values[1:],
                            "median_ms": median(values[1:])}
    report = {"games": count, "command": "list", "profiles": timings}
    write_json(root / "list.json", report)
    print(json.dumps(report))


def exercise(binary: Path, root: Path) -> None:
    bundles = root / "bundles"
    env = {**os.environ, **isolated_paths(root / "cli-home")}

    def run(*args: str) -> None:
        subprocess.run([binary, *args], cwd=bundles, env=env, check=True, timeout=60)

    for folder in sorted(bundles.glob("example.*")):
        archive = f"{folder.name}.irori-pack.zip"
        run("pack", "check", folder.name, "--hub")
        run("pack", "build", folder.name, "--output", archive)
        run("pack", "check", archive)
    run("ext", "new", "example.badge", "--kind", "ui-slot")
    run("ext", "check", "example.badge", "--hub")
    run("ext", "build", "example.badge", "--output", "example.badge.irori-ext.zip")
    run("ext", "check", "example.badge.irori-ext.zip")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, required=True, help="Built Irori executable")
    parser.add_argument("--games", type=int, choices=(0, 300, 1000), default=0)
    parser.add_argument("--measure-list", action="store_true",
                        help="Measure isolated Linux CLI list and check every game ID")
    parser.add_argument("--output", type=Path, help="Keep the profiles in a new directory")
    args = parser.parse_args()
    binary = args.bin.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="irori-profiles-") as tmp:
        root = args.output.absolute() if args.output else Path(tmp) / "run"
        if root.exists() or root.is_symlink():
            parser.error("Choose a new output directory")
        prepare(root, args.games)
        exercise(binary, root)
        if args.measure_list:
            measure_list(binary, root, args.games)
        print(f"Prepared four profiles ({args.games} games each). Validated four packs and a badge.")
        if args.output:
            print(root / "launch.json")


if __name__ == "__main__":
    main()
