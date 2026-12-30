#!/usr/bin/env python3
"""Atomically update or verify all versioned release metadata files in Irori.

Keeps five required release files synchronized on a single X.Y.Z version:
- Cargo.toml ([workspace.package].version)
- Cargo.lock (local workspace member entries without a `source` field)
- packaging/linux/app.irori.Irori.metainfo.xml (<release version="..." date="..."> with <description>)
- packaging/cachyos/PKGBUILD (pkgver=X.Y.Z, pkgrel=1)
- packaging/nobara-fedora/irori.spec (Version, Release, and English-locale %changelog entry)

Uses only the Python standard library so it works offline locally and in CI preflight.
"""

from __future__ import annotations

import argparse
from datetime import date, datetime, timezone
from pathlib import Path
import re
import sys
import tomllib
import xml.etree.ElementTree as ET
from xml.sax.saxutils import escape as xml_escape

ROOT = Path(__file__).resolve().parent.parent
SEMVER_RE = re.compile(r"^\d+\.\d+\.\d+$")
ISO_DATE_RE = re.compile(r"^\d{4}-\d{2}-\d{2}$")

# Hardcoded C/English weekday and month names so RPM %changelog entries remain
# valid regardless of host LANG/LC_TIME (e.g. pt_BR.UTF-8).
EN_WEEKDAYS = ("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")
EN_MONTHS = (
    "Jan", "Feb", "Mar", "Apr", "May", "Jun",
    "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
)


def normalize_version(raw: str) -> str:
    """Strip an optional leading `v` and validate strict X.Y.Z semver."""
    version = raw.strip().removeprefix("v")
    if not SEMVER_RE.fullmatch(version):
        raise ValueError(f"version {raw!r} must match X.Y.Z (for example 1.7.2)")
    return version


def format_rpm_changelog_date(iso_date: str) -> str:
    """Format `YYYY-MM-DD` as an English RPM `%changelog` date (e.g. `Wed Dec 30 2026`)."""
    if not ISO_DATE_RE.fullmatch(iso_date):
        raise ValueError(f"date {iso_date!r} must match YYYY-MM-DD")
    parsed = date.fromisoformat(iso_date)
    weekday = EN_WEEKDAYS[parsed.weekday()]
    month = EN_MONTHS[parsed.month - 1]
    return f"{weekday} {month} {parsed.day:02d} {parsed.year}"


def workspace_member_names(root: Path) -> set[str]:
    """Return Cargo package names of active workspace crates inheriting workspace.version."""
    cargo_toml = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    excluded = {
        Path(entry).as_posix().rstrip("/")
        for entry in cargo_toml.get("workspace", {}).get("exclude", [])
    }
    names: set[str] = set()
    for manifest in sorted((root / "crates").glob("*/Cargo.toml")):
        rel_dir = manifest.parent.relative_to(root).as_posix()
        if rel_dir in excluded:
            continue
        data = tomllib.loads(manifest.read_text(encoding="utf-8"))
        pkg = data.get("package", {})
        name = pkg.get("name")
        version_field = pkg.get("version")
        if isinstance(name, str) and isinstance(version_field, dict) and version_field.get("workspace") is True:
            names.add(name)
    return names


