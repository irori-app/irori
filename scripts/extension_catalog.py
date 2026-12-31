#!/usr/bin/env python3
"""Build the example source index without loading third-party JavaScript."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1] / "examples/extensions"
INDEX = "catalog.json"


def unique_keys(items):
    data = dict(items)
    if len(data) != len(items):
        raise ValueError("repeated manifest field")
    return data


def source_index(root):
    projects = {}
    for group in ("official", "community"):
        folder = root / group
        if folder.is_symlink():
            raise ValueError("linked source group")
        for path in sorted(folder.iterdir()):
            if path.name == "README.md" and not path.is_symlink():
                continue
            if path.is_symlink() or not path.is_dir() or not re.fullmatch("[a-z][a-z0-9.-]{0,79}", path.name):
                raise ValueError(f"unexpected project {path}")
            files = {}
            for file in sorted(path.iterdir()):
                if file.is_symlink() or not file.is_file() or file.stat().st_size > 1024 * 1024:
                    raise ValueError(f"unsupported file {file}")
                files[file.name] = hashlib.sha256(file.read_bytes()).hexdigest()
            if set(files) != {"extension.json", "index.js"}:
                raise ValueError(f"expected extension.json and index.js in {path}")
            manifest = json.loads((path / "extension.json").read_text("utf-8"), object_pairs_hook=unique_keys)
            key = manifest["id"]
            expected = "irori." + path.name if group == "official" else path.name
            if key in projects or key != expected or (group == "community" and (key.startswith("irori.") or "." not in key)):
                raise ValueError(f"duplicate, mismatched or reserved id in {path}")
            if manifest["entry"] != "index.js" or manifest["manifest_version"] != 1:
                raise ValueError(f"unsupported manifest in {path}")
            if not re.fullmatch(r"(0|[1-9][0-9]*)[.](0|[1-9][0-9]*)[.](0|[1-9][0-9]*)", manifest["version"]):
                raise ValueError(f"use a release version in {path}")
            projects[key] = {field: manifest[field] for field in
                             ("version", "name", "api_version", "events", "permissions")}
            projects[key].update(source=f"{group}/{path.name}", sha256=files)
    return projects


def check_updates(previous, current):
    for key, item in current.items():
        old = previous.get(key)
        if old and old != item:
            if tuple(map(int, old["version"].split("."))) >= tuple(map(int, item["version"].split("."))):
                raise ValueError(f"{key} changed without a version increase")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true")
    parser.add_argument("--base", help="also compare versions with this git ref")
    args = parser.parse_args()
    current = source_index(ROOT)
    if args.base:
        previous = subprocess.check_output(
            ["git", "show", "--end-of-options", args.base + ":examples/extensions/catalog.json"], cwd=ROOT)
        check_updates(json.loads(previous), current)
    output = json.dumps(current, sort_keys=True, indent=2, ensure_ascii=False) + "\n"
    path = ROOT / INDEX
    if path.is_symlink():
        raise ValueError("linked catalog")
    if args.write:
        path.write_bytes(output.encode())
    elif path.read_text("utf-8") != output:
        raise SystemExit("Run python3 scripts/extension_catalog.py --write and review the changes.")


if __name__ == "__main__":
    main()
