#!/usr/bin/env python3
"""Build and independently audit the static, signed extension origin. No uploads."""
from __future__ import annotations

import argparse
from base64 import b64decode
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time
import zipfile

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat, load_pem_public_key

if __package__:
    from . import audit, pilot, publisher as pub, review
else:
    import audit
    import pilot
    import publisher as pub
    import review

ROOT_MAX = 256 * 1024
INDEX_MAX = 8 * 1024 * 1024


def bounded(path: Path, limit: int) -> bytes:
    if path.is_symlink() or not path.is_file() or not 0 < path.stat().st_size <= limit:
        raise ValueError(f"invalid release file {path.name}")
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    if len(data) > limit:
        raise ValueError("release file grew")
    return data


def parse(data: bytes | str) -> dict:
    return json.loads(data, object_pairs_hook=pub.unique_keys)


def require_tree(directory: Path, expected: set[str]) -> None:
    if directory.is_symlink() or not directory.is_dir() or {p.name for p in directory.iterdir()} != expected:
        raise ValueError(f"unexpected public contents in {directory}")


def root_check(envelope: dict, bootstrap: dict, now: int) -> None:
    """Use a separately provisioned bootstrap. Never learn trust from the site."""
    raw = envelope["payload"]
    if (set(bootstrap) != {"root_keys", "catalog_keys", "threshold", "issued_at", "expires_at", "version"}
            or pub.compact(parse(raw)) != pub.compact(bootstrap)
            or not bootstrap["issued_at"] <= now < bootstrap["expires_at"]
            or not 1 <= bootstrap["threshold"] <= len(bootstrap["root_keys"])
            or not bootstrap["catalog_keys"] or bootstrap["version"] < 1):
        raise ValueError("untrusted or expired bootstrap")
    keys = bootstrap["root_keys"] + bootstrap["catalog_keys"]
    if (len({k["key_id"] for k in keys}) != len(keys)
            or len({b64decode(k["public_key"], validate=True) for k in keys}) != len(keys)):
        raise ValueError("root and catalog roles need distinct keys")
    for key in keys:
        if (set(key) != {"key_id", "public_key", "valid_from", "valid_until"}
                or not key["key_id"] or key["key_id"].startswith("pilot-")
                or key["valid_from"] >= key["valid_until"]):
            raise ValueError("invalid public key or rehearsal key")
        Ed25519PublicKey.from_public_bytes(b64decode(key["public_key"], validate=True))
    signers = set()
    for sig in envelope["signatures"]:
        audit.verify(bootstrap["root_keys"], sig, b"irori-addons-v1:root\0", raw.encode(), now)
        signers.add(sig["key_id"])
    if len(signers) < bootstrap["threshold"]:
        raise ValueError("insufficient independent root signatures")


def verify_entry(folder: Path, entry: dict, bootstrap: dict, now: int) -> str:
    addon, version = entry["id"], entry["version"]
    if (not pub.IDENTIFIER.fullmatch(addon) or not pub.VERSION.fullmatch(version)
            or len(addon) > 96 or len(version) > 64 or entry["kind"] != "extension"
            or any(s.startswith("-") or s.endswith("-") for s in addon.split("."))):
        raise ValueError("invalid release identity")
    pub.check_source(entry["source"])
    name = pub.filename(addon, version)
    blob = bounded(folder / name, review.PACKET_LIMITS[review.PACKAGE])
    digest = sha256(blob)
    if (entry["download_url"] != pub.ORIGIN + name or entry["size_bytes"] != len(blob)
            or entry["sha256"] != digest.hexdigest()):
        raise ValueError("archive metadata mismatch")
    audit.verify(bootstrap["catalog_keys"],
                 dict(key_id=entry["package_key_id"], signature=entry["package_signature"]),
                 b"irori-addons-v1:package\0", digest.digest(), now)
    files = review.read_entries(blob, review.STUDIO)
    meta = pub.manifest(files)
    if any(pub.compact(entry[k]) != pub.compact(meta[k]) for k in ("id", "version", "name", "permissions")):
        raise ValueError("manifest differs from signed entry")
    if addon.startswith("irori."):
        if (entry["author"] != "Irori" or entry["source"]["repository"] != "irori-app/irori"
                or entry["source"]["path"] != "examples/extensions/official/" + addon[6:]
                or "variant" in entry["source"]):
            raise ValueError("unexpected official source or pilot release")
        pub.review_archive(blob, files, digest.hexdigest())
    else:
        proof = entry.get("review", {})
        if (review.identity(entry["author"]) in ("", "irori")
                or not proof.get("owner_key") or not all(re.fullmatch("[0-9a-f]{64}", proof.get(k, ""))
                                                          for k in ("packet_sha256", "endorsement_sha256"))):
            raise ValueError("missing community endorsement")
        owner_key = b64decode(proof["owner_key"], validate=True)
        Ed25519PublicKey.from_public_bytes(owner_key)
        if any(owner_key == b64decode(k["public_key"], validate=True)
               for k in bootstrap["root_keys"] + bootstrap["catalog_keys"]):
            raise ValueError("author cannot use a release key")
    return name


