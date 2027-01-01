"""Offline owner, review and promotion tests. Set IRORI_COMMUNITY_BIN for the real CLI."""

from __future__ import annotations

import argparse
from hashlib import sha256
import importlib.util
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import time
import unittest
from unittest.mock import patch
import zlib

HAS_CRYPTO = importlib.util.find_spec("cryptography") is not None
if HAS_CRYPTO:
    from cryptography.exceptions import InvalidSignature
    from cryptography.hazmat.primitives.serialization import Encoding, NoEncryption, PrivateFormat
    if __package__:
        from . import community, publisher as pub, release, review
        from .test_publisher import packed
    else:
        import community
        import publisher as pub
        import release
        import review
        from test_publisher import packed

ID = "community.first"
EXAMPLES = Path(__file__).resolve().parents[2] / "examples/extensions"


def picture() -> bytes:
    def chunk(name: bytes, data: bytes):
        return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">2I5B", 320, 180, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(bytes((320 * 3 + 1) * 180))) + chunk(b"IEND", b""))


@unittest.skipUnless(HAS_CRYPTO and os.name == "posix", "requires POSIX and cryptography")
class CommunityTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.now = int(time.time()) - 10
        self.binary = os.environ.get("IRORI_COMMUNITY_BIN")
        if not self.binary:
            self.enterContext(patch.object(community, "validate_with_launcher"))
            self.enterContext(patch.object(review, "check"))
        self.keys = {}
        for role in ("author", "curator", "root-main", "catalog-main"):
            key = pub.Ed25519PrivateKey.generate()
            self.keys[role] = key
            path = self.tmp / role
            path.touch(mode=0o600)
            path.write_bytes(key.private_bytes(Encoding.PEM, PrivateFormat.PKCS8, NoEncryption()))

        def trusted(role):
            return pub.trusted(role, self.keys[role], self.now)

        self.bootstrap, root = release.init_root(self.keys["root-main"],
                                                 self.keys["catalog-main"].public_key(), self.now)
        pub.atomic_json(self.tmp / "bootstrap.json", self.bootstrap)
        signer = pub.Signer("catalog-1", self.keys["catalog-main"], self.now, root)
        files = pub.read_source(EXAMPLES / "official/backlog")
        approval = dict(id="irori.backlog", owner="Irori", version="1.0.0", license="GPL-3.0-or-later",
                        reviewer="Bia", decision="approved", changes="Initial", purpose="Find games",
                        sha256=sha256(pub.archive(files)).hexdigest(), description="List games",
                        pt_BR="Listar jogos", tags=["backlog"], irori="*",
                        source=dict(repository="irori-app/irori", revision="a" * 40,
                                    path="examples/extensions/official/backlog"))
        self.official = signer.approve(files, approval)
        self.site = self.tmp / "original"
        self.notice = dict(id=ID, severity="critical", versions=["0.1.0"], reason="Synthetic withdrawal")
        signer.publish(self.site / "v1", 1, [self.official], [], [self.notice])
        self.policy = dict(owners={ID: dict(author="Ana", repository="ana/first",
                                             public_key=trusted("author")["public_key"])},
                           reviewers={"Bia": trusted("curator")["public_key"]})
        pub.atomic_json(self.tmp / "policy.json", self.policy)
        self.submit("1.0.0")

    def cli(self, *args):
        home = self.tmp / "profile"
        run = subprocess.run([Path(self.binary).resolve(), "ext", *args], check=True, text=True,
                             cwd=self.tmp, env={**os.environ, **review.isolated_paths(home)},
                             timeout=30, stdout=subprocess.PIPE)
        return run.stdout

    def submit(self, version: str):
        work = self.tmp / version
        work.mkdir()
        src = work / ID
        src.mkdir()
        files = pub.read_source(EXAMPLES / "desktop/first-session")
        meta = pub.manifest(files)
        meta.update(id=ID, version=version)
        if version != "1.0.0":
            meta["permissions"]["kv"] = True
        files["extension.json"] = pub.compact(meta).encode()
        for name, data in files.items():
            (src / name).write_bytes(data)
        metadata = dict(license="MIT", compatibility=">=1.7.0", changes="List games",
                        permission_purpose="Read visible games and save preferences", dependencies=[])
        packet = work / "packet.zip"
        if self.binary:
            self.cli("build", src, "--output", work / review.PACKAGE)
            pub.atomic_json(work / "release.json", dict(metadata, author="Ana"))
            (work / "card.png").write_bytes(picture())
            flags = ["submit", work / review.PACKAGE, work / "release.json", work / "card.png"]
            confirmation = self.cli(*flags).split("--confirm ")[1].split()[0]
            self.cli(*flags, "--confirm", confirmation, "--output", packet)
        else:
            package = packed(files)
            metadata = dict(schema=1, kind="extension", action="release", author="Ana", details=metadata,
                            name=meta["name"], id=ID, version=version, files=sorted(files), targets=None,
                            permissions=meta["permissions"], package=review.PACKAGE, size_bytes=len(package),
                            sha256=sha256(package).hexdigest(), preview_sha256=sha256(picture()).hexdigest())
            packet.write_bytes(packed({"review.json": pub.compact(metadata).encode(),
                                       "preview.png": picture(), review.PACKAGE: package}))
        current = release.verify_site(self.site, self.bootstrap, int(time.time()))
        self.common = dict(source=src, packet=packet, repository="ana/first", path="app", revision="b" * 40,
                           site=self.site, head=community.digest(current), bootstrap=self.tmp / "bootstrap.json",
                           policy=self.tmp / "policy.json", bin=Path(self.binary or "test-irori"),
                           receipt=work / "decision.json", claim=work / "claim.json", endorsement=work / "review.json",
                           confirm=sha256(packet.read_bytes()).hexdigest(), key_id="catalog-1")
        self.out = work / "promoted"
        self.execute("claim")
        args = argparse.Namespace(**self.common, decision="approved", reviewer="Bia",
                                  reason="Reviewed the changes", output=self.common["receipt"])
        review.review_packet(args)

    def execute(self, action: str, **changes):
        roles = {"claim": "author", "endorse": "curator", "promote": "catalog-main"}
        output = dict(claim=self.common["claim"], endorse=self.common["endorsement"]).get(action, self.out)
        options = dict(self.common, action=action, output=output, key=self.tmp / roles.get(action, "unused"))
        options.update(changes)
        return community.run(argparse.Namespace(**options))

    def test_two_signed_releases_preserve_packages_grants_and_revocations(self):
        self.assertIsNone(self.execute("triage")["previous_version"])
        self.execute("endorse")
        self.assertEqual(self.execute("promote")["sequence"], 2)
        initial = self.out
        self.site = initial
        self.submit("1.0.1")
        triage = self.execute("triage")
        self.assertNotIn("kv", triage["previous_permissions"])
        self.assertTrue(triage["review"]["permissions"]["kv"])
        self.execute("endorse")
        result = self.execute("promote")
        payload = release.verify_site(self.out, self.bootstrap, int(time.time()))
        self.assertEqual(result["head"], community.digest(payload))
        self.assertEqual(payload["seq"], 3)
        self.assertEqual(payload["packs"], [self.official])
        self.assertEqual(payload["revoked"], [self.notice])
        self.assertEqual([row["entry"]["version"] for row in payload["releases"]], ["1.0.0", "1.0.1"])
        package = review.inspect_packet(self.common["packet"].read_bytes())[1]
        self.assertEqual((self.out / "v1/packages" / pub.filename(ID, "1.0.1")).read_bytes(), package)
        for item in self.out.rglob("*"):
            if item.is_file():
                self.assertNotIn(b"PRIVATE KEY", item.read_bytes())

    def test_replay_and_downgrade(self):
        self.execute("endorse")
        result = self.execute("promote")
        with self.assertRaisesRegex(ValueError, "version must increase"):
            self.execute("promote", site=self.out, head=result["head"], output=self.tmp / "replay")
        with self.assertRaisesRegex(ValueError, "protected release record"):
            self.execute("promote", head=result["head"], output=self.tmp / "fork")
        self.site = self.out
        self.submit("0.8.0")
        with self.assertRaisesRegex(ValueError, "version must increase"):
            self.execute("triage")

    def test_critical_revocation(self):
        self.submit("0.1.0")
        with self.assertRaisesRegex(ValueError, "withdrawal"):
            self.execute("endorse")

    def test_owner_key_substitution_after_first_release(self):
        self.execute("endorse")
        self.execute("promote")
        self.site = self.out
        self.submit("1.0.2")
        new = pub.trusted("new", pub.Ed25519PrivateKey.generate(), self.now)
        self.policy["owners"][ID]["public_key"] = new["public_key"]
        pub.atomic_json(self.common["policy"], self.policy)
        with self.assertRaisesRegex(ValueError, "another owner"):
            self.execute("triage")

    def test_approval_expiry_and_overwrite(self):
        self.execute("endorse")
        with patch.object(time, "time", return_value=self.now + 15 * pub.DAY):
            with self.assertRaisesRegex(ValueError, "expired review"):
                self.execute("promote")
        with self.assertRaisesRegex(ValueError, "new output"):
            self.execute("promote", output=self.site)
        with self.assertRaisesRegex(ValueError, "outside"):
            self.execute("promote", output=self.site / "extra")
        self.assertFalse(self.out.exists())

    def test_altered_packet_or_review(self):
        self.execute("endorse")
        packet = self.common["packet"]
        old = packet.read_bytes()
        packet.write_bytes(old + b"tampered")
        with self.assertRaisesRegex(ValueError, "exact approval"):
            self.execute("promote")
        packet.write_bytes(old)
        path = self.common["endorsement"]
        doc = pub.document(path)
        doc["payload"]["receipt"]["reason"] = "changed"
        pub.atomic_json(path, doc)
        with self.assertRaises(InvalidSignature):
            self.execute("promote")
        self.assertFalse(self.out.exists())

    def test_unsigned_receipt_cannot_publish(self):
        with self.assertRaises(KeyError):
            self.execute("promote", endorsement=self.common["receipt"])
        path = self.common["receipt"]
        original = pub.document(path)
        for changed in [dict(reviewer="Ana"), dict(decision="changes-requested"), dict(id="irori.fake"),
                        dict(version="9.0.0"), dict(sha256="0" * 64)]:
            pub.atomic_json(path, {**original, **changed})
            with self.assertRaisesRegex(ValueError, "exact approval"):
                self.execute("endorse")
        self.assertFalse(self.out.exists())

    def test_owner_source_and_review_must_match(self):
        path = self.common["claim"]
        claim = pub.document(path)
        claim["payload"]["source"]["revision"] = "0" * 40
        pub.atomic_json(path, claim)
        with self.assertRaises(InvalidSignature):
            self.execute("triage")
        other = self.tmp / "other"
        self.execute("claim", output=other, repository="another/repo")
        with self.assertRaisesRegex(ValueError, "unauthorized source"):
            self.execute("triage", claim=other)
        self.execute("claim", output=self.tmp / "valid")
        (self.common["source"] / "index.js").write_bytes(b"// changed")
        with self.assertRaisesRegex(ValueError, "reviewed source"):
            self.execute("endorse", claim=self.tmp / "valid")

    def test_changed_base_after_approval_needs_fresh_endorsement(self):
        self.execute("endorse")
        root = pub.document(self.site / "v1/root.json")
        signer = pub.Signer("catalog-1", self.keys["catalog-main"], self.now, root)
        archive = self.site / "v1/packages" / pub.filename(self.official["id"], self.official["version"])
        signer.retain(self.official, archive.read_bytes())
        later = self.tmp / "updated"
        signer.publish(later / "v1", 2, [self.official], [], [self.notice])
        catalog = release.verify_site(later, self.bootstrap, int(time.time()))
        with self.assertRaisesRegex(ValueError, "different catalog"):
            self.execute("promote", site=later, head=release.summary(catalog)["head"])
        self.assertFalse(self.out.exists())

    def test_unenrolled_author_and_wrong_role_keys(self):
        with self.assertRaisesRegex(ValueError, "reviewer key"):
            self.execute("endorse", key=self.tmp / "author")
        self.execute("endorse")
        with self.assertRaisesRegex(ValueError, "catalog signing key"):
            self.execute("promote", key=self.tmp / "curator")
        self.policy["owners"][ID]["author"] = "Another"
        pub.atomic_json(self.common["policy"], self.policy)
        with self.assertRaisesRegex(ValueError, "enrolled author"):
            self.execute("promote")
        self.assertFalse(self.out.exists())

    def test_private_keys_must_be_isolated(self):
        key = self.tmp / "curator"
        key.chmod(0o644)
        with self.assertRaisesRegex(ValueError, "0600"):
            pub.load_key(key)
        link = self.tmp / "linked"
        link.symlink_to(self.tmp / "author")
        with self.assertRaises(OSError):
            pub.load_key(link)
        self.policy["reviewers"]["Bia"] = self.policy["owners"][ID]["public_key"]
        pub.atomic_json(self.common["policy"], self.policy)
        with self.assertRaisesRegex(ValueError, "independent"):
            self.execute("triage")

    def test_permissions_and_reserved_namespace(self):
        outer = review.read_entries(self.common["packet"].read_bytes(), review.PACKET_LIMITS)
        info = json.loads(outer["review.json"])
        for mutation in [dict(author="Ｉrori"), dict(author="Ir\u200bori"),
                         dict(permissions={"library_read": 1, "ui_slots": ["sidebar_page"]})]:
            outer["review.json"] = pub.compact({**info, **mutation}).encode()
            with self.assertRaisesRegex(ValueError, "reserved identity"):
                review.inspect_packet(packed(outer))
        files = review.read_entries(outer[review.PACKAGE], review.STUDIO)
        info["id"] = "irori.hijack"
        files["extension.json"] = pub.compact(dict(pub.manifest(files), id=info["id"])).encode()
        outer[review.PACKAGE] = packed(files)
        info.update(sha256=sha256(outer[review.PACKAGE]).hexdigest(), size_bytes=len(outer[review.PACKAGE]))
        outer["review.json"] = pub.compact(info).encode()
        with self.assertRaisesRegex(ValueError, "reserved identity"):
            review.inspect_packet(packed(outer))


if __name__ == "__main__":
    unittest.main()
