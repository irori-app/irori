#!/usr/bin/env python3
"""Helper CLI for applying Discord-reviewed community translations to Irori.

Keeps all locale catalog editing, placeholder validation, catalog bundling,
PR metadata generation, and HMAC-signed Worker callbacks in stdlib Python so
``.github/workflows/discord-i18n.yml`` stays thin and fully unit-tested.
"""

from __future__ import annotations

import argparse
import base64
from collections import Counter
from collections.abc import Iterable, Mapping
from datetime import datetime, timezone
import hashlib
import hmac
import json
import os
from pathlib import Path
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

import pr_rules

KNOWN_KEY_PREFIXES: frozenset[str] = frozenset(
    {
        "addons",
        "bigpicture",
        "game",
        "library",
        "manage",
        "settings",
        "shell",
        "ui",
    }
)


def discover_locale_crates(repo_root: Path) -> tuple[str, ...]:
    """Auto-discover active crate directory names under ``crates/`` that ship ``locales/en.json``."""
    root = repo_root.resolve()
    excluded = pr_rules.load_excluded_crates(root)
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return ()
    found: list[str] = []
    for child in sorted(crates_dir.iterdir()):
        if not child.is_dir():
            continue
        crate_prefix = f"crates/{child.name}/"
        if any(crate_prefix.startswith(pref) for pref in excluded):
            continue
        if (child / "locales" / "en.json").is_file():
            found.append(child.name)
    return tuple(found)


TRANSLATABLE_LOCALES: tuple[str, ...] = tuple(
    code for code in pr_rules.LOCALE_CODES if code != "en"
)

LOCALE_NATIVE_NAMES: dict[str, str] = {
    "cs": "Čeština",
    "de": "Deutsch",
    "es": "Español",
    "fr": "Français",
    "it": "Italiano",
    "nl": "Nederlands",
    "pl": "Polski",
    "pt": "Português",
    "pt_BR": "Português (Brasil)",
    "ro": "Română",
    "sv": "Svenska",
    "tr": "Türkçe",
    "ru": "Русский",
    "uk": "Українська",
    "ja": "日本語",
    "ko": "한국어",
    "zh_Hans": "简体中文",
    "zh_Hant": "繁體中文",
}

CRATE_KEY_PREFIXES: dict[str, str] = {
    "feature-bigpicture": "bigpicture",
    "feature-extensions": "addons",
    "feature-game": "game",
    "feature-library": "library",
    "feature-manage": "manage",
    "feature-settings": "settings",
    "irori": "shell",
    "ui": "ui",
}

DATA_MARKER_RE = re.compile(r"<!--\s*discord-i18n-data:([A-Za-z0-9+/=]+)\s*-->")
CONTROL_CHAR_RE = re.compile(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]")
HTTP_TIMEOUT_SECS = 30
MAX_VALUE_FLOOR = 4000
MAX_VALUE_RATIO = 6


def locale_to_slug(locale: str) -> str:
    """Convert a locale code such as ``pt_BR`` into a branch/scope kebab slug."""
    if locale not in TRANSLATABLE_LOCALES:
        raise ValueError(
            f"Unsupported locale '{locale}'. Expected one of: {', '.join(TRANSLATABLE_LOCALES)}"
        )
    return locale.lower().replace("_", "-")


def slug_to_locale(slug: str) -> str | None:
    """Resolve a kebab-case branch slug (e.g. ``pt-br``) back to its locale code."""
    normalized = slug.strip().lower()
    for code in TRANSLATABLE_LOCALES:
        if code.lower().replace("_", "-") == normalized:
            return code
    return None


def community_branch(locale: str) -> str:
    return f"i18n/community-{locale_to_slug(locale)}"


def community_pr_title(locale: str) -> str:
    return f"i18n({locale_to_slug(locale)}): apply community translations from Discord"


def make_entry_id(crate: str, key: str) -> str:
    """Deterministic 12-hex ID for Discord autocomplete values and custom IDs."""
    return hashlib.sha256(f"{crate}:{key}".encode("utf-8")).hexdigest()[:12]


def derive_context(crate: str, key: str) -> str:
    """Build a short human-readable breadcrumb from intermediate key segments."""
    parts = [segment for segment in key.split(".") if segment]
    prefix = CRATE_KEY_PREFIXES.get(crate, "")
    if parts and (parts[0] == prefix or parts[0] in KNOWN_KEY_PREFIXES):
        parts = parts[1:]
    if len(parts) <= 1:
        return ""
    middle = parts[:-1][:3]
    formatted: list[str] = []
    for seg in middle:
        words = [w for w in seg.replace("-", "_").split("_") if w]
        if words:
            formatted.append(" ".join(w.capitalize() if w.islower() else w for w in words))
    return " › ".join(formatted)


