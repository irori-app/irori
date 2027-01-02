"""Offline unit tests for .github/scripts/ci_rust_cache.py."""

from __future__ import annotations

from contextlib import redirect_stdout
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import ci_rust_cache  # noqa: E402


def _write_fake_repo(root: Path, *, ws_version: str = "1.7.1", gpui_body: str = "pub fn a() {}") -> None:
    (root / ".cargo").mkdir(parents=True, exist_ok=True)
    (root / ".cargo" / "config.toml").write_text("[build]\n", encoding="utf-8")
    (root / "rust-toolchain.toml").write_text('[toolchain]\nchannel = "1.95"\n', encoding="utf-8")
    (root / "Cargo.toml").write_text(
        f"""\
[workspace]
resolver = "2"
members = ["crates/core"]
exclude = ["crates/gpui-pre", "fuzz"]

[workspace.package]
version = "{ws_version}"

[patch.crates-io]
gpui-pre = {{ path = "crates/gpui-pre" }}

[profile.ci]
opt-level = 0
codegen-units = 16
""",
        encoding="utf-8",
    )
    (root / "Cargo.lock").write_text(
        f"""\
version = 4

[[package]]
name = "irori-core"
version = "{ws_version}"
dependencies = ["serde", "gpui-pre"]

[[package]]
name = "gpui-pre"
version = "0.3.9"

[[package]]
name = "serde"
version = "1.0.230"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aaaa"
""",
        encoding="utf-8",
    )
    (root / "crates" / "gpui-pre" / "src").mkdir(parents=True, exist_ok=True)
    (root / "crates" / "gpui-pre" / "Cargo.toml").write_text(
        '[package]\nname = "gpui-pre"\nversion = "0.3.9"\n',
        encoding="utf-8",
    )
    (root / "crates" / "gpui-pre" / "src" / "lib.rs").write_text(gpui_body, encoding="utf-8")
    (root / "fuzz").mkdir(parents=True, exist_ok=True)
    (root / "fuzz" / "Cargo.toml").write_text('[package]\nname = "fuzz"\n', encoding="utf-8")