def check_release_files(root: Path, expected_version: str) -> list[str]:
    """Return a list of version/metadata mismatches across all five release files."""
    errors: list[str] = []

    cargo_toml_path = root / "Cargo.toml"
    cargo_data = tomllib.loads(cargo_toml_path.read_text(encoding="utf-8"))
    ws_version = cargo_data.get("workspace", {}).get("package", {}).get("version")
    if ws_version != expected_version:
        errors.append(
            f"Cargo.toml [workspace.package].version is {ws_version!r}, expected {expected_version!r}"
        )

    members = workspace_member_names(root)
    cargo_lock_path = root / "Cargo.lock"
    lock_data = tomllib.loads(cargo_lock_path.read_text(encoding="utf-8"))
    seen_members: set[str] = set()
    for pkg in lock_data.get("package", []):
        if pkg.get("source") is not None:
            continue
        name = str(pkg.get("name", ""))
        if name in members:
            seen_members.add(name)
            pkg_ver = str(pkg.get("version", ""))
            if pkg_ver != expected_version:
                errors.append(
                    f"Cargo.lock workspace package {name!r} has version {pkg_ver!r}, expected {expected_version!r}"
                )
    if members and not seen_members:
        errors.append("Cargo.lock contains no matching local workspace packages")

    metainfo_path = root / "packaging/linux/app.irori.Irori.metainfo.xml"
    metainfo = ET.parse(metainfo_path).getroot()
    matching_releases = [
        el for el in metainfo.findall("./releases/release") if el.get("version") == expected_version
    ]
    if not matching_releases:
        errors.append(
            f"packaging/linux/app.irori.Irori.metainfo.xml is missing <release version=\"{expected_version}\">"
        )
    else:
        rel_el = matching_releases[0]
        rel_date = (rel_el.get("date") or "").strip()
        if not ISO_DATE_RE.fullmatch(rel_date):
            errors.append(
                f"metainfo.xml <release version=\"{expected_version}\"> has invalid date {rel_date!r}"
            )
        paragraphs = [
            "".join(p.itertext()).strip()
            for p in rel_el.findall("./description/p")
        ]
        if not any(paragraphs):
            errors.append(
                f"metainfo.xml <release version=\"{expected_version}\"> is missing a non-empty <description><p>...</p></description>"
            )

    pkgbuild_path = root / "packaging/cachyos/PKGBUILD"
    pkgbuild = pkgbuild_path.read_text(encoding="utf-8")
    if f"pkgver={expected_version}\n" not in pkgbuild:
        errors.append(f"packaging/cachyos/PKGBUILD is missing pkgver={expected_version}")

    spec_path = root / "packaging/nobara-fedora/irori.spec"
    spec = spec_path.read_text(encoding="utf-8")
    if not re.search(rf"(?m)^Version:\s+{re.escape(expected_version)}$", spec):
        errors.append(f"packaging/nobara-fedora/irori.spec is missing Version: {expected_version}")
    changelog_match = re.search(r"(?m)^%changelog\s*\n(\* [^\n]+)", spec)
    if not changelog_match or not changelog_match.group(1).endswith(f" - {expected_version}-1"):
        errors.append(
            f"packaging/nobara-fedora/irori.spec %changelog top entry does not end with '- {expected_version}-1'"
        )

    return errors


def _update_cargo_toml(path: Path, version: str) -> None:
    text = path.read_text(encoding="utf-8")
    pattern = re.compile(
        r'(\[workspace\.package\]\n(?:[^\[]*?\n)?)version\s*=\s*"[^"]+"',
        re.MULTILINE,
    )
    updated, count = pattern.subn(rf'\1version = "{version}"', text, count=1)
    if count != 1:
        raise RuntimeError("Could not locate [workspace.package] version in Cargo.toml")
    path.write_text(updated, encoding="utf-8")


def _update_cargo_lock(path: Path, version: str, members: set[str]) -> None:
    text = path.read_text(encoding="utf-8")
    blocks = re.split(r"(?=\[\[package\]\]\n)", text)
    out: list[str] = []
    for block in blocks:
        if not block.startswith("[[package]]\n"):
            out.append(block)
            continue
        name_match = re.search(r'(?m)^name = "([^"]+)"$', block)
        has_source = re.search(r'(?m)^source = ', block) is not None
        if name_match and not has_source and name_match.group(1) in members:
            block = re.sub(
                r'(?m)^version = "[^"]+"$',
                f'version = "{version}"',
                block,
                count=1,
            )
        out.append(block)
    updated = "".join(out)
    # Verify syntactic validity before writing.
    tomllib.loads(updated)
    path.write_text(updated, encoding="utf-8")


def _update_metainfo(
    path: Path,
    version: str,
    iso_date: str,
    *,
    explicit_date: bool,
    summary: str | None,
    notes: list[str],
) -> None:
    text = path.read_text(encoding="utf-8")
    existing_re = re.compile(
        rf'(<release\s+version="{re.escape(version)}"\s+date=")([^"]+)(")'
    )
    if existing_re.search(text):
        if explicit_date:
            text = existing_re.sub(rf"\g<1>{iso_date}\g<3>", text, count=1)
            path.write_text(text, encoding="utf-8")
        return

    clean_summary = (summary or "").strip()
    if not clean_summary:
        raise ValueError(
            f"metainfo.xml has no <release version=\"{version}\"> yet; pass --summary \"...\" "
            "so Flathub AppStream validation receives a non-empty <description>."
        )
    desc_lines = [
        f'    <release version="{version}" date="{iso_date}">',
        "      <description>",
        f"        <p>{xml_escape(clean_summary)}</p>",
    ]
    clean_notes = [n.strip() for n in notes if n.strip()]
    if clean_notes:
        desc_lines.append("        <ul>")
        for item in clean_notes:
            desc_lines.append(f"          <li>{xml_escape(item)}</li>")
        desc_lines.append("        </ul>")
    desc_lines.extend([
        "      </description>",
        "    </release>",
    ])
    snippet = "\n".join(desc_lines) + "\n"
    marker = "  <releases>\n"
    if marker not in text:
        raise RuntimeError("Could not locate <releases> section in metainfo.xml")
    updated = text.replace(marker, marker + snippet, 1)
    ET.fromstring(updated)
    path.write_text(updated, encoding="utf-8")