def entries(payload: dict):
    yield from payload["packs"]
    for row in payload.get("releases", []):
        yield row["entry"]


def verify_site(site: Path, bootstrap: dict, now: int) -> dict:
    """Audit every offered version, including those hidden by client projection."""
    require_tree(site, {"v1"})
    directory = site / "v1"
    require_tree(directory, {"packages", "catalog.json", "root.json"})
    folder = directory / "packages"
    if folder.is_symlink() or not folder.is_dir():
        raise ValueError("invalid packages directory")
    root_check(parse(bounded(directory / "root.json", ROOT_MAX)), bootstrap, now)
    signed = parse(bounded(directory / "catalog.json", INDEX_MAX))
    audit.verify(bootstrap["catalog_keys"], signed, b"irori-addons-v1:catalog\0",
                 signed["payload"].encode(), now)
    payload = parse(signed["payload"])
    if (type(payload["seq"]) is not int or not 1 <= payload["seq"] < 2**64
            or not bootstrap["issued_at"] <= payload["issued_at"] <= now
            or not now < payload["expires_at"] <= bootstrap["expires_at"]
            or payload["key_id"] != signed["key_id"]):
        raise ValueError("invalid sequence, key or validity window")
    if (len({p["id"] for p in payload["packs"]}) != len(payload["packs"])
            or any(p["details"]["compatibility"] != "*" for p in payload["packs"])):
        raise ValueError("invalid legacy offers")
    for row in payload.get("releases", []):
        if (row["api_version"] != 1 or row["platforms"] != pub.PLATFORMS
                or row["irori"] != row["entry"]["details"]["compatibility"]):
            raise ValueError("changed requirements")
    seen, owners, counts = set(), {}, {}
    for entry in entries(payload):
        name = verify_entry(folder, entry, bootstrap, now)
        addon = entry["id"]
        counts[addon] = counts.get(addon, 0) + 1
        owner = (entry["author"], entry.get("review", {}).get("owner_key"))
        if name in seen or counts[addon] > 128 or owners.setdefault(addon, owner) != owner:
            raise ValueError("duplicate release, too many releases or inconsistent owner")
        for rule in payload["revoked"]:
            if (rule["severity"] == "critical" and rule["id"] == addon and
                    (rule["versions"] == "*" or entry["version"] in rule["versions"])):
                raise ValueError("revoked offer")
        seen.add(name)
    require_tree(folder, seen)
    return payload


def init_root(root_key, catalog_public, now: int) -> tuple[dict, dict]:
    """Run on the root custodian's machine. Only public material leaves it."""
    if not isinstance(catalog_public, Ed25519PublicKey):
        raise ValueError("expected an Ed25519 catalog public key")
    catalog = dict(key_id="catalog-1", valid_from=now, valid_until=now + 730 * pub.DAY,
                   public_key=pub.encode(catalog_public.public_bytes(Encoding.Raw, PublicFormat.Raw)))
    root = pub.trusted("root-1", root_key, now)
    bootstrap = dict(version=1, issued_at=now, expires_at=root["valid_until"], threshold=1,
                     root_keys=[root], catalog_keys=[catalog])
    raw = pub.compact(bootstrap)
    signature = pub.sign(root_key, "root", raw.encode())
    envelope = dict(payload=raw, signatures=[dict(key_id="root-1", signature=signature)])
    root_check(envelope, bootstrap, now)
    return bootstrap, envelope


def summary(data: dict) -> dict:
    return dict(sequence=data["seq"], expires_at=data["expires_at"],
                offers=sum(1 for _ in entries(data)), revocations=len(data["revoked"]),
                head=sha256(pub.compact(data).encode()).hexdigest())


