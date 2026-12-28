#!/usr/bin/env python3
"""Compare two Linux irori_extensions_ui test binaries in separate profiles."""

import argparse
import csv
import json
import os
from pathlib import Path
import statistics
import subprocess
import tempfile


def run(binary, games):
    with tempfile.TemporaryDirectory(prefix="irori-preview-") as temporary:
        env = dict(os.environ, IRORI_SAMPLE_GAMES=str(games), IRORI_PREVIEW_SOAK="0")
        for variable in ("IRORI_HOME", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME",
                         "XDG_CACHE_HOME", "XDG_RUNTIME_DIR", "XDG_STATE_HOME"):
            path = Path(temporary) / variable
            path.mkdir(mode=0o700)
            env[variable] = str(path)
        result = subprocess.run(
            [binary, "preview_cycle_timings", "--ignored", "--nocapture", "--test-threads=1"],
            cwd=temporary, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            text=True, timeout=120,
        )
    marker = "IRORI_PREVIEW "
    events = [line.partition(marker)[2] for line in result.stdout.splitlines() if marker in line]
    if result.returncode or len(events) != 1:
        raise RuntimeError(f"{binary.name} did not complete one measurement\n{result.stdout[-2000:]}")
    sample = json.loads(events[0])
    if sample["games"] != games:
        raise RuntimeError("Library size did not match the requested sample")
    row = {"games": games}
    for name in ("down", "release", "click", "draw", "discard"):
        row[name + "_p50_us"], row[name + "_p95_us"] = sample[name + "_us"]
    for when, cycle in (("before", 0), ("halfway", 15), ("after", 30)):
        for name, value in sample[when].items():
            row[f"{name}_{cycle}"] = value
    row["idle_ticks"] = sample["idle_ticks"]
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--rounds", type=int, default=5)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("Use a positive round count")
    pairs = [("before", args.before.resolve(strict=True)), ("after", args.after.resolve(strict=True))]
    if pairs[0][1].samefile(pairs[1][1]):
        parser.error("Supply two separately built executables")
    samples = {}
    with args.output.open("x", encoding="utf8", newline="") as stream:
        writer = None
        for iteration in range(args.rounds):
            for games in (0, 300, 1000):
                for revision, binary in (pairs if iteration % 2 == 0 else reversed(pairs)):
                    row = {"revision": revision, "round": iteration + 1, **run(binary, games)}
                    if writer is None:
                        writer = csv.DictWriter(stream, fieldnames=list(row), lineterminator="\n")
                        writer.writeheader()
                    writer.writerow(row)
                    stream.flush()
                    samples.setdefault((games, revision), []).append(row)
    for (games, revision), rows in sorted(samples.items()):
        print(games, revision, {field: statistics.median(row[field] for row in rows)
                                 for field in rows[0] if field.endswith("_p95_us")})


if __name__ == "__main__":
    main()
