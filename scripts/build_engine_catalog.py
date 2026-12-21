#!/usr/bin/env python3
"""Validate engine manifests and build the remote pre-resolved engine catalog.

Emits two schema-v2 JSON documents for GitHub Pages hosting at
``https://irori-app.github.io/irori/catalog/``:

- ``engines-catalog.v2.json``: validated engine manifests from ``assets/engines/*.json``
- ``releases-index.v2.json``: pre-resolved downloadable releases per engine and host key

Usage:
    python3 scripts/build_engine_catalog.py --validate-only
    python3 scripts/build_engine_catalog.py --assets assets/engines --output dist/catalog
"""

from __future__ import annotations

import argparse
from collections.abc import Callable
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import sys
import urllib.error
import urllib.parse
import urllib.request

SCHEMA_VERSION = 2
KEEP_RELEASES = 12
HTTP_TIMEOUT_SECS = 25
MAX_RESPONSE_BYTES = 8 * 1024 * 1024
USER_AGENT = "irori-engine-catalog/2"

ENGINE_ID_RE = re.compile(r"^[a-z0-9-]+$")
SHA256_HEX_RE = re.compile(r"^[0-9a-fA-F]{64}$")
HREF_RE = re.compile(r'href="([^"]+)"')
VALID_CHANNELS = frozenset({"stable", "prerelease", "rolling"})
MANAGED_TYPES = frozenset({"github", "gitlab", "forgejo", "buildbot", "page"})

FetchFn = Callable[[str, dict[str, str]], tuple[int, str]]


def is_safe_relative_path(rel: str) -> bool:
    if not rel or "\\" in rel or rel.startswith("/"):
        return False
    parts = rel.split("/")
    return all(part not in ("", ".", "..") for part in parts)


def normalize_https_host(raw: str) -> str:
    trimmed = raw.strip().rstrip("/")
    if not trimmed:
        raise ValueError("forge host cannot be empty")
    candidate = trimmed if "://" in trimmed else f"https://{trimmed}"
    parsed = urllib.parse.urlparse(candidate)
    if parsed.scheme != "https" or not parsed.hostname:
        raise ValueError(f"forge host {raw!r} must use https")
    if parsed.username or parsed.password or parsed.query or parsed.fragment or parsed.path not in ("", "/"):
        raise ValueError(f"forge host {raw!r} must be an origin without path, credentials, or query")
    return f"https://{parsed.hostname}:{parsed.port}" if parsed.port else f"https://{parsed.hostname}"


def validate_https_url(raw: str, label: str, engine_id: str) -> None:
    parsed = urllib.parse.urlparse(raw)
    if parsed.scheme != "https" or not parsed.hostname:
        raise ValueError(f"{engine_id}: {label} URL {raw!r} must use https")


def validate_repo_slug(slug: str, label: str, engine_id: str) -> None:
    if (
        not isinstance(slug, str)
        or not slug
        or "/" not in slug
        or slug.startswith("/")
        or slug.endswith("/")
        or any(ch.isspace() or ch in "?#" for ch in slug)
    ):
        raise ValueError(f"{engine_id}: invalid {label} {slug!r}")


def _compile_regex(pattern: str, engine_id: str) -> None:
    try:
        re.compile(pattern)
    except re.error as exc:
        raise ValueError(f"{engine_id}: bad pattern {pattern!r}: {exc}") from exc


