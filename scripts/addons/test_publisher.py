"""Offline rehearsal tests. The launcher never needs the Python signing library."""

from __future__ import annotations

import argparse
import copy
import hashlib
import importlib.util
import io
import json
from pathlib import Path
import shutil
import tempfile
import unittest
from unittest.mock import patch
import zipfile

HAS_CRYPTO = importlib.util.find_spec("cryptography") is not None
if HAS_CRYPTO:
    from cryptography.exceptions import InvalidSignature
    if __package__:
        from . import audit, pilot, publisher as pub, review
    else:
        import audit
        import pilot
        import publisher as pub
        import review

NOW = 1_800_000_000


def packed(files: dict[str, bytes]) -> bytes:
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w", zipfile.ZIP_DEFLATED) as writer:
        for name, value in files.items():
            writer.writestr(name, value)
    return data.getvalue()


@unittest.skipUnless(HAS_CRYPTO, "install cryptography for the optional offline signing tools")
class RehearsalTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name)
        self.decisions = pub.document(pilot.HERE / "reviews.json")
        self.candidates = list(pilot.candidates(pilot.EXAMPLES, self.decisions))
        self.signer = pub.Rehearsal(NOW)
        self.files, self.review = self.candidates[0]
        self.baseline = self.signer.approve(self.files, self.review)
        self.live = self.path / "v1"
        self.out = self.path / "pilot"

    def payload(self, number):
        path = self.out / pilot.CHAPTERS[number - 1] / "v1" / "catalog.json"
        return json.loads(pub.document(path)["payload"])

    def test_full_workflow(self):
        pilot.build(self.out, issued=NOW)
        self.assertEqual(len(audit.inspect_pilot(self.out, NOW)), 25)
        self.assertNotIn("releases", self.payload(1))
        second, third = self.payload(2), self.payload(3)
        self.assertEqual(second["releases"], list(reversed(third["releases"])))
        self.assertEqual([e["version"] for e in second["packs"]], ["1.0.0"])
        self.assertEqual(second["releases"][0]["irori"], ">=2.0.0")
        self.assertTrue(self.payload(4)["releases"][-1]["entry"]["permissions"]["kv"])
        self.assertEqual(self.payload(5)["revoked"][0]["severity"], "advisory")
        self.assertEqual(self.payload(6)["revoked"][0]["severity"], "critical")
        self.assertFalse(self.payload(6)["packs"])
        self.assertEqual(self.payload(7)["releases"][0]["entry"]["version"], "1.0.3")
        self.assertEqual(self.payload(9)["revoked"], self.payload(6)["revoked"])
        self.assertEqual(self.payload(8)["key_id"], "pilot-1")
        self.assertEqual(self.payload(9)["key_id"], "pilot-2")
        self.assertEqual(self.payload(8)["packs"], self.payload(9)["packs"])
        self.assertTrue(any(p["id"] == "example.shelf" for p in self.payload(8)["packs"]))

    def test_new_public_keys_same_archives_and_no_private_material(self):
        other = self.path / "other"
        pilot.build(self.out, issued=NOW)
        pilot.build(other, issued=NOW)
        self.assertNotEqual(pub.document(self.out / "bootstrap.json"), pub.document(other / "bootstrap.json"))
        self.assertEqual(audit.inspect_pilot(self.out, NOW), audit.inspect_pilot(other, NOW))
        with self.assertRaises(ValueError):
            pilot.build(self.out, issued=NOW)
        for file in self.out.rglob("*"):
            if file.is_file():
                self.assertIn(file.suffix, {".json", ".zip"})
                self.assertNotIn(b"PRIVATE KEY", file.read_bytes())

    def test_expired_and_modified_catalog(self):
        pilot.build(self.out, issued=NOW)
        with self.assertRaises(ValueError):
            audit.inspect_pilot(self.out, NOW + 91 * pub.DAY)
        path = self.out / pilot.CHAPTERS[0] / "v1/catalog.json"
        envelope = pub.document(path)
        envelope["payload"] += " "
        pub.atomic_json(path, envelope)
        with self.assertRaises(InvalidSignature):
            audit.inspect_pilot(self.out, NOW)

    def test_unknown_rotation_root(self):
        pilot.build(self.out, issued=NOW)
        path = self.out / pilot.CHAPTERS[-1] / "v1/root.json"
        pub.atomic_json(path, self.signer.rotation(True))
        with self.assertRaises(InvalidSignature):
            audit.inspect_pilot(self.out, NOW)

    def test_corrupt_package(self):
        pilot.build(self.out, issued=NOW)
        path = next(self.out.rglob("*.zip"))
        raw = path.read_bytes()
        for changed in [raw[:-1], b"X" + raw[1:]]:
            path.write_bytes(changed)
            with self.assertRaises(ValueError):
                audit.inspect_pilot(self.out, NOW)

    def test_review_required_and_namespace_reserved(self):
        for update in [dict(decision="rejected"), dict(owner="Contributor"), dict(id="irori.other"),
                       dict(reviewer="irori"), dict(license=""), dict(sha256="0" * 64)]:
            with self.subTest(update=update), self.assertRaises(ValueError):
                self.signer.approve(self.files, {**self.review, **update})

    def test_reject_ambiguous_external_authorship(self):
        files, review_data = self.candidates[-1]
        self.signer.approve(files, review_data)
        with self.assertRaisesRegex(ValueError, "owners"):
            self.signer.approve(files, {**review_data, "owner": "Another creator"})

    def test_changed_script_requires_new_review_and_version(self):
        changed = {**self.files, "index.js": self.files["index.js"] + b"\n"}
        with self.assertRaisesRegex(ValueError, "reviewed source"):
            self.signer.approve(changed, self.review)
        new_pin = hashlib.sha256(pub.archive(changed)).hexdigest()
        with self.assertRaisesRegex(ValueError, "existing version"):
            self.signer.approve(changed, {**self.review, "sha256": new_pin})

    def test_incomplete_or_ambiguous_release_never_signed(self):
        other = self.signer.approve(*self.candidates[1])
        for fallback in [[other], [self.baseline] * 2,
                         [{**self.baseline, "permissions": {"secrets": True}}]]:
            with self.assertRaises(ValueError):
                self.signer.publish(self.live, 1, fallback, [], [])
        self.assertFalse((self.live / "catalog.json").exists())

    def test_corrupt_destination_preserves_previous_index(self):
        self.signer.publish(self.live, 1, [self.baseline], [], [])
        old = (self.live / "catalog.json").read_bytes()
        entry = self.signer.approve(*self.candidates[-1])
        path = self.live / "packages" / pub.filename(entry["id"], entry["version"])
        path.write_bytes(b"incomplete")
        with self.assertRaisesRegex(ValueError, "immutable"):
            self.signer.publish(self.live, 2, [entry], [], [])
        self.assertEqual((self.live / "catalog.json").read_bytes(), old)
        self.assertEqual(path.read_bytes(), b"incomplete")

    def test_broken_write_and_replay_leave_last_snapshot(self):
        self.signer.publish(self.live, 2, [self.baseline], [], [])
        old = (self.live / "catalog.json").read_bytes()
        for seq in [1, 2]:
            with self.assertRaisesRegex(ValueError, "sequence"):
                self.signer.publish(self.live, seq, [], [], [])
        with patch.object(Path, "replace", side_effect=OSError("disk full")), self.assertRaises(OSError):
            self.signer.publish(self.live, 3, [], [], [])
        self.assertEqual((self.live / "catalog.json").read_bytes(), old)

    def test_critical_release_cannot_be_relisted(self):
        critical = dict(id=pilot.BACKLOG, severity="critical", versions=["1.0.0"], reason="test")
        with self.assertRaisesRegex(ValueError, "revoked"):
            self.signer.publish(self.live, 1, [self.baseline], [], [critical])

    def test_unreviewed_sources_and_duplicate_keys(self):
        sources = self.path / "examples"
        shutil.copytree(pilot.EXAMPLES, sources)
        path = sources / "official/backlog/extension.json"
        path.write_text('{"id":"irori.backlog",' + path.read_text()[1:])
        with self.assertRaisesRegex(ValueError, "repeated"):
            pilot.build(self.out, sources=sources, issued=NOW)
        self.assertFalse(self.out.exists())

    def test_traversal_in_source_rejected(self):
        decisions = copy.deepcopy(self.decisions)
        decisions["projects"]["example.shelf"]["path"] = "../external"
        with self.assertRaisesRegex(ValueError, "source path"):
            list(pilot.candidates(pilot.EXAMPLES, decisions))

    def test_creator_receipt_with_review_pin(self):
        files, _ = self.candidates[-1]
        package = packed(files)
        picture = b"\x89PNG\r\n\x1a\n" + b"fixture"
        meta = pub.manifest(files)
        receipt = dict(schema=1, kind="extension", action="release", author="Ana",
                       name=meta["name"], id=meta["id"], version=meta["version"], files=sorted(files),
                       permissions=meta["permissions"], package=review.PACKAGE, size_bytes=len(package),
                       details=dict(license="MIT", compatibility=">=1.7.0", changes="Initial",
                                    permission_purpose="Read the visible games"),
                       sha256=hashlib.sha256(package).hexdigest(),
                       preview_sha256=hashlib.sha256(picture).hexdigest())
        packet = packed({"review.json": json.dumps(receipt).encode(),
                         "preview.png": picture, review.PACKAGE: package})
        path = self.path / "review.zip"
        path.write_bytes(packet)
        args = argparse.Namespace(packet=path, decision=None, output=self.path / "response.json",
                                  source=pilot.EXAMPLES / "desktop/first-session", bin="irori",
                                  reviewer="Bia", reason="Checked the reviewed source")
        args.confirm = review.review_packet(args)["packet_sha256"]
        args.decision = "approved"
        with patch.object(review, "check") as verify:
            self.assertEqual(review.review_packet(args)["decision"], "approved")
            verify.assert_called_once_with("irori", package)
        args.decision = "changes-requested"
        args.output = self.path / "feedback.json"
        self.assertEqual(review.review_packet(args)["reason"], args.reason)
        args.confirm = "0" * 64
        with self.assertRaises(ValueError):
            review.review_packet(args)
        with self.assertRaises(ValueError):
            review.read_entries(packed({"../preview.png": b"bad"}), review.PACKET_LIMITS)
        with self.assertRaises(ValueError):
            review.confirm_source({**files, "index.js": b"changed"}, args.source)


if __name__ == "__main__":
    unittest.main()
