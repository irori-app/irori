"""Public metadata must survive the sandbox boundary without becoming shell text."""

import json
from pathlib import Path
import unittest

import catalog_root


class CatalogReleaseTests(unittest.TestCase):
    def setUp(self):
        self.source = Path(__file__).resolve().parent
        self.workflow = (self.source.parent / ".github/workflows/release.yml").read_text(encoding="utf-8")
        self.manifest = (self.source / "flatpak/app.irori.Irori.yml").read_text(encoding="utf-8")
        key = dict(key_id="public ' \n : # test", public_key="01" * 32, valid_from=1, valid_until=10)
        self.root = dict(version=1, issued_at=1, expires_at=8, threshold=1, root_keys=[key],
                         catalog_keys=[dict(key, key_id="catalog", public_key="02" * 32)])

    def test_workflow_reaches_flatpak_before_build(self):
        self.assertIn("python3 packaging/catalog_root.py\n", self.workflow)
        job = self.workflow.split("\n  flatpak:\n", 1)[1].split("\n  macos:", 1)[0]
        self.assertLess(job.index("python3 packaging/catalog_root.py --flatpak"), job.index("flatpak-builder@"))
        self.assertIn("catalog::tests::release_root_can_bootstrap", self.workflow)

    def test_multiline_round_trip_changes_only_one_env_value(self):
        raw = json.dumps(self.root, indent=2, ensure_ascii=False)
        output = catalog_root.flatpak_manifest(self.manifest, raw)
        env = output.split("  - name: irori\n", 1)[1].split("    build-commands:", 1)[0]
        value, = [line.partition(": ")[2] for line in env.splitlines() if "IRORI_ADDONS_ROOT_JSON:" in line]
        self.assertEqual(json.loads(value), raw)
        self.assertEqual(len(output.splitlines()), len(self.manifest.splitlines()))
        self.assertEqual(output.replace(value, "''"), self.manifest)

    def test_local_only_and_template_drift(self):
        self.assertEqual(catalog_root.flatpak_manifest(self.manifest, ""), self.manifest)
        for text in ("", self.manifest * 2):
            with self.assertRaises(ValueError):
                catalog_root.flatpak_manifest(text, json.dumps(self.root))

    def test_reject_envelope_extra_data_bad_shape_and_duplicate_keys(self):
        raw = json.dumps(self.root)
        for value in (
            '{"payload":"test","signatures":[]}', "null", "{}", "[]", "{", " " * 262145,
            json.dumps(dict(self.root, private_key="never-print")),
            json.dumps(dict(self.root, root_keys=[dict(self.root["root_keys"][0], secret="never-print")])),
            json.dumps(dict(self.root, root_keys=[])),
            json.dumps(dict(self.root, root_keys=self.root["catalog_keys"])),
            json.dumps(dict(self.root, root_keys=[dict(self.root["root_keys"][0], key_id="pilot-root")])),
            json.dumps(dict(self.root, catalog_keys=[None])),
            raw.replace('"version": 1', '"version": 1, "version": 2'),
        ):
            with self.assertRaises(ValueError) as error:
                catalog_root.flatpak_manifest(self.manifest, value)
            self.assertNotIn("never-print", str(error.exception))


if __name__ == "__main__":
    unittest.main()
