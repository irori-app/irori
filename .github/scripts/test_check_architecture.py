import json
from pathlib import Path
import sys
import tempfile
import unittest

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parents[1]
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from check_architecture import VIEW_IO_BASELINE_REL, check_repo  # noqa: E402


def _write(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


def _write_root(root: Path, exclude: list[str] | None = None) -> None:
    excl = json.dumps(exclude or [])
    _write(
        root / "Cargo.toml",
        f'[workspace]\nresolver = "2"\nmembers = ["crates/*"]\nexclude = {excl}\n',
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


if __name__ == "__main__":
    unittest.main()
