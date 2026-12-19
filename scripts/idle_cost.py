#!/usr/bin/env python3
"""Measure idle CPU, per-thread wakeups, memory, and optional GPU VRAM for Irori on Linux.

Runs an isolated instance (temporary ``IRORI_HOME`` unless ``--irori-home`` is
given), waits for startup to settle, then samples ``/proc/<pid>/task/*`` and
``/proc/<pid>/smaps_rollup`` across a quiet measurement window. Works on any
Wayland/X11 session or under ``xvfb-run -a``.

Example:
    python3 scripts/idle_cost.py --bin target/quick/irori --settle 10 --measure 30
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time


@dataclass(frozen=True)
class ThreadSample:
    tid: int
    name: str
    ticks: int
    ctxt_switches: int


def parse_proc_stat_ticks(stat_text: str) -> int:
    """Return ``utime + stime`` clock ticks from ``/proc/<pid>/task/<tid>/stat``."""
    close = stat_text.rfind(")")
    if close == -1:
        raise ValueError("malformed /proc stat line: missing ')'")
    fields = stat_text[close + 1 :].split()
    # After `(comm)`, fields[0] is state (field 3), fields[11] is utime (field 14),
    # and fields[12] is stime (field 15).
    if len(fields) < 13:
        raise ValueError("malformed /proc stat line: too few fields")
    return int(fields[11]) + int(fields[12])


def parse_proc_status(status_text: str) -> tuple[str, int]:
    """Return ``(name, voluntary + nonvoluntary ctxt_switches)`` from ``/proc/.../status``."""
    name = ""
    switches = 0
    for line in status_text.splitlines():
        if line.startswith("Name:"):
            name = line.split(":", 1)[1].strip()
        elif line.startswith("voluntary_ctxt_switches:") or line.startswith(
            "nonvoluntary_ctxt_switches:"
        ):
            switches += int(line.split(":", 1)[1].strip())
    return name, switches


def parse_smaps_rollup_kib(text: str) -> dict[str, int]:
    """Extract key memory counters (in KiB) from ``/proc/<pid>/smaps_rollup``."""
    wanted = ("Rss", "Pss", "Pss_Anon", "Private_Dirty")
    out: dict[str, int] = {}
    for line in text.splitlines():
        key, sep, rest = line.partition(":")
        if sep and key in wanted:
            parts = rest.split()
            if parts:
                out[key] = int(parts[0])
    return out


def parse_nvidia_smi_vram_mib(output: str, pid: int) -> int | None:
    """Return GPU memory usage in MiB for ``pid`` from ``nvidia-smi`` output, if present."""
    pid_str = str(pid)
    total = 0
    found = False
    for line in output.splitlines():
        tokens = line.replace("|", " ").split()
        if pid_str not in tokens:
            continue
        for tok in reversed(tokens):
            if tok.endswith("MiB") and tok[:-3].isdigit():
                total += int(tok[:-3])
                found = True
                break
    return total if found else None


def sample_threads(pid: int) -> dict[int, ThreadSample]:
    """Snapshot all live threads of ``pid`` from ``/proc/<pid>/task``."""
    task_dir = Path(f"/proc/{pid}/task")
    samples: dict[int, ThreadSample] = {}
    if not task_dir.is_dir():
        return samples
    for child in task_dir.iterdir():
        if not child.name.isdigit():
            continue
        tid = int(child.name)
        try:
            ticks = parse_proc_stat_ticks((child / "stat").read_text(encoding="utf-8", errors="replace"))
            name, switches = parse_proc_status((child / "status").read_text(encoding="utf-8", errors="replace"))
        except (OSError, ValueError):
            continue
        samples[tid] = ThreadSample(tid=tid, name=name or str(tid), ticks=ticks, ctxt_switches=switches)
    return samples


def sample_memory_kib(pid: int) -> dict[str, int]:
    """Read ``/proc/<pid>/smaps_rollup`` (empty dict if unavailable)."""
    try:
        text = Path(f"/proc/{pid}/smaps_rollup").read_text(encoding="utf-8", errors="replace")
    except OSError:
        return {}
    return parse_smaps_rollup_kib(text)


def query_nvidia_vram_mib(pid: int) -> int | None:
    """Query ``nvidia-smi`` for ``pid``'s VRAM usage in MiB, or ``None`` if unavailable."""
    if shutil.which("nvidia-smi") is None:
        return None
    try:
        proc = subprocess.run(
            ["nvidia-smi"],
            capture_output=True,
            text=True,
            timeout=5,
            check=False,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    if proc.returncode != 0:
        return None
    return parse_nvidia_smi_vram_mib(proc.stdout, pid)


def compute_report(
    before: dict[int, ThreadSample],
    after: dict[int, ThreadSample],
    elapsed_s: float,
    clk_tck: int,
    mem_kib: dict[str, int],
    gpu_mib: int | None,
    top_n: int = 10,
) -> dict:
    """Compute CPU %, wakeup rate, per-thread wakeups, and memory metrics."""
    if elapsed_s <= 0 or clk_tck <= 0:
        raise ValueError("elapsed_s and clk_tck must be positive")

    total_ticks = 0
    total_switches = 0
    by_thread: list[dict] = []
    for tid, cur in after.items():
        prev = before.get(tid)
        dticks = max(0, cur.ticks - (prev.ticks if prev else 0))
        dsw = max(0, cur.ctxt_switches - (prev.ctxt_switches if prev else 0))
        total_ticks += dticks
        total_switches += dsw
        if dsw > 0:
            by_thread.append(
                {
                    "tid": tid,
                    "name": cur.name,
                    "wakeups_per_sec": round(dsw / elapsed_s, 2),
                    "cpu_seconds": round(dticks / clk_tck, 4),
                }
            )
    by_thread.sort(key=lambda item: (-item["wakeups_per_sec"], item["name"], item["tid"]))

    cpu_seconds = total_ticks / clk_tck
    cpu_percent = (cpu_seconds / elapsed_s) * 100.0
    wakeups_per_sec = total_switches / elapsed_s

    return {
        "elapsed_seconds": round(elapsed_s, 3),
        "cpu_percent": round(cpu_percent, 3),
        "cpu_seconds": round(cpu_seconds, 4),
        "wakeups_per_sec": round(wakeups_per_sec, 2),
        "threads": len(after),
        "memory_mib": {k: round(v / 1024.0, 2) for k, v in sorted(mem_kib.items())},
        "gpu_vram_mib": gpu_mib,
        "top_threads": by_thread[:top_n],
    }


def _parse_env_overrides(entries: list[str]) -> dict[str, str]:
    out: dict[str, str] = {}
    for item in entries:
        key, sep, value = item.partition("=")
        if not sep or not key:
            raise ValueError(f"invalid --env value {item!r}; expected KEY=VALUE")
        out[key] = value
    return out


def _terminate(proc: subprocess.Popen) -> None:
    if proc.poll() is not None:
        return
    proc.terminate()
    try:
        proc.wait(timeout=3)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait(timeout=3)


def main(argv: list[str]) -> int:
    if sys.platform != "linux":
        print("error: idle_cost.py requires Linux /proc", file=sys.stderr)
        return 2

    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--bin", dest="binary", type=Path, default=Path("target/quick/irori"))
    parser.add_argument("--settle", type=float, default=10.0, help="Seconds to wait before sampling.")
    parser.add_argument("--measure", type=float, default=30.0, help="Sampling window duration in seconds.")
    parser.add_argument("--irori-home", type=Path, default=None, help="Isolated IRORI_HOME (temp dir if omitted).")
    parser.add_argument("--arg", action="append", default=[], help="Extra argument forwarded to the binary.")
    parser.add_argument("--env", action="append", default=[], help="Extra KEY=VALUE env var for the child process.")
    parser.add_argument("--top", type=int, default=10, help="Number of busiest threads to show.")
    parser.add_argument("--max-cpu", type=float, default=None, help="Fail with exit 1 if cpu_percent exceeds this.")
    parser.add_argument("--max-wakeups", type=float, default=None, help="Fail with exit 1 if wakeups_per_sec exceeds this.")
    parser.add_argument("--json", action="store_true", help="Emit machine-readable JSON.")
    args = parser.parse_args(argv)

    binary = args.binary.resolve()
    if not binary.is_file():
        print(f"error: binary not found: {binary}", file=sys.stderr)
        return 2

    try:
        extra_env = _parse_env_overrides(args.env)
    except ValueError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2

    temp_home: tempfile.TemporaryDirectory[str] | None = None
    if args.irori_home is None:
        temp_home = tempfile.TemporaryDirectory(prefix="irori-idle-cost-")
        irori_home = Path(temp_home.name)
    else:
        irori_home = args.irori_home.resolve()
        irori_home.mkdir(parents=True, exist_ok=True)

    env = os.environ.copy()
    env.update(extra_env)
    env["IRORI_HOME"] = str(irori_home)

    log_path = irori_home / "idle-cost.log"
    clk_tck = int(os.sysconf("SC_CLK_TCK"))
    proc: subprocess.Popen | None = None
    try:
        with log_path.open("wb") as log_file:
            proc = subprocess.Popen(
                [str(binary), *args.arg],
                env=env,
                stdout=log_file,
                stderr=subprocess.STDOUT,
            )
            time.sleep(max(0.0, args.settle))
            if proc.poll() is not None:
                print(f"error: process exited during settle (code {proc.returncode})", file=sys.stderr)
                tail = log_path.read_text(encoding="utf-8", errors="replace").splitlines()[-20:]
                for line in tail:
                    print(line, file=sys.stderr)
                return 1

            t0 = time.monotonic()
            before = sample_threads(proc.pid)
            time.sleep(max(0.1, args.measure))
            if proc.poll() is not None:
                print(f"error: process exited during measurement (code {proc.returncode})", file=sys.stderr)
                return 1
            after = sample_threads(proc.pid)
            elapsed = time.monotonic() - t0
            mem_kib = sample_memory_kib(proc.pid)
            gpu_mib = query_nvidia_vram_mib(proc.pid)
    finally:
        if proc is not None:
            _terminate(proc)
        if temp_home is not None:
            temp_home.cleanup()

    report = compute_report(before, after, elapsed, clk_tck, mem_kib, gpu_mib, top_n=args.top)

    if args.json:
        print(json.dumps(report, indent=2))
    else:
        print(
            f"cpu {report['cpu_percent']:.2f}% ({report['cpu_seconds']:.2f}s in {report['elapsed_seconds']:.1f}s)  "
            f"wakeups {report['wakeups_per_sec']:.1f}/s  threads {report['threads']}"
        )
        mem_parts = [f"{k} {v:.1f} MiB" for k, v in report["memory_mib"].items()]
        if report["gpu_vram_mib"] is not None:
            mem_parts.append(f"GPU {report['gpu_vram_mib']} MiB")
        if mem_parts:
            print("  ".join(mem_parts))
        for item in report["top_threads"]:
            print(f"  {item['wakeups_per_sec']:6.1f}/s  {item['name']} (tid {item['tid']})")

    exceeded = False
    if args.max_cpu is not None and report["cpu_percent"] > args.max_cpu:
        print(
            f"error: idle CPU {report['cpu_percent']:.2f}% exceeds --max-cpu {args.max_cpu:.2f}%",
            file=sys.stderr,
        )
        exceeded = True
    if args.max_wakeups is not None and report["wakeups_per_sec"] > args.max_wakeups:
        print(
            f"error: idle wakeups {report['wakeups_per_sec']:.1f}/s exceeds --max-wakeups {args.max_wakeups:.1f}/s",
            file=sys.stderr,
        )
        exceeded = True
    return 1 if exceeded else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
