#!/usr/bin/env python3
"""Verify review metadata for vendored crates and ``deny.toml`` advisory ignores.

Every vendored crate listed under ``[workspace].exclude`` in ``Cargo.toml``
(under ``crates/``) must document ``reviewed: YYYY-MM-DD`` in its
``PATCHES.md`` or ``README.md``, and every ``[advisories].ignore`` entry in
``deny.toml`` must include ``reviewed: YYYY-MM-DD`` in its ``reason``.

Missing or invalid dates fail the check (exit 1). Entries older than
``--max-age-days`` (default 90) emit warnings so maintainers periodically
re-evaluate forks and security exceptions.
"""

from __future__ import annotations

import argparse
import datetime
import os
from pathlib import Path
import re
import sys
import tomllib

DEFAULT_MAX_AGE_DAYS = 90
REVIEWED_RE = re.compile(r"\breviewed:\s*(\d{4}-\d{2}-\d{2})\b")


def _parse_review_date(
    raw_date: str,
    location: str,
    today: datetime.date,
    max_age_days: int,
    errors: list[str],
    warnings: list[str],
) -> None:
    try:
        reviewed = datetime.date.fromisoformat(raw_date)
    except ValueError:
        errors.append(f"{location}: invalid reviewed date `{raw_date}` (expected YYYY-MM-DD)")
        return

    if reviewed > today + datetime.timedelta(days=1):
        errors.append(
            f"{location}: reviewed date `{raw_date}` is in the future (today is {today.isoformat()})"
        )
        return

    age_days = (today - reviewed).days
    if age_days > max_age_days:
        warnings.append(
            f"{location}: reviewed date {raw_date} is {age_days} days old (threshold {max_age_days} days); re-evaluate and refresh metadata"
        )


def check_vendored_crates(
    root: Path,
    *,
    today: datetime.date,
    max_age_days: int,
    errors: list[str],
    warnings: list[str],
) -> None:
    cargo_path = root / "Cargo.toml"
    if not cargo_path.is_file():
        return
    try:
        cargo_data = tomllib.loads(cargo_path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as exc:
        errors.append(f"Cargo.toml: failed to parse TOML ({exc})")
        return

    excluded = cargo_data.get("workspace", {}).get("exclude", [])
    if not isinstance(excluded, list):
        return

    vendored = sorted(
        Path(str(entry)).as_posix().rstrip("/")
        for entry in excluded
        if Path(str(entry)).as_posix().rstrip("/").startswith("crates/")
    )
    for rel_crate in vendored:
        crate_dir = root / rel_crate
        if not crate_dir.is_dir():
            errors.append(f"{rel_crate}: vendored crate in [workspace].exclude does not exist")
            continue
        doc_candidates = [crate_dir / "PATCHES.md", crate_dir / "README.md"]
        existing_docs = [p for p in doc_candidates if p.is_file()]
        if not existing_docs:
            errors.append(
                f"{rel_crate}: vendored crate is missing PATCHES.md or README.md with `reviewed: YYYY-MM-DD` metadata"
            )
            continue

        matched_doc: Path | None = None
        matched_date: str | None = None
        for doc_path in existing_docs:
            try:
                text = doc_path.read_text(encoding="utf-8", errors="replace")
            except OSError as exc:
                errors.append(f"{doc_path.relative_to(root).as_posix()}: failed to read ({exc})")
                continue
            match = REVIEWED_RE.search(text)
            if match:
                matched_doc = doc_path
                matched_date = match.group(1)
                break

        if matched_doc is None or matched_date is None:
            primary = existing_docs[0].relative_to(root).as_posix()
            errors.append(
                f"{primary}: missing `reviewed: YYYY-MM-DD` metadata for vendored crate `{rel_crate}`"
            )
            continue

        _parse_review_date(
            matched_date,
            matched_doc.relative_to(root).as_posix(),
            today,
            max_age_days,
            errors,
            warnings,
        )


def check_advisory_ignores(
    root: Path,
    *,
    today: datetime.date,
    max_age_days: int,
    errors: list[str],
    warnings: list[str],
) -> None:
    deny_path = root / "deny.toml"
    if not deny_path.is_file():
        return
    try:
        deny_data = tomllib.loads(deny_path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as exc:
        errors.append(f"deny.toml: failed to parse TOML ({exc})")
        return

    ignores = deny_data.get("advisories", {}).get("ignore", [])
    if not isinstance(ignores, list):
        return

    for idx, entry in enumerate(ignores):
        if isinstance(entry, str):
            errors.append(
                f"deny.toml: [advisories].ignore entry `{entry}` must be a table with a `reason` containing `reviewed: YYYY-MM-DD`"
            )
            continue
        if not isinstance(entry, dict):
            errors.append(f"deny.toml: [advisories].ignore[{idx}] has unsupported type")
            continue
        advisory_id = str(entry.get("id", f"index-{idx}"))
        reason = entry.get("reason")
        if not isinstance(reason, str) or not reason.strip():
            errors.append(
                f"deny.toml: advisory ignore `{advisory_id}` is missing a `reason` with `reviewed: YYYY-MM-DD`"
            )
            continue
        match = REVIEWED_RE.search(reason)
        if not match:
            errors.append(
                f"deny.toml: advisory ignore `{advisory_id}` reason is missing `reviewed: YYYY-MM-DD` metadata"
            )
            continue
        _parse_review_date(
            match.group(1),
            f"deny.toml ({advisory_id})",
            today,
            max_age_days,
            errors,
            warnings,
        )


def check_repo(
    root: Path,
    *,
    today: datetime.date | None = None,
    max_age_days: int = DEFAULT_MAX_AGE_DAYS,
) -> tuple[list[str], list[str]]:
    """Return ``(errors, warnings)`` for vendored crates and ``deny.toml`` ignores."""
    effective_today = today or datetime.date.today()
    errors: list[str] = []
    warnings: list[str] = []
    check_vendored_crates(
        root,
        today=effective_today,
        max_age_days=max_age_days,
        errors=errors,
        warnings=warnings,
    )
    check_advisory_ignores(
        root,
        today=effective_today,
        max_age_days=max_age_days,
        errors=errors,
        warnings=warnings,
    )
    return errors, warnings


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parents[2],
        help="Repository root directory.",
    )
    parser.add_argument(
        "--max-age-days",
        type=int,
        default=DEFAULT_MAX_AGE_DAYS,
        help="Warn when a reviewed date is older than this many days (default: 90).",
    )
    parser.add_argument(
        "--today",
        default=None,
        help="Override current date (YYYY-MM-DD) for deterministic checks.",
    )
    parser.add_argument(
        "--strict-stale",
        action="store_true",
        help="Exit non-zero when stale review warnings are present.",
    )
    args = parser.parse_args(argv)

    today: datetime.date | None = None
    if args.today:
        try:
            today = datetime.date.fromisoformat(args.today)
        except ValueError:
            print(f"error: invalid --today date `{args.today}` (expected YYYY-MM-DD)", file=sys.stderr)
            return 1

    root = args.root.resolve()
    errors, warnings = check_repo(root, today=today, max_age_days=args.max_age_days)

    in_gha = bool(os.environ.get("GITHUB_ACTIONS"))
    warn_prefix = "::warning::" if in_gha else "warning: "
    err_prefix = "::error::" if in_gha else "error: "

    for warning in warnings:
        print(f"{warn_prefix}{warning}")
    for error in errors:
        print(f"{err_prefix}{error}")

    if errors or (args.strict_stale and warnings):
        return 1

    print(
        f"OK: vendored crates and deny.toml advisory review metadata verified in {root} ({len(warnings)} warning(s))"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