def _update_pkgbuild(path: Path, version: str) -> None:
    text = path.read_text(encoding="utf-8")
    updated, count = re.subn(r"(?m)^pkgver=[^\n]+$", f"pkgver={version}", text, count=1)
    if count != 1:
        raise RuntimeError("Could not locate pkgver= in packaging/cachyos/PKGBUILD")
    updated = re.sub(r"(?m)^pkgrel=[^\n]+$", "pkgrel=1", updated, count=1)
    path.write_text(updated, encoding="utf-8")


def _update_rpm_spec(path: Path, version: str, iso_date: str, summary: str | None) -> None:
    text = path.read_text(encoding="utf-8")
    updated, count = re.subn(
        r"(?m)^(Version:\s+)[^\n]+$",
        rf"\g<1>{version}",
        text,
        count=1,
    )
    if count != 1:
        raise RuntimeError("Could not locate Version: in packaging/nobara-fedora/irori.spec")
    updated = re.sub(
        r"(?m)^(Release:\s+)[^\n]+$",
        r"\g<1>1%{?dist}",
        updated,
        count=1,
    )
    top_entry = re.search(r"(?m)^%changelog\s*\n(\* [^\n]+)", updated)
    if not (top_entry and top_entry.group(1).endswith(f" - {version}-1")):
        rpm_date = format_rpm_changelog_date(iso_date)
        clean_summary = (summary or f"Update Irori to {version}").strip()
        entry = (
            f"* {rpm_date} Irori developers <https://github.com/irori-app/irori> - {version}-1\n"
            f"- Release {version}: {clean_summary}\n\n"
        )
        marker = "%changelog\n"
        if marker not in updated:
            raise RuntimeError("Could not locate %changelog in packaging/nobara-fedora/irori.spec")
        updated = updated.replace(marker, marker + entry, 1)
    path.write_text(updated, encoding="utf-8")


def prepare_release(
    root: Path,
    version: str,
    iso_date: str,
    *,
    explicit_date: bool = False,
    summary: str | None = None,
    notes: list[str] | None = None,
) -> None:
    """Update all five release files atomically and verify parity."""
    members = workspace_member_names(root)
    _update_cargo_toml(root / "Cargo.toml", version)
    _update_cargo_lock(root / "Cargo.lock", version, members)
    _update_metainfo(
        root / "packaging/linux/app.irori.Irori.metainfo.xml",
        version,
        iso_date,
        explicit_date=explicit_date,
        summary=summary,
        notes=list(notes or ()),
    )
    _update_pkgbuild(root / "packaging/cachyos/PKGBUILD", version)
    _update_rpm_spec(root / "packaging/nobara-fedora/irori.spec", version, iso_date, summary)

    errors = check_release_files(root, version)
    if errors:
        raise RuntimeError("Post-update verification failed:\n" + "\n".join(errors))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Update or verify Irori release version across Cargo, metainfo, PKGBUILD, and RPM spec."
    )
    parser.add_argument("version", help="Target release version (X.Y.Z or vX.Y.Z)")
    parser.add_argument(
        "--date",
        default=None,
        help="Release date in YYYY-MM-DD format (default: today UTC)",
    )
    parser.add_argument(
        "--summary",
        default=None,
        help="One-sentence release summary for metainfo.xml <description><p> and RPM %%changelog",
    )
    parser.add_argument(
        "--note",
        action="append",
        default=[],
        help="Optional bullet item for metainfo.xml <description><ul> (repeatable)",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Verify all five release files match `version` without modifying files",
    )
    parser.add_argument(
        "--root",
        type=Path,
        default=ROOT,
        help="Repository root directory (default: repo root)",
    )
    args = parser.parse_args(argv)

    try:
        version = normalize_version(args.version)
        iso_date = args.date or datetime.now(timezone.utc).strftime("%Y-%m-%d")
        if not ISO_DATE_RE.fullmatch(iso_date):
            raise ValueError(f"date {iso_date!r} must match YYYY-MM-DD")
        root = args.root.resolve()
        if args.check:
            errors = check_release_files(root, version)
            if errors:
                for err in errors:
                    print(f"::error::{err}", file=sys.stderr)
                return 1
            print(f"Release metadata check OK: version={version}")
            return 0

        prepare_release(
            root,
            version,
            iso_date,
            explicit_date=args.date is not None,
            summary=args.summary,
            notes=args.note,
        )
        print(f"Updated and verified release metadata for version {version} ({iso_date})")
        return 0
    except (ValueError, RuntimeError, OSError, ET.ParseError) as exc:
        print(f"::error::{exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