class CiRustCacheKeyTests(unittest.TestCase):
    def test_key_ignores_workspace_version_bump_and_fuzz_edits(self) -> None:
        env = {"RUNNER_OS": "Linux", "RUNNER_ARCH": "X64", "RUSTFLAGS": "-C link-arg=-fuse-ld=mold"}
        with tempfile.TemporaryDirectory() as tmp1, tempfile.TemporaryDirectory() as tmp2:
            r1, r2 = Path(tmp1), Path(tmp2)
            _write_fake_repo(r1, ws_version="1.7.1")
            _write_fake_repo(r2, ws_version="1.7.2")
            (r2 / "fuzz" / "target_extra.rs").write_text("fn main() {}", encoding="utf-8")

            k1, rk1 = ci_rust_cache.compute_cache_keys(r1, env=env, rustc_id="1.95.0|x86_64|abc")
            k2, rk2 = ci_rust_cache.compute_cache_keys(r2, env=env, rustc_id="1.95.0|x86_64|abc")
            self.assertEqual(k1, k2)
            self.assertEqual(rk1, rk2)
            self.assertTrue(k1.startswith("ci-rust-deps-v6-Linux-X64-"))
            self.assertTrue(k1.startswith(rk1))

    def test_key_rotates_on_vendored_gpui_or_profile_or_lockfile_change(self) -> None:
        env = {"RUNNER_OS": "macOS", "RUNNER_ARCH": "X64"}
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_fake_repo(root, gpui_body="pub fn a() {}")
            base_key, base_rk = ci_rust_cache.compute_cache_keys(
                root, env=env, rustc_id="1.95.0|x86_64|abc"
            )

            # Edit inside vendored excluded crate must rotate deps hash, keeping restore_key stable.
            (root / "crates" / "gpui-pre" / "src" / "lib.rs").write_text(
                "pub fn a() { let _ = 1; }", encoding="utf-8"
            )
            gpui_key, gpui_rk = ci_rust_cache.compute_cache_keys(
                root, env=env, rustc_id="1.95.0|x86_64|abc"
            )
            self.assertNotEqual(base_key, gpui_key)
            self.assertEqual(base_rk, gpui_rk)

            # Edit in [profile.ci] must also rotate deps hash.
            cargo_toml = root / "Cargo.toml"
            cargo_toml.write_text(
                cargo_toml.read_text(encoding="utf-8") + "\n[profile.ci.package.serde]\nopt-level = 2\n",
                encoding="utf-8",
            )
            profile_key, _ = ci_rust_cache.compute_cache_keys(
                root, env=env, rustc_id="1.95.0|x86_64|abc"
            )
            self.assertNotEqual(gpui_key, profile_key)

            # Edit in linker env var must rotate restore_key too.
            win_env = {
                "RUNNER_OS": "Windows",
                "RUNNER_ARCH": "X64",
                "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER": "rust-lld.exe",
            }
            win_key, win_rk = ci_rust_cache.compute_cache_keys(
                root, env=win_env, rustc_id="1.95.0|x86_64|abc"
            )
            self.assertNotEqual(gpui_rk, win_rk)
            self.assertTrue(win_key.startswith("ci-rust-deps-v6-Windows-X64-"))

    def test_cli_key_writes_github_output(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "repo"
            root.mkdir()
            _write_fake_repo(root)
            out_file = Path(tmp) / "github_output"
            with (
                mock.patch.dict(
                    os.environ,
                    {"GITHUB_OUTPUT": str(out_file), "RUNNER_OS": "Linux", "RUNNER_ARCH": "X64"},
                    clear=False,
                ),
                mock.patch.object(ci_rust_cache, "_rustc_identity", return_value="1.95.0|x86_64|abc"),
                redirect_stdout(io.StringIO()),
            ):
                rc = ci_rust_cache.main(["--root", str(root), "key"])
            self.assertEqual(rc, 0)
            lines = out_file.read_text(encoding="utf-8").splitlines()
            self.assertEqual(len(lines), 2)
            self.assertTrue(lines[0].startswith("key=ci-rust-deps-v6-Linux-X64-"))
            self.assertTrue(lines[1].startswith("restore_key=ci-rust-deps-v6-Linux-X64-"))

    def test_normalize_vendored_mtimes_is_opt_in_and_content_derived(self) -> None:
        env = {"RUNNER_OS": "Linux", "RUNNER_ARCH": "X64"}
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_fake_repo(root, gpui_body="pub fn a() {}")
            src = root / "crates" / "gpui-pre" / "src" / "lib.rs"
            before_ns = src.stat().st_mtime_ns

            # Default mode is strictly read-only.
            ci_rust_cache.compute_cache_keys(root, env=env, rustc_id="1.95.0|x86_64|abc")
            self.assertEqual(src.stat().st_mtime_ns, before_ns)

            # Opt-in normalization stamps deterministic microsecond-aligned past mtime.
            ci_rust_cache.compute_cache_keys(
                root, env=env, rustc_id="1.95.0|x86_64|abc", normalize_vendored_mtimes=True
            )
            norm1 = src.stat().st_mtime_ns
            self.assertEqual(norm1 % 1_000, 0)
            self.assertNotEqual(norm1, before_ns)

            # Resetting mtime (as actions/checkout does) and re-normalizing yields exact match.
            os.utime(src, ns=(before_ns, before_ns))
            ci_rust_cache.compute_cache_keys(
                root, env=env, rustc_id="1.95.0|x86_64|abc", normalize_vendored_mtimes=True
            )
            self.assertEqual(src.stat().st_mtime_ns, norm1)

            # Editing 1 byte must change the content-derived mtime so Cargo always rebuilds.
            src.write_text("pub fn a() { let _ = 2; }", encoding="utf-8")
            ci_rust_cache.compute_cache_keys(
                root, env=env, rustc_id="1.95.0|x86_64|abc", normalize_vendored_mtimes=True
            )
            self.assertNotEqual(src.stat().st_mtime_ns, norm1)


class CiRustCacheCleanTests(unittest.TestCase):
    def test_clean_preserves_external_and_vendored_gpui_and_prunes_workspace_and_tests(self) -> None:
        kept_packages = [
            {
                "id": "path+gpui-pre",
                "name": "gpui-pre",
                "version": "0.3.9",
                "links": None,
                "targets": [
                    {"name": "gpui_pre", "kind": ["lib"]},
                    {"name": "action_macros", "kind": ["test"]},
                ],
            },
            {
                "id": "registry+gpui-pre-macros",
                "name": "gpui-pre-macros",
                "version": "0.3.9",
                "links": None,
                "targets": [{"name": "gpui_pre_macros", "kind": ["proc-macro"]}],
            },
            {
                "id": "registry+image",
                "name": "image",
                "version": "0.25.0",
                "links": None,
                "targets": [{"name": "image", "kind": ["lib"]}],
            },
            {
                "id": "registry+libsqlite3-sys",
                "name": "libsqlite3-sys",
                "version": "0.37.0",
                "links": "sqlite3",
                "targets": [
                    {"name": "libsqlite3_sys", "kind": ["lib"]},
                    {"name": "build-script-build", "kind": ["custom-build"]},
                ],
            },
        ]

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            profile = root / "target" / "ci"
            deps = profile / "deps"
            build = profile / "build"
            fp = profile / ".fingerprint"
            doc = profile / "doc"
            for d in (deps, build, fp, doc):
                d.mkdir(parents=True)

            # Top-level junk that must be removed.
            (profile / "irori").write_bytes(b"ELF" * 10)
            (profile / "irori.d").write_text("deps", encoding="utf-8")
            (profile / ".cargo-lock").write_bytes(b"")
            (doc / "index.html").write_text("<html/>", encoding="utf-8")
            (profile / "CACHEDIR.TAG").write_text("Signature", encoding="utf-8")

            # deps/ entries: kept vendored + external + proc-macro (Unix + Windows).
            keep_dep_files = [
                deps / "libgpui_pre-1111222233334444.rlib",
                deps / "libgpui_pre-1111222233334444.rmeta",
                deps / "gpui_pre-1111222233334444.d",
                deps / "libgpui_pre_macros-aaaa111122223333.so",
                deps / "gpui_pre_macros-aaaa111122223333.dll",
                deps / "gpui_pre_macros-aaaa111122223333.dll.lib",
                deps / "gpui_pre_macros-aaaa111122223333.pdb",
                deps / "libimage-9999888877776666.rlib",
                deps / "liblibsqlite3_sys-5555444433332222.rlib",
            ]
            # deps/ entries that MUST be removed (workspace crates + test binaries,
            # including one whose filename collides with `image`!).
            drop_dep_files = [
                deps / "libirori_core-1234567890abcdef.rlib",
                deps / "irori-1234567890abcdef",
                deps / "irori-1234567890abcdef.exe",
                deps / "action_macros-1234567890abcdef",
                deps / "galaxy_service-1234567890abcdef",
                deps / "image-1234567890abcdef",
                deps / "image-1234567890abcdef.exe",
            ]
            for f in (*keep_dep_files, *drop_dep_files):
                f.write_bytes(b"data")

            # build/ and .fingerprint/ entries (v1 hashed and v2 directory forms).
            (build / "libsqlite3-sys-5555444433332222").mkdir()
            (build / "irori-1234567890abcdef").mkdir()
            (fp / "gpui-pre-1111222233334444").mkdir()
            (fp / "gpui-pre").mkdir()
            (fp / "irori-core-1234567890abcdef").mkdir()

            stats = ci_rust_cache.clean_target_profile(profile, kept_packages)
            self.assertGreater(stats["kept_entries"], 0)
            self.assertGreater(stats["removed_entries"], 0)

            self.assertFalse((profile / "irori").exists())
            self.assertFalse((profile / ".cargo-lock").exists())
            self.assertFalse(doc.exists())
            self.assertTrue((profile / "CACHEDIR.TAG").is_file())

            for f in keep_dep_files:
                self.assertTrue(f.is_file(), f"expected kept dep file: {f.name}")
            for f in drop_dep_files:
                self.assertFalse(f.exists(), f"expected pruned dep file: {f.name}")

            self.assertTrue((build / "libsqlite3-sys-5555444433332222").is_dir())
            self.assertFalse((build / "irori-1234567890abcdef").exists())
            self.assertTrue((fp / "gpui-pre-1111222233334444").is_dir())
            self.assertTrue((fp / "gpui-pre").is_dir())
            self.assertFalse((fp / "irori-core-1234567890abcdef").exists())

            # Registry cleanup: keep only current `.crate` archives and `-sys` sources.
            cargo_home = root / ".cargo"
            reg_cache = cargo_home / "registry" / "cache" / "index.crates.io-1234"
            reg_src = cargo_home / "registry" / "src" / "index.crates.io-1234"
            reg_cache.mkdir(parents=True)
            reg_src.mkdir(parents=True)
            (cargo_home / "credentials.toml").write_text("secret", encoding="utf-8")
            (reg_cache / "image-0.25.0.crate").write_bytes(b"ok")
            (reg_cache / "stale-0.1.0.crate").write_bytes(b"old")
            (reg_src / "libsqlite3-sys-0.37.0").mkdir()
            (reg_src / "image-0.25.0").mkdir()

            c_stats = ci_rust_cache.clean_cargo_home(cargo_home, kept_packages)
            self.assertEqual(c_stats["removed_entries"], 3)
            self.assertFalse((cargo_home / "credentials.toml").exists())
            self.assertTrue((reg_cache / "image-0.25.0.crate").is_file())
            self.assertFalse((reg_cache / "stale-0.1.0.crate").exists())
            self.assertTrue((reg_src / "libsqlite3-sys-0.37.0").is_dir())
            self.assertFalse((reg_src / "image-0.25.0").exists())

    def test_load_kept_packages_uses_utf8_offline_host_filtered_metadata(self) -> None:
        calls: list[tuple[list[str], str | None]] = []

        def fake_check_output(cmd: list[str], **kwargs: object) -> str:
            calls.append((cmd, kwargs.get("encoding")))  # type: ignore[arg-type]
            if "--no-deps" in cmd:
                return '{"workspace_members": ["ws#irori"]}'
            return (
                '{"packages": ['
                '{"id": "ws#irori", "name": "irori", "targets": []},'
                '{"id": "path#gpui-pre", "name": "gpui-pre", "targets": []}'
                ']}'
            )

        with mock.patch.object(ci_rust_cache.subprocess, "check_output", side_effect=fake_check_output):
            kept = ci_rust_cache.load_kept_packages(
                Path("."), host_triple="x86_64-pc-windows-msvc"
            )
        self.assertEqual([p["name"] for p in kept], ["gpui-pre"])
        self.assertEqual(len(calls), 2)
        for cmd, enc in calls:
            self.assertEqual(enc, "utf-8")
            self.assertIn("--locked", cmd)
            self.assertIn("--offline", cmd)
        self.assertIn("--filter-platform", calls[1][0])
        self.assertIn("x86_64-pc-windows-msvc", calls[1][0])
        self.assertNotIn("--all-features", calls[1][0])

    def test_load_kept_packages_drop_vendored_excludes_vendored_and_dependents(self) -> None:
        def fake_check_output(cmd: list[str], **kwargs: object) -> str:
            if "--no-deps" in cmd:
                return '{"workspace_members": ["ws#irori"]}'
            return json.dumps(
                {
                    "packages": [
                        {"id": "ws#irori", "name": "irori", "source": None, "targets": []},
                        {"id": "path#gpui-pre", "name": "gpui-pre", "source": None, "targets": []},
                        {
                            "id": "reg#gpui-kit",
                            "name": "gpui-kit",
                            "source": "registry+https://github.com/rust-lang/crates.io-index",
                            "targets": [],
                        },
                        {
                            "id": "reg#image",
                            "name": "image",
                            "source": "registry+https://github.com/rust-lang/crates.io-index",
                            "targets": [],
                        },
                    ],
                    "resolve": {
                        "nodes": [
                            {"id": "ws#irori", "dependencies": ["reg#gpui-kit", "reg#image"]},
                            {"id": "reg#gpui-kit", "dependencies": ["path#gpui-pre"]},
                            {"id": "path#gpui-pre", "dependencies": []},
                            {"id": "reg#image", "dependencies": []},
                        ]
                    },
                }
            )

        with mock.patch.object(ci_rust_cache.subprocess, "check_output", side_effect=fake_check_output):
            kept = ci_rust_cache.load_kept_packages(
                Path("."), host_triple="x86_64-unknown-linux-gnu", drop_vendored=True
            )
        self.assertEqual([p["name"] for p in kept], ["image"])


if __name__ == "__main__":
    unittest.main()