def validate_manifest(manifest: dict[str, object], expected_id: str | None = None) -> None:
    engine_id = manifest.get("id")
    if not isinstance(engine_id, str) or not ENGINE_ID_RE.match(engine_id):
        raise ValueError(f"engine id {engine_id!r} must be lower-case letters, digits and dashes")
    if expected_id is not None and engine_id != expected_id:
        raise ValueError(f"manifest file {expected_id}.json declares id {engine_id!r}")

    for req_str in ("name", "license"):
        if not isinstance(manifest.get(req_str), str):
            raise ValueError(f"{engine_id}: missing string field {req_str!r}")

    systems = manifest.get("systems")
    if not isinstance(systems, list) or not systems:
        raise ValueError(f"{engine_id}: systems must be a non-empty list")

    homepage = manifest.get("homepage")
    if isinstance(homepage, str) and homepage:
        validate_https_url(homepage, "homepage", engine_id)

    sources = manifest.get("sources")
    if not isinstance(sources, list):
        raise ValueError(f"{engine_id}: sources must be a list")
    for source in sources:
        if not isinstance(source, dict):
            raise ValueError(f"{engine_id}: source entry must be an object")
        _validate_source(source, engine_id)

    portable = manifest.get("portableLayout")
    if portable is not None:
        if not isinstance(portable, dict):
            raise ValueError(f"{engine_id}: portableLayout must be an object")
        kind = portable.get("kind")
        if kind == "userDirArg":
            tpl = portable.get("argTemplate")
            if not isinstance(tpl, str) or not tpl.strip():
                raise ValueError(f"{engine_id}: portableLayout.argTemplate cannot be empty")
            for sub in portable.get("legacyDirs", []):
                if not isinstance(sub, str) or not is_safe_relative_path(sub):
                    raise ValueError(f"{engine_id}: portableLayout.legacyDirs has unsafe path {sub!r}")
        elif kind == "markerAndLink":
            marker = portable.get("marker")
            if not isinstance(marker, str) or not is_safe_relative_path(marker):
                raise ValueError(f"{engine_id}: portableLayout.marker has unsafe path {marker!r}")
            for field in ("linkDirs", "preserveFiles"):
                items = portable.get(field, [])
                if not isinstance(items, list):
                    raise ValueError(f"{engine_id}: portableLayout.{field} must be a list")
                for sub in items:
                    if not isinstance(sub, str) or not is_safe_relative_path(sub):
                        raise ValueError(f"{engine_id}: portableLayout.{field} has unsafe path {sub!r}")
        elif kind == "inPlaceData":
            for field in ("linkDirs", "preserveFiles"):
                items = portable.get(field, [])
                if not isinstance(items, list):
                    raise ValueError(f"{engine_id}: portableLayout.{field} must be a list")
                for sub in items:
                    if not isinstance(sub, str) or not is_safe_relative_path(sub):
                        raise ValueError(f"{engine_id}: portableLayout.{field} has unsafe path {sub!r}")
            hosts = portable.get("hosts", [])
            if not isinstance(hosts, list) or any(h not in ("linux", "macos", "windows") for h in hosts):
                raise ValueError(f"{engine_id}: portableLayout.hosts contains invalid OS")
        elif kind == "envDirs":
            env_map = portable.get("env")
            if not isinstance(env_map, dict) or not env_map:
                raise ValueError(f"{engine_id}: portableLayout.env must be a non-empty object")
            for k, v in env_map.items():
                if not isinstance(k, str) or not k.strip() or "=" in k or not isinstance(v, str):
                    raise ValueError(f"{engine_id}: portableLayout.env has invalid entry {k!r}")
        else:
            raise ValueError(f"{engine_id}: unknown portableLayout.kind {kind!r}")

    preserve_paths = manifest.get("preservePaths", [])
    if not isinstance(preserve_paths, list):
        raise ValueError(f"{engine_id}: preservePaths must be a list")
    for rel in preserve_paths:
        if not isinstance(rel, str) or not is_safe_relative_path(rel):
            raise ValueError(f"{engine_id}: preservePaths has unsafe path {rel!r}")


