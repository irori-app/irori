import json
from pathlib import Path
import sys
import tempfile
import unittest

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parents[1]
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from check_architecture import (  # noqa: E402
    LINT_SUPPRESSIONS_BASELINE_REL,
    VIEW_IO_BASELINE_REL,
    check_repo,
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
    _write(root / "crates" / name_dir / "src" / "lib.rs", "//! Crate.\n")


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
            _write_crate(root, "store-epic", "irori-epic")
            _write_crate(root, "services", "irori-services", '[dependencies]\nirori-core = { path = "../core" }')
            _write_crate(root, "feature-bigpicture", "irori-bigpicture")
            _write_crate(
                root,
                "feature-settings",
                "irori-settings",
                '[dependencies]\nirori-bigpicture = { path = "../feature-bigpicture" }',
            )
            _write_crate(root, "sign-in", "irori-sign-in")
            self.assertEqual(check_repo(root), [])

            # Inject illegal edges + unclassified crate
            _write_crate(root, "epic", "irori-epic-api", '[dependencies]\nirori-core = { path = "../core" }')
            _write_crate(root, "services", "irori-services", '[dependencies]\nirori-epic = { path = "../store-epic" }')
            _write_crate(
                root,
                "feature-bigpicture",
                "irori-bigpicture",
                '[dependencies]\nirori-epic = { path = "../store-epic" }',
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
            self.assertIn("services facade must not depend on store-*", joined)
            self.assertIn("irori-bigpicture must stay decoupled from store-*", joined)
            self.assertIn("feature crates must stay independent", joined)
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
            _write(root / "crates/ui/src/lib.rs", '//! UI.\npub const K: &str = "ui.used";\n')
            _write(
                root / "crates/ui/locales/en.json",
                json.dumps({
                    "ui.used": "Used",
                    "settings.presets.builtin.demo.name": "Demo",
                    "ui.orphan_key": "Unused",
                }),
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("orphan localization key `ui.orphan_key`", joined)
            self.assertNotIn("ui.used", joined)
            self.assertNotIn("settings.presets.builtin.demo.name", joined)

    def test_enforces_view_io_ratchet(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "ui", "irori-ui")
            _write(
                root / VIEW_IO_BASELINE_REL,
                json.dumps({"crates/ui/src/legacy.rs": 1}),
            )
            _write(
                root / "crates/ui/src/legacy.rs",
                "pub fn f() { let _ = std::fs::metadata(\"/tmp\"); }\n"
                "#[cfg(test)]\nmod tests {\n    fn t() { let _ = std::fs::metadata(\"/tmp\"); }\n}\n",
            )
            self.assertEqual(check_repo(root), [])

            # Exceeding baseline and adding IO to a new file both fail.
            _write(
                root / "crates/ui/src/legacy.rs",
                "pub fn f() {\n    let _ = std::fs::metadata(\"a\");\n    let _ = std::fs::metadata(\"b\");\n}\n",
            )
            _write(
                root / "crates/ui/src/new_view.rs",
                "pub fn g() { let _ = Command::new(\"ls\"); }\n",
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("exceeds baseline 1", joined)
            self.assertIn("crates/ui/src/new_view.rs: introduces 1 direct std::fs/Command/reqwest", joined)

            # Dropping to 0 requires removing stale baseline entry.
            (root / "crates/ui/src/new_view.rs").unlink()
            _write(root / "crates/ui/src/legacy.rs", "pub fn f() {}\n")
            joined = "\n".join(check_repo(root))
            self.assertIn("now has 0 direct IO calls", joined)

    def test_view_io_ratchet_counts_std_fs_imports(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_root(root)
            _write_crate(root, "feature-game", "irori-game")
            _write(
                root / "crates/feature-game/src/plain.rs",
                "use std::fs;\npub fn f() { let _ = fs::read(\"a\"); }\n",
            )
            _write(
                root / "crates/feature-game/src/grouped.rs",
                "use std::{fs, io};\npub fn g() -> io::Result<Vec<u8>> { fs::read(\"a\") }\n",
            )
            _write(
                root / "crates/feature-game/src/async_only.rs",
                "pub async fn h() { let _ = tokio::fs::read(\"a\").await; }\n",
            )
            joined = "\n".join(check_repo(root))
            self.assertIn("crates/feature-game/src/plain.rs: introduces 1 direct", joined)
            self.assertIn("crates/feature-game/src/grouped.rs: introduces 1 direct", joined)
            self.assertNotIn("async_only.rs", joined)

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


if __name__ == "__main__":
    unittest.main()
