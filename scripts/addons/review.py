#!/usr/bin/env python3
"""Inspect a Studio review packet and return a local, unsigned review decision.

No extraction, JavaScript execution, signing, upload, or account is involved.
A decision is feedback to the creator. It never authorizes installation.
"""

from __future__ import annotations

import argparse
from hashlib import sha256
import io
import json
import os
from pathlib import Path
import stat
import subprocess
import tempfile
import unicodedata
import zipfile

if __package__:
    from . import publisher as pub
else:
    import publisher as pub

from extension_profiles import isolated_paths

PACKAGE = "package.irori-ext.zip"
MIB = 1024 * 1024
PACKET_LIMITS = {"review.json": 64 * 1024, "preview.png": 4 * MIB, PACKAGE: 4 * MIB + 128 * 1024}
STUDIO = {**pub.FILES, "irori.d.ts": MIB, "extension-v1.schema.json": MIB}


def read_entries(data: bytes, limits: dict[str, int]) -> dict[str, bytes]:
    result = {}
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        if len(archive.infolist()) > len(limits):
            raise ValueError("unexpected files")
        for member in archive.infolist():
            name = member.filename
            mode = stat.S_IFMT(member.external_attr >> 16)
            if (member.orig_filename != name or name not in limits or name in result
                    or member.file_size > limits[name] or mode not in (0, stat.S_IFREG)
                    or member.flag_bits & 1
                    or member.compress_type not in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED)):
                raise ValueError("unexpected or oversized file")
            with archive.open(member) as stream:
                result[name] = stream.read(limits[name] + 1)
            if len(result[name]) != member.file_size:
                raise ValueError("incomplete file")
    return result


def identity(name: str) -> str:
    normalized = unicodedata.normalize("NFKC", name).strip().casefold()
    if not normalized.isprintable():
        raise ValueError("invisible characters or reserved identity")
    return normalized


def read_packet(packet: Path) -> bytes:
    if packet.is_symlink() or not packet.is_file():
        raise ValueError("select a regular review packet")
    with packet.open("rb") as src:
        raw = src.read(9 * MIB + 1)
    if len(raw) > 9 * MIB:
        raise ValueError("select a review packet under 9 MiB")
    return raw


def inspect_packet(raw: bytes) -> tuple[dict, bytes, dict]:
    outer = read_entries(raw, PACKET_LIMITS)
    if outer.keys() != PACKET_LIMITS.keys():
        raise ValueError("expected a Studio extension release packet")
    review = json.loads(outer["review.json"], object_pairs_hook=pub.unique_keys)
    package = outer[PACKAGE]
    files = read_entries(package, STUDIO)
    meta = pub.manifest(files)
    if (review["schema"] != 1 or review["action"] != "release" or review["kind"] != "extension"
            or review["package"] != PACKAGE or review["files"] != sorted(files)
            or review["size_bytes"] != len(package)
            or review["sha256"] != sha256(package).hexdigest()
            or review["preview_sha256"] != sha256(outer["preview.png"]).hexdigest()
            or not outer["preview.png"].startswith(b"\x89PNG\r\n\x1a\n")
            or any(pub.compact(review[k]) != pub.compact(meta[k])
                   for k in ("name", "id", "version", "permissions"))
            or meta["id"].startswith("irori.") or identity(review["author"]) == "irori"
            or not review["author"].strip()):
        raise ValueError("mismatched review, preview, package, or reserved identity")
    for key in ("license", "compatibility", "changes", "permission_purpose"):
        if not review["details"][key].strip():
            raise ValueError(f"missing {key}")
    if (meta.get("author", review["author"]) != review["author"]
            or meta.get("license", review["details"]["license"]) != review["details"]["license"]):
        raise ValueError("manifest credits differ from review")
    return review, package, files


def confirm_source(files: dict[str, bytes], source: Path) -> None:
    if source.is_symlink() or {p.name for p in source.iterdir()} != files.keys():
        raise ValueError("supply the exact reviewed Studio source folder")
    for name, content in files.items():
        file = source / name
        if (file.is_symlink() or not file.is_file() or file.stat().st_size != len(content)
                or file.read_bytes() != content):
            raise ValueError("reviewed source differs from submitted archive")


def check(binary: Path, package: bytes) -> None:
    with tempfile.TemporaryDirectory() as work:
        directory = Path(work)
        path = directory / PACKAGE
        path.write_bytes(package)
        subprocess.run([binary.resolve(strict=True), "ext", "check", path, "--hub"],
                       cwd=directory, env={**os.environ, **isolated_paths(directory)},
                       check=True, timeout=30, stdout=subprocess.PIPE)


def review_packet(args: argparse.Namespace) -> dict:
    raw = read_packet(args.packet)
    review, package, files = inspect_packet(raw)
    digest = sha256(raw).hexdigest()
    if not args.decision:
        return {"packet_sha256": digest, "review": review}
    if (args.confirm != digest or not args.output or not args.reviewer or not args.reason
            or not args.reviewer.strip() or not args.reason.strip() or len(args.reason) > 512
            or identity(args.reviewer) == identity(review["author"])):
        raise ValueError("confirm the reviewed packet, independent reviewer, reason and new output")
    if args.decision == "approved":
        if not args.source or not args.bin:
            raise ValueError("approval requires --source and --bin")
        confirm_source(files, args.source)
        check(args.bin, package)
    receipt = dict(schema=1, id=review["id"], version=review["version"], owner=review["author"],
                   sha256=review["sha256"], packet_sha256=digest, reviewer=args.reviewer.strip(),
                   decision=args.decision, reason=args.reason.strip())
    with args.output.open("x", encoding="utf-8") as stream:
        stream.write(pub.compact(receipt) + "\n")
    return receipt


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("packet", type=Path)
    parser.add_argument("--decision", choices=("approved", "changes-requested"))
    parser.add_argument("--confirm", help="SHA-256 of the entire packet displayed on inspection")
    parser.add_argument("--reviewer")
    parser.add_argument("--reason")
    parser.add_argument("--source", type=Path)
    parser.add_argument("--bin", type=Path)
    parser.add_argument("--output", type=Path)
    try:
        print(json.dumps(review_packet(parser.parse_args()), indent=2, allow_nan=False))
    except (OSError, ValueError, TypeError, KeyError, AttributeError, RecursionError,
            subprocess.SubprocessError, zipfile.BadZipFile) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