def _validate_source(source: dict[str, object], engine_id: str) -> None:
    stype = source.get("type")
    if stype in ("github", "gitlab", "forgejo"):
        channel = source.get("channel", "stable")
        if channel not in VALID_CHANNELS:
            raise ValueError(f"{engine_id}: invalid channel {channel!r}")
        assets = source.get("assets", {})
        if not isinstance(assets, dict):
            raise ValueError(f"{engine_id}: {stype}.assets must be an object")
        for pat in assets.values():
            if not isinstance(pat, str):
                raise ValueError(f"{engine_id}: asset pattern must be a string")
            _compile_regex(pat, engine_id)
        for opt_pat in ("tagPattern", "checksums"):
            val = source.get(opt_pat)
            if val is not None:
                if not isinstance(val, str):
                    raise ValueError(f"{engine_id}: {stype}.{opt_pat} must be a string")
                _compile_regex(val, engine_id)
        if stype == "github":
            validate_repo_slug(str(source.get("repo", "")), "github.repo", engine_id)
            extra = source.get("extraAssets", {})
            if isinstance(extra, dict):
                for pats in extra.values():
                    if isinstance(pats, list):
                        for pat in pats:
                            _compile_regex(str(pat), engine_id)
        elif stype == "gitlab":
            normalize_https_host(str(source.get("host", "gitlab.com")))
            validate_repo_slug(str(source.get("project", "")), "gitlab.project", engine_id)
        elif stype == "forgejo":
            normalize_https_host(str(source.get("host", "codeberg.org")))
            validate_repo_slug(str(source.get("repo", "")), "forgejo.repo", engine_id)
    elif stype == "buildbot":
        validate_https_url(str(source.get("index", "")), "buildbot.index", engine_id)
        _compile_regex(str(source.get("versionPattern", "")), engine_id)
    elif stype == "page":
        validate_https_url(str(source.get("url", "")), "page.url", engine_id)
        base = source.get("base")
        if isinstance(base, str) and base:
            validate_https_url(base, "page.base", engine_id)
        assets = source.get("assets", {})
        if isinstance(assets, dict):
            for pat in assets.values():
                _compile_regex(str(pat), engine_id)


def load_manifests(assets_dir: Path) -> list[dict[str, object]]:
    manifests: list[dict[str, object]] = []
    for path in sorted(assets_dir.glob("*.json")):
        if path.name == "systems.json":
            continue
        data = json.loads(path.read_text(encoding="utf-8"))
        if not isinstance(data, dict):
            raise ValueError(f"{path}: expected JSON object")
        validate_manifest(data, expected_id=path.stem)
        manifests.append(data)
    return manifests


def normalize_sha256(raw: object) -> str | None:
    if not isinstance(raw, str):
        return None
    s = raw.strip()
    if s.lower().startswith("sha256:"):
        s = s[7:]
    return s.lower() if SHA256_HEX_RE.match(s) else None


def date_of(stamp: object) -> str | None:
    if isinstance(stamp, str) and len(stamp) >= 10:
        return stamp[:10]
    return None


def version_from_tag(tag: str, asset_updated: object, published_at: object, channel: str) -> str:
    if channel != "rolling" and any(ch.isdigit() for ch in tag):
        return tag.lstrip("vV.")
    return date_of(asset_updated) or date_of(published_at) or tag


def version_sort_key(version: str) -> tuple[list[int], str]:
    parts = [int(tok) for tok in re.findall(r"\d+", version)]
    return (parts, version)


def channel_accepts(channel: str, prerelease: bool) -> bool:
    return (not prerelease) if channel == "stable" else True


def default_fetch(url: str, headers: dict[str, str]) -> tuple[int, str]:
    req_headers = {"User-Agent": USER_AGENT, **headers}
    req = urllib.request.Request(url, headers=req_headers)
    try:
        with urllib.request.urlopen(req, timeout=HTTP_TIMEOUT_SECS) as resp:
            raw = resp.read(MAX_RESPONSE_BYTES + 1)
            if len(raw) > MAX_RESPONSE_BYTES:
                raise RuntimeError(f"response from {url} exceeded {MAX_RESPONSE_BYTES} bytes")
            return resp.status, raw.decode("utf-8", errors="replace")
    except urllib.error.HTTPError as exc:
        body = exc.read(4096).decode("utf-8", errors="replace")
        return exc.code, body


