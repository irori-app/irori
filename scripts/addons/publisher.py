"""Offline catalog signing, shared by maintainers and disposable rehearsals."""

from __future__ import annotations

import base64
import hashlib
import io
import json
import os
from pathlib import Path
import re
import stat
import sys
import tempfile
import zipfile

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat, load_pem_private_key

# Support direct invocation of pilot.py from any working directory.
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from extension_catalog import unique_keys

ORIGIN = "https://addons.irori.app/v1/packages/"
DAY = 24 * 60 * 60
PLATFORMS = ["linux", "macos", "windows"]
FILES = {"extension.json": 256 * 1024, "index.js": 1024 * 1024}
VERSION = re.compile(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)")
IDENTIFIER = re.compile(r"[a-z][a-z0-9-]*(?:\.[a-z0-9-]+)+")


def compact(value: object) -> str:
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False)


def document(path: Path) -> dict:
    return json.loads(path.read_text("utf-8"), object_pairs_hook=unique_keys)


def read_source(folder: Path) -> dict[str, bytes]:
    if folder.is_symlink() or {f.name for f in folder.iterdir()} != FILES.keys():
        raise ValueError(f"only extension.json and index.js allowed in {folder}")
    files = {}
    for name, limit in FILES.items():
        file = folder / name
        if file.is_symlink() or not file.is_file() or file.stat().st_size > limit:
            raise ValueError(f"invalid input file {file}")
        files[name] = file.read_bytes()
        files[name].decode("utf-8")
    return files


def manifest(files: dict[str, bytes]) -> dict:
    meta = json.loads(files["extension.json"], object_pairs_hook=unique_keys)
    if (not IDENTIFIER.fullmatch(meta["id"]) or meta["id"].startswith("local.")
            or len(meta["id"]) > 96 or not VERSION.fullmatch(meta["version"])
            or not meta["name"].strip() or meta["entry"] != "index.js"
            or meta["manifest_version"] != 1 or meta["api_version"] != "1"
            or not isinstance(meta["permissions"], dict) or not files["index.js"].strip()):
        raise ValueError("unsupported manifest, ID, release version or script")
    return meta


def archive(files: dict[str, bytes]) -> bytes:
    """Reproducible across hosts. Two tiny files, no zlib version dependency."""
    manifest(files)
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as target:
        for name, limit in FILES.items():
            if len(files[name]) > limit or files.keys() != FILES.keys():
                raise ValueError("unexpected source files or size")
            item = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
            item.create_system = 3
            item.external_attr = 0o100644 << 16
            target.writestr(item, files[name])
    return data.getvalue()


def review_archive(blob: bytes, files: dict[str, bytes], approved: str) -> None:
    if hashlib.sha256(blob).hexdigest() != approved or blob != archive(files):
        raise ValueError("archive differs from the approved ZIP or reviewed source")
    with zipfile.ZipFile(io.BytesIO(blob)) as package:
        if package.namelist() != list(FILES) or package.testzip() is not None:
            raise ValueError("invalid archive layout")
        for name in FILES:
            if package.read(name) != files[name]:
                raise ValueError("archive failed source comparison")


def encode(raw: bytes) -> str:
    return base64.b64encode(raw).decode("ascii")


def sign(key: Ed25519PrivateKey, domain: str, data: bytes) -> str:
    # Exactly crates/packs/src/crypto.rs. Sign bytes, not the hex digest.
    message = b"irori-addons-v1:" + domain.encode("ascii") + b"\0" + data
    return encode(key.sign(message))


def trusted(key_id: str, key: Ed25519PrivateKey, issued: int) -> dict:
    public = key.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
    return dict(key_id=key_id, public_key=encode(public), valid_from=issued,
                valid_until=issued + 730 * DAY)


def load_key(path: Path) -> Ed25519PrivateKey:
    """Read a private, operator-managed POSIX file. Never write a key to disk."""
    if not hasattr(os, "O_NOFOLLOW"):
        raise OSError("use a POSIX signing host with O_NOFOLLOW")
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as src:
        info = os.fstat(src.fileno())
        if (not stat.S_ISREG(info.st_mode) or info.st_uid != os.geteuid()
                or info.st_mode & 0o077 or info.st_nlink != 1 or info.st_size > 4096):
            raise ValueError("use a private Ed25519 PEM owned by the operator (mode 0600)")
        key = load_pem_private_key(src.read(4097), password=None)
    if not isinstance(key, Ed25519PrivateKey):
        raise ValueError("expected an Ed25519 key")
    return key


