#!/usr/bin/env python3
"""Build nine isolated, signed catalog snapshots without publishing anything."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import tempfile
import time

if __package__:
    from . import publisher as pub
else:
    import publisher as pub

from extension_catalog import source_index

HERE = Path(__file__).resolve().parent
EXAMPLES = HERE.parents[1] / "examples/extensions"
BACKLOG = "irori.backlog"
CHAPTERS = ("01-initial", "02-update", "03-reordered", "04-permission", "05-advisory",
            "06-revoked", "07-recovery", "08-full", "09-rotation")


def backlog_variant(files: dict[str, bytes], version: str) -> dict[str, bytes]:
    """Tiny, auditable changes to the R48 source, specific to this rehearsal."""
    title = {
        "1.0.1": "Ready for your first session",
        "1.0.2": "Ready for your first session",
        "1.0.3": "Choose your next game",
        "2.0.0": "Your next game",
    }[version]
    meta = pub.manifest(files)
    meta["version"] = version
    if version == "1.0.2":
        # Consent test only. The script never calls the store.
        meta["permissions"]["kv"] = True
    return {
        "extension.json": (json.dumps(meta, ensure_ascii=False, indent=2) + "\n").encode(),
        "index.js": files["index.js"].replace(b"What to play next", title.encode()),
    }


def candidates(sources: Path, decisions: dict):
    """Load approved sources only. Never execute candidate JavaScript here."""
    if sources.is_symlink() or source_index(sources) != pub.document(sources / "catalog.json"):
        raise ValueError("source index does not match the reviewed tree")
    for addon, record in decisions["projects"].items():
        relative = record["path"]
        official = addon.startswith("irori.")
        expected = "official/" + addon.removeprefix("irori.") if official else "desktop/first-session"
        if relative != expected or (sources / relative).parent.is_symlink():
            raise ValueError("unreviewed source path")
        original = pub.read_source(sources / relative)
        for version, release in record["versions"].items():
            files = original
            source = dict(repository=decisions["repository"], revision=decisions["revision"],
                          path="examples/extensions/" + relative)
            if addon == BACKLOG and version != "1.0.0":
                files = backlog_variant(original, version)
                source["variant"] = f"backlog-{version}"
            review = dict(id=addon, version=version, owner=record["owner"], source=source,
                          reviewer=decisions["reviewer"], decision=release["decision"],
                          license=record["license"], purpose=release.get("purpose", record["purpose"]),
                          description=record["description"], pt_BR=record["pt_BR"], tags=record["tags"],
                          sha256=release["sha256"], irori=release["irori"], changes=release["changes"])
            yield files, review


def populate(output: Path, sources: Path, issued: int) -> None:
    signer = pub.Rehearsal(issued)
    decisions = pub.document(HERE / "reviews.json")
    fallback = []
    versions = {}
    for files, review in candidates(sources, decisions):
        entry = signer.approve(files, review)
        if entry["id"] == BACKLOG:
            versions[entry["version"]] = entry
        else:
            fallback.append(entry)

    def release(version: str) -> dict:
        entry = versions[version]
        return dict(entry=entry, irori=entry["details"]["compatibility"],
                    api_version=1, platforms=pub.PLATFORMS)

    pub.atomic_json(output / "bootstrap.json", signer.bootstrap())
    for seq, chapter in enumerate(CHAPTERS, 1):
        # Older clients never see a constrained release or a critical version.
        packs = [versions["1.0.0"]] if seq <= 5 else []
        if seq >= 8:
            packs.extend(e for e in fallback if e['details']['compatibility'] == '*')
        additional = []
        if 2 <= seq <= 5:
            additional = [release("2.0.0"), release("1.0.1")]
            if seq >= 3:
                additional.reverse()
            if seq == 4:
                additional.append(release("1.0.2"))
        elif seq >= 7:
            additional = [release("1.0.3")]
        if seq >= 8:
            additional.extend(dict(entry=e, irori=e["details"]["compatibility"],
                                   api_version=1, platforms=pub.PLATFORMS)
                              for e in fallback if e["details"]["compatibility"] != "*")
        revocations = []
        if seq >= 5:
            revocations = [dict(id=BACKLOG, versions=["1.0.1"],
                                severity="advisory" if seq == 5 else "critical",
                                reason="Ensaio local de retirada do Backlog 1.0.1.")]
        signer.publish(output / chapter / "v1", seq, packs, additional,
                       revocations, rotate=seq == 9)


def build(output: Path, sources: Path = EXAMPLES, issued: int | None = None) -> None:
    if output.exists() or output.is_symlink():
        raise ValueError("choose a new rehearsal directory, never overwrite an existing trust root")
    output.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as work:
        staged = Path(work) / "pilot"
        staged.mkdir()
        populate(staged, sources, int(time.time()) if issued is None else issued)
        staged.rename(output)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True, help="new directory for public material")
    parser.add_argument("--sources", type=Path, default=EXAMPLES, help="reviewed example tree")
    args = parser.parse_args()
    try:
        build(args.output, args.sources)
    except (OSError, ValueError, KeyError) as error:
        parser.error(str(error))
    print(f"Created {len(CHAPTERS)} snapshots. Public bootstrap: {args.output / 'bootstrap.json'}")


if __name__ == "__main__":
    main()