def parse_github_releases(
    body: str,
    pattern: str,
    extras: list[str],
    checksums: str | None,
    channel: str,
    tag_pattern: str | None,
) -> list[dict[str, object]]:
    items = json.loads(body)
    if not isinstance(items, list):
        raise ValueError("unexpected GitHub releases payload")
    asset_re = re.compile(pattern)
    extra_res = [re.compile(p) for p in extras]
    sums_re = re.compile(checksums) if checksums else None
    tag_re = re.compile(tag_pattern) if tag_pattern else None
    out: list[dict[str, object]] = []
    for rel in items:
        if not isinstance(rel, dict) or rel.get("draft"):
            continue
        if not channel_accepts(channel, bool(rel.get("prerelease"))):
            continue
        tag = str(rel.get("tag_name", ""))
        if tag_re and not tag_re.search(tag):
            continue
        assets = rel.get("assets") or []
        asset = next((a for a in assets if isinstance(a, dict) and asset_re.search(str(a.get("name", "")))), None)
        if asset is None:
            continue
        matched_extras: list[dict[str, object]] = []
        missing_extra = False
        for ere in extra_res:
            found_extra = next((a for a in assets if isinstance(a, dict) and ere.search(str(a.get("name", "")))), None)
            if found_extra is None:
                missing_extra = True
                break
            entry: dict[str, object] = {
                "url": str(found_extra["browser_download_url"]),
                "fileName": str(found_extra["name"]),
            }
            size = int(found_extra.get("size") or 0)
            if size > 0:
                entry["size"] = size
            digest = normalize_sha256(found_extra.get("digest"))
            if digest:
                entry["sha256"] = digest
            matched_extras.append(entry)
        if missing_extra:
            continue

        checksum_url = None
        if sums_re:
            sum_asset = next((a for a in assets if isinstance(a, dict) and sums_re.search(str(a.get("name", "")))), None)
            if sum_asset:
                checksum_url = str(sum_asset["browser_download_url"])

        version = version_from_tag(tag, asset.get("updated_at"), rel.get("published_at"), channel)
        rec: dict[str, object] = {
            "version": version,
            "date": date_of(asset.get("updated_at") or rel.get("published_at")),
            "url": str(asset["browser_download_url"]),
            "fileName": str(asset["name"]),
        }
        size = int(asset.get("size") or 0)
        if size > 0:
            rec["size"] = size
        digest = normalize_sha256(asset.get("digest"))
        if digest:
            rec["sha256"] = digest
        if checksum_url:
            rec["checksumUrl"] = checksum_url
        if matched_extras:
            rec["extras"] = matched_extras
        out.append(rec)
    return out


def parse_gitlab_releases(
    body: str,
    pattern: str,
    checksums: str | None,
    channel: str,
    tag_pattern: str | None,
) -> list[dict[str, object]]:
    items = json.loads(body)
    if not isinstance(items, list):
        raise ValueError("unexpected GitLab releases payload")
    asset_re = re.compile(pattern)
    sums_re = re.compile(checksums) if checksums else None
    tag_re = re.compile(tag_pattern) if tag_pattern else None
    out: list[dict[str, object]] = []
    for rel in items:
        if not isinstance(rel, dict):
            continue
        if not channel_accepts(channel, bool(rel.get("upcoming_release"))):
            continue
        tag = str(rel.get("tag_name", ""))
        if tag_re and not tag_re.search(tag):
            continue
        links = (rel.get("assets") or {}).get("links") or []
        link = next((l for l in links if isinstance(l, dict) and asset_re.search(str(l.get("name", "")))), None)
        if link is None:
            continue
        url = str(link.get("direct_asset_url") or link["url"])
        file_name = url.split("?", 1)[0].rsplit("/", 1)[-1] or str(link["name"])
        stamp = rel.get("released_at") or rel.get("created_at")
        rec: dict[str, object] = {
            "version": version_from_tag(tag, None, stamp, channel),
            "date": date_of(stamp),
            "url": url,
            "fileName": file_name,
        }
        if sums_re:
            sum_link = next((l for l in links if isinstance(l, dict) and sums_re.search(str(l.get("name", "")))), None)
            if sum_link:
                rec["checksumUrl"] = str(sum_link.get("direct_asset_url") or sum_link["url"])
        out.append(rec)
    return out