def normalize_translation_value(raw: str, en_value: str) -> str:
    """Normalize line endings and validate placeholder/content invariants."""
    if not isinstance(raw, str):
        raise ValueError("Translation value must be a string.")
    normalized = raw.replace("\r\n", "\n").replace("\r", "\n")
    if en_value == en_value.strip():
        normalized = normalized.strip()
    if not normalized.strip():
        raise ValueError("Translation value must not be empty.")
    if CONTROL_CHAR_RE.search(normalized):
        raise ValueError("Translation value contains unsupported control characters.")
    max_len = max(MAX_VALUE_FLOOR, len(en_value) * MAX_VALUE_RATIO)
    if len(normalized) > max_len:
        raise ValueError(
            f"Translation value is too long ({len(normalized)} chars; limit is {max_len})."
        )
    expected_ph = pr_rules._placeholders(en_value)
    actual_ph = pr_rules._placeholders(normalized)
    if actual_ph != expected_ph:
        missing = sorted(expected_ph - actual_ph)
        extra = sorted(actual_ph - expected_ph)
        parts: list[str] = []
        if missing:
            parts.append("missing " + ", ".join(f"{{{p}}}" for p in missing))
        if extra:
            parts.append("unexpected " + ", ".join(f"{{{p}}}" for p in extra))
        raise ValueError(f"Placeholder mismatch against en.json ({'; '.join(parts)}).")
    return normalized


def _load_locale_file(path: Path) -> dict[str, str]:
    if not path.is_file():
        raise ValueError(f"Locale catalog does not exist: {path.as_posix()}")
    raw = path.read_bytes()
    parsed, err = pr_rules._parse_locale_json(raw)
    if err or parsed is None:
        raise ValueError(f"Invalid locale catalog {path.as_posix()}: {err}")
    out: dict[str, str] = {}
    for k, v in parsed.items():
        if not isinstance(v, str):
            raise ValueError(f"Non-string value for key '{k}' in {path.as_posix()}")
        out[k] = v
    return out


def _write_locale_file(path: Path, catalog: Mapping[str, str]) -> None:
    serialized = json.dumps(catalog, indent=2, ensure_ascii=False) + "\n"
    with path.open("w", encoding="utf-8", newline="\n") as handle:
        handle.write(serialized)


def _insert_preserving_order(
    target_catalog: Mapping[str, str],
    en_catalog: Mapping[str, str],
    key: str,
    value: str,
) -> dict[str, str]:
    """Insert ``key`` into ``target_catalog`` near its ``en.json`` neighbors without reordering untouched keys."""
    en_keys = list(en_catalog.keys())
    try:
        en_idx = en_keys.index(key)
    except ValueError:
        en_idx = -1

    insert_after: str | None = None
    if en_idx > 0:
        for prev_key in reversed(en_keys[:en_idx]):
            if prev_key in target_catalog:
                insert_after = prev_key
                break

    out: dict[str, str] = {}
    if insert_after is None:
        out[key] = value
        for k, v in target_catalog.items():
            out[k] = v
        return out

    for k, v in target_catalog.items():
        out[k] = v
        if k == insert_after:
            out[key] = value
    return out


def apply_translation(
    *,
    repo_root: Path,
    locale: str,
    crate: str,
    key: str,
    value: str,
) -> dict[str, object]:
    """Validate and apply (or insert) a single translation edit while preserving key order and LF."""
    if locale not in TRANSLATABLE_LOCALES:
        raise ValueError(f"Locale '{locale}' cannot be edited through the Discord bot.")
    available_crates = discover_locale_crates(repo_root)
    if crate not in available_crates:
        raise ValueError(
            f"Unknown crate '{crate}'. Expected one of: {', '.join(available_crates)}"
        )

    locales_dir = repo_root / "crates" / crate / "locales"
    en_catalog = _load_locale_file(locales_dir / "en.json")
    if key not in en_catalog:
        raise ValueError(f"Key '{key}' does not exist in crates/{crate}/locales/en.json.")

    target_path = locales_dir / f"{locale}.json"
    target_catalog = _load_locale_file(target_path)

    en_value = en_catalog[key]
    normalized = normalize_translation_value(value, en_value)

    if key in target_catalog:
        previous = target_catalog[key]
        changed = previous != normalized
        if changed:
            target_catalog[key] = normalized
            _write_locale_file(target_path, target_catalog)
    else:
        previous = en_value
        changed = True
        updated_catalog = _insert_preserving_order(target_catalog, en_catalog, key, normalized)
        _write_locale_file(target_path, updated_catalog)

    return {
        "locale": locale,
        "slug": locale_to_slug(locale),
        "crate": crate,
        "key": key,
        "en": en_value,
        "previous": previous,
        "updated": normalized,
        "changed": changed,
        "file": f"crates/{crate}/locales/{locale}.json",
    }


