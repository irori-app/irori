import os
from pathlib import Path
import sys
import unittest

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import idle_cost  # noqa: E402


class IdleCostTests(unittest.TestCase):
    def test_parse_proc_stat_handles_spaces_and_parens_in_comm(self) -> None:
        # Fields after `)`: state(0) ppid(1) pgrp(2) session(3) tty(4) tpgid(5)
        # flags(6) minflt(7) cminflt(8) majflt(9) cmajflt(10) utime(11) stime(12)
        line = "4242 (gpui worker (0)) S 1 4242 4242 0 -1 4194304 10 0 0 0 123 45 0 0 20 0 12 0 100 0 0"
        self.assertEqual(idle_cost.parse_proc_stat_ticks(line), 168)

        if sys.platform == "linux":
            live = Path("/proc/self/stat").read_text(encoding="utf-8")
            self.assertGreaterEqual(idle_cost.parse_proc_stat_ticks(live), 0)

    def test_parse_proc_status_sums_context_switches(self) -> None:
        status = (
            "Name:\ttokio-runtime-w\n"
            "State:\tS (sleeping)\n"
            "voluntary_ctxt_switches:\t140\n"
            "nonvoluntary_ctxt_switches:\t12\n"
        )
        self.assertEqual(idle_cost.parse_proc_status(status), ("tokio-runtime-w", 152))

    def test_parse_smaps_rollup_kib(self) -> None:
        rollup = (
            "00400000-7fff0000 ---p 00000000 00:00 0 [rollup]\n"
            "Rss:              102400 kB\n"
            "Pss:               81920 kB\n"
            "Pss_Anon:          40960 kB\n"
            "Private_Dirty:     20480 kB\n"
            "Swap:                  0 kB\n"
        )
        self.assertEqual(
            idle_cost.parse_smaps_rollup_kib(rollup),
            {"Rss": 102400, "Pss": 81920, "Pss_Anon": 40960, "Private_Dirty": 20480},
        )

    def test_parse_nvidia_smi_vram_mib(self) -> None:
        smi = (
            "| Processes:                                                              |\n"
            "|  GPU   GI   CI        PID   Type   Process name              GPU Memory |\n"
            "|    0   N/A  N/A      1234    G     /usr/bin/other                120MiB |\n"
            "|    0   N/A  N/A      5678    G     /path/to/irori                 64MiB |\n"
        )
        self.assertEqual(idle_cost.parse_nvidia_smi_vram_mib(smi, 5678), 64)
        self.assertIsNone(idle_cost.parse_nvidia_smi_vram_mib(smi, 9999))

    def test_compute_report_ranks_threads_and_handles_new_threads(self) -> None:
        before = {
            1: idle_cost.ThreadSample(tid=1, name="main", ticks=100, ctxt_switches=50),
            2: idle_cost.ThreadSample(tid=2, name="worker", ticks=20, ctxt_switches=10),
        }
        after = {
            1: idle_cost.ThreadSample(tid=1, name="main", ticks=110, ctxt_switches=70),
            2: idle_cost.ThreadSample(tid=2, name="worker", ticks=20, ctxt_switches=10),
            3: idle_cost.ThreadSample(tid=3, name="new-thread", ticks=5, ctxt_switches=40),
        }
        report = idle_cost.compute_report(
            before,
            after,
            elapsed_s=10.0,
            clk_tck=100,
            mem_kib={"Rss": 102400, "Pss": 51200},
            gpu_mib=48,
            top_n=5,
        )
        self.assertEqual(report["cpu_seconds"], 0.15)
        self.assertEqual(report["cpu_percent"], 1.5)
        self.assertEqual(report["wakeups_per_sec"], 6.0)
        self.assertEqual(report["threads"], 3)
        self.assertEqual(report["memory_mib"], {"Pss": 50.0, "Rss": 100.0})
        self.assertEqual(report["gpu_vram_mib"], 48)
        self.assertEqual([t["name"] for t in report["top_threads"]], ["new-thread", "main"])

    def test_live_self_sampling_on_linux(self) -> None:
        if sys.platform != "linux":
            return
        samples = idle_cost.sample_threads(os.getpid())
        self.assertIn(os.getpid(), samples)


if __name__ == "__main__":
    unittest.main()