def parse_forgejo_releases(
    body: str,
    pattern: str,
    checksums: str | None,
    channel: str,
    tag_pattern: str | None,
) -> list[dict[str, object]]:
    items = json.loads(body)
    if not isinstance(items, list):
        raise ValueError("unexpected Forgejo releases payload")
    asset_re = re.compile(pattern)
    sums_re = re.compile(checksums) if checksums else None
    tag_re = re.compile(tag_pattern) if tag_pattern else None
    out: list[dict[str, object]] = []
    for rel in items:
        if not isinstance(rel, dict) or rel.get("draft"):
            continue
        if not channel_accepts(channel, bool(rel.get("prerelease"))):
            continue
        tag = str(rel.get("tag_name", ""))
        if tag_re and not tag_re.search(tag):
            continue
        assets = rel.get("assets") or []
        asset = next((a for a in assets if isinstance(a, dict) and asset_re.search(str(a.get("name", "")))), None)
        if asset is None:
            continue
        published = rel.get("published_at") or rel.get("created_at")
        rec: dict[str, object] = {
            "version": version_from_tag(tag, asset.get("updated_at"), published, channel),
            "date": date_of(asset.get("updated_at") or published),
            "url": str(asset["browser_download_url"]),
            "fileName": str(asset["name"]),
        }
        size = int(asset.get("size") or 0)
        if size > 0:
            rec["size"] = size
        if sums_re:
            sum_asset = next((a for a in assets if isinstance(a, dict) and sums_re.search(str(a.get("name", "")))), None)
            if sum_asset:
                rec["checksumUrl"] = str(sum_asset["browser_download_url"])
        out.append(rec)
    return out


def parse_buildbot_index(body: str, index: str, version_pattern: str, template: str) -> list[dict[str, object]]:
    ver_re = re.compile(version_pattern)
    base = index if index.endswith("/") else f"{index}/"
    out: list[dict[str, object]] = []
    for match in HREF_RE.finditer(body):
        href = match.group(1)
        if base in href:
            href = href.rsplit(base, 1)[1]
        href = href.lstrip("/")
        if href.startswith("stable/"):
            href = href[len("stable/") :]
        vm = ver_re.search(href)
        if not vm:
            continue
        version = vm.group(1)
        rel_path = template.replace("{version}", version)
        out.append(
            {
                "version": version,
                "url": f"{base}{rel_path}",
                "fileName": rel_path.rsplit("/", 1)[-1],
            }
        )
    return out


def parse_page_releases(body: str, pattern: str, base: str) -> list[dict[str, object]]:
    pat_re = re.compile(pattern)
    out: list[dict[str, object]] = []
    for match in pat_re.finditer(body):
        link = match.group(0).replace("\\", "/")
        version = match.group("version").replace("_", ".")
        url = link if link.startswith("http") else f"{base}{link}"
        out.append(
            {
                "version": version,
                "url": url,
                "fileName": url.rsplit("/", 1)[-1],
            }
        )
    return out


def finalize_releases(releases: list[dict[str, object]]) -> list[dict[str, object]]:
    ordered = sorted(releases, key=lambda r: version_sort_key(str(r["version"])), reverse=True)
    deduped: list[dict[str, object]] = []
    seen: set[str] = set()
    for rel in ordered:
        ver = str(rel["version"])
        if ver in seen:
            continue
        seen.add(ver)
        deduped.append(rel)
        if len(deduped) >= KEEP_RELEASES:
            break
    return deduped