def check_source(source: dict) -> None:
    if (not re.fullmatch(r"[a-zA-Z0-9_-]+/[a-zA-Z0-9_.-]+", source["repository"])
            or source["repository"].split("/")[-1] in {".", ".."}
            or not re.fullmatch(r"[0-9a-f]{40}", source["revision"])
            or not re.fullmatch(r"[a-zA-Z0-9_.-]+(?:/[a-zA-Z0-9_.-]+)*", source["path"])
            or set(source["path"].split("/")) & {".", ".."}):
        raise ValueError("source must be pinned to a repository path and revision")


class Signer:
    """A catalog-only signer. Callers must first authenticate the public root."""

    def __init__(self, key_id: str, key: Ed25519PrivateKey, issued: int, root_envelope: dict):
        root = json.loads(root_envelope["payload"], object_pairs_hook=unique_keys)
        current = [k for k in root["catalog_keys"] if k["key_id"] == key_id]
        public = trusted(key_id, key, issued)["public_key"]
        if (len(current) != 1 or current[0]["public_key"] != public
                or not root["issued_at"] <= issued < root["expires_at"]
                or not current[0]["valid_from"] <= issued < current[0]["valid_until"]
                or any(k["public_key"] == public for k in root["root_keys"])):
            raise ValueError("expected an active, independent catalog signing key")
        self.issued = issued
        self.expiry = min(current[0]["valid_until"], root["expires_at"], issued + 90 * DAY)
        self.root_envelope = root_envelope
        self.key_id = key_id
        self.keys = {key_id: key}
        self.approved = {}
        self.owners = {}

    def rotation(self, rotated: bool) -> dict:
        if rotated:
            raise ValueError("root rotation requires separate authorization")
        return self.root_envelope

    def retain(self, entry: dict, blob: bytes) -> None:
        """Carry a previously verified release forward from an authenticated site."""
        if (hashlib.sha256(blob).hexdigest() != entry["sha256"]
                or len(blob) != entry["size_bytes"]):
            raise ValueError("reviewed archive changed")
        addon, version = entry["id"], entry["version"]
        if (not IDENTIFIER.fullmatch(addon) or not VERSION.fullmatch(version)
                or self.owners.get(addon, entry["author"]) != entry["author"]):
            raise ValueError("invalid release identity or multiple owners for one ID")
        identity = (addon, version)
        frozen = (blob, compact(entry))
        if identity in self.approved and self.approved[identity] != frozen:
            raise ValueError("cannot replace an existing version")
        self.owners[addon] = entry["author"]
        self.approved[identity] = frozen

    def package(self, entry: dict, blob: bytes) -> dict:
        """Seal immutable approved entry metadata and its exact archive."""
        digest = hashlib.sha256(blob).digest()
        entry = dict(entry, download_url=ORIGIN + filename(entry["id"], entry["version"]),
                     size_bytes=len(blob), package_key_id=self.key_id, sha256=digest.hex(),
                     package_signature=sign(self.keys[self.key_id], "package", digest))
        self.retain(entry, blob)
        return entry

    def approve(self, files: dict[str, bytes], review: dict) -> dict:
        """Independent pins apply to the official tree only."""
        if not review["id"].startswith("irori."):
            raise ValueError("community releases need authenticated review")
        return self._source_release(files, review)

    def _source_release(self, files: dict[str, bytes], review: dict) -> dict:
        """Check the independent curator's pin before signing any package."""
        meta = manifest(files)
        addon, version = meta["id"], meta["version"]
        if review["id"] != addon or review["version"] != version:
            raise ValueError("review does not match manifest")
        owner = review["owner"].strip()
        reviewer = review["reviewer"].strip()
        if (not owner or not reviewer or owner.casefold() == reviewer.casefold()
                or review["decision"] != "approved" or not review["license"].strip()
                or not review["changes"].strip() or not review["purpose"].strip()):
            raise ValueError("incomplete or unapproved review")
        if addon.startswith("irori.") != (owner == "Irori"):
            raise ValueError("reserved publisher or namespace")
        source = review["source"]
        check_source(source)
        blob = archive(files)
        review_archive(blob, files, review["sha256"])
        if review["irori"] != "*" and not (
                review["irori"].startswith(">=") and VERSION.fullmatch(review["irori"][2:])):
            raise ValueError("expected an explicit minimum version or unconstrained release")
        entry = dict(id=addon, name=meta["name"], author=owner, version=version, kind="extension",
                    source=source, permissions=meta["permissions"],
                    description=review["description"], tags=review["tags"],
                    l10n={"pt_BR": {"description": review["pt_BR"]}},
                    details=dict(license=review["license"], compatibility=review["irori"],
                                 changes=review["changes"], permission_purpose=review["purpose"]))
        return self.package(entry, blob)

    def publish(self, directory: Path, sequence: int, packs: list[dict],
                releases: list[dict], revoked: list[dict], *, rotate: bool = False) -> None:
        """Check immutable package readback first, then atomically switch the index."""
        if directory.is_symlink():
            raise ValueError("linked destination")
        directory.mkdir(parents=True, exist_ok=True)
        index = directory / "catalog.json"
        if index.is_symlink() or sequence < 1:
            raise ValueError("invalid catalog destination or sequence")
        if index.exists() and json.loads(document(index)["payload"])["seq"] >= sequence:
            raise ValueError("catalog sequence must increase")
        packages = directory / "packages"
        if packages.is_symlink():
            raise ValueError("linked packages directory")
        packages.mkdir(exist_ok=True)
        if len({p["id"] for p in packs}) != len(packs):
            raise ValueError("only one fallback per ID")
        if any(p["details"]["compatibility"] != "*" for p in packs):
            raise ValueError("restricted versions cannot be served to legacy readers")
        for release in releases:
            if (release["irori"] != release["entry"]["details"]["compatibility"]
                    or release["api_version"] != 1 or release["platforms"] != PLATFORMS):
                raise ValueError("release requirements changed after review")
        seen = set()
        for entry in [*packs, *(r["entry"] for r in releases)]:
            identity = (entry["id"], entry["version"])
            if identity in seen or identity not in self.approved:
                raise ValueError("duplicate or unreviewed release")
            seen.add(identity)
            name = filename(*identity)
            blob, frozen = self.approved[identity]
            if compact(entry) != frozen:
                raise ValueError("candidate changed after review")
            if any(r["severity"] == "critical" and r["id"] == identity[0]
                   and (r["versions"] == "*" or identity[1] in r["versions"]) for r in revoked):
                raise ValueError("a revoked version cannot be offered")
            install_once(packages / name, blob)
        root = self.rotation(rotate)
        key_id = "pilot-2" if rotate else self.key_id
        payload = dict(seq=sequence, issued_at=self.issued, expires_at=self.expiry,
                       key_id=key_id, packs=packs, revoked=revoked)
        if releases:
            payload["releases"] = releases
        raw = compact(payload)
        envelope = dict(key_id=key_id, payload=raw,
                        signature=sign(self.keys[key_id], "catalog", raw.encode()))
        atomic_json(directory / "root.json", root)
        atomic_json(index, envelope)


