#!/usr/bin/env python3
"""Offline handoff of a Studio extension from its author to an independent reviewer and publisher."""

from __future__ import annotations

import argparse
from base64 import b64decode
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import zipfile

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

if __package__:
    from . import publisher as pub, release, review
else:
    import publisher as pub
    import release
    import review

CLAIM = "community-source"
ENDORSEMENT = "community-review"
VALIDITY = 14 * pub.DAY


def digest(value: dict) -> str:
    return sha256(pub.compact(value).encode()).hexdigest()


def read_document(path: Path) -> dict:
    return release.parse(release.bounded(path, release.ROOT_MAX))


def seal(path: Path, key: pub.Ed25519PrivateKey, domain: str, payload: dict) -> dict:
    signature = pub.sign(key, domain, pub.compact(payload).encode())
    envelope = dict(payload=payload, signature=signature)
    with path.open("x", encoding="utf-8") as out:
        out.write(pub.compact(envelope) + "\n")
    return envelope


def verify(envelope: dict, public_key: str, domain: str) -> dict:
    if set(envelope) != {"payload", "signature"}:
        raise ValueError("expected a signed envelope")
    key = Ed25519PublicKey.from_public_bytes(b64decode(public_key, validate=True))
    message = b"irori-addons-v1:" + domain.encode() + b"\0" + pub.compact(envelope["payload"]).encode()
    key.verify(b64decode(envelope["signature"], validate=True), message)
    return envelope["payload"]


def validate_with_launcher(binary: Path, raw: bytes, submitted: dict, package: bytes) -> None:
    """Reconstruct the CLI's passive review, including compatibility, dependencies and image."""
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        (folder / review.PACKAGE).write_bytes(package)
        (folder / "preview.png").write_bytes(review.read_entries(raw, review.PACKET_LIMITS)["preview.png"])
        metadata = dict(submitted["details"], author=submitted["author"])
        pub.atomic_json(folder / "release.json", metadata)
        run = subprocess.run(
            [binary.resolve(strict=True), "ext", "submit", review.PACKAGE, "release.json", "preview.png"],
            cwd=folder, env={**os.environ, **review.isolated_paths(folder)}, timeout=30,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True,
        )
        actual, _ = json.JSONDecoder(object_pairs_hook=pub.unique_keys).raw_decode(run.stdout.decode())
        if pub.compact(actual) != pub.compact(submitted):
            raise ValueError("review differs from the launcher's passive validation")


def version(text: str) -> tuple[int, ...]:
    if not pub.VERSION.fullmatch(text):
        raise ValueError("expected a stable version")
    numbers = tuple(map(int, text.split(".")))
    if max(numbers) >= 2**64:
        raise ValueError("oversized version")
    return numbers


def check_history(catalog: dict, submitted: dict, owner: dict) -> dict:
    addon = submitted["id"]
    candidate = version(submitted["version"])
    prior = [e for e in release.entries(catalog) if e["id"] == addon]
    if len(prior) >= 128:
        raise ValueError("release history full, review the retention policy")
    for old in prior:
        if (old["kind"] != "extension" or old["author"] != owner["author"]
                or old["source"]["repository"] != owner["repository"]
                or old["review"]["owner_key"] != owner["public_key"]):
            raise ValueError("existing release belongs to another owner")
        if candidate <= version(old["version"]):
            raise ValueError("version must increase")
    for notice in catalog.get("revoked", []):
        if notice["id"] != addon:
            continue
        if notice["versions"] == "*" or any(candidate <= version(v) for v in notice["versions"]):
            raise ValueError("ID blocked or release predates a withdrawal")
    return max(prior, key=lambda e: version(e["version"]), default={})


def credentials(bootstrap: dict, policy: dict, submitted: dict) -> dict:
    owner = policy["owners"].get(submitted["id"])
    if not owner or owner["author"] != submitted["author"]:
        raise ValueError("no enrolled author for this ID")
    # Resolve identities only from the operator's policy. A key cannot play two roles.
    reserved = {b64decode(k["public_key"], validate=True)
                for k in bootstrap["catalog_keys"] + bootstrap["root_keys"]}
    author_keys = {b64decode(a["public_key"], validate=True) for a in policy["owners"].values()}
    reviewers = {b64decode(k, validate=True) for k in policy["reviewers"].values()}
    if (reserved & (author_keys | reviewers) or reviewers & author_keys
            or len(reviewers) != len(policy["reviewers"])):
        raise ValueError("independent signing keys required")
    return owner


def check_receipt(receipt: dict, submitted: dict, packet_sha256: str, policy: dict) -> str:
    name = receipt["reviewer"]
    reason = receipt["reason"]
    expected = dict(schema=1, decision="approved", reviewer=name, reason=reason,
                    owner=submitted["author"], id=submitted["id"], version=submitted["version"],
                    sha256=submitted["sha256"], packet_sha256=packet_sha256)
    if (pub.compact(receipt) != pub.compact(expected) or not reason.strip() or len(reason) > 512
            or not review.identity(name) or review.identity(name) == review.identity(submitted["author"])
            or name not in policy["reviewers"]):
        raise ValueError("expected the enrolled independent reviewer's exact approval")
    return policy["reviewers"][name]


def check_claim(claim: dict, owner: dict, packet_sha256: str) -> dict:
    payload = verify(claim, owner["public_key"], CLAIM)
    source = payload["source"]
    if (payload["packet_sha256"] != packet_sha256 or set(source) != {"repository", "revision", "path"}
            or source["repository"] != owner["repository"]):
        raise ValueError("different packet or unauthorized source")
    pub.check_source(source)
    return source