def _escape_md_cell(text: str, max_len: int = 120) -> str:
    collapsed = " ".join(text.replace("\r\n", "\n").replace("\r", "\n").split())
    if len(collapsed) > max_len:
        collapsed = collapsed[: max_len - 1].rstrip() + "…"
    return collapsed.replace("\\", "\\\\").replace("|", "\\|").replace("`", "'")


def _safe_handle(name: str) -> str:
    cleaned = " ".join(name.strip().lstrip("@").split())
    cleaned = cleaned.replace("`", "").replace("|", "").replace("\n", "")
    return cleaned[:64] or "discord-user"


def parse_pr_entries(body: str | None) -> list[dict[str, str]]:
    """Extract structured community translation entries embedded in a managed PR body."""
    if not body:
        return []
    match = DATA_MARKER_RE.search(body)
    if not match:
        return []
    try:
        decoded = base64.b64decode(match.group(1).encode("ascii")).decode("utf-8")
        payload = json.loads(decoded)
    except (ValueError, UnicodeDecodeError, json.JSONDecodeError):
        return []
    raw_entries = payload.get("entries") if isinstance(payload, dict) else None
    if not isinstance(raw_entries, list):
        return []
    entries: list[dict[str, str]] = []
    for item in raw_entries:
        if not isinstance(item, dict):
            continue
        crate = str(item.get("crate", "")).strip()
        key = str(item.get("key", "")).strip()
        if not crate or not key:
            continue
        entries.append(
            {
                "crate": crate,
                "key": key,
                "previous": str(item.get("previous", "")),
                "updated": str(item.get("updated", "")),
                "author": _safe_handle(str(item.get("author", ""))),
                "author_id": str(item.get("author_id", "")).strip(),
                "reviewer": _safe_handle(str(item.get("reviewer", ""))),
                "suggestion_id": str(item.get("suggestion_id", "")).strip(),
            }
        )
    return entries


def merge_pr_entry(
    existing_entries: Iterable[Mapping[str, str]],
    new_entry: Mapping[str, str],
) -> list[dict[str, str]]:
    """Insert or update an entry for ``(crate, key)`` while keeping the original base value."""
    merged: list[dict[str, str]] = []
    replaced = False
    target_crate = str(new_entry["crate"])
    target_key = str(new_entry["key"])

    for item in existing_entries:
        if item.get("crate") == target_crate and item.get("key") == target_key:
            merged.append(
                {
                    "crate": target_crate,
                    "key": target_key,
                    "previous": str(item.get("previous", new_entry.get("previous", ""))),
                    "updated": str(new_entry["updated"]),
                    "author": _safe_handle(str(new_entry.get("author", ""))),
                    "author_id": str(new_entry.get("author_id", "")).strip(),
                    "reviewer": _safe_handle(str(new_entry.get("reviewer", ""))),
                    "suggestion_id": str(new_entry.get("suggestion_id", "")).strip(),
                }
            )
            replaced = True
        else:
            merged.append(dict(item))

    if not replaced:
        merged.append(
            {
                "crate": target_crate,
                "key": target_key,
                "previous": str(new_entry.get("previous", "")),
                "updated": str(new_entry["updated"]),
                "author": _safe_handle(str(new_entry.get("author", ""))),
                "author_id": str(new_entry.get("author_id", "")).strip(),
                "reviewer": _safe_handle(str(new_entry.get("reviewer", ""))),
                "suggestion_id": str(new_entry.get("suggestion_id", "")).strip(),
            }
        )
    return merged


