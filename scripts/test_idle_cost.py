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

    def test_ci_deterministic_filters_driver_threads_and_gates_irori_threads(self) -> None:
        self.assertTrue(idle_cost.is_driver_thread("llvmpipe-0"))
        self.assertTrue(idle_cost.is_driver_thread("gallium_drv:0"))
        self.assertTrue(idle_cost.is_driver_thread("disk$0"))
        self.assertTrue(idle_cost.is_driver_thread("xcb-event"))
        self.assertFalse(idle_cost.is_driver_thread("irori-io"))
        self.assertFalse(idle_cost.is_driver_thread("irori"))

        # Busy Mesa software driver threads do not trip --ci-deterministic when Irori is idle.
        before = {
            1: idle_cost.ThreadSample(tid=1, name="irori", ticks=100, ctxt_switches=50),
            2: idle_cost.ThreadSample(tid=2, name="llvmpipe-0", ticks=10, ctxt_switches=10),
            3: idle_cost.ThreadSample(tid=3, name="gallium_drv:0", ticks=5, ctxt_switches=5),
            4: idle_cost.ThreadSample(tid=4, name="disk$0", ticks=2, ctxt_switches=2),
            5: idle_cost.ThreadSample(tid=5, name="xcb-reader", ticks=1, ctxt_switches=1),
        }
        after = {
            1: idle_cost.ThreadSample(tid=1, name="irori", ticks=101, ctxt_switches=60),
            2: idle_cost.ThreadSample(tid=2, name="llvmpipe-0", ticks=500, ctxt_switches=5000),
            3: idle_cost.ThreadSample(tid=3, name="gallium_drv:0", ticks=100, ctxt_switches=1000),
            4: idle_cost.ThreadSample(tid=4, name="disk$0", ticks=20, ctxt_switches=200),
            5: idle_cost.ThreadSample(tid=5, name="xcb-reader", ticks=10, ctxt_switches=300),
        }
        report = idle_cost.compute_report(
            before,
            after,
            elapsed_s=20.0,
            clk_tck=100,
            mem_kib={"Rss": 200 * 1024},
            gpu_mib=None,
        )
        self.assertEqual(report["filtered_driver_threads"], 4)
        self.assertEqual(report["irori_threads"], 1)
        self.assertEqual(report["irori_wakeups_per_sec"], 0.5)
        self.assertEqual(report["irori_ticks_per_sec"], 0.05)

        errors, notices = idle_cost.evaluate_ci_deterministic(report)
        self.assertEqual(errors, [])
        self.assertEqual(len(notices), 1)
        self.assertIn("global_cpu=", notices[0])
        self.assertIn("rss=200.0 MiB", notices[0])

        # Forgotten polling timer in an Irori thread triggers a deterministic error.
        noisy_after = dict(after)
        noisy_after[1] = idle_cost.ThreadSample(tid=1, name="irori-io", ticks=400, ctxt_switches=800)
        noisy_report = idle_cost.compute_report(
            before,
            noisy_after,
            elapsed_s=20.0,
            clk_tck=100,
            mem_kib={"Rss": 1500 * 1024},
            gpu_mib=None,
        )
        noisy_errors, _ = idle_cost.evaluate_ci_deterministic(noisy_report)
        self.assertEqual(len(noisy_errors), 3, noisy_errors)

    def test_prepare_ci_deterministic_env_isolates_offline_headless_session(self) -> None:
        import json
        import tempfile

        with tempfile.TemporaryDirectory() as tmp:
            irori_home = Path(tmp) / "home"
            env = idle_cost.prepare_ci_deterministic_env(
                irori_home,
                {
                    "DISPLAY": ":99",
                    "WAYLAND_DISPLAY": "wayland-0",
                    "MANGOHUD": "1",
                    "GALLIUM_HUD": "fps",
                },
                seed_settings=True,
                lavapipe_icd="/usr/share/vulkan/icd.d/lvp_icd.x86_64.json",
                has_dri=False,
            )
            self.assertNotIn("WAYLAND_DISPLAY", env)
            self.assertNotIn("MANGOHUD", env)
            self.assertNotIn("GALLIUM_HUD", env)
            self.assertEqual(env["IRORI_HOME"], str(irori_home))
            self.assertEqual(env["HOME"], str(irori_home / "user"))
            self.assertEqual(env["VK_ICD_FILENAMES"], "/usr/share/vulkan/icd.d/lvp_icd.x86_64.json")
            self.assertEqual(env["VK_DRIVER_FILES"], "/usr/share/vulkan/icd.d/lvp_icd.x86_64.json")

            settings = json.loads((irori_home / "config/settings.json").read_text(encoding="utf-8"))
            self.assertEqual(settings["iroriNetworkMode"], "offline")
            self.assertFalse(settings["iroriCheckForAppUpdates"])
            self.assertFalse(settings["checkForUpdatesOnStartup"])
            self.assertTrue(settings["iroriUi"]["reduceMotion"])


if __name__ == "__main__":
    unittest.main()