def official_sources(sources: Path, revision: str, reviewer: str):
    """Use only the actual checkout. Exclude the pilot variants and sample publisher."""
    decisions = pub.document(pilot.HERE / "reviews.json")
    indexed = pilot.source_index(sources)
    if indexed != pub.document(sources / "catalog.json"):
        raise ValueError("outdated source inventory")
    if not reviewer.strip() or review.identity(reviewer) in {"irori", review.identity(decisions["reviewer"])}:
        raise ValueError("an independent release reviewer is required")
    for addon, info in indexed.items():
        if not addon.startswith("irori."):
            continue
        record = decisions["projects"][addon]
        version = info["version"]
        pin = record["versions"][version]
        if record["path"] != info["source"]:
            raise ValueError("source path mismatch")
        source = dict(repository="irori-app/irori", revision=revision, path="examples/extensions/" + info["source"])
        pub.check_source(source)
        files = pub.read_source(sources / info["source"])
        for name, content in files.items():
            obj = revision + ":" + source["path"] + "/" + name
            committed = subprocess.check_output(["git", "show", "--end-of-options", obj], cwd=sources)
            if content != committed:
                raise ValueError("uncommitted extension or wrong source revision")
        yield files, dict(record, **pin, source=source, id=addon, version=version, reviewer=reviewer)


def release_plan(sources: Path, revision: str, reviewer: str, previous: dict | None, notices: list) -> dict:
    candidates = []
    for files, row in official_sources(sources, revision, reviewer):
        pub.review_archive(pub.archive(files), files, row["sha256"])
        candidates.append({k: v for k, v in row.items() if k not in ("versions", "path")})
    return dict(base=summary(previous)["head"] if previous else "initial",
                releases=candidates, notices=notices)


def stage(args, now: int) -> dict:
    """Create a new directory on the same filesystem. Leave the live tree untouched."""
    bootstrap = parse(bounded(args.bootstrap, ROOT_MAX))
    envelope = parse(bounded(args.root, ROOT_MAX))
    root_check(envelope, bootstrap, now)
    previous = verify_site(args.site, bootstrap, now) if args.site else None
    if (summary(previous)["head"] if previous else "initial") != args.head:
        raise ValueError("base catalog differs from protected release record")
    notices = parse(bounded(args.notices, INDEX_MAX)) if args.notices else []
    if not isinstance(notices, list):
        raise ValueError("expected a list of advisories or revocations")
    plan = release_plan(pilot.EXAMPLES, args.revision, args.reviewer, previous, notices)
    plan["bootstrap"] = bootstrap
    token = sha256(pub.compact(plan).encode()).hexdigest()
    if args.action == "plan":
        return dict(confirm=token, plan=plan)
    if token != args.confirm or args.output.exists() or args.output.is_symlink():
        raise ValueError("confirm the exact release plan and choose a fresh output")
    if args.site and args.output.resolve().is_relative_to(args.site.resolve()):
        raise ValueError("choose a destination outside the current site")
    signer = pub.Signer(args.key_id, pub.load_key(args.key), now, envelope)
    packs, releases, revoked = [], [], []
    highest, known = {}, {}
    if previous:
        packs = previous["packs"].copy()
        releases = previous.get("releases", []).copy()
        revoked = previous["revoked"].copy()
        for old in entries(previous):
            addon, version = old["id"], old["version"]
            path = args.site / "v1/packages" / pub.filename(addon, version)
            signer.retain(old, bounded(path, old["size_bytes"]))
            known[(addon, version)] = old["sha256"]
            highest[addon] = max(highest.get(addon, ()), tuple(map(int, version.split("."))))
    for notice in notices:
        versions = notice["versions"]
        if (set(notice) != {"id", "severity", "versions", "reason"}
                or not isinstance(versions, list) or not versions or notice in revoked
                or any((notice["id"], v) not in known for v in versions)
                or notice["severity"] not in ("critical", "advisory")
                or not 0 < len(notice["reason"].strip()) <= 512):
            raise ValueError("invalid or repeated notice for existing release")
        revoked.append(notice)

    def blocked(e):
        return any(r["severity"] == "critical" and r["id"] == e["id"]
                   and (r["versions"] == "*" or e["version"] in r["versions"]) for r in revoked)

    packs = [e for e in packs if not blocked(e)]
    releases = [r for r in releases if not blocked(r["entry"])]
    for row in plan["releases"]:
        addon, version = row["id"], row["version"]
        if blocked(row):
            continue
        if (addon, version) in known:
            if known[addon, version] != row["sha256"]:
                raise ValueError("same version, different archive")
            continue
        prior = [tuple(map(int, v.split("."))) for r in revoked if r["id"] == addon
                 and r["versions"] != "*" for v in r["versions"]]
        if tuple(map(int, version.split("."))) <= max([highest.get(addon, ()), *prior]):
            raise ValueError("official release must advance the version")
        files = pub.read_source(pilot.EXAMPLES / row["source"]["path"].removeprefix("examples/extensions/"))
        entry = signer.approve(files, row)
        review.check(args.bin, signer.approved[addon, version][0])
        if row["irori"] == "*" and addon not in highest:
            packs.append(entry)
        else:
            releases.append(dict(entry=entry, irori=row["irori"], api_version=1, platforms=pub.PLATFORMS))
    with tempfile.TemporaryDirectory(dir=args.output.parent) as tmp:
        staged = Path(tmp) / "site"
        signer.publish(staged / "v1", previous["seq"] + 1 if previous else 1, packs, releases, revoked)
        payload = verify_site(staged, bootstrap, now)
        staged.rename(args.output)
    return summary(payload)


