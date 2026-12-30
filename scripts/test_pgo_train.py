"""Offline unit tests for scripts/pgo_train.py and scripts/pgo_build.py."""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import pgo_build  # noqa: E402
import pgo_train  # noqa: E402


class PgoTrainTests(unittest.TestCase):
    def test_seed_training_profile_creates_offline_library_and_art(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            irori_home = Path(tmp) / "irori"
            names = pgo_train.seed_training_profile(irori_home, 12)
            self.assertEqual(len(names), 12)

            lib = json.loads(
                (irori_home / "config" / "stores" / "sideload" / "library.json").read_text()
            )
            self.assertEqual(len(lib["apps"]), 12)
            first = lib["apps"][0]
            self.assertTrue(Path(first["cover_art"]).is_file())
            self.assertTrue(Path(first["background_art"]).is_file())
            self.assertTrue(Path(first["cover_art"]).read_bytes().startswith(b"\x89PNG\r\n\x1a\n"))

            settings = json.loads((irori_home / "config" / "settings.json").read_text())
            self.assertEqual(settings["iroriNetworkMode"], "offline")
            self.assertFalse(settings["checkForUpdatesOnStartup"])
            self.assertFalse(settings["iroriCheckForAppUpdates"])
            self.assertEqual(settings["iroriUi"]["libraryLayout"], "grid")
            self.assertTrue((irori_home / "config" / "state" / "onboarding-done").is_file())

    def test_build_isolated_env_redirects_home_and_strips_overlays(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            home = root / "home"
            irori_home = root / "irori-home"
            profraw = root / "profraw"
            home.mkdir()
            profraw.mkdir()

            with mock.patch.dict(
                "os.environ",
                {"MANGOHUD": "1", "WAYLAND_DISPLAY": "wayland-0"},
                clear=False,
            ):
                env = pgo_train.build_isolated_env(home, irori_home, profraw)
            self.assertEqual(env["HOME"], str(home))
            self.assertEqual(env["IRORI_HOME"], str(irori_home))
            self.assertNotIn("MANGOHUD", env)
            self.assertNotIn("WAYLAND_DISPLAY", env)
            self.assertTrue(env["LLVM_PROFILE_FILE"].startswith(str(profraw)))

    def test_merge_profraws_rejects_empty_dir(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            profraw = root / "profraw"
            profraw.mkdir()
            # Zero-byte file must be ignored and trigger an explicit error.
            (profraw / "empty.profraw").write_bytes(b"")
            with self.assertRaises(RuntimeError):
                pgo_train.merge_profraws(profraw, root / "merged.profdata", Path("/bin/true"))

    def test_glibc_dt_relr_gate(self) -> None:
        self.assertFalse(pgo_build.glibc_supports_dt_relr(None))
        self.assertFalse(pgo_build.glibc_supports_dt_relr((2, 35)))
        self.assertTrue(pgo_build.glibc_supports_dt_relr((2, 36)))
        self.assertTrue(pgo_build.glibc_supports_dt_relr((2, 39)))
        self.assertTrue(pgo_build.glibc_supports_dt_relr((2, 41)))

    def test_encoded_rustflags_preserves_paths_with_spaces(self) -> None:
        profdata = Path("/tmp/dir with spaces/merged.profdata")
        lld_args = ["-C", "link-arg=-B/opt/rust lld/gcc-ld", "-C", "link-arg=-fuse-ld=lld"]
        stage1 = pgo_build.build_stage1_flags(Path("/tmp/dir with spaces/profraw"), lld_args)
        encoded1 = pgo_build.encode_rustflags(stage1)
        self.assertIn("profile-generate=/tmp/dir with spaces/profraw", encoded1.split("\x1f"))
        self.assertIn("llvm-args=-pgo-temporal-instrumentation", encoded1.split("\x1f"))
        self.assertFalse(any(t.startswith("link-arg=-Wl,-T,") for t in encoded1.split("\x1f")))

        eh_script = Path("/tmp/dir with spaces/discard-eh-frame.ld")
        stage3_no_relr = pgo_build.build_stage3_flags(
            profdata, lld_args, use_dt_relr=False, eh_frame_script=eh_script
        )
        tokens_no_relr = pgo_build.encode_rustflags(stage3_no_relr).split("\x1f")
        self.assertIn(f"profile-use={profdata}", tokens_no_relr)
        self.assertIn(f"link-arg=-Wl,-T,{eh_script}", tokens_no_relr)
        self.assertIn(f"link-arg=-Wl,--irpgo-profile={profdata}", tokens_no_relr)
        self.assertIn("link-arg=-Wl,--bp-startup-sort=function", tokens_no_relr)
        self.assertIn("link-arg=-Wl,--call-graph-profile-sort=cdsort", tokens_no_relr)
        self.assertNotIn("link-arg=-Wl,-z,pack-relative-relocs", tokens_no_relr)
        self.assertTrue(pgo_build.EH_FRAME_LINKER_SCRIPT.is_file())

        stage3_relr = pgo_build.build_stage3_flags(profdata, lld_args, use_dt_relr=True)
        self.assertIn(
            "link-arg=-Wl,-z,pack-relative-relocs",
            pgo_build.encode_rustflags(stage3_relr).split("\x1f"),
        )

    def test_pgo_build_removes_stage1_target_dir_and_preserves_host_release_dir(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target_dir = root / "target"
            gen_dir = root / "target-pgo-gen"
            host_triple = "x86_64-unknown-linux-gnu"
            triple_dir = target_dir / host_triple
            # Simulate pre-built helpers and host proc-macros in target/release/.
            helper_bin = target_dir / "release" / "irori-sign-in"
            host_sentinel = target_dir / "release" / "build" / "sentinel"
            host_sentinel.parent.mkdir(parents=True, exist_ok=True)
            helper_bin.write_bytes(b"helper")
            host_sentinel.write_bytes(b"host-artifact")

            stage_calls: list[tuple[str, bool, bool, bool]] = []
            cargo_count = 0

            def fake_run(cmd: list[str], *, cwd: Path, env: dict[str, str] | None = None, check: bool = False) -> None:
                nonlocal cargo_count
                if cmd[0] == "cargo" and env is not None:
                    cargo_count += 1
                    self.assertIn("--target", cmd)
                    self.assertEqual(cmd[cmd.index("--target") + 1], host_triple)
                    self.assertEqual(env.get("CARGO_TARGET_DIR"), str(target_dir))
                    out_dir = triple_dir / "release"
                    out_dir.mkdir(parents=True, exist_ok=True)
                    if cargo_count == 1:
                        self.assertEqual(env.get("CARGO_PROFILE_RELEASE_STRIP"), "none")
                        (out_dir / "irori").write_bytes(b"fake-gen")
                        stage_calls.append(("stage1", triple_dir.exists(), "RUSTFLAGS" in env, host_sentinel.is_file()))
                    else:
                        # Before stage 3 runs, stage 1 triple_dir was cleaned while host artifacts survived.
                        self.assertFalse((out_dir / "irori").exists())
                        (out_dir / "irori").write_bytes(b"fake-final")
                        stage_calls.append(("stage3", helper_bin.is_file(), "RUSTFLAGS" in env, host_sentinel.is_file()))
                elif len(cmd) >= 2 and cmd[1].endswith("pgo_train.py"):
                    bin_idx = cmd.index("--binary") + 1
                    self.assertEqual(Path(cmd[bin_idx]), triple_dir / "release" / "irori")
                    out_idx = cmd.index("--output") + 1
                    Path(cmd[out_idx]).write_bytes(b"profdata")
                    stage_calls.append(("stage2", triple_dir.exists(), False, host_sentinel.is_file()))

            with (
                mock.patch.object(pgo_build, "resolve_lld_link_args", return_value=["-C", "link-arg=-fuse-ld=lld"]),
                mock.patch.object(pgo_build, "resolve_host_triple", return_value=host_triple),
                mock.patch.object(pgo_train, "find_llvm_profdata", return_value=Path("/usr/bin/llvm-profdata")),
                mock.patch.object(pgo_build.subprocess, "run", side_effect=fake_run),
                mock.patch.dict("os.environ", {"RUSTFLAGS": "-C link-arg=-fuse-ld=lld"}, clear=False),
            ):
                rc = pgo_build.main(
                    [
                        "--target-dir",
                        str(target_dir),
                        "--gen-target-dir",
                        str(gen_dir),
                        "--no-dt-relr",
                    ]
                )
            self.assertEqual(rc, 0)
            self.assertEqual(
                stage_calls,
                [
                    ("stage1", True, False, True),
                    ("stage2", True, False, True),
                    ("stage3", True, False, True),
                ],
            )
            self.assertEqual((target_dir / "release" / "irori").read_bytes(), b"fake-final")
            self.assertTrue(helper_bin.is_file())
            self.assertTrue(host_sentinel.is_file())
            self.assertFalse(triple_dir.exists())

    def test_pgo_build_forwards_optional_rustc_wrapper_and_cmake_launchers(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target_dir = root / "target"
            gen_dir = root / "target-pgo-gen"
            host_triple = "x86_64-unknown-linux-gnu"
            seen_envs: list[tuple[str, str, str, str, bool]] = []

            def fake_run(cmd: list[str], *, cwd: Path, env: dict[str, str] | None = None, check: bool = False) -> None:
                if cmd[0] == "cargo" and env is not None:
                    seen_envs.append((
                        env.get("RUSTC_WRAPPER", "<missing>"),
                        env.get("CMAKE_C_COMPILER_LAUNCHER", "<missing>"),
                        env.get("CMAKE_CXX_COMPILER_LAUNCHER", "<missing>"),
                        env.get("SCCACHE_IDLE_TIMEOUT", "<missing>"),
                        " " in env.get("CC", ""),
                    ))
                    out_dir = Path(env["CARGO_TARGET_DIR"]) / host_triple / "release"
                    out_dir.mkdir(parents=True, exist_ok=True)
                    (out_dir / "irori").write_bytes(b"fake")
                elif len(cmd) >= 2 and cmd[1].endswith("pgo_train.py"):
                    out_idx = cmd.index("--output") + 1
                    Path(cmd[out_idx]).write_bytes(b"profdata")

            with (
                mock.patch.object(pgo_build, "resolve_lld_link_args", return_value=["-C", "link-arg=-fuse-ld=lld"]),
                mock.patch.object(pgo_build, "resolve_host_triple", return_value=host_triple),
                mock.patch.object(pgo_train, "find_llvm_profdata", return_value=Path("/usr/bin/llvm-profdata")),
                mock.patch.object(pgo_build.subprocess, "run", side_effect=fake_run),
                mock.patch.dict("os.environ", {"CC": "cc"}, clear=False),
            ):
                rc = pgo_build.main(
                    [
                        "--target-dir",
                        str(target_dir),
                        "--gen-target-dir",
                        str(gen_dir),
                        "--rustc-wrapper",
                        "sccache",
                        "--no-dt-relr",
                    ]
                )
            self.assertEqual(rc, 0)
            self.assertEqual(
                seen_envs,
                [
                    ("sccache", "sccache", "sccache", "0", False),
                    ("sccache", "sccache", "sccache", "0", False),
                ],
            )

    def test_pgo_build_fails_fast_when_llvm_profdata_is_missing(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            with (
                mock.patch.object(pgo_build, "resolve_lld_link_args", return_value=["-C", "link-arg=-fuse-ld=lld"]),
                mock.patch.object(pgo_train, "find_llvm_profdata", side_effect=FileNotFoundError("missing llvm-profdata")),
                mock.patch.object(pgo_build.subprocess, "run") as run_mock,
            ):
                with self.assertRaises(FileNotFoundError):
                    pgo_build.main(["--target-dir", str(root / "target"), "--no-dt-relr"])
            run_mock.assert_not_called()

    def test_start_xvfb_reads_displayfd_and_reports_startup_errors(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            fake_xvfb = root / "fake-xvfb.sh"
            fake_xvfb.write_text(
                "#!/bin/sh\n"
                "fd=\"$2\"\n"
                "printf '107\\n' >&\"$fd\"\n"
                "sleep 30\n",
                encoding="utf-8",
            )
            fake_xvfb.chmod(0o755)
            proc, display = pgo_train._start_xvfb(str(fake_xvfb), root / "xvfb.stderr")
            try:
                self.assertEqual(display, ":107")
            finally:
                pgo_train._stop_cleanly(proc, timeout=3.0)

            bad_xvfb = root / "bad-xvfb.sh"
            bad_xvfb.write_text("#!/bin/sh\necho 'boom' >&2\nexit 1\n", encoding="utf-8")
            bad_xvfb.chmod(0o755)
            with self.assertRaisesRegex(RuntimeError, "boom"):
                pgo_train._start_xvfb(str(bad_xvfb), root / "bad.stderr")


if __name__ == "__main__":
    unittest.main()