def resolve_manifest_releases(
    manifest: dict[str, object],
    *,
    fetch: FetchFn = default_fetch,
    github_token: str | None = None,
) -> dict[str, list[dict[str, object]]]:
    sources = [s for s in manifest.get("sources", []) if isinstance(s, dict) and s.get("type") in MANAGED_TYPES]
    if not sources:
        return {}

    host_sources: dict[str, dict[str, object]] = {}
    for source in sources:
        assets = source.get("assets", {})
        if isinstance(assets, dict):
            for host_key in assets:
                host_sources.setdefault(str(host_key), source)

    payload_cache: dict[str, str] = {}

    def get_source_payload(source: dict[str, object]) -> str:
        stype = str(source["type"])
        if stype == "github":
            repo = str(source["repo"])
            url = f"https://api.github.com/repos/{repo}/releases?per_page=100"
            if url not in payload_cache:
                headers = {"Accept": "application/vnd.github+json"}
                if github_token:
                    headers["Authorization"] = f"Bearer {github_token}"
                status, body = fetch(url, headers)
                if status == 404:
                    body = "[]"
                elif status >= 400:
                    raise RuntimeError(f"GitHub {repo} returned HTTP {status}")
                payload_cache[url] = body
            return payload_cache[url]
        if stype == "gitlab":
            origin = normalize_https_host(str(source.get("host", "gitlab.com")))
            encoded = urllib.parse.quote(str(source["project"]), safe="")
            url = f"{origin}/api/v4/projects/{encoded}/releases?per_page=50"
            if url not in payload_cache:
                status, body = fetch(url, {"Accept": "application/json"})
                if status == 404:
                    body = "[]"
                elif status >= 400:
                    raise RuntimeError(f"GitLab {source['project']} returned HTTP {status}")
                payload_cache[url] = body
            return payload_cache[url]
        if stype == "forgejo":
            origin = normalize_https_host(str(source.get("host", "codeberg.org")))
            repo = str(source["repo"])
            url = f"{origin}/api/v1/repos/{repo}/releases?limit=50"
            if url not in payload_cache:
                status, body = fetch(url, {"Accept": "application/json"})
                if status == 404:
                    body = "[]"
                elif status >= 400:
                    raise RuntimeError(f"Forgejo {repo} returned HTTP {status}")
                payload_cache[url] = body
            return payload_cache[url]
        if stype == "buildbot":
            url = str(source["index"])
            if url not in payload_cache:
                status, body = fetch(url, {})
                if status >= 400:
                    raise RuntimeError(f"Buildbot {url} returned HTTP {status}")
                payload_cache[url] = body
            return payload_cache[url]
        if stype == "page":
            url = str(source["url"])
            if url not in payload_cache:
                status, body = fetch(url, {})
                if status >= 400:
                    raise RuntimeError(f"Page {url} returned HTTP {status}")
                payload_cache[url] = body
            return payload_cache[url]
        raise ValueError(f"unsupported source type {stype!r}")

    per_host: dict[str, list[dict[str, object]]] = {}
    for host_key in sorted(host_sources):
        source = host_sources[host_key]
        stype = str(source["type"])
        pattern = str(source["assets"][host_key])
        body = get_source_payload(source)
        if stype == "github":
            extras = [str(p) for p in (source.get("extraAssets") or {}).get(host_key, [])]
            channel = str(source.get("channel", "stable"))
            tag_pattern = source.get("tagPattern")
            checksums = source.get("checksums")
            found = parse_github_releases(
                body,
                pattern,
                extras,
                str(checksums) if checksums else None,
                channel,
                str(tag_pattern) if tag_pattern else None,
            )
            if not found and channel == "stable":
                repo = str(source["repo"])
                latest_url = f"https://api.github.com/repos/{repo}/releases/latest"
                if latest_url not in payload_cache:
                    headers = {"Accept": "application/vnd.github+json"}
                    if github_token:
                        headers["Authorization"] = f"Bearer {github_token}"
                    st, latest_body = fetch(latest_url, headers)
                    payload_cache[latest_url] = f"[{latest_body}]" if st == 200 else "[]"
                found = parse_github_releases(
                    payload_cache[latest_url],
                    pattern,
                    extras,
                    str(checksums) if checksums else None,
                    channel,
                    str(tag_pattern) if tag_pattern else None,
                )
        elif stype == "gitlab":
            found = parse_gitlab_releases(
                body,
                pattern,
                str(source["checksums"]) if source.get("checksums") else None,
                str(source.get("channel", "stable")),
                str(source["tagPattern"]) if source.get("tagPattern") else None,
            )
        elif stype == "forgejo":
            found = parse_forgejo_releases(
                body,
                pattern,
                str(source["checksums"]) if source.get("checksums") else None,
                str(source.get("channel", "stable")),
                str(source["tagPattern"]) if source.get("tagPattern") else None,
            )
        elif stype == "buildbot":
            found = parse_buildbot_index(body, str(source["index"]), str(source["versionPattern"]), pattern)
        elif stype == "page":
            found = parse_page_releases(body, pattern, str(source.get("base") or ""))
        else:
            found = []
        finalized = finalize_releases(found)
        if finalized:
            per_host[host_key] = finalized
    return per_host