def production_check(binary: Path, site: Path, bootstrap: dict, payload: dict) -> dict:
    """Require the packaged client's own root, parser and OS isolation probe."""
    binary = binary.resolve(strict=True)
    index = (site / "v1/catalog.json").resolve(strict=True)
    with tempfile.TemporaryDirectory() as home:
        env = {**os.environ, **review.isolated_paths(Path(home))}
        def run(*args):
            out = subprocess.run([binary, "ext", *args], env=env, cwd=home,
                                 timeout=45, stdout=subprocess.PIPE, check=True)
            return parse(out.stdout)
        data = run("catalog-check", "--index", index)
        if (data["rehearsal"] is not False or data["origin"] != "https://addons.irori.app"
                or data["seq"] != payload["seq"]
                or data["index_sha256"] != sha256(bounded(index, INDEX_MAX)).hexdigest()
                or data["bootstrap_sha256"] != sha256(pub.compact(bootstrap).encode()).hexdigest()):
            raise ValueError("release client, embedded bootstrap or signed index differs")
        health = run("doctor", "--probe", "--json")
        if (health["ok"] is not True or health["probe"] is not True
                or health["isolation"] != "os_wrapper"):
            raise ValueError("full extension OS sandbox is unavailable on this host")
        return dict(compatible=data["compatible"], platform=health["platform"], isolation=health["isolation"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    init = sub.add_parser("init-root")
    for flag in ["root-key", "catalog-public", "output"]:
        init.add_argument("--" + flag, type=Path, required=True)
    check = sub.add_parser("verify")
    check.add_argument("--site", type=Path, required=True)
    check.add_argument("--bootstrap", type=Path, required=True)
    check.add_argument("--bin", type=Path)
    check.add_argument("--head")
    check.add_argument("--production", action="store_true")
    for command in ("plan", "stage"):
        cmd = sub.add_parser(command)
        for flag in ("root", "bootstrap", "site", "notices"):
            cmd.add_argument("--" + flag, type=Path, required=flag in ("root", "bootstrap"))
        for flag in ("revision", "reviewer", "head"):
            cmd.add_argument("--" + flag, required=True)
        if command == "stage":
            for flag in ("key", "bin", "output"):
                cmd.add_argument("--" + flag, type=Path, required=True)
            cmd.add_argument("--key-id", default="catalog-1")
            cmd.add_argument("--confirm", required=True)
    args = parser.parse_args()
    now = int(time.time())
    try:
        if args.action == "init-root":
            bootstrap, envelope = init_root(pub.load_key(args.root_key),
                                            load_pem_public_key(bounded(args.catalog_public, 4096)), now)
            args.output.mkdir()
            pub.atomic_json(args.output / "bootstrap.json", bootstrap)
            pub.atomic_json(args.output / "root.json", envelope)
            result = {"bootstrap_sha256": sha256(pub.compact(bootstrap).encode()).hexdigest()}
        elif args.action == "verify":
            bootstrap = parse(bounded(args.bootstrap, ROOT_MAX))
            data = verify_site(args.site, bootstrap, now)
            result = summary(data)
            if args.head and result["head"] != args.head:
                raise ValueError("different release head")
            if args.production:
                if not args.bin or not args.head:
                    raise ValueError("release gate requires --bin and the protected --head")
                result["client"] = production_check(args.bin, args.site, bootstrap, data)
            if args.bin:
                for entry in entries(data):
                    path = args.site / "v1/packages" / pub.filename(entry["id"], entry["version"])
                    blob = bounded(path, entry["size_bytes"])
                    if sha256(blob).hexdigest() != entry["sha256"]:
                        raise ValueError("archive changed after verification")
                    review.check(args.bin, blob)
        else:
            result = stage(args, now)
        print(json.dumps(result, ensure_ascii=False, indent=2))
    except (ValueError, OSError, KeyError, TypeError, AttributeError, InvalidSignature,
            subprocess.SubprocessError, zipfile.BadZipFile) as error:
        parser.error(str(error) or "signature verification failed")


if __name__ == "__main__":
    main()
