#!/usr/bin/env python3
"""Check signed pilot snapshots and optionally run the reviewed ZIPs with Irori."""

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

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

if __package__:
    from . import pilot
else:
    import pilot

from extension_profiles import isolated_paths

pub = pilot.pub


def verify(keys: list, signature: dict, prefix: bytes, data: bytes, now: int) -> None:
    keys = [k for k in keys if k["key_id"] == signature["key_id"]
            and k["valid_from"] <= now <= k["valid_until"]]
    if len(keys) != 1:
        raise ValueError("untrusted or inactive key")
    key = Ed25519PublicKey.from_public_bytes(b64decode(keys[0]["public_key"], validate=True))
    key.verify(b64decode(signature["signature"], validate=True), prefix + data)


def inspect_pilot(folder: Path, now: int) -> dict[tuple[str, str], bytes]:
    """Verify against the reviewed sources as well as the run's own public key."""
    reviews = pub.document(pilot.HERE / "reviews.json")
    approved = {(r["id"], r["version"]): (files, r)
                for files, r in pilot.candidates(pilot.EXAMPLES, reviews)}
    bootstrap = pub.document(folder / "bootstrap.json")
    archives = {}
    for seq, chapter in enumerate(pilot.CHAPTERS, 1):
        directory = folder / chapter / "v1"
        rotation = pub.document(directory / "root.json")
        verify(bootstrap["root_keys"], rotation["signatures"][0],
               b"irori-addons-v1:root\0", rotation["payload"].encode(), now)
        root = json.loads(rotation["payload"])
        if (root["version"] != (2 if seq == 9 else 1) or root["threshold"] != 1
                or root["root_keys"] != bootstrap["root_keys"]
                or not root["issued_at"] <= now <= root["expires_at"]):
            raise ValueError("unexpected root")
        old = bootstrap["catalog_keys"][0]
        if seq == 9:
            new = root["catalog_keys"][-1]
            overlap = min(old["valid_until"], new["valid_until"]) - max(old["valid_from"], new["valid_from"])
            if old not in root["catalog_keys"] or new == old or overlap < 540 * pub.DAY:
                raise ValueError("rotation lacks the active key or required overlap")
        elif root != bootstrap:
            raise ValueError("changed root at same version")
        envelope = pub.document(directory / "catalog.json")
        verify(root["catalog_keys"], envelope,
               b"irori-addons-v1:catalog\0", envelope["payload"].encode(), now)
        payload = json.loads(envelope["payload"])
        if (payload["seq"] != seq or payload["key_id"] != envelope["key_id"]
                or not payload["issued_at"] <= now <= payload["expires_at"]):
            raise ValueError("stale or unexpected snapshot")
        entries = payload["packs"] + [row["entry"] for row in payload.get("releases", [])]
        seen = set()
        for entry in entries:
            identity = entry["id"], entry["version"]
            files, review = approved[identity]
            filename = pub.filename(*identity)
            path = directory / "packages" / filename
            if (path.is_symlink() or filename in seen or not path.is_file()
                    or path.stat().st_size != entry["size_bytes"] or path.stat().st_size > 2**21
                    or entry["download_url"] != pub.ORIGIN + filename
                    or entry["author"] != review["owner"] or entry["source"] != review["source"]
                    or entry["permissions"] != pub.manifest(files)["permissions"]
                    or entry["sha256"] != review["sha256"]):
                raise ValueError("archive metadata does not match review")
            seen.add(filename)
            blob = path.read_bytes()
            pub.review_archive(blob, files, review["sha256"])
            verify(root["catalog_keys"], dict(key_id=entry["package_key_id"],
                                              signature=entry["package_signature"]),
                   b"irori-addons-v1:package\0", sha256(blob).digest(), now)
            archives[identity] = blob
        if seen != {p.name for p in (directory / "packages").iterdir()}:
            raise ValueError("unexpected package set")
    if archives.keys() != approved.keys():
        raise ValueError("missing rehearsed releases")
    return archives


def exercise(binary: Path, archives: dict[tuple[str, str], bytes]) -> None:
    """Use only in-memory bytes from inspect_pilot, never an untrusted live path."""
    binary = binary.resolve(strict=True)
    for (addon, version), blob in sorted(archives.items()):
        with tempfile.TemporaryDirectory() as tmp:
            profile = Path(tmp)
            env = {**os.environ, **isolated_paths(profile)}
            path = profile / pub.filename(addon, version)
            path.write_bytes(blob)

            def run(*args):
                out = subprocess.run([binary, "ext", *args, "--json"], env=env, cwd=profile,
                                     stdout=subprocess.PIPE, timeout=45, text=True)
                if out.returncode:
                    raise ValueError(f"{path.name} failed {args[0]}: {out.stdout}")
                return json.loads(out.stdout)

            check = run("check", path, "--hub")
            if (check["ext_id"], check["version"]) != (addon, version):
                raise ValueError("launcher read a different manifest")
            result = run("test", path)
            if result["id"] != addon or not result["ok"] or not result["results"]:
                raise ValueError(f"failed offline checks for {path.name}")
            print(f"{addon} {version}  {sha256(blob).hexdigest()}  {', '.join(result['results'])}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--bin", type=Path, help="also exercise reviewed fixtures with Irori")
    args = parser.parse_args()
    archives = inspect_pilot(args.folder, int(time.time()))
    print(f"Verified {len(pilot.CHAPTERS)} signed snapshots and {len(archives)} unique reviewed ZIPs.")
    if args.bin:
        exercise(args.bin, archives)


if __name__ == "__main__":
    main()
