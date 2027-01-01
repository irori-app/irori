"""Offline production origin tests. Never write to a remote or load an account."""
import argparse
from hashlib import sha256
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

HAS_CRYPTO = importlib.util.find_spec("cryptography") is not None
if HAS_CRYPTO:
    from cryptography.exceptions import InvalidSignature
    if __package__:
        from . import publisher as pub, release
    else:
        import publisher as pub
        import release

NOW = 1_800_000_000


@unittest.skipUnless(HAS_CRYPTO, "requires the optional offline signing tools")
class SiteTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.key = pub.Ed25519PrivateKey.generate()
        self.root = pub.Ed25519PrivateKey.generate()
        self.bootstrap, self.envelope = release.init_root(self.root, self.key.public_key(), NOW)
        self.site = self.tmp / "site"
        self.signer = pub.Signer("catalog-1", self.key, NOW, self.envelope)
        files, record = next(release.pilot.candidates(
            release.pilot.EXAMPLES, pub.document(release.pilot.HERE / "reviews.json")))
        self.entry = self.signer.approve(files, record)
        self.signer.publish(self.site / "v1", 1, [self.entry], [], [])

    def verify(self, now=NOW):
        return release.verify_site(self.site, self.bootstrap, now)

    def test_expiry_and_role_separation(self):
        self.assertEqual(self.verify()["seq"], 1)
        for now in (NOW - 1, NOW + pub.DAY * 90, NOW + pub.DAY * 730):
            with self.assertRaises(ValueError):
                self.verify(now)
        with self.assertRaises(ValueError):
            release.init_root(self.key, self.key.public_key(), NOW)
        with self.assertRaises(ValueError):
            pub.Signer("catalog-1", self.root, NOW, self.envelope)
        pilot = pub.Rehearsal(NOW)
        with self.assertRaises(ValueError):
            release.root_check(pilot.rotation(False), pilot.bootstrap(), NOW)

    def test_extra_objects_and_symlinks_refused(self):
        for folder in (self.site, self.site / "v1", self.site / "v1/packages"):
            extra = folder / "unexpected"
            extra.touch()
            with self.assertRaises(ValueError):
                self.verify()
            extra.unlink()
        path = next((self.site / "v1/packages").iterdir())
        content = self.tmp / "outside"
        path.rename(content)
        path.symlink_to(content)
        with self.assertRaises(ValueError):
            self.verify()

    def test_signature_and_manifest_checks_are_independent(self):
        index = self.site / "v1/catalog.json"
        signed = pub.document(index)
        payload = release.parse(signed["payload"])
        payload["packs"][0]["permissions"] = {}
        signed["payload"] = pub.compact(payload)
        pub.atomic_json(index, signed)
        with self.assertRaises(InvalidSignature):
            self.verify()
        signed["signature"] = pub.sign(self.key, "catalog", signed["payload"].encode())
        pub.atomic_json(index, signed)
        with self.assertRaisesRegex(ValueError, "manifest"):
            self.verify()

    def test_external_bootstrap_and_immutable_zip(self):
        other = pub.Ed25519PrivateKey.generate()
        fake, _ = release.init_root(other, self.key.public_key(), NOW)
        with self.assertRaises(ValueError):
            release.verify_site(self.site, fake, NOW)
        archive = next((self.site / "v1/packages").iterdir())
        data = archive.read_bytes()
        archive.write_bytes(bytes([data[0] ^ 1]) + data[1:])
        with self.assertRaisesRegex(ValueError, "metadata"):
            self.verify()

    def test_new_sequence_and_withdrawal_preserve_previous_site(self):
        args = argparse.Namespace(action="plan", root=self.site / "v1/root.json", site=self.site,
                                  bootstrap=self.tmp / "bootstrap", head=release.summary(self.verify())["head"],
                                  notices=self.tmp / "notices", reviewer="Independent fixture",
                                  revision="a" * 40, key_id="catalog-1", key=None, bin=None,
                                  output=self.tmp / "out")
        pub.atomic_json(args.bootstrap, self.bootstrap)
        notice = dict(id=self.entry["id"], versions=["1.0.0"], severity="critical", reason="Test only")
        pub.atomic_json(args.notices, [notice])
        before = sha256((self.site / "v1/catalog.json").read_bytes()).digest()
        with patch.object(release, "official_sources", return_value=[]), patch.object(pub, "load_key", return_value=self.key):
            args.confirm = release.stage(args, NOW)["confirm"]
            args.action = "stage"
            args.output = self.site / "private"
            with self.assertRaises(ValueError):
                release.stage(args, NOW)
            args.output = self.tmp / "out"
            pub.atomic_json(args.notices, [dict(notice, severity="advisory")])
            with self.assertRaises(ValueError):
                release.stage(args, NOW)
            pub.atomic_json(args.notices, [notice])
            result = release.stage(args, NOW)
            self.assertEqual(result["offers"], 0)
            self.assertEqual(result["sequence"], 2)
            self.assertEqual(release.verify_site(args.output, self.bootstrap, NOW)["revoked"], [notice])
            self.assertEqual(before, sha256((self.site / "v1/catalog.json").read_bytes()).digest())
            args.site = args.output
            with self.assertRaisesRegex(ValueError, "protected release record"):
                release.stage(args, NOW)

    @unittest.skipUnless(os.environ.get("IRORI_BIN") and shutil.which("git"), "requires local build and Git checkout")
    def test_full_official_tree_and_passive_launcher_checks(self):
        revision = subprocess.check_output(["git", "rev-parse", "HEAD"],
                                                    cwd=release.pilot.EXAMPLES, text=True).strip()
        args = argparse.Namespace(action="plan", root=self.site / "v1/root.json", site=None,
                                  bootstrap=self.tmp / "bootstrap", head="initial", notices=None,
                                  revision=revision, reviewer="Independent fixture", key_id="catalog-1",
                                  key=None, bin=Path(os.environ["IRORI_BIN"]), output=self.tmp / "out")
        pub.atomic_json(args.bootstrap, self.bootstrap)
        args.confirm = release.stage(args, NOW)["confirm"]
        args.action = "stage"
        with patch.object(pub, "load_key", return_value=self.key):
            result = release.stage(args, NOW)
        self.assertEqual(result["offers"], 20)
        data = release.verify_site(args.output, self.bootstrap, NOW)
        self.assertEqual(len(data["packs"]), 5)
        self.assertEqual(len(data["releases"]), 15)
        self.assertTrue(all(e["id"].startswith("irori.") and e["version"] == "1.0.0"
                            for e in release.entries(data)))

    @unittest.skipUnless(os.environ.get("IRORI_BIN") and os.environ.get("IRORI_PILOT_DIR"),
                         "requires the rehearsal build and matching signed pilot")
    def test_staged_index_checks_do_not_advance_the_active_profile(self):
        home = self.tmp / "isolated"
        home.mkdir()
        pilot = Path(os.environ["IRORI_PILOT_DIR"]).resolve()
        env = dict(os.environ, HOME=str(home), IRORI_HOME=str(home / "irori"),
                   IRORI_REHEARSAL_DIR=str(pilot / "01-initial"))
        command = [os.environ["IRORI_BIN"], "ext", "catalog-check"]

        def check(*args):
            return subprocess.run([*command, *args], env=env, capture_output=True, timeout=20)

        index = pilot / "08-full/v1/catalog.json"
        result = check("--index", index)
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertEqual((report["seq"], report["compatible"]), (8, 21))
        self.assertEqual(report["index_sha256"], sha256(index.read_bytes()).hexdigest())
        altered = self.tmp / "altered.json"
        altered.write_bytes(index.read_bytes().replace(b"Irori Atlas", b"Irori atlas"))
        self.assertNotEqual(check("--index", altered).returncode, 0)
        self.assertNotEqual(check("--index", self.site / "v1/catalog.json").returncode, 0)
        active = check()
        self.assertEqual(active.returncode, 0, active.stderr)
        self.assertEqual(json.loads(active.stdout)["seq"], 1)

    def test_production_gate_rejects_test_root_stale_binary_and_weak_isolation(self):
        payload = self.verify()
        expected = dict(rehearsal=False, origin="https://addons.irori.app", seq=1,
                        compatible=1, index_sha256=sha256((self.site / "v1/catalog.json").read_bytes()).hexdigest(),
                        bootstrap_sha256=sha256(pub.compact(self.bootstrap).encode()).hexdigest())

        def check(index, mode):
            health = dict(ok=True, probe=True, platform="linux", isolation=mode)
            responses = [argparse.Namespace(stdout=pub.compact(r)) for r in (index, health)]
            with patch.object(subprocess, "run", side_effect=responses):
                return release.production_check(Path(__file__), self.site, self.bootstrap, payload)

        self.assertEqual(check(expected, "os_wrapper")["compatible"], 1)
        for field, value in [("rehearsal", True), ("seq", 3), ("origin", "http://invalid"),
                             ("bootstrap_sha256", "0" * 64), ("index_sha256", "1" * 64)]:
            with self.assertRaisesRegex(ValueError, "release client"):
                check(dict(expected, **{field: value}), "os_wrapper")
        with self.assertRaisesRegex(ValueError, "sandbox"):
            check(expected, "process_hardening")
