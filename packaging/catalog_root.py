"""Pass reviewed public metadata to the offline Flatpak compiler."""

import argparse
import json
import os
from pathlib import Path

VARIABLE = "IRORI_ADDONS_ROOT_JSON"
MARKER = f"        {VARIABLE}: ''"
ROOT = {"version", "issued_at", "expires_at", "root_keys", "catalog_keys"}
KEY = {"key_id", "public_key", "valid_from", "valid_until"}


def unique_fields(items):
    result = dict(items)
    if len(result) != len(items):
        raise ValueError("duplicate field")
    return result


def check_shape(raw):
    # Reject wrappers and non-public fields before compiling any package.
    # Use the client itself for key decoding, thresholds and time checks.
    if len(raw.encode()) > 256 * 1024:
        raise ValueError("oversize payload")
    root = json.loads(raw, object_pairs_hook=unique_fields)
    if not isinstance(root, dict) or set(root) - {"threshold"} != ROOT:
        raise ValueError("expected the public RootPayload")
    seen = set()
    for role in ("root_keys", "catalog_keys"):
        keys = root[role]
        if not isinstance(keys, list) or not keys:
            raise ValueError("expected a nonempty list of public keys")
        for key in keys:
            if not isinstance(key, dict) or set(key) != KEY:
                raise ValueError("expected public key metadata")
            if not all(isinstance(key[field], str) for field in ("key_id", "public_key")):
                raise ValueError("expected public key strings")
            if key["key_id"].startswith("pilot-") or key["public_key"] in seen:
                raise ValueError("use independent release keys")
            seen.add(key["public_key"])
            if not all(type(key[field]) is int for field in ("valid_from", "valid_until")):
                raise ValueError("expected integer key timestamps")
    for field in ("version", "issued_at", "expires_at", "threshold"):
        if type(root.get(field, 1)) is not int:
            raise ValueError("expected integer root metadata")


def flatpak_manifest(template, raw):
    if template.splitlines().count(MARKER) != 1:
        raise ValueError("expected one Flatpak build variable")
    if not raw:
        return template
    check_shape(raw)
    # A JSON string is a quoted YAML scalar, including any escaped newlines.
    # Do not inject unquoted text into a build command or the runtime sandbox.
    return template.replace(MARKER, f"        {VARIABLE}: {json.dumps(raw)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--flatpak", action="store_true", help="prepare the disposable release checkout")
    args = parser.parse_args()
    if os.environ.get("IRORI_ADDONS_REHEARSAL"):
        raise SystemExit("Rehearsal builds cannot be packaged as releases")
    raw = os.environ.get(VARIABLE, "")
    if not raw:
        print("::warning::No public catalog root. Fresh profiles can install local add-ons only.")
        return
    path = Path(__file__).resolve().parent / "flatpak/app.irori.Irori.yml"
    try:
        prepared = flatpak_manifest(path.read_text(encoding="utf-8"), raw)
    except (ValueError, RecursionError):
        raise SystemExit(f"Invalid public {VARIABLE} or Flatpak template. Check docs/RELEASING.md.") from None
    if args.flatpak:
        path.write_text(prepared, encoding="utf-8")


if __name__ == "__main__":
    main()