def build_catalog(
    assets_dir: Path,
    output_dir: Path,
    *,
    fetch: FetchFn = default_fetch,
    github_token: str | None = None,
    previous_index: dict[str, object] | None = None,
    strict: bool = False,
) -> tuple[dict[str, object], dict[str, object], list[str]]:
    manifests = load_manifests(assets_dir)
    generated_at = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    prev_engines = {}
    if isinstance(previous_index, dict) and isinstance(previous_index.get("engines"), dict):
        prev_engines = previous_index["engines"]

    resolved: dict[str, dict[str, list[dict[str, object]]]] = {}
    warnings: list[str] = []
    for manifest in manifests:
        engine_id = str(manifest["id"])
        try:
            per_host = resolve_manifest_releases(manifest, fetch=fetch, github_token=github_token)
            if per_host:
                resolved[engine_id] = per_host
        except Exception as exc:
            msg = f"{engine_id}: {exc}"
            if strict:
                raise RuntimeError(msg) from exc
            warnings.append(msg)
            if engine_id in prev_engines:
                resolved[engine_id] = prev_engines[engine_id]

    engines_catalog = {
        "schemaVersion": SCHEMA_VERSION,
        "generatedAt": generated_at,
        "engines": manifests,
    }
    releases_index = {
        "schemaVersion": SCHEMA_VERSION,
        "generatedAt": generated_at,
        "engines": resolved,
    }

    output_dir.mkdir(parents=True, exist_ok=True)
    (output_dir / "engines-catalog.v2.json").write_text(
        json.dumps(engines_catalog, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    (output_dir / "releases-index.v2.json").write_text(
        json.dumps(releases_index, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    return engines_catalog, releases_index, warnings


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets", type=Path, default=Path("assets/engines"))
    parser.add_argument("--output", type=Path, default=Path("dist/catalog"))
    parser.add_argument("--previous-index", type=Path, default=None)
    parser.add_argument("--validate-only", action="store_true")
    parser.add_argument("--strict", action="store_true")
    args = parser.parse_args(argv)

    manifests = load_manifests(args.assets)
    if args.validate_only:
        print(f"OK: validated {len(manifests)} engine manifests in {args.assets}")
        return 0

    prev = None
    if args.previous_index and args.previous_index.is_file():
        prev = json.loads(args.previous_index.read_text(encoding="utf-8"))

    _, index, warnings = build_catalog(
        args.assets,
        args.output,
        github_token=os.environ.get("GITHUB_TOKEN") or None,
        previous_index=prev,
        strict=args.strict,
    )
    for warn in warnings:
        print(f"WARN: {warn}", file=sys.stderr)
    print(
        f"OK: wrote {len(manifests)} manifests and {len(index['engines'])} release tables to {args.output}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
