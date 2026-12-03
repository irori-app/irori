#!/usr/bin/env python3
"""Generate a deterministic CycloneDX 1.5 JSON SBOM from Cargo.lock.

Uses only the Python standard library (``tomllib`` + ``json``) so releases
never depend on third-party SBOM binaries or network access.

Usage:
    python3 .github/scripts/generate_sbom.py --lockfile Cargo.lock \
        --version 1.4.1 --output dist/Irori-1.4.1-sbom.cdx.json
"""

from __future__ import annotations

import argparse
from collections import defaultdict
import json
from pathlib import Path
import sys
import tomllib
from urllib.parse import quote


CRATES_IO_SOURCE = "registry+https://github.com/rust-lang/crates.io-index"


def make_purl(name: str, version: str, source: str | None) -> str:
    """Build a Package URL (purl) for a Cargo package entry."""
    base = f"pkg:cargo/{quote(name, safe='-_.')}@{quote(version, safe='-_.+')}"
    if not source or source == CRATES_IO_SOURCE:
        return base
    if source.startswith("git+"):
        vcs_url = source[4:]
        return f"{base}?vcs_url={quote(vcs_url, safe='')}"
    if source.startswith("registry+"):
        repo_url = source[len("registry+") :]
        return f"{base}?repository_url={quote(repo_url, safe='')}"
    return base


def make_bom_ref(name: str, version: str, source: str | None, duplicate_purls: set[str]) -> str:
    """Return a unique, deterministic bom-ref for a Cargo.lock package."""
    purl = make_purl(name, version, source)
    if purl not in duplicate_purls:
        return purl
    tag = source or "workspace"
    return f"{purl}#{quote(tag, safe='')}"


def parse_dep_spec(spec: str) -> tuple[str, str | None, str | None]:
    """Parse a Cargo.lock dependency string into (name, version, source)."""
    source: str | None = None
    body = spec.strip()
    if body.endswith(")") and " (" in body:
        body, raw_source = body.rsplit(" (", 1)
        source = raw_source[:-1]
    parts = body.split()
    if len(parts) == 1:
        return parts[0], None, source
    return parts[0], parts[1], source


def build_sbom(lock_data: dict, app_version: str, root_name: str = "irori") -> dict:
    """Build a deterministic CycloneDX 1.5 SBOM dictionary from parsed Cargo.lock."""
    raw_packages = lock_data.get("package", [])
    if not isinstance(raw_packages, list):
        raise ValueError("Cargo.lock does not contain a [[package]] array")

    # Sort deterministically so lockfile ordering never causes spurious diffs.
    packages = sorted(
        raw_packages,
        key=lambda p: (str(p.get("name", "")), str(p.get("version", "")), str(p.get("source", ""))),
    )

    purl_counts: dict[str, int] = defaultdict(int)
    for pkg in packages:
        purl = make_purl(str(pkg["name"]), str(pkg["version"]), pkg.get("source"))
        purl_counts[purl] += 1
    duplicate_purls = {p for p, count in purl_counts.items() if count > 1}

    by_name: dict[str, list[tuple[str, str | None, str]]] = defaultdict(list)
    pkg_refs: list[tuple[dict, str, str]] = []
    root_ref: str | None = None

    for pkg in packages:
        name = str(pkg["name"])
        version = str(pkg["version"])
        source = pkg.get("source")
        purl = make_purl(name, version, source)
        ref = make_bom_ref(name, version, source, duplicate_purls)
        pkg_refs.append((pkg, purl, ref))
        by_name[name].append((version, source, ref))
        if name == root_name and source is None:
            root_ref = ref

    if root_ref is None:
        root_ref = make_purl(root_name, app_version, None)

    components: list[dict] = []
    dependencies: list[dict] = []

    for pkg, purl, ref in pkg_refs:
        name = str(pkg["name"])
        version = str(pkg["version"])
        source = pkg.get("source")
        checksum = pkg.get("checksum")

        if ref != root_ref:
            comp: dict = {
                "type": "library",
                "bom-ref": ref,
                "name": name,
                "version": version,
                "purl": purl,
                "scope": "required",
            }
            if isinstance(checksum, str) and checksum:
                comp["hashes"] = [{"alg": "SHA-256", "content": checksum}]
            if isinstance(source, str) and source:
                comp["properties"] = [{"name": "cargo:source", "value": source}]
            components.append(comp)

        dep_refs: set[str] = set()
        for dep_spec in pkg.get("dependencies", []):
            dep_name, dep_ver, dep_src = parse_dep_spec(str(dep_spec))
            candidates = by_name.get(dep_name, [])
            matched: str | None = None
            for cand_ver, cand_src, cand_ref in candidates:
                if dep_ver is not None and cand_ver != dep_ver:
                    continue
                if dep_src is not None and cand_src != dep_src:
                    continue
                matched = cand_ref
                break
            if matched is None and candidates:
                matched = candidates[0][2]
            if matched is not None:
                dep_refs.add(matched)

        dependencies.append({"ref": ref, "dependsOn": sorted(dep_refs)})

    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "component": {
                "type": "application",
                "bom-ref": root_ref,
                "name": root_name,
                "version": app_version,
                "purl": make_purl(root_name, app_version, None),
            }
        },
        "components": components,
        "dependencies": dependencies,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Generate a CycloneDX 1.5 SBOM from Cargo.lock")
    parser.add_argument("--lockfile", type=Path, default=Path("Cargo.lock"))
    parser.add_argument("--version", required=True, help="Release version of the root application")
    parser.add_argument("--root-name", default="irori", help="Root Cargo package name")
    parser.add_argument("--output", type=Path, required=True, help="Destination JSON path")
    args = parser.parse_args(argv)

    with args.lockfile.open("rb") as fh:
        lock_data = tomllib.load(fh)

    sbom = build_sbom(lock_data, app_version=args.version, root_name=args.root_name)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(sbom, indent=2) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