def render_pr_body(locale: str, entries: list[dict[str, str]]) -> str:
    """Render a PR body that satisfies every rule in ``pr_rules.py``."""
    native = LOCALE_NATIVE_NAMES.get(locale, locale)
    count = len(entries)
    noun = "translation" if count == 1 else "translations"

    seen_authors: list[str] = []
    for entry in entries:
        author = _safe_handle(entry.get("author", ""))
        if author not in seen_authors:
            seen_authors.append(author)
    contributors_text = (
        ", ".join(f"`@{a}`" for a in seen_authors) if seen_authors else "Discord community members"
    )

    lines: list[str] = [
        "> Automated community translation batch managed by the Irori Discord bot. Review the diff and squash-merge when ready.",
        "",
        "## Plain-language summary",
        "",
        (
            f"Updates {count} community-reviewed {native} ({locale}) {noun} submitted through "
            f"the Irori Discord server by {contributors_text}."
        ),
        "",
        "## Technical details",
        "",
        (
            f"Applied via `.github/workflows/discord-i18n.yml` and verified with "
            f"`python3 .github/scripts/pr_rules.py --check-i18n` for locale `{locale}`."
        ),
        "",
        "| Crate | Key | Previous | Updated | Suggested by | Approved by |",
        "| --- | --- | --- | --- | --- | --- |",
    ]
    for entry in entries:
        lines.append(
            "| "
            + " | ".join(
                [
                    f"`{_escape_md_cell(entry['crate'], 40)}`",
                    f"`{_escape_md_cell(entry['key'], 80)}`",
                    _escape_md_cell(entry["previous"], 120),
                    _escape_md_cell(entry["updated"], 120),
                    f"`@{_safe_handle(entry['author'])}`",
                    f"`@{_safe_handle(entry['reviewer'])}`",
                ]
            )
            + " |"
        )

    encoded = base64.b64encode(
        json.dumps({"locale": locale, "entries": entries}, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    ).decode("ascii")
    lines.extend(["", f"<!-- discord-i18n-data:{encoded} -->", ""])
    body = "\n".join(lines)

    # Self-verify against pr_rules.check before returning.
    problems = pr_rules.check(
        title=community_pr_title(locale),
        head=community_branch(locale),
        base=pr_rules.MAIN,
        body=body,
    )
    if problems:
        raise RuntimeError(f"Generated PR metadata failed pr_rules.check: {'; '.join(problems)}")
    return body


def build_locale_catalog(repo_root: Path, locale: str, sha: str) -> dict[str, object]:
    """Build a compact search bundle for one locale across all auto-discovered locale crates."""
    if locale not in TRANSLATABLE_LOCALES:
        raise ValueError(f"Cannot build catalog for unsupported locale '{locale}'.")

    raw_entries: list[dict[str, object]] = []
    value_counts: Counter[str] = Counter()
    en_counts: Counter[str] = Counter()

    for crate in discover_locale_crates(repo_root):
        locales_dir = repo_root / "crates" / crate / "locales"
        en_data = _load_locale_file(locales_dir / "en.json")
        loc_data = _load_locale_file(locales_dir / f"{locale}.json")
        for key, en_val in en_data.items():
            loc_val = loc_data.get(key, en_val)
            value_counts[loc_val] += 1
            en_counts[en_val] += 1
            raw_entries.append(
                {
                    "id": make_entry_id(crate, key),
                    "c": crate,
                    "k": key,
                    "ctx": derive_context(crate, key),
                    "e": en_val,
                    "v": loc_val,
                }
            )

    for item in raw_entries:
        is_dup = value_counts[str(item["v"])] > 1 or en_counts[str(item["e"])] > 1
        if is_dup:
            item["dup"] = True

    return {
        "locale": locale,
        "sha": sha,
        "generated_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "count": len(raw_entries),
        "entries": raw_entries,
    }


def extract_merge_summary(branch: str, body: str) -> dict[str, object]:
    """Summarize contributors and updated key count from a merged community PR."""
    prefix = "i18n/community-"
    if not branch.startswith(prefix):
        raise ValueError(f"Branch '{branch}' is not a Discord community translation branch.")
    slug = branch[len(prefix) :]
    locale = slug_to_locale(slug)
    if locale is None:
        raise ValueError(f"Unknown locale slug '{slug}' in branch '{branch}'.")

    entries = parse_pr_entries(body)
    contributors: list[dict[str, str]] = []
    seen_keys: set[str] = set()
    for entry in entries:
        author_id = entry.get("author_id", "").strip()
        author_name = _safe_handle(entry.get("author", ""))
        dedup_key = author_id or author_name.lower()
        if dedup_key in seen_keys:
            continue
        seen_keys.add(dedup_key)
        contributors.append({"id": author_id, "name": author_name})

    return {
        "locale": locale,
        "slug": slug,
        "count": len(entries),
        "contributors": contributors,
    }


def compute_hmac_signature(secret: str, timestamp: str, raw_body: bytes) -> str:
    msg = f"{timestamp}.".encode("utf-8") + raw_body
    digest = hmac.new(secret.encode("utf-8"), msg, hashlib.sha256).hexdigest()
    return f"sha256={digest}"


def sign_post(
    *,
    url: str,
    secret: str,
    payload: Mapping[str, object],
    timestamp: str | None = None,
) -> tuple[int, str]:
    """Send an HMAC-SHA256 signed JSON POST request to the Cloudflare Worker."""
    if not url.startswith(("https://", "http://localhost", "http://127.0.0.1")):
        raise ValueError(f"Refusing to post signed payload to non-HTTPS URL: {url}")
    if not secret.strip():
        raise ValueError("Missing HMAC callback secret.")

    ts = timestamp or str(int(time.time()))
    raw_body = json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    signature = compute_hmac_signature(secret, ts, raw_body)

    req = urllib.request.Request(
        url,
        data=raw_body,
        method="POST",
        headers={
            "Content-Type": "application/json; charset=utf-8",
            "User-Agent": "irori-discord-i18n-workflow",
            "X-Irori-Timestamp": ts,
            "X-Irori-Signature": signature,
        },
    )
    try:
        with urllib.request.urlopen(req, timeout=HTTP_TIMEOUT_SECS) as resp:
            return resp.status, resp.read().decode("utf-8", errors="replace")
    except urllib.error.HTTPError as exc:
        body = exc.read().decode("utf-8", errors="replace")
        raise RuntimeError(f"Signed POST to {url} failed with HTTP {exc.code}: {body}") from exc


def find_open_community_pr(
    *,
    repo: str,
    locale: str,
    token: str,
    api_url: str = "https://api.github.com",
) -> dict[str, object] | None:
    """Return the open community PR dict for ``locale``, or ``None`` if none exists."""
    if not pr_rules.GITHUB_REPO_RE.match(repo):
        raise ValueError(f"Invalid repository '{repo}'")
    owner = repo.split("/", 1)[0]
    branch = community_branch(locale)
    head_filter = urllib.parse.quote(f"{owner}:{branch}", safe=":")
    url = f"{api_url.rstrip('/')}/repos/{repo}/pulls?state=open&head={head_filter}&per_page=10"
    status, body, _ = pr_rules._github_api_request(url, token=token)
    if status >= 400 or not isinstance(body, list):
        raise RuntimeError(f"GitHub API lookup for open PR failed (HTTP {status}): {body}")
    for pr in body:
        if isinstance(pr, dict) and isinstance(pr.get("number"), int):
            return pr
    return None


def upsert_community_pr(
    *,
    repo: str,
    locale: str,
    entry: Mapping[str, str] | None = None,
    entries: Iterable[Mapping[str, str]] | None = None,
    token: str,
    api_url: str = "https://api.github.com",
) -> dict[str, object]:
    """Create a Draft PR or update the existing open Draft PR for ``locale`` with one or more entries."""
    new_entries: list[Mapping[str, str]] = []
    if entries is not None:
        new_entries.extend(entries)
    if entry is not None:
        new_entries.append(entry)
    if not new_entries:
        raise ValueError("upsert_community_pr requires at least one entry.")

    base_api = api_url.rstrip("/")
    branch = community_branch(locale)
    title = community_pr_title(locale)
    existing = find_open_community_pr(repo=repo, locale=locale, token=token, api_url=base_api)

    if existing is not None:
        pr_number = int(existing["number"])
        merged_entries = parse_pr_entries(str(existing.get("body") or ""))
        for item in new_entries:
            merged_entries = merge_pr_entry(merged_entries, item)
        body = render_pr_body(locale, merged_entries)
        status, updated, _ = pr_rules._github_api_request(
            f"{base_api}/repos/{repo}/pulls/{pr_number}",
            token=token,
            method="PATCH",
            payload={"title": title, "body": body},
        )
        if status >= 400 or not isinstance(updated, dict):
            raise RuntimeError(f"Failed to update PR #{pr_number} (HTTP {status}): {updated}")
        return {
            "action": "updated",
            "pr_number": pr_number,
            "pr_url": str(updated.get("html_url", existing.get("html_url", ""))),
            "entry_count": len(merged_entries),
        }

    merged_entries: list[dict[str, str]] = []
    for item in new_entries:
        merged_entries = merge_pr_entry(merged_entries, item)
    body = render_pr_body(locale, merged_entries)
    status, created, _ = pr_rules._github_api_request(
        f"{base_api}/repos/{repo}/pulls",
        token=token,
        method="POST",
        payload={
            "title": title,
            "head": branch,
            "base": pr_rules.MAIN,
            "body": body,
            "draft": True,
        },
    )
    if status >= 400 or not isinstance(created, dict):
        raise RuntimeError(f"Failed to create Draft PR for {branch} (HTTP {status}): {created}")
    return {
        "action": "created",
        "pr_number": int(created["number"]),
        "pr_url": str(created.get("html_url", "")),
        "entry_count": len(merged_entries),
    }


def apply_translation_batch(
    *,
    repo_root: Path,
    locale: str,
    items: Iterable[Mapping[str, object]],
) -> dict[str, object]:
    """Apply a batch of approved suggestions for one locale, capturing per-item failures."""
    slug = locale_to_slug(locale)
    changed_files: list[str] = []
    seen_files: set[str] = set()
    applied_entries: list[dict[str, str]] = []
    results: list[dict[str, object]] = []

    for raw in items:
        suggestion_id = str(raw.get("suggestion_id", "")).strip()
        crate = str(raw.get("crate", "")).strip()
        key = str(raw.get("key", "")).strip()
        value = str(raw.get("value", ""))
        author = str(raw.get("author", "")).strip()
        author_id = str(raw.get("author_id", "")).strip()
        reviewer = str(raw.get("reviewer", "")).strip()

        try:
            res = apply_translation(
                repo_root=repo_root,
                locale=locale,
                crate=crate,
                key=key,
                value=value,
            )
        except Exception as exc:
            results.append(
                {
                    "suggestion_id": suggestion_id,
                    "status": "failed",
                    "error": str(exc)[:400],
                }
            )
            continue

        if res["changed"]:
            rel_file = str(res["file"])
            if rel_file not in seen_files:
                seen_files.add(rel_file)
                changed_files.append(rel_file)
            applied_entries.append(
                {
                    "crate": crate,
                    "key": key,
                    "previous": str(res["previous"]),
                    "updated": str(res["updated"]),
                    "author": author,
                    "author_id": author_id,
                    "reviewer": reviewer,
                    "suggestion_id": suggestion_id,
                }
            )
            results.append({"suggestion_id": suggestion_id, "status": "applied"})
        else:
            results.append({"suggestion_id": suggestion_id, "status": "unchanged"})

    return {
        "locale": locale,
        "slug": slug,
        "changed": len(applied_entries) > 0,
        "applied_count": len(applied_entries),
        "changed_files": changed_files,
        "applied_entries": applied_entries,
        "results": results,
    }


def detect_changed_locales(changed_files: Iterable[str]) -> list[str]:
    """Compute which translatable locales need catalog re-sync after a push to main."""
    changed_all = False
    touched: set[str] = set()
    for raw in changed_files:
        norm = raw.strip().replace("\\", "/")
        parts = Path(norm).parts
        if (
            len(parts) == 4
            and parts[0] == "crates"
            and parts[1]
            and parts[2] == "locales"
            and norm.endswith(".json")
        ):
            code = Path(norm).stem
            if code == "en":
                changed_all = True
                break
            if code in TRANSLATABLE_LOCALES:
                touched.add(code)
    if changed_all:
        return list(TRANSLATABLE_LOCALES)
    return sorted(touched)


def _write_github_output(values: Mapping[str, str]) -> None:
    out_path = os.environ.get("GITHUB_OUTPUT")
    if not out_path:
        return
    with Path(out_path).open("a", encoding="utf-8", newline="\n") as handle:
        for k, v in values.items():
            safe = str(v).replace("\r", " ").replace("\n", " ")
            handle.write(f"{k}={safe}\n")


def _cmd_apply(args: argparse.Namespace) -> int:
    repo_root = Path(args.repo_root).resolve()
    locale = args.locale or os.environ.get("I18N_LOCALE", "")
    crate = args.crate or os.environ.get("I18N_CRATE", "")
    key = args.key or os.environ.get("I18N_KEY", "")
    value = args.value if args.value is not None else os.environ.get("I18N_VALUE", "")

    result = apply_translation(
        repo_root=repo_root,
        locale=locale,
        crate=crate,
        key=key,
        value=value,
    )
    if args.result_file:
        Path(args.result_file).write_text(
            json.dumps(result, ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8",
            newline="\n",
        )
    _write_github_output(
        {
            "changed": "true" if result["changed"] else "false",
            "branch": community_branch(locale),
            "slug": str(result["slug"]),
            "file": str(result["file"]),
        }
    )
    print(json.dumps(result, ensure_ascii=False))
    return 0


def _cmd_check_open_pr(args: argparse.Namespace) -> int:
    locale = args.locale or os.environ.get("I18N_LOCALE", "")
    repo = args.repo or os.environ.get("GITHUB_REPOSITORY", "")
    token = os.environ.get("GITHUB_TOKEN", "").strip()
    if not token:
        raise ValueError("GITHUB_TOKEN is required.")
    pr = find_open_community_pr(
        repo=repo,
        locale=locale,
        token=token,
        api_url=args.api_url,
    )
    branch = community_branch(locale)
    _write_github_output(
        {
            "exists": "true" if pr is not None else "false",
            "branch": branch,
            "pr_number": str(pr["number"]) if pr is not None else "",
            "pr_url": str(pr.get("html_url", "")) if pr is not None else "",
        }
    )
    print(
        json.dumps(
            {
                "exists": pr is not None,
                "branch": branch,
                "pr_number": pr["number"] if pr is not None else None,
                "pr_url": pr.get("html_url") if pr is not None else None,
            },
            ensure_ascii=False,
        )
    )
    return 0


def _cmd_upsert_pr(args: argparse.Namespace) -> int:
    repo = args.repo or os.environ.get("GITHUB_REPOSITORY", "")
    token = os.environ.get("GITHUB_TOKEN", "").strip()
    if not token:
        raise ValueError("GITHUB_TOKEN is required.")

    if args.batch_result:
        batch = json.loads(Path(args.batch_result).read_text(encoding="utf-8"))
        locale = str(batch["locale"])
        entries = list(batch.get("applied_entries") or [])
        res = upsert_community_pr(
            repo=repo,
            locale=locale,
            entries=entries,
            token=token,
            api_url=args.api_url,
        )
    else:
        apply_result = json.loads(Path(args.apply_result).read_text(encoding="utf-8"))
        locale = str(apply_result["locale"])
        entry = {
            "crate": str(apply_result["crate"]),
            "key": str(apply_result["key"]),
            "previous": str(apply_result["previous"]),
            "updated": str(apply_result["updated"]),
            "author": os.environ.get("I18N_AUTHOR", ""),
            "author_id": os.environ.get("I18N_AUTHOR_ID", ""),
            "reviewer": os.environ.get("I18N_REVIEWER", ""),
            "suggestion_id": os.environ.get("I18N_SUGGESTION_ID", ""),
        }
        res = upsert_community_pr(
            repo=repo,
            locale=locale,
            entry=entry,
            token=token,
            api_url=args.api_url,
        )
    _write_github_output(
        {
            "action": str(res["action"]),
            "pr_number": str(res["pr_number"]),
            "pr_url": str(res["pr_url"]),
            "entry_count": str(res["entry_count"]),
        }
    )
    print(json.dumps(res, ensure_ascii=False))
    return 0


def _cmd_fetch_batch(args: argparse.Namespace) -> int:
    locale = args.locale or os.environ.get("I18N_LOCALE", "")
    if locale not in TRANSLATABLE_LOCALES:
        raise ValueError(f"Unsupported locale '{locale}'.")
    worker_url = (args.worker_url or os.environ.get("WORKER_URL", "")).strip()
    secret = os.environ.get("DISCORD_I18N_CALLBACK_SECRET", "").strip()
    fallback_id = os.environ.get("I18N_SUGGESTION_ID", "").strip()

    items: list[dict[str, object]] = []
    if worker_url and secret:
        _, raw_body = sign_post(
            url=f"{worker_url.rstrip('/')}/internal/claim-batch",
            secret=secret,
            payload={"locale": locale, "fallback_suggestion_id": fallback_id or None},
        )
        parsed = json.loads(raw_body)
        if isinstance(parsed, dict) and isinstance(parsed.get("items"), list):
            items = [i for i in parsed["items"] if isinstance(i, dict)]

    if not items and os.environ.get("I18N_KEY", "").strip():
        items = [
            {
                "suggestion_id": fallback_id,
                "locale": locale,
                "crate": os.environ.get("I18N_CRATE", "").strip(),
                "key": os.environ.get("I18N_KEY", "").strip(),
                "value": os.environ.get("I18N_VALUE", ""),
                "author": os.environ.get("I18N_AUTHOR", "").strip(),
                "author_id": os.environ.get("I18N_AUTHOR_ID", "").strip(),
                "reviewer": os.environ.get("I18N_REVIEWER", "").strip(),
            }
        ]

    payload = {"locale": locale, "items": items}
    Path(args.output_file).write_text(
        json.dumps(payload, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    _write_github_output({"item_count": str(len(items))})
    print(json.dumps({"locale": locale, "item_count": len(items)}, ensure_ascii=False))
    return 0


def _cmd_apply_batch(args: argparse.Namespace) -> int:
    repo_root = Path(args.repo_root).resolve()
    data = json.loads(Path(args.items_file).read_text(encoding="utf-8"))
    locale = str(data["locale"])
    items = list(data.get("items") or [])
    result = apply_translation_batch(repo_root=repo_root, locale=locale, items=items)
    Path(args.result_file).write_text(
        json.dumps(result, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
        newline="\n",
    )
    _write_github_output(
        {
            "changed": "true" if result["changed"] else "false",
            "applied_count": str(result["applied_count"]),
            "slug": str(result["slug"]),
            "branch": community_branch(locale),
            "changed_files": " ".join(str(f) for f in result["changed_files"]),
        }
    )
    print(
        json.dumps(
            {
                "locale": locale,
                "changed": result["changed"],
                "applied_count": result["applied_count"],
                "result_count": len(result["results"]),
            },
            ensure_ascii=False,
        )
    )
    return 0


def _cmd_build_catalog(args: argparse.Namespace) -> int:
    repo_root = Path(args.repo_root).resolve()
    out_dir = Path(args.output_dir).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)

    if args.locales_from_stdin:
        changed_files = [line.strip() for line in sys.stdin if line.strip()]
        locales = detect_changed_locales(changed_files)
    elif args.locale == "all":
        locales = list(TRANSLATABLE_LOCALES)
    else:
        locales = [part.strip() for part in args.locale.split(",") if part.strip()]

    generated: list[str] = []
    for code in locales:
        bundle = build_locale_catalog(repo_root, code, sha=args.sha)
        target = out_dir / f"{code}.json"
        target.write_text(
            json.dumps(bundle, ensure_ascii=False, separators=(",", ":")) + "\n",
            encoding="utf-8",
            newline="\n",
        )
        generated.append(code)

    print(json.dumps({"locales": generated, "count": len(generated)}, ensure_ascii=False))
    return 0


def _cmd_sign_post(args: argparse.Namespace) -> int:
    secret = os.environ.get("DISCORD_I18N_CALLBACK_SECRET", "").strip()
    url = args.url or os.environ.get("DISCORD_I18N_ENDPOINT_URL", "").strip()
    if args.payload_file:
        payload = json.loads(Path(args.payload_file).read_text(encoding="utf-8"))
    else:
        payload = json.loads(sys.stdin.read())
    if not isinstance(payload, dict):
        raise ValueError("Signed POST payload must be a JSON object.")
    status, body = sign_post(url=url, secret=secret, payload=payload)
    print(json.dumps({"status": status, "body": body}, ensure_ascii=False))
    return 0


def _cmd_extract_merge_summary(args: argparse.Namespace) -> int:
    branch = args.branch or os.environ.get("PR_HEAD", "")
    if args.body_file:
        body = Path(args.body_file).read_text(encoding="utf-8")
    else:
        body = os.environ.get("PR_BODY", "")
    summary = extract_merge_summary(branch=branch, body=body)
    if args.pr_number is not None:
        summary["pr_number"] = args.pr_number
    if args.pr_url:
        summary["pr_url"] = args.pr_url
    if args.output_file:
        Path(args.output_file).write_text(
            json.dumps(summary, ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8",
            newline="\n",
        )
    print(json.dumps(summary, ensure_ascii=False))
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)

    p_apply = sub.add_parser("apply", help="Validate and apply one translation edit.")
    p_apply.add_argument("--repo-root", default=".")
    p_apply.add_argument("--locale", default=None)
    p_apply.add_argument("--crate", default=None)
    p_apply.add_argument("--key", default=None)
    p_apply.add_argument("--value", default=None)
    p_apply.add_argument("--result-file", default=None)
    p_apply.set_defaults(func=_cmd_apply)

    p_check = sub.add_parser("check-open-pr", help="Check if an open community PR exists for a locale.")
    p_check.add_argument("--locale", default=None)
    p_check.add_argument("--repo", default=None)
    p_check.add_argument("--api-url", default=os.environ.get("GITHUB_API_URL", "https://api.github.com"))
    p_check.set_defaults(func=_cmd_check_open_pr)

    p_upsert = sub.add_parser("upsert-pr", help="Create or update the community Draft PR for a locale.")
    p_upsert.add_argument("--apply-result", default=None)
    p_upsert.add_argument("--batch-result", default=None)
    p_upsert.add_argument("--repo", default=None)
    p_upsert.add_argument("--api-url", default=os.environ.get("GITHUB_API_URL", "https://api.github.com"))
    p_upsert.set_defaults(func=_cmd_upsert_pr)

    p_fetch = sub.add_parser("fetch-batch", help="Claim queued approved translations for a locale from Worker.")
    p_fetch.add_argument("--locale", default=None)
    p_fetch.add_argument("--worker-url", default=None)
    p_fetch.add_argument("--output-file", required=True)
    p_fetch.set_defaults(func=_cmd_fetch_batch)

    p_batch = sub.add_parser("apply-batch", help="Apply a batch of approved translations for one locale.")
    p_batch.add_argument("--repo-root", default=".")
    p_batch.add_argument("--items-file", required=True)
    p_batch.add_argument("--result-file", required=True)
    p_batch.set_defaults(func=_cmd_apply_batch)

    p_cat = sub.add_parser("build-catalog", help="Build compact per-locale search bundles.")
    p_cat.add_argument("--repo-root", default=".")
    p_cat.add_argument("--output-dir", required=True)
    p_cat.add_argument("--locale", default="all")
    p_cat.add_argument("--locales-from-stdin", action="store_true")
    p_cat.add_argument("--sha", default=os.environ.get("GITHUB_SHA", ""))
    p_cat.set_defaults(func=_cmd_build_catalog)

    p_post = sub.add_parser("sign-post", help="POST an HMAC-SHA256 signed JSON payload to the Worker.")
    p_post.add_argument("--url", default=None)
    p_post.add_argument("--payload-file", default=None)
    p_post.set_defaults(func=_cmd_sign_post)

    p_merge = sub.add_parser("extract-merge-summary", help="Extract contributor summary from a merged PR.")
    p_merge.add_argument("--branch", default=None)
    p_merge.add_argument("--body-file", default=None)
    p_merge.add_argument("--pr-number", type=int, default=None)
    p_merge.add_argument("--pr-url", default=None)
    p_merge.add_argument("--output-file", default=None)
    p_merge.set_defaults(func=_cmd_extract_merge_summary)

    args = parser.parse_args(argv)
    try:
        return int(args.func(args))
    except Exception as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