class Rehearsal(Signer):
    """One local test run. Only the public bootstrap leaves this process."""

    def __init__(self, issued: int):
        self.issued = issued
        self.expiry = issued + 90 * DAY
        self.root = Ed25519PrivateKey.generate()
        self.keys = {name: Ed25519PrivateKey.generate() for name in ("pilot-1", "pilot-2")}
        self.key_id = "pilot-1"
        self.approved = {}
        self.owners = {}

    def bootstrap(self, rotated: bool = False) -> dict:
        # Keep the old catalog key for > 540 days and verify old ZIP signatures.
        ids = ("pilot-1", "pilot-2") if rotated else ("pilot-1",)
        return dict(version=2 if rotated else 1, issued_at=self.issued,
                    expires_at=self.issued + 730 * DAY, threshold=1,
                    root_keys=[trusted("pilot-root", self.root, self.issued)],
                    catalog_keys=[trusted(k, self.keys[k], self.issued) for k in ids])

    def rotation(self, rotated: bool) -> dict:
        payload = compact(self.bootstrap(rotated))
        signature = sign(self.root, "root", payload.encode())
        return dict(payload=payload, signatures=[dict(key_id="pilot-root", signature=signature)])

    def approve(self, files: dict[str, bytes], review: dict) -> dict:
        return self._source_release(files, review)


def filename(addon: str, version: str) -> str:
    return f"{addon}-{version}.irori-ext.zip"


def install_once(path: Path, blob: bytes) -> None:
    """Never replace bytes for a version. Verify the final object before indexing."""
    if path.is_symlink():
        raise ValueError("linked package")
    if not path.exists():
        with tempfile.TemporaryDirectory(dir=path.parent) as temporary:
            staged = Path(temporary) / "package"
            staged.write_bytes(blob)
            os.link(staged, path)
    if not path.is_file() or path.stat().st_size != len(blob) or path.read_bytes() != blob:
        raise ValueError(f"immutable package collision or partial write: {path.name}")


def atomic_json(path: Path, data: dict) -> None:
    with tempfile.TemporaryDirectory(dir=path.parent) as temporary:
        staged = Path(temporary) / "snapshot"
        staged.write_text(compact(data) + "\n", encoding="utf-8", newline="\n")
        staged.replace(path)