def promote(args, now: int, bootstrap: dict, catalog: dict, endorsement: dict,
            entry: dict, package: bytes) -> dict:
    root = read_document(args.site / "v1/root.json")
    release.root_check(root, bootstrap, now)
    signer = pub.Signer(args.key_id, pub.load_key(args.key), now, root)
    for old in release.entries(catalog):
        path = args.site / "v1/packages" / pub.filename(old["id"], old["version"])
        signer.retain(old, release.bounded(path, old["size_bytes"]))
    entry["review"]["endorsement_sha256"] = digest(endorsement)
    signed = signer.package(entry, package)
    row = dict(entry=signed, irori=signed["details"]["compatibility"],
               platforms=pub.PLATFORMS, api_version=1)
    releases = [*catalog.get("releases", []), row]
    with tempfile.TemporaryDirectory(dir=args.output.parent) as tmp:
        staged = Path(tmp) / "site"
        signer.publish(staged / "v1", catalog["seq"] + 1, catalog["packs"],
                       releases, catalog.get("revoked", []))
        result = release.verify_site(staged, bootstrap, now)
        staged.rename(args.output)
    return dict(id=signed["id"], version=signed["version"], sha256=signed["sha256"],
                **release.summary(result))


def run(args: argparse.Namespace) -> dict:
    now = int(time.time())
    raw = review.read_packet(args.packet)
    fingerprint = sha256(raw).hexdigest()
    submitted, package, files = review.inspect_packet(raw)
    if args.action in ("claim", "endorse") and args.confirm != fingerprint:
        raise ValueError("confirm the exact review packet")
    if args.action == "claim":
        source = dict(repository=args.repository, revision=args.revision, path=args.path)
        pub.check_source(source)
        return seal(args.output, pub.load_key(args.key), CLAIM, dict(source=source, packet_sha256=fingerprint))

    if args.action != "triage":
        if args.output.exists() or args.output.is_symlink():
            raise ValueError("choose a new output location")
        if args.output.resolve().is_relative_to(args.site.resolve()):
            raise ValueError("place the output outside the active site")
    policy = read_document(args.policy)
    bootstrap = read_document(args.bootstrap)
    owner = credentials(bootstrap, policy, submitted)
    catalog = release.verify_site(args.site, bootstrap, now)
    head = release.summary(catalog)["head"]
    if head != args.head:
        raise ValueError("base catalog differs from the protected release record")
    previous = check_history(catalog, submitted, owner)
    if args.action == "promote":
        endorsement = read_document(args.endorsement)
        data = endorsement["payload"]
        reviewer = check_receipt(data["receipt"], submitted, fingerprint, policy)
        verify(endorsement, reviewer, ENDORSEMENT)
        if (data["head"] != head or data["bootstrap"] != digest(bootstrap)
                or not 0 <= now - data["issued_at"] < VALIDITY):
            raise ValueError("expired review or different catalog")
        claim = data["claim"]
    else:
        claim = read_document(args.claim)
    source = check_claim(claim, owner, fingerprint)
    validate_with_launcher(args.bin, raw, submitted, package)
    if args.action == "triage":
        return dict(status="awaiting-review", packet_sha256=fingerprint, source=source,
                    previous_version=previous.get("version"), previous_permissions=previous.get("permissions"),
                    review=submitted)
    if args.action == "endorse":
        review.confirm_source(files, args.source)
        receipt = read_document(args.receipt)
        reviewer = check_receipt(receipt, submitted, fingerprint, policy)
        key = pub.load_key(args.key)
        if pub.trusted("reviewer", key, now)["public_key"] != reviewer:
            raise ValueError("expected the enrolled reviewer key")
        return seal(args.output, key, ENDORSEMENT, dict(
            issued_at=now, bootstrap=digest(bootstrap), head=head, receipt=receipt, claim=claim))
    entry = {k: submitted[k] for k in ("kind", "id", "version", "author", "name", "details", "permissions")}
    entry.update(source=source, description=submitted["details"]["changes"],
                 review=dict(owner_key=owner["public_key"], packet_sha256=fingerprint))
    return promote(args, now, bootstrap, catalog, endorsement, entry, package)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(dest="action", required=True)
    for name in ("claim", "triage", "endorse", "promote"):
        sub = actions.add_parser(name)
        sub.add_argument("packet", type=Path)
        if name != "triage":
            sub.add_argument("--key", required=True, type=Path)
            sub.add_argument("--output", required=True, type=Path)
        if name in ("claim", "endorse"):
            sub.add_argument("--confirm", required=True)
        if name == "claim":
            for field in ("repository", "revision", "path"):
                sub.add_argument("--" + field, required=True)
            continue
        for field in ("site", "bootstrap", "policy", "bin"):
            sub.add_argument("--" + field, required=True, type=Path)
        sub.add_argument("--head", required=True, help="trusted digest of the deployed payload")
        if name == "promote":
            sub.add_argument("--endorsement", required=True, type=Path)
            sub.add_argument("--key-id", required=True)
        else:
            sub.add_argument("--claim", required=True, type=Path)
        if name == "endorse":
            sub.add_argument("--receipt", required=True, type=Path)
            sub.add_argument("--source", required=True, type=Path)
    try:
        print(json.dumps(run(parser.parse_args()), indent=2, allow_nan=False))
    except InvalidSignature:
        parser.error("invalid signature")
    except (OSError, ValueError, TypeError, KeyError, AttributeError, RecursionError,
            subprocess.SubprocessError, zipfile.BadZipFile) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
