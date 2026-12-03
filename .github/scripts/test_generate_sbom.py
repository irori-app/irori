"""Unit tests for .github/scripts/generate_sbom.py."""

from __future__ import annotations

import json
from pathlib import Path
import sys
import tempfile
import tomllib
import unittest

SCRIPTS_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPTS_DIR))

import generate_sbom  # noqa: E402


REPO_ROOT = SCRIPTS_DIR.parent.parent


class GenerateSbomTest(unittest.TestCase):
    def test_synthetic_lockfile_is_deterministic_and_resolves_deps(self) -> None:
        lock = {
            "version": 4,
            "package": [
                {
                    "name": "zeta",
                    "version": "2.0.0",
                    "source": generate_sbom.CRATES_IO_SOURCE,
                    "checksum": "a" * 64,
                },
                {
                    "name": "irori",
                    "version": "1.4.1",
                    "dependencies": [
                        "alpha 1.0.0",
                        "zeta",
                        "gitdep 0.1.0 (git+https://example.com/repo#deadbeef)",
                    ],
                },
                {
                    "name": "alpha",
                    "version": "1.0.0",
                    "source": generate_sbom.CRATES_IO_SOURCE,
                    "checksum": "b" * 64,
                    "dependencies": ["zeta 2.0.0"],
                },
                {
                    "name": "gitdep",
                    "version": "0.1.0",
                    "source": "git+https://example.com/repo#deadbeef",
                },
            ],
        }
        sbom_a = generate_sbom.build_sbom(lock, app_version="1.4.1")
        sbom_b = generate_sbom.build_sbom(
            {"version": 4, "package": list(reversed(lock["package"]))},
            app_version="1.4.1",
        )
        self.assertEqual(sbom_a, sbom_b)
        self.assertEqual(sbom_a["bomFormat"], "CycloneDX")
        self.assertEqual(sbom_a["specVersion"], "1.5")
        self.assertEqual(sbom_a["metadata"]["component"]["name"], "irori")
        self.assertEqual(sbom_a["metadata"]["component"]["version"], "1.4.1")

        comp_names = [c["name"] for c in sbom_a["components"]]
        self.assertEqual(comp_names, ["alpha", "gitdep", "zeta"])
        self.assertEqual(sbom_a["components"][0]["hashes"], [{"alg": "SHA-256", "content": "b" * 64}])
        self.assertIn("vcs_url=", sbom_a["components"][1]["purl"])

        deps_by_ref = {d["ref"]: d["dependsOn"] for d in sbom_a["dependencies"]}
        self.assertEqual(
            deps_by_ref["pkg:cargo/irori@1.4.1"],
            [
                "pkg:cargo/alpha@1.0.0",
                "pkg:cargo/gitdep@0.1.0?vcs_url=https%3A%2F%2Fexample.com%2Frepo%23deadbeef",
                "pkg:cargo/zeta@2.0.0",
            ],
        )

    def test_real_workspace_cargo_lock_produces_valid_cyclonedx(self) -> None:
        lock_path = REPO_ROOT / "Cargo.lock"
        if not lock_path.is_file():
            self.skipTest("Cargo.lock not present relative to test script")

        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "sbom.cdx.json"
            rc = generate_sbom.main(
                ["--lockfile", str(lock_path), "--version", "1.4.1", "--output", str(out)]
            )
            self.assertEqual(rc, 0)
            data = json.loads(out.read_text(encoding="utf-8"))

        with lock_path.open("rb") as fh:
            raw = tomllib.load(fh)
        total_pkgs = len(raw["package"])

        self.assertEqual(data["bomFormat"], "CycloneDX")
        self.assertEqual(data["specVersion"], "1.5")
        self.assertEqual(len(data["components"]), total_pkgs - 1)
        refs = [c["bom-ref"] for c in data["components"]]
        self.assertEqual(len(refs), len(set(refs)), "bom-ref values must be unique")
        root_ref = data["metadata"]["component"]["bom-ref"]
        # Root component is in metadata and dependencies, not duplicated in components
        self.assertNotIn(root_ref, refs)
        dep_refs = {d["ref"] for d in data["dependencies"]}
        self.assertIn(root_ref, dep_refs)


if __name__ == "__main__":
    unittest.main()
