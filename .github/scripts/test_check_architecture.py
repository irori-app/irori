import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parents[1]
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from check_architecture import (  # noqa: E402
    ALLOCATOR_REL,
    CRATE_LOC_BASELINE_REL,
    CRATE_LOC_CEILING,
    FEATURE_STORE_DEPS_BASELINE_REL,
    FORBID_UNSAFE_CRATES,
    HUB_API_BASELINE_REL,
    HUB_COUPLING_BASELINE_REL,
    INTEGRATION_TESTS_BASELINE_REL,
    LARGE_FN_BASELINE_REL,
    LINT_SUPPRESSIONS_BASELINE_REL,
    SERVICES_API_BASELINE_REL,
    SILENT_DISCARD_BASELINE_REL,
    UI_SPAWN_BASELINE_REL,
    VIEW_IO_BASELINE_REL,
    check_repo,
    tighten_baselines,
)


def _write(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


def _write_root(root: Path, exclude: list[str] | None = None, extra: str = "") -> None:
    excl = json.dumps(exclude or [])
    _write(
        root / "Cargo.toml",
        f'[workspace]\nresolver = "2"\nmembers = ["crates/*"]\nexclude = {excl}\n{extra}',
    )


def _write_crate(root: Path, name_dir: str, pkg: str, deps: str = "") -> None:
    body = f'[package]\nname = "{pkg}"\nversion = "0.1.0"\nedition = "2024"\n'
    if deps:
        body += f"\n{deps}\n"
    _write(root / "crates" / name_dir / "Cargo.toml", body)
    lib_src = "//! Crate.\n"
    if f"crates/{name_dir}" in FORBID_UNSAFE_CRATES:
        lib_src += "\n#![forbid(unsafe_code)]\n"
    _write(root / "crates" / name_dir / "src" / "lib.rs", lib_src)


class CheckArchitectureTests(unittest.TestCase):
    def test_live_repository_passes(self) -> None:
        problems = check_repo(REPO_ROOT)
        self.assertEqual(problems, [], "\n".join(problems))

    def test_enforces_five_layer_dag_and_classification(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "core", "irori-core")
            _write_crate(root, "epic", "irori-epic-api")
            _write_crate(root, "rtss", "irori-rtss", '[dependencies]\nirori-core = { path = "../core" }')
            _write_crate(root, "windows-sandbox", "irori-windows-sandbox", '[dependencies]\nirori-core = { path = "../core" }')
            _write_crate(root, "platform", "irori-platform", '[dependencies]\nirori-core = { path = "../core" }')
            _write_crate(root, "gamepad", "irori-gamepad", '[dependencies]\nirori-core = { path = "../core" }')
            _write_crate(root, "store-epic", "irori-epic")
            _write_crate(
                root,
                "services",
                "irori-services",
                '[dependencies]\n'
                'irori-core = { path = "../core" }\n'
                'irori-rtss = { path = "../rtss" }\n'
                'irori-windows-sandbox = { path = "../windows-sandbox" }\n'
                'irori-platform = { path = "../platform" }\n',
            )
            _write_crate(root, "ui", "irori-ui", '[dependencies]\nirori-gamepad = { path = "../gamepad" }')
            _write_crate(root, "feature-bigpicture", "irori-bigpicture")
            _write_crate(root, "feature-settings", "irori-settings")
            _write_crate(root, "sign-in", "irori-sign-in")
            self.assertEqual(check_repo(root), [])

            # Inject illegal edges + unclassified crate
            _write_crate(root, "epic", "irori-epic-api", '[dependencies]\nirori-core = { path = "../core" }')
            _write_crate(root, "rtss", "irori-rtss", '[dependencies]\nirori-epic = { path = "../store-epic" }')
            _write_crate(root, "windows-sandbox", "irori-windows-sandbox", '[dependencies]\nirori-services = { path = "../services" }')
            _write_crate(root, "platform", "irori-platform", '[dependencies]\nirori-bigpicture = { path = "../feature-bigpicture" }')
            _write_crate(root, "gamepad", "irori-gamepad", '[dependencies]\nirori-ui = { path = "../ui" }')
            _write_crate(root, "services", "irori-services", '[dependencies]\nirori-epic = { path = "../store-epic" }')
            _write_crate(
                root,
                "feature-bigpicture",
                "irori-bigpicture",
                '[dependencies]\nirori-epic = { path = "../store-epic" }',
            )
            _write_crate(
                root,
                "feature-settings",
                "irori-settings",
                '[dependencies]\nirori-bigpicture = { path = "../feature-bigpicture" }',
            )
            _write_crate(
                root,
                "feature-library",
                "irori-library",
                '[dependencies]\nirori-settings = { path = "../feature-settings" }',
            )
            _write_crate(root, "sign-in", "irori-sign-in", '[dependencies]\nirori-core = { path = "../core" }')
            _write_crate(root, "mystery", "irori-mystery")

            joined = "\n".join(check_repo(root))
            self.assertIn("protocol crate must not depend on core", joined)
            self.assertIn("crates/rtss/Cargo.toml: domain crate must not depend on store/services/UI (found: irori-epic)", joined)
            self.assertIn("crates/windows-sandbox/Cargo.toml: domain crate must not depend on store/services/UI (found: irori-services)", joined)
            self.assertIn("crates/platform/Cargo.toml: domain crate must not depend on store/services/UI (found: irori-bigpicture)", joined)
            self.assertIn("crates/gamepad/Cargo.toml: domain crate must not depend on store/services/UI (found: irori-ui)", joined)
            self.assertIn("services facade must not depend on store-*", joined)
            self.assertIn("irori-bigpicture must stay decoupled from store-*", joined)
            self.assertIn("crates/feature-settings/Cargo.toml: feature crates must stay independent (found: irori-bigpicture)", joined)
            self.assertIn("crates/feature-library/Cargo.toml: feature crates must stay independent (found: irori-settings)", joined)
            self.assertIn("standalone helper crate must have zero workspace deps", joined)
            self.assertIn("crates/mystery/Cargo.toml: active crate is not assigned to a layer", joined)

    def test_enforces_linux_invariants(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(
                root,
                "irori",
                "irori",
                '[target.\'cfg(target_os = "linux")\'.dependencies]\n'
                'zbus = { version = "5", default-features = false, features = ["async-io"] }\n',
            )
            self.assertEqual(check_repo(root), [])

            _write_crate(
                root,
                "irori",
                "irori",
                '[dependencies]\n'
                'zbus = { version = "5", default-features = false, features = ["tokio"] }\n'
                'ashpd = "0.13"\n'
                'webkit2gtk = "=2.0.1"\n',
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("must never depend directly on webkit2gtk", joined)
            self.assertIn("must not enable the `tokio` feature", joined)
            self.assertIn("must specify `default-features = false`", joined)

    def test_linux_invariants_resolve_workspace_dependencies(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            safe_ws = (
                "\n[workspace.dependencies]\n"
                'zbus = { version = "5", default-features = false, features = ["async-io"] }\n'
            )
            _write_root(root, extra=safe_ws)
            _write_crate(root, "irori", "irori", "[dependencies]\nzbus = { workspace = true }\n")
            self.assertEqual(check_repo(root), [])

            # A member cannot add the tokio backend on top of a safe workspace entry.
            _write_crate(
                root,
                "irori",
                "irori",
                '[dependencies]\nzbus = { workspace = true, features = ["tokio"] }\n',
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("`zbus` must not enable the `tokio` feature", joined)
            self.assertNotIn("must specify `default-features = false`", joined)

            # A workspace entry with default features (or tokio) fails through `workspace = true`.
            _write_root(
                root,
                extra='\n[workspace.dependencies]\nzbus = "5"\nashpd = { version = "0.13", features = ["tokio"] }\n',
            )
            _write_crate(
                root,
                "services",
                "irori-services",
                "[dependencies]\nzbus = { workspace = true }\nashpd = { workspace = true, default-features = false }\n",
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("crates/services/Cargo.toml: `zbus` must specify `default-features = false`", joined)
            self.assertIn("crates/services/Cargo.toml: `ashpd` must specify `default-features = false`", joined)
            self.assertIn("crates/services/Cargo.toml: `ashpd` must not enable the `tokio` feature", joined)

    def test_detects_orphan_i18n_keys_and_allows_dynamic_prefixes(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "ui", "irori-ui")
            _write_crate(root, "feature-hud", "irori-hud")
            _write(root / "crates/ui/src/lib.rs", '//! UI.\npub const K: &str = "ui.used";\n')
            _write(
                root / "crates/feature-hud/src/lib.rs",
                '//! HUD.\npub const H: &str = "settings.hud.used";\n',
            )
            _write(
                root / "crates/ui/locales/en.json",
                json.dumps({
                    "ui.used": "Used",
                    "settings.presets.builtin.demo.name": "Demo",
                    "ui.orphan_key": "Unused",
                }),
            )
            _write(
                root / "crates/feature-hud/locales/en.json",
                '{\n'
                '  "settings.hud.used": "HUD",\n'
                '  "settings.hud.used": "HUD duplicate",\n'
                '  "ui.used": "Duplicate across catalogs",\n'
                '  "settings.hud.orphan": "Unused HUD"\n'
                '}\n',
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("orphan localization key `ui.orphan_key`", joined)
            self.assertIn("crates/feature-hud/locales/en.json: orphan localization key `settings.hud.orphan`", joined)
            self.assertIn(
                "crates/feature-hud/locales/en.json: duplicate localization key `settings.hud.used` within the same file",
                joined,
            )
            self.assertIn(
                "crates/ui/locales/en.json: duplicate localization key `ui.used` already defined in crates/feature-hud/locales/en.json",
                joined,
            )
            self.assertNotIn("orphan localization key `settings.hud.used`", joined)
            self.assertNotIn("settings.presets.builtin.demo.name", joined)

    def test_enforces_view_io_ratchet(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "ui", "irori-ui")
            _write(
                root / "crates/ui/src/clean.rs",
                "pub fn f() {}\n"
                "#[cfg(test)]\nmod tests {\n    fn t() { let _ = std::fs::metadata(\"/tmp\"); }\n}\n",
            )
            self.assertEqual(check_repo(root), [])

            # Any direct IO in UI/feature crates and any recreated baseline file must fail.
            _write(
                root / VIEW_IO_BASELINE_REL,
                json.dumps({"crates/ui/src/legacy.rs": 1}),
            )
            _write(
                root / "crates/ui/src/legacy.rs",
                "pub fn f() { let _meta = std::fs::metadata(\"/tmp\"); }\n",
            )
            _write(
                root / "crates/ui/src/new_view.rs",
                "pub fn g() { let _c = Command::new(\"ls\"); }\n",
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("view IO baseline was retired at 0", joined)
            self.assertIn("crates/ui/src/legacy.rs: introduces 1 direct std::fs/Command/reqwest", joined)
            self.assertIn("crates/ui/src/new_view.rs: introduces 1 direct std::fs/Command/reqwest", joined)

    def test_view_io_ratchet_counts_std_fs_imports(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "feature-game", "irori-game")
            _write(
                root / "crates/feature-game/src/plain.rs",
                "use std::fs;\npub fn f() { let _r = fs::read(\"a\"); }\n",
            )
            _write(
                root / "crates/feature-game/src/grouped.rs",
                "use std::{fs, io};\npub fn g() -> io::Result<Vec<u8>> { fs::read(\"a\") }\n",
            )
            _write(
                root / "crates/feature-game/src/async_only.rs",
                "pub async fn h() { let _r = tokio::fs::read(\"a\").await; }\n",
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("crates/feature-game/src/plain.rs: introduces 1 direct", joined)
            self.assertIn("crates/feature-game/src/grouped.rs: introduces 1 direct", joined)
            self.assertNotIn("async_only.rs", joined)

    def test_view_io_blocks_fs_util_and_platform_reexport_loopholes(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "ui", "irori-ui")
            _write_crate(root, "feature-game", "irori-game")
            _write(
                root / "crates/ui/src/lib.rs",
                "pub use irori_platform as platform;\n",
            )
            _write(
                root / "crates/feature-game/src/bypass.rs",
                "pub fn f(p: &std::path::Path) { let _ = irori_ui::platform::fs_util::read_to_string(p); }\n",
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("crates/ui/src/lib.rs: introduces 1 direct", joined)
            self.assertIn("crates/feature-game/src/bypass.rs: introduces 1 direct", joined)

    def test_view_io_ratchet_counts_code_after_test_module(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "ui", "irori-ui")
            _write(
                root / "crates/ui/src/mixed.rs",
                "pub fn a() {}\n"
                "#[cfg(test)]\n"
                "mod tests {\n"
                "    #[test]\n"
                "    fn t() {\n"
                "        let _ = std::fs::metadata(\"/tmp\");\n"
                "    }\n"
                "}\n"
                "pub fn b() { let _ = std::fs::metadata(\"/tmp\"); }\n",
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("crates/ui/src/mixed.rs: introduces 1 direct", joined)

    def test_enforces_pure_ui_kit_isolation(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "core", "irori-core")
            _write_crate(root, "ui-kit", "irori-ui-kit", '[dependencies]\ngpui-kit = "0.8.0"')
            self.assertEqual(check_repo(root), [])

            _write_crate(
                root,
                "ui-kit",
                "irori-ui-kit",
                '[dependencies]\ngpui-kit = "0.8.0"\nirori-core = { path = "../core" }\ntokio = "1"\n',
            )
            _write(
                root / "crates/ui-kit/src/bad.rs",
                'pub fn f() { let _ = std::fs::metadata("x"); }\n',
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("pure UI kit crate must have zero workspace deps", joined)
            self.assertIn("pure UI kit crate may only depend on gpui-kit", joined)
            self.assertIn("crates/ui-kit/src/bad.rs: introduces 1 direct std::fs/Command/reqwest", joined)

    def test_enforces_ui_bigpicture_layer_and_consumers(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "core", "irori-core")
            _write_crate(root, "ui", "irori-ui", '[dependencies]\nirori-core = { path = "../core" }\n')
            _write_crate(
                root,
                "ui-bigpicture",
                "irori-ui-bigpicture",
                '[dependencies]\nirori-ui = { path = "../ui" }\n',
            )
            _write_crate(
                root,
                "feature-bigpicture",
                "irori-bigpicture",
                '[dependencies]\nirori-ui-bigpicture = { path = "../ui-bigpicture" }\n',
            )
            _write_crate(
                root,
                "feature-bp-tuning",
                "irori-bp-tuning",
                '[dependencies]\nirori-ui-bigpicture = { path = "../ui-bigpicture" }\n',
            )
            self.assertEqual(check_repo(root), [])

            _write_crate(
                root,
                "feature-library",
                "irori-library",
                '[dependencies]\nirori-ui-bigpicture = { path = "../ui-bigpicture" }\n',
            )
            _write_crate(
                root,
                "ui-bigpicture",
                "irori-ui-bigpicture",
                '[dependencies]\nirori-ui = { path = "../ui" }\nirori-bigpicture = { path = "../feature-bigpicture" }\n',
            )
            _write(
                root / "crates/ui-bigpicture/src/bad_io.rs",
                'pub fn f() { let _ = std::fs::metadata("x"); }\n',
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("only Big Picture crates and irori shell may depend on irori-ui-bigpicture", joined)
            self.assertIn("Big Picture UI foundation must not depend on store-*/feature-*/standalone/shell crates", joined)
            self.assertIn("crates/ui-bigpicture/src/bad_io.rs: introduces 1 direct std::fs/Command/reqwest", joined)

    def test_enforces_lint_suppression_ratchet(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "core", "irori-core")
            _write(
                root / LINT_SUPPRESSIONS_BASELINE_REL,
                json.dumps({"crates/core/src/legacy.rs": 2}),
            )
            _write(
                root / "crates/core/src/legacy.rs",
                '#[expect(clippy::expect_used, reason = "compile-time invariant")]\n'
                'pub fn a() {}\n'
                '#[cfg_attr(\n'
                '    all(unix, not(target_os = "macos")),\n'
                '    allow(dead_code, reason = "linux helper")\n'
                ')]\n'
                'fn b() {}\n'
                '#[cfg(test)]\n'
                '#[allow(clippy::unwrap_used, reason = "test helper")]\n'
                'mod tests {\n'
                '    #[allow(dead_code, reason = "test only")]\n'
                '    fn helper() {}\n'
                '}\n'
                '#[cfg(all(test, unix))]\n'
                '#[allow(clippy::unwrap_used, reason = "unix test")]\n'
                'mod unix_tests;\n'
                '#[cfg(any(test, feature = "test-support"))]\n'
                '#[allow(clippy::unwrap_used, reason = "test support")]\n'
                'pub mod testing {\n'
                '    #[expect(clippy::expect_used, reason = "test support")]\n'
                '    pub fn make() {}\n'
                '}\n'
                '#[cfg_attr(test, allow(dead_code, reason = "test cfg_attr"))]\n'
                'pub fn c() {}\n'
                'pub const S: &str = "#[allow(dead_code)]";\n',
            )
            self.assertEqual(check_repo(root), [])

            # Exceeding baseline and introducing suppressions in a new file fail.
            _write(
                root / "crates/core/src/legacy.rs",
                '#[expect(clippy::expect_used, reason = "one")]\n'
                'pub fn a() {}\n'
                '#[allow(dead_code, reason = "two")]\n'
                'fn b() {}\n'
                '#[cfg(not(test))]\n'
                '#[allow(dead_code, reason = "three in prod")]\n'
                'fn c() {}\n',
            )
            _write(
                root / "crates/core/src/fresh.rs",
                '#[allow(dead_code, reason = "shortcut")]\nfn d() {}\n',
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("crates/core/src/legacy.rs: 3 production #[allow]/#[expect] attribute(s) exceeds baseline 2", joined)
            self.assertIn("crates/core/src/fresh.rs: introduces 1 production #[allow]/#[expect] attribute(s)", joined)

            # Dropping to 0 requires removing stale baseline entries.
            (root / "crates/core/src/fresh.rs").unlink()
            _write(root / "crates/core/src/legacy.rs", "pub fn a() {}\n")
            joined = "\n".join(check_repo(root))
            self.assertIn("now has 0 production #[allow]/#[expect] attributes", joined)

            # Deleted file in baseline also fails.
            (root / "crates/core/src/legacy.rs").unlink()
            joined = "\n".join(check_repo(root))
            self.assertIn("`crates/core/src/legacy.rs` no longer exists", joined)

    def test_enforces_feature_store_deps_ratchet(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "store-epic", "irori-epic")
            _write_crate(root, "store-gog", "irori-gog")
            _write_crate(root, "recomp", "irori-recomp-api")
            _write_crate(root, "feature-game", "irori-game")
            _write(root / FEATURE_STORE_DEPS_BASELINE_REL, "{}\n")
            self.assertEqual(check_repo(root), [])

            # Any store or protocol dep fails unconditionally, even if listed in the baseline.
            _write_crate(
                root,
                "feature-game",
                "irori-game",
                '[dependencies]\n'
                'irori-epic = { path = "../store-epic" }\n'
                'irori-gog = { path = "../store-gog" }\n'
                'irori-recomp-api = { path = "../recomp" }\n',
            )
            _write(
                root / FEATURE_STORE_DEPS_BASELINE_REL,
                json.dumps({"crates/feature-game": ["irori-epic"]}),
            )
            joined = "\n".join(check_repo(root))
            self.assertIn(
                "introduces feature-to-store/protocol dependency (irori-epic, irori-gog, irori-recomp-api)",
                joined,
            )
            self.assertIn(
                "feature-to-store/protocol baseline must stay empty ({}); remove `crates/feature-game`",
                joined,
            )

            # Removing the dep still fails until the baseline is cleared back to {}.
            _write_crate(root, "feature-game", "irori-game")
            joined = "\n".join(check_repo(root))
            self.assertIn(
                "feature-to-store/protocol baseline must stay empty ({}); remove `crates/feature-game`",
                joined,
            )

    def test_enforces_large_fn_ratchet(self) -> None:
        def _make_fn(name: str, body_lines: int) -> str:
            body = "".join("    let x = 1;\n" for _ in range(body_lines))
            return f"pub fn {name}() {{\n{body}}}\n"

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "core", "irori-core")
            _write(
                root / LARGE_FN_BASELINE_REL,
                json.dumps({"crates/core/src/big.rs::legacy_big": 210}),
            )
            _write(
                root / "crates/core/src/big.rs",
                _make_fn("ok_fn", 198)
                + _make_fn("legacy_big", 208)
                + "#[cfg(test)]\nmod tests {\n"
                + _make_fn("huge_test_helper", 250)
                + "}\n",
            )
            self.assertEqual(check_repo(root), [])

            # Growing a grandfathered function and adding a new oversized function both fail.
            _write(
                root / "crates/core/src/big.rs",
                _make_fn("legacy_big", 215)
                + _make_fn("new_big", 205)
                + _make_fn("new_big", 206),
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("crates/core/src/big.rs::legacy_big: production function grew to 217 lines (baseline 210", joined)
            self.assertIn("crates/core/src/big.rs::new_big: production function is 207 lines (limit 200)", joined)
            self.assertIn("crates/core/src/big.rs::new_big#2: production function is 208 lines (limit 200)", joined)

            # Shrinking under the ceiling requires removing the stale baseline entry.
            _write(root / "crates/core/src/big.rs", _make_fn("legacy_big", 50))
            joined = "\n".join(check_repo(root))
            self.assertIn("`crates/core/src/big.rs::legacy_big` is now <= 200 lines or removed", joined)

    def test_enforces_silent_discard_ratchet(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "core", "irori-core")
            _write(
                root / SILENT_DISCARD_BASELINE_REL,
                json.dumps({"crates/core/src/legacy.rs": 1}),
            )
            _write(
                root / "crates/core/src/legacy.rs",
                'pub fn a() {\n'
                '    let _ = do_work();\n'
                '    // let _ = ignored_in_comment();\n'
                '    let s = "let _ = ignored_in_string();";\n'
                '    let _typed: () = ();\n'
                '}\n'
                '#[cfg(test)]\n'
                'mod tests {\n'
                '    fn t() { let _ = do_work(); }\n'
                '}\n',
            )
            self.assertEqual(check_repo(root), [])

            _write(
                root / "crates/core/src/legacy.rs",
                "pub fn a() { let _ = one(); let _ = two(); }\n",
            )
            _write(
                root / "crates/core/src/fresh.rs",
                "pub fn b() { let _ = three(); }\n",
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("crates/core/src/legacy.rs: 2 production `let _ =` silent discard(s) exceeds baseline 1", joined)
            self.assertIn("crates/core/src/fresh.rs: introduces 1 production `let _ =` silent discard(s)", joined)

            (root / "crates/core/src/fresh.rs").unlink()
            _write(root / "crates/core/src/legacy.rs", "pub fn a() {}\n")
            joined = "\n".join(check_repo(root))
            self.assertIn("now has 0 production `let _ =` discards", joined)

    def test_enforces_mimalloc_abi_version(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "irori", "irori")
            _write(
                root / "Cargo.lock",
                'version = 4\n\n[[package]]\nname = "libmimalloc-sys"\nversion = "0.1.49"\n',
            )
            _write(
                root / ALLOCATOR_REL,
                '/// Indices from `libmimalloc-sys` 0.1.49.\n'
                'const MI_OPTION_ALLOW_THP: i32 = 43;\n',
            )
            self.assertEqual(check_repo(root), [])

            _write(
                root / "Cargo.lock",
                'version = 4\n\n[[package]]\nname = "libmimalloc-sys"\nversion = "0.1.50"\n',
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("audited against `libmimalloc-sys` 0.1.49, but Cargo.lock has 0.1.50", joined)

            # Without hardcoded MI_OPTION_* constants, the version check is inactive.
            _write(root / ALLOCATOR_REL, "//! Safe allocator wrapper.\n")
            self.assertEqual(check_repo(root), [])

    def test_tighten_baselines_only_lowers_and_removes(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "core", "irori-core")
            _write_crate(root, "store-epic", "irori-epic")
            _write_crate(root, "store-gog", "irori-gog")
            _write_crate(
                root,
                "feature-game",
                "irori-game",
                deps='[dependencies]\nirori-epic = { path = "../store-epic" }\n',
            )
            _write(
                root / SILENT_DISCARD_BASELINE_REL,
                json.dumps({"crates/core/src/a.rs": 2}, indent=2, sort_keys=True) + "\n",
            )
            _write(
                root / LINT_SUPPRESSIONS_BASELINE_REL,
                json.dumps({"crates/core/src/a.rs": 2}, indent=2, sort_keys=True) + "\n",
            )
            _write(
                root / LARGE_FN_BASELINE_REL,
                json.dumps(
                    {
                        "crates/core/src/a.rs::big": 220,
                        "crates/core/src/a.rs::shrunk": 215,
                    },
                    indent=2,
                    sort_keys=True,
                )
                + "\n",
            )
            _write(
                root / FEATURE_STORE_DEPS_BASELINE_REL,
                json.dumps(
                    {"crates/feature-game": ["irori-epic", "irori-gog"]},
                    indent=2,
                    sort_keys=True,
                )
                + "\n",
            )

            # `core/src/a.rs` has 3 silent discards (exceeds baseline 2 -> must NOT be raised!),
            # 1 lint suppression (dropped 2 -> 1), `big` at 210 lines (220 -> 210), `shrunk` <= 200.
            _write(
                root / "crates/core/src/a.rs",
                '#[allow(dead_code, reason = "legacy")]\n'
                "pub fn big() {\n"
                "    let _ = one();\n"
                "    let _ = two();\n"
                "    let _ = three();\n"
                + "    let _x = 0;\n" * 204
                + "}\n"
                "pub fn shrunk() { let _x = 1; }\n",
            )
            # Brand-new offending file must NOT be added to any baseline.
            _write(
                root / "crates/core/src/brand_new.rs",
                "pub fn oops() { let _ = nope(); }\n",
            )

            changed = tighten_baselines(root)
            self.assertEqual(changed.get(LINT_SUPPRESSIONS_BASELINE_REL), 1)
            self.assertEqual(changed.get(LARGE_FN_BASELINE_REL), 2)
            self.assertEqual(changed.get(FEATURE_STORE_DEPS_BASELINE_REL), 2)
            self.assertNotIn(SILENT_DISCARD_BASELINE_REL, changed)

            self.assertEqual(
                json.loads((root / LINT_SUPPRESSIONS_BASELINE_REL).read_text(encoding="utf-8")),
                {"crates/core/src/a.rs": 1},
            )
            self.assertEqual(
                json.loads((root / LARGE_FN_BASELINE_REL).read_text(encoding="utf-8")),
                {"crates/core/src/a.rs::big": 209},
            )
            self.assertEqual(
                json.loads((root / FEATURE_STORE_DEPS_BASELINE_REL).read_text(encoding="utf-8")),
                {},
            )
            # Silent discard baseline stayed at 2 and brand_new.rs was NOT inserted.
            self.assertEqual(
                json.loads((root / SILENT_DISCARD_BASELINE_REL).read_text(encoding="utf-8")),
                {"crates/core/src/a.rs": 2},
            )

            # Regressions still fail check_repo after tightening.
            problems = "\n".join(check_repo(root))
            self.assertIn("crates/core/src/a.rs: 3 production `let _ =` silent discard(s) exceeds baseline 2", problems)
            self.assertIn("crates/core/src/brand_new.rs: introduces 1 production `let _ =` silent discard(s)", problems)

            # Second run is a no-op (idempotent).
            self.assertEqual(tighten_baselines(root), {})

    def test_tighten_baselines_aborts_on_broken_manifest_or_json(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "core", "irori-core")
            _write(root / "crates/feature-game/Cargo.toml", "[package\nbroken = true\n")
            orig_store = json.dumps({"crates/feature-game": ["irori-epic"]}, indent=2) + "\n"
            _write(root / FEATURE_STORE_DEPS_BASELINE_REL, orig_store)
            _write(root / VIEW_IO_BASELINE_REL, "{invalid json")

            # Broken Cargo.toml must prevent any baseline deletion.
            self.assertEqual(tighten_baselines(root), {})
            self.assertEqual(
                (root / FEATURE_STORE_DEPS_BASELINE_REL).read_text(encoding="utf-8"),
                orig_store,
            )

            # With valid manifests, invalid baseline JSON is skipped without crashing or overwriting.
            _write_crate(root, "feature-game", "irori-game")
            _write_crate(root, "store-epic", "irori-epic")
            _write(
                root / "crates/feature-game/Cargo.toml",
                '[package]\nname = "irori-game"\nversion = "0.1.0"\nedition = "2024"\n'
                '\n[dependencies]\nirori-epic = { path = "../store-epic" }\n',
            )
            self.assertEqual(
                tighten_baselines(root),
                {FEATURE_STORE_DEPS_BASELINE_REL: 1},
            )
            self.assertEqual(
                (root / FEATURE_STORE_DEPS_BASELINE_REL).read_text(encoding="utf-8"),
                "{}\n",
            )
            self.assertEqual(
                (root / VIEW_IO_BASELINE_REL).read_text(encoding="utf-8"),
                "{invalid json",
            )

    def test_enforces_crate_loc_ratchet(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "core", "irori-core")
            _write_crate(root, "runtime", "irori-runtime")
            _write(
                root / CRATE_LOC_BASELINE_REL,
                json.dumps({"crates/core": CRATE_LOC_CEILING + 20}, indent=2) + "\n",
            )
            _write(
                root / "crates/core/src/lib.rs",
                "//! Core.\n" + ("pub const X: usize = 1;\n" * (CRATE_LOC_CEILING + 10)),
            )
            # Test files must not count towards prod crate LOC.
            _write(
                root / "crates/runtime/src/tests.rs",
                "fn t() {}\n" * (CRATE_LOC_CEILING + 50),
            )
            self.assertEqual(check_repo(root), [])

            # Growing grandfathered crate and pushing a new crate over ceiling both fail.
            _write(
                root / "crates/core/src/lib.rs",
                "//! Core.\n" + ("pub const X: usize = 1;\n" * (CRATE_LOC_CEILING + 25)),
            )
            _write(
                root / "crates/runtime/src/lib.rs",
                "//! Runtime.\n" + ("pub const Y: usize = 1;\n" * (CRATE_LOC_CEILING + 5)),
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("crates/core: production crate grew to", joined)
            self.assertIn(f"crates/runtime: production crate is {CRATE_LOC_CEILING + 6} lines (limit {CRATE_LOC_CEILING})", joined)

            # Tighten must not raise core or add runtime, and must drop core once <= ceiling.
            self.assertEqual(tighten_baselines(root), {})
            _write(root / "crates/runtime/src/lib.rs", "//! Runtime.\n")
            _write(
                root / "crates/core/src/lib.rs",
                "//! Core.\n" + ("pub const X: usize = 1;\n" * (CRATE_LOC_CEILING + 5)),
            )
            self.assertEqual(tighten_baselines(root), {CRATE_LOC_BASELINE_REL: 1})
            self.assertEqual(
                json.loads((root / CRATE_LOC_BASELINE_REL).read_text(encoding="utf-8")),
                {"crates/core": CRATE_LOC_CEILING + 6},
            )

            _write(root / "crates/core/src/lib.rs", "//! Core.\n")
            joined = "\n".join(check_repo(root))
            self.assertIn(f"`crates/core` is now <= {CRATE_LOC_CEILING} lines", joined)
            self.assertEqual(tighten_baselines(root), {CRATE_LOC_BASELINE_REL: 1})
            self.assertEqual(
                json.loads((root / CRATE_LOC_BASELINE_REL).read_text(encoding="utf-8")),
                {},
            )

    def test_enforces_services_api_ratchet(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "services", "irori-services")
            _write(
                root / SERVICES_API_BASELINE_REL,
                json.dumps({"crates/services": 2}, indent=2) + "\n",
            )
            _write(
                root / "crates/services/src/lib.rs",
                "//! Services.\n"
                "#![forbid(unsafe_code)]\n"
                "pub fn one() {}\n"
                "pub async fn two() {}\n"
                "pub(crate) fn internal() {}\n"
                "// pub fn commented_out() {}\n"
                "#[cfg(test)]\n"
                "mod tests {\n"
                "    pub fn test_helper() {}\n"
                "}\n",
            )
            _write(
                root / "crates/services/src/extra_tests.rs",
                "pub fn from_test_file() {}\n",
            )
            self.assertEqual(check_repo(root), [])

            # Adding a third pub fn fails.
            _write(
                root / "crates/services/src/extra.rs",
                "pub fn three() {}\n",
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("crates/services: 3 production `pub fn` items exceeds baseline 2", joined)
            self.assertEqual(tighten_baselines(root), {})

            # Dropping to 1 tightens downward.
            (root / "crates/services/src/extra.rs").unlink()
            _write(
                root / "crates/services/src/lib.rs",
                "//! Services.\n#![forbid(unsafe_code)]\npub fn one() {}\n",
            )
            self.assertEqual(tighten_baselines(root), {SERVICES_API_BASELINE_REL: 1})
            self.assertEqual(
                json.loads((root / SERVICES_API_BASELINE_REL).read_text(encoding="utf-8")),
                {"crates/services": 1},
            )

    def test_enforces_forbid_unsafe_crates(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "ui-bigpicture", "irori-ui-bigpicture")
            _write_crate(root, "feature-bigpicture", "irori-bigpicture")
            _write_crate(root, "feature-bp-tuning", "irori-bp-tuning")
            _write_crate(root, "feature-bp-store", "irori-bp-store")
            _write(
                root / "crates/ext-host/Cargo.toml",
                '[package]\nname = "irori-ext-host"\nversion = "0.1.0"\nedition = "2024"\n',
            )
            _write(
                root / "crates/ext-host/src/main.rs",
                "//! Host.\n\n#![forbid(unsafe_code)]\n\nfn main() {}\n",
            )
            self.assertEqual(check_repo(root), [])

            # Missing, commented-out, string-literal, and nested inner attributes all fail.
            _write(root / "crates/ui-bigpicture/src/lib.rs", "//! BP UI.\n")
            _write(
                root / "crates/feature-bigpicture/src/lib.rs",
                "//! BP.\n// #![forbid(unsafe_code)]\n",
            )
            _write(
                root / "crates/feature-bp-tuning/src/lib.rs",
                '//! Tuning.\npub const S: &str = "#![forbid(unsafe_code)]";\n',
            )
            _write(
                root / "crates/feature-bp-store/src/lib.rs",
                "//! Store.\nmod inner {\n    #![forbid(unsafe_code)]\n}\n",
            )
            _write(root / "crates/ext-host/src/main.rs", "//! Host.\nfn main() {}\n")

            joined = "\n".join(check_repo(root))
            self.assertIn("crates/ui-bigpicture/src/lib.rs: must declare `#![forbid(unsafe_code)]`", joined)
            self.assertIn("crates/feature-bigpicture/src/lib.rs: must declare `#![forbid(unsafe_code)]`", joined)
            self.assertIn("crates/feature-bp-tuning/src/lib.rs: must declare `#![forbid(unsafe_code)]`", joined)
            self.assertIn("crates/feature-bp-store/src/lib.rs: must declare `#![forbid(unsafe_code)]`", joined)
            self.assertIn("crates/ext-host/src/main.rs: must declare `#![forbid(unsafe_code)]`", joined)

    def test_strict_downward_ratchet_flags_baseline_slack(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "core", "irori-core")
            _write_crate(root, "services", "irori-services")
            _write(root / LINT_SUPPRESSIONS_BASELINE_REL, json.dumps({"crates/core/src/a.rs": 2}))
            _write(root / SILENT_DISCARD_BASELINE_REL, json.dumps({"crates/core/src/a.rs": 2}))
            _write(root / CRATE_LOC_BASELINE_REL, json.dumps({"crates/core": CRATE_LOC_CEILING + 5000}))
            _write(root / SERVICES_API_BASELINE_REL, json.dumps({"crates/services": 100}))

            _write(
                root / "crates/core/src/a.rs",
                '#[allow(dead_code, reason = "legacy")]\n'
                "pub fn f() { let _ = work(); }\n"
                + ("pub const X: usize = 1;\n" * (CRATE_LOC_CEILING + 100)),
            )
            _write(
                root / "crates/services/src/lib.rs",
                "//! Services.\n#![forbid(unsafe_code)]\n"
                + "".join(f"pub fn f{i}() {{}}\n" for i in range(90)),
            )

            with mock.patch.dict(os.environ, {"GITHUB_EVENT_NAME": "push"}):
                joined = "\n".join(check_repo(root))
            self.assertIn("crates/core/src/a.rs` dropped to 1 production #[allow]/#[expect]", joined)
            self.assertIn("crates/core/src/a.rs` dropped to 1 production `let _ =` discard(s)", joined)
            self.assertIn("`crates/core` dropped by more than 5%", joined)
            self.assertIn("`crates/services` dropped by more than 5% to 90 `pub fn` items (baseline 100)", joined)
            self.assertIn("python3 .github/scripts/check_architecture.py --update-baselines", joined)

            pr_notices: list[str] = []
            with mock.patch.dict(os.environ, {"GITHUB_EVENT_NAME": "pull_request"}):
                pr_problems = check_repo(root, notices=pr_notices)
            self.assertEqual(len(pr_problems), 2, pr_problems)
            self.assertTrue(any("`crates/core` dropped by more than 5%" in n for n in pr_notices), pr_notices)
            self.assertTrue(any("`crates/services` dropped by more than 5%" in n for n in pr_notices), pr_notices)

            # Tightening clears all strict-ratchet errors.
            tighten_baselines(root)
            with mock.patch.dict(os.environ, {"GITHUB_EVENT_NAME": "push"}):
                self.assertEqual(check_repo(root), [])

    def test_enforces_codeowners_crate_coverage(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "core", "irori-core")
            _write_crate(root, "feature-library", "irori-library")
            _write_crate(root, "platform", "irori-platform")
            _write(
                root / ".github/CODEOWNERS",
                "* @owner\n"
                "/crates/* @owner\n"
                "/crates/core/ @owner\n"
                "/crates/feature-*/ @owner\n",
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("active crate `crates/platform/` has no ownership rule beyond the fallback `*`", joined)
            self.assertNotIn("crates/core", joined)
            self.assertNotIn("crates/feature-library", joined)

            _write(
                root / ".github/CODEOWNERS",
                "* @owner\n"
                "/crates/core/ @owner\n"
                "/crates/feature-*/ @owner\n"
                "/crates/platform/ @owner\n",
            )
            self.assertEqual(check_repo(root), [])

    def test_enforces_hub_coupling_and_leaf_isolation(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "core", "irori-core")
            _write_crate(root, "secrets", "irori-secrets")
            _write_crate(root, "depot", "irori-depot")
            _write_crate(root, "runtime", "irori-runtime")
            _write_crate(root, "engines", "irori-engines")
            _write_crate(root, "extras", "irori-extras")
            _write_crate(root, "platform", "irori-platform")
            _write_crate(root, "gamepad", "irori-gamepad")
            _write_crate(root, "reshade", "irori-reshade")
            _write_crate(root, "services", "irori-services")
            _write_crate(root, "ui", "irori-ui")
            _write_crate(root, "store-zoom", "irori-zoom")
            _write_crate(root, "irori", "irori")
            _write(
                root / HUB_COUPLING_BASELINE_REL,
                json.dumps({"fan_in": {"crates/core": 1}, "fan_out": {"crates/irori": 2}}),
            )
            # Core exceeded fan-in 1 -> 2, feature-leaf exceeded fan-out 10 -> 11.
            _write_crate(
                root,
                "feature-hud",
                "irori-hud",
                "[dependencies]\n"
                'irori-core = { path = "../core" }\n'
                'irori-secrets = { path = "../secrets" }\n'
                'irori-depot = { path = "../depot" }\n'
                'irori-runtime = { path = "../runtime" }\n'
                'irori-engines = { path = "../engines" }\n'
                'irori-extras = { path = "../extras" }\n'
                'irori-platform = { path = "../platform" }\n'
                'irori-gamepad = { path = "../gamepad" }\n'
                'irori-reshade = { path = "../reshade" }\n'
                'irori-services = { path = "../services" }\n'
                'irori-ui = { path = "../ui" }\n',
            )
            _write_crate(
                root,
                "feature-wine",
                "irori-wine",
                '[dependencies]\nirori-core = { path = "../core" }\n',
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("crates/core: Hub Fan-In grew to 2 (baseline 1", joined)
            self.assertIn("crates/feature-hud/Cargo.toml: feature crate Fan-Out is 11 (limit 10)", joined)

    def test_enforces_hub_api_ratchet_and_pr_slack_notice(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "core", "irori-core")
            _write_crate(root, "ui", "irori-ui")
            _write(
                root / HUB_API_BASELINE_REL,
                json.dumps({"crates/core": 20, "crates/ui": 20}),
            )
            _write(
                root / "crates/core/src/lib.rs",
                "".join(f"pub fn f{i}() {{}}\n" for i in range(21)),
            )
            _write(
                root / "crates/ui/src/lib.rs",
                "#![forbid(unsafe_code)]\n" + "".join(f"pub struct S{i};\n" for i in range(15)),
            )

            # In PR mode, regression in core still errors, while >5% drop in ui emits a notice only.
            notices: list[str] = []
            with mock.patch.dict(os.environ, {"GITHUB_EVENT_NAME": "pull_request"}):
                pr_problems = check_repo(root, notices=notices)
            self.assertEqual(len(pr_problems), 1, pr_problems)
            self.assertIn("crates/core: 21 public API items exceeds baseline 20", pr_problems[0])
            self.assertTrue(any("crates/ui" in n and "dropped by more than 5%" in n for n in notices), notices)

            # Outside PR mode, >5% drop is flagged as an error until tightened.
            with mock.patch.dict(os.environ, {"GITHUB_EVENT_NAME": "push"}):
                push_problems = check_repo(root)
            self.assertEqual(len(push_problems), 2, push_problems)

    def test_enforces_integration_test_binary_ceiling(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "core", "irori-core")
            _write(root / "crates/core/tests/one.rs", "#[test] fn a() {}\n")
            self.assertEqual(check_repo(root), [])

            _write(root / "crates/core/tests/two.rs", "#[test] fn b() {}\n")
            joined = "\n".join(check_repo(root))
            self.assertIn("crates/core/tests/: has 2 integration test binaries (limit 1)", joined)

            # Submodule under tests/one/ does not create a second binary.
            (root / "crates/core/tests/two.rs").unlink()
            _write(root / "crates/core/tests/one/sub.rs", "#[test] fn b() {}\n")
            self.assertEqual(check_repo(root), [])

    def test_enforces_render_hotpath_and_ui_spawn_ratchet(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "feature-game", "irori-game")
            _write(
                root / "crates/feature-game/src/view.rs",
                "impl View {\n"
                "    fn render(&mut self, window: &mut Window) {\n"
                "        items.sort_by(|a, b| a.cmp(b));\n"
                "        let _v = serde_json::from_str::<u32>(\"1\");\n"
                "    }\n"
                "    fn poll(&self) {\n"
                "        let _iv = tokio::time::interval(dur);\n"
                "        tokio::spawn(async {});\n"
                "    }\n"
                "}\n",
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("expensive hot-path operation(s) inside `fn render(` (.sort_by, serde_json::)", joined)
            self.assertIn("2 unmanaged timer/spawn call(s)", joined)

            # Same patterns inside #[cfg(test)] are allowed.
            _write(
                root / "crates/feature-game/src/view.rs",
                "#[cfg(test)]\nmod tests {\n"
                "    fn render() { items.sort_by(|a, b| a.cmp(b)); tokio::spawn(async {}); }\n"
                "}\n",
            )
            self.assertEqual(check_repo(root), [])

    def test_enforces_feature_workspace_dependencies(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(
                root,
                extra='\n[workspace.dependencies]\nirori-core = { path = "crates/core" }\nserde = "1"\n',
            )
            _write_crate(root, "core", "irori-core")
            _write_crate(
                root,
                "feature-hud",
                "irori-hud",
                '[dependencies]\nirori-core.workspace = true\nserde = "1"\n',
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("dependency `serde` must reference `[workspace.dependencies]`", joined)

            _write_crate(
                root,
                "feature-hud",
                "irori-hud",
                "[dependencies]\nirori-core.workspace = true\nserde.workspace = true\n",
            )
            self.assertEqual(check_repo(root), [])

    def test_ui_desktop_and_ui_dialogs_enforce_view_io_and_forbid_unsafe(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "ui-desktop", "irori-ui-desktop")
            _write_crate(root, "ui-dialogs", "irori-ui-dialogs")
            _write(
                root / "crates/ui-desktop/src/bad.rs",
                'pub fn f() { let _ = std::fs::read("x"); }\n',
            )
            _write(
                root / "crates/ui-dialogs/src/lib.rs",
                '//! Dialogs.\npub fn g() { let _ = Command::new("ls"); }\n',
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("crates/ui-desktop/src/bad.rs: introduces 1 direct std::fs/Command/reqwest", joined)
            self.assertIn("crates/ui-dialogs/src/lib.rs: introduces 1 direct std::fs/Command/reqwest", joined)
            self.assertIn("crates/ui-dialogs/src/lib.rs: must declare `#![forbid(unsafe_code)]`", joined)

    def test_forbids_dev_only_workspace_features(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(
                root,
                extra=(
                    '\n[workspace.dependencies]\n'
                    'irori-depot = { path = "crates/depot" }\n'
                    'irori-mods = { path = "crates/mods", default-features = false }\n'
                ),
            )
            _write_crate(root, "depot", "irori-depot", '[features]\ntest-server = []\n')
            _write_crate(root, "mods", "irori-mods", '[features]\nloot = []\n')
            _write_crate(
                root,
                "store-epic",
                "irori-epic",
                '[dev-dependencies]\nirori-depot = { workspace = true, features = ["test-server"] }\n',
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("dev-dependency `irori-depot` enables dev-only feature(s) test-server", joined)

            # A feature enabled by a normal dependency as well is allowed in dev-dependencies.
            _write_crate(
                root,
                "store-epic",
                "irori-epic",
                '[dev-dependencies]\nirori-mods = { workspace = true, features = ["loot"] }\n',
            )
            _write_crate(
                root,
                "services-mods",
                "irori-services-mods",
                '[dependencies]\nirori-mods = { workspace = true, features = ["loot"] }\n',
            )
            self.assertEqual(check_repo(root), [])

            # Workspace-inherited dev-only features on `[workspace.dependencies]`
            # must also be caught when no normal dependency enables them.
            _write_root(
                root,
                extra=(
                    '\n[workspace.dependencies]\n'
                    'irori-depot = { path = "crates/depot", features = ["test-server"] }\n'
                    'irori-mods = { path = "crates/mods", default-features = false }\n'
                ),
            )
            _write_crate(
                root,
                "store-epic",
                "irori-epic",
                '[dev-dependencies]\nirori-depot = { workspace = true }\n',
            )
            joined_ws = "\n".join(check_repo(root))
            self.assertIn(
                "dev-dependency `irori-depot` enables dev-only feature(s) test-server",
                joined_ws,
            )


if __name__ == "__main__":
    unittest.main()
